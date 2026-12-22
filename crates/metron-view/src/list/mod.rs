//! The process list: which rows it shows, below which others, and in what
//! order.

mod arrange;
mod order;
mod totals;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use metron_sampler::{ProcessRow, ProcessStatus, Snapshot};
use serde::{Deserialize, Serialize};

pub use arrange::arrange;
pub use totals::{ColumnTotal, ProcessTotals, column_totals};

use crate::columns::Column;
use crate::text::count;

/// All processes, or only those that used CPU recently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    #[default]
    All,
    Active,
}

/// Parent/child tree, one row per app, or one flat list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    #[default]
    Tree,
    Apps,
    Flat,
}

/// What the user wants to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub scope: Scope,
    pub layout: Layout,
    /// See [`Filter`](crate::Filter).
    pub filter: String,
    pub sort: Column,
    pub ascending: bool,
    /// Process names kept at the top and always shown, whatever the scope
    /// and filter.
    pub pinned: HashSet<String>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            scope: Scope::All,
            layout: Layout::Tree,
            filter: String::new(),
            sort: Column::Cpu,
            ascending: false,
            pinned: HashSet::new(),
        }
    }
}

/// An app's row in the Apps layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppGroup {
    /// Its running processes.
    pub count: usize,
    /// All of them are listed below it, none is hidden by the scope or
    /// filter.
    pub is_whole: bool,
    /// Everything that runs from inside its bundle is paused.
    pub is_paused: bool,
}

/// What stands in a row's Name cell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowTitle {
    pub name: String,
    /// How many processes its figures add up: `12` for an app, `Σ 5` when
    /// five more are added in.
    pub badge: Option<String>,
    /// The script an interpreter runs, or that it is paused.
    pub detail: Option<String>,
    /// It stands still until something resumes it.
    pub is_paused: bool,
    /// All of it in words, for screen readers.
    pub spoken: String,
}

/// Which rows there are and where. Equal shapes mean only the numbers
/// changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    pub roots: Vec<i32>,
    pub children: HashMap<i32, Vec<i32>>,
    /// Ancestors shown only to keep the tree intact: they are outside the
    /// scope or don't match the filter.
    pub context: HashSet<i32>,
}

/// A closed row of the tree, with everything below it added in.
#[derive(Debug, Clone, PartialEq)]
struct Closed {
    row: ProcessRow,
    /// The processes below it.
    below: Vec<i32>,
}

/// Where a row is: in the snapshot, or kept here.
#[derive(Debug, Clone)]
enum Place {
    Running(usize),
    /// An app's row, or the last one of a process that has ended.
    Own(Arc<ProcessRow>),
}

/// What the list shows: an ordered forest of pids. In the Apps layout an
/// app's row has a negative one (see [`app_row_id`]).
///
/// The rows stay in the snapshot, which it keeps alive.
#[derive(Debug, Clone, Default)]
pub struct Arrangement {
    pub shape: Shape,
    snapshot: Option<Arc<Snapshot>>,
    places: HashMap<i32, Place>,
    groups: HashMap<i32, AppGroup>,
    closed: HashMap<i32, Closed>,
    pinned: HashSet<i32>,
    exited: HashSet<i32>,
    is_filtered: bool,
    matched: Option<ProcessTotals>,
    matched_count: usize,
}

impl Arrangement {
    pub fn roots(&self) -> &[i32] {
        &self.shape.roots
    }

    pub fn children(&self, pid: i32) -> &[i32] {
        self.shape.children.get(&pid).map_or(&[], Vec::as_slice)
    }

    /// Whether the row is only there because of those below it.
    pub fn is_context(&self, pid: i32) -> bool {
        self.shape.context.contains(&pid)
    }

    /// A row with the process's own figures (or the app's).
    pub fn row(&self, pid: i32) -> Option<&ProcessRow> {
        match self.places.get(&pid)? {
            Place::Running(i) => self.snapshot.as_ref()?.processes.get(*i),
            Place::Own(row) => Some(row),
        }
    }

    /// The row as the list shows it: with totals when it is closed.
    pub fn shown(&self, pid: i32) -> Option<&ProcessRow> {
        match self.closed.get(&pid) {
            Some(closed) => Some(&closed.row),
            None => self.row(pid),
        }
    }

    /// The processes whose figures the row shows: its own, and those below
    /// it when it is closed.
    pub fn processes(&self, pid: i32) -> Vec<&ProcessRow> {
        let below = self.closed.get(&pid).map_or(&[][..], |c| &c.below);
        std::iter::once(&pid)
            .chain(below)
            .filter_map(|&p| self.row(p))
            .collect()
    }

    /// The app of an app's row.
    pub fn group(&self, pid: i32) -> Option<AppGroup> {
        self.groups.get(&pid).copied()
    }

    /// Whether the row's process has already ended. Such rows stay for a
    /// moment, so check this before treating one as running.
    pub fn is_exited(&self, pid: i32) -> bool {
        self.exited.contains(&pid)
    }

    pub fn exited(&self) -> &HashSet<i32> {
        &self.exited
    }

    /// Rows whose name is pinned.
    pub fn pinned(&self) -> &HashSet<i32> {
        &self.pinned
    }

    /// Only matches are shown, so their parents are open.
    pub fn is_filtered(&self) -> bool {
        self.is_filtered
    }

    /// The matching processes added up, while filtering.
    pub fn matched(&self) -> Option<&ProcessTotals> {
        self.matched.as_ref()
    }

    /// Running processes that match the scope and filter, without the
    /// ancestors shown for the tree's sake.
    pub fn matched_count(&self) -> usize {
        self.matched_count
    }

    pub fn title(&self, pid: i32) -> RowTitle {
        let Some(row) = self.row(pid) else {
            return RowTitle::default();
        };
        let processes = |n| count(n, "process", "processes");
        let mut title = RowTitle {
            name: row.name.clone(),
            detail: row.script.clone(),
            spoken: row.name.clone(),
            ..RowTitle::default()
        };
        if let Some(script) = &row.script {
            title.spoken += &format!(", {script}");
        }
        let group = self.group(pid);
        if let Some(app) = group {
            title.badge = Some(app.count.to_string());
            title.spoken += &format!(", {}", processes(app.count));
        } else if let Some(closed) = self.closed.get(&pid) {
            title.badge = Some(format!("Σ {}", closed.below.len()));
            title.spoken += &format!(", and {} below it", processes(closed.below.len()));
        }
        let is_paused = group.map_or(row.status == Some(ProcessStatus::Stopped), |g| g.is_paused);
        if is_paused && !self.is_exited(pid) {
            title.is_paused = true;
            title.detail = Some(match &row.script {
                Some(script) => format!("Paused · {script}"),
                None => "Paused".to_owned(),
            });
            title.spoken += ", paused";
        }
        title
    }

    /// Why a row's figures are more than one process's, for its tooltip.
    pub fn totals_note(&self, pid: i32) -> Option<String> {
        let what = if let Some(app) = self.group(pid) {
            format!("{} processes added up.", app.count)
        } else {
            let below = self.closed.get(&pid)?.below.len();
            format!("Closed: {below} processes below it are added in.")
        };
        Some(what + " Memory they share counts more than once.")
    }

    /// Every process of an app, in no order, also those the list leaves out.
    pub fn app_processes(&self, pid: i32) -> Vec<&ProcessRow> {
        let pids = self.places.keys().filter(|&&p| p > 0);
        pids.filter_map(|&p| self.row(p))
            .filter(|r| r.app_id.is_some_and(|id| app_row_id(id) == pid))
            .collect()
    }

    /// The process names a row stands for in the history: its own, or an
    /// app's busiest.
    pub fn history_names(&self, pid: i32) -> Vec<&str> {
        if pid > 0 {
            return self.row(pid).map(|r| r.name.as_str()).into_iter().collect();
        }
        let mut busiest = self.app_processes(pid);
        let average = |r: &ProcessRow| r.cpu_avg_pct.unwrap_or(0.0);
        busiest.sort_by(|a, b| {
            average(b)
                .total_cmp(&average(a))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut names: Vec<&str> = Vec::new();
        for row in busiest {
            if names.len() < crate::drawn::MOST && !names.contains(&row.name.as_str()) {
                names.push(&row.name);
            }
        }
        names
    }

    /// This tick's rows in the places they had in `old`, for as long as the
    /// user holds the order. New ones go to the end.
    pub fn holding_order(mut self, old: &Self) -> Self {
        let mut place: HashMap<i32, usize> = HashMap::new();
        for list in std::iter::once(&old.shape.roots).chain(old.shape.children.values()) {
            place.extend(list.iter().enumerate().map(|(i, &pid)| (pid, i)));
        }
        // Sorting is stable, so the new ones keep their order.
        let hold = |pids: &mut Vec<i32>| {
            pids.sort_by_key(|pid| place.get(pid).copied().unwrap_or(usize::MAX));
        };
        hold(&mut self.shape.roots);
        self.shape.children.values_mut().for_each(hold);
        self
    }

    /// This tick's figures in the order and tree of `old`. Processes that
    /// started since then wait for the next new order; those that are gone
    /// keep their last row, marked as exited.
    pub fn keeping_order(mut self, old: &Self) -> Self {
        self.shape = old.shape.clone();
        let shown = self
            .shape
            .roots
            .iter()
            .chain(self.shape.children.values().flatten());
        for &pid in shown {
            if self.places.contains_key(&pid) {
                continue;
            }
            let last = match old.places.get(&pid) {
                Some(Place::Own(row)) => Arc::clone(row),
                _ => match old.row(pid) {
                    Some(row) => Arc::new(row.clone()),
                    None => continue,
                },
            };
            self.places.insert(pid, Place::Own(last));
            self.exited.insert(pid);
        }
        self
    }
}

/// The pid that stands for an app's row: never a real one, as it is
/// negative.
pub fn app_row_id(id: u64) -> i32 {
    // The remainder is below i32::MAX, so neither step can overflow.
    -((id % i32::MAX as u64) as i32) - 1
}

/// Used at least 0.1 % of a core on average over the last 60 s, or 1 % this
/// tick. Restricted rows have no CPU figures, so they never count as active.
/// A paused process does, or it would vanish from the list soon after the
/// user paused it.
///
/// Many idle helpers wake for a moment every few seconds. Counting any CPU
/// at all made 40 of them a second flick in and out of the list.
pub fn is_active(row: &ProcessRow) -> bool {
    row.cpu_pct.unwrap_or(0.0) >= 1.0
        || row.cpu_avg_pct.unwrap_or(0.0) >= 0.1
        || (row.status == Some(ProcessStatus::Stopped) && !row.restricted)
}

fn sum(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (None, None) => None,
        _ => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
    }
}

/// Read plus written bytes per second, or `None` when neither is known.
pub fn disk_per_s(r: &ProcessRow) -> Option<f64> {
    sum(r.disk_read_per_s, r.disk_written_per_s)
}

/// Received plus sent bytes per second, or `None` when neither is known.
pub fn network_per_s(r: &ProcessRow) -> Option<f64> {
    sum(r.net_in_per_s, r.net_out_per_s)
}
