//! What the inspector says about a process and an app.

mod common;

use common::{List, app, child, row};
use metron_sampler::record::Summary;
use metron_sampler::{ProcessRow, QosClass, QosTimes};
use metron_view::Clock;
use metron_view::events::recorded;
use metron_view::inspector::{ancestors, busiest_of_app, figures, qos_shares, started};
use metron_view::list::{Layout, Query, app_row_id};

/// The figures of the Swift app's picture.
fn renderer() -> ProcessRow {
    ProcessRow {
        ppid: Some(2101),
        cpu_pct: Some(29.7),
        cpu_avg_pct: Some(46.0),
        cpu_time_ns: Some(8_086_340_000_000),
        top_tier_cpu_pct: Some(26.7),
        top_tier_time_ns: Some(7_277_706_000_000),
        gpu_pct: Some(0.0),
        threads: Some(24),
        footprint_bytes: Some(918 << 20),
        neural_bytes: Some(0),
        net_in_per_s: Some(0.0),
        net_out_per_s: Some(0.0),
        disk_read: Some(918 << 21),
        disk_written: Some(918 << 19),
        disk_read_per_s: Some(1_377_000.0),
        disk_written_per_s: Some(367_200.0),
        wakeups: Some(120_000),
        wakeups_per_s: Some(72.0),
        energy_nj: Some(16_172_680_000_000),
        power_w: Some(0.6234),
        qos: Some(QosClass::UserInitiated),
        nice: Some(0),
        demoted: Some(false),
        ..row(2140, "Orbit Helper", 29.7)
    }
}

fn lines(figures: &[(String, String)]) -> Vec<String> {
    let line = |(name, value): &(String, String)| format!("{name}: {value}");
    figures.iter().map(line).collect()
}

#[test]
fn every_figure_of_a_process() {
    let all = figures(&renderer(), Some("Orbit"), Some("Super"));
    assert_eq!(
        lines(&all),
        [
            "CPU: 29.7%",
            "CPU avg (60 s): 46.0%",
            "CPU time: 2:14:46.34",
            "On Super: 26.7% now · 90% of its CPU time",
            "GPU: 0.0%",
            "Threads: 24",
            "Memory: 918.0 MB",
            "Network: ↓ 0 · ↑ 0",
            "Disk read: 1.3 MB/s · 1.8 GB total",
            "Disk written: 358.6 KB/s · 459.0 MB total",
            "Wakeups: 72/s · 120000 total",
            "Energy: 623 mW · 16172.7 J total",
            "QoS: Initiated",
            "Nice: 0",
            "In background: No",
            "App: Orbit",
            "Parent PID: 2101",
        ]
    );
}

#[test]
fn what_is_missing_says_so_and_what_does_not_apply_is_left_out() {
    // Without a second tier, and with no figure at all.
    let hidden = lines(&figures(&row(160, "WindowServer", None), None, None));
    assert_eq!(hidden.len(), 14);
    assert!(hidden.iter().all(|l| l.ends_with(": —")), "{hidden:?}");
    let neural = ProcessRow {
        pid: -5,
        neural_bytes: Some(38 << 20),
        ..renderer()
    };
    let app = lines(&figures(&neural, None, None));
    assert!(app.contains(&"Neural Engine: 38.0 MB".to_owned()));
    for name in ["QoS", "Nice", "In background", "App"] {
        assert!(!app.iter().any(|l| l.starts_with(&format!("{name}:"))));
    }
}

#[test]
fn when_it_started() {
    let mut row = renderer();
    let clock = Clock {
        is_12_hour: true,
        month_first: true,
        ..Clock::default()
    };
    assert_eq!(started(&row, Some(5), &clock), None);
    // 14 Jan 2026, 9:55:01 UTC.
    let start = 1_768_384_501_000;
    row.start_time_ms = Some(start);
    let text = started(&row, Some(start + 86_700_000), &clock).unwrap();
    assert_eq!(
        text,
        "Started Jan 14, 2026 at 9:55:01\u{202f}AM · running 1 d 0 h"
    );
    let ended = started(&row, None, &Clock::default()).unwrap();
    assert_eq!(ended, "Started 14 Jan 2026 at 9:55:01");
    assert_eq!(Clock::default().file_stamp(start), "2026-01-14-095501");
    let american = Clock {
        is_12_hour: true,
        month_first: true,
        ..Clock::default()
    };
    let text = "Jan 14, 2026 at 9:55\u{202f}AM";
    assert_eq!(american.date_and_time(start), text);
    assert_eq!(Clock::default().date_and_time(start), "14 Jan 2026 at 9:55");
}

#[test]
fn qos_leaves_out_what_was_never_used() {
    let times = QosTimes {
        user_initiated: 412_000_000_000,
        default: 96_500_000_000,
        utility: 38_200_000_000,
        background: 1_900_000_000,
        ..QosTimes::default()
    };
    let shares = qos_shares(&times);
    let texts: Vec<String> = shares
        .iter()
        .map(|s| format!("{} {} {}", s.name, s.percent, s.time))
        .collect();
    assert_eq!(
        texts,
        [
            "Initiated 75% 6:52.00",
            "Default 18% 1:36.50",
            "Utility 7% 0:38.20",
            "Background <1% 0:01.90"
        ]
    );
    assert!((shares.iter().map(|s| s.share).sum::<f64>() - 1.0).abs() < 1e-9);
    assert!(qos_shares(&QosTimes::default()).is_empty());
}

#[test]
fn parents_up_to_the_root() {
    let rows = vec![
        row(1, "launchd", 0.),
        child(1, row(10, "shell", 0.)),
        child(10, row(11, "build", 0.)),
        child(31, row(30, "one", 0.)),
        child(30, row(31, "other", 0.)),
        child(99, row(40, "orphan", 0.)),
    ];
    let list = List::of(&rows);
    let list = list.arrange(&Query::default());
    let above = |pid| -> Vec<i32> {
        let row = list.row(pid).unwrap();
        ancestors(row, &list).iter().map(|r| r.pid).collect()
    };
    assert_eq!(above(11), [10, 1]);
    assert_eq!(above(1), [0; 0]);
    assert_eq!(above(30), [31], "a cycle ends");
    assert_eq!(above(40), [0; 0]);
}

#[test]
fn an_app_lists_its_ten_busiest() {
    let of_app = |pid, cpu: f64| ProcessRow {
        app_id: Some(7),
        ..row(pid, "helper", cpu)
    };
    let mut rows: Vec<_> = (1..=12)
        .map(|pid| of_app(pid, f64::from(pid % 4)))
        .collect();
    rows.push(row(50, "another", 90.));
    let mut list = List::of(&rows);
    list.apps = vec![app(7, "Orbit")];
    let query = Query {
        layout: Layout::Apps,
        ..Query::default()
    };
    let list = list.arrange(&query);
    let pids: Vec<i32> = busiest_of_app(app_row_id(7), &list)
        .iter()
        .map(|r| r.pid)
        .collect();
    assert_eq!(pids, [3, 7, 11, 2, 6, 10, 1, 5, 9, 4]);
}

#[test]
fn a_recording_in_one_line() {
    let summary = Summary {
        rows: 80,
        seconds: 80.2,
        cpu_avg_pct: Some(34.04),
        chip_avg_w: Some(14.6),
        energy_j: Some(1168.4),
        ..Summary::default()
    };
    assert_eq!(
        recorded(&summary, None),
        "80 rows over 1 m 20 s · CPU avg 34.0% · chip avg 14.6 W · 1168 J"
    );
    assert_eq!(
        recorded(&Summary::default(), Some("disk full")),
        "0 rows over 0 s · stopped early: disk full"
    );
}
