//! Totals per process name: how much CPU each name used, its peak, how
//! often it spiked, started and exited.

use std::collections::HashMap;

use metron_sampler::{Snapshot, UsageReading};
use serde::{Deserialize, Serialize};

use crate::event::{Event, EventKind};
use crate::history::Mean;
use crate::{Key, key};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InsightRow {
    pub name: String,
    /// CPU time used while Metron watched, summed over every process with
    /// this name. Restricted processes don't report CPU, so they add none.
    pub cpu_seconds: f64,
    /// The highest per-tick CPU % of all processes with this name together.
    pub peak_cpu_pct: f64,
    pub peak_time_ms: Option<u64>,
    pub spikes: u32,
    pub last_spike_ms: Option<u64>,
    pub starts: u32,
    pub exits: u32,
    /// GPU time and network bytes, while Metron read them per process.
    pub gpu_seconds: f64,
    pub received_bytes: u64,
    pub sent_bytes: u64,
    /// From and to the drives. Restricted processes don't report it.
    pub read_bytes: u64,
    pub written_bytes: u64,
    /// Of all processes with this name together, while any of them ran.
    /// Restricted ones don't report it.
    pub memory_bytes: Option<Mean>,
    /// The most of them that ran at the same time.
    pub most_processes: u32,
}

/// The processes of one name in one tick.
#[derive(Default)]
struct Together {
    cpu_pct: f64,
    memory_bytes: Option<u64>,
    /// Bytes per second.
    disk_read: f64,
    disk_written: f64,
    count: u32,
}

#[derive(Debug, Default)]
pub struct Insights {
    rows: HashMap<String, InsightRow>,
    /// For how many seconds each name's memory was counted.
    memory_seconds: HashMap<String, f64>,
    since_ms: Option<u64>,
    /// The previous snapshot's processes, for starts and exits.
    previous: Option<HashMap<Key, String>>,
}

impl Insights {
    /// Adds one tick. `events` are that tick's events; only spikes are read
    /// (starts and exits come from comparing snapshots, so a flood summary
    /// in the event log still counts every process).
    pub fn ingest(&mut self, s: &Snapshot, events: &[Event]) {
        let time = s.taken_at_ms;
        self.since_ms.get_or_insert(time);

        let mut names: HashMap<&str, Together> = HashMap::new();
        for row in &s.processes {
            if let Some(cpu) = row.cpu_pct {
                let together = names.entry(&row.name).or_default();
                together.cpu_pct += cpu;
                together.count += 1;
                together.disk_read += row.disk_read_per_s.unwrap_or(0.0);
                together.disk_written += row.disk_written_per_s.unwrap_or(0.0);
                if let Some(bytes) = row.footprint_bytes {
                    *together.memory_bytes.get_or_insert(0) += bytes;
                }
            }
        }
        for (name, together) in names {
            if let Some(bytes) = together.memory_bytes {
                self.remember(name, bytes as f64, s.interval_ms.max(1.0) / 1000.0);
            }
            let r = self.row(name);
            r.most_processes = r.most_processes.max(together.count);
            let cpu = together.cpu_pct;
            r.cpu_seconds += cpu / 100.0 * (s.interval_ms / 1000.0);
            let bytes = |per_s: f64| (per_s * s.interval_ms / 1000.0).round() as u64;
            r.read_bytes += bytes(together.disk_read);
            r.written_bytes += bytes(together.disk_written);
            if cpu > r.peak_cpu_pct {
                r.peak_cpu_pct = cpu;
                r.peak_time_ms = Some(time);
            }
        }

        // Read less often than the rest, so they cover a time of their own.
        let seconds = |reading: &Option<UsageReading>| {
            let interval_ms = reading.as_ref().and_then(|r| r.interval_ms);
            interval_ms.map(|ms| ms / 1000.0)
        };
        if let Some(dt) = seconds(&s.process_gpu) {
            for p in &s.processes {
                if let Some(gpu) = p.gpu_pct.filter(|&gpu| gpu > 0.0) {
                    self.row(&p.name).gpu_seconds += gpu / 100.0 * dt;
                }
            }
        }
        if let Some(dt) = seconds(&s.process_network) {
            for p in &s.processes {
                let bytes = |per_s: Option<f64>| (per_s.unwrap_or(0.0) * dt).round() as u64;
                let (received, sent) = (bytes(p.net_in_per_s), bytes(p.net_out_per_s));
                if received + sent > 0 {
                    let r = self.row(&p.name);
                    r.received_bytes += received;
                    r.sent_bytes += sent;
                }
            }
        }

        let baseline = self.previous.is_none();
        let mut gone = self.previous.take().unwrap_or_default();
        let mut current = HashMap::with_capacity(s.processes.len());
        for row in &s.processes {
            let name = match gone.remove(&key(row)) {
                Some(name) if name == row.name => name,
                Some(_) => row.name.clone(), // `exec`: the same process
                None => {
                    if !baseline {
                        self.row(&row.name).starts += 1;
                    }
                    row.name.clone()
                }
            };
            current.insert(key(row), name);
        }
        for name in gone.values() {
            self.row(name).exits += 1;
        }
        self.previous = Some(current);

        for event in events.iter().filter(|e| e.kind == EventKind::Spike) {
            let r = self.row(&event.name);
            r.spikes += 1;
            r.last_spike_ms = Some(event.time_ms);
        }
    }

    /// Every name seen so far, by name.
    pub fn rows(&self) -> Vec<&InsightRow> {
        let mut rows: Vec<&InsightRow> = self.rows.values().collect();
        rows.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rows
    }

    /// When counting began (the first snapshot after a reset), Unix ms.
    pub fn since_ms(&self) -> Option<u64> {
        self.since_ms
    }

    /// Start counting again from the next snapshot.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Hand over the totals and start new ones from the next snapshot.
    /// Unlike [`reset`](Self::reset) this remembers which processes are
    /// running, so no start or exit goes uncounted.
    pub fn take(&mut self) -> Vec<InsightRow> {
        self.since_ms = None;
        self.memory_seconds.clear();
        let mut rows: Vec<InsightRow> = std::mem::take(&mut self.rows).into_values().collect();
        rows.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rows
    }

    /// Takes this tick into the name's average.
    fn remember(&mut self, name: &str, bytes: f64, seconds: f64) {
        let before = match self.memory_seconds.get_mut(name) {
            Some(total) => {
                *total += seconds;
                *total - seconds
            }
            None => {
                self.memory_seconds.insert(name.to_owned(), seconds);
                0.0
            }
        };
        let memory = self.row(name).memory_bytes.get_or_insert(Mean::of(bytes));
        memory.avg += (bytes - memory.avg) * seconds / (before + seconds);
        memory.max = memory.max.max(bytes);
    }

    fn row(&mut self, name: &str) -> &mut InsightRow {
        if !self.rows.contains_key(name) {
            let row = InsightRow {
                name: name.to_owned(),
                ..InsightRow::default()
            };
            self.rows.insert(name.to_owned(), row);
        }
        self.rows.get_mut(name).expect("inserted above")
    }
}
