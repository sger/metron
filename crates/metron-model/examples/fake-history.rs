//! Writes a made-up history for trying out the Timeline:
//!
//! ```sh
//! cargo run --release -p metron-model --example fake-history -- <folder> <end, Unix ms> [days]
//! ```
//!
//! The same arguments always write the same files. The days have a quiet
//! night, two builds, a spike every few hours and a Mac that sleeps from
//! 02:00 to 06:00 UTC.

use std::path::Path;

use metron_model::AlertRule;
use metron_model::history::{Header, Limits, Recorder, Writer};
use metron_sampler::{
    ClusterSample, CpuPowerSource, GpuInfo, MemoryInfo, PowerInfo, ProcessRow, QosClass, Snapshot,
    SourceStatus, Temps, ThermalState, TierInfo, TopologySource,
};

const NAMES: [&str; 24] = [
    "WindowServer",
    "Xcode",
    "Safari",
    "Music",
    "Code Helper (Renderer)",
    "node",
    "mds_stores",
    "Mail",
    "Finder",
    "Slack Helper",
    "coreaudiod",
    "Dock",
    "iTerm2",
    "zsh",
    "postgres",
    "redis",
    "backupd",
    "photoanalysisd",
    "cloudd",
    "bird",
    "trustd",
    "Notes",
    "Calendar",
    "Preview",
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, dir, end, rest @ ..] = &args[..] else {
        eprintln!("usage: fake-history <folder> <end, Unix ms> [days]");
        std::process::exit(2);
    };
    let end_s: u64 = end.parse::<u64>().expect("a time in ms") / 1000;
    let days: u64 = rest
        .first()
        .map_or(7, |d| d.parse().expect("a number of days"));

    let header = Header::new(
        "0.2.0",
        "Apple M5 Pro",
        vec!["Super".into(), "Performance".into()],
    )
    .with_cores(15);
    let mut writer = Writer::new(Path::new(dir), header, Limits::default());
    let mut recorder = Recorder::default();
    recorder.set_rules(vec![AlertRule {
        id: "1".into(),
        enabled: true,
        name_match: "rustc".into(),
        threshold_pct: 600.0,
        hold_seconds: 30.0,
        notify: false,
    }]);
    let mut random = Random(42);
    for t in (end_s - days * 86_400 + 2..=end_s).step_by(2) {
        if (2 * 3600..6 * 3600).contains(&(t % 86_400)) {
            continue;
        }
        let snapshot = tick(t, &mut random);
        let building = is_building(t);
        let thermal = if building && t % 1200 > 600 {
            ThermalState::Fair
        } else {
            ThermalState::Nominal
        };
        writer.write(&recorder.ingest(&snapshot, Some(thermal)));
    }
    if let Some(e) = writer.error() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// 09:20 to 09:50 and 14:00 to 14:20 UTC.
fn is_building(t: u64) -> bool {
    let minute = t % 86_400 / 60;
    (560..590).contains(&minute) || (840..860).contains(&minute)
}

fn tick(t: u64, random: &mut Random) -> Snapshot {
    let hour = t % 86_400 / 3600;
    let day = if (7..20).contains(&hour) { 1.0 } else { 0.25 };
    let mut processes: Vec<ProcessRow> = NAMES
        .iter()
        .zip(500..)
        .map(|(name, pid)| {
            let share = 30.0 / f64::from(pid - 498);
            process(pid, name, share * day * (0.5 + random.next()), 1.0)
        })
        .collect();
    // The long tail: too little for a sample, but part of every minute.
    for i in 0..66 {
        let cpu = 0.05 + 0.3 * random.next();
        processes.push(process(
            2000 + i,
            &format!("com.example.helper{i}"),
            cpu,
            0.2,
        ));
    }
    if is_building(t) {
        for i in 0..8 {
            processes.push(process(9000 + i, "rustc", 70.0 + 30.0 * random.next(), 0.6));
        }
    }
    // A spike for 6 s: calm average, high CPU.
    if t % (3 * 3600 + 700) < 6 {
        let mut spike = process(700, "photolibraryd", 180.0, 0.9);
        spike.cpu_avg_pct = Some(2.0);
        processes.push(spike);
    } else {
        processes.push(process(700, "photolibraryd", 1.0, 0.1));
    }

    let cores = processes.iter().filter_map(|p| p.cpu_pct).sum::<f64>() / 100.0;
    let top = processes
        .iter()
        .filter_map(|p| p.top_tier_cpu_pct)
        .sum::<f64>()
        / 100.0;
    let (top, rest) = (
        top.min(5.0) / 5.0 * 100.0,
        (cores - top).clamp(0.0, 10.0) * 10.0,
    );
    let tier = |index, name: &str, core_count, cluster_ids, load: f64| TierInfo {
        index,
        name: name.into(),
        core_count,
        cluster_ids,
        load_pct: load,
        freq_mhz: Some(1200 + (load * 30.0) as u32),
        active_pct: Some(load),
        max_freq_mhz: Some(4400),
        capacity_pct: Some(load * (1200.0 + load * 30.0) / 4400.0),
    };
    let cluster = |cluster_id, tier, load_pct| ClusterSample {
        cluster_id,
        tier,
        logical_ids: Vec::new(),
        load_pct,
        freq_mhz: None,
        active_pct: None,
        capacity_pct: None,
    };
    let total = (cores / 15.0 * 100.0).min(100.0);
    Snapshot {
        taken_at_ms: t * 1000,
        interval_ms: 2000.0,
        chip: "Apple M5 Pro".into(),
        topology_source: TopologySource::Assumed,
        tiers: vec![
            tier(0, "Super", 5, vec![2], top),
            tier(1, "Performance", 10, vec![0, 1], rest),
        ],
        clusters: vec![cluster(2, 0, top), cluster(0, 1, rest), cluster(1, 1, rest)],
        cores: Vec::new(),
        power_status: SourceStatus::Available,
        power_note: None,
        power: Some(PowerInfo {
            cpu_w: Some(0.4 + total * 0.35),
            cpu_source: CpuPowerSource::Measured,
            cpu_age_ms: 0,
            gpu_w: 0.3,
            ane_w: 0.0,
            ram_w: 0.2 + total * 0.02,
            chip_w: 0.9 + total * 0.37,
            system_w: Some(5.0 + total * 0.5),
        }),
        gpu: Some(GpuInfo {
            freq_mhz: Some(500),
            active_pct: 8.0 * day,
        }),
        temps: Some(Temps {
            cpu_c: Some(42.0 + total * 0.45),
            gpu_c: Some(41.0),
        }),
        fans: Vec::new(),
        memory: Some(MemoryInfo {
            ram_total: 48 << 30,
            ram_used: 20 << 30,
            swap_total: 0,
            swap_used: 0,
            pressure_pct: Some(if is_building(t) { 58 } else { 34 }),
        }),
        network: None,
        disk: None,
        battery: None,
        process_gpu: None,
        process_network: None,
        apps: Vec::new(),
        process_count: processes.len(),
        processes,
        cpu_user_pct: total * 0.7,
        cpu_system_pct: total * 0.3,
        cpu_total_pct: total,
        thread_count: 3000,
        restricted_count: 0,
        load_avg: None,
        boot_time_ms: None,
    }
}

fn process(pid: i32, name: &str, cpu: f64, on_top: f64) -> ProcessRow {
    ProcessRow {
        pid,
        ppid: Some(1),
        name: name.into(),
        uid: Some(501),
        user: Some("dev".into()),
        start_time_ms: Some(1_700_000_000_000 + pid as u64),
        path: None,
        app_id: None,
        script: None,
        status: None,
        threads: None,
        cpu_pct: Some(cpu),
        cpu_avg_pct: Some(cpu),
        top_tier_cpu_pct: Some(cpu * on_top),
        cpu_time_ns: None,
        top_tier_time_ns: None,
        qos: Some(if on_top > 0.5 {
            QosClass::UserInitiated
        } else {
            QosClass::Utility
        }),
        qos_times: None,
        footprint_bytes: Some((pid as u64 * 37 % 900 + 20) << 20),
        neural_bytes: None,
        gpu_pct: None,
        net_in_per_s: None,
        net_out_per_s: None,
        disk_read: None,
        disk_written: None,
        disk_read_per_s: None,
        disk_written_per_s: None,
        wakeups: None,
        wakeups_per_s: None,
        energy_nj: None,
        power_w: None,
        nice: None,
        demoted: None,
        restricted: false,
        failed: Vec::new(),
    }
}

/// Numbers from 0 to 1 that only look random.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / (1_u64 << 24) as f64
    }
}
