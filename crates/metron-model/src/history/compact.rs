//! Minutes as they are kept in memory. A week of them has a million rows of
//! some hundred names, so each name is there once and a row takes 64 bytes
//! instead of 200.

use std::collections::HashMap;
use std::sync::Arc;

use super::record::{MinuteProcess, Part, round2};
use super::{Mean, Minute};

/// Many minutes. The figures were rounded when they were written, so `f32`
/// loses nothing that [`round2`] doesn't bring back.
#[derive(Debug, Default)]
pub(super) struct Minutes {
    /// Without their processes.
    figures: Vec<Minute>,
    /// Where the rows of each minute end.
    ends: Vec<usize>,
    rows: Vec<Row>,
    names: Vec<Box<str>>,
}

#[derive(Debug)]
struct Row {
    received_bytes: u64,
    sent_bytes: u64,
    name: u32,
    cpu_seconds: f32,
    peak_cpu_pct: f32,
    gpu_seconds: f32,
    /// MiB, below 0 without a figure.
    memory_avg: f32,
    memory_max: f32,
    starts: u32,
    exits: u32,
    spikes: u32,
    most_processes: u32,
    read_kib: u32,
    written_kib: u32,
}

/// Enough for 4 TB in a minute.
fn small(kib: u64) -> u32 {
    kib.try_into().unwrap_or(u32::MAX)
}

impl From<Vec<Minute>> for Minutes {
    fn from(minutes: Vec<Minute>) -> Self {
        let mut all = Self {
            ends: Vec::with_capacity(minutes.len()),
            rows: Vec::with_capacity(minutes.iter().map(|m| m.processes.len()).sum()),
            figures: Vec::with_capacity(minutes.len()),
            names: Vec::new(),
        };
        let mut known: HashMap<Box<str>, u32> = HashMap::new();
        for mut m in minutes {
            for p in std::mem::take(&mut m.processes) {
                let name = match known.get(p.name.as_str()) {
                    Some(&name) => name,
                    None => {
                        let (name, text) = (known.len() as u32, p.name.into_boxed_str());
                        all.names.push(text.clone());
                        known.insert(text, name);
                        name
                    }
                };
                let memory = p.memory_mib.unwrap_or(Mean { avg: -1., max: -1. });
                all.rows.push(Row {
                    received_bytes: p.received_bytes,
                    sent_bytes: p.sent_bytes,
                    name,
                    cpu_seconds: p.cpu_seconds as f32,
                    peak_cpu_pct: p.peak_cpu_pct as f32,
                    gpu_seconds: p.gpu_seconds as f32,
                    memory_avg: memory.avg as f32,
                    memory_max: memory.max as f32,
                    starts: p.starts,
                    exits: p.exits,
                    spikes: p.spikes,
                    most_processes: p.most_processes,
                    read_kib: small(p.read_kib),
                    written_kib: small(p.written_kib),
                });
            }
            all.ends.push(all.rows.len());
            all.figures.push(m);
        }
        all
    }
}

impl Minutes {
    fn part(&self, row: &Row) -> Part<'_> {
        let exact = |v: f32| round2(f64::from(v));
        Part {
            name: &self.names[row.name as usize],
            cpu_seconds: exact(row.cpu_seconds),
            peak_cpu_pct: exact(row.peak_cpu_pct),
            starts: row.starts,
            exits: row.exits,
            spikes: row.spikes,
            gpu_seconds: exact(row.gpu_seconds),
            received_bytes: row.received_bytes,
            sent_bytes: row.sent_bytes,
            read_kib: row.read_kib.into(),
            written_kib: row.written_kib.into(),
            memory_mib: (row.memory_avg >= 0.0).then(|| Mean {
                avg: exact(row.memory_avg),
                max: exact(row.memory_max),
            }),
            most_processes: row.most_processes,
            peak_time_ms: None,
            last_spike_ms: None,
        }
    }
}

/// One of them, cheap to pass around.
#[derive(Debug, Clone)]
pub(super) struct Kept {
    all: Arc<Minutes>,
    index: usize,
}

impl Kept {
    pub(super) fn each(all: &Arc<Minutes>) -> impl Iterator<Item = Self> + use<> {
        let all = Arc::clone(all);
        (0..all.figures.len()).map(move |index| Self {
            all: Arc::clone(&all),
            index,
        })
    }

    pub(super) fn alone(minute: Minute) -> Self {
        Self {
            all: Arc::new(vec![minute].into()),
            index: 0,
        }
    }

    /// Everything but the processes, which are missing from it.
    pub(super) fn figures(&self) -> &Minute {
        &self.all.figures[self.index]
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = Part<'_>> {
        let start = self.index.checked_sub(1).map_or(0, |i| self.all.ends[i]);
        let rows = &self.all.rows[start..self.all.ends[self.index]];
        rows.iter().map(|row| self.all.part(row))
    }

    pub(super) fn minute(&self) -> Minute {
        Minute {
            processes: self.parts().map(MinuteProcess::from).collect(),
            ..self.figures().clone()
        }
    }
}
