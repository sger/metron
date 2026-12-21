//! Tier split, QoS, capacity, power source, age and fans from a recorded
//! fixture. Synchronous, no sleeps.
//!
//! `fixtures/m5pro_qos.json` was recorded on a Mac mini M5 Pro (macOS 27.3)
//! with `metron record-fixture --pids 1,<yes>,<background yes>` (user name
//! anonymised). One `yes` ran normally and one under `taskpolicy -b`.

use metron_sampler::power::PowerAge;
use metron_sampler::raw::{PowerReading, RawPowerSample, RawSample, RawTopologyInput};
use metron_sampler::record::{ProcessCsv, SystemCsv};
use metron_sampler::{
    CpuPowerSource, ProcessRow, QosClass, QosTimes, Snapshot, Topology, build_snapshot,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
    power: PowerReading,
}

const NORMAL: i32 = 91330;
const BACKGROUND: i32 = 91331;

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/m5pro_qos.json")).unwrap()
}

fn build(f: &Fixture) -> Snapshot {
    let topo = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    build_snapshot(&topo, &f.prev, &f.cur, &f.power).unwrap()
}

fn power(f: &mut Fixture) -> &mut RawPowerSample {
    match &mut f.power {
        PowerReading::Available(p) => p,
        PowerReading::Unavailable(_) => panic!("fixture has power"),
    }
}

fn row(s: &Snapshot, pid: i32) -> &ProcessRow {
    s.processes.iter().find(|p| p.pid == pid).unwrap()
}

#[test]
fn cpu_splits_by_tier() {
    let s = build(&fixture());
    let normal = row(&s, NORMAL);
    let background = row(&s, BACKGROUND);
    assert!(normal.cpu_pct.unwrap() > 95.0);
    assert!(background.cpu_pct.unwrap() > 95.0);
    // The normal loop ran on Super, the background one elsewhere.
    assert!(normal.top_tier_cpu_pct.unwrap() > 95.0);
    assert!(normal.top_tier_cpu_pct <= normal.cpu_pct);
    assert!(background.top_tier_cpu_pct.unwrap() < 0.1);
    assert_eq!(normal.top_tier_time_ns, Some(3_770_945_958));
    // launchd belongs to root: unreadable, not zero.
    assert_eq!(row(&s, 1).top_tier_cpu_pct, None);
    assert_eq!(row(&s, 1).qos, None);
}

#[test]
fn tier_split_needs_exactly_two_tiers() {
    let mut f = fixture();
    // The same 15 cores as one tier: "P" time then says nothing.
    f.topology_input.perf_levels.truncate(1);
    f.topology_input.perf_levels[0].logical_cpu = 15;
    f.topology_input.perf_levels[0].physical_cpu = 15;
    f.topology_input.cpu_nodes = None;
    let s = build(&f);
    assert_eq!(s.tiers.len(), 1);
    assert_eq!(row(&s, NORMAL).top_tier_cpu_pct, None);
    assert_eq!(row(&s, NORMAL).top_tier_time_ns, None);
    assert!(row(&s, NORMAL).cpu_pct.is_some());
}

#[test]
fn qos_is_the_busiest_class_this_tick() {
    let mut f = fixture();
    let s = build(&f);
    assert_eq!(row(&s, NORMAL).qos, Some(QosClass::Unspecified));
    assert_eq!(row(&s, BACKGROUND).qos, Some(QosClass::Background));

    // Idle this tick: fall back to the class it used most in its life.
    let before = f.prev.processes.iter().find(|p| p.pid == BACKGROUND);
    let idle = before.unwrap().rusage.clone();
    let now = f.cur.processes.iter_mut().find(|p| p.pid == BACKGROUND);
    now.unwrap().rusage = idle;
    let s = build(&f);
    assert_eq!(row(&s, BACKGROUND).cpu_pct, Some(0.0));
    assert_eq!(row(&s, BACKGROUND).qos, Some(QosClass::Background));
}

#[test]
fn dominant_qos_prefers_the_more_urgent_on_a_tie() {
    assert_eq!(QosTimes::default().dominant(), None);
    let tie = QosTimes {
        user_initiated: 5,
        background: 5,
        utility: 4,
        ..Default::default()
    };
    assert_eq!(tie.dominant(), Some(QosClass::UserInitiated));
}

#[test]
fn capacity_uses_the_top_frequency() {
    let s = build(&fixture());
    assert_eq!(s.tiers[0].max_freq_mhz, Some(4608));
    assert_eq!(s.tiers[1].max_freq_mhz, Some(4380));
    for (load, capacity) in s
        .tiers
        .iter()
        .map(|t| (t.load_pct, t.capacity_pct))
        .chain(s.clusters.iter().map(|c| (c.load_pct, c.capacity_pct)))
    {
        // Never more than the load: frequency can only lower it.
        assert!(capacity.unwrap() <= load + 1e-9, "{capacity:?} > {load}");
    }
}

#[test]
fn an_idle_cluster_reported_as_fully_active_uses_no_capacity() {
    let mut f = fixture();
    // The macOS 27 glitch: cluster 1 (logical 5–9) idle by ticks, 100 %
    // active and fast by IOReport.
    for id in 5..10 {
        f.cur.cores[id] = f.prev.cores[id];
        f.cur.cores[id].idle += 100;
    }
    let perf = &mut power(&mut f).tiers[0].cores;
    perf.sort_by_key(|c| (c.die_id, c.core_id));
    for c in &mut perf[5..] {
        c.active_ratio = 1.0;
        c.freq_mhz = 3300;
    }
    let s = build(&f);
    assert!((s.clusters[1].active_pct.unwrap() - 100.0).abs() < 1e-9);
    assert_eq!(s.clusters[1].capacity_pct, Some(0.0));
}

#[test]
fn zero_watts_while_busy_is_missing_not_idle() {
    let mut f = fixture();
    let s = build(&f);
    let p = s.power.as_ref().unwrap();
    assert_eq!(p.cpu_source, CpuPowerSource::Measured);
    assert!(p.cpu_w.unwrap() > 1.0);

    power(&mut f).cpu_w = 0.0;
    assert!(s.cpu_total_pct > 2.0);
    assert_eq!(build(&f).power.unwrap().cpu_w, None);

    // With every core idle, zero is a real reading.
    f.cur.cores = f.prev.cores.clone();
    f.cur.cores.iter_mut().for_each(|c| c.idle += 100);
    assert_eq!(build(&f).power.unwrap().cpu_w, Some(0.0));
}

#[test]
fn power_age_counts_ticks_without_a_new_figure() {
    let mut f = fixture();
    let mut fresh = build(&f);
    fresh.interval_ms = 1000.0;
    let mut age = PowerAge::default();
    let mut tick = |s: &Snapshot| {
        let mut s = s.clone();
        age.apply(&mut s);
        s.power.map(|p| p.cpu_age_ms)
    };
    assert_eq!(tick(&fresh), Some(0));
    // Frozen: the same figure again, then none at all.
    assert_eq!(tick(&fresh), Some(1000));
    power(&mut f).cpu_w = 0.0;
    let mut missing = build(&f);
    missing.interval_ms = 1000.0;
    assert_eq!(tick(&missing), Some(2000));
    // Alive again.
    let mut other = fresh.clone();
    other.power.as_mut().unwrap().cpu_w = Some(9.0);
    assert_eq!(tick(&other), Some(0));
    // An unavailable source has no age, and power starts over after it.
    f.power = PowerReading::Unavailable("gone".into());
    assert_eq!(tick(&build(&f)), None);
    assert_eq!(tick(&other), Some(0));
}

#[test]
fn fans_and_new_csv_columns() {
    let s = build(&fixture());
    assert_eq!(s.fans.len(), 1);
    assert_eq!(s.fans[0].rpm, 1000);
    assert_eq!(s.fans[0].max_rpm, Some(4900));

    let mut csv = SystemCsv::new(Vec::new(), &s, s.taken_at_ms).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    let (header, row) = text.trim_end().split_once('\n').unwrap();
    assert_eq!(header.split(',').count(), row.split(',').count());
    assert!(row.ends_with(",measured,0,1000,,,,,,"), "{row}");

    let mut csv = ProcessCsv::new(Vec::new(), s.taken_at_ms, 0.5).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    assert!(
        text.lines()
            .next()
            .unwrap()
            .ends_with(",qos,gpu_pct,net_in_per_s,net_out_per_s")
    );
    assert!(
        text.lines().any(|l| l.ends_with(",background,,,")),
        "{text}"
    );
}
