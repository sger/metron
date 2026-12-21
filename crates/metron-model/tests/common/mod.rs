//! Made-up snapshots with only the fields the model reads.
#![allow(dead_code)] // each test file uses some of it

pub mod history;

use metron_sampler::{ProcessRow, Snapshot, SourceStatus, TopologySource, UsageReading};

/// A row owned by "dev", with its average equal to its CPU %.
pub fn row(pid: i32, name: &str, cpu: Option<f64>) -> ProcessRow {
    ProcessRow {
        pid,
        ppid: None,
        name: name.to_owned(),
        uid: None,
        user: Some("dev".to_owned()),
        start_time_ms: None,
        path: None,
        app_id: None,
        script: None,
        status: None,
        threads: None,
        cpu_pct: cpu,
        cpu_avg_pct: cpu,
        top_tier_cpu_pct: None,
        cpu_time_ns: None,
        top_tier_time_ns: None,
        qos: None,
        qos_times: None,
        footprint_bytes: None,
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
        restricted: cpu.is_none(),
        failed: Vec::new(),
    }
}

/// [`row`] with a start time, in ms.
pub fn started(pid: i32, name: &str, cpu: f64, start_ms: u64) -> ProcessRow {
    ProcessRow {
        start_time_ms: Some(start_ms),
        ..row(pid, name, Some(cpu))
    }
}

/// A one-second tick, `second` seconds after the epoch.
pub fn snapshot(second: u64, processes: Vec<ProcessRow>) -> Snapshot {
    Snapshot {
        taken_at_ms: second * 1000,
        interval_ms: 1000.0,
        chip: "Test".to_owned(),
        topology_source: TopologySource::Assumed,
        tiers: Vec::new(),
        clusters: Vec::new(),
        cores: Vec::new(),
        power_status: SourceStatus::Available,
        power_note: None,
        power: None,
        gpu: None,
        temps: None,
        fans: Vec::new(),
        memory: None,
        network: None,
        disk: None,
        battery: None,
        process_gpu: None,
        process_network: None,
        apps: Vec::new(),
        process_count: processes.len(),
        processes,
        cpu_user_pct: 0.0,
        cpu_system_pct: 0.0,
        cpu_total_pct: 0.0,
        thread_count: 0,
        restricted_count: 0,
        load_avg: None,
        boot_time_ms: None,
    }
}

/// Per-process figures were read, and cover this many seconds.
pub fn read_over(seconds: f64) -> Option<UsageReading> {
    Some(UsageReading {
        status: SourceStatus::Available,
        interval_ms: Some(seconds * 1000.0),
    })
}

/// [`row`] with GPU % and bytes per second in and out.
pub fn using(mut row: ProcessRow, gpu: f64, received: f64, sent: f64) -> ProcessRow {
    row.gpu_pct = Some(gpu);
    row.net_in_per_s = Some(received);
    row.net_out_per_s = Some(sent);
    row
}
