//! The Timeline's questions, asked of made-up histories and recordings.

mod common;

use std::fs;

use common::history::{DAY, Dir, HOUR, TEN, busy, header, ms, record, tick, writer};
use common::{read_over, row, started, using};
use metron_model::history::{
    Away, AwayKind, Figure, LinePoint, Moment, Recorder, Timeline, View, ViewPoint,
};
use metron_model::{EventKind, InsightRow};
use metron_sampler::record::Session;
use metron_sampler::{DiskInfo, MemoryInfo, NetworkInfo, PowerInfo, ProcessRow, Snapshot};

const MIN: u64 = 60;

/// Ticks from `from` until before `to`, with `cpu` deciding cargo's CPU %.
fn fill(dir: &Dir, from: u64, to: u64, cpu: impl Fn(u64) -> f64) {
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (from..to).step_by(2) {
        writer.write(&recorder.ingest(&busy(t, cpu(t)), None));
    }
    assert_eq!(writer.error(), None);
}

/// The gaps, from and to.
fn times(view: &View) -> Vec<(u64, u64)> {
    view.gaps.iter().map(|g| (g.from_ms, g.to_ms)).collect()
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
        times(&view),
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
    assert_eq!(times(&view), [(ms(TEN + 600), ms(TEN + 900))]);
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
    assert_eq!(times(&view), [(ms(TEN), ms(TEN + HOUR))]);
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
    fs::remove_file(dir.0.join("samples-2026-12-21T10.ndjson.gz")).unwrap();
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

/// Samples are deleted after a week, minutes after a month.
#[test]
fn without_samples_an_hour_is_drawn_from_its_minutes() {
    let dir = Dir::new();
    fill(&dir, TEN, TEN + 2 * HOUR + 2, |_| 10.0);
    fs::remove_file(dir.0.join("samples-2026-12-21T10.ndjson.gz")).unwrap();
    let timeline = Timeline::open(&dir.0);
    let names = ["cargo".to_owned()];
    let count = |from, to| {
        let view = timeline.view(ms(from), ms(to), 600).unwrap();
        let lines = timeline.process_lines(&names, Figure::Cpu, ms(from), ms(to), 600);
        assert_eq!(view.gaps, [], "{from}");
        let points = lines.unwrap()[0].points.len();
        assert_eq!(points, view.points.len());
        points
    };
    assert_eq!(count(TEN, TEN + HOUR), 60);
    // Partly deleted.
    assert_eq!(count(TEN + 1800, TEN + 5400), 60);
    assert_eq!(count(TEN + HOUR, TEN + 2 * HOUR), 600);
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

// MARK: Lines of single processes

/// Ticks from `from` until before `to` with whatever `processes` says.
fn fill_with(dir: &Dir, from: u64, to: u64, processes: impl Fn(u64) -> Vec<ProcessRow>) {
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (from..to).step_by(2) {
        writer.write(&recorder.ingest(&tick(t, processes(t)), None));
    }
    assert_eq!(writer.error(), None);
}

/// One name's line.
fn line(
    t: &Timeline,
    name: &str,
    figure: Figure,
    (from, to): (u64, u64),
    n: u32,
) -> Vec<LinePoint> {
    let names = [name.to_owned()];
    let mut lines = t
        .process_lines(&names, figure, ms(from), ms(to), n)
        .unwrap();
    assert_eq!((lines.len(), lines[0].name.as_str()), (1, name));
    lines.remove(0).points
}

fn averages(points: &[LinePoint]) -> Vec<f64> {
    points.iter().map(|p| p.value.avg).collect()
}

#[test]
fn a_line_adds_up_a_name_in_the_views_buckets() {
    let dir = Dir::new();
    // Two of the same name, once busy for one tick.
    fill_with(&dir, TEN + 2, TEN + HOUR + 2, |t| {
        let cpu = if t == TEN + 1000 { 300.0 } else { 20.0 };
        vec![started(7, "cargo", cpu, 5), started(8, "cargo", 10.0, 5)]
    });
    let t = Timeline::open(&dir.0);
    let points = line(&t, "cargo", Figure::Cpu, (TEN, TEN + HOUR), 60);
    let view = t.view(ms(TEN), ms(TEN + HOUR), 60).unwrap();
    let times = |p: &[LinePoint]| p.iter().map(|p| p.time_ms).collect::<Vec<_>>();
    let expected: Vec<_> = view.points.iter().map(|p| p.time_ms).collect();
    assert_eq!(times(&points), expected);
    assert!(points.iter().all(|p| p.segment == 0));
    let busy = points[16].value;
    assert_eq!((busy.avg, busy.max), (39.33, 310.0));
    assert_eq!((points[0].value.avg, points[0].value.max), (30.0, 30.0));
}

/// Idle, a process drops off the list. That is only a gap when the list was
/// full: then nobody knows what it used.
#[test]
fn an_unlisted_process_is_zero_or_a_gap() {
    let dir = Dir::new();
    let listed = |t: u64| (t - TEN) % 600 < 300;
    fill_with(&dir, TEN + 2, TEN + 1202, |t| {
        let crowd = if t > TEN + 600 { 10 } else { 3 };
        let mut rows: Vec<_> = (0..crowd)
            .map(|i| started(100 + i, &format!("busy{i}"), 50.0, 5))
            .collect();
        rows.push(started(
            7,
            "cargo",
            if listed(t - 2) { 80.0 } else { 0.1 },
            5,
        ));
        rows
    });
    let t = Timeline::open(&dir.0);
    // Five minutes each: busy, idle on a short list, busy, off a full list.
    let points = line(&t, "cargo", Figure::Cpu, (TEN, TEN + 1200), 4);
    assert_eq!(averages(&points), [80.0, 0.0, 80.0]);
    assert!(points.iter().all(|p| p.segment == 0));

    // A bucket that is only partly known counts the rest as the most it can
    // have been.
    let points = line(&t, "cargo", Figure::Cpu, (TEN + 600, TEN + 1200), 1);
    assert_eq!(averages(&points), [65.0]);
    // A gap in the middle breaks the line.
    fill_with(&dir, TEN + 1202, TEN + 1502, |_| {
        vec![started(7, "cargo", 80.0, 5)]
    });
    let points = line(&t, "cargo", Figure::Cpu, (TEN, TEN + 1500), 5);
    assert_eq!(averages(&points), [80.0, 0.0, 80.0, 80.0]);
    let segments: Vec<_> = points.iter().map(|p| p.segment).collect();
    assert_eq!(segments, [0, 0, 0, 1]);
}

#[test]
fn beyond_three_hours_lines_come_from_minutes() {
    let dir = Dir::new();
    // Cargo runs for the first hour only; the Mac sleeps for the third.
    let rows = |t: u64| {
        let mut rows = vec![started(9, "zsh", 1.0, 5)];
        if t < TEN + HOUR {
            rows.push(started(7, "cargo", 200.0, 5));
        }
        rows
    };
    fill_with(&dir, TEN, TEN + 2 * HOUR, rows);
    fill_with(&dir, TEN + 3 * HOUR, TEN + 4 * HOUR + 2, rows);
    let t = Timeline::open(&dir.0);
    let points = line(&t, "cargo", Figure::Cpu, (TEN, TEN + 4 * HOUR), 4);
    // A written minute lists everyone, so not in it is 0.
    let found: Vec<_> = points
        .iter()
        .map(|p| (p.value.avg.round(), p.segment))
        .collect();
    assert_eq!(found, [(200.0, 0), (0.0, 0), (0.0, 1)]);
    // Samples tell the same story, but for the last one of the hour.
    let short = line(&t, "cargo", Figure::Cpu, (TEN, TEN + 2 * HOUR), 2);
    assert_eq!(averages(&short), [199.89, 0.0]);
}

/// GPU and network are read every ten seconds. The records between two
/// readings say nothing about them and must not break the line.
#[test]
fn gpu_and_network_lines_cover_the_time_between_readings() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for t in (TEN + 2..=TEN + 300).step_by(2) {
        let mut row = started(7, "Safari", 5.0, 5);
        let mut s = tick(t, Vec::new());
        if (t - TEN).is_multiple_of(10) {
            row = using(row, 40.0, 50_000.0, 1000.0);
            (s.process_gpu, s.process_network) = (read_over(10.0), read_over(10.0));
        }
        s.processes = vec![row, using(row_of_root(), 25.0, 0.0, 0.0)];
        s.processes[1].net_in_per_s = None;
        s.processes[1].net_out_per_s = None;
        writer.write(&recorder.ingest(&s, None));
    }
    let t = Timeline::open(&dir.0);
    let range = (TEN, TEN + 300);
    let gpu = line(&t, "Safari", Figure::Gpu, range, 100);
    assert_eq!(gpu.len(), 30);
    assert!(gpu.iter().all(|p| p.segment == 0 && p.value.avg == 40.0));
    let network = line(&t, "Safari", Figure::Network, range, 100);
    assert!(network.iter().all(|p| p.value.avg == 51_000.0));
    // macOS says what the window server does on the GPU, but not its CPU.
    assert_eq!(line(&t, "WindowServer", Figure::Gpu, range, 100).len(), 30);
    for figure in [Figure::Cpu, Figure::Network] {
        assert!(line(&t, "WindowServer", figure, range, 100).is_empty());
    }
    assert!(line(&t, "nobody", Figure::Cpu, range, 100).is_empty());
}

fn row_of_root() -> ProcessRow {
    row(88, "WindowServer", None)
}

#[test]
fn an_alerts_pattern_finds_the_names_it_meant() {
    let dir = Dir::new();
    fill_with(&dir, TEN, TEN + 62, |_| {
        vec![
            started(7, "cargo", 20.0, 5),
            started(8, "cargo-clippy", 60.0, 5),
            started(9, "Safari", 90.0, 5),
            started(10, "cargo", 50.0, 5),
        ]
    });
    let t = Timeline::open(&dir.0);
    let names = |pattern, at| t.names_matching(pattern, at).unwrap();
    assert_eq!(names("CARGO*", ms(TEN + 20)), ["cargo", "cargo-clippy"]);
    assert_eq!(names("cargo", ms(TEN + 20)), ["cargo"]);
    assert!(names("cargo", ms(TEN + 900)).is_empty());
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
    let view = timeline.view(ms(TEN), ms(TEN + 1), 1).unwrap();
    assert_eq!(view.points[0].traffic.unwrap().avg, 2020.0);
    let totals = timeline.totals(ms(TEN), ms(TEN + 1)).unwrap();
    let row = &totals.rows[0];
    assert!((row.gpu_seconds - 0.5).abs() < 1e-9);
    assert_eq!((row.received_bytes, row.sent_bytes), (3000, 30));
}

/// The file lists every process above a limit the user chose.
#[test]
fn lines_of_a_recording() {
    let tick = |t: u64, floor: f64| {
        let mut s = csv_tick(t);
        s.processes = vec![started(8, "steady", floor, 5)];
        if t <= TEN + 30 || t > TEN + 60 {
            s.processes.push(started(7, "cargo", 80.0, 5));
        }
        s
    };
    let points = |floor| {
        let dir = Dir::new();
        let ticks: Vec<_> = (TEN + 1..=TEN + 90).map(|t| tick(t, floor)).collect();
        let t = Timeline::open_recording(&save_csv(&dir, &ticks)).unwrap();
        assert!(line(&t, "cargo", Figure::Gpu, (TEN, TEN + 90), 3).is_empty());
        let points = line(&t, "cargo", Figure::Cpu, (TEN, TEN + 90), 3);
        points
            .iter()
            .map(|p| (p.value.avg, p.segment))
            .collect::<Vec<_>>()
    };
    assert_eq!(points(0.6), [(80.0, 0), (0.0, 0), (80.0, 0)]);
    // From 50 % on, "not listed" says little.
    assert_eq!(points(50.0), [(80.0, 0), (80.0, 1)]);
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

/// Beyond eight days everything comes from hours; they must tell the same as
/// the minutes they were made of.
#[test]
fn a_month_by_the_hour_says_what_its_minutes_say() {
    let dir = Dir::new();
    let gap = TEN + 2 * HOUR + 10 * MIN;
    fill(&dir, TEN + 2, gap + 2, |t| (t / 60 % 50) as f64 * 4.0);
    fill(&dir, gap + 30 * MIN, TEN + 5 * HOUR, |t| {
        if t == TEN + 4 * HOUR + 1000 {
            900.0
        } else {
            50.0
        }
    });
    let timeline = Timeline::open(&dir.0);
    let (day, month) = (TEN - 10 * HOUR, TEN - 20 * DAY);
    let end = day + DAY;

    // To the minute, although neither end is a whole hour.
    let (first, last) = (TEN + 61 * MIN, TEN + 4 * HOUR + 20 * MIN);
    let short = timeline.totals(ms(first), ms(last)).unwrap();
    let early = timeline.totals(ms(first - 9 * DAY), ms(first)).unwrap();
    let long = timeline.totals(ms(first - 9 * DAY), ms(last)).unwrap();
    assert_eq!(long.covered_ms - early.covered_ms, short.covered_ms);
    let cpu = |t: &metron_model::history::Totals| t.rows[0].cpu_seconds;
    assert!((cpu(&long) - cpu(&early) - cpu(&short)).abs() < 0.05);
    let peak = timeline.totals(ms(month), ms(end)).unwrap().rows[0].clone();
    assert_eq!(peak.peak_cpu_pct, 900.0);
    let minute = TEN + 4 * HOUR + 960;
    assert_eq!(peak.peak_time_ms, Some(ms(minute)));

    let view = timeline.view(ms(month), ms(end), 600).unwrap();
    assert_eq!(view.tiers, header().tiers);
    let max = |points: &[ViewPoint]| points.iter().map(|p| p.cpu_pct.max).fold(0.0, f64::max);
    assert_eq!(max(&view.points), 90.0);
    // The gap in the middle of an hour is still one, to the minute.
    let expected = [
        (ms(month), ms(TEN)),
        (ms(gap + MIN), ms(gap + 30 * MIN)),
        (ms(TEN + 5 * HOUR), ms(end)),
    ];
    assert_eq!(times(&view), expected);

    let names = ["cargo".to_owned()];
    let lines = timeline.process_lines(&names, Figure::Cpu, ms(month), ms(end), 600);
    let line = &lines.unwrap()[0];
    let highest = line.points.iter().map(|p| p.value.max).fold(0.0, f64::max);
    assert_eq!(highest, 900.0);
}

/// Records from `from` until before `to`, after a time with this reason.
fn after(dir: &Dir, away: Option<(AwayKind, u64, u64)>, from: u64, to: u64) {
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    recorder.was_away(away.map(|(kind, from, to)| Away {
        kind,
        from_ms: ms(from),
        to_ms: ms(to),
    }));
    for t in (from..to).step_by(2) {
        writer.write(&recorder.ingest(&busy(t, 50.0), None));
    }
    assert_eq!(writer.error(), None);
}

/// Each gap's reason, and from and to in seconds after ten.
fn reasons(view: &View) -> Vec<(Option<AwayKind>, u64, u64)> {
    let gap = |g: &metron_model::history::Gap| {
        let at = |ms: u64| ms / 1000 - TEN;
        (g.away.map(|a| a.kind), at(g.from_ms), at(g.to_ms))
    };
    view.gaps.iter().map(gap).collect()
}

/// From samples, minutes and hours alike.
#[test]
fn gaps_know_why() {
    use AwayKind::{Asleep, Off};
    let dir = Dir::new();
    let nap = (Asleep, TEN + 25 * MIN + 28, TEN + 50 * MIN + 28);
    let night = (Off, TEN + 4 * HOUR - 2, TEN + 20 * HOUR - 2);
    after(&dir, None, TEN + 2, TEN + 25 * MIN + 30);
    after(&dir, Some(nap), nap.2 + 2, night.1 + 2);
    after(
        &dir,
        Some(night),
        TEN + 20 * HOUR,
        TEN + 20 * HOUR + 20 * MIN,
    );
    // The next day, so the first one gets its hours.
    after(&dir, None, TEN + 40 * HOUR, TEN + 42 * HOUR);
    let timeline = Timeline::open(&dir.0);
    let view = |from: u64, to: u64| timeline.view(ms(from), ms(to), 600).unwrap();

    let hour = view(TEN + 2, TEN + 3602);
    assert_eq!(
        reasons(&hour),
        [(Some(Asleep), 25 * MIN + 28, 50 * MIN + 28)]
    );
    // Whole minutes around it, and one that nobody explained.
    let expected = [
        (Some(Asleep), 26 * MIN, 50 * MIN),
        (Some(Off), 4 * HOUR, 20 * HOUR),
        (None, 20 * HOUR + 20 * MIN, 24 * HOUR),
    ];
    assert_eq!(reasons(&view(TEN, TEN + DAY)), expected);
    let month = view(TEN - 9 * DAY + 42 * HOUR, TEN + 42 * HOUR);
    let found = reasons_from(&month);
    assert_eq!(found, [Some(Asleep), Some(Off), None]);

    // The view ends before anybody could tell why.
    let evening = view(TEN + 3 * HOUR, TEN + 5 * HOUR);
    assert_eq!(reasons(&evening), [(Some(Off), 4 * HOUR - 2, 5 * HOUR)]);
    assert_eq!(evening.gaps[0].away.unwrap().to_ms, ms(night.2));
    // Nothing but the gap.
    let inside = view(TEN + 6 * HOUR, TEN + 15 * HOUR);
    assert!(inside.points.is_empty());
    assert_eq!(reasons(&inside), [(Some(Off), 6 * HOUR, 15 * HOUR)]);
}

/// Without the time before the first record.
fn reasons_from(view: &View) -> Vec<Option<AwayKind>> {
    let known = view.gaps.iter().filter(|g| g.from_ms > ms(TEN));
    known.map(|g| g.away.map(|a| a.kind)).collect()
}

#[test]
fn a_gap_can_have_two_reasons() {
    use AwayKind::{Off, Stopped};
    let dir = Dir::new();
    after(&dir, None, TEN + 2, TEN + 602);
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    let away = |kind, from, to| Away {
        kind,
        from_ms: ms(TEN + from),
        to_ms: ms(TEN + to),
    };
    recorder.was_away([away(Off, 600, 1200), away(Stopped, 1200, 2400)]);
    writer.write(&recorder.ingest(&busy(TEN + 2402, 1.0), None));
    let view = Timeline::open(&dir.0)
        .view(ms(TEN), ms(TEN + 2402), 600)
        .unwrap();
    assert_eq!(
        reasons(&view),
        [(Some(Off), 600, 1200), (Some(Stopped), 1200, 2400)]
    );
}

/// The figures that only the graphs of the whole Mac show, and the lines of a
/// program that holds memory and writes, at every length.
#[test]
fn memory_disk_heat_and_battery() {
    let dir = Dir::new();
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    let from = TEN + 14 * HOUR;
    for t in (from..from + 26 * HOUR).step_by(2) {
        let mut s = busy(t, 50.0);
        // Idle, so no sample lists it.
        let mut holder = started(9, "holder", 0.0, 5);
        holder.footprint_bytes = Some(3 << 30);
        holder.disk_written_per_s = Some(1_048_576.0);
        s.processes.push(holder);
        s.memory = Some(MemoryInfo {
            ram_total: 48 << 30,
            ram_used: 20 << 30,
            swap_total: 1 << 30,
            swap_used: 1 << 30,
            pressure_pct: Some(40),
        });
        s.disk = Some(DiskInfo {
            read_per_s: 4096.0,
            written_per_s: 1_048_576.0,
            drives: vec![],
        });
        s.temps = Some(metron_sampler::Temps {
            cpu_c: Some(71.0),
            gpu_c: Some(55.0),
        });
        let fan = |rpm| metron_sampler::FanInfo {
            name: "Fan".into(),
            rpm,
            max_rpm: None,
        };
        s.fans = vec![fan(1000), fan(1200)];
        writer.write(&recorder.ingest(&s, None));
    }
    let timeline = Timeline::open(&dir.0);
    let names = ["holder".to_owned()];
    for (start, end) in [
        (from + HOUR, from + 2 * HOUR),
        (from, from + 26 * HOUR),
        (from - 9 * DAY, from + 20 * HOUR),
    ] {
        let (start, end) = (ms(start), ms(end));
        let view = timeline.view(start, end, 600).unwrap();
        let p = &view.points[0];
        let of = |m: Option<metron_model::history::Mean>| m.map(|m| m.avg);
        assert_eq!(of(p.memory), Some(f64::from(20 << 10) * 1_048_576.0));
        assert_eq!(of(p.swap), Some(1_073_741_824.0));
        assert_eq!(of(p.disk_read), Some(4096.0));
        assert_eq!(of(p.disk_written), Some(1_048_576.0));
        assert_eq!((of(p.cpu_c), of(p.gpu_c)), (Some(71.0), Some(55.0)));
        assert_eq!(of(p.fan_rpm), Some(1200.0));
        assert_eq!((p.battery_pct, p.battery_w), (None, None));

        let line = |figure| {
            let mut lines = timeline.process_lines(&names, figure, start, end, 600);
            lines.as_mut().unwrap().remove(0).points
        };
        for (figure, expected) in [
            (Figure::Memory, 3.0 * 1_073_741_824.0),
            (Figure::Disk, 1_048_576.0),
        ] {
            let points = line(figure);
            assert!(!points.is_empty(), "{figure:?}");
            let is_right = |p: &LinePoint| (p.value.avg - expected).abs() < 1.0;
            assert!(points.iter().all(is_right), "{figure:?} {:?}", points[0]);
        }
        assert!(line(Figure::Heat).is_empty());
    }
}
