//! Totals per name, and `Monitor` running everything together.

mod common;

use common::{read_over, row, snapshot, started, using};
use metron_model::{AlertRule, Event, EventKind, InsightRow, Insights, Monitor};
use metron_sampler::ProcessRow;

fn named<'a>(insights: &'a Insights, name: &str) -> Option<&'a InsightRow> {
    insights.rows().into_iter().find(|r| r.name == name)
}

#[test]
fn cpu_seconds_peak_starts_exits_and_spikes() {
    let mut i = Insights::default();
    // Two "clang" processes together, one restricted "launchd".
    let first = vec![
        started(1, "clang", 50.0, 1),
        started(2, "clang", 30.0, 2),
        row(3, "launchd", None),
    ];
    i.ingest(&snapshot(100, first), &[]);
    let second = vec![
        started(1, "clang", 100.0, 1),
        row(3, "launchd", None),
        started(4, "ld", 10.0, 4),
    ];
    let spike = Event {
        time_ms: 101_000,
        kind: EventKind::Spike,
        pid: Some(1),
        name: "clang".into(),
        detail: String::new(),
    };
    i.ingest(&snapshot(101, second), &[spike]);

    let clang = named(&i, "clang").unwrap();
    assert!((clang.cpu_seconds - 1.8).abs() < 1e-9); // 0.8 s + 1.0 s
    assert_eq!(clang.peak_cpu_pct, 100.0);
    assert_eq!(clang.peak_time_ms, Some(101_000));
    assert_eq!((clang.spikes, clang.last_spike_ms), (1, Some(101_000)));
    // The first snapshot is the baseline: nothing "started" in it.
    assert_eq!((clang.starts, clang.exits), (0, 1));
    assert_eq!(named(&i, "ld").unwrap().starts, 1);
    assert!(named(&i, "launchd").is_none()); // restricted, no CPU, no churn
    assert_eq!(i.since_ms(), Some(100_000));
}

#[test]
fn rows_are_sorted_by_name() {
    let mut i = Insights::default();
    let rows = ["b", "c", "a"].iter().zip(1..);
    let rows = rows.map(|(name, pid)| row(pid, name, Some(1.0))).collect();
    i.ingest(&snapshot(1, rows), &[]);
    let names: Vec<&str> = i.rows().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn reset_starts_over() {
    let mut i = Insights::default();
    i.ingest(&snapshot(1, vec![started(1, "a", 50.0, 1)]), &[]);
    i.reset();
    assert!(i.rows().is_empty() && i.since_ms().is_none());
    // A new baseline: the next snapshot doesn't count everyone as started.
    i.ingest(&snapshot(2, vec![started(1, "a", 50.0, 1)]), &[]);
    assert_eq!(named(&i, "a").unwrap().starts, 0);
    assert_eq!(i.since_ms(), Some(2000));
}

#[test]
fn monitor_runs_events_alerts_and_insights_on_each_tick() {
    let mut m = Monitor::default();
    m.set_rules(vec![AlertRule {
        id: "1".into(),
        enabled: true,
        name_match: "y*".into(),
        threshold_pct: 80.0,
        hold_seconds: 0.0,
        notify: false,
    }]);
    let yes = |cpu| ProcessRow {
        cpu_avg_pct: Some(1.0),
        ..started(1, "yes", cpu, 1)
    };
    let quiet = m.ingest(&snapshot(1, vec![yes(0.0), started(2, "gone", 0.0, 1)]));
    assert!(quiet.events.is_empty() && quiet.alerts.is_empty());

    let busy = m.ingest(&snapshot(2, vec![yes(90.0), started(3, "new", 0.0, 1500)]));
    let kinds: Vec<EventKind> = busy.events.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [EventKind::Exited, EventKind::Started, EventKind::Spike]
    );
    assert_eq!(busy.alerts.len(), 1);
    // The same tick's spike is already counted.
    assert_eq!(named(m.insights(), "yes").unwrap().spikes, 1);

    // Resetting the totals leaves the event baseline alone.
    m.reset_insights();
    let next = m.ingest(&snapshot(3, vec![yes(90.0)]));
    assert_eq!(next.events.len(), 1); // "new" exited
    assert_eq!(named(m.insights(), "yes").unwrap().spikes, 0);
}

/// GPU and network are read less often than CPU, and cover the time since.
#[test]
fn gpu_time_and_bytes_count_the_time_they_cover() {
    let mut i = Insights::default();
    let mut s = snapshot(
        10,
        vec![using(row(1, "game", Some(5.0)), 50.0, 1000.0, 10.0)],
    );
    s.process_gpu = read_over(10.0);
    s.process_network = read_over(10.0);
    let mut server = row(2, "WindowServer", None);
    server.gpu_pct = Some(4.0);
    s.processes.push(server);
    i.ingest(&s, &[]);
    i.ingest(&snapshot(11, vec![row(1, "game", Some(5.0))]), &[]); // not read
    let game = named(&i, "game").unwrap();
    assert!((game.gpu_seconds - 5.0).abs() < 1e-9);
    assert_eq!((game.received_bytes, game.sent_bytes), (10_000, 100));
    let server = named(&i, "WindowServer").unwrap();
    assert!((server.gpu_seconds - 0.4).abs() < 1e-9);
    assert_eq!(server.cpu_seconds, 0.0);
}
