//! Who uses the most: for the status bar, the graph's bubble, the tiles'
//! details and the menu-bar panel.

use std::collections::HashMap;

use metron_sampler::{AppInfo, ProcessRow, Snapshot};

use crate::list::app_row_id;

/// All processes of one name.
#[derive(Debug, Clone, PartialEq)]
pub struct BusyName {
    pub name: String,
    pub count: usize,
    pub cpu_pct: f64,
    /// The busiest of them.
    pub pid: i32,
}

impl BusyName {
    /// "42%", or "2.4 cores" from one full core.
    pub fn load(&self) -> String {
        if self.cpu_pct >= 99.95 {
            format!("{:.1} cores", self.cpu_pct / 100.0)
        } else {
            format!("{:.0}%", self.cpu_pct)
        }
    }
}

/// What several processes add up to, and the busiest of them.
struct Sum {
    count: usize,
    cpu_pct: f64,
    top: f64,
    pid: i32,
}

impl Sum {
    const EMPTY: Self = Self {
        count: 0,
        cpu_pct: 0.0,
        top: -1.0,
        pid: 0,
    };

    fn add(&mut self, pid: i32, cpu: f64) {
        self.count += 1;
        self.cpu_pct += cpu;
        if cpu > self.top {
            (self.top, self.pid) = (cpu, pid);
        }
    }
}

fn busy(rows: &[ProcessRow]) -> impl Iterator<Item = (&ProcessRow, f64)> {
    rows.iter()
        .filter_map(|r| Some((r, r.cpu_pct.filter(|&c| c > 0.0)?)))
}

/// The names that use the most CPU, busiest first.
pub fn busiest_names(rows: &[ProcessRow], limit: usize) -> Vec<BusyName> {
    let mut names: HashMap<&str, Sum> = HashMap::new();
    for (row, cpu) in busy(rows) {
        names
            .entry(&row.name)
            .or_insert(Sum::EMPTY)
            .add(row.pid, cpu);
    }
    largest(names, limit, |(name, sum)| (sum.cpu_pct, name, sum.pid))
        .into_iter()
        .map(|(name, sum)| BusyName {
            name: name.to_owned(),
            count: sum.count,
            cpu_pct: sum.cpu_pct,
            pid: sum.pid,
        })
        .collect()
}

/// An app, or a process that belongs to none.
#[derive(Debug, Clone, PartialEq)]
pub struct BusyApp {
    pub name: String,
    /// For its icon.
    pub path: Option<String>,
    pub count: usize,
    pub cpu_pct: f64,
    /// Its row in the Apps layout.
    pub row_id: i32,
    /// The busiest of its processes.
    pub pid: i32,
}

/// The apps that use the most CPU, busiest first.
pub fn busiest_apps(s: &Snapshot, limit: usize) -> Vec<BusyApp> {
    let apps: HashMap<u64, &AppInfo> = s.apps.iter().map(|a| (a.id, a)).collect();
    let mut groups: HashMap<i32, (&str, Option<&str>, Sum)> = HashMap::new();
    for (row, cpu) in busy(&s.processes) {
        let app = row.app_id.and_then(|id| apps.get(&id));
        let (id, name, path) = match app {
            Some(app) => (app_row_id(app.id), &app.name, app.path.as_deref()),
            None => (row.pid, &row.name, None),
        };
        groups
            .entry(id)
            .or_insert((name, path.or(row.path.as_deref()), Sum::EMPTY))
            .2
            .add(row.pid, cpu);
    }
    largest(groups, limit, |(_, (name, _, sum))| {
        (sum.cpu_pct, name, sum.pid)
    })
    .into_iter()
    .map(|(row_id, (name, path, sum))| BusyApp {
        name: name.to_owned(),
        path: path.map(str::to_owned),
        count: sum.count,
        cpu_pct: sum.cpu_pct,
        row_id,
        pid: sum.pid,
    })
    .collect()
}

/// The processes with the largest `value`, without those that have none.
pub fn top_processes(
    rows: &[ProcessRow],
    limit: usize,
    value: impl Fn(&ProcessRow) -> Option<f64>,
) -> Vec<(&ProcessRow, f64)> {
    let used = rows
        .iter()
        .filter_map(|r| Some((r, value(r).filter(|&v| v > 0.0)?)));
    largest(used, limit, |(row, v)| (*v, &row.name, row.pid))
}

/// The few largest, equal ones by name and then pid. Sorting everything for three of
/// eight hundred would be a waste on every tick.
fn largest<T>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    key: impl Fn(&T) -> (f64, &str, i32),
) -> Vec<T> {
    let mut best: Vec<T> = Vec::new();
    for item in items {
        let (amount, name, pid) = key(&item);
        let place = best.partition_point(|other| {
            let (a, n, p) = key(other);
            a > amount || (a == amount && (n, p) < (name, pid))
        });
        if place < limit {
            best.insert(place, item);
            best.truncate(limit);
        }
    }
    best
}
