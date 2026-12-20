//! Recorded raw samples in, expected numbers out. Synchronous, no sleeps.
//!
//! `fixtures/m5pro_yes.json` was recorded on a Mac mini M5 Pro with
//! `metron record-fixture --pids 0,1,<yes>,<other user>` while `yes > /dev/null`
//! ran (user name anonymised). It holds:
//! - pid 75256 `yes` (own user, fully readable)
//! - pid 0 `kernel_task`, pid 1 `launchd` (root, restricted)
//! - pid 379 `corespeechd_system` (uid 306, restricted)
//!
//! Expected values were computed independently from the fixture's raw ticks.

use metron_sampler::raw::{PowerReading, RawSample, RawTopologyInput};
use metron_sampler::{
    FieldSource, ProcessRow, ProcessStatus, Snapshot, Topology, TopologySource, build_snapshot,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/m5pro_yes.json")).unwrap()
}

fn build(f: &Fixture) -> Snapshot {
    let topo = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    build_snapshot(&topo, &f.prev, &f.cur, &no_power()).unwrap()
}

fn no_power() -> PowerReading {
    PowerReading::Unavailable("not recorded in this fixture".into())
}

fn row(s: &Snapshot, pid: i32) -> &ProcessRow {
    s.processes.iter().find(|p| p.pid == pid).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

const YES: i32 = 75256;
const DT_NS: f64 = 1_014_606_542.0;

#[test]
fn topology_from_recorded_device_tree() {
    let s = build(&fixture());
    assert_eq!(s.chip, "Apple M5 Pro");
    assert_eq!(s.topology_source, TopologySource::DeviceTree);
    let names: Vec<_> = s.tiers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Super", "Performance"]);
    assert_eq!(s.tiers[0].cluster_ids, [2]);
    assert_eq!(s.tiers[1].cluster_ids, [0, 1]);
    for c in &s.cores {
        let expected = if c.logical_id >= 10 { 0 } else { 1 };
        assert_eq!(c.tier, expected, "cpu{}", c.logical_id);
    }
}

#[test]
fn per_core_load_from_tick_deltas() {
    let s = build(&fixture());
    // cpu0: user 35, system 6, idle 60, nice 0 ticks.
    assert!(close(s.cores[0].user_pct, 35.0 * 100.0 / 101.0));
    assert!(close(s.cores[0].system_pct, 6.0 * 100.0 / 101.0));
    assert!(close(s.cores[0].total_pct, 41.0 * 100.0 / 101.0));
    // cpu4: 42 / 4 / 54 -> exactly 46 %.
    assert!(close(s.cores[4].total_pct, 46.0));
    // cpu11 (Super): 68 / 12 / 20 -> exactly 80 %.
    assert!(close(s.cores[11].total_pct, 80.0));
    assert!(close(s.cores[11].user_pct, 68.0));

    assert!(close(s.tiers[0].load_pct, 80.591_341_487_089_88));
    assert!(close(s.tiers[1].load_pct, 47.980_003_882_741_215));
    assert!(close(s.cpu_total_pct, 58.850_449_750_857_44));
    assert!(close(s.interval_ms, DT_NS / 1e6));
}

#[test]
fn readable_process_rates() {
    let s = build(&fixture());
    let y = row(&s, YES);
    assert_eq!(y.name, "yes");
    assert_eq!(y.user.as_deref(), Some("dev"));
    assert_eq!(y.ppid, Some(75014));
    assert_eq!(y.nice, Some(5));
    assert_eq!(y.threads, Some(1));
    assert!(!y.restricted);
    assert!(y.failed.is_empty());
    // 986_381_249 ns of CPU over 1_014_606_542 ns.
    assert!(close(y.cpu_pct.unwrap(), 986_381_249.0 * 100.0 / DT_NS));
    assert_eq!(y.cpu_time_ns, Some(1_082_385_041 + 5_924_170_208));
    assert_eq!(y.footprint_bytes, Some(1_147_120));
    assert_eq!(y.wakeups_per_s, Some(0.0));
    assert_eq!(y.demoted, Some(false));
    // 4_084_060_021 nJ over the interval: ~4.03 W.
    assert!(close(y.power_w.unwrap(), 4_084_060_021.0 / DT_NS));
}

#[test]
fn other_users_processes_are_restricted_not_errors() {
    let s = build(&fixture());
    for (pid, name, user) in [
        (0, "kernel_task", "root"),
        (1, "launchd", "root"),
        (379, "corespeechd_system", "_corespeechd"),
    ] {
        let p = row(&s, pid);
        assert!(p.restricted, "pid {pid}");
        // Short BSD info fallback still names the process and its owner.
        assert_eq!(p.name, name);
        assert_eq!(p.user.as_deref(), Some(user));
        assert!(p.ppid.is_some());
        // Everything from task info and rusage is unavailable.
        assert_eq!(p.cpu_pct, None);
        assert_eq!(p.cpu_time_ns, None);
        assert_eq!(p.footprint_bytes, None);
        assert_eq!(p.threads, None);
        assert_eq!(p.energy_nj, None);
        let sources: Vec<_> = p.failed.iter().map(|f| f.source).collect();
        assert!(sources.contains(&FieldSource::BsdInfo));
        assert!(sources.contains(&FieldSource::TaskInfo));
        assert!(sources.contains(&FieldSource::Rusage));
        assert!(p.failed.iter().all(|f| f.errno == 1), "EPERM");
    }
    // kernel_task answers PRIO_DARWIN_PROCESS; launchd does not.
    assert_eq!(row(&s, 0).demoted, Some(false));
    assert_eq!(row(&s, 1).demoted, None);
    assert_eq!(s.restricted_count, 3);
    assert_eq!(s.process_count, 4);
    assert_eq!(s.thread_count, 1);
}

#[test]
fn process_born_during_interval_counts_all_its_cpu() {
    let mut f = fixture();
    f.prev.processes.retain(|p| p.pid != YES);
    let y = f.cur.processes.iter_mut().find(|p| p.pid == YES).unwrap();
    let bsd = y.bsd.as_mut().unwrap();
    bsd.start_time_us = Some(f.prev.taken_at_ms * 1000 + 500);
    let ru = y.rusage.as_mut().unwrap();
    ru.user_ns = 100_000_000;
    ru.system_ns = 50_000_000;

    let s = build(&f);
    assert!(close(
        row(&s, YES).cpu_pct.unwrap(),
        150_000_000.0 * 100.0 / DT_NS
    ));
}

#[test]
fn process_unseen_before_but_older_gets_zero() {
    let mut f = fixture();
    f.prev.processes.retain(|p| p.pid != YES);
    let s = build(&f);
    assert_eq!(row(&s, YES).cpu_pct, Some(0.0));
}

#[test]
fn recycled_pid_is_not_diffed_against_the_old_process() {
    let mut f = fixture();
    let old = f.prev.processes.iter_mut().find(|p| p.pid == YES).unwrap();
    old.bsd.as_mut().unwrap().start_time_us = Some(1);
    let s = build(&f);
    // The new process started before `prev` was taken, so no baseline: 0 %.
    assert_eq!(row(&s, YES).cpu_pct, Some(0.0));
}

#[test]
fn exited_processes_are_dropped() {
    let mut f = fixture();
    f.cur.processes.retain(|p| p.pid != 379);
    let s = build(&f);
    assert!(s.processes.iter().all(|p| p.pid != 379));
    assert_eq!(s.process_count, 3);
}

#[test]
fn core_count_change_is_an_error() {
    let mut f = fixture();
    let topo = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    f.cur.cores.pop();
    assert!(build_snapshot(&topo, &f.prev, &f.cur, &no_power()).is_err());
}

#[test]
fn snapshot_round_trips_through_json() {
    // Through `Value` so f64s stay bit-exact (text parsing may round the last bit).
    let s = build(&fixture());
    let value = serde_json::to_value(&s).unwrap();
    let back: Snapshot = serde_json::from_value(value).unwrap();
    assert_eq!(back, s);
}

#[test]
fn start_time_is_in_ms_and_missing_when_restricted() {
    let s = build(&fixture());
    assert_eq!(row(&s, YES).start_time_ms, Some(1_797_760_599_186));
    // PROC_PIDTBSDINFO is EPERM for other users; the short-info fallback has
    // no start time.
    for pid in [0, 1, 379] {
        assert_eq!(row(&s, pid).start_time_ms, None, "pid {pid}");
    }
}

#[test]
fn fixtures_without_path_status_or_load_still_load() {
    let s = build(&fixture());
    assert!(
        s.processes
            .iter()
            .all(|p| p.path.is_none() && p.status.is_none())
    );
    assert_eq!(s.load_avg, None);
    assert_eq!(s.boot_time_ms, None);
}

fn raw_mut(sample: &mut RawSample, pid: i32) -> &mut metron_sampler::raw::RawProcess {
    sample.processes.iter_mut().find(|p| p.pid == pid).unwrap()
}

#[test]
fn status_comes_from_bsd_info_or_the_short_fallback() {
    let mut f = fixture();
    raw_mut(&mut f.cur, YES).bsd.as_mut().unwrap().status = Some(4);
    // Restricted: only the short info (and its pbsi_status) was readable.
    raw_mut(&mut f.cur, 379)
        .bsd_fallback
        .as_mut()
        .unwrap()
        .status = Some(5);
    raw_mut(&mut f.cur, 1).bsd_fallback.as_mut().unwrap().status = Some(99);
    let s = build(&f);
    assert_eq!(row(&s, YES).status, Some(ProcessStatus::Stopped));
    assert_eq!(row(&s, 379).status, Some(ProcessStatus::Zombie));
    // A value macOS doesn't define is left out, not guessed.
    assert_eq!(row(&s, 1).status, None);
}

#[test]
fn status_maps_every_p_stat_value() {
    let all: Vec<_> = (0..=6).map(ProcessStatus::from_raw).collect();
    assert_eq!(
        all,
        [
            None,
            Some(ProcessStatus::Idle),
            Some(ProcessStatus::Running),
            Some(ProcessStatus::Sleeping),
            Some(ProcessStatus::Stopped),
            Some(ProcessStatus::Zombie),
            None,
        ]
    );
}

#[test]
fn path_is_kept_for_readable_and_restricted_rows() {
    let mut f = fixture();
    raw_mut(&mut f.cur, YES).path = Some("/usr/bin/yes".into());
    raw_mut(&mut f.cur, 1).path = Some("/sbin/launchd".into());
    let s = build(&f);
    assert_eq!(row(&s, YES).path.as_deref(), Some("/usr/bin/yes"));
    let launchd = row(&s, 1);
    assert!(launchd.restricted);
    assert_eq!(launchd.path.as_deref(), Some("/sbin/launchd"));
}

#[test]
fn load_average_and_boot_time_come_from_the_current_sample() {
    let mut f = fixture();
    f.prev.load_avg = Some([9.0, 9.0, 9.0]);
    f.cur.load_avg = Some([3.21, 2.9, 2.55]);
    f.cur.boot_time_ms = Some(1_766_000_000_000);
    let s = build(&f);
    assert_eq!(s.load_avg, Some([3.21, 2.9, 2.55]));
    assert_eq!(s.boot_time_ms, Some(1_766_000_000_000));

    let json = serde_json::to_string(&s).unwrap();
    let back: Snapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(back.load_avg, s.load_avg);
}
