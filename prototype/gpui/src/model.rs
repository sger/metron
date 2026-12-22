//! What the window shows: the newest snapshot, the order of its list and the
//! last minutes of every figure.

use std::collections::{HashMap, HashSet, VecDeque};

use metron_model::{Event, EventKind};
use metron_sampler::{ProcessRow, Snapshot, ThermalState};

use crate::list::{Arrangement, Query, arrange};

/// Seconds the graphs go back, and the lines in the list.
pub const GRAPH_S: u64 = 300;
pub const LIST_S: u64 = 60;
const NEW_MS: u64 = 2000;
const GONE_MS: u64 = 3000;
const GONE_LIMIT: usize = 20;

pub struct Moment {
    pub at_ms: u64,
    pub cpu: f64,
    pub tiers: Vec<f64>,
    pub pressure: Option<f64>,
    pub chip_w: Option<f64>,
    /// CPU of the pinned names that ran.
    pub pinned: Vec<(String, f64)>,
    pub net: Option<[f64; 2]>,
    pub disk: Option<[f64; 2]>,
}

/// One process's CPU over the last minute.
pub struct Track {
    start_time_ms: Option<u64>,
    first_seen_ms: u64,
    pub cpu: VecDeque<(u64, f32)>,
}

#[derive(Default)]
pub struct Model {
    /// Its processes are in `rows`.
    pub snapshot: Option<Snapshot>,
    pub rows: HashMap<i32, ProcessRow>,
    pub tracks: HashMap<i32, Track>,
    pub query: Query,
    pub arrangement: Arrangement,
    pub moments: VecDeque<Moment>,
    /// When a process suddenly got busy, for the graph.
    pub spikes: VecDeque<u64>,
    pub thermal: Option<ThermalState>,
    /// Rows stay where they are while their figures go on.
    pub holds_order: bool,
    /// Last rows of processes that ended a moment ago.
    gone: HashMap<i32, (ProcessRow, u64)>,
    pub exited: HashSet<i32>,
    baseline_ms: u64,
    keeps_order: bool,
}

impl Model {
    pub fn now(&self) -> u64 {
        self.snapshot.as_ref().map_or(0, |s| s.taken_at_ms)
    }

    pub fn is_new(&self, pid: i32) -> bool {
        self.tracks.get(&pid).is_some_and(|t| {
            t.first_seen_ms > self.baseline_ms && self.now() - t.first_seen_ms < NEW_MS
        })
    }

    /// `visible`: somebody sees the list, so it is worth arranging.
    pub fn apply(&mut self, mut s: Snapshot, visible: bool) {
        let now = s.taken_at_ms;
        if self.snapshot.is_none() {
            self.baseline_ms = now;
        }
        self.remember(&s, now);
        let mut rows: HashMap<i32, ProcessRow> =
            s.processes.drain(..).map(|r| (r.pid, r)).collect();
        self.snapshot = Some(s);

        self.follow(&rows, now);
        if !visible {
            self.gone.clear();
            self.keeps_order = false;
            self.arrangement.totals.clear();
            self.rows = rows;
            return;
        }
        for (pid, row) in self.rows.drain() {
            if !rows.contains_key(&pid) && !self.exited.contains(&pid) {
                self.gone.insert(pid, (row, now));
            }
        }
        self.gone
            .retain(|pid, (_, at)| !rows.contains_key(pid) && now - *at < GONE_MS);
        let mut longest: Vec<_> = self
            .gone
            .iter()
            .map(|(pid, (r, _))| (r.start_time_ms, *pid))
            .collect();
        longest.sort_unstable();
        self.exited = longest
            .into_iter()
            .take(GONE_LIMIT)
            .map(|(_, pid)| pid)
            .collect();
        rows.extend(
            self.exited
                .iter()
                .map(|pid| (*pid, self.gone[pid].0.clone())),
        );

        // A new order every other tick, so that rows can be read and clicked.
        if self.keeps_order || self.holds_order {
            // A row that is gone for good leaves; new ones wait.
            self.arrangement.lines.retain(|l| rows.contains_key(&l.pid));
        }
        self.rows = rows;
        if !self.keeps_order && !self.holds_order {
            self.arrange();
        }
        self.keeps_order = !self.keeps_order;
    }

    pub fn note(&mut self, events: &[Event]) {
        let spikes = events.iter().filter(|e| e.kind == EventKind::Spike);
        self.spikes.extend(spikes.map(|e| e.time_ms));
    }

    pub fn arrange(&mut self) {
        self.arrangement = arrange(&self.rows, &self.query, &self.exited);
    }

    fn follow(&mut self, rows: &HashMap<i32, ProcessRow>, now: u64) {
        self.tracks.retain(|pid, t| {
            rows.get(pid)
                .is_some_and(|r| r.start_time_ms == t.start_time_ms)
        });
        for (pid, row) in rows {
            let track = self.tracks.entry(*pid).or_insert_with(|| Track {
                start_time_ms: row.start_time_ms,
                first_seen_ms: now,
                cpu: VecDeque::new(),
            });
            let Some(cpu) = row.cpu_pct else { continue };
            track.cpu.push_back((now, cpu as f32));
            while track
                .cpu
                .front()
                .is_some_and(|(at, _)| now - at >= LIST_S * 1000)
            {
                track.cpu.pop_front();
            }
        }
    }

    fn remember(&mut self, s: &Snapshot, now: u64) {
        self.moments.push_back(Moment {
            at_ms: now,
            cpu: s.cpu_total_pct,
            tiers: s.tiers.iter().map(|t| t.load_pct).collect(),
            pressure: s
                .memory
                .as_ref()
                .and_then(|m| m.pressure_pct)
                .map(f64::from),
            pinned: self
                .query
                .pinned
                .iter()
                .filter_map(|name| {
                    let same = s.processes.iter().filter(|r| r.name == *name);
                    let cpu: Vec<f64> = same.filter_map(|r| r.cpu_pct).collect();
                    (!cpu.is_empty()).then(|| (name.clone(), cpu.iter().sum()))
                })
                .collect(),
            chip_w: s.power.as_ref().map(|p| p.chip_w),
            net: s.network.as_ref().map(|n| [n.in_per_s, n.out_per_s]),
            disk: s.disk.as_ref().map(|d| [d.read_per_s, d.written_per_s]),
        });
        while self
            .moments
            .front()
            .is_some_and(|m| now - m.at_ms >= GRAPH_S * 1000)
        {
            self.moments.pop_front();
        }
        self.spikes.retain(|at| now - at <= GRAPH_S * 1000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{LAST, snapshot};

    #[test]
    fn an_ended_process_stays_a_moment_and_a_new_one_is_marked() {
        let mut model = Model::default();
        model.apply(snapshot(LAST - 1), true);
        assert!(!model.is_new(3400), "nothing is new in the first snapshot");
        model.apply(snapshot(LAST), true);
        assert!(model.exited.contains(&3400) && model.rows.contains_key(&3400));
        assert!(model.is_new(3611));
        (1..5).for_each(|more| model.apply(snapshot(LAST + more), true));
        assert!(!model.rows.contains_key(&3400));
        assert!(model.arrangement.lines.iter().all(|l| l.pid != 3400));
    }

    #[test]
    fn a_line_goes_back_one_minute() {
        let mut model = Model::default();
        (0..400).for_each(|tick| model.apply(snapshot(tick), true));
        assert_eq!(model.tracks[&3311].cpu.len(), 60);
        assert_eq!(model.moments.len(), 300);
    }

    #[test]
    fn held_rows_stay() {
        let mut model = Model::default();
        model.apply(snapshot(0), true);
        model.holds_order = true;
        model.query.ascending = true;
        let before = model.arrangement.lines.clone();
        (1..9).for_each(|tick| model.apply(snapshot(tick), true));
        assert_eq!(model.arrangement.lines, before);
    }
}
