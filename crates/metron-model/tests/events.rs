//! Starts, exits and spikes, from made-up snapshots.

mod common;

use common::{row, snapshot, started};
use metron_model::event::{FLOOD_LIMIT, duration};
use metron_model::{Event, EventDetector, EventKind};
use metron_sampler::ProcessRow;

fn kinds(events: &[Event]) -> Vec<EventKind> {
    events.iter().map(|e| e.kind).collect()
}

fn names(events: &[Event]) -> Vec<&str> {
    events.iter().map(|e| e.name.as_str()).collect()
}

#[test]
fn first_snapshot_is_the_baseline() {
    let mut d = EventDetector::default();
    // Even a would-be spike is silent: its average equals its CPU %.
    let first = snapshot(1, vec![started(1, "proc", 95.0, 1)]);
    assert!(d.ingest(&first).is_empty());
}

#[test]
fn starts_and_exits_by_pid_and_start_time() {
    let mut d = EventDetector::default();
    let launchd = ProcessRow {
        user: Some("root".into()),
        ..row(1, "launchd", None)
    };
    let child = |pid, name, start| ProcessRow {
        ppid: Some(1),
        ..started(pid, name, 0.0, start)
    };
    d.ingest(&snapshot(
        100,
        vec![launchd.clone(), child(50, "old", 40_000)],
    ));
    let events = d.ingest(&snapshot(101, vec![launchd, child(60, "new", 100_500)]));
    assert_eq!(
        events,
        [
            Event {
                time_ms: 101_000,
                kind: EventKind::Exited,
                pid: Some(50),
                name: "old".into(),
                detail: "ran 1 m 1 s · dev".into(),
            },
            Event {
                time_ms: 101_000,
                kind: EventKind::Started,
                pid: Some(60),
                name: "new".into(),
                detail: "parent launchd (1) · dev".into(),
            },
        ]
    );
}

#[test]
fn reused_pid_is_an_exit_and_a_start() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(1, vec![started(9, "first", 0.0, 500)]));
    let events = d.ingest(&snapshot(2, vec![started(9, "second", 0.0, 1500)]));
    assert_eq!(kinds(&events), [EventKind::Exited, EventKind::Started]);
    assert_eq!(names(&events), ["first", "second"]);
}

#[test]
fn exec_keeps_the_process_and_its_exit_uses_the_new_name() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(1, vec![started(9, "sh", 0.0, 500)]));
    let exec = d.ingest(&snapshot(2, vec![started(9, "clang", 0.0, 500)]));
    assert!(exec.is_empty());
    assert_eq!(names(&d.ingest(&snapshot(3, vec![]))), ["clang"]);
}

#[test]
fn spike_fires_once_and_rearms_when_quiet() {
    let mut d = EventDetector::default();
    let mut tick = |second, cpu, avg| {
        let row = ProcessRow {
            cpu_avg_pct: Some(avg),
            ..started(5, "yes", cpu, 0)
        };
        d.ingest(&snapshot(second, vec![row]))
    };
    assert!(tick(1, 0.0, 0.0).is_empty());
    let spike = tick(2, 92.0, 1.5);
    assert_eq!(kinds(&spike), [EventKind::Spike]);
    assert_eq!(spike[0].pid, Some(5));
    assert_eq!(spike[0].detail, "92% CPU, 60 s average 1.5%");
    assert!(tick(3, 99.0, 3.0).is_empty()); // still busy: no repeat
    assert!(tick(4, 50.0, 4.0).is_empty()); // not quiet yet
    assert!(tick(5, 85.0, 5.0).is_empty());
    assert!(tick(6, 10.0, 5.0).is_empty()); // quiet: re-armed
    assert_eq!(kinds(&tick(7, 85.0, 6.0)), [EventKind::Spike]);
}

#[test]
fn busy_on_average_is_not_a_spike() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(1, vec![started(5, "proc", 90.0, 0)]));
    let busy = ProcessRow {
        cpu_avg_pct: Some(25.0),
        ..started(5, "proc", 95.0, 0)
    };
    assert!(d.ingest(&snapshot(2, vec![busy])).is_empty());
}

#[test]
fn restricted_rows_never_spike() {
    let mut d = EventDetector::default();
    for second in 1..=2 {
        let s = snapshot(second, vec![row(1, "proc", None)]);
        assert!(d.ingest(&s).is_empty());
    }
}

#[test]
fn a_flood_becomes_one_summary_line() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(1, vec![]));
    let mut burst: Vec<_> = (0..30)
        .map(|i| started(100 + i, "clang", 0.0, 1000))
        .collect();
    burst.extend((0..4).map(|i| started(200 + i, "ld", 0.0, 1000)));
    burst.extend((0..4).map(|i| started(300 + i, ["a", "b", "c", "d"][i as usize], 0.0, 1000)));
    let events = d.ingest(&snapshot(2, burst));
    assert_eq!(names(&events), ["38 processes started"]);
    assert_eq!((events[0].kind, events[0].pid), (EventKind::Started, None));
    assert_eq!(events[0].detail, "clang ×30, ld ×4, a, b, c, …");

    let events = d.ingest(&snapshot(3, vec![]));
    assert_eq!(names(&events), ["38 processes exited"]);
}

#[test]
fn long_lived_exits_stay_visible_in_a_flood() {
    let mut d = EventDetector::default();
    // 30 one-second clang runs and one `yes` that ran for 45 s.
    let mut rows = vec![started(7, "yes", 99.0, 55_000)];
    rows.extend((0..30).map(|i| started(100 + i, "clang", 0.0, 99_000)));
    d.ingest(&snapshot(99, rows));
    let events = d.ingest(&snapshot(100, vec![]));
    assert_eq!(names(&events), ["30 more processes exited", "yes"]);
    assert_eq!(
        (events[0].pid, events[0].detail.as_str()),
        (None, "clang ×30")
    );
    assert_eq!(events[1].pid, Some(7));
    assert_eq!(events[1].detail, "ran 45 s · dev");
}

#[test]
fn many_long_lived_exits_need_no_summary() {
    let mut d = EventDetector::default();
    let rows = (0..30)
        .map(|i| started(100 + i, "worker", 0.0, 0))
        .collect();
    d.ingest(&snapshot(99, rows));
    let events = d.ingest(&snapshot(100, vec![]));
    assert_eq!(events.len(), 30);
    assert!(events.iter().all(|e| e.pid.is_some()));
}

#[test]
fn at_the_limit_each_process_is_listed() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(1, vec![]));
    let rows = (0..FLOOD_LIMIT as i32)
        .map(|i| started(10 + i, "proc", 0.0, 1000))
        .collect();
    assert_eq!(d.ingest(&snapshot(2, rows)).len(), FLOOD_LIMIT);
}

#[test]
fn a_clock_that_goes_back_does_not_break_exits() {
    let mut d = EventDetector::default();
    d.ingest(&snapshot(100, vec![started(5, "proc", 0.0, 90_000)]));
    let events = d.ingest(&snapshot(50, vec![]));
    assert_eq!(events[0].detail, "ran 0 s · dev");
}

#[test]
fn durations() {
    assert_eq!(duration(400), "0 s");
    assert_eq!(duration(59_000), "59 s");
    assert_eq!(duration(61_000), "1 m 1 s");
    assert_eq!(duration(7_500_000), "2 h 5 m");
    assert_eq!(duration((3 * 86_400 + 4 * 3600) * 1000), "3 d 4 h");
}
