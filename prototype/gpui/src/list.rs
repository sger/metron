//! Which rows the list shows and in which order. Pure; follows MetronKit's
//! `ProcessList.swift` as far as the prototype needs it.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

use metron_sampler::{ProcessRow, ProcessStatus, Snapshot};

use crate::format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Cpu,
    History,
    TopTier,
    Gpu,
    Memory,
    Network,
    Energy,
    /// The last minute's average. Only sorted by, not shown.
    Average,
}

impl Column {
    /// Its width before a wide window stretches it.
    pub fn width(self) -> f32 {
        match self {
            Self::Name => 240.,
            Self::History => 90.,
            Self::TopTier | Self::Energy => 72.,
            Self::Memory => 80.,
            Self::Network => 88.,
            _ => 64.,
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Cpu,
        Self::History,
        Self::TopTier,
        Self::Gpu,
        Self::Memory,
        Self::Network,
        Self::Energy,
    ];

    pub fn value(self, r: &ProcessRow) -> Option<f64> {
        match self {
            Self::Name | Self::History => None,
            Self::Cpu => r.cpu_pct,
            Self::Average => r.cpu_avg_pct,
            Self::TopTier => r.top_tier_cpu_pct,
            Self::Gpu => r.gpu_pct,
            Self::Memory => r.footprint_bytes.map(|b| b as f64),
            Self::Network => match (r.net_in_per_s, r.net_out_per_s) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            },
            Self::Energy => r.power_w,
        }
    }

    pub fn text(self, r: &ProcessRow) -> String {
        let Some(v) = self.value(r) else {
            return "—".into();
        };
        match self {
            Self::Memory => format::bytes(v as u64),
            Self::Network => format::bytes_per_second(v),
            Self::Energy => format::power(v),
            _ => format::percent(v),
        }
    }

    pub fn shade(self, r: &ProcessRow) -> usize {
        let steps = match self {
            Self::Cpu | Self::TopTier => &format::CPU,
            Self::Gpu => &format::GPU,
            Self::Memory => &format::MEMORY,
            Self::Network => &format::TRAFFIC,
            Self::Energy => &format::ENERGY,
            Self::Name | Self::History | Self::Average => return 0,
        };
        self.value(r).map_or(0, |v| format::shade(steps, v))
    }

    /// What the whole Mac uses, for the header.
    pub fn total(self, s: &Snapshot, listed: usize) -> Option<String> {
        let whole = |v: f64| format!("{v:.0}%");
        match self {
            Self::Name if listed == s.process_count => Some(format!("{listed} processes")),
            Self::Name => Some(format!("{listed} of {} processes", s.process_count)),
            Self::Cpu => {
                let cores: u32 = s.tiers.iter().map(|t| t.core_count).sum();
                Some(whole(s.cpu_total_pct * f64::from(cores)))
            }
            // Only with two tiers does macOS say what ran where.
            Self::TopTier if s.tiers.len() == 2 => {
                let top = s.tiers.iter().min_by_key(|t| t.index)?;
                Some(whole(top.load_pct * f64::from(top.core_count)))
            }
            Self::Gpu => s.gpu.as_ref().map(|g| whole(g.active_pct)),
            Self::Memory => s.memory.as_ref().map(|m| format::bytes(m.ram_used)),
            Self::Network => s
                .network
                .as_ref()
                .map(|n| format::bytes_per_second(n.in_per_s + n.out_per_s)),
            Self::Energy => s.power.as_ref().map(|p| format::power(p.chip_w)),
            Self::TopTier | Self::History | Self::Average => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub tree: bool,
    pub only_active: bool,
    pub sort: Column,
    pub ascending: bool,
    /// Words, and `cpu:>50`. Only as much of the app's search as shows it.
    pub filter: String,
    /// Names that always stand on top.
    pub pinned: BTreeSet<String>,
    /// Rows whose children are hidden.
    pub closed: HashSet<i32>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            tree: true,
            only_active: true,
            sort: Column::Cpu,
            ascending: false,
            filter: String::new(),
            pinned: BTreeSet::new(),
            closed: HashSet::new(),
        }
    }
}

/// One line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub pid: i32,
    pub depth: u16,
    pub has_children: bool,
    pub is_open: bool,
    pub pinned: bool,
    /// Only there to keep the tree whole.
    pub context: bool,
}

#[derive(Debug, Default)]
pub struct Arrangement {
    pub lines: Vec<Line>,
    /// How many match, without the context rows.
    pub matched: usize,
    /// Closed rows with everything below them added up, and how many
    /// processes that is.
    pub totals: HashMap<i32, (ProcessRow, usize)>,
}

fn matches(r: &ProcessRow, filter: &str) -> bool {
    let name = r.name.to_lowercase();
    filter.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        match word.strip_prefix("cpu:") {
            Some(least) => match least.trim_start_matches('>').parse::<f64>() {
                Ok(least) => r.cpu_pct.is_some_and(|cpu| cpu > least),
                Err(_) => true, // not finished yet
            },
            None => name.contains(&word),
        }
    })
}

pub fn is_active(r: &ProcessRow) -> bool {
    r.cpu_pct.unwrap_or(0.0) >= 1.0
        || r.cpu_avg_pct.unwrap_or(0.0) >= 0.1
        || (r.status == Some(ProcessStatus::Stopped) && !r.restricted)
}

pub fn arrange(
    rows: &HashMap<i32, ProcessRow>,
    query: &Query,
    exited: &HashSet<i32>,
) -> Arrangement {
    let is_pinned = |pid: &i32| query.pinned.contains(&rows[pid].name);
    let included: HashSet<i32> = rows
        .values()
        .filter(|r| {
            query.pinned.contains(&r.name)
                || (!query.only_active || is_active(r)) && matches(r, &query.filter)
        })
        .map(|r| r.pid)
        .collect();
    let mut parent = if query.tree {
        effective_parents(rows)
    } else {
        HashMap::new()
    };
    // A pinned row moves to the top with everything below it, unless it is
    // already below another pinned one.
    if !query.pinned.is_empty() {
        let lifted: Vec<i32> = included
            .iter()
            .filter(|pid| is_pinned(pid) && !above(**pid, &parent).any(|p| is_pinned(&p)))
            .copied()
            .collect();
        parent.retain(|pid, _| !lifted.contains(pid));
    }
    let mut shown = included.clone();
    shown.extend(included.iter().flat_map(|pid| above(*pid, &parent)));

    let mut roots = Vec::new();
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for &pid in &shown {
        match parent.get(&pid) {
            Some(&p) => children.entry(p).or_default().push(pid),
            None => roots.push(pid),
        }
    }
    let totals = add_up(rows, &parent, query);
    let values = |pid: i32| totals.get(&pid).map_or(&rows[&pid], |(r, _)| r);
    sort(&mut roots, &values, query);
    roots.sort_by_key(|pid| !is_pinned(pid));
    children.values_mut().for_each(|c| sort(c, &values, query));

    let mut lines = Vec::with_capacity(shown.len());
    let mut left: Vec<(i32, u16)> = roots.into_iter().rev().map(|pid| (pid, 0)).collect();
    while let Some((pid, depth)) = left.pop() {
        let below = children.get(&pid);
        let is_open = !query.closed.contains(&pid);
        lines.push(Line {
            pid,
            depth,
            has_children: below.is_some(),
            is_open,
            pinned: is_pinned(&pid),
            context: !included.contains(&pid),
        });
        let below = below.filter(|_| is_open).into_iter().flatten();
        left.extend(below.rev().map(|&c| (c, depth + 1)));
    }
    Arrangement {
        matched: included.iter().filter(|p| !exited.contains(p)).count(),
        lines,
        totals,
    }
}

/// The parents of `pid`, nearest first.
fn above(pid: i32, parent: &HashMap<i32, i32>) -> impl Iterator<Item = i32> {
    std::iter::successors(parent.get(&pid).copied(), |p| parent.get(p).copied())
}

/// Every closed row with what is below it, whatever the filter hides.
fn add_up(
    rows: &HashMap<i32, ProcessRow>,
    parent: &HashMap<i32, i32>,
    query: &Query,
) -> HashMap<i32, (ProcessRow, usize)> {
    let mut totals: HashMap<i32, (ProcessRow, usize)> = HashMap::new();
    let closed = query.closed.iter().filter_map(|pid| rows.get(pid));
    totals.extend(closed.map(|r| (r.pid, (r.clone(), 1))));
    if totals.is_empty() {
        return totals;
    }
    for row in rows.values() {
        for pid in above(row.pid, parent) {
            let Some((sum, count)) = totals.get_mut(&pid) else {
                continue;
            };
            let add = |to: &mut Option<f64>, more: Option<f64>| {
                *to = to.map_or(more, |v| Some(v + more.unwrap_or(0.0)));
            };
            add(&mut sum.cpu_pct, row.cpu_pct);
            add(&mut sum.cpu_avg_pct, row.cpu_avg_pct);
            add(&mut sum.top_tier_cpu_pct, row.top_tier_cpu_pct);
            add(&mut sum.gpu_pct, row.gpu_pct);
            add(&mut sum.net_in_per_s, row.net_in_per_s);
            add(&mut sum.net_out_per_s, row.net_out_per_s);
            add(&mut sum.power_w, row.power_w);
            if let Some(more) = row.footprint_bytes {
                sum.footprint_bytes = Some(sum.footprint_bytes.unwrap_or(0) + more);
            }
            *count += 1;
        }
    }
    totals.retain(|_, (_, count)| *count > 1);
    totals
}

/// Each row's parent, if it is listed; cycles are cut.
fn effective_parents(rows: &HashMap<i32, ProcessRow>) -> HashMap<i32, i32> {
    let mut parent: HashMap<i32, i32> = rows
        .values()
        .filter_map(|r| {
            r.ppid
                .filter(|p| *p != r.pid && rows.contains_key(p))
                .map(|p| (r.pid, p))
        })
        .collect();
    let mut done = HashSet::with_capacity(rows.len());
    for &start in rows.keys() {
        let mut path = Vec::new();
        let mut pid = start;
        while !done.contains(&pid) {
            path.push(pid);
            let Some(&p) = parent.get(&pid) else { break };
            if path.contains(&p) {
                parent.remove(&pid);
                break;
            }
            pid = p;
        }
        done.extend(path);
    }
    parent
}

/// Missing figures last in either direction, ties by pid. Percentages count
/// as shown, with one decimal.
fn sort<'a>(pids: &mut [i32], row: &dyn Fn(i32) -> &'a ProcessRow, query: &Query) {
    let direct = |o: Ordering| if query.ascending { o } else { o.reverse() };
    if query.sort == Column::Name {
        pids.sort_by_cached_key(|pid| (row(*pid).name.to_lowercase(), *pid));
        if !query.ascending {
            pids.reverse();
        }
        return;
    }
    let is_percent = !matches!(
        query.sort,
        Column::Memory | Column::Network | Column::Energy
    );
    let key = |pid: &i32| {
        let v = query.sort.value(row(*pid))?;
        Some(if is_percent { (v * 10.0).round() } else { v })
    };
    pids.sort_by(|a, b| {
        match (key(a), key(b)) {
            (Some(x), Some(y)) => direct(x.total_cmp(&y)),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        }
        .then(a.cmp(b))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::process;

    fn rows(list: Vec<ProcessRow>) -> HashMap<i32, ProcessRow> {
        list.into_iter().map(|r| (r.pid, r)).collect()
    }

    fn shown(rows: &HashMap<i32, ProcessRow>, query: &Query) -> Vec<(i32, u16, bool)> {
        let lines = arrange(rows, query, &HashSet::new()).lines;
        lines.iter().map(|l| (l.pid, l.depth, l.context)).collect()
    }

    #[test]
    fn a_tree_keeps_the_parents_of_what_it_shows() {
        let rows = rows(vec![
            process(1, 0, "launchd", None),
            process(10, 1, "idle", Some(0.0)),
            process(20, 1, "shell", Some(0.0)),
            process(21, 20, "build", Some(80.0)),
            process(30, 1, "browser", Some(12.0)),
        ]);
        let expected = vec![(1, 0, true), (30, 1, false), (20, 1, true), (21, 2, false)];
        assert_eq!(shown(&rows, &Query::default()), expected);
        assert_eq!(
            arrange(&rows, &Query::default(), &HashSet::new()).matched,
            2
        );
    }

    #[test]
    fn missing_figures_go_last_in_both_directions() {
        let rows = rows(vec![
            process(1, 0, "a", None),
            process(2, 0, "b", Some(5.0)),
            process(3, 0, "c", Some(50.0)),
            process(4, 0, "d", Some(5.04)),
        ]);
        let mut query = Query {
            tree: false,
            only_active: false,
            ..Query::default()
        };
        let pids = |q: &Query| shown(&rows, q).iter().map(|l| l.0).collect::<Vec<_>>();
        assert_eq!(pids(&query), [3, 2, 4, 1]);
        query.ascending = true;
        assert_eq!(pids(&query), [2, 4, 3, 1]);
    }

    #[test]
    fn pinned_rows_stand_on_top_and_closed_ones_add_up() {
        let rows = rows(vec![
            process(1, 0, "launchd", None),
            process(20, 1, "shell", Some(0.0)),
            process(21, 20, "build", Some(80.0)),
            process(22, 21, "compiler", Some(200.0)),
            process(30, 1, "browser", Some(12.0)),
        ]);
        let mut query = Query {
            pinned: ["build".to_string()].into(),
            closed: [21].into(),
            ..Query::default()
        };
        let expected = [(21, 0, false), (1, 0, true), (30, 1, false)];
        assert_eq!(shown(&rows, &query), expected);
        let (sum, count) = &arrange(&rows, &query, &HashSet::new()).totals[&21];
        assert_eq!((sum.cpu_pct, *count), (Some(280.0), 2));
        query.pinned.clear();
        query.filter = "SER cpu:>5".into();
        assert_eq!(shown(&rows, &query), [(1, 0, true), (30, 1, false)]);
    }

    #[test]
    fn a_cycle_of_parents_is_cut() {
        let rows = rows(vec![
            process(1, 2, "a", Some(9.0)),
            process(2, 1, "b", Some(9.0)),
        ]);
        assert_eq!(shown(&rows, &Query::default()).len(), 2);
    }

    #[test]
    fn the_header_adds_up_the_whole_mac() {
        let s = crate::demo::snapshot(0);
        assert_eq!(
            Column::Cpu.total(&s, 3).unwrap(),
            format!("{:.0}%", s.cpu_total_pct * 15.0)
        );
        assert_eq!(
            Column::Name.total(&s, 3).unwrap(),
            format!("3 of {} processes", s.process_count)
        );
        assert_eq!(Column::History.total(&s, 3), None);
    }
}
