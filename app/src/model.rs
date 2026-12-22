//! What the window shows: the newest snapshot, the order of its list, and
//! what happened over the last minutes. It takes finished samples and the
//! user's wishes; it reads no clock and nothing from the system itself.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use metron_sampler::{ProcessRow, ThermalState};
use metron_view::events::RecordingSpan;
use metron_view::list::ColumnTotal;
use metron_view::{
    Arrangement, Clock, Column, EventLog, Filter, GraphMarkers, ProcessHistory, ProcessKey, Query,
    RowLinger, SystemHistory, Tile, arrange, list,
};

use crate::feed::{Recording, Request, Tick};
use crate::settings::{Settings, SettingsFile};

/// The figures change every second, the order only every other: rows that
/// keep their place are easier to read and to click.
const ORDER_EVERY_MS: u64 = 1500;

/// One row of the list as it stands on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub pid: i32,
    pub depth: u16,
    pub has_children: bool,
    pub is_open: bool,
}

#[derive(Default)]
pub struct Model {
    settings: Settings,
    file: SettingsFile,
    /// The text in the search field. Not kept.
    filter: String,
    holds_order: bool,
    pub snapshot: Option<Arc<metron_sampler::Snapshot>>,
    pub arrangement: Arrangement,
    /// The arrangement's rows that aren't below a closed one.
    pub lines: Vec<Line>,
    /// The figures above the columns.
    pub totals: std::collections::BTreeMap<Column, ColumnTotal>,
    pub history: SystemHistory,
    pub process_history: ProcessHistory,
    pub events: EventLog,
    pub thermal: Option<ThermalState>,
    pub error: Option<String>,
    /// How the user reads times.
    pub clock: Clock,
    /// The tile whose details are open.
    pub open_tile: Option<Tile>,
    pub recording: Option<Recording>,
    /// Why the last one didn't start.
    pub recording_error: Option<String>,
    /// Those of the last five minutes.
    pub recordings: Vec<RecordingSpan>,
    linger: RowLinger,
    /// Parents in the tree start open, apps closed. These are the others.
    closed: HashSet<i32>,
    opened: HashSet<i32>,
    ordered_at_ms: u64,
}

impl Model {
    pub fn new(file: SettingsFile, settings: Settings) -> Self {
        Self {
            file,
            settings,
            ..Self::default()
        }
    }

    pub fn now(&self) -> u64 {
        self.snapshot.as_ref().map_or(0, |s| s.taken_at_ms)
    }

    // The user's wishes

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Changes them and shows it at once.
    pub fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        let old = self.settings.clone();
        change(&mut self.settings);
        let (old, new) = (old, &self.settings);
        if old == *new {
            return;
        }
        // A held order survives another scope, but not another sort or layout.
        let reorders = (old.layout, old.sort, old.ascending, &old.pinned)
            != (new.layout, new.sort, new.ascending, &new.pinned);
        if reorders || old.scope != new.scope || old.highlights_changes != new.highlights_changes {
            self.rearrange(reorders);
        }
        self.close_lost_tile();
        self.save();
    }

    /// Changes them without keeping that yet, for what changes many times
    /// while the user drags.
    pub fn adjust(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
    }

    pub fn save(&mut self) {
        if let Err(e) = self.file.save(&self.settings) {
            self.error = Some(format!("The settings can't be saved: {e}"));
        }
    }

    pub fn search(&mut self, text: String) {
        if self.filter != text {
            self.filter = text;
            self.rearrange(false);
        }
    }

    pub fn holds_order(&self) -> bool {
        self.holds_order
    }

    /// Rows keep their places while their figures go on.
    pub fn hold_order(&mut self, holds: bool) {
        if self.holds_order != holds {
            self.holds_order = holds;
            self.rearrange(false);
        }
    }

    /// A click on a column's name: sort by it, or turn the order around.
    pub fn sort(&mut self, column: Column) {
        if !column.is_sortable() {
            return;
        }
        self.change(|s| {
            s.ascending = if s.sort == column {
                !s.ascending
            } else {
                column.default_ascending()
            };
            s.sort = column;
        });
    }

    /// Opens or closes a row.
    pub fn toggle(&mut self, pid: i32) {
        let is_app = self.arrangement.group(pid).is_some();
        let rows = if is_app {
            &mut self.opened
        } else {
            &mut self.closed
        };
        if !rows.remove(&pid) {
            rows.insert(pid);
        }
        if is_app {
            self.unfold();
        } else {
            // A closed row shows totals.
            self.rearrange(false);
        }
    }

    /// Opens or closes a row and every one below it.
    pub fn open_all(&mut self, pid: i32, opens: bool) {
        let mut next = vec![pid];
        while let Some(pid) = next.pop() {
            let children = self.arrangement.children(pid);
            if children.is_empty() {
                continue;
            }
            next.extend(children);
            let is_app = self.arrangement.group(pid).is_some();
            let (rows, belongs) = if is_app {
                (&mut self.opened, opens)
            } else {
                (&mut self.closed, !opens)
            };
            if belongs {
                rows.insert(pid);
            } else {
                rows.remove(&pid);
            }
        }
        self.rearrange(false);
    }

    /// Opens every row above this one. Where it is then, or nothing if the
    /// list leaves it out.
    pub fn reveal(&mut self, pid: i32) -> Option<usize> {
        let place = |lines: &[Line]| lines.iter().position(|l| l.pid == pid);
        if let Some(ix) = place(&self.lines) {
            return Some(ix);
        }
        let below = self.arrangement.shape.children.iter();
        let above: HashMap<i32, i32> = below
            .flat_map(|(parent, pids)| pids.iter().map(|pid| (*pid, *parent)))
            .collect();
        let mut next = above.get(&pid);
        next?;
        while let Some(parent) = next {
            if self.arrangement.group(*parent).is_some() {
                self.opened.insert(*parent);
            } else {
                self.closed.remove(parent);
            }
            next = above.get(parent);
        }
        self.rearrange(false);
        place(&self.lines)
    }

    /// The row this one is below of.
    pub fn row_above(&self, ix: usize) -> Option<usize> {
        let depth = self.lines.get(ix)?.depth;
        self.lines[..ix].iter().rposition(|l| l.depth < depth)
    }

    /// Pins every process with this name, or none of them any more.
    pub fn toggle_pin(&mut self, name: &str) {
        self.change(|s| {
            if !s.pinned.remove(name) {
                s.pinned.insert(name.to_owned());
            }
        });
    }

    /// Opens a tile's details, or closes them.
    pub fn toggle_tile(&mut self, tile: Tile) {
        self.open_tile = (self.open_tile != Some(tile)).then_some(tile);
    }

    /// Nothing is left that its details belong to.
    fn close_lost_tile(&mut self) {
        if let Some(tile) = self.open_tile
            && !(self.settings.shows_graph && self.tiles().contains(&tile))
        {
            self.open_tile = None;
        }
    }

    // What it shows

    /// The tiles beside the graph, from left to right.
    pub fn tiles(&self) -> Vec<Tile> {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or(vec![], |s| Tile::all(s, &self.settings.hidden_tiles))
    }

    /// Spikes, alerts and recordings of the last five minutes.
    pub fn markers(&self) -> GraphMarkers {
        let window = (
            self.now().saturating_sub(SystemHistory::SPAN_MS),
            self.now(),
        );
        let events = self.events.entries().iter().map(|e| &e.event);
        GraphMarkers::new(window, events, &self.recordings, 1000)
    }

    /// The columns on screen, from left to right.
    pub fn columns(&self) -> Vec<Column> {
        let is_shown = |c: &Column| {
            !self.settings.hidden_columns.contains(c)
                && (*c != Column::TopTier || self.can_split_by_tier())
        };
        let columns = self.settings.columns.iter().copied();
        columns.filter(is_shown).collect()
    }

    /// macOS splits a process's CPU time only on chips with two tiers.
    pub fn can_split_by_tier(&self) -> bool {
        self.snapshot.as_ref().is_none_or(|s| s.tiers.len() == 2)
    }

    /// The fastest tier's own name.
    pub fn top_tier(&self) -> Option<&str> {
        let tiers = &self.snapshot.as_ref()?.tiers;
        let fastest = tiers.iter().min_by_key(|t| t.index)?;
        (tiers.len() == 2).then_some(fastest.name.as_str())
    }

    /// Whether the row belongs to a process that has just started.
    pub fn is_fresh(&self, pid: i32) -> bool {
        self.settings.highlights_changes && self.linger.fresh().contains(&pid)
    }

    /// What the window shows that costs extra to read.
    pub fn request(&self) -> Request {
        let filter = Filter::new(&self.filter);
        let is_used = |c| self.settings.sort == c || self.columns().contains(&c);
        let tile = self.open_tile;
        Request {
            gpu: is_used(Column::Gpu) || filter.needs_gpu() || tile.is_some_and(Tile::needs_gpu),
            network: is_used(Column::Network)
                || filter.needs_network()
                || tile.is_some_and(Tile::needs_network),
        }
    }

    /// The processes behind a row, as the history knows them.
    pub fn keys(&self, pid: i32) -> Vec<ProcessKey> {
        let rows = self.arrangement.processes(pid);
        rows.into_iter().map(ProcessKey::from).collect()
    }

    // Per tick

    /// `is_seen`: somebody sees the list, so it is worth arranging.
    pub fn apply(&mut self, tick: Tick, is_seen: bool) {
        let snapshot = Arc::new(tick.snapshot);
        self.history.append(&snapshot, &self.pinned());
        self.process_history.append(&snapshot);
        self.events.append(tick.events);
        self.thermal = tick.thermal;
        self.error = None;
        self.snapshot = Some(Arc::clone(&snapshot));
        self.close_lost_tile();
        if !is_seen {
            return;
        }
        self.linger.ingest(&snapshot);
        if snapshot.taken_at_ms.saturating_sub(self.ordered_at_ms) < ORDER_EVERY_MS {
            let new = self.arranged().keeping_order(&self.arrangement);
            self.show(new);
        } else {
            self.rearrange(false);
        }
    }

    /// The window can be seen again. What started and ended meanwhile isn't
    /// marked as if it happened just now.
    pub fn look_again(&mut self) {
        self.linger = RowLinger::default();
        if let Some(snapshot) = &self.snapshot {
            self.linger.ingest(snapshot);
        }
        self.rearrange(false);
    }

    fn pinned(&self) -> HashSet<String> {
        self.settings.pinned.iter().cloned().collect()
    }

    fn query(&self) -> Query {
        Query {
            scope: self.settings.scope,
            layout: self.settings.layout,
            filter: self.filter.clone(),
            sort: self.settings.sort,
            ascending: self.settings.ascending,
            pinned: self.pinned(),
        }
    }

    fn arranged(&self) -> Arrangement {
        let Some(snapshot) = &self.snapshot else {
            return Arrangement::default();
        };
        let exited: &[Arc<ProcessRow>] = if self.settings.highlights_changes {
            self.linger.exited()
        } else {
            &[]
        };
        arrange(snapshot, exited, &self.query(), &self.closed)
    }

    /// A new order. A held one only changes if the user asked for another.
    fn rearrange(&mut self, reorders: bool) {
        let mut new = self.arranged();
        if self.holds_order && !reorders {
            new = new.holding_order(&self.arrangement);
        }
        self.ordered_at_ms = self.now();
        self.show(new);
    }

    fn show(&mut self, new: Arrangement) {
        self.arrangement = new;
        let rows = &self.arrangement;
        self.closed.retain(|pid| rows.row(*pid).is_some());
        self.opened.retain(|pid| rows.row(*pid).is_some());
        if let Some(snapshot) = &self.snapshot {
            self.totals = list::column_totals(snapshot, rows.matched_count(), rows.matched());
        }
        self.unfold();
    }

    fn unfold(&mut self) {
        let mut lines = std::mem::take(&mut self.lines);
        lines.clear();
        let mut next: Vec<(i32, u16)> = Vec::new();
        let below = |pids: &[i32], depth| {
            let rows: Vec<(i32, u16)> = pids.iter().rev().map(|&pid| (pid, depth)).collect();
            rows
        };
        next.extend(below(self.arrangement.roots(), 0));
        while let Some((pid, depth)) = next.pop() {
            let children = self.arrangement.children(pid);
            let is_open = !children.is_empty() && self.is_open(pid);
            lines.push(Line {
                pid,
                depth,
                has_children: !children.is_empty(),
                is_open,
            });
            if is_open {
                next.extend(below(children, depth + 1));
            }
        }
        self.lines = lines;
    }

    /// While filtering everything is open, except an app that matches as a
    /// whole.
    fn is_open(&self, pid: i32) -> bool {
        let is_filtered = self.arrangement.is_filtered();
        match self.arrangement.group(pid) {
            Some(app) => self.opened.contains(&pid) || (is_filtered && !app.is_whole),
            None => is_filtered || !self.closed.contains(&pid),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Model;
    use crate::demo::{LAST, filled, tick};
    use crate::feed::Request;
    use metron_view::{Column, Layout, Preset, Scope, Tile, TileKind};

    fn names(model: &Model) -> Vec<String> {
        let title = |l: &super::Line| model.arrangement.title(l.pid).name;
        model.lines.iter().map(title).collect()
    }

    #[test]
    fn an_ended_process_stays_a_moment_and_a_new_one_is_marked() {
        let mut model = filled();
        assert!(model.arrangement.is_exited(3400) && model.is_fresh(3611));
        assert!(names(&model).contains(&"packager".to_owned()));
        (1..6).for_each(|more| model.apply(tick(LAST + more), true));
        assert!(!names(&model).contains(&"packager".to_owned()) && !model.is_fresh(3611));
    }

    #[test]
    fn nothing_is_marked_after_nobody_looked() {
        let mut model = Model::default();
        model.apply(tick(LAST - 1), true);
        model.apply(tick(LAST), false);
        model.look_again();
        assert!(!model.is_fresh(3611) && !model.arrangement.is_exited(3400));
        assert!(names(&model).contains(&"linker".to_owned()));
        assert_eq!(model.history.points().len(), 2, "its history went on");
    }

    #[test]
    fn a_held_order_ends_with_another_sort() {
        let mut model = filled();
        model.change(|s| (s.layout, s.highlights_changes) = (Layout::Flat, false));
        model.hold_order(true);
        let held = names(&model);
        for second in 1..30 {
            model.apply(tick(LAST + second), true);
        }
        let shown = names(&model);
        let stayed: Vec<_> = shown.iter().filter(|n| held.contains(n)).collect();
        let expected: Vec<_> = held.iter().filter(|n| shown.contains(n)).collect();
        assert_eq!(stayed, expected);
        model.sort(Column::Name);
        assert_ne!(names(&model)[2..], held[2..]);
    }

    #[test]
    fn the_order_changes_every_other_tick() {
        let mut model = filled();
        let ordered = model.ordered_at_ms;
        model.apply(tick(LAST + 1), true);
        assert_eq!(model.ordered_at_ms, ordered);
        model.apply(tick(LAST + 2), true);
        assert_eq!(model.ordered_at_ms, ordered + 2000);
    }

    #[test]
    fn parents_start_open_and_apps_closed() {
        let mut model = filled();
        assert!(names(&model).contains(&"compiler".to_owned()));
        model.toggle(3305);
        assert!(!names(&model).contains(&"compiler".to_owned()));
        let closed = model.arrangement.title(3305);
        assert_eq!(closed.badge.as_deref(), Some("Σ 3"));
        // The packager has ended, so it isn't added in. Whoever searches wants to see what was found.
        model.search("compiler".into());
        assert!(names(&model).contains(&"compiler".to_owned()));
        model.search(String::new());
        assert!(!names(&model).contains(&"compiler".to_owned()));

        model.change(|s| s.layout = Layout::Apps);
        let app = model.lines.iter().find(|l| l.has_children).unwrap();
        assert!(!app.is_open && app.pid < 0);
        let (pid, before) = (app.pid, model.lines.len());
        model.toggle(pid);
        assert!(model.lines.len() > before);
    }

    #[test]
    fn a_row_opens_and_closes_with_everything_below_it() {
        let mut model = filled();
        let quill = 3010;
        model.open_all(quill, false);
        assert!([quill, 3200, 3305].iter().all(|p| model.closed.contains(p)));
        // Opened by itself, what is below it is still closed.
        model.toggle(quill);
        let shell = model.lines.iter().position(|l| l.pid == 3200).unwrap();
        assert!(!model.lines[shell].is_open);
        let above = model.row_above(shell).unwrap();
        assert_eq!(model.lines[above].pid, quill);
        model.open_all(quill, true);
        assert!(model.closed.is_empty());
    }

    #[test]
    fn a_pin_holds_for_the_name() {
        let mut model = filled();
        model.toggle_pin("syncd");
        assert!(model.arrangement.pinned().contains(&940));
        model.toggle_pin("syncd");
        assert!(!model.arrangement.pinned().contains(&940));
    }

    #[test]
    fn gpu_and_network_are_read_only_when_something_shows_them() {
        let mut model = Model::default();
        let both = Request {
            gpu: true,
            network: true,
        };
        assert_eq!(model.request(), both);
        model.change(|s| s.show_columns(Preset::Cpu));
        assert_eq!(model.request(), Request::default());
        model.search("net:>1mb".into());
        assert!(model.request().network && !model.request().gpu);
        model.search(String::new());
        model.sort(Column::Gpu);
        assert!(model.request().gpu);
    }

    #[test]
    fn the_details_of_a_tile_need_its_figures_only_while_open() {
        let mut model = filled();
        model.change(|s| s.show_columns(Preset::Cpu));
        assert_eq!(model.request(), Request::default());
        model.toggle_tile(Tile::Gpu);
        assert!(model.request().gpu && !model.request().network);
        model.toggle_tile(Tile::Network);
        assert!(model.request().network && !model.request().gpu);
        model.change(|s| s.toggle_tile(TileKind::Network));
        assert_eq!(
            (model.open_tile, model.request()),
            (None, Request::default())
        );
        model.toggle_tile(Tile::Gpu);
        model.change(|s| s.shows_graph = false);
        assert_eq!(model.open_tile, None);
    }

    #[test]
    fn a_row_is_found_below_closed_ones() {
        let mut model = filled();
        model.open_all(3010, false);
        let ix = model.reveal(3311).unwrap();
        assert_eq!(model.lines[ix].pid, 3311);
        assert_eq!(
            model.arrangement.title(3305).badge,
            None,
            "no totals any more"
        );
        model.change(|s| s.layout = Layout::Apps);
        assert!(model.lines.iter().all(|l| l.pid != 3311));
        let ix = model.reveal(3311).unwrap();
        assert_eq!(model.lines[ix].pid, 3311);
        model.search("syncd".into());
        assert_eq!(model.reveal(3311), None);
        assert!(!names(&model).contains(&"compiler".to_owned()));
    }

    #[test]
    fn active_leaves_out_what_is_idle() {
        let mut model = filled();
        model.change(|s| s.scope = Scope::Active);
        let shown = names(&model);
        assert!(shown.contains(&"compiler".to_owned()) && !shown.contains(&"leftover".to_owned()));
    }
}
