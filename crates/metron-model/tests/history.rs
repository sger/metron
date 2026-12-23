//! The history files: written into a temporary folder and read back. Times
//! come from the made-up snapshots, so nothing waits.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::history::{DAY, Dir, HOUR, TEN, busy, header, ms, record, tick, writer};
use common::{read_over, row, started, using};
use metron_model::history::{
    Away, AwayKind, Limits, Minute, MinuteProcess, Recorder, Sample, Timeline, Writer,
    delete_history, is_locked, lock,
};
use metron_model::{AlertRule, EventKind};
use metron_sampler::{
    BatteryInfo, BatteryState, DiskInfo, FanInfo, MemoryInfo, NetworkInfo, Snapshot, Temps,
    ThermalState,
};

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
            "minutes-2026-12-21.ndjson.gz",
            "minutes-2026-12-22.ndjson",
            "samples-2026-12-21T23.ndjson.gz",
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
    let view = Timeline::open(&dir.0)
        .view(ms(TEN - 2), ms(TEN + 602), 10)
        .unwrap();
    let gap = &view.gaps[..];
    assert!(matches!(gap, [g] if (g.from_ms, g.to_ms) == (ms(TEN + 2), ms(TEN + 598))));
    // Nothing is made up for the minutes in between.
    let minutes = dir.reader().minutes(0, u64::MAX).unwrap().records;
    let times: Vec<u64> = minutes.iter().map(|m| m.time_ms).collect();
    assert_eq!(times, [ms(TEN), ms(TEN + 600)]);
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
            "samples-2026-12-21T10.ndjson.gz",
            "samples-2026-12-28T10.ndjson",
        ]
    );
    // The 21st's minutes and hours stay until the whole day is a month old.
    let has = |name: &str| dir.names().iter().any(|n| n.starts_with(name));
    for (days, stay) in [(30, true), (31, false)] {
        let later = TEN + days * DAY;
        record(&mut recorder, &mut writer, later, later + 182);
        assert_eq!(has("minutes-2026-12-21"), stay, "after {days} days");
        assert_eq!(has("hours-2026-12-21"), stay, "after {days} days");
        assert!(!has("samples-2026-12-21"));
    }
    assert!(has("notes.txt") && has("samples-2020.ndjson"));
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
    let packed = |hour: u64| format!("samples-2026-12-21T{hour}.ndjson.gz");
    let limits = Limits {
        // Room for the minutes, the newest samples (which get a few more
        // bytes below) and one compressed hour.
        max_bytes: size("minutes-2026-12-21.ndjson") + size(newest) + size(&packed(12)) + 500,
        ..Limits::default()
    };
    let last = TEN + 3 * HOUR + 64;
    let mut writer = Writer::new(&dir.0, header(), limits);
    record(&mut recorder, &mut writer, last, last + 2);
    let minutes = "minutes-2026-12-21.ndjson";
    assert_eq!(dir.names(), [minutes, &packed(12), newest]);

    // Even with no room at all, the files being written stay.
    let limits = Limits {
        max_bytes: 0,
        ..limits
    };
    let mut writer = Writer::new(&dir.0, header(), limits);
    record(&mut recorder, &mut writer, last + 56, last + 118);
    assert_eq!(dir.names(), [minutes, newest]);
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

/// A tick with network, disk and battery, and with GPU and network per
/// process over the last ten seconds.
fn everything(second: u64) -> Snapshot {
    let mut train = using(started(7, "python3", 50.0, 5), 12.34, 1000.4, 10.0);
    train.script = Some("secret-project.py".into());
    let mut server = row(1, "WindowServer", None);
    server.gpu_pct = Some(4.0);
    let mut s = tick(second, vec![train, server]);
    s.network = Some(NetworkInfo {
        in_per_s: 2000.0,
        out_per_s: 20.0,
        vpn_in_per_s: 0.0,
        vpn_out_per_s: 0.0,
    });
    s.disk = Some(DiskInfo {
        read_per_s: 1.0,
        written_per_s: 4096.0,
        drives: Vec::new(),
    });
    s.battery = Some(BatteryInfo {
        charge_pct: 71.0,
        state: BatteryState::Discharging,
        plugged_in: false,
        power_w: Some(-10.004),
        minutes_left: None,
        cycles: None,
        temp_c: None,
        max_capacity_pct: None,
    });
    s.process_gpu = read_over(10.0);
    s.process_network = read_over(10.0);
    s
}

#[test]
fn the_format_of_network_disk_battery_and_gpu() {
    let mut recorder = Recorder::default();
    let sample = recorder.ingest(&everything(TEN), None).sample;
    let json = serde_json::to_string(&sample).unwrap();
    assert_eq!(
        json,
        r#"{"t":1797847200000,"dt":2000,"cpu":0.0,"user":0.0,"tiers":[],"clusters":[],"net":{"in":2000,"out":20},"disk":{"r":1,"w":4096},"bat":{"pct":71.0,"w":-10.0},"gdt":10000,"ndt":10000,"procs":[{"pid":7,"start":5,"name":"python3","cpu":50.0,"gpu":12.3,"net":{"in":1000,"out":10}},{"pid":1,"name":"WindowServer","gpu":4.0}]}"#
    );
    assert_eq!(serde_json::from_str::<Sample>(&json).unwrap(), sample);

    let minute = recorder.ingest(&tick(TEN + 60, vec![]), None).minute;
    let json = serde_json::to_string(&minute.unwrap()).unwrap();
    assert_eq!(
        json,
        r#"{"t":1797847200000,"dt":2000,"cpu":{"avg":0.0,"max":0.0},"tiers":[],"net_in":{"avg":2000.0,"max":2000.0},"net_out":{"avg":20.0,"max":20.0},"disk_r":{"avg":1.0,"max":1.0},"disk_w":{"avg":4096.0,"max":4096.0},"bat":{"avg":71.0,"max":71.0},"bat_w":{"avg":-10.0,"max":-10.0},"procs":[{"name":"WindowServer","s":0.0,"peak":0.0,"gpu_s":0.4},{"name":"python3","s":1.0,"peak":50.0,"gpu_s":1.23,"in":10004,"out":100}]}"#
    );
}

/// Lines as 0.2.0's first recorder wrote them.
#[test]
fn older_lines_still_read() {
    let sample: Sample = serde_json::from_str(
        r#"{"t":1797847200000,"dt":2000,"cpu":5.0,"user":0.0,"tiers":[{"load":10.0,"mhz":4000,"cap":8.3}],"clusters":[],"thermal":"nominal","procs":[{"pid":7,"start":5,"name":"cargo","cpu":50.0}]}"#,
    )
    .unwrap();
    assert_eq!(sample.processes[0].cpu_pct, Some(50.0));
    assert_eq!((sample.traffic, sample.gpu_span_ms), (None, None));
    let minute: Minute = serde_json::from_str(
        r#"{"t":1797847200000,"dt":2000,"cpu":{"avg":5.0,"max":5.0},"tiers":[],"procs":[{"name":"cargo","s":1.0,"peak":50.0}]}"#,
    )
    .unwrap();
    assert_eq!(
        (minute.net_in, minute.processes[0].gpu_seconds),
        (None, 0.0)
    );
}

#[test]
fn the_three_busiest_on_gpu_and_network_are_listed_too() {
    let cpu = (1..=12).map(|i| row(i, "cpu", Some(50.0 - f64::from(i))));
    let mut rows: Vec<_> = cpu.collect();
    for i in 0..5 {
        let f = f64::from(i);
        rows.push(using(row(20 + i, "gpu", Some(0.0)), 1.0 + f, 0.0, 0.0));
        rows.push(using(
            row(30 + i, "net", Some(0.0)),
            0.0,
            5000.0,
            5000.0 * f,
        ));
    }
    rows.push(using(row(40, "idle", Some(0.0)), 0.0, 0.0, 0.0));
    rows[0] = using(row(1, "both", Some(49.0)), 90.0, 9e9, 0.0); // not twice
    let sample = Recorder::default().ingest(&tick(TEN, rows), None).sample;
    let pids: Vec<i32> = sample.processes.iter().map(|p| p.pid).collect();
    let cpu: Vec<i32> = (1..=10).collect();
    assert_eq!(
        (&pids[..10], &pids[10..]),
        (&cpu[..], &[24, 23, 34, 33][..])
    );
}

/// Read every ten seconds, so a reading must not count for one tick only.
#[test]
fn a_rebuilt_minute_has_the_same_gpu_time_and_bytes() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for i in 0..30 {
        let mut s = everything(TEN + i * 2);
        if i % 5 != 0 {
            s.process_gpu = None;
            s.process_network = None;
            for p in &mut s.processes {
                (p.gpu_pct, p.net_in_per_s, p.net_out_per_s) = (None, None, None);
            }
        }
        writer.write(&recorder.ingest(&s, None));
    }
    let rebuilt = dir.reader().minutes(0, u64::MAX).unwrap().records;
    let written = recorder.ingest(&tick(TEN + 60, vec![]), None);
    let written = written.minute.unwrap();
    assert!(rebuilt[0].rebuilt);
    assert_eq!(rebuilt[0].net_in, written.net_in);
    let figures = |m: &Minute| -> Vec<(f64, u64, u64)> {
        let rows = m.processes.iter();
        rows.map(|p| (p.gpu_seconds, p.received_bytes, p.sent_bytes))
            .collect()
    };
    assert_eq!(figures(&written), [(2.4, 0, 0), (7.4, 60_024, 600)]);
    // From the rounded figures in the samples.
    assert_eq!(figures(&rebuilt[0]), [(2.4, 0, 0), (7.38, 60_000, 600)]);
}

/// A script's name can say too much to keep it for a week.
#[test]
fn script_names_stay_out_of_the_files() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for second in [TEN, TEN + 60] {
        writer.write(&recorder.ingest(&everything(second), None));
    }
    for name in dir.names() {
        let text = fs::read_to_string(dir.0.join(name)).unwrap();
        assert!(text.contains("python3") && !text.contains("secret-project"));
    }
}

/// New in 0.4.0: memory and the number of processes per name, fans, the GPU's
/// temperature and swap.
#[test]
fn the_format_of_memory_and_sensors() {
    let mut recorder = Recorder::default();
    for (i, mib) in [(0, 300), (1, 500)] {
        let mut idle = started(8, "browser", 0.0, 6);
        idle.footprint_bytes = Some(mib << 20);
        let mut helper = started(9, "browser", 0.0, 7);
        helper.footprint_bytes = Some(100 << 20);
        let mut small = started(10, "small", 0.0, 8);
        small.footprint_bytes = Some(99 << 20);
        // The second one lives for one tick only.
        let rows = if i == 0 {
            vec![idle, helper, small]
        } else {
            vec![idle, small]
        };
        let mut s = tick(TEN + 2 * i, rows);
        s.temps = Some(Temps {
            cpu_c: None,
            gpu_c: Some(41.04),
        });
        s.fans = vec![FanInfo {
            name: "Fan".into(),
            rpm: 1000 + 100 * i as u32,
            max_rpm: None,
        }];
        s.memory = Some(MemoryInfo {
            ram_total: 8 << 30,
            ram_used: 4 << 30,
            swap_total: 0,
            swap_used: 7 << 20,
            pressure_pct: None,
        });
        recorder.ingest(&s, None);
    }
    let minute = recorder.ingest(&tick(TEN + 60, vec![]), None).minute;
    let minute = minute.unwrap();
    let json = serde_json::to_string(&minute).unwrap();
    assert_eq!(
        json,
        r#"{"t":1797847200000,"dt":4000,"cpu":{"avg":0.0,"max":0.0},"tiers":[],"gpu_c":{"avg":41.0,"max":41.0},"rpm":[{"avg":1050.0,"max":1100.0}],"mem":{"avg":4096.0,"max":4096.0},"swap":{"avg":7.0,"max":7.0},"procs":[{"name":"browser","s":0.0,"peak":0.0,"exits":1,"mem":{"avg":450.0,"max":500.0},"n":2}]}"#
    );
    assert_eq!(serde_json::from_str::<Minute>(&json).unwrap(), minute);
    let header = header().with_cores(15);
    assert_eq!(
        serde_json::to_string(&header).unwrap(),
        r#"{"schema":1,"metron":"0.2.0","chip":"Test","tiers":["Super","Performance"],"cores":15}"#
    );
}

/// New in 0.4.0: why there is time without records, what each name read from
/// and wrote to the drives, and the battery's power.
#[test]
fn the_format_of_reasons_and_disk_use() {
    let mut recorder = Recorder::default();
    let writes = |bytes: f64| {
        let mut p = started(7, "backup", 0.0, 5);
        p.disk_read_per_s = Some(2048.0);
        p.disk_written_per_s = Some(bytes);
        // Too little to be listed for it.
        let mut quiet = started(8, "quiet", 0.0, 5);
        quiet.disk_written_per_s = Some(4096.0);
        vec![p, quiet]
    };
    recorder.was_away([Away {
        kind: AwayKind::Asleep,
        from_ms: ms(TEN - 900),
        to_ms: ms(TEN - 2),
    }]);
    let sample = recorder.ingest(&tick(TEN, writes(1e6)), None).sample;
    let json = serde_json::to_string(&sample).unwrap();
    assert_eq!(
        json,
        r#"{"t":1797847200000,"dt":2000,"away":[{"why":"asleep","from":1797846300000,"to":1797847198000}],"cpu":0.0,"user":0.0,"tiers":[],"clusters":[]}"#
    );
    assert_eq!(serde_json::from_str::<Sample>(&json).unwrap(), sample);

    let mut s = tick(TEN + 2, writes(3e6));
    s.battery = everything(TEN).battery;
    let next = recorder.ingest(&s, None).sample;
    assert_eq!(next.away, [], "said once");
    let minute = recorder.ingest(&tick(TEN + 60, vec![]), None).minute;
    let minute = minute.unwrap();
    let json = serde_json::to_string(&minute).unwrap();
    assert_eq!(
        json,
        r#"{"t":1797847200000,"dt":4000,"away":[{"why":"asleep","from":1797846300000,"to":1797847198000}],"cpu":{"avg":0.0,"max":0.0},"tiers":[],"bat":{"avg":71.0,"max":71.0},"bat_w":{"avg":-10.0,"max":-10.0},"procs":[{"name":"backup","s":0.0,"peak":0.0,"rd":8,"wr":7813}]}"#
    );
    assert_eq!(serde_json::from_str::<Minute>(&json).unwrap(), minute);
}

/// The totals of a time know it, from minutes and from hours.
#[test]
fn disk_use_adds_up() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (TEN..TEN + 2 * HOUR).step_by(2) {
        let mut p = started(7, "backup", 1.0, 5);
        p.disk_written_per_s = Some(5e9);
        writer.write(&recorder.ingest(&tick(t, vec![p]), None));
    }
    // The next day the first one is finished.
    record(&mut recorder, &mut writer, TEN + DAY, TEN + DAY + 600);
    let timeline = Timeline::open(&dir.0);
    let from = ms(TEN);
    for days in [1, 20] {
        let totals = timeline.totals(from, from + ms(days * DAY)).unwrap();
        let backup = totals.rows.iter().find(|r| r.name == "backup").unwrap();
        assert_eq!(backup.read_bytes, 0);
        // 36 TB; every minute is rounded to KiB.
        let expected = 5_000_000_000 * 2 * HOUR;
        assert!(backup.written_bytes.abs_diff(expected) <= 120 * 512);
    }
}
