//! The history files: written into a temporary folder and read back. Times
//! come from the made-up snapshots, so nothing waits.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use common::{row, snapshot, started};
use metron_model::history::{
    Header, Limits, MinuteProcess, Reader, Recorder, Records, Writer, delete_history, gaps,
    is_locked, lock,
};
use metron_model::{AlertRule, EventKind};
use metron_sampler::{ProcessRow, Snapshot, ThermalState, TierInfo};

/// 2026-12-21 10:00:00 UTC, in seconds.
const TEN: u64 = 1_797_847_200;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// A folder of its own, deleted at the end.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("metron-history-{}-{n}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn append(&self, name: &str, bytes: &[u8]) {
        let path = self.0.join(name);
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn reader(&self) -> Reader {
        Reader::new(&self.0)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn header() -> Header {
    Header::new("0.2.0", "Test", vec!["Super".into(), "Performance".into()])
}

fn writer(dir: &Path) -> Writer {
    Writer::new(dir, header(), Limits::default())
}

/// A two-second tick.
fn tick(second: u64, processes: Vec<ProcessRow>) -> Snapshot {
    Snapshot {
        interval_ms: 2000.0,
        ..snapshot(second, processes)
    }
}

/// `cargo` at `cpu` % and a restricted process.
fn busy(second: u64, cpu: f64) -> Snapshot {
    let mut s = tick(
        second,
        vec![started(7, "cargo", cpu, 5), row(1, "launchd", None)],
    );
    s.cpu_total_pct = cpu / 10.0;
    s.tiers = vec![TierInfo {
        index: 0,
        name: "Super".into(),
        core_count: 5,
        cluster_ids: vec![2],
        load_pct: cpu / 5.0,
        freq_mhz: Some(4000),
        active_pct: None,
        max_freq_mhz: None,
        capacity_pct: Some(cpu / 6.0),
    }];
    s
}

/// Records one tick every two seconds from `from` until before `to`.
fn record(recorder: &mut Recorder, writer: &mut Writer, from: u64, to: u64) -> Vec<Records> {
    let ticks = (from..to).step_by(2);
    ticks
        .map(|t| {
            let records = recorder.ingest(&busy(t, 50.0), None);
            writer.write(&records);
            records
        })
        .collect()
}

fn ms(second: u64) -> u64 {
    second * 1000
}

#[test]
fn samples_come_back_as_written() {
    let dir = Dir::new();
    let mut writer = writer(&dir.0);
    let written = record(&mut Recorder::default(), &mut writer, TEN, TEN + 10);
    let read = dir.reader().samples(ms(TEN), ms(TEN + 10)).unwrap();
    assert_eq!(read.header, Some(header()));
    assert_eq!(read.damaged, 0);
    let written: Vec<_> = written.into_iter().map(|r| r.sample).collect();
    assert_eq!(read.records, written);

    // The end of the range is not part of it.
    let some = dir.reader().samples(ms(TEN + 2), ms(TEN + 6)).unwrap();
    assert_eq!(some.records, written[1..3]);
}

#[test]
fn a_sample_keeps_the_ten_busiest_above_the_minimum() {
    let mut rows: Vec<_> = (1..=12).map(|i| row(i, "p", Some(f64::from(i)))).collect();
    rows.push(row(20, "quiet", Some(0.4)));
    rows.push(row(21, "restricted", None));
    let sample = Recorder::default().ingest(&tick(TEN, rows), None).sample;
    let pids: Vec<i32> = sample.processes.iter().map(|p| p.pid).collect();
    assert_eq!(pids, [12, 11, 10, 9, 8, 7, 6, 5, 4, 3]);

    let quiet = vec![row(20, "quiet", Some(0.4))];
    let sample = Recorder::default().ingest(&tick(TEN, quiet), None).sample;
    assert!(sample.processes.is_empty());
}

#[test]
fn files_change_every_hour_and_every_day() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    // 23:59:00 until 00:01:10 the next day.
    let midnight = TEN + 14 * HOUR;
    record(&mut recorder, &mut writer, midnight - 60, midnight + 70);
    assert_eq!(
        dir.names(),
        [
            "minutes-2026-12-21.ndjson",
            "minutes-2026-12-22.ndjson",
            "samples-2026-12-21T23.ndjson",
            "samples-2026-12-22T00.ndjson",
        ]
    );
    let all = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!(all.records.len(), 65);
    // The last minute isn't over; it comes from its samples.
    let minutes = dir.reader().minutes(0, u64::MAX).unwrap().records;
    let summary: Vec<_> = minutes
        .iter()
        .map(|m| (m.time_ms, m.covered_ms, m.rebuilt))
        .collect();
    assert_eq!(
        summary,
        [
            (ms(midnight - 60), 60_000, false),
            (ms(midnight), 60_000, false),
            (ms(midnight + 60), 10_000, true),
        ]
    );
}

#[test]
fn only_the_user_can_read_the_files() {
    let dir = Dir::new();
    let mut writer = writer(&dir.0);
    let _lock = lock(&dir.0).unwrap().unwrap();
    record(&mut Recorder::default(), &mut writer, TEN, TEN + 62);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.0), 0o700);
    assert_eq!(dir.names().len(), 3);
    for name in dir.names() {
        assert_eq!(mode(&dir.0.join(&name)), 0o600, "{name}");
    }
}

#[test]
fn a_minute_adds_up_its_ticks() {
    let mut recorder = Recorder::default();
    let mut expected = 0.0;
    let mut minute = None;
    for i in 0..=30_u32 {
        let cpu = 10.0 + f64::from(i);
        let mut rows = vec![started(7, "cargo", cpu, 5), started(8, "cargo", 1.0, 6)];
        // "ld" lives from tick 3 to tick 5.
        if (3..=5).contains(&i) {
            rows.push(started(9, "ld", 0.0, 9));
        }
        let mut s = tick(TEN + 2 * u64::from(i), rows);
        s.cpu_total_pct = f64::from(i);
        // The tick at 10:01:00 belongs to the next minute.
        if i < 30 {
            expected += (cpu + 1.0) / 100.0 * 2.0;
        }
        minute = recorder.ingest(&s, None).minute;
    }
    let m = minute.expect("the first tick of a minute closes the last one");
    assert_eq!(
        (m.time_ms, m.covered_ms, m.rebuilt),
        (ms(TEN), 60_000, false)
    );
    assert_eq!((m.cpu_pct.avg, m.cpu_pct.max), (14.5, 29.0));
    let cargo = &m.processes[0];
    assert!((cargo.cpu_seconds - expected).abs() < 0.006);
    assert_eq!(cargo.peak_cpu_pct, 40.0);
    let ld = MinuteProcess {
        name: "ld".into(),
        starts: 1,
        exits: 1,
        ..MinuteProcess::default()
    };
    assert_eq!(m.processes[1..], [ld]);
}

/// Closing a minute must not lose track of what is running.
#[test]
fn starts_are_counted_across_the_minute_boundary() {
    let mut recorder = Recorder::default();
    let one = || started(1, "sh", 0.0, 1);
    recorder.ingest(&tick(TEN + 58, vec![one()]), None);
    recorder.ingest(&tick(TEN + 60, vec![one(), started(2, "sh", 0.0, 2)]), None);
    let next = recorder.ingest(&tick(TEN + 120, vec![one()]), None);
    let sh = &next.minute.unwrap().processes[0];
    assert_eq!((sh.starts, sh.exits), (1, 0));
}

#[test]
fn averages_count_long_ticks_more() {
    let mut recorder = Recorder::default();
    let mut long = busy(TEN + 8, 100.0);
    long.interval_ms = 6000.0;
    recorder.ingest(&long, None);
    recorder.ingest(&busy(TEN + 10, 20.0), None);
    let m = recorder.ingest(&busy(TEN + 60, 0.0), None).minute.unwrap();
    assert_eq!((m.cpu_pct.avg, m.cpu_pct.max), (8.0, 10.0));
    assert_eq!(m.covered_ms, 8000);
    assert_eq!(m.tiers[0].load_pct.avg, 16.0);
}

#[test]
fn a_restart_mid_minute_uses_the_samples() {
    let dir = Dir::new();
    record(&mut Recorder::default(), &mut writer(&dir.0), TEN, TEN + 40);
    // Killed at :40, back at :44.
    record(
        &mut Recorder::default(),
        &mut writer(&dir.0),
        TEN + 44,
        TEN + 64,
    );
    let minutes = dir.reader().minutes(ms(TEN), ms(TEN + 60)).unwrap();
    assert_eq!(minutes.records.len(), 1);
    let m = &minutes.records[0];
    assert_eq!((m.covered_ms, m.rebuilt), (56_000, true));
    assert_eq!(m.processes[0].name, "cargo");
    assert!((m.processes[0].cpu_seconds - 28.0).abs() < 0.01);
}

#[test]
fn damaged_lines_cost_only_themselves() {
    let dir = Dir::new();
    let samples = "samples-2026-12-21T10.ndjson";
    record(&mut Recorder::default(), &mut writer(&dir.0), TEN, TEN + 6);
    dir.append(samples, b"\xff\xfenot json\n{\"t\":5}\n\n");
    // Killed in the middle of a line.
    dir.append(samples, br#"{"t":17978472060"#);
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!((read.records.len(), read.damaged), (3, 2));

    // The next run starts on a line of its own.
    record(
        &mut Recorder::default(),
        &mut writer(&dir.0),
        TEN + 8,
        TEN + 14,
    );
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!((read.records.len(), read.damaged), (6, 3));
}

#[test]
fn a_newer_format_is_left_alone() {
    let dir = Dir::new();
    record(&mut Recorder::default(), &mut writer(&dir.0), TEN, TEN + 4);
    let newer = br#"{"schema":2,"metron":"9.0.0","chip":"?","tiers":[]}"#;
    dir.append("samples-2026-12-21T10.ndjson", newer);
    dir.append(
        "samples-2026-12-21T10.ndjson",
        b"\n{\"something\":\"else\"}\n",
    );
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!((read.records.len(), read.damaged), (2, 0));
    assert_eq!(read.header, Some(header()));
}

#[test]
fn sleep_and_a_stopped_recorder_are_gaps() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    record(&mut recorder, &mut writer, TEN, TEN + 4);
    record(&mut recorder, &mut writer, TEN + 600, TEN + 604);
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    let times = read.records.iter().map(|s| s.time_ms);
    assert_eq!(gaps(times), [(ms(TEN + 2), ms(TEN + 600))]);
    // Nothing is made up for the minutes in between.
    let minutes = dir.reader().minutes(0, u64::MAX).unwrap().records;
    let times: Vec<u64> = minutes.iter().map(|m| m.time_ms).collect();
    assert_eq!(times, [ms(TEN), ms(TEN + 600)]);
    assert_eq!(gaps([0, 10_000, 20_001]), [(10_000, 20_001)]);
}

#[test]
fn a_clock_set_back_keeps_the_records_in_order() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    record(&mut recorder, &mut writer, TEN, TEN + 6);
    record(&mut recorder, &mut writer, TEN - 120, TEN - 114);
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!(read.records.len(), 6);
    assert!(read.records.is_sorted_by_key(|s| s.time_ms));
    assert_eq!(writer.error(), None);
}

#[test]
fn old_files_go_and_other_files_stay() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    record(&mut recorder, &mut writer, TEN - HOUR, TEN - HOUR + 62);
    record(&mut recorder, &mut writer, TEN, TEN + 62);
    fs::write(dir.0.join("notes.txt"), "mine").unwrap();
    fs::write(dir.0.join("samples-2020.ndjson"), "mine").unwrap();
    // One week and 30 minutes later: 9:00 is too old, 10:00 isn't yet.
    let later = TEN + 7 * DAY + HOUR / 2;
    record(&mut recorder, &mut writer, later, later + 2);
    assert_eq!(
        dir.names(),
        [
            "minutes-2026-12-21.ndjson",
            "notes.txt",
            "samples-2020.ndjson",
            "samples-2026-12-21T10.ndjson",
            "samples-2026-12-28T10.ndjson",
        ]
    );
    // The 21st's minutes go once the whole day is more than a week old.
    let later = TEN + 8 * DAY;
    record(&mut recorder, &mut writer, later, later + 2);
    assert!(!dir.names().contains(&"minutes-2026-12-21.ndjson".into()));
}

#[test]
fn over_the_size_limit_the_oldest_samples_go_first() {
    let dir = Dir::new();
    let mut recorder = Recorder::default();
    for hour in 0..4 {
        let from = TEN + hour * HOUR;
        record(&mut recorder, &mut writer(&dir.0), from, from + 62);
    }
    let size = |name: &str| fs::metadata(dir.0.join(name)).unwrap().len();
    let newest = "samples-2026-12-21T13.ndjson";
    let limits = Limits {
        // Room for the minutes, the newest samples and half an hour file.
        max_bytes: size("minutes-2026-12-21.ndjson") + size(newest) * 5 / 2,
        ..Limits::default()
    };
    let mut writer = Writer::new(&dir.0, header(), limits);
    record(
        &mut recorder,
        &mut writer,
        TEN + 3 * HOUR + 64,
        TEN + 3 * HOUR + 66,
    );
    assert_eq!(
        dir.names(),
        [
            "minutes-2026-12-21.ndjson",
            "samples-2026-12-21T12.ndjson",
            newest
        ]
    );

    // Even with no room at all, the files being written stay.
    let limits = Limits {
        max_bytes: 0,
        ..limits
    };
    let mut writer = Writer::new(&dir.0, header(), limits);
    record(
        &mut recorder,
        &mut writer,
        TEN + 3 * HOUR + 120,
        TEN + 3 * HOUR + 182,
    );
    assert_eq!(dir.names(), ["minutes-2026-12-21.ndjson", newest]);
}

#[test]
fn a_second_recorder_is_refused() {
    let dir = Dir::new();
    assert!(!is_locked(&dir.0));
    assert!(!dir.0.exists()); // looking creates nothing
    let first = lock(&dir.0).unwrap();
    assert!(first.is_some());
    assert!(is_locked(&dir.0));
    assert!(lock(&dir.0).unwrap().is_none());
    drop(first);
    assert!(!is_locked(&dir.0));
    assert!(lock(&dir.0).unwrap().is_some());
}

#[test]
fn a_write_error_pauses_for_a_minute() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    fs::create_dir(&dir.0).unwrap();
    let allow = |mode| fs::set_permissions(&dir.0, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    record(&mut recorder, &mut writer, TEN, TEN + 2);
    assert!(writer.error().unwrap().contains("denied"));

    // Possible again, but not tried before the minute is over.
    allow(0o700);
    record(&mut recorder, &mut writer, TEN + 2, TEN + 60);
    assert!(writer.error().is_some());
    assert!(dir.names().is_empty());
    record(&mut recorder, &mut writer, TEN + 60, TEN + 64);
    assert_eq!(writer.error(), None);
    let read = dir.reader().samples(0, u64::MAX).unwrap();
    assert_eq!(read.records[0].time_ms, ms(TEN + 60));
}

#[test]
fn files_deleted_while_recording_come_back() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    record(&mut recorder, &mut writer, TEN, TEN + 62);
    fs::remove_dir_all(&dir.0).unwrap();
    record(&mut recorder, &mut writer, TEN + 62, TEN + 130);
    assert_eq!(dir.names().len(), 2);
}

#[test]
fn deleting_the_history_spares_other_files() {
    let dir = Dir::new();
    assert!(delete_history(&dir.0).is_ok()); // nothing there
    let held = lock(&dir.0).unwrap();
    record(&mut Recorder::default(), &mut writer(&dir.0), TEN, TEN + 62);
    assert_eq!(
        delete_history(&dir.0).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(dir.names().len(), 3);

    drop(held);
    fs::write(dir.0.join("notes.txt"), "mine").unwrap();
    delete_history(&dir.0).unwrap();
    assert_eq!(dir.names(), ["notes.txt"]);
    fs::remove_file(dir.0.join("notes.txt")).unwrap();
    delete_history(&dir.0).unwrap();
    assert!(!dir.0.exists());
}

#[test]
fn info_gives_size_and_span() {
    let dir = Dir::new();
    assert_eq!(dir.reader().info().unwrap().bytes, 0);
    record(
        &mut Recorder::default(),
        &mut writer(&dir.0),
        TEN + 30,
        TEN + 62,
    );
    let info = dir.reader().info().unwrap();
    // Not 10:00:00, where that minute starts.
    assert_eq!(info.first_ms, Some(ms(TEN + 30)));
    assert_eq!(info.last_ms, Some(ms(TEN + 60)));
    assert!(info.bytes > 1000);
    // Minutes outlive samples on a busy Mac.
    fs::remove_file(dir.0.join("samples-2026-12-21T10.ndjson")).unwrap();
    assert_eq!(dir.reader().info().unwrap().first_ms, Some(ms(TEN)));
}

#[test]
fn spikes_alerts_and_thermal_changes_reach_the_minute() {
    let mut recorder = Recorder::default();
    recorder.set_rules(vec![AlertRule {
        id: "1".into(),
        enabled: true,
        name_match: "cargo".into(),
        threshold_pct: 90.0,
        hold_seconds: 0.0,
        notify: false,
    }]);
    let calm = vec![started(7, "cargo", 1.0, 5)];
    recorder.ingest(&tick(TEN, calm), Some(ThermalState::Nominal));
    let mut hot = started(7, "cargo", 100.0, 5);
    hot.cpu_avg_pct = Some(2.0);
    let rows = vec![hot, started(8, "sh", 0.0, 6)];
    let sample = recorder.ingest(&tick(TEN + 2, rows), Some(ThermalState::Fair));
    let kinds: Vec<_> = sample.sample.events.iter().map(|e| e.kind).collect();
    let (spike, alert, thermal) = (EventKind::Spike, EventKind::Alert, EventKind::Thermal);
    assert_eq!(kinds, [EventKind::Started, spike, alert, thermal]);

    let m = recorder
        .ingest(&tick(TEN + 60, vec![]), None)
        .minute
        .unwrap();
    let events: Vec<_> = m.events.iter().map(|e| e.event(m.time_ms)).collect();
    assert_eq!(
        events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [spike, alert, thermal]
    );
    assert!(events.iter().all(|e| e.time_ms == ms(TEN + 2)));
    assert_eq!(events[2].name, "Thermal state Fair");
    assert_eq!(events[2].detail, "was Nominal");
    assert_eq!(m.thermal, Some(ThermalState::Fair));
}

/// The names in the files are a promise: other programs read them.
#[test]
fn the_format_on_disk() {
    let mut recorder = Recorder::default();
    let sample = recorder
        .ingest(&busy(TEN, 50.0), Some(ThermalState::Nominal))
        .sample;
    assert_eq!(
        serde_json::to_string(&sample).unwrap(),
        r#"{"t":1797847200000,"dt":2000,"cpu":5.0,"user":0.0,"tiers":[{"load":10.0,"mhz":4000,"cap":8.3}],"clusters":[],"thermal":"nominal","procs":[{"pid":7,"start":5,"name":"cargo","cpu":50.0}]}"#
    );
    let minute = recorder.ingest(&busy(TEN + 60, 50.0), None).minute.unwrap();
    assert_eq!(
        serde_json::to_string(&minute).unwrap(),
        r#"{"t":1797847200000,"dt":2000,"cpu":{"avg":5.0,"max":5.0},"tiers":[{"load":{"avg":10.0,"max":10.0},"cap":{"avg":8.3,"max":8.3}}],"thermal":"nominal","procs":[{"name":"cargo","s":1.0,"peak":50.0}]}"#
    );
    assert_eq!(
        serde_json::to_string(&header()).unwrap(),
        r#"{"schema":1,"metron":"0.2.0","chip":"Test","tiers":["Super","Performance"]}"#
    );
}
