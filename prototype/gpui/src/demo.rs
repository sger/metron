//! Made-up data, for the tests and for `-demo`: the same invented Mac as in
//! the Swift app's pictures (`MetronSnapshotTests/Fixtures.swift`), so that
//! both can be laid on top of each other.

use metron_sampler::*;

/// The newest second in the pictures.
pub const LAST: i64 = 299;
/// 15 Jan 2026, 10:00:00 UTC.
const NOW_MS: i64 = 1_768_471_200_000;
/// When syncd spikes.
pub const SPIKE: i64 = 250;
pub const PINNED: &str = "Orbit Helper (Renderer)";

struct Proc {
    pid: i32,
    parent: i32,
    name: &'static str,
    /// Average CPU %, or nothing for a process macOS hides from us.
    cpu: Option<f64>,
    path: &'static str,
    megabytes: u64,
    top_share: f64,
    gpu: f64,
    /// KB/s received; a tenth of it is sent.
    network: f64,
}

const PROCS: [Proc; 14] = {
    const fn p(
        (pid, parent): (i32, i32),
        name: &'static str,
        cpu: Option<f64>,
        path: &'static str,
        megabytes: u64,
        [top_share, gpu, network]: [f64; 3],
    ) -> Proc {
        Proc {
            pid,
            parent,
            name,
            cpu,
            path,
            megabytes,
            top_share,
            gpu,
            network,
        }
    }
    const ORBIT: &str = "/Applications/Orbit.app/Contents/MacOS/Orbit";
    const QUILL: &str = "/Applications/Quill.app/Contents/MacOS/Quill";
    const BIN: &str = "/usr/local/bin/tool";
    const NONE: [f64; 3] = [0.5, 0.0, 0.0];
    [
        p((1, 0), "launchd", None, BIN, 0, NONE),
        p((160, 1), "WindowServer", None, BIN, 0, NONE),
        p((212, 1), "indexerd", None, BIN, 0, NONE),
        p((940, 1), "syncd", Some(1.2), BIN, 22, [0.0, 0.0, 310.0]),
        p((2101, 1), "Orbit", Some(14.0), ORBIT, 612, [0.7, 0.0, 42.0]),
        p(
            (2138, 2101),
            "Orbit Helper (GPU)",
            Some(9.0),
            ORBIT,
            240,
            [0.8, 17.0, 0.0],
        ),
        p(
            (2140, 2101),
            PINNED,
            Some(46.0),
            ORBIT,
            918,
            [0.9, 0.0, 0.0],
        ),
        p((2155, 2101), PINNED, Some(0.0), ORBIT, 130, NONE),
        p((3010, 1), "Quill", Some(6.0), QUILL, 488, [0.6, 2.5, 0.0]),
        p((3200, 3010), "shell", Some(0.0), BIN, 6, NONE),
        p((3305, 3200), "build", Some(3.0), BIN, 74, NONE),
        p(
            (3311, 3305),
            "compiler",
            Some(310.0),
            BIN,
            1420,
            [0.62, 0.0, 0.0],
        ),
        p((3490, 3200), "paused-job", Some(0.0), BIN, 12, NONE),
        p((3502, 3305), "leftover", Some(0.0), BIN, 0, NONE),
    ]
};

/// Smooth, repeatable movement around an average.
fn wave(average: f64, second: i64, phase: i64) -> f64 {
    let t = (second + phase * 17) as f64;
    (average * (1.0 + 0.25 * (t / 11.0).sin() + 0.12 * (t / 3.7).sin())).max(0.0)
}

fn row(p: &Proc, second: i64) -> ProcessRow {
    let spikes = p.name == "syncd" && (SPIKE..SPIKE + 5).contains(&second);
    let now = |average| {
        if spikes {
            140.0
        } else {
            wave(average, second, p.pid.into())
        }
    };
    let cpu = p.cpu.map(now);
    let own = |v: f64| p.cpu.map(|_| v);
    ProcessRow {
        gpu_pct: Some(if p.name == "WindowServer" {
            4.2
        } else {
            wave(p.gpu, second, p.pid.into())
        }),
        path: Some(p.path.into()),
        top_tier_cpu_pct: cpu.map(|c| c * p.top_share),
        cpu_avg_pct: p.cpu,
        footprint_bytes: p.cpu.map(|_| p.megabytes << 20),
        net_in_per_s: own(wave(p.network * 1024.0, second, 1)),
        net_out_per_s: own(p.network * 102.0),
        ..process(p.pid, p.parent, p.name, cpu)
    }
}

pub fn process(pid: i32, ppid: i32, name: &str, cpu: Option<f64>) -> ProcessRow {
    let known = |v: f64| cpu.map(|_| v);
    let cpu_or_none = cpu.unwrap_or(0.0);
    ProcessRow {
        pid,
        ppid: Some(ppid),
        name: name.into(),
        uid: Some(501),
        user: Some("someone".into()),
        start_time_ms: cpu.map(|_| 1_000),
        path: None,
        app_id: None,
        script: (name == "build").then(|| "build.py".into()),
        status: Some(match name {
            "paused-job" => ProcessStatus::Stopped,
            _ => ProcessStatus::Running,
        }),
        threads: Some(4),
        cpu_pct: cpu,
        cpu_avg_pct: cpu,
        top_tier_cpu_pct: known(cpu_or_none * 0.6),
        cpu_time_ns: None,
        top_tier_time_ns: None,
        qos: None,
        qos_times: None,
        footprint_bytes: known(20e6 + cpu_or_none * 9e6).map(|v| v as u64),
        neural_bytes: None,
        gpu_pct: known(0.0),
        net_in_per_s: known(0.0),
        net_out_per_s: known(0.0),
        disk_read: None,
        disk_written: None,
        disk_read_per_s: known(0.0),
        disk_written_per_s: known(0.0),
        wakeups: None,
        wakeups_per_s: None,
        energy_nj: None,
        power_w: known(cpu_or_none * 0.021),
        nice: Some(0),
        demoted: Some(false),
        restricted: cpu.is_none(),
        failed: vec![],
    }
}

/// The made-up Mac. In second `LAST` one process has just started and
/// another has ended.
pub fn snapshot(second: i64) -> Snapshot {
    let mut processes: Vec<ProcessRow> = PROCS.iter().map(|p| row(p, second)).collect();
    let job = |pid, name, cpu, megabytes, top_share| {
        let job = Proc {
            pid,
            parent: 3305,
            name,
            cpu: Some(cpu),
            path: "/usr/local/bin/tool",
            megabytes,
            top_share,
            gpu: 0.0,
            network: 0.0,
        };
        row(&job, second)
    };
    processes.push(if second < LAST {
        job(3400, "packager", 88.0, 210, 0.5)
    } else {
        job(3611, "linker", 96.0, 540, 0.95)
    });
    if second >= 40 && second % 40 < 5 {
        let pid = 4000 + (second / 40) as i32;
        processes.push(job(pid, "linter", 70.0, 34, 0.5));
    }

    let of_cluster = [
        wave(34.0, second, 2),
        wave(18.0, second, 3),
        wave(62.0, second, 1),
    ];
    let mhz = [2890u32, 2890, 4310];
    let core = |id: u32| {
        let cluster = id as usize / 5;
        let load = (of_cluster[cluster] * (0.6 + 0.2 * f64::from(id % 5))).min(100.0);
        CoreSample {
            logical_id: id,
            tier: usize::from(id < 10),
            cluster_id: id / 5,
            user_pct: load * 0.8,
            system_pct: load * 0.2,
            total_pct: load,
            freq_mhz: Some(mhz[cluster]),
            active_pct: Some(load),
        }
    };
    let cores: Vec<CoreSample> = (0..15).map(core).collect();
    let load = |ids: std::ops::Range<usize>| {
        let count = ids.len() as f64;
        cores[ids].iter().map(|c| c.total_pct).sum::<f64>() / count
    };
    let tier = |index, name: &str, core_count, cluster_ids: &[u32], load_pct| {
        let (now, most) = [(4310, 4608), (2890, 4380)][index];
        TierInfo {
            index,
            name: name.into(),
            core_count,
            cluster_ids: cluster_ids.to_vec(),
            load_pct,
            freq_mhz: Some(now),
            active_pct: Some(load_pct),
            max_freq_mhz: Some(most),
            capacity_pct: Some(load_pct * f64::from(now) / f64::from(most)),
        }
    };
    let clusters = (0..3usize).map(|c| {
        let (load, most) = (load(c * 5..c * 5 + 5), [4380.0, 4380.0, 4608.0][c]);
        ClusterSample {
            cluster_id: c as u32,
            tier: usize::from(c < 2),
            logical_ids: (c as u32 * 5..c as u32 * 5 + 5).collect(),
            load_pct: load,
            freq_mhz: Some(mhz[c]),
            active_pct: Some(load),
            capacity_pct: Some(load * f64::from(mhz[c]) / most),
        }
    });
    let total = load(0..15);
    let gb = 1u64 << 30;
    let mb = 1_048_576.0;
    let taken_at_ms = (NOW_MS - (LAST - second) * 1000) as u64;
    Snapshot {
        taken_at_ms,
        interval_ms: 1000.0,
        chip: "Apple M5 Pro".into(),
        topology_source: TopologySource::DeviceTree,
        tiers: vec![
            tier(0, "Super", 5, &[2], load(10..15)),
            tier(1, "Performance", 10, &[0, 1], load(0..10)),
        ],
        clusters: clusters.collect(),
        power_status: SourceStatus::Available,
        power_note: None,
        power: Some(PowerInfo {
            cpu_w: Some(wave(11.4, second, 4)),
            cpu_source: CpuPowerSource::Measured,
            cpu_age_ms: 0,
            gpu_w: wave(1.9, second, 5),
            ane_w: 0.0,
            ram_w: 0.84,
            chip_w: wave(14.6, second, 4),
            system_w: Some(21.3),
        }),
        gpu: Some(GpuInfo {
            freq_mhz: Some(712),
            active_pct: wave(23.0, second, 5),
        }),
        temps: Some(Temps {
            cpu_c: Some(61.0),
            gpu_c: Some(54.0),
        }),
        fans: vec![FanInfo {
            name: "Fan 1".into(),
            rpm: 1204,
            max_rpm: Some(4900),
        }],
        memory: Some(MemoryInfo {
            ram_total: 48 * gb,
            ram_used: 31 * gb,
            swap_total: 4 * gb,
            swap_used: gb,
            pressure_pct: Some(wave(38.0, second, 6) as u8),
        }),
        network: Some(NetworkInfo {
            in_per_s: wave(380.0 * 1024.0, second, 1),
            out_per_s: wave(46.0 * 1024.0, second, 7),
            vpn_in_per_s: 0.0,
            vpn_out_per_s: 0.0,
        }),
        disk: Some(DiskInfo {
            read_per_s: wave(4.1 * mb, second, 8),
            written_per_s: wave(1.3 * mb, second, 9),
            drives: vec![],
        }),
        battery: None,
        process_gpu: None,
        process_network: None,
        apps: vec![],
        cpu_user_pct: total * 0.8,
        cpu_system_pct: total * 0.2,
        cpu_total_pct: total,
        process_count: processes.len(),
        thread_count: 214,
        restricted_count: 3,
        load_avg: Some([4.21, 3.87, 3.02]),
        boot_time_ms: Some((NOW_MS - 266_400_000) as u64),
        processes,
        cores,
    }
}
