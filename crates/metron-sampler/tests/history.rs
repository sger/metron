//! The rolling CPU average. Synchronous: each "tick" is the fixture's snapshot
//! with its interval and CPU figures set by hand.
//!
//! `fixtures/m5pro_yes.json` holds `yes` (pid 75256, readable) plus pids 0, 1
//! and 379, which are restricted and have no CPU figure.

use metron_sampler::raw::{PowerReading, RawSample, RawTopologyInput};
use metron_sampler::{CpuHistory, ProcessRow, Snapshot, Topology, build_snapshot};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
}

const YES: i32 = 75256;
const RESTRICTED: [i32; 3] = [0, 1, 379];

struct Ticker {
    cur: RawSample,
    base: Snapshot,
    history: CpuHistory,
}

impl Ticker {
    fn new(window_s: f64) -> Self {
        let f: Fixture = serde_json::from_str(include_str!("fixtures/m5pro_yes.json")).unwrap();
        let topo = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
        let base = build_snapshot(
            &topo,
            &f.prev,
            &f.cur,
            &PowerReading::Unavailable("not recorded".into()),
        )
        .unwrap();
        Self {
            cur: f.cur,
            base,
            history: CpuHistory::new(window_s * 1e9),
        }
    }

    /// One tick of `interval_s` in which `yes` used `cpu_pct`.
    fn tick(&mut self, interval_s: f64, cpu_pct: f64) -> Snapshot {
        let mut s = self.base.clone();
        s.interval_ms = interval_s * 1e3;
        row_mut(&mut s, YES).cpu_pct = Some(cpu_pct);
        self.history.apply(&self.cur, &mut s);
        s
    }
}

fn row(s: &Snapshot, pid: i32) -> &ProcessRow {
    s.processes.iter().find(|p| p.pid == pid).unwrap()
}

fn row_mut(s: &mut Snapshot, pid: i32) -> &mut ProcessRow {
    s.processes.iter_mut().find(|p| p.pid == pid).unwrap()
}

fn avg(s: &Snapshot) -> f64 {
    row(s, YES).cpu_avg_pct.unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn build_snapshot_alone_averages_one_interval() {
    let t = Ticker::new(60.0);
    let y = row(&t.base, YES);
    assert_eq!(y.cpu_avg_pct, y.cpu_pct);
    assert!(y.cpu_pct.unwrap() > 90.0);
}

#[test]
fn steady_load_averages_to_itself() {
    let mut t = Ticker::new(60.0);
    for _ in 0..90 {
        let s = t.tick(1.0, 42.0);
        assert!(close(avg(&s), 42.0));
    }
}

#[test]
fn young_process_averages_over_its_own_life() {
    let mut t = Ticker::new(60.0);
    t.tick(1.0, 100.0);
    let s = t.tick(1.0, 0.0);
    assert!(close(avg(&s), 50.0));
    // Uneven intervals weigh by time: (100·1 + 0·1 + 40·2) / 4 s.
    let s = t.tick(2.0, 40.0);
    assert!(close(avg(&s), 45.0));
}

#[test]
fn window_drops_old_readings() {
    let mut t = Ticker::new(10.0);
    for _ in 0..10 {
        t.tick(1.0, 100.0);
    }
    // Ten idle seconds push every busy second out of the 10 s window.
    let mut s = t.tick(1.0, 0.0);
    assert!(close(avg(&s), 90.0));
    for _ in 0..9 {
        s = t.tick(1.0, 0.0);
    }
    assert!(close(avg(&s), 0.0));
}

#[test]
fn restricted_rows_have_no_average() {
    let mut t = Ticker::new(60.0);
    let s = t.tick(1.0, 10.0);
    for pid in RESTRICTED {
        assert_eq!(row(&s, pid).cpu_pct, None, "pid {pid}");
        assert_eq!(row(&s, pid).cpu_avg_pct, None, "pid {pid}");
    }
    // Only `yes` has history.
    assert_eq!(t.history.len(), 1);
}

#[test]
fn exited_process_is_dropped_and_a_reused_pid_starts_fresh() {
    let mut t = Ticker::new(60.0);
    t.tick(1.0, 100.0);
    t.tick(1.0, 100.0);

    // `yes` exits: one tick without it.
    let mut gone = t.base.clone();
    gone.processes.retain(|p| p.pid != YES);
    t.history.apply(&t.cur, &mut gone);
    assert!(t.history.is_empty());

    // Same pid comes back: no memory of the old process.
    let s = t.tick(1.0, 20.0);
    assert!(close(avg(&s), 20.0));
}

#[test]
fn new_start_time_on_the_same_pid_resets() {
    let mut t = Ticker::new(60.0);
    t.tick(1.0, 100.0);
    t.tick(1.0, 100.0);

    // A different process now holds the pid: its start time differs.
    let p = t.cur.processes.iter_mut().find(|p| p.pid == YES).unwrap();
    let bsd = p.bsd.as_mut().unwrap();
    bsd.start_time_us = bsd.start_time_us.map(|s| s + 5_000_000);

    let s = t.tick(1.0, 0.0);
    assert!(close(avg(&s), 0.0));
}
