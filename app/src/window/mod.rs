//! The main window: title bar, graph and tiles, the process list, and the
//! figures along the bottom. Each part is drawn again only when it changes.

mod bar;
mod graph;
mod list;
mod menu;
mod place;
mod status;
#[cfg(test)]
mod tests;
mod tiles;
mod tip;

use std::ops::Range;
use std::path::Path;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::{DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, Size as Scale, Theme};
use gpui_kit::*;

use crate::look;
use crate::menus::{self, Checks};
use crate::model::{Line, Model};
use crate::sampling::Sampling;
use graph::Graph;
use list::List;
use menu::{CopyText, Reveal, ShowPreset, ToggleColumn, TogglePin};
use status::Status;
use tiles::Tiles;

pub use place::{options, place};

/// How high graph and tiles can be.
const GRAPH: std::ops::RangeInclusive<f32> = 150.0..=320.0;
/// The least room the graph gets while the tiles still fit.
const LEAST_GRAPH: f32 = 300.;

pub struct Main {
    model: Entity<Model>,
    table: Entity<TableState<List>>,
    graph: Entity<Graph>,
    tiles: Entity<Tiles>,
    status: Entity<Status>,
    search: Entity<InputState>,
    /// Has the keys when nothing else does: menus only reach what is focused.
    focus: FocusHandle,
    /// Where the pointer took the edge below the graph, and its height then.
    drag: Option<(Pixels, f32)>,
    /// What the menu bar says.
    checks: Option<Checks>,
    watch: Vec<Subscription>,
}

impl Main {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut list = List::new(model.clone());
        list.fit(window.viewport_size().width, cx);
        let table = cx.new(|cx| {
            TableState::new(list, window, cx)
                .col_movable(true)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name, app or cpu:>50"));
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
                let room = window.viewport_size().width;
                this.table.update(cx, |t, cx| {
                    if t.delegate_mut().fit(room, cx) {
                        t.refresh(cx);
                    }
                });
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
            graph: cx.new(|cx| Graph::new(model.clone(), cx)),
            tiles: cx.new(|cx| Tiles::new(model.clone(), cx)),
            status: cx.new(|cx| Status::new(model.clone(), cx)),
            model,
            table,
            search,
            focus: cx.focus_handle(),
            drag: None,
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
        let seen = cx.observe_window_visibility(window, move |_, visibility, _, cx| {
            sampling.update(cx, |s, cx| s.seen(visibility.is_visible(), cx));
        });
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
            look::apply(cx);
        });
        self.watch.extend([seen, appearance]);
    }

    /// The user wants something else; it shows at once.
    fn tell(&self, cx: &mut Context<Self>, wish: impl FnOnce(&mut Model)) {
        self.model.update(cx, |model, cx| {
            wish(model);
            cx.notify();
        });
    }

    fn update_list(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let count = 0..t.delegate().columns_count(cx);
            let drawn = || count.map(|ix| t.col_width(ix)).collect();
            t.delegate_mut().drawn = cx.has_active_drag().then(drawn).flatten();
            t.delegate_mut().sync(cx);
            t.refresh(cx);
            // The table forgets a row that is gone without saying so.
            if t.selected_row().is_none() {
                t.delegate_mut().selected = None;
            }
            cx.notify();
        });
        let checks = Checks::of(self.model.read(cx));
        if self.checks.replace(checks) != Some(checks) {
            menus::show(checks, cx);
        }
        cx.notify();
    }

    fn table_changed(
        &mut self,
        table: Entity<TableState<List>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        let select = |row: Option<usize>, cx: &mut Context<Self>| {
            let line = row.and_then(|row| self.model.read(cx).lines.get(row).copied());
            table.update(cx, |t, _| t.delegate_mut().selected = line.map(|l| l.pid));
        };
        match event {
            TableEvent::SelectRow(row) => select(Some(*row), cx),
            TableEvent::ClearSelection => select(None, cx),
            TableEvent::ColumnWidthsChanged(widths) => {
                table.update(cx, |t, cx| t.delegate_mut().resized(widths, cx));
            }
            _ => {}
        }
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

    /// Graph and tiles, and the edge below them that makes them higher.
    fn band(&self, height: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = || StyleRefinement::default().size_full();
        let width = self.tiles.read(cx).width(cx);
        let room = window.viewport_size().width - px(34.) - width;
        let fits = room >= px(LEAST_GRAPH);
        let graph = div()
            .h_full()
            .min_w_0()
            .child(self.graph.clone().cached(whole()));
        let tiles = self.tiles.clone().cached(whole().w(width).flex_none());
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
        let edge = div()
            .id("graph-edge")
            .debug_selector(|| "graph-edge".into())
            .absolute()
            .bottom(px(-4.))
            .left_0()
            .w_full()
            .h(px(8.))
            .cursor_row_resize()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.drag = Some((event.position.y, height));
                    cx.notify();
                }),
            );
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
            // Half of it lies over the list, which is drawn later.
            .child(deferred(edge))
    }

    /// Follows the pointer wherever it goes while it holds the edge.
    fn follow(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.drag?;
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
        let Some((from, height)) = self.drag else {
            return;
        };
        if event.pressed_button == Some(MouseButton::Left) {
            let height = height + f32::from(event.position.y - from);
            let height = height.clamp(*GRAPH.start(), *GRAPH.end());
            self.model
                .update(cx, |m, _| m.adjust(|s| s.graph_height = height));
            cx.notify();
        } else {
            self.let_go(cx);
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.model.update(cx, |model, _| model.save());
            cx.notify();
        }
    }

    /// What the menus and keys ask for.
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
        );
        root.on_action(cx.listener(|this, preset: &ShowPreset, _, cx| {
            this.tell(cx, |m| m.change(|s| s.show_columns(preset.0)));
        }))
        .on_action(cx.listener(|this, column: &ToggleColumn, _, cx| {
            this.tell(cx, |m| m.change(|s| s.toggle_column(column.0)));
        }))
        .on_action(cx.listener(|this, _: &menus::Find, window, cx| {
            this.search
                .update(cx, |search, cx| search.focus(window, cx));
        }))
        .on_action(cx.listener(|this, pin: &TogglePin, _, cx| {
            this.tell(cx, |m| m.toggle_pin(&pin.0));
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
        .on_action(|_: &menus::CloseWindow, window, _| window.remove_window())
        .on_action(|_: &menus::Minimize, window, _| window.minimize_window())
        .on_action(|_: &menus::Zoom, window, _| window.zoom_window())
        .on_action(|_: &menus::FullScreen, window, _| window.toggle_fullscreen())
    }
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model.read(cx);
        let settings = model.settings();
        let height = settings
            .graph_height
            .clamp(*GRAPH.start(), *GRAPH.end())
            .round();
        let shows_graph = settings.shows_graph;
        let error = model.error.clone();
        let table = DataTable::new(&self.table)
            .with_size(Scale::Size(px(24.)))
            .header_row_height(px(list::HEADER))
            .bordered(false)
            .accessibility_label("Processes");
        let bar = self.bar(window, cx);
        let band = shows_graph.then(|| self.band(height, window, cx));
        let list = div()
            .id("list")
            .flex_1()
            .min_h_0()
            // Rows and headers keep their clicks, so this one was below them.
            .on_click(cx.listener(|this, _, _, cx| {
                this.table.update(cx, |t, cx| t.clear_selection(cx));
            }))
            // The frame around a row is only for its menu. While that is
            // open, the pointer isn't heard here.
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.table.read(cx).right_clicked_row().is_some() {
                    this.table
                        .update(cx, |t, cx| t.set_right_clicked_row(None, cx));
                }
            }))
            // Space holds the order, as long as nothing is being typed.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                if key.key == "space" && !key.modifiers.modified() && !event.is_held {
                    this.tell(cx, |m| m.hold_order(!m.holds_order()));
                    cx.stop_propagation();
                }
            }))
            .child(table);
        let status = StyleRefinement::default().w_full().h(px(26.)).flex_none();
        self.actions(div().track_focus(&self.focus), cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .children(self.follow(cx))
            .child(bar)
            .children(error)
            .children(band)
            .child(list)
            .child(self.status.clone().cached(status))
    }
}
