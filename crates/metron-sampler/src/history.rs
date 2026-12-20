//! Rolling per-process history: the 60 s CPU average behind `cpu_avg_pct`.
//!
//! [`CpuHistory`] is plain data, with no clocks and no syscalls. The
//! [`Sampler`](crate::Sampler) feeds it one finished snapshot per tick, and
//! tests feed it synthetic snapshots.

use std::collections::{HashMap, VecDeque};

use crate::raw::RawSample;
use crate::snapshot::{Snapshot, start_time_us};

/// The window `cpu_avg_pct` averages over.
pub const CPU_AVG_WINDOW_NS: f64 = 60e9;

/// One process: its pid plus start time, so a reused pid starts fresh.
type Key = (i32, Option<u64>);

#[derive(Debug, Default)]
struct Series {
    /// `(interval_ns, cpu_ns)` per tick, oldest first.
    ticks: VecDeque<(f64, f64)>,
    interval_ns: f64,
    cpu_ns: f64,
}

impl Series {
    fn push(&mut self, interval_ns: f64, cpu_ns: f64, window_ns: f64) {
        self.ticks.push_back((interval_ns, cpu_ns));
        self.interval_ns += interval_ns;
        self.cpu_ns += cpu_ns;
        // Keep the shortest run of recent ticks that still covers the window.
        while let Some(&(dt, cpu)) = self.ticks.front() {
            if self.ticks.len() == 1 || self.interval_ns - dt < window_ns {
                break;
            }
            self.ticks.pop_front();
            self.interval_ns -= dt;
            self.cpu_ns -= cpu;
        }
    }

    fn avg_pct(&self) -> f64 {
        if self.interval_ns > 0.0 {
            (self.cpu_ns / self.interval_ns * 100.0).max(0.0)
        } else {
            0.0
        }
    }
}

/// Per-process CPU history over a rolling window.
#[derive(Debug)]
pub struct CpuHistory {
    window_ns: f64,
    series: HashMap<Key, Series>,
}

impl Default for CpuHistory {
    fn default() -> Self {
        Self::new(CPU_AVG_WINDOW_NS)
    }
}

impl CpuHistory {
    pub fn new(window_ns: f64) -> Self {
        Self {
            window_ns,
            series: HashMap::new(),
        }
    }

    /// Record `snapshot` and set each row's `cpu_avg_pct` to its average CPU %
    /// over the window, or over its lifetime if it is younger than the window.
    ///
    /// `cur` is the raw sample the snapshot was built from; it supplies the
    /// start times that tell a reused pid apart. Rows without a CPU figure
    /// (restricted) get `None`, and processes that have exited are dropped.
    pub fn apply(&mut self, cur: &RawSample, snapshot: &mut Snapshot) {
        let starts: HashMap<i32, Option<u64>> = cur
            .processes
            .iter()
            .map(|p| (p.pid, start_time_us(p)))
            .collect();
        let interval_ns = snapshot.interval_ms * 1e6;

        let mut live = HashMap::with_capacity(snapshot.processes.len());
        for row in &mut snapshot.processes {
            let key = (row.pid, starts.get(&row.pid).copied().flatten());
            let Some(cpu_pct) = row.cpu_pct else {
                row.cpu_avg_pct = None;
                continue;
            };
            let mut series = self.series.remove(&key).unwrap_or_default();
            if interval_ns > 0.0 {
                series.push(interval_ns, cpu_pct / 100.0 * interval_ns, self.window_ns);
            }
            row.cpu_avg_pct = Some(if series.ticks.is_empty() {
                cpu_pct
            } else {
                series.avg_pct()
            });
            live.insert(key, series);
        }
        // Whatever was not seen this tick has exited (or lost its CPU figure).
        self.series = live;
    }

    /// Number of processes with history.
    pub fn len(&self) -> usize {
        self.series.len()
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }
}
