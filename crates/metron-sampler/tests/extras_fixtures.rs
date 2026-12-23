//! Apps, network, drives, battery, and GPU and network per process.
//!
//! `fixtures/m5pro_extras.json` is `m5pro_qos.json` with the readings of the
//! sources around it filled in, shaped like the real ones. The battery is
//! made up: the Mac it was recorded on has none.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use metron_sampler::apps::bundle;
use metron_sampler::raw::{PowerReading, RawBattery, RawClient, RawSample, RawTopologyInput};
use metron_sampler::record::{ProcessCsv, SystemCsv};
use metron_sampler::usage::{Meter, UsageTracker};
use metron_sampler::{
    BatteryState, ProcessRow, Snapshot, SourceStatus, Topology, UsageSource, build_snapshot,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Reading {
    taken_ns: u64,
    clients: Vec<RawClient>,
}

#[derive(Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
    power: PowerReading,
    gpu: [Reading; 2],
    network: [Reading; 2],
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/m5pro_extras.json")).unwrap()
}

fn build(f: &Fixture) -> Snapshot {
    let topology = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    build_snapshot(&topology, &f.prev, &f.cur, &f.power).unwrap()
}

/// With GPU and network per process.
fn build_all(f: Fixture) -> Snapshot {
    let mut s = build(&f);
    let mut gpu = UsageTracker::default();
    let [before, now] = f.gpu.map(|r| gpu.rates(r.taken_ns, Ok(r.clients)));
    assert_eq!(before.reading.interval_ms, None);
    now.apply_gpu(&mut s);
    let mut network = UsageTracker::default();
    let [_, now] = f.network.map(|r| network.rates(r.taken_ns, Ok(r.clients)));
    now.apply_network(&mut s);
    s
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3 * b.abs().max(1.0)
}

fn seconds(f: &Fixture) -> f64 {
    (f.cur.monotonic_ns - f.prev.monotonic_ns) as f64 / 1e9
}

// MARK: The whole Mac

#[test]
fn network_counts_what_leaves_the_mac_once() {
    let f = fixture();
    let dt = seconds(&f);
    let n = build(&f).network.unwrap();
    // Not loopback, the bridge over the same card, or AirDrop's link.
    assert!(close(n.in_per_s, 4e6 / dt) && close(n.out_per_s, 250e3 / dt));
    assert!(close(n.vpn_in_per_s, 20e3 / dt) && close(n.vpn_out_per_s, 1e3 / dt));
}

#[test]
fn counters_that_restart_or_appear_are_no_spike() {
    let mut f = fixture();
    let interfaces = f.cur.system.interfaces.as_mut().unwrap();
    interfaces[2].received = 5; // turned off and on again
    interfaces[2].sent = 5;
    interfaces[1].name = "en9".into(); // just plugged in
    interfaces[1].received = 1 << 40;
    let drives = f.cur.system.drives.as_mut().unwrap();
    drives[0].id += 1;
    drives[0].written = 1 << 40;
    let dt = seconds(&f);
    let s = build(&f);
    let n = s.network.unwrap();
    assert_eq!((n.in_per_s, n.out_per_s), (0.0, 0.0));
    assert!(close(s.disk.unwrap().written_per_s, 5e6 / dt));
}

#[test]
fn drives_add_up_and_the_internal_one_comes_first() {
    let f = fixture();
    let dt = seconds(&f);
    let d = build(&f).disk.unwrap();
    assert!(close(d.read_per_s, 12e6 / dt) && close(d.written_per_s, 6e6 / dt));
    let names: Vec<_> = d.drives.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["APPLE SSD AP0512Z", "USB SSD"]);
    assert_eq!(d.drives[1].health, None);

    let h = d.drives[0].health.unwrap();
    assert!(!h.warning);
    assert_eq!(h.temp_c, Some(52.0)); // 325 K
    assert_eq!((h.used_pct, h.spare_pct, h.media_errors), (0, 100, 0));
    assert_eq!(h.written_bytes, 18_227_200_000_000);
}

#[test]
fn a_drives_own_warning_comes_through() {
    let mut f = fixture();
    let page = f.cur.system.drives.as_mut().unwrap()[1].smart.as_mut();
    let page = page.unwrap();
    page[0] = 4;
    page[1..3].fill(0); // no temperature
    page[5] = 104;
    page[160] = 3;
    let h = build(&f).disk.unwrap().drives[0].health.unwrap();
    assert!(h.warning);
    assert_eq!((h.temp_c, h.used_pct, h.media_errors), (None, 104, 3));

    f.cur.system.drives.as_mut().unwrap()[1].smart = Some(vec![0; 40]);
    assert_eq!(build(&f).disk.unwrap().drives[0].health, None);
}

#[test]
fn battery_states() {
    let mut f = fixture();
    let mut with = |change: &dyn Fn(&mut RawBattery)| {
        let mut battery = fixture().cur.system.battery.unwrap();
        change(&mut battery);
        f.cur.system.battery = Some(battery);
        build(&f).battery
    };
    let b = with(&|_| {}).unwrap();
    assert_eq!((b.charge_pct, b.state), (71.0, BatteryState::Discharging));
    assert!(close(b.power_w.unwrap(), -10.004) && !b.plugged_in);
    assert_eq!((b.minutes_left, b.cycles), (Some(312), Some(87)));
    assert_eq!((b.temp_c, b.max_capacity_pct), (Some(30.5), Some(96.0)));

    let b = with(&|b| {
        (b.plugged_in, b.charging, b.milliamps) = (true, true, Some(2000));
        b.minutes_left = Some(65535); // still working it out
    });
    let b = b.unwrap();
    assert_eq!((b.state, b.minutes_left), (BatteryState::Charging, None));
    assert!(b.power_w.unwrap() > 0.0);

    // A charger that is too weak.
    let b = with(&|b| b.plugged_in = true).unwrap();
    assert!(b.plugged_in && b.state == BatteryState::Discharging);

    let b = with(&|b| {
        (b.plugged_in, b.fully_charged) = (true, true);
        (b.milliamps, b.max_capacity) = (Some(0), None);
    });
    let b = b.unwrap();
    assert_eq!((b.state, b.minutes_left), (BatteryState::Idle, None));
    assert_eq!(b.max_capacity_pct, None);

    // A Mac mini has the entry, but no battery.
    assert_eq!(with(&|b| *b = RawBattery::default()), None);
}

#[test]
fn a_missing_source_changes_nothing_else() {
    let whole = build(&fixture());
    let mut f = fixture();
    f.cur.system = Default::default();
    let s = build(&f);
    assert!(s.network.is_none() && s.disk.is_none() && s.battery.is_none());
    assert!(whole.memory.is_some() && s.memory.is_none());
    let without = Snapshot {
        network: None,
        disk: None,
        battery: None,
        memory: None,
        ..whole
    };
    assert_eq!(s, without);
}

// MARK: Apps

#[test]
fn the_outermost_bundle_is_the_app() {
    let helper = "/Applications/Orbit.app/Contents/Frameworks/Orbit Helper.app/Contents/MacOS/x";
    assert_eq!(bundle(helper), Some("/Applications/Orbit.app"));
    assert_eq!(bundle("/usr/bin/yes"), None);
    assert_eq!(bundle("/tmp/.app/x"), None);
    assert_eq!(bundle("/tmp/tool.app"), None, "the program itself");
}

/// Pids 1–3: an app, its helper and a tool started in it.
fn app(f: &mut Fixture) {
    let template = f.cur.processes[0].clone();
    let paths = [
        "/Applications/Orbit.app/Contents/MacOS/Orbit",
        "/Applications/Orbit.app/Contents/Helper.app/Contents/MacOS/Helper",
        "/usr/bin/yes",
        "/usr/libexec/alone",
    ];
    f.cur.processes = (1..)
        .zip(paths)
        .map(|(pid, path)| {
            let mut p = template.clone();
            p.pid = pid;
            p.path = Some(path.into());
            p.origin.coalition = Some(if pid == 4 { 60 } else { 50 });
            p.origin.responsible_pid = Some(if pid == 4 { 4 } else { 1 });
            p
        })
        .collect();
}

fn app_ids(s: &Snapshot) -> Vec<Option<u64>> {
    s.processes.iter().map(|p| p.app_id).collect()
}

#[test]
fn an_app_has_its_helpers_and_what_it_started() {
    let mut f = fixture();
    app(&mut f);
    let s = build(&f);
    assert_eq!(app_ids(&s), [Some(50), Some(50), Some(50), None]);
    assert_eq!(s.apps.len(), 1);
    assert_eq!(s.apps[0].name, "Orbit");
    assert_eq!(s.apps[0].path.as_deref(), Some("/Applications/Orbit.app"));

    // macOS gave the helper a coalition of its own.
    f.cur.processes[1].origin.coalition = Some(70);
    let s = build(&f);
    assert_eq!(app_ids(&s), [Some(50), Some(50), Some(50), None]);
    assert_eq!(s.apps.len(), 1);
}

#[test]
fn a_group_without_a_bundle_is_named_after_its_leader() {
    let mut f = fixture();
    app(&mut f);
    for p in &mut f.cur.processes {
        p.path = None;
        p.origin.responsible_pid = Some(3);
        p.bsd.as_mut().unwrap().name = format!("p{}", p.pid);
    }
    let s = build(&f);
    assert_eq!(app_ids(&s), [Some(50), Some(50), Some(50), None]);
    assert_eq!((s.apps[0].name.as_str(), &s.apps[0].path), ("p3", &None));

    for p in &mut f.cur.processes {
        p.origin = Default::default(); // couldn't be read
    }
    let s = build(&f);
    assert!(s.apps.is_empty() && app_ids(&s).iter().all(Option::is_none));
}

// MARK: GPU and network per process

fn row(s: &Snapshot, pid: i32) -> &ProcessRow {
    s.processes.iter().find(|p| p.pid == pid).unwrap()
}

#[test]
fn clients_add_up_per_process() {
    let f = fixture();
    let dt = seconds(&f);
    let s = build_all(f);
    let own = row(&s, 91331);
    // Two clients, one of them new: 10 % and 5 %.
    assert!(close(own.gpu_pct.unwrap(), 15.0));
    assert!(close(own.net_in_per_s.unwrap(), 3e6 / dt));
    assert!(close(own.net_out_per_s.unwrap(), 200e3 / dt));
    // GPU use of other users' processes shows, their network use doesn't.
    let root = row(&s, 1);
    assert!(close(root.gpu_pct.unwrap(), 4.0));
    assert_eq!((root.net_in_per_s, root.net_out_per_s), (None, None));
    assert!(root.failed.iter().all(|f| f.errno != 0) && root.restricted);
    assert!(close(s.process_gpu.unwrap().interval_ms.unwrap(), dt * 1e3));
}

fn client(id: u64, pid: i32, used: u64) -> RawClient {
    RawClient {
        id,
        pid,
        used: [used, 0],
        opened_ns: None,
    }
}

const S: u64 = 1_000_000_000;

/// Added up per process first, this would be a drop of 900 or a jump.
#[test]
fn a_client_that_closes_takes_nothing_with_it() {
    let mut t = UsageTracker::default();
    t.rates(S, Ok(vec![client(1, 7, 900), client(2, 7, 100)]));
    let u = t.rates(2 * S, Ok(vec![client(2, 7, 130)]));
    assert_eq!(u.per_s[&7], [30.0, 0.0]);
    // A counter never goes back; if it does, that is no use either.
    let u = t.rates(3 * S, Ok(vec![client(2, 7, 0)]));
    assert_eq!(u.per_s[&7], [0.0, 0.0]);
    let u = t.rates(5 * S, Ok(vec![client(2, 7, 50)]));
    assert_eq!(u.per_s[&7], [25.0, 0.0]);
}

/// The same pid with a new client is another process, or the same one with
/// more to do; either way only the new client's own use counts.
#[test]
fn a_reused_pid_starts_from_zero() {
    let mut t = UsageTracker::default();
    t.rates(S, Ok(vec![client(1, 7, 5000)]));
    let u = t.rates(2 * S, Ok(vec![client(9, 7, 40)]));
    assert_eq!(u.per_s[&7], [40.0, 0.0]);
}

#[test]
fn what_was_missed_before_is_not_counted_now() {
    let mut t = UsageTracker::default();
    let first = t.rates(10 * S, Ok(vec![client(1, 7, 5000)]));
    assert!(first.per_s.is_empty(), "nothing to compare with yet");
    let opened = |id, ns| RawClient {
        opened_ns: Some(ns),
        ..client(id, 7, 1000)
    };
    let clients = vec![client(1, 7, 5000), opened(2, 3 * S), opened(3, 10 * S + 1)];
    let u = t.rates(11 * S, Ok(clients));
    assert_eq!(u.per_s[&7], [1000.0, 0.0], "only the one opened since");
}

/// Reads what the test puts there and counts how often.
struct Source {
    next: Arc<Mutex<Result<u64, String>>>,
    reads: Arc<AtomicUsize>,
}

impl UsageSource for Source {
    fn read(&mut self) -> Result<Vec<RawClient>, String> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let used = self.next.lock().unwrap().clone()?;
        Ok(vec![client(1, 7, used)])
    }
}

#[test]
fn a_meter_reads_only_when_it_is_due() {
    let next = Arc::new(Mutex::new(Ok(0)));
    let reads = Arc::new(AtomicUsize::new(0));
    let start = || {
        let source = Source {
            next: next.clone(),
            reads: reads.clone(),
        };
        Box::new(source) as Box<dyn UsageSource>
    };
    let mut meter = Meter::default();
    assert!(meter.tick(S).is_none(), "off at first");
    meter.set(Some(Duration::from_secs(10)), S, start);
    *next.lock().unwrap() = Ok(1000);
    // Ticks of two seconds, never quite on time.
    let due: Vec<u64> = (1..=10)
        .filter(|i| meter.tick(S + i * 2 * S - i % 3 * 1000).is_some())
        .collect();
    assert_eq!(due, [5, 10]);
    assert_eq!(reads.load(Ordering::Relaxed), 3);

    meter.set(Some(Duration::ZERO), 22 * S, start); // faster, same source
    assert!(meter.tick(22 * S).is_some());
    meter.set(None, 23 * S, start);
    assert!(meter.tick(40 * S).is_none());
    assert_eq!(reads.load(Ordering::Relaxed), 4);
}

#[test]
fn a_source_that_fails_says_so_and_changes_nothing_else() {
    let next = Arc::new(Mutex::new(Ok(0)));
    let mut meter = Meter::default();
    meter.set(Some(Duration::ZERO), S, || {
        Box::new(Source {
            next: next.clone(),
            reads: Arc::default(),
        })
    });
    *next.lock().unwrap() = Err("gone with the update".into());
    let before = build(&fixture());
    let mut s = before.clone();
    meter.tick(2 * S).unwrap().apply_gpu(&mut s);
    let status = &s.process_gpu.as_ref().unwrap().status;
    assert!(matches!(status, SourceStatus::Unavailable { reason } if reason.contains("gone")));
    s.process_gpu = None;
    assert_eq!(s, before);

    // Back again: a baseline first, not the whole past as one tick.
    *next.lock().unwrap() = Ok(1 << 50);
    assert!(meter.tick(3 * S).unwrap().per_s.is_empty());
    *next.lock().unwrap() = Ok((1 << 50) + 10);
    assert_eq!(meter.tick(4 * S).unwrap().per_s[&7], [10.0, 0.0]);
}

// MARK: Output

#[test]
fn csv_has_them_in_the_last_columns() {
    let s = build_all(fixture());
    let mut csv = SystemCsv::new(Vec::new(), &s, s.taken_at_ms).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    let last: Vec<_> = text.trim_end().rsplit(',').take(6).collect();
    assert_eq!(last[..2], ["-10.00", "71"]);
    let n = s.network.unwrap();
    assert_eq!(last[5], format!("{:.0}", n.in_per_s));

    let mut csv = ProcessCsv::new(Vec::new(), s.taken_at_ms, 0.0).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    assert!(text.lines().any(|l| l.contains(",15.00,")), "{text}");
}

#[test]
fn it_round_trips_through_json() {
    let s = build_all(fixture());
    let json = serde_json::to_string(&s).unwrap();
    let back: Snapshot = serde_json::from_str(&json).unwrap();
    // Only what has no long decimals: serde_json may round the last digit.
    assert_eq!((&back.apps, back.battery), (&s.apps, s.battery));
    assert_eq!(back.disk.unwrap().drives, s.disk.unwrap().drives);
    let scripts = |rows: &[ProcessRow]| -> Vec<_> {
        rows.iter()
            .map(|p| (p.app_id, p.script.clone(), p.neural_bytes))
            .collect()
    };
    assert_eq!(scripts(&back.processes), scripts(&s.processes));
    assert!(scripts(&s.processes).contains(&(Some(900), Some("train.py".into()), Some(20 << 20))));
}
