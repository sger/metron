//! From one tick's rows to the forest the list shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use metron_sampler::{ProcessRow, ProcessStatus, Snapshot};

use super::order::Order;
use super::{
    AppGroup, Arrangement, Closed, Layout, Place, ProcessTotals, Query, Scope, app_row_id,
    is_active,
};
use crate::filter::Filter;

type Children = HashMap<i32, Vec<i32>>;

/// Arranges the snapshot's processes for the list.
///
/// `exited` are last rows of processes that are gone (see
/// [`RowLinger`](crate::RowLinger)); they follow the scope, filter and sort
/// like any other, but a running process with the same pid wins. `collapsed`
/// are the rows of the tree the user closed: they count for everything below
/// them.
pub fn arrange(
    snapshot: &Arc<Snapshot>,
    exited: &[Arc<ProcessRow>],
    query: &Query,
    collapsed: &HashSet<i32>,
) -> Arrangement {
    let mut list = Arrangement {
        snapshot: Some(Arc::clone(snapshot)),
        ..Arrangement::default()
    };
    list.places
        .reserve(snapshot.processes.len() + exited.len() + snapshot.apps.len());
    for (i, row) in snapshot.processes.iter().enumerate() {
        list.places.insert(row.pid, Place::Running(i));
    }
    for row in exited {
        list.places.entry(row.pid).or_insert_with(|| {
            list.exited.insert(row.pid);
            Place::Own(Arc::clone(row))
        });
    }

    let filter = Filter::new(&query.filter);
    list.is_filtered = !filter.is_empty();
    let app_names: HashMap<u64, &str> = if filter.is_empty() {
        HashMap::new()
    } else {
        let names = snapshot.apps.iter().map(|a| (a.id, a.name.as_str()));
        names.collect()
    };
    let mut included = Vec::new();
    let mut pinned = HashSet::new();
    let mut matched = ProcessTotals::default();
    for &pid in list.places.keys() {
        let Some(row) = list.row(pid) else { continue };
        let is_pinned = !query.pinned.is_empty() && query.pinned.contains(&row.name);
        if is_pinned {
            pinned.insert(pid);
        }
        let app = || Some(*app_names.get(&row.app_id?)?);
        let is_included = is_pinned
            || ((query.scope == Scope::All || is_active(row))
                && (filter.is_empty() || filter.matches(row, app())));
        if is_included {
            included.push(pid);
            if !list.exited.contains(&pid) {
                matched.add(row);
            }
        }
    }
    list.pinned = pinned;
    list.matched_count = matched.count;
    list.matched = list.is_filtered.then_some(matched);

    let (mut roots, mut children) = match query.layout {
        Layout::Flat => (included, Children::new()),
        Layout::Apps => by_app(&mut list, snapshot, &included, &query.pinned),
        Layout::Tree => tree(&mut list, &included, collapsed),
    };

    let order = Order::new(&list, query.sort, query.ascending);
    // Pinned rows first, each group in sort order.
    roots.sort_unstable_by_key(|pid| !list.pinned.contains(pid));
    let rest = roots.partition_point(|pid| list.pinned.contains(pid));
    let (first, others) = roots.split_at_mut(rest);
    order.sort(first);
    order.sort(others);
    children.values_mut().for_each(|c| order.sort(c));
    drop(order);
    list.shape.roots = roots;
    list.shape.children = children;
    list
}

/// The included rows plus every ancestor on their way to a root.
fn tree(
    list: &mut Arrangement,
    included: &[i32],
    collapsed: &HashSet<i32>,
) -> (Vec<i32>, Children) {
    let mut parent = parents(list);
    // A pinned row moves to the top level with its subtree, unless it
    // already sits under another pinned row.
    let lifted: Vec<i32> = list
        .pinned
        .iter()
        .copied()
        .filter(|&pid| !has_pinned_ancestor(pid, &parent, &list.pinned))
        .collect();
    for pid in lifted {
        parent.remove(&pid);
    }

    let mut context: HashSet<i32> = HashSet::with_capacity(included.len());
    for &pid in included {
        let mut cur = Some(pid);
        while let Some(c) = cur.filter(|&c| context.insert(c)) {
            cur = parent.get(&c).copied();
        }
    }
    let mut roots = Vec::new();
    let mut children = Children::new();
    for &pid in &context {
        match parent.get(&pid) {
            Some(&p) => children.entry(p).or_default().push(pid),
            None => roots.push(pid),
        }
    }
    for pid in included {
        context.remove(pid);
    }
    list.shape.context = context;

    // While filtering every parent is open.
    if !list.is_filtered {
        let closed = collapsed.iter().filter(|pid| children.contains_key(pid));
        add_up(list, closed, &parent);
    }
    (roots, children)
}

/// Adds everything below each of `closed` to it, whatever the scope shows.
fn add_up<'a>(
    list: &mut Arrangement,
    closed: impl Iterator<Item = &'a i32>,
    parent: &HashMap<i32, i32>,
) {
    let mut closed = closed.peekable();
    if closed.peek().is_none() {
        return;
    }
    let mut below = Children::new();
    for (&pid, &p) in parent {
        if !list.exited.contains(&pid) {
            below.entry(p).or_default().push(pid);
        }
    }
    for &pid in closed {
        let Some(row) = list.row(pid) else { continue };
        let mut totals = ProcessTotals::default();
        totals.add(row);
        let mut added = Vec::new();
        let mut left = below.get(&pid).cloned().unwrap_or_default();
        while let Some(next) = left.pop() {
            if let Some(row) = list.row(next) {
                totals.add(row);
                added.push(next);
            }
            left.extend(below.get(&next).into_iter().flatten());
        }
        if !added.is_empty() {
            let row = totals.on(row.clone());
            list.closed.insert(pid, Closed { row, below: added });
        }
    }
}

fn has_pinned_ancestor(pid: i32, parent: &HashMap<i32, i32>, pinned: &HashSet<i32>) -> bool {
    let mut cur = parent.get(&pid);
    while let Some(c) = cur {
        if pinned.contains(c) {
            return true;
        }
        cur = parent.get(c);
    }
    false
}

/// Each row's parent in the list: its ppid when that process is there and
/// isn't the row itself. Cycles (pid 0 is its own parent) are cut.
fn parents(list: &Arrangement) -> HashMap<i32, i32> {
    let mut parent: HashMap<i32, i32> = HashMap::with_capacity(list.places.len());
    for &pid in list.places.keys() {
        let ppid = list.row(pid).and_then(|r| r.ppid);
        if let Some(p) = ppid.filter(|p| *p != pid && list.places.contains_key(p)) {
            parent.insert(pid, p);
        }
    }
    let mut done: HashSet<i32> = HashSet::with_capacity(list.places.len());
    let mut path = Vec::new();
    for &start in list.places.keys() {
        let mut cur = start;
        path.clear();
        // `path` is short: processes are rarely more than ten deep.
        while !done.contains(&cur) {
            path.push(cur);
            let Some(&p) = parent.get(&cur) else { break };
            if let Some(at) = path.iter().position(|&seen| seen == p) {
                // A cycle. The lowest pid becomes a root, so that it is the
                // same one on every tick.
                if let Some(first) = path[at..].iter().min() {
                    parent.remove(first);
                }
                break;
            }
            cur = p;
        }
        done.extend(&path);
    }
    parent
}

/// An app's processes, listed or not.
struct Members {
    totals: ProcessTotals,
    /// `None` when they belong to different users.
    user: Option<String>,
    listed: usize,
}

/// One root per app with its processes below it. A process alone in its app,
/// or in none, stands for itself, and so does a pinned one.
fn by_app(
    list: &mut Arrangement,
    snapshot: &Snapshot,
    included: &[i32],
    pinned_names: &HashSet<String>,
) -> (Vec<i32>, Children) {
    let mut members: HashMap<u64, Members> = HashMap::new();
    let mut any_stopped: HashSet<u64> = HashSet::new();
    let running = |list: &Arrangement| -> Vec<i32> {
        let pids = list.places.keys().copied();
        pids.filter(|pid| !list.exited.contains(pid)).collect()
    };
    let running = running(list);
    for &pid in &running {
        let Some(row) = list.row(pid) else { continue };
        let Some(app) = row.app_id else { continue };
        let m = members.entry(app).or_insert_with(|| Members {
            totals: ProcessTotals::default(),
            user: row.user.clone(),
            listed: 0,
        });
        m.totals.add(row);
        if m.user != row.user {
            m.user = None;
        }
        if row.status == Some(ProcessStatus::Stopped) {
            any_stopped.insert(app);
        }
    }
    // Everything of its bundle stands still, and there is something. What
    // was only started from the app doesn't count.
    let is_paused = |list: &Arrangement, id: u64, bundle: Option<&str>| {
        let Some(bundle) = bundle.filter(|_| any_stopped.contains(&id)) else {
            return false;
        };
        let mut inside = running
            .iter()
            .filter_map(|&pid| list.row(pid))
            .filter(|r| r.app_id == Some(id) && is_inside(r.path.as_deref(), bundle))
            .map(|r| r.status == Some(ProcessStatus::Stopped))
            .peekable();
        inside.peek().is_some() && inside.all(|stopped| stopped)
    };

    // Every app keeps its row, listed or not: until the next new order the
    // list may still show it.
    let mut row_of: HashMap<u64, i32> = HashMap::new();
    for app in &snapshot.apps {
        let Some(m) = members.get(&app.id) else {
            continue;
        };
        let id = app_row_id(app.id);
        let group = AppGroup {
            count: m.totals.count,
            is_whole: true,
            is_paused: is_paused(list, app.id, app.path.as_deref()),
        };
        let row = m.totals.app_row(app, m.user.clone());
        list.places.insert(id, Place::Own(Arc::new(row)));
        list.groups.insert(id, group);
        if group.count > 1 {
            row_of.insert(app.id, id);
        }
        if pinned_names.contains(&app.name) {
            list.pinned.insert(id);
        }
    }

    let mut roots = Vec::new();
    let mut children = Children::new();
    for &pid in included {
        let app = list.row(pid).and_then(|r| r.app_id);
        let Some((app, group)) = app.and_then(|app| Some((app, *row_of.get(&app)?))) else {
            roots.push(pid);
            continue;
        };
        if !list.exited.contains(&pid)
            && let Some(m) = members.get_mut(&app)
        {
            m.listed += 1;
        }
        if list.pinned.contains(&pid) && !list.pinned.contains(&group) {
            roots.push(pid);
        } else {
            children.entry(group).or_default().push(pid);
        }
    }
    for (app, &group) in &row_of {
        if children.contains_key(&group) || list.pinned.contains(&group) {
            roots.push(group);
        }
        if let (Some(m), Some(g)) = (members.get(app), list.groups.get_mut(&group)) {
            g.is_whole = m.listed == m.totals.count;
        }
    }
    (roots, children)
}

fn is_inside(path: Option<&str>, bundle: &str) -> bool {
    path.and_then(|p| p.strip_prefix(bundle))
        .is_some_and(|rest| rest.starts_with('/'))
}
