//! Frequency, residency, power and CSV output from a recorded fixture.
//! Synchronous, no sleeps.
//!
//! `fixtures/m5pro_power.json` was recorded on a Mac mini M5 Pro with
//! `metron record-fixture --pids 1,<yes>` while `yes > /dev/null` ran (user
//! name anonymised). Performance cluster 0 was idle, cluster 1 lightly
//! loaded, and the Super cluster carried `yes`. Expected values were computed
//! independently from the fixture's raw numbers.

use metron_sampler::raw::{PowerReading, RawSample, RawTopologyInput};
use metron_sampler::record::{ProcessCsv, Session, Summary, SystemCsv};
use metron_sampler::{Snapshot, SourceStatus, Topology, build_snapshot};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
    power: PowerReading,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/m5pro_power.json")).unwrap()
}

fn build_with(f: &Fixture, power: &PowerReading) -> Snapshot {
    let topo = Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    build_snapshot(&topo, &f.prev, &f.cur, power).unwrap()
}

fn build(f: &Fixture) -> Snapshot {
    build_with(f, &f.power)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

const YES: i32 = 89974;

#[test]
fn cluster_frequency_and_residency() {
    let s = build(&fixture());
    assert_eq!(s.power_status, SourceStatus::Available);
    assert_eq!(s.power_note, None);
    let ids: Vec<u32> = s.clusters.iter().map(|c| c.cluster_id).collect();
    assert_eq!(ids, [0, 1, 2]);

    // Cluster 0 (Performance) idle all interval: no frequency, 0 % active.
    let c0 = &s.clusters[0];
    assert_eq!(c0.tier, 1);
    assert_eq!(c0.logical_ids, [0, 1, 2, 3, 4]);
    assert_eq!(c0.freq_mhz, None);
    assert_eq!(c0.active_pct, Some(0.0));

    let c1 = &s.clusters[1];
    assert_eq!(c1.freq_mhz, Some(2016));
    assert!(close(c1.active_pct.unwrap(), 14.685_161_560_773_85));

    // Cluster 2 is the Super tier, carrying `yes`.
    let c2 = &s.clusters[2];
    assert_eq!(c2.tier, 0);
    assert_eq!(c2.logical_ids, [10, 11, 12, 13, 14]);
    assert_eq!(c2.freq_mhz, Some(4579));
    assert!(close(c2.active_pct.unwrap(), 34.617_808_461_189_27));
}

#[test]
fn tier_and_core_figures() {
    let s = build(&fixture());
    assert_eq!(s.tiers[0].name, "Super");
    assert_eq!(s.tiers[0].freq_mhz, Some(4579));
    // Performance: active-weighted over both clusters; the idle one adds no weight.
    assert_eq!(s.tiers[1].freq_mhz, Some(2016));
    assert!(close(s.tiers[1].active_pct.unwrap(), 7.342_580_780_386_925));

    assert_eq!(s.cores[0].freq_mhz, None);
    assert_eq!(s.cores[0].active_pct, Some(0.0));
    assert_eq!(s.cores[5].freq_mhz, Some(1921));
    assert!(close(
        s.cores[5].active_pct.unwrap(),
        21.507_656_574_249_268
    ));
    assert_eq!(s.cores[9].freq_mhz, Some(2514));
    assert_eq!(s.cores[10].freq_mhz, Some(4579));
    assert!(close(
        s.cores[14].active_pct.unwrap(),
        34.578_606_486_320_496
    ));
}

#[test]
fn per_core_residency_tracks_scheduler_load() {
    // The hardware view (active residency) and the scheduler view (ticks)
    // should agree closely. A wrong core mapping would break this badly.
    let s = build(&fixture());
    for c in &s.cores {
        let active = c.active_pct.unwrap();
        assert!(
            (active - c.total_pct).abs() < 12.0,
            "cpu{} load {:.1} vs active {:.1}",
            c.logical_id,
            c.total_pct,
            active
        );
    }
}

#[test]
fn power_temps_and_memory() {
    let s = build(&fixture());
    let p = s.power.as_ref().unwrap();
    assert!(close(p.cpu_w.unwrap(), 12.086_408_615_112_305));
    assert!(close(p.chip_w, 14.779_001_235_961_914));
    assert!(close(p.system_w.unwrap(), 22.279_809_951_782_227));
    let g = s.gpu.as_ref().unwrap();
    assert_eq!(g.freq_mhz, Some(338));
    assert!(close(g.active_pct, 9.264_254_570_007_324));
    let t = s.temps.as_ref().unwrap();
    assert!(close(t.cpu_c.unwrap(), 51.889_705_657_958_984));
    let m = s.memory.as_ref().unwrap();
    assert_eq!(m.ram_used, 21_065_744_384);
    assert_eq!(m.pressure_pct, Some(48));
}

#[test]
fn unavailable_power_changes_nothing_else() {
    let f = fixture();
    let with = build(&f);
    let without = build_with(&f, &PowerReading::Unavailable("IOReport gone".into()));

    assert_eq!(
        without.power_status,
        SourceStatus::Unavailable {
            reason: "IOReport gone".into()
        }
    );
    assert_eq!(without.power, None);
    assert_eq!(without.gpu, None);
    assert_eq!(without.temps, None);
    assert_eq!(without.memory, with.memory);
    assert!(without.memory.is_some());
    assert!(
        without
            .clusters
            .iter()
            .all(|c| c.freq_mhz.is_none() && c.active_pct.is_none())
    );
    assert!(without.cores.iter().all(|c| c.freq_mhz.is_none()));

    // Load, clusters and processes are identical.
    assert_eq!(without.cpu_total_pct, with.cpu_total_pct);
    assert_eq!(without.processes, with.processes);
    let loads = |s: &Snapshot| s.clusters.iter().map(|c| c.load_pct).collect::<Vec<_>>();
    assert_eq!(loads(&without), loads(&with));
}

#[test]
fn mismatched_tiers_keep_totals_and_explain() {
    let f = fixture();
    let PowerReading::Available(mut sample) = f.power.clone() else {
        panic!("fixture has power")
    };
    sample.tiers.pop();
    let s = build_with(&f, &PowerReading::Available(sample));
    assert_eq!(s.power_status, SourceStatus::Available);
    assert!(s.power_note.as_deref().unwrap().contains("1 CPU tiers"));
    assert!(s.cores.iter().all(|c| c.freq_mhz.is_none()));
    assert!(close(
        s.power.unwrap().cpu_w.unwrap(),
        12.086_408_615_112_305
    ));
}

fn cell<'a>(header: &str, row: &'a str, name: &str) -> &'a str {
    let i = header
        .split(',')
        .position(|h| h == name)
        .unwrap_or_else(|| panic!("no column {name}"));
    row.split(',').nth(i).unwrap()
}

#[test]
fn system_csv_header_and_row() {
    let f = fixture();
    let s = build(&f);
    let start_ms = s.taken_at_ms - 1_000;
    let mut csv = SystemCsv::new(Vec::new(), &s, start_ms).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    let (header, row) = (lines[0], lines[1]);
    assert_eq!(header.split(',').count(), row.split(',').count());

    assert!(header.starts_with("t_ms,elapsed_s,interval_ms,cpu_pct,cpu_user_pct,cpu_sys_pct,super_load_pct,super_mhz,super_active_pct,performance_load_pct,"));
    assert!(header.contains(",c0_load_pct,c0_mhz,c0_active_pct,c1_"));
    assert!(header.contains(",cpu14_pct,cpu14_mhz,cpu14_active_pct,cpu_w,"));
    assert!(header.contains(",processes,threads,restricted,"));
    // Later additions stay at the end.
    assert!(header.ends_with(
        ",super_capacity_pct,performance_capacity_pct,cpu_w_source,cpu_w_age_ms,fan_rpm,\
         net_in_per_s,net_out_per_s,disk_read_per_s,disk_written_per_s,battery_pct,battery_w"
    ));
    assert_eq!(cell(header, row, "super_capacity_pct"), "", "old fixture");
    assert_eq!(cell(header, row, "cpu_w_source"), "unknown");

    assert_eq!(cell(header, row, "t_ms"), s.taken_at_ms.to_string());
    assert_eq!(cell(header, row, "elapsed_s"), "1.000");
    assert_eq!(cell(header, row, "super_mhz"), "4579");
    assert_eq!(
        cell(header, row, "c0_mhz"),
        "",
        "idle cluster has no frequency"
    );
    assert_eq!(cell(header, row, "c0_active_pct"), "0.00");
    assert_eq!(cell(header, row, "c2_active_pct"), "34.62");
    assert_eq!(cell(header, row, "cpu5_mhz"), "1921");
    assert_eq!(cell(header, row, "cpu_w"), "12.086");
    assert_eq!(cell(header, row, "chip_w"), "14.779");
    assert_eq!(cell(header, row, "gpu_mhz"), "338");
    assert_eq!(cell(header, row, "cpu_temp_c"), "51.9");
    assert_eq!(cell(header, row, "mem_pressure_pct"), "48");
    assert_eq!(cell(header, row, "processes"), "2");
    assert_eq!(cell(header, row, "restricted"), "1");
}

#[test]
fn system_csv_without_power_leaves_cells_empty() {
    let f = fixture();
    let s = build_with(&f, &PowerReading::Unavailable("off".into()));
    let mut csv = SystemCsv::new(Vec::new(), &s, s.taken_at_ms).unwrap();
    csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    let (header, row) = text.split_once('\n').unwrap();
    for name in [
        "cpu_w",
        "chip_w",
        "super_mhz",
        "c2_active_pct",
        "cpu_temp_c",
    ] {
        assert_eq!(cell(header, row, name), "", "{name}");
    }
    assert_ne!(cell(header, row, "cpu_pct"), "");
    assert_ne!(cell(header, row, "ram_used"), "");
}

#[test]
fn process_csv_filters_sorts_and_escapes() {
    let mut f = fixture();
    // Give `yes` a name that needs quoting.
    let yes = f.cur.processes.iter_mut().find(|p| p.pid == YES).unwrap();
    yes.bsd.as_mut().unwrap().name = "yes, \"really\"".into();
    let s = build(&f);

    let mut csv = ProcessCsv::new(Vec::new(), s.taken_at_ms - 1_000, 0.5).unwrap();
    let written = csv.write(&s).unwrap();
    let text = String::from_utf8(csv.into_inner()).unwrap();
    let lines: Vec<&str> = text.lines().collect();

    // launchd is restricted (no CPU %), so only `yes` is written.
    assert_eq!(written, 1);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("t_ms,elapsed_s,pid,ppid,name,user,cpu_pct,cpu_avg_pct,"));
    assert!(lines[1].contains(&format!(",{YES},")));
    assert!(lines[1].contains(",\"yes, \"\"really\"\"\",dev,"));

    // A threshold above `yes` writes nothing.
    let mut none = ProcessCsv::new(Vec::new(), 0, 1000.0).unwrap();
    assert_eq!(none.write(&s).unwrap(), 0);
}

#[test]
fn session_matches_the_separate_writers_and_sums_up() {
    let f = fixture();
    let powered = build(&f);
    let mut unpowered = build_with(&f, &PowerReading::Unavailable("test".into()));
    unpowered.taken_at_ms += 1_000;
    let start = powered.taken_at_ms - 1_000;

    let mut session = Session::new(Vec::new(), Some(Vec::new()), 0.5, start).unwrap();
    assert_eq!(session.summary(), Summary::default());
    session.write(&powered).unwrap();
    session.write(&unpowered).unwrap();
    let summary = session.summary();
    let (system, procs) = session.into_inner();

    // Byte-identical to writing each file on its own.
    let mut sys = SystemCsv::new(Vec::new(), &powered, start).unwrap();
    sys.write(&powered).unwrap();
    sys.write(&unpowered).unwrap();
    assert_eq!(system.unwrap(), sys.into_inner());
    let mut pc = ProcessCsv::new(Vec::new(), start, 0.5).unwrap();
    let proc_rows = pc.write(&powered).unwrap() + pc.write(&unpowered).unwrap();
    assert_eq!(procs.unwrap(), pc.into_inner());

    let dt = powered.interval_ms / 1000.0;
    let chip = powered.power.as_ref().unwrap().chip_w;
    assert_eq!(summary.rows, 2);
    assert_eq!(summary.proc_rows, proc_rows);
    assert!(close(summary.seconds, 2.0 * dt));
    assert!(close(summary.cpu_avg_pct.unwrap(), powered.cpu_total_pct));
    assert!(close(summary.cpu_peak_pct.unwrap(), powered.cpu_total_pct));
    // Power covers only the tick that had it.
    assert!(close(summary.chip_avg_w.unwrap(), chip));
    assert!(close(summary.chip_peak_w.unwrap(), chip));
    assert!(close(summary.energy_j.unwrap(), chip * dt));
    assert_eq!(
        summary.cpu_temp_max_c,
        powered.temps.as_ref().and_then(|t| t.cpu_c)
    );
}

#[test]
fn session_without_power_or_process_file() {
    let f = fixture();
    let s = build_with(&f, &PowerReading::Unavailable("test".into()));
    let mut session = Session::new(Vec::new(), None, 0.5, s.taken_at_ms).unwrap();
    session.write(&s).unwrap();
    let summary = session.summary();
    assert_eq!((summary.rows, summary.proc_rows), (1, 0));
    assert_eq!(summary.chip_avg_w, None);
    assert_eq!(summary.energy_j, None);
    assert_eq!(summary.cpu_temp_max_c, None);
    let (system, procs) = session.into_inner();
    assert_eq!(
        String::from_utf8(system.unwrap()).unwrap().lines().count(),
        2
    );
    assert!(procs.is_none());
}
