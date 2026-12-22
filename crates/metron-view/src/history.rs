//! Rolling histories for the graphs and the inspector, fed one snapshot per
//! tick.

use std::collections::{HashMap, HashSet, VecDeque};

use metron_sampler::{ProcessRow, Snapshot};

use crate::busiest::{BusyName, busiest_names};
use crate::list::app_row_id;

/// Adds to the end and drops the oldest once there are more than `capacity`.
pub(crate) fn push_bounded<T>(items: &mut VecDeque<T>, item: T, capacity: usize) {
    while items.len() >= capacity.max(1) {
        items.pop_front();
    }
    items.push_back(item);
}

/// Identifies one process across ticks. Pids get reused, so the start time
/// is part of the key; it is `None` for restricted processes, which then
/// match on the pid alone, and for apps' rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessKey {
    pub pid: i32,
    pub start_time_ms: Option<u64>,
}

impl From<&ProcessRow> for ProcessKey {
    fn from(row: &ProcessRow) -> Self {
        Self {
            pid: row.pid,
            start_time_ms: row.start_time_ms,
        }
    }
}

/// One tick of system-wide figures for the graphs.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemPoint {
    pub time_ms: u64,
    pub cpu_pct: f64,
    /// Load per tier, indexed like [`Snapshot::tiers`].
    pub tier_load_pct: Vec<f64>,
    pub memory_pressure_pct: Option<f64>,
    pub chip_w: Option<f64>,
    pub gpu_pct: Option<f64>,
    pub net_in_per_s: Option<f64>,
    pub net_out_per_s: Option<f64>,
    pub disk_read_per_s: Option<f64>,
    pub disk_written_per_s: Option<f64>,
    pub battery_pct: Option<f64>,
    /// The three names that used the most CPU, busiest first.
    pub busiest: Vec<BusyName>,
    /// Summed CPU % of all processes with each pinned name. A name with no
    /// running process, or only restricted ones (macOS reports no CPU for
    /// other users' processes), is absent, so its line has a gap instead of
    /// a false 0 %.
    pub pinned_cpu_pct: HashMap<String, f64>,
}

/// The last five minutes of system figures, one point per tick. Ticks come
/// every second, or every three while nobody can see a window.
#[derive(Debug, Clone, Default)]
pub struct SystemHistory {
    points: VecDeque<SystemPoint>,
    tier_names: Vec<String>,
}

impl SystemHistory {
    /// Seconds, and points at one a second.
    pub const CAPACITY: usize = 300;
    pub const SPAN_MS: u64 = Self::CAPACITY as u64 * 1000;

    /// Oldest first.
    pub fn points(&self) -> &VecDeque<SystemPoint> {
        &self.points
    }

    /// Tier names from the newest snapshot, indexed like `tier_load_pct`.
    pub fn tier_names(&self) -> &[String] {
        &self.tier_names
    }

    /// The point nearest to `time_ms`, unless nothing was sampled around
    /// then.
    pub fn point_near(&self, time_ms: u64) -> Option<&SystemPoint> {
        self.points
            .iter()
            .min_by_key(|p| p.time_ms.abs_diff(time_ms))
            .filter(|p| p.time_ms.abs_diff(time_ms) <= 3000)
    }

    pub fn append(&mut self, s: &Snapshot, pinned: &HashSet<String>) {
        let mut pinned_cpu: HashMap<String, f64> = HashMap::new();
        if !pinned.is_empty() {
            for row in s.processes.iter().filter(|r| pinned.contains(&r.name)) {
                // Restricted ones have none.
                if let Some(cpu) = row.cpu_pct {
                    *pinned_cpu.entry(row.name.clone()).or_default() += cpu;
                }
            }
        }
        if !self.tier_names.iter().eq(s.tiers.iter().map(|t| &t.name)) {
            self.tier_names = s.tiers.iter().map(|t| t.name.clone()).collect();
        }
        let start = s.taken_at_ms.saturating_sub(Self::SPAN_MS);
        while self.points.front().is_some_and(|p| p.time_ms < start) {
            self.points.pop_front();
        }
        let (network, disk) = (s.network.as_ref(), s.disk.as_ref());
        let point = SystemPoint {
            time_ms: s.taken_at_ms,
            cpu_pct: s.cpu_total_pct,
            tier_load_pct: s.tiers.iter().map(|t| t.load_pct).collect(),
            memory_pressure_pct: s
                .memory
                .as_ref()
                .and_then(|m| m.pressure_pct)
                .map(f64::from),
            chip_w: s.power.as_ref().map(|p| p.chip_w),
            gpu_pct: s.gpu.as_ref().map(|g| g.active_pct),
            net_in_per_s: network.map(|n| n.in_per_s),
            net_out_per_s: network.map(|n| n.out_per_s),
            disk_read_per_s: disk.map(|d| d.read_per_s),
            disk_written_per_s: disk.map(|d| d.written_per_s),
            battery_pct: s.battery.as_ref().map(|b| b.charge_pct),
            busiest: busiest_names(&s.processes, 3),
            pinned_cpu_pct: pinned_cpu,
        };
        push_bounded(&mut self.points, point, Self::CAPACITY);
    }
}

/// One tick of one process's CPU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessPoint {
    pub time_ms: u64,
    pub cpu_pct: f64,
}

#[derive(Debug, Clone, Default)]
struct Series {
    points: VecDeque<ProcessPoint>,
    /// The tick that last added to it.
    tick: u64,
}

/// The last 60 s of CPU % for every process that reports it, and for every
/// app (under the key of its row). Processes that exit are dropped, and a
/// reused pid starts with an empty history.
#[derive(Debug, Clone, Default)]
pub struct ProcessHistory {
    series: HashMap<ProcessKey, Series>,
    ticks: u64,
}

impl ProcessHistory {
    pub const CAPACITY: usize = 60;
    pub const SPAN_MS: u64 = Self::CAPACITY as u64 * 1000;

    pub fn len(&self) -> usize {
        self.series.len()
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    pub fn append(&mut self, s: &Snapshot) {
        self.ticks += 1;
        let mut apps: HashMap<u64, f64> = HashMap::new();
        for row in &s.processes {
            // Restricted rows have no CPU figure to plot.
            let Some(cpu) = row.cpu_pct else { continue };
            self.add(ProcessKey::from(row), s.taken_at_ms, cpu);
            if let Some(app) = row.app_id {
                *apps.entry(app).or_default() += cpu;
            }
        }
        for (app, cpu) in apps {
            let key = ProcessKey {
                pid: app_row_id(app),
                start_time_ms: None,
            };
            self.add(key, s.taken_at_ms, cpu);
        }
        let tick = self.ticks;
        self.series.retain(|_, series| series.tick == tick);
    }

    fn add(&mut self, key: ProcessKey, time_ms: u64, cpu_pct: f64) {
        let series = self.series.entry(key).or_default();
        series.tick = self.ticks;
        let point = ProcessPoint { time_ms, cpu_pct };
        push_bounded(&mut series.points, point, Self::CAPACITY);
    }

    /// Several processes added up, as far back as the longest-running one,
    /// oldest first. Empty for unknown and restricted ones.
    pub fn points(&self, keys: &[ProcessKey]) -> Vec<ProcessPoint> {
        // Every series ends with the newest tick and has no gaps, so the
        // same distance from the end is the same moment.
        let all: Vec<&VecDeque<ProcessPoint>> = keys
            .iter()
            .filter_map(|key| self.series.get(key))
            .map(|series| &series.points)
            .collect();
        let Some(longest) = all.iter().max_by_key(|points| points.len()) else {
            return Vec::new();
        };
        let mut sum: Vec<ProcessPoint> = longest
            .iter()
            .map(|p| ProcessPoint { cpu_pct: 0.0, ..*p })
            .collect();
        for points in all {
            for (total, point) in sum.iter_mut().rev().zip(points.iter().rev()) {
                total.cpu_pct += point.cpu_pct;
            }
        }
        // While the window was hidden, points came further apart, so there
        // can be some that are older than a minute.
        let end = sum.last().map_or(0, |p| p.time_ms);
        let start = end.saturating_sub(Self::SPAN_MS);
        sum.retain(|p| p.time_ms >= start);
        sum
    }
}

/// The geometry of the small history lines: times and values in, points out.
/// `x` grows to the right and `y` upwards, from the lower left corner.
///
/// Leaves out what is older than `window_ms` before `end_ms`, and clamps
/// values to `top`.
pub fn sparkline(
    values: impl IntoIterator<Item = (u64, f64)>,
    end_ms: u64,
    window_ms: u64,
    top: f64,
    (width, height): (f64, f64),
) -> Vec<(f64, f64)> {
    if window_ms == 0 || top <= 0.0 || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    values
        .into_iter()
        .filter_map(|(time_ms, value)| {
            let age = end_ms.checked_sub(time_ms).filter(|&a| a <= window_ms)?;
            Some((
                width * (1.0 - age as f64 / window_ms as f64),
                height * (value / top).clamp(0.0, 1.0),
            ))
        })
        .collect()
}

/// The top of a tile's graph: a little above the peak, and at least `least`,
/// so that next to nothing looks like it.
pub fn graph_top(peak: f64, least: f64) -> f64 {
    (peak * 1.05).max(least)
}

/// The top of a process's CPU line: its own peak, but at least 10 %.
pub fn cpu_top(points: &[ProcessPoint]) -> f64 {
    points.iter().map(|p| p.cpu_pct).fold(10.0, f64::max)
}
