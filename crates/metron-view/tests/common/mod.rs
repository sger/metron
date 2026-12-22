//! Made-up rows and snapshots with only the fields the logic reads.
#![allow(dead_code)] // each test file uses some of it

use std::sync::Arc;

use metron_model::{Event, EventKind};
use metron_sampler::{
    AppInfo, CpuPowerSource, MemoryInfo, PowerInfo, ProcessRow, Snapshot, SourceStatus, TierInfo,
    TopologySource,
};
use metron_view::list::{Arrangement, Query, arrange};

/// A row owned by "dev", with its average equal to its CPU %.
pub fn row(pid: i32, name: &str, cpu: impl Into<Option<f64>>) -> ProcessRow {
    let cpu = cpu.into();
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
        status: Some(metron_sampler::ProcessStatus::Running),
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

pub fn child(parent: i32, row: ProcessRow) -> ProcessRow {
    ProcessRow {
        ppid: Some(parent),
        ..row
    }
}

pub fn started(ms: u64, row: ProcessRow) -> ProcessRow {
    ProcessRow {
        start_time_ms: Some(ms),
        ..row
    }
}

/// A snapshot `second` seconds after the epoch, with two tiers.
pub fn snapshot(second: u64, processes: Vec<ProcessRow>) -> Snapshot {
    let tier = |index: usize, name: &str, load_pct| TierInfo {
        index,
        name: name.to_owned(),
        core_count: 5,
        cluster_ids: vec![index as u32],
        load_pct,
        freq_mhz: None,
        active_pct: None,
        max_freq_mhz: None,
        capacity_pct: None,
    };
    Snapshot {
        taken_at_ms: second * 1000,
        interval_ms: 1000.0,
        chip: "Test".to_owned(),
        topology_source: TopologySource::DeviceTree,
        tiers: vec![tier(0, "Super", 20.0), tier(1, "Performance", 5.0)],
        clusters: Vec::new(),
        cores: Vec::new(),
        power_status: SourceStatus::Available,
        power_note: None,
        power: Some(power(0.0)),
        gpu: None,
        temps: None,
        fans: Vec::new(),
        memory: Some(MemoryInfo {
            ram_total: 0,
            ram_used: 0,
            swap_total: 0,
            swap_used: 0,
            pressure_pct: Some(40),
        }),
        network: None,
        disk: None,
        battery: None,
        process_gpu: None,
        process_network: None,
        apps: Vec::new(),
        process_count: processes.len(),
        processes,
        cpu_user_pct: 10.0,
        cpu_system_pct: 0.0,
        cpu_total_pct: 10.0,
        thread_count: 0,
        restricted_count: 0,
        load_avg: None,
        boot_time_ms: None,
    }
}

/// A fresh measurement, with a chip that uses 3 W.
pub fn power(cpu: impl Into<Option<f64>>) -> PowerInfo {
    PowerInfo {
        cpu_w: cpu.into(),
        cpu_source: CpuPowerSource::Measured,
        cpu_age_ms: 0,
        gpu_w: 0.0,
        ane_w: 0.0,
        ram_w: 0.0,
        chip_w: 3.0,
        system_w: None,
    }
}

pub fn app(id: u64, name: &str) -> AppInfo {
    AppInfo {
        id,
        name: name.to_owned(),
        path: Some(format!("/Applications/{name}.app")),
    }
}

pub fn event(time_ms: u64, kind: EventKind, name: &str) -> Event {
    Event {
        time_ms,
        kind,
        pid: None,
        name: name.to_owned(),
        detail: "90% CPU".to_owned(),
    }
}

/// Everything `arrange` takes, with nothing special in it.
#[derive(Clone, Default)]
pub struct List {
    pub rows: Vec<ProcessRow>,
    pub exited: Vec<ProcessRow>,
    pub apps: Vec<AppInfo>,
    pub collapsed: Vec<i32>,
}

impl List {
    pub fn of(rows: &[ProcessRow]) -> Self {
        Self {
            rows: rows.to_vec(),
            ..Self::default()
        }
    }

    pub fn exited(mut self, rows: &[ProcessRow]) -> Self {
        self.exited = rows.to_vec();
        self
    }

    pub fn arrange(&self, query: &Query) -> Arrangement {
        let mut s = snapshot(1, self.rows.clone());
        s.apps = self.apps.clone();
        let exited: Vec<Arc<ProcessRow>> = self.exited.iter().cloned().map(Arc::new).collect();
        let collapsed = self.collapsed.iter().copied().collect();
        arrange(&Arc::new(s), &exited, query, &collapsed)
    }
}

pub fn names(names: &[&str]) -> std::collections::HashSet<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}
