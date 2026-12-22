//! Figures of several processes added up, and the totals above the columns.

use std::collections::BTreeMap;

use metron_sampler::{AppInfo, ProcessRow, Snapshot};

use super::{app_row_id, sum};
use crate::columns::Column;
use crate::format::{bytes, bytes_per_s, power};

/// Several processes added up. A figure none of them has stays `None`.
/// Memory they share counts for each of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcessTotals {
    pub count: usize,
    pub cpu_pct: Option<f64>,
    pub cpu_avg_pct: Option<f64>,
    pub top_tier_cpu_pct: Option<f64>,
    pub cpu_time_ns: Option<u64>,
    pub top_tier_time_ns: Option<u64>,
    pub threads: Option<u32>,
    pub footprint_bytes: Option<u64>,
    pub neural_bytes: Option<u64>,
    pub gpu_pct: Option<f64>,
    pub net_in_per_s: Option<f64>,
    pub net_out_per_s: Option<f64>,
    pub disk_read: Option<u64>,
    pub disk_written: Option<u64>,
    pub disk_read_per_s: Option<f64>,
    pub disk_written_per_s: Option<f64>,
    pub wakeups: Option<u64>,
    pub wakeups_per_s: Option<f64>,
    pub energy_nj: Option<u64>,
    pub power_w: Option<f64>,
}

/// Runs `$do!(field)` for every figure that adds up, so that no list of
/// them can miss one.
macro_rules! each_figure {
    ($do:ident) => {
        $do!(cpu_pct);
        $do!(cpu_avg_pct);
        $do!(top_tier_cpu_pct);
        $do!(cpu_time_ns);
        $do!(top_tier_time_ns);
        $do!(threads);
        $do!(footprint_bytes);
        $do!(neural_bytes);
        $do!(gpu_pct);
        $do!(net_in_per_s);
        $do!(net_out_per_s);
        $do!(disk_read);
        $do!(disk_written);
        $do!(disk_read_per_s);
        $do!(disk_written_per_s);
        $do!(wakeups);
        $do!(wakeups_per_s);
        $do!(energy_nj);
        $do!(power_w);
    };
}

impl ProcessTotals {
    pub fn add(&mut self, r: &ProcessRow) {
        self.count += 1;
        macro_rules! add {
            ($field:ident) => {
                if let Some(v) = r.$field {
                    self.$field = Some(self.$field.unwrap_or_default() + v);
                }
            };
        }
        each_figure!(add);
    }

    /// `base` with these figures instead of its own.
    pub(super) fn on(&self, mut base: ProcessRow) -> ProcessRow {
        macro_rules! set {
            ($field:ident) => {
                base.$field = self.$field;
            };
        }
        each_figure!(set);
        base
    }

    /// The row of an app whose processes these are.
    pub(super) fn app_row(&self, app: &AppInfo, user: Option<String>) -> ProcessRow {
        self.on(ProcessRow {
            pid: app_row_id(app.id),
            name: app.name.clone(),
            user,
            path: app.path.clone(),
            app_id: Some(app.id),
            restricted: self.cpu_pct.is_none(),
            ppid: None,
            uid: None,
            start_time_ms: None,
            script: None,
            status: None,
            qos: None,
            qos_times: None,
            nice: None,
            demoted: None,
            failed: Vec::new(),
            // Filled in by `on`.
            threads: None,
            cpu_pct: None,
            cpu_avg_pct: None,
            top_tier_cpu_pct: None,
            cpu_time_ns: None,
            top_tier_time_ns: None,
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
        })
    }
}

/// What stands above a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnTotal {
    pub text: String,
    /// What it adds up, for its tooltip.
    pub note: String,
}

/// The whole Mac's figures in the columns' units, or while searching those
/// of the processes found. `listed` is how many the list shows.
pub fn column_totals(
    s: &Snapshot,
    listed: usize,
    matched: Option<&ProcessTotals>,
) -> BTreeMap<Column, ColumnTotal> {
    let mut result = BTreeMap::new();
    let mut add = |column, text: Option<String>, note: &str| {
        if let Some(text) = text {
            let note = note.to_owned();
            result.insert(column, ColumnTotal { text, note });
        }
    };
    let percent = |v: f64| format!("{v:.0}%");

    let all = s.process_count;
    if let Some(m) = matched {
        add(
            Column::Name,
            Some(format!("{} found", m.count)),
            &format!("{all} processes run on this Mac."),
        );
        let found = if m.count == 1 {
            "The process found.".to_owned()
        } else {
            format!("The {} processes found, added up.", m.count)
        };
        let shared = if m.count == 1 {
            found.clone()
        } else {
            format!("{found} Memory they share counts more than once.")
        };
        add(Column::Cpu, m.cpu_pct.map(percent), &found);
        add(Column::TopTier, m.top_tier_cpu_pct.map(percent), &found);
        add(Column::Gpu, m.gpu_pct.map(percent), &found);
        add(Column::Footprint, m.footprint_bytes.map(bytes), &shared);
        let network = sum(m.net_in_per_s, m.net_out_per_s);
        add(Column::Network, network.map(bytes_per_s), &found);
        let disk = sum(m.disk_read_per_s, m.disk_written_per_s);
        add(Column::DiskIo, disk.map(bytes_per_s), &found);
        add(Column::Energy, m.power_w.map(power), &found);
        return result;
    }

    if listed == all {
        add(
            Column::Name,
            Some(format!("{all} processes")),
            &format!("{all} processes run on this Mac."),
        );
    } else {
        add(
            Column::Name,
            Some(format!("{listed} of {all} processes")),
            "The active ones, of all processes on this Mac. “All” in the toolbar lists every one.",
        );
    }

    let less = "The rows can add up to less, because macOS hides the figures of other users' \
                processes.";
    let busy = |load: f64, cores: u32, name: &str| {
        let used = load * f64::from(cores) / 100.0;
        format!("This Mac: {used:.1} of {cores} {name}cores busy. {less}")
    };
    let cores: u32 = s.tiers.iter().map(|t| t.core_count).sum();
    if cores > 0 {
        add(
            Column::Cpu,
            Some(percent(s.cpu_total_pct * f64::from(cores))),
            &busy(s.cpu_total_pct, cores, ""),
        );
    }
    // Only with two tiers does macOS say what ran where.
    if s.tiers.len() == 2
        && let Some(top) = s.tiers.iter().min_by_key(|t| t.index)
    {
        add(
            Column::TopTier,
            Some(percent(top.load_pct * f64::from(top.core_count))),
            &busy(top.load_pct, top.core_count, &format!("{} ", top.name)),
        );
    }
    add(
        Column::Gpu,
        s.gpu.as_ref().map(|g| percent(g.active_pct)),
        "This Mac: the share of the time the GPU was busy.",
    );
    if let Some(m) = &s.memory {
        let total = bytes(m.ram_total);
        add(
            Column::Footprint,
            Some(bytes(m.ram_used)),
            &format!("This Mac: memory in use, of {total}. {less}"),
        );
    }
    if let Some(n) = &s.network {
        add(
            Column::Network,
            Some(bytes_per_s(n.in_per_s + n.out_per_s)),
            &format!("This Mac: received and sent. {less}"),
        );
    }
    if let Some(d) = &s.disk {
        add(
            Column::DiskIo,
            Some(bytes_per_s(d.read_per_s + d.written_per_s)),
            &format!("This Mac: read from and written to its drives. {less}"),
        );
    }
    add(
        Column::Energy,
        s.power.as_ref().map(|p| power(p.chip_w)),
        "This Mac's whole chip: CPU, GPU, Neural Engine and memory.",
    );
    result
}
