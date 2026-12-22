//! Which rows the list highlights: processes that just started, and those
//! that just exited, whose last row stays a moment longer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use metron_sampler::{ProcessRow, Snapshot};

use crate::history::ProcessKey;

/// Fed one snapshot per tick. The first one only sets the baseline.
#[derive(Debug, Default)]
pub struct RowLinger {
    previous: Option<Arc<Snapshot>>,
    started_at: HashMap<ProcessKey, u64>,
    gone_at: HashMap<ProcessKey, (Arc<ProcessRow>, u64)>,
    fresh: HashSet<i32>,
    exited: Vec<Arc<ProcessRow>>,
}

impl RowLinger {
    /// How long a new process counts as new.
    pub const FRESH_MS: u64 = 2000;
    /// How long an exited process's last row stays.
    pub const EXITED_MS: u64 = 3000;
    /// At most this many exited rows stay, so a build that ends dozens of
    /// processes a second doesn't fill the list with them.
    pub const LIMIT: usize = 20;

    /// Processes that started a moment ago.
    pub fn fresh(&self) -> &HashSet<i32> {
        &self.fresh
    }

    /// The last rows of processes that exited a moment ago, longest-running
    /// first.
    pub fn exited(&self) -> &[Arc<ProcessRow>] {
        &self.exited
    }

    pub fn ingest(&mut self, s: &Arc<Snapshot>) {
        let now = s.taken_at_ms;
        let current: HashSet<ProcessKey> = s.processes.iter().map(ProcessKey::from).collect();
        if let Some(previous) = self.previous.replace(Arc::clone(s)) {
            let mut before = HashSet::with_capacity(previous.processes.len());
            for row in &previous.processes {
                let key = ProcessKey::from(row);
                if !current.contains(&key) {
                    self.gone_at.insert(key, (Arc::new(row.clone()), now));
                }
                before.insert(key);
            }
            let new = current.iter().filter(|key| !before.contains(key));
            self.started_at.extend(new.map(|&key| (key, now)));
        }
        self.started_at
            .retain(|key, at| current.contains(key) && now.saturating_sub(*at) < Self::FRESH_MS);
        self.fresh = self.started_at.keys().map(|key| key.pid).collect();

        if self.gone_at.is_empty() {
            self.exited.clear();
            return;
        }
        // A pid that is running again belongs to another process now.
        let running: HashSet<i32> = s.processes.iter().map(|r| r.pid).collect();
        self.gone_at.retain(|key, (_, at)| {
            !running.contains(&key.pid) && now.saturating_sub(*at) < Self::EXITED_MS
        });
        // Two exits of one pid can overlap; the later one wins.
        let mut by_pid: HashMap<i32, &(Arc<ProcessRow>, u64)> = HashMap::new();
        for (key, gone) in &self.gone_at {
            let last = by_pid.entry(key.pid).or_insert(gone);
            if last.1 < gone.1 {
                *last = gone;
            }
        }
        self.exited = by_pid.values().map(|(row, _)| Arc::clone(row)).collect();
        self.exited
            .sort_by_key(|r| (r.start_time_ms.unwrap_or(u64::MAX), r.pid));
        self.exited.truncate(Self::LIMIT);
    }
}
