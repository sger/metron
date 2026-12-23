//! The main window: title bar, graph and tiles, the process list, events,
//! the figures along the bottom, and the inspector on the right. Each part is drawn again only when it changes.

mod bar;
mod details;
mod events;
mod graph;
mod insights;
mod inspector;
mod list;
mod menu;
mod moment;
mod panel;
mod place;
mod rows;
mod settings;
mod sources;
mod spoken;
mod status;
#[cfg(test)]
mod tests;
mod tiles;
mod timeline;
mod tip;
mod totals;
mod trend;
mod welcome;

use std::ops::Range;
use std::path::Path;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::{TableDelegate, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::*;

use crate::actions::{Actions, Background, Question, State};
use crate::look;
use crate::menus::{self, Checks};
use crate::model::{Line, Model};
use crate::sampling::{Sampled, Sampling, Viewer, now_ms};
use crate::settings::ThemeChoice;
use crate::sys;
use events::Events;
use graph::Graph;
use inspector::Inspector;
use list::List;
use menu::{
    CopyText, End, Inspect, Reveal, SelectProcess, SetBackground, SetPaused, ShowActions,
    ShowPreset, ToggleColumn, TogglePin,
};
use moment::Moment;
use rows::Rows;
use spoken::{Spoken, cached};
use status::Status;
use tiles::Tiles;

pub use insights::Insights;
pub use panel::Panel;
pub use place::{USUAL, frame, options, place};
pub use settings::Settings;
pub use sources::Sources;
pub use timeline::Timeline;
pub use welcome::Welcome;

/// How high graph and tiles can be.
const GRAPH: std::ops::RangeInclusive<f32> = 150.0..=320.0;
/// The least room the graph gets while the tiles still fit.
const LEAST_GRAPH: f32 = 300.;
const LEAST_LIST: f32 = 200.;
const STATUS: f32 = 26.;

/// An edge between two parts that the pointer can drag.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    /// Below the graph.
    Graph,
    /// Above the events.
    Events,
    /// Left of the inspector.
    Inspector,
}

struct Drag {
    edge: Edge,
    from: Point<Pixels>,
    /// How large the part was then.
    size: f32,
}

pub struct Main {
    model: Entity<Model>,
    table: Entity<TableState<List>>,
    rows: Entity<Rows>,
    graph: Entity<Graph>,
    moment: Entity<Moment>,
    tiles: Entity<Tiles>,
    status: Entity<Status>,
    events: Entity<Events>,
    inspector: Entity<Inspector>,
    /// Takes the samples, unless the data is made up.
    sampling: Option<Entity<Sampling>>,
    search: Entity<InputState>,
    /// Has the keys when nothing else does: menus only reach what is focused.
    focus: FocusHandle,
    drag: Option<Drag>,
    /// How wide the window is, and the list that the columns were made for.
    width: Pixels,
    fitted: Pixels,
    /// What the menu bar says.
    checks: Option<Checks>,
    watch: Vec<Subscription>,
}

/// Shows a dialog; `agreed` runs if the user does.
fn ask<T: 'static>(
    actions: Actions,
    question: Question,
    agreed: impl FnOnce(&mut T, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) {
    // Not from in here: macOS draws the window while the dialog opens, and
    // the app would still be busy with this click.
    cx.spawn(async move |this, cx: &mut AsyncApp| {
        let app = cx.clone();
        actions.show(question, move |agrees| {
            if agrees {
                app.spawn(async move |cx| this.update(cx, agreed)).detach();
            }
        });
    })
    .detach();
}

/// Light and dark as the system has it, unless the user chose one.
fn follow_appearance<T: 'static>(
    model: &Entity<Model>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Subscription {
    let model = model.clone();
    cx.observe_window_appearance(window, move |_, window, cx| {
        if model.read(cx).settings().theme == ThemeChoice::System {
            Theme::sync_system_appearance(Some(window), cx);
            look::apply(cx);
        }
    })
}

/// Tells `sampling` whether this window can be seen, and `update` of every
/// sample while it can. Light and dark follow the system.
fn live<T: 'static>(
    viewer: Viewer,
    model: &Entity<Model>,
    sampling: &Entity<Sampling>,
    window: &mut Window,
    cx: &mut Context<T>,
    update: fn(&mut T, &mut Context<T>),
) -> [Subscription; 4] {
    let seen = sampling.clone();
    let clock = model.clone();
    [
        cx.observe_window_visibility(window, move |this, visibility, _, cx| {
            seen.update(cx, |s, cx| s.seen(viewer, visibility.is_visible(), cx));
            update(this, cx);
        }),
        cx.subscribe(sampling, move |this, sampling, _: &Sampled, cx| {
            if sampling.read(cx).sees(viewer) {
                update(this, cx);
            }
        }),
        // Whoever changed how times are written comes back from the settings.
        cx.observe_window_activation(window, move |this, window, cx| {
            if window.is_window_active() {
                clock.update(cx, |model, _| model.clock = sys::clock());
                update(this, cx);
            }
        }),
        follow_appearance(model, window, cx),
    ]
}

/// Makes the window as high as this content, now and whenever it changes.
fn fit(content: impl IntoElement) -> Div {
    let measure = |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let now = window.viewport_size();
        let height = bounds.size.height.ceil();
        if now.height != height {
            window.resize(size(now.width, height));
        }
    };
    let paint = |_: Bounds<Pixels>, (), _: &mut Window, _: &mut App| ();
    let measure = canvas(measure, paint).absolute().inset_0();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .child(content)
        .child(measure)
}

/// What the menus do to any window.
fn window_actions(root: Div) -> Div {
    root.on_action(|_: &menus::CloseWindow, window, _| window.remove_window())
        .on_action(|_: &menus::Minimize, window, _| window.minimize_window())
        .on_action(|_: &menus::Zoom, window, _| window.zoom_window())
        .on_action(|_: &menus::FullScreen, window, _| window.toggle_fullscreen())
}

impl Main {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let width = window.viewport_size().width;
        let mut list = List::new(model.clone());
        list.fit(width, cx);
        let table = cx.new(|cx| {
            TableState::new(list, window, cx)
                .col_movable(true)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        let searched = model.read(cx).searched().to_owned();
        let search = cx.new(|cx| {
            let field = InputState::new(window, cx).placeholder("Name, app or cpu:>50");
            // From before the window was closed.
            field.default_value(searched)
        });
        let watch = vec![
            cx.observe(&model, |this, _, cx| this.update_list(cx)),
            cx.subscribe(&table, Self::table_changed),
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = search.read(cx).value().to_string();
                    this.tell(cx, |model| model.search(text));
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.width = window.viewport_size().width;
                this.update_list(cx);
                let frame = place::frame(window, cx);
                this.model.update(cx, |m, _| {
                    m.adjust(|s| s.window = frame.or(s.window.take()))
                });
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
        ];
        let mut main = Self {
            rows: cx.new(|cx| Rows::new(model.clone(), table.clone(), cx)),
            graph: cx.new(|cx| Graph::new(model.clone(), cx)),
            moment: cx.new(|cx| Moment::new(model.clone(), cx)),
            tiles: cx.new(|cx| Tiles::new(model.clone(), cx)),
            status: cx.new(|cx| Status::new(model.clone(), cx)),
            events: cx.new(|cx| Events::new(model.clone(), cx)),
            inspector: cx.new(|cx| Inspector::new(model.clone(), window, cx)),
            sampling: None,
            model,
            table,
            search,
            focus: cx.focus_handle(),
            drag: None,
            width,
            fitted: width,
            checks: None,
            watch,
        };
        main.focus.focus(window, cx);
        main.update_list(cx);
        main
    }

    /// Follows the Mac from now on, and the system's light and dark look.
    pub fn sample(
        &mut self,
        sampling: Entity<Sampling>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sampling = Some(sampling.clone());
        let seen = cx.observe_window_visibility(window, move |_, visibility, _, cx| {
            sampling.update(cx, |s, cx| {
                s.seen(Viewer::Main, visibility.is_visible(), cx)
            });
        });
        let appearance = follow_appearance(&self.model, window, cx);
        // Whoever changed how times are written comes back from the settings.
        let active = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.model.update(cx, |model, _| model.clock = sys::clock());
            }
        });
        self.model.update(cx, |model, _| model.clock = sys::clock());
        self.watch.extend([seen, appearance, active]);
    }

    /// The user wants something else; it shows at once.
    fn tell(&self, cx: &mut Context<Self>, wish: impl FnOnce(&mut Model)) {
        self.model.update(cx, |model, cx| {
            wish(model);
            cx.notify();
        });
    }

    /// The inspector and the line left of it.
    fn beside(&self, cx: &App) -> Option<f32> {
        let model = self.model.read(cx);
        let is_shown = model.shows_inspector();
        is_shown.then(|| inspector::width(model) + 1.)
    }

    /// What graph and events get so that the list keeps its room.
    fn heights(&self, window: &Window, cx: &App) -> (f32, f32) {
        let settings = self.model.read(cx).settings();
        let within = |size: f32, range: &std::ops::RangeInclusive<f32>, most: f32| {
            let most = most.min(*range.end()).max(*range.start());
            size.clamp(*range.start(), most).round()
        };
        let room = f32::from(window.viewport_size().height) - bar::HEIGHT - STATUS - LEAST_LIST;
        let graph = if settings.shows_graph {
            // Alone it always has room: no window is that low.
            let most = if settings.shows_events {
                room - *events::HEIGHT.start() - 2.
            } else {
                *GRAPH.end()
            };
            within(settings.graph_height, &GRAPH, most)
        } else {
            0.
        };
        let events = within(settings.events_height, &events::HEIGHT, room - graph - 2.);
        (graph, events)
    }

    fn update_list(&mut self, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let place = |pid| model.lines.iter().position(|l| l.pid == pid);
        let selected = model.selected().and_then(place);
        let room = self.width - px(self.beside(cx).unwrap_or(0.));
        let is_new_room = std::mem::replace(&mut self.fitted, room) != room;
        self.table.update(cx, |t, cx| {
            let count = 0..t.delegate().columns_count(cx);
            let drawn = || count.map(|ix| t.col_width(ix)).collect();
            t.delegate_mut().drawn = cx.has_active_drag().then(drawn).flatten();
            if is_new_room {
                t.delegate_mut().fit(room, cx);
            } else {
                t.delegate_mut().sync(cx);
            }
            t.refresh(cx);
            if t.selected_row() != selected {
                match selected {
                    Some(row) => t.set_selected_row(row, cx),
                    None => t.clear_selection(cx),
                }
            }
            cx.notify();
        });
        let checks = Checks::of(self.model.read(cx));
        if self.checks.as_ref() != Some(&checks) {
            menus::show(&checks, cx);
            self.checks = Some(checks);
        }
        cx.notify();
    }

    fn table_changed(
        &mut self,
        table: Entity<TableState<List>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        let pid = |row: usize, cx: &App| Some(self.model.read(cx).lines.get(row)?.pid);
        match event {
            TableEvent::SelectRow(row) => {
                let pid = pid(*row, cx);
                self.note_selection(pid, cx);
            }
            TableEvent::ClearSelection => self.note_selection(None, cx),
            TableEvent::DoubleClickedRow(row) => {
                if let Some(pid) = pid(*row, cx) {
                    self.inspect(pid, cx);
                }
            }
            TableEvent::ColumnWidthsChanged(widths) => {
                table.update(cx, |t, cx| t.delegate_mut().resized(widths, cx));
            }
            _ => {}
        }
    }

    fn note_selection(&self, pid: Option<i32>, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            if model.selected() != pid {
                model.select(pid);
                cx.notify();
            }
        });
    }

    /// The selected row, if it can be seen.
    fn selected(&self, cx: &App) -> Option<(usize, Line)> {
        let row = self.table.read(cx).selected_row()?;
        Some((row, *self.model.read(cx).lines.get(row)?))
    }

    fn close_row(&mut self, cx: &mut Context<Self>) {
        let Some((row, line)) = self.selected(cx) else {
            return;
        };
        if line.is_open {
            self.tell(cx, |m| m.toggle(line.pid));
        } else if let Some(above) = self.model.read(cx).row_above(row) {
            self.table.update(cx, |t, cx| {
                t.set_selected_row(above, cx);
                if above < t.visible_range().rows().start {
                    t.scroll_to_row(above, cx);
                }
            });
        }
    }

    /// For what is clicked outside the list.
    fn select(&mut self, pid: i32, cx: &mut Context<Self>) {
        let row = self.model.update(cx, |model, cx| {
            let row = model.reveal(pid);
            if row.is_some() {
                model.select(Some(pid));
            }
            cx.notify();
            row
        });
        if let Some(row) = row {
            self.table.update(cx, |t, cx| {
                t.set_selected_row(row, cx);
                if !t.visible_range().rows().contains(&row) {
                    t.scroll_to_row(row, cx);
                }
            });
        }
    }

    /// Also shows everything that is known about it.
    fn inspect(&mut self, pid: i32, cx: &mut Context<Self>) {
        self.select(pid, cx);
        self.tell(cx, |model| model.show_inspector(true));
    }

    /// Starts a recording, or stops it.
    fn record(&mut self, cx: &mut Context<Self>) {
        if let Some(sampling) = &self.sampling {
            sampling.update(cx, |s, cx| s.toggle_recording(cx));
        }
    }

    fn open_all(&mut self, opens: bool, cx: &mut Context<Self>) {
        if let Some((_, line)) = self.selected(cx) {
            self.tell(cx, |m| m.open_all(line.pid, opens));
        }
    }

    /// To the row that `to` picks, given those on screen and the last one.
    fn scroll(&mut self, to: fn(&Range<usize>, usize) -> usize, cx: &mut Context<Self>) {
        let last = self.model.read(cx).lines.len().saturating_sub(1);
        self.table.update(cx, |t, cx| {
            let row = to(t.visible_range().rows(), last);
            t.scroll_to_row(row.min(last), cx);
        });
    }

    /// A bit further with every frame, and back at the end.
    pub fn keep_scrolling(&self, window: &mut Window) {
        fn step(table: WeakEntity<TableState<List>>, by: Pixels, window: &mut Window) {
            window.on_next_frame(move |window, cx| {
                let next = table.update(cx, |t, cx| {
                    let handle = t.vertical_scroll_handle.0.borrow().base_handle.clone();
                    let (offset, end) = (handle.offset(), -handle.max_offset().y);
                    let y = (offset.y + by).clamp(end, px(0.));
                    handle.set_offset(point(offset.x, y));
                    cx.notify();
                    if y == end || y == px(0.) { -by } else { by }
                });
                if let Ok(by) = next {
                    step(table, by, window);
                }
            });
        }
        step(self.table.downgrade(), px(-9.), window);
    }

    /// Until the first sample, or if there is none.
    fn waiting(&self, height: f32, cx: &App) -> Div {
        let error = self.model.read(cx).error.clone();
        let title = if error.is_some() {
            "Sampler failed"
        } else {
            "Sampling…"
        };
        let grey = cx.theme().muted_foreground;
        div()
            .flex_none()
            .h(px(height + 1.))
            .border_b_1()
            .border_color(cx.theme().border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .text_color(grey)
            .child(div().child(title).says_itself(title))
            .children(error.map(|e| div().child(e.clone()).says_itself(e)))
    }

    /// Graph and tiles, and the edge below them that makes them higher.
    fn band(&self, height: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = || StyleRefinement::default().size_full();
        let width = self.tiles.read(cx).width(cx);
        let beside = px(self.beside(cx).unwrap_or(0.));
        let room = window.viewport_size().width - beside - px(34.) - width;
        let fits = room >= px(LEAST_GRAPH);
        let graph = div()
            .relative()
            .h_full()
            .min_w_0()
            .child(cached(&self.graph, whole(), window))
            .child(self.moment.clone());
        let tiles = cached(&self.tiles, whole().w(width).flex_none(), window);
        let tiles = div().id("tiles").h_full().child(tiles);
        // Without room for both, the tiles scroll sideways.
        let (graph, tiles) = if fits {
            (graph.flex_1(), tiles.flex_none())
        } else {
            (
                graph.w(px(LEAST_GRAPH)).flex_none(),
                tiles.flex_1().min_w_0().overflow_x_scroll(),
            )
        };
        div()
            .relative()
            .flex_none()
            .h(px(height + 1.))
            .border_b_1()
            .border_color(cx.theme().border)
            .flex()
            .gap(px(10.))
            .px_3()
            .py(px(10.))
            .child(graph)
            .child(tiles)
            .child(self.edge(Edge::Graph, height, cx))
    }

    /// What the pointer can take hold of. Half of it lies over the part next
    /// to it, so it is drawn after both.
    fn edge(&self, edge: Edge, size: f32, cx: &mut Context<Self>) -> Deferred {
        let name = match edge {
            Edge::Graph => "graph-edge",
            Edge::Events => "events-edge",
            Edge::Inspector => "inspector-edge",
        };
        let strip = div()
            .id(name)
            .debug_selector(|| name.into())
            .absolute()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let from = event.position;
                    this.drag = Some(Drag { edge, from, size });
                    cx.notify();
                }),
            );
        let along = |strip: Stateful<Div>| strip.left_0().w_full().h(px(8.)).cursor_row_resize();
        deferred(match edge {
            Edge::Graph => along(strip).bottom(px(-4.)),
            Edge::Events => along(strip).top(px(-4.)),
            Edge::Inspector => {
                let strip = strip.top_0().h_full().left(px(-4.)).w(px(8.));
                strip.cursor_col_resize()
            }
        })
    }

    fn events(&self, height: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = StyleRefinement::default().size_full();
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(height + 1.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(cached(&self.events, whole, window))
            .child(self.edge(Edge::Events, height, cx))
    }

    fn side(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = StyleRefinement::default().size_full();
        div()
            .relative()
            .flex_none()
            .h_full()
            .w(px(width))
            .border_l_1()
            .border_color(cx.theme().border)
            .child(cached(&self.inspector, whole, window))
            .child(self.edge(Edge::Inspector, width - 1., cx))
    }

    /// Follows the pointer wherever it goes while it holds the edge.
    fn follow(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.drag.as_ref()?;
        let main = cx.entity();
        let listen = move |_, (), window: &mut Window, _: &mut App| {
            let this = main.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    this.update(cx, |this, cx| this.drag_edge(event, cx));
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    main.update(cx, |this, cx| this.let_go(cx));
                }
            });
        };
        Some(canvas(|_, _, _| (), listen).absolute().size_0())
    }

    fn drag_edge(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(Drag { edge, from, size }) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            return self.let_go(cx);
        }
        let by = event.position - from;
        let (by, range) = match edge {
            Edge::Graph => (by.y, GRAPH),
            Edge::Events => (-by.y, events::HEIGHT),
            Edge::Inspector => (-by.x, inspector::WIDTH),
        };
        let wanted = size + f32::from(by);
        let size = wanted.clamp(*range.start(), *range.end());
        // Pushed far beyond its least width it closes, as on macOS.
        let closes = edge == Edge::Inspector && wanted < range.start() / 2.;
        self.model.update(cx, |model, cx| {
            model.adjust(|s| match edge {
                Edge::Graph => s.graph_height = size,
                Edge::Events => s.events_height = size,
                Edge::Inspector => s.inspector_width = size,
            });
            if closes {
                model.show_inspector(false);
            }
            if edge == Edge::Inspector {
                // The columns change with it.
                cx.notify();
            }
        });
        if closes {
            self.let_go(cx);
        }
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.model.update(cx, |model, _| model.save());
            cx.notify();
        }
    }

    /// What the menus and keys ask for.
    /// The selected process and how it is, unless it has ended.
    fn chosen(&self, cx: &App) -> Option<(i32, State)> {
        let model = self.model.read(cx);
        Some((model.selected()?, model.offer()?.state))
    }

    fn set_paused(&mut self, pid: i32, pauses: bool, cx: &mut Context<Self>) {
        let done = |m: &mut Model| m.set_paused(pid, pauses, now_ms());
        self.act(done, cx);
    }

    fn set_background(&mut self, pid: i32, on: bool, cx: &mut Context<Self>) {
        let done = |m: &mut Model| m.set_background(pid, on, now_ms());
        self.act(done, cx);
    }

    /// Does it at once, or says why not.
    fn act(
        &mut self,
        act: impl FnOnce(&mut Model) -> Result<(), Question>,
        cx: &mut Context<Self>,
    ) {
        let done = self.model.update(cx, |model, cx| {
            cx.notify();
            act(model)
        });
        if let Err(why) = done {
            self.ask(why, |_, _| (), cx);
        }
    }

    /// Asks, then quits.
    fn end(&mut self, pid: i32, force: bool, cx: &mut Context<Self>) {
        match self.model.read(cx).ask_to_quit(pid, force) {
            Err(why) => self.ask(why, |_, _| (), cx),
            Ok((target, question)) => self.ask(
                question,
                move |this, cx| this.act(|m| m.quit(&target, force, now_ms()), cx),
                cx,
            ),
        }
    }

    /// Shows a dialog; `agreed` runs if the user does.
    fn ask(
        &self,
        question: Question,
        agreed: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let actions = self.model.read(cx).actions.clone();
        ask(actions, question, agreed, cx);
    }

    fn actions(&self, root: Div, cx: &mut Context<Self>) -> Div {
        macro_rules! on {
            ($root:expr, $($action:ident => $wish:expr),* $(,)?) => {
                $root$(.on_action(cx.listener(|this, _: &menus::$action, _, cx| {
                    this.tell(cx, $wish);
                })))*
            };
        }
        let root = on!(root,
            ToggleHighlights => |m| m.change(|s| s.highlights_changes = !s.highlights_changes),
            ToggleShades => |m| m.change(|s| s.shades_cells = !s.shades_cells),
            ToggleGraph => |m| m.change(|s| s.shows_graph = !s.shows_graph),
            ToggleHold => |m| m.hold_order(!m.holds_order()),
            ToggleInspector => |m| m.show_inspector(!m.shows_inspector()),
        );
        root.on_action(cx.listener(|this, preset: &ShowPreset, _, cx| {
            this.tell(cx, |m| m.change(|s| s.show_columns(preset.0)));
        }))
        .on_action(cx.listener(|this, column: &ToggleColumn, _, cx| {
            this.tell(cx, |m| m.change(|s| s.toggle_column(column.0)));
        }))
        .on_action(cx.listener(|this, tile: &menus::ToggleTile, _, cx| {
            this.tell(cx, |m| m.change(|s| s.toggle_tile(tile.0)));
        }))
        .on_action(cx.listener(|this, process: &SelectProcess, _, cx| {
            this.select(process.0, cx);
        }))
        .on_action(cx.listener(|this, process: &Inspect, _, cx| {
            this.inspect(process.0, cx);
        }))
        .on_action(cx.listener(|this, _: &menus::Find, window, cx| {
            this.search
                .update(cx, |search, cx| search.focus(window, cx));
        }))
        .on_action(cx.listener(|this, pin: &TogglePin, _, cx| {
            this.tell(cx, |m| m.toggle_pin(&pin.0));
        }))
        .on_action(cx.listener(|this, at: &ShowActions, window, cx| {
            let entries = menu::actions(this.model.read(cx), at.0);
            menu::native(entries).show(at.1, window, cx);
        }))
        .on_action(cx.listener(|this, to: &SetPaused, _, cx| this.set_paused(to.0, to.1, cx)))
        .on_action(cx.listener(|this, to: &SetBackground, _, cx| {
            this.set_background(to.0, to.1, cx);
        }))
        .on_action(cx.listener(|this, end: &End, _, cx| this.end(end.pid, end.force, cx)))
        .on_action(cx.listener(|this, _: &menus::TogglePaused, _, cx| {
            if let Some((pid, state)) = this.chosen(cx) {
                this.set_paused(pid, !state.is_paused, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &menus::ToggleBackground, _, cx| {
            if let Some((pid, state)) = this.chosen(cx) {
                this.set_background(pid, state.background == Background::Off, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &menus::ResumeAll, _, cx| {
            this.tell(cx, |m| m.resume_all(now_ms()));
        }))
        .on_action(cx.listener(|this, _: &menus::QuitProcess, _, cx| {
            if let Some((pid, _)) = this.chosen(cx) {
                this.end(pid, false, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &menus::ForceQuitProcess, _, cx| {
            if let Some((pid, _)) = this.chosen(cx) {
                this.end(pid, true, cx);
            }
        }))
        .on_action(|file: &Reveal, _, cx| cx.reveal_path(Path::new(&file.0)))
        .on_action(|text: &CopyText, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.0.clone()));
        })
        .on_action(cx.listener(|this, _: &menus::OpenRow, _, cx| {
            if let Some((_, line)) = this.selected(cx)
                && line.has_children
                && !line.is_open
            {
                this.tell(cx, |m| m.toggle(line.pid));
            }
        }))
        .on_action(cx.listener(|this, _: &menus::CloseRow, _, cx| this.close_row(cx)))
        .on_action(cx.listener(|this, _: &menus::OpenAll, _, cx| this.open_all(true, cx)))
        .on_action(cx.listener(|this, _: &menus::CloseAll, _, cx| this.open_all(false, cx)))
        .on_action(cx.listener(|this, _: &menus::ScrollToTop, _, cx| this.scroll(|_, _| 0, cx)))
        .on_action(cx.listener(|this, _: &menus::ScrollToEnd, _, cx| {
            this.scroll(|_, last| last, cx);
        }))
        .on_action(cx.listener(|this, _: &menus::ScrollUp, _, cx| {
            this.scroll(|seen, _| (seen.start + 1).saturating_sub(seen.len()), cx);
        }))
        .on_action(cx.listener(|this, _: &menus::ScrollDown, _, cx| {
            this.scroll(|seen, _| seen.end.saturating_sub(1), cx);
        }))
    }
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let settings = model.settings();
        let (shows_graph, shows_events) = (settings.shows_graph, settings.shows_events);
        let is_empty = model.snapshot.is_none();
        let (height, events) = self.heights(window, cx);
        let bar = self.bar(window, cx);
        let band = shows_graph.then(|| {
            if is_empty {
                self.waiting(height, cx)
            } else {
                self.band(height, window, cx)
            }
        });
        let rows = StyleRefinement::default().w_full().flex_1().min_h_0();
        let events = shows_events.then(|| self.events(events, window, cx));
        let side = self.beside(cx).map(|width| self.side(width, window, cx));
        let status = StyleRefinement::default()
            .w_full()
            .h(px(STATUS))
            .flex_none();
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(band)
            .child(cached(&self.rows, rows, window))
            .children(events)
            .child(cached(&self.status, status, window));
        self.actions(window_actions(div().track_focus(&self.focus)), cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .children(self.follow(cx))
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(main)
                    .children(side),
            )
    }
}
