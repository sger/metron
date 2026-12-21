//! The Timeline's questions, asked of made-up histories and recordings.

mod common;

use std::fs;

use common::history::{DAY, Dir, HOUR, TEN, busy, header, ms, record, tick, writer};
use common::{read_over, row, started, using};
use metron_model::history::{Moment, Recorder, Timeline, ViewPoint};
use metron_model::{EventKind, InsightRow};
use metron_sampler::record::Session;
use metron_sampler::{DiskInfo, MemoryInfo, NetworkInfo, PowerInfo, Snapshot};

const MIN: u64 = 60;

/// Ticks from `from` until before `to`, with `cpu` deciding cargo's CPU %.
fn fill(dir: &Dir, from: u64, to: u64, cpu: impl Fn(u64) -> f64) {
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (from..to).step_by(2) {
        writer.write(&recorder.ingest(&busy(t, cpu(t)), None));
    }
    assert_eq!(writer.error(), None);
}

fn segments(points: &[ViewPoint]) -> Vec<u32> {
    let mut s: Vec<u32> = points.iter().map(|p| p.segment).collect();
    s.dedup();
    s
}

#[test]
fn an_hour_in_buckets_keeps_averages_and_peaks() {
    let dir = Dir::new();
    // 10 % total CPU, once 90 % for one tick.
    fill(&dir, TEN + 2, TEN + HOUR + 2, |t| {
        if t == TEN + 1000 { 900.0 } else { 100.0 }
    });
    let timeline = Timeline::open(&dir.0);
    let view = timeline.view(ms(TEN), ms(TEN + HOUR), 60).unwrap();
    assert_eq!(view.tiers, header().tiers);
    assert_eq!(view.points.len(), 60);
    assert!(view.gaps.is_empty());
    assert_eq!(segments(&view.points), [0]);
    // A minute each: 29 ticks at 10 % and one at 90 %.
    let p = &view.points[16];
    assert_eq!((p.cpu_pct.avg, p.cpu_pct.max), (12.67, 90.0));
    assert_eq!((p.tiers[0].avg, p.tiers[0].max), (25.33, 180.0));
    assert_eq!(p.time_ms, ms(TEN + 16 * MIN + 30));
    assert!(
        view.points
            .iter()
            .enumerate()
            .all(|(i, p)| i == 16 || p.cpu_pct.max == 10.0)
    );
}

#[test]
fn one_busy_sample_shows_in_a_week() {
    let dir = Dir::new();
    // Six hours of the week, with one busy tick in the middle.
    let busy_at = TEN + 3 * HOUR + 10;
    fill(&dir, TEN, TEN + 6 * HOUR, |t| {
        if t == busy_at { 900.0 } else { 0.0 }
    });
    let from = TEN - 3 * DAY;
    let view = Timeline::open(&dir.0)
        .view(ms(from), ms(from + 7 * DAY), 600)
        .unwrap();
    assert!(view.points.len() < 30);
    let peak = view
        .points
        .iter()
        .max_by(|a, b| a.cpu_pct.max.total_cmp(&b.cpu_pct.max))
        .unwrap();
    assert_eq!(peak.cpu_pct.max, 90.0);
    assert!(peak.time_ms.abs_diff(ms(busy_at)) < ms(20 * MIN));
    // Everything around the six hours is a gap.
    assert_eq!(
        view.gaps,
        [
            (ms(from), ms(TEN)),
            (ms(TEN + 6 * HOUR), ms(from + 7 * DAY))
        ]
    );
}

#[test]
fn a_gap_is_never_bridged() {
    let dir = Dir::new();
    fill(&dir, TEN + 2, TEN + 602, |_| 10.0);
    fill(&dir, TEN + 902, TEN + 1802, |_| 10.0);
    // One bucket for everything would still have to break at the gap.
    let view = Timeline::open(&dir.0)
        .view(ms(TEN), ms(TEN + 1802), 1)
        .unwrap();
    assert_eq!(view.gaps, [(ms(TEN + 600), ms(TEN + 900))]);
    assert_eq!(segments(&view.points), [0, 1]);
    assert_eq!(view.points.len(), 2);
    assert!(view.points[0].time_ms < ms(TEN + 600));
    assert!(view.points[1].time_ms > ms(TEN + 900));
}

#[test]
fn an_empty_or_missing_folder_is_one_gap() {
    let dir = Dir::new();
    let timeline = Timeline::open(&dir.0);
    assert_eq!(timeline.extent().unwrap(), None);
    let view = timeline.view(ms(TEN), ms(TEN + HOUR), 60).unwrap();
    assert!(view.points.is_empty() && view.tiers.is_empty());
    assert_eq!(view.gaps, [(ms(TEN), ms(TEN + HOUR))]);
    assert_eq!(timeline.moment(ms(TEN)).unwrap(), None);
    assert_eq!(timeline.step(ms(TEN), true).unwrap(), None);
    assert_eq!(timeline.step(ms(TEN), false).unwrap(), None);
    assert!(
        timeline
            .totals(ms(TEN), ms(TEN + HOUR))
            .unwrap()
            .rows
            .is_empty()
    );
}

#[test]
fn marks_keep_their_exact_time_at_every_zoom() {
    let dir = Dir::new();
    let spike_at = TEN + 5 * MIN + 14;
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (TEN..TEN + 4 * HOUR).step_by(2) {
        let mut cargo = started(7, "cargo", if t == spike_at { 95.0 } else { 1.0 }, 5);
        cargo.cpu_avg_pct = Some(1.0);
        // "sh" starts once: that isn't a mark.
        let mut rows = vec![cargo];
        if t > TEN + 100 {
            rows.push(row(9, "sh", Some(0.0)));
        }
        writer.write(&recorder.ingest(&tick(t, rows), None));
    }
    let timeline = Timeline::open(&dir.0);
    for hours in [1, 4] {
        let view = timeline.view(ms(TEN), ms(TEN + hours * HOUR), 600).unwrap();
        let events: Vec<_> = view
            .events
            .iter()
            .map(|e| (e.kind, e.time_ms, e.name.as_str()))
            .collect();
        assert_eq!(events, [(EventKind::Spike, ms(spike_at), "cargo")]);
    }
    let Some(Moment::Sample(s)) = timeline.moment(ms(spike_at)).unwrap() else {
        panic!("no sample");
    };
    assert_eq!(
        (s.time_ms, s.processes[0].cpu_pct),
        (ms(spike_at), Some(95.0))
    );
}

#[test]
fn a_moment_is_the_nearest_record_but_never_across_a_gap() {
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 62, |_| 10.0);
    let timeline = Timeline::open(&dir.0);
    let at = |t| timeline.moment(t).unwrap().map(|m| m.time_ms());
    assert_eq!(at(ms(TEN + 20)), Some(ms(TEN + 20)));
    assert_eq!(at(ms(TEN + 20) + 900), Some(ms(TEN + 20)));
    assert_eq!(at(ms(TEN + 20) + 1100), Some(ms(TEN + 22)));
    assert_eq!(at(ms(TEN + 65)), Some(ms(TEN + 60)));
    assert_eq!(at(ms(TEN + 120)), None);
    assert_eq!(at(ms(TEN - 60)), None);
}

#[test]
fn without_samples_a_moment_is_its_minute() {
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 2 * HOUR + 2, |_| 10.0);
    fs::remove_file(dir.0.join("samples-2026-12-21T10.ndjson")).unwrap();
    let timeline = Timeline::open(&dir.0);
    let Some(Moment::Minute(m)) = timeline.moment(ms(TEN + 90)).unwrap() else {
        panic!("not a minute");
    };
    assert_eq!(m.time_ms, ms(TEN + 60));

    // Steps go minute by minute, then sample by sample, and back.
    let step = |t, forward| timeline.step(t, forward).unwrap();
    assert_eq!(step(ms(TEN + 60), true), Some(ms(TEN + 120)));
    assert_eq!(step(ms(TEN + HOUR - 60), true), Some(ms(TEN + HOUR)));
    assert_eq!(step(ms(TEN + HOUR), true), Some(ms(TEN + HOUR + 2)));
    assert_eq!(step(ms(TEN + HOUR), false), Some(ms(TEN + HOUR - 60)));
    assert_eq!(step(ms(TEN), false), None);
    assert_eq!(step(ms(TEN + 2 * HOUR), true), None);
}

#[test]
fn steps_cross_gaps_and_files() {
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 4, |_| 10.0);
    fill(&dir, TEN + 5 * HOUR, TEN + 5 * HOUR + 4, |_| 10.0);
    let timeline = Timeline::open(&dir.0);
    let mut times = vec![ms(TEN)];
    while let Some(t) = timeline.step(*times.last().unwrap(), true).unwrap() {
        times.push(t);
    }
    let later = TEN + 5 * HOUR;
    assert_eq!(times, [ms(TEN), ms(TEN + 2), ms(later), ms(later + 2)]);
    let mut back = vec![ms(later + 2)];
    while let Some(t) = timeline.step(*back.last().unwrap(), false).unwrap() {
        back.push(t);
    }
    back.reverse();
    assert_eq!(back, times);
}

#[test]
fn totals_are_the_sum_of_their_minutes() {
    let dir = Dir::new();
    // 50 % of a core for ten minutes, then 200 % for five.
    fill(&dir, TEN, TEN + 15 * MIN + 2, |t| {
        if t < TEN + 10 * MIN { 50.0 } else { 200.0 }
    });
    let timeline = Timeline::open(&dir.0);
    let seconds = |from: u64, to: u64| {
        let totals = timeline.totals(ms(from), ms(to)).unwrap();
        assert!(!totals.partial);
        assert_eq!(totals.covered_ms, ms(to - from));
        assert_eq!(totals.rows.len(), 1); // restricted "launchd" has no CPU
        totals.rows[0].cpu_seconds
    };
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(near(seconds(TEN, TEN + 10 * MIN), 300.0));
    assert!(near(seconds(TEN + 10 * MIN, TEN + 15 * MIN), 600.0));
    assert!(near(seconds(TEN + 9 * MIN, TEN + 11 * MIN), 150.0));

    let all = timeline.totals(ms(TEN), ms(TEN + 15 * MIN)).unwrap();
    let expected = InsightRow {
        name: "cargo".into(),
        cpu_seconds: all.rows[0].cpu_seconds,
        peak_cpu_pct: 200.0,
        peak_time_ms: Some(ms(TEN + 10 * MIN)),
        ..InsightRow::default()
    };
    assert!(near(expected.cpu_seconds, 900.0));
    assert_eq!(all.rows, [expected]);
}

#[test]
fn a_rebuilt_minute_makes_totals_partial() {
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 90, |_| 50.0);
    let timeline = Timeline::open(&dir.0);
    assert!(!timeline.totals(ms(TEN), ms(TEN + 60)).unwrap().partial);
    assert!(timeline.totals(ms(TEN), ms(TEN + 120)).unwrap().partial);

    // The minute being recorded is always rebuilt. In an hour it can't
    // change the totals enough to mention.
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 30 * MIN + 30, |_| 50.0);
    let timeline = Timeline::open(&dir.0);
    let totals = timeline.totals(ms(TEN), ms(TEN + 31 * MIN)).unwrap();
    assert!(!totals.partial && totals.covered_ms > ms(30 * MIN));
}

#[test]
fn files_that_grow_or_go_are_read_again() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    record(&mut recorder, &mut writer, TEN, TEN + 10);
    let timeline = Timeline::open(&dir.0);
    let count = || {
        timeline
            .view(ms(TEN - 2), ms(TEN + HOUR), 3601)
            .unwrap()
            .points
            .len()
    };
    assert_eq!((count(), count()), (5, 5));
    record(&mut recorder, &mut writer, TEN + 10, TEN + 20);
    assert_eq!(count(), 10);
    assert_eq!(timeline.extent().unwrap(), Some((ms(TEN), ms(TEN + 18))));
    fs::remove_dir_all(&dir.0).unwrap();
    assert_eq!(count(), 0);
}

// MARK: CSV recordings

/// Writes a recording the way `metron record` does.
fn save_csv(dir: &Dir, ticks: &[Snapshot]) -> std::path::PathBuf {
    fs::create_dir_all(&dir.0).unwrap();
    let (system, procs) = (dir.0.join("build.csv"), dir.0.join("build-procs.csv"));
    let mut session = Session::create(&system, Some(&procs), 0.5, ms(TEN)).unwrap();
    for t in ticks {
        session.write(t).unwrap();
    }
    system
}

fn csv_tick(second: u64) -> Snapshot {
    let mut s = busy(second, 60.0);
    s.interval_ms = 1000.0;
    s.processes[0].name = "a \"quoted\", name".into();
    s.processes[0].footprint_bytes = Some(300 << 20);
    s.power = Some(PowerInfo {
        cpu_w: Some(5.0),
        cpu_source: metron_sampler::CpuPowerSource::Estimated,
        cpu_age_ms: 0,
        gpu_w: 1.0,
        ane_w: 0.0,
        ram_w: 0.5,
        chip_w: 7.5,
        system_w: Some(12.0),
    });
    s.memory = Some(MemoryInfo {
        ram_total: 64 << 30,
        ram_used: 16 << 30,
        swap_total: 0,
        swap_used: 0,
        pressure_pct: Some(40),
    });
    s
}

#[test]
fn a_recording_reads_back() {
    let dir = Dir::new();
    let ticks: Vec<_> = (TEN + 1..=TEN + 90).map(csv_tick).collect();
    let timeline = Timeline::open_recording(&save_csv(&dir, &ticks)).unwrap();
    assert_eq!(timeline.extent().unwrap(), Some((ms(TEN), ms(TEN + 90))));
    let view = timeline.view(ms(TEN), ms(TEN + 90), 45).unwrap();
    assert_eq!(view.tiers, ["Super"]);
    assert_eq!(view.points.len(), 45);
    assert!(view.gaps.is_empty() && view.events.is_empty());
    let p = &view.points[0];
    assert_eq!((p.cpu_pct.avg, p.tiers[0].avg), (6.0, 12.0));
    assert_eq!(p.chip_w.unwrap().avg, 7.5);
    assert_eq!(p.pressure_pct.unwrap().avg, 40.0);

    let Some(Moment::Sample(s)) = timeline.moment(ms(TEN + 30)).unwrap() else {
        panic!("no sample");
    };
    assert_eq!(s.processes[0].name, "a \"quoted\", name");
    assert_eq!(s.processes[0].memory_mib, Some(300));
    assert_eq!(s.tiers[0].freq_mhz, Some(4000));
    let watts = s.watts.unwrap();
    assert!(watts.cpu_estimated);
    assert_eq!((watts.cpu, watts.system), (Some(5.0), Some(12.0)));

    let totals = timeline.totals(ms(TEN), ms(TEN + 120)).unwrap();
    assert!(totals.partial); // only processes above the recording's minimum
    assert!((totals.rows[0].cpu_seconds - 54.0).abs() < 0.05);
    assert_eq!(timeline.step(ms(TEN + 1), false).unwrap(), None);
    assert_eq!(timeline.step(ms(TEN + 1), true).unwrap(), Some(ms(TEN + 2)));
}

#[test]
fn a_recording_has_network_disk_and_gpu() {
    let dir = Dir::new();
    let mut s = csv_tick(TEN + 1);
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
    s.process_gpu = read_over(1.0);
    s.process_network = read_over(1.0);
    s.processes[0] = using(s.processes[0].clone(), 50.0, 3000.0, 30.0);
    let timeline = Timeline::open_recording(&save_csv(&dir, &[s])).unwrap();
    let Some(Moment::Sample(s)) = timeline.moment(ms(TEN + 1)).unwrap() else {
        panic!("no sample");
    };
    let (net, disk) = (s.traffic.unwrap(), s.disk.unwrap());
    assert_eq!((net.received, net.sent), (2000, 20));
    assert_eq!((disk.read, disk.written), (1, 4096));
    assert_eq!(s.battery, None);
    let totals = timeline.totals(ms(TEN), ms(TEN + 1)).unwrap();
    let row = &totals.rows[0];
    assert!((row.gpu_seconds - 0.5).abs() < 1e-9);
    assert_eq!((row.received_bytes, row.sent_bytes), (3000, 30));
}

/// `metron record --interval-ms 30000`: far apart, but nothing is missing.
#[test]
fn a_slow_recording_has_no_gaps() {
    let dir = Dir::new();
    let ticks: Vec<_> = (1..=10)
        .map(|i| {
            let mut s = csv_tick(TEN + 30 * i);
            s.interval_ms = 30_000.0;
            s
        })
        .collect();
    let timeline = Timeline::open_recording(&save_csv(&dir, &ticks)).unwrap();
    let view = timeline.view(ms(TEN), ms(TEN + 300), 600).unwrap();
    assert_eq!((view.points.len(), view.gaps.len()), (10, 0));
    // Nor when the range ends between two samples.
    let view = timeline.view(ms(TEN + 5), ms(TEN + 205), 600).unwrap();
    assert_eq!((view.points.len(), view.gaps.len()), (6, 0));
}

#[test]
fn recordings_from_0_1_0_open_too() {
    let dir = Dir::new();
    let ticks: Vec<_> = (TEN + 1..=TEN + 5).map(csv_tick).collect();
    let path = save_csv(&dir, &ticks);
    // 0.1.0 had no capacity, power source or fan columns, nor the last two
    // of the process file.
    for (path, last) in [
        (path.clone(), "restricted"),
        (dir.0.join("build-procs.csv"), "demoted"),
    ] {
        let text = fs::read_to_string(&path).unwrap();
        let header = text.lines().next().unwrap();
        let keep = header.split(',').position(|c| c == last).unwrap() + 1;
        let drop = header.split(',').count() - keep;
        assert!(drop > 0);
        let old: Vec<&str> = text
            .lines()
            .map(|l| l.rsplitn(drop + 1, ',').last().unwrap())
            .collect();
        fs::write(&path, old.join("\n") + "\n").unwrap();
    }
    let timeline = Timeline::open_recording(&path).unwrap();
    let Some(Moment::Sample(s)) = timeline.moment(ms(TEN + 3)).unwrap() else {
        panic!("no sample");
    };
    assert_eq!((s.tiers[0].load_pct, s.tiers[0].capacity_pct), (12.0, None));
    assert_eq!(s.processes.len(), 1);
}

#[test]
fn damaged_and_foreign_csv_files() {
    let dir = Dir::new();
    let ticks: Vec<_> = (TEN + 1..=TEN + 5).map(csv_tick).collect();
    let path = save_csv(&dir, &ticks);
    // Cut in the middle of the last row, and no process file.
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, &text[..text.len() - 40]).unwrap();
    fs::remove_file(dir.0.join("build-procs.csv")).unwrap();
    let timeline = Timeline::open_recording(&path).unwrap();
    assert_eq!(timeline.extent().unwrap(), Some((ms(TEN), ms(TEN + 4))));
    let Some(Moment::Sample(s)) = timeline.moment(ms(TEN + 3)).unwrap() else {
        panic!("no sample");
    };
    assert!(s.processes.is_empty());

    for foreign in ["name,age\nx,3\n", "", "\u{0}\u{1}binary"] {
        fs::write(&path, foreign).unwrap();
        let error = Timeline::open_recording(&path).unwrap_err();
        assert_eq!(error.to_string(), "not a recording made by Metron");
    }
}
