//! The process list's columns: names, help, presets, widths and shades.

use std::collections::BTreeMap;

use metron_sampler::ProcessRow;
use serde::{Deserialize, Serialize};

use crate::list::{disk_per_s, network_per_s};

/// The columns, in their default order. They are saved under the names the
/// Swift app used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Name,
    Pid,
    User,
    Status,
    Threads,
    Cpu,
    CpuAvg,
    /// The last 60 s as a line.
    History,
    TopTier,
    Gpu,
    CpuTime,
    Footprint,
    Neural,
    #[serde(rename = "diskIO")]
    DiskIo,
    Network,
    Wakeups,
    Energy,
    Qos,
    Nice,
    Demoted,
}

impl Column {
    pub const ALL: [Self; 20] = [
        Self::Name,
        Self::Pid,
        Self::User,
        Self::Status,
        Self::Threads,
        Self::Cpu,
        Self::CpuAvg,
        Self::History,
        Self::TopTier,
        Self::Gpu,
        Self::CpuTime,
        Self::Footprint,
        Self::Neural,
        Self::DiskIo,
        Self::Network,
        Self::Wakeups,
        Self::Energy,
        Self::Qos,
        Self::Nice,
        Self::Demoted,
    ];

    /// The title. The fastest tier's column has that tier's own name
    /// ("Super %"), since tier names come from the system.
    pub fn title(self, top_tier: Option<&str>) -> String {
        let title = match self {
            Self::Name => "Name",
            Self::Pid => "PID",
            Self::User => "User",
            Self::Status => "Status",
            Self::Threads => "Threads",
            Self::Cpu => "CPU %",
            Self::CpuAvg => "CPU avg",
            Self::History => "CPU, 60 s",
            Self::TopTier => match top_tier {
                Some(tier) => return format!("{tier} %"),
                None => "Fast tier",
            },
            Self::Gpu => "GPU %",
            Self::CpuTime => "CPU time",
            Self::Footprint => "Memory",
            Self::Neural => "Neural mem",
            Self::DiskIo => "Disk I/O",
            Self::Network => "Network",
            Self::Wakeups => "Wakeups",
            Self::Energy => "Energy",
            Self::Qos => "QoS",
            Self::Nice => "Nice",
            Self::Demoted => "Background",
        };
        title.to_owned()
    }

    /// Which figure the column shows, for its header.
    pub fn help(self, top_tier: Option<&str>) -> Option<String> {
        let help = match self {
            Self::Cpu => "Share of one core over the last tick: 200% is two busy cores.",
            Self::CpuAvg => "Share of one core, averaged over the last 60 s.",
            Self::History => {
                "CPU % over the last 60 s, each line scaled to its own peak (at least 10%)."
            }
            Self::TopTier => {
                return Some(format!(
                    "The part of CPU % that ran on {} cores. The rest ran on the other tier.",
                    top_tier.unwrap_or("the fastest tier's")
                ));
            }
            Self::Gpu => "Share of the time the GPU worked for it, over the last tick.",
            Self::Neural => "Memory it uses for the Neural Engine.",
            Self::Network => {
                "Bytes received and sent per second, without traffic inside this Mac. \
                 macOS only tells this for your own processes."
            }
            Self::Energy => {
                "Average power over the last tick, from macOS's per-process energy counter."
            }
            Self::Qos => {
                "How urgent macOS considers the work: the class that used the most CPU \
                 this tick, or over the process's life when it is idle."
            }
            Self::Demoted => {
                return Some(format!(
                    "Kept off the {} cores, with slower disk and network access. \
                     It asked for that, or Background Mode is on.",
                    top_tier.unwrap_or("fastest")
                ));
            }
            _ => return None,
        };
        Some(help.to_owned())
    }

    /// The line has no single value to sort by; "CPU avg" covers the same
    /// 60 s.
    pub fn is_sortable(self) -> bool {
        self != Self::History
    }

    /// Text sorts A–Z first; numbers sort biggest first.
    pub fn default_ascending(self) -> bool {
        matches!(
            self,
            Self::Name | Self::User | Self::Pid | Self::Status | Self::Qos
        )
    }

    pub fn is_numeric(self) -> bool {
        !matches!(
            self,
            Self::Name | Self::User | Self::Status | Self::History | Self::Qos | Self::Demoted
        )
    }
}

/// Sets of columns to choose from, in the header's menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    /// What a new user sees.
    Essential,
    Cpu,
    MemoryAndDisk,
    Everything,
}

impl Preset {
    pub const ALL: [Self; 4] = [
        Self::Essential,
        Self::Cpu,
        Self::MemoryAndDisk,
        Self::Everything,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Essential => "Essential",
            Self::Cpu => "CPU",
            Self::MemoryAndDisk => "Memory & Disk",
            Self::Everything => "Everything",
        }
    }

    /// In the default order.
    pub fn columns(self) -> &'static [Column] {
        use Column::*;
        match self {
            Self::Essential => &[Name, Cpu, History, TopTier, Gpu, Footprint, Network, Energy],
            Self::Cpu => &[
                Name, Pid, Threads, Cpu, CpuAvg, History, TopTier, CpuTime, Wakeups, Energy, Qos,
                Nice, Demoted,
            ],
            Self::MemoryAndDisk => &[Name, Pid, User, Cpu, Footprint, Neural, DiskIo, Network],
            Self::Everything => &Column::ALL,
        }
    }
}

/// How wide the columns are. The user's widths are kept as they would be in
/// a window that just fits them; a wider window stretches every column alike.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnWidths {
    defaults: BTreeMap<Column, f64>,
    chosen: BTreeMap<Column, f64>,
}

impl ColumnWidths {
    /// Wider than this and the figures are lost in empty space.
    pub const MAX_STRETCH: f64 = 1.6;
    const DEFAULT: f64 = 64.0;

    pub fn new(defaults: BTreeMap<Column, f64>, mut chosen: BTreeMap<Column, f64>) -> Self {
        for width in chosen.values_mut() {
            if !width.is_finite() {
                *width = 0.0;
            }
        }
        Self { defaults, chosen }
    }

    /// What the user chose, for saving.
    pub fn chosen(&self) -> &BTreeMap<Column, f64> {
        &self.chosen
    }

    pub fn minimum(column: Column) -> f64 {
        if column == Column::Name { 120.0 } else { 36.0 }
    }

    fn base(&self, column: Column) -> f64 {
        self.chosen
            .get(&column)
            .or_else(|| self.defaults.get(&column))
            .map_or(Self::DEFAULT, |&w| w)
            .max(Self::minimum(column))
    }

    /// How much wider than chosen the columns are, to fill `available`. A
    /// narrow window takes nothing from them: the list scrolls sideways.
    pub fn stretch(&self, visible: &[Column], spacing: f64, available: f64) -> f64 {
        let columns: f64 = visible.iter().map(|&c| self.base(c)).sum();
        if columns <= 0.0 {
            return 1.0;
        }
        ((available - spacing * visible.len() as f64) / columns).clamp(1.0, Self::MAX_STRETCH)
    }

    pub fn width(&self, column: Column, stretch: f64) -> f64 {
        (self.base(column) * stretch).floor()
    }

    /// The user dragged a column to `width` while it was stretched.
    pub fn choose(&mut self, width: f64, column: Column, stretch: f64) {
        self.chosen.insert(column, width / stretch.max(1.0));
    }
}

/// The strongest [`shade`].
pub const STRONGEST_SHADE: usize = 5;

const MB: f64 = 1_048_576.0;

/// How strongly a cell is shaded, 0 to [`STRONGEST_SHADE`]. The scale is
/// fixed, so the same colour always means the same amount.
pub fn shade(column: Column, r: &ProcessRow) -> usize {
    let (value, steps) = match column {
        // 100 is one whole core.
        Column::Cpu => (r.cpu_pct, CORES),
        Column::CpuAvg => (r.cpu_avg_pct, CORES),
        Column::TopTier => (r.top_tier_cpu_pct, CORES),
        Column::Gpu => (r.gpu_pct, [2.0, 10.0, 25.0, 50.0, 80.0]),
        Column::Footprint => (
            r.footprint_bytes.map(|b| b as f64),
            [512.0, 1024.0, 2048.0, 4096.0, 8192.0].map(|v| v * MB),
        ),
        Column::DiskIo => (disk_per_s(r), TRAFFIC),
        Column::Network => (network_per_s(r), TRAFFIC),
        Column::Energy => (r.power_w, [0.1, 0.5, 1.0, 3.0, 10.0]),
        _ => return 0,
    };
    value.map_or(0, |v| steps.iter().filter(|&&step| v >= step).count())
}

const CORES: [f64; STRONGEST_SHADE] = [5.0, 25.0, 50.0, 100.0, 400.0];
const TRAFFIC: [f64; STRONGEST_SHADE] = [0.1 * MB, MB, 10.0 * MB, 100.0 * MB, 1024.0 * MB];
