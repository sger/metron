//! The process list on screen. The model says which rows there are; this
//! decides how wide the columns are and draws the cells.

use gpui_kit::component::table::{Column as TableColumn, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, SelectionKey};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_sampler::ProcessRow;
use metron_view::history::{ProcessHistory, cpu_top};
use metron_view::{Column, ColumnWidths, columns, format};

use crate::draw::{self, Ink, Line, even_digits, points};
use crate::icons::{AppIcons, icon};
use crate::model::{Line as Row, Model};
use crate::window::menu;
use crate::window::spoken::Press;
use crate::window::tip::{self, Tip};

/// Room for the totals above the columns' names.
pub const HEADER: f32 = 44.;
/// From a cell's edge to its text.
const INSET: Pixels = px(7.);
/// What keeps a column apart from the next one.
const GAP: f64 = 6.;
const WIDEST: Pixels = px(1000.);

pub struct List {
    model: Entity<Model>,
    /// From left to right.
    columns: Vec<Column>,
    widths: ColumnWidths,
    /// How wide the window is, and how much that stretches the columns.
    room: f64,
    stretch: f64,
    /// The widths on screen while the user drags an edge or a column. A new
    /// sample would put them back otherwise.
    pub drawn: Option<Vec<Pixels>>,
    icons: AppIcons,
}

/// Before the user changes it and a wide window stretches it.
fn usual_width(column: Column) -> f64 {
    match column {
        Column::Name => 240.,
        Column::User => 110.,
        Column::History => 90.,
        Column::CpuTime | Column::DiskIo | Column::Network => 88.,
        Column::Footprint | Column::Neural => 80.,
        // The title and the sort arrow.
        Column::CpuAvg | Column::Qos => 78.,
        Column::Energy | Column::TopTier => 72.,
        Column::Nice => 44.,
        _ => 64.,
    }
}

/// The first column starts at the window's edge.
fn gap(ix: usize) -> f64 {
    if ix == 0 { 0. } else { GAP }
}

impl List {
    pub fn new(model: Entity<Model>) -> Self {
        Self {
            model,
            columns: vec![],
            widths: ColumnWidths::new(Default::default(), Default::default()),
            room: 0.,
            stretch: 1.,
            drawn: None,
            icons: AppIcons::new(16),
        }
    }

    /// Takes over the columns the user wants.
    pub fn sync(&mut self, cx: &App) {
        let model = self.model.read(cx);
        let (columns, chosen) = (model.columns(), &model.settings().widths);
        if chosen != self.widths.chosen() || self.columns.is_empty() {
            let usual = Column::ALL.map(|c| (c, usual_width(c)));
            self.widths = ColumnWidths::new(usual.into(), chosen.clone());
        }
        // Not for another width alone: the column would jump when the user
        // lets go of its edge.
        if columns != self.columns {
            self.columns = columns;
            self.stretch = self.widths.stretch(&self.columns, GAP, self.room);
        }
    }

    /// Whether the columns change for a window this wide.
    pub fn fit(&mut self, room: Pixels, cx: &App) -> bool {
        self.sync(cx);
        self.room = f32::from(room).into();
        let stretch = self.widths.stretch(&self.columns, GAP, self.room);
        std::mem::replace(&mut self.stretch, stretch) != stretch
    }

    /// The user dragged a column's edge.
    pub fn resized(&mut self, widths: &[Pixels], cx: &mut App) {
        let mut chosen = self.widths.clone();
        for (ix, width) in widths.iter().enumerate().take(self.columns.len()) {
            if *width != self.width(ix) {
                let width = f64::from(f32::from(*width)) - gap(ix);
                chosen.choose(width, self.columns[ix], self.stretch);
            }
        }
        let chosen = chosen.chosen().clone();
        self.model.update(cx, |model, cx| {
            model.change(|s| s.widths = chosen);
            cx.notify();
        });
    }

    fn width(&self, ix: usize) -> Pixels {
        let width = self.widths.width(self.columns[ix], self.stretch);
        px((width + gap(ix)) as f32)
    }

    fn title(&self, column: Column, cx: &App) -> String {
        column.title(self.model.read(cx).top_tier())
    }

    fn row<'a>(&self, ix: usize, cx: &'a App) -> Option<(Row, &'a ProcessRow)> {
        let model = self.model.read(cx);
        let line = *model.lines.get(ix)?;
        Some((line, model.arrangement.shown(line.pid)?))
    }

    /// How wide a column has to be for its longest text.
    fn longest(&self, column: Column, window: &Window, cx: &App) -> f32 {
        let model = self.model.read(cx);
        let wide = |text: &str, size, weight| draw::text_width(text, size, weight, window, cx);
        let plain = |text: &str| wide(text, 12., FontWeight::NORMAL);
        let inset = 2. * f32::from(INSET);
        let cells = model.lines.iter().filter_map(|line| {
            let row = model.arrangement.shown(line.pid)?;
            if column != Column::Name {
                let is_exited = model.arrangement.is_exited(line.pid);
                return Some(plain(&text(column, row, is_exited)) + inset);
            }
            // What `name_cell` puts next to each other.
            let title = model.arrangement.title(line.pid);
            let is_pinned = model.arrangement.pinned().contains(&line.pid);
            let badge = title.badge.map_or(0., |b| {
                7. + (wide(&b, 10., FontWeight::NORMAL) + 10.).max(17.)
            });
            let detail = title.detail.map_or(0., |d| 9.5 + plain(&d));
            let before = 17. + 14. * f32::from(line.depth) + 16. + 6.;
            let pin = if is_pinned { 13. } else { 0. };
            let name = wide(&title.name, 12., draw::MEDIUM);
            Some(before + pin + name + badge + detail + f32::from(INSET))
        });
        let title = wide(&self.title(column, cx), 11., FontWeight::SEMIBOLD) + 12. + inset;
        let total = model.totals.get(&column);
        let total = total.map_or(0., |t| wide(&t.text, 13., draw::MEDIUM) + inset);
        cells.fold(title.max(total), f32::max)
    }

    fn name_cell(&mut self, line: Row, cx: &mut Context<TableState<Self>>) -> Div {
        let model = self.model.read(cx);
        let rows = &model.arrangement;
        let Some(row) = rows.row(line.pid) else {
            return div();
        };
        let title = rows.title(line.pid);
        let is_pinned = rows.pinned().contains(&line.pid);
        let is_dimmed = is_dimmed(model, line.pid, row);
        let picture = self.icons.picture(row.path.as_deref());
        let is_selected = model.selected() == Some(line.pid);
        let grey = if is_selected {
            white().opacity(0.75)
        } else {
            cx.theme().muted_foreground
        };
        let paused = if cx.theme().is_dark() {
            Ink::Orange.of(cx)
        } else {
            // Orange that can still be read as text on white.
            rgb(0xb85900).into()
        };
        let detail_ink = if title.is_paused { paused } else { grey };

        let arrow = line.has_children.then(|| {
            let (side, verb) = if line.is_open {
                ("down", "Close")
            } else {
                ("right", "Open")
            };
            div()
                .id(("arrow", line.pid as u32 as u64))
                .debug_selector(|| format!("arrow {}", line.pid))
                .role(Role::Button)
                .aria_label(format!("{verb} {}", title.name))
                .absolute()
                .left(px(1. + 14. * f32::from(line.depth)))
                .top_0()
                .size(px(16.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(side, 11., grey))
                .on_press(cx.listener(move |table, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    let model = table.delegate().model.clone();
                    let is_all = event.modifiers().alt;
                    model.update(cx, |model, cx| {
                        if is_all {
                            model.open_all(line.pid, !line.is_open);
                        } else {
                            model.toggle(line.pid);
                        }
                        cx.notify();
                    });
                }))
        });
        let badge = title.badge.map(|badge| {
            div()
                .flex_none()
                .h(px(14.))
                .min_w(px(17.))
                .px(px(5.))
                .rounded_full()
                .bg(cx.theme().foreground.opacity(0.1))
                .text_size(px(10.))
                .line_height(px(14.))
                .text_color(grey)
                .child(badge)
        });
        div()
            .debug_selector(|| format!("name {}", line.pid))
            .size_full()
            .relative()
            .flex()
            .items_center()
            .pl(px(17. + 14. * f32::from(line.depth)))
            .pr(INSET)
            .children(arrow)
            .child(match picture {
                Some(picture) => img(picture).flex_none().size(px(16.)).into_any_element(),
                None => program().into_any_element(),
            })
            .children(
                is_pinned.then(|| icon("pin", 10., Ink::Orange.of(cx)).ml(px(4.)).mr(px(-1.))),
            )
            .child(
                div()
                    .ml(px(6.))
                    .min_w_0()
                    .font_weight(draw::MEDIUM)
                    .truncate()
                    .when(is_dimmed && !is_selected, |d| d.text_color(grey))
                    .child(title.name),
            )
            .children(badge.map(|b| b.ml(px(7.))))
            .children(title.detail.map(|text| {
                div()
                    .ml(px(9.5))
                    .min_w_0()
                    .truncate()
                    .text_color(detail_ink)
                    .child(text)
            }))
    }

    /// The process's CPU over the last minute as a line.
    fn history_cell(&self, cell: Div, pid: i32, cx: &App) -> Div {
        let model = self.model.read(cx);
        let trace = model.process_history.points(&model.keys(pid));
        let Some(end) = trace.last().map(|p| p.time_ms) else {
            return cell;
        };
        let values = trace.iter().map(|p| (p.time_ms, p.cpu_pct));
        let color = if model.selected() == Some(pid) {
            white()
        } else {
            Ink::Accent.of(cx)
        };
        let line = Line {
            width: 1.0,
            ..Line::new(
                points(values, end, ProcessHistory::SPAN_MS, cpu_top(&trace)),
                color,
            )
        };
        cell.py(px(4.)).child(draw::lines(vec![line]).size_full())
    }
}

/// Rows without figures of their own, and those of ended processes.
fn is_dimmed(model: &Model, pid: i32, row: &ProcessRow) -> bool {
    row.restricted || model.arrangement.is_exited(pid) || model.arrangement.is_context(pid)
}

fn text(column: Column, row: &ProcessRow, is_exited: bool) -> String {
    match column {
        Column::Status if is_exited => "Exited".into(),
        // An app has no pid, and no single value for these.
        Column::Pid | Column::Qos | Column::Nice | Column::Demoted if row.pid < 0 => String::new(),
        _ => format::cell(column, row),
    }
}

/// Any program, where the system has no picture of it.
fn program() -> Div {
    div()
        .flex_none()
        .size(px(14.))
        .m(px(1.))
        .rounded(px(3.2))
        .bg(rgb(0x1e1e1e))
}

impl TableDelegate for List {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.model.read(cx).lines.len()
    }

    fn column(&self, ix: usize, cx: &App) -> TableColumn {
        let column = self.columns[ix];
        let drawn = self.drawn.as_ref().and_then(|widths| widths.get(ix));
        // Stretched like the column, or it would grow when let go.
        let least = (ColumnWidths::minimum(column) * self.stretch).floor() + gap(ix);
        TableColumn::new(format!("{column:?}"), self.title(column, cx))
            .width(drawn.copied().unwrap_or_else(|| self.width(ix)))
            .min_width(px(least as f32))
            .max_width(WIDEST)
            .p_0()
    }

    fn move_column(
        &mut self,
        from: usize,
        to: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
        self.model.update(cx, |model, cx| {
            model.change(|s| s.arrange_columns(&self.columns));
            cx.notify();
        });
    }

    /// After a double click on a column's edge.
    fn fit_column(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        let column = self.columns[ix];
        if column == Column::History {
            return Some(px((usual_width(column) + gap(ix)) as f32));
        }
        Some(px(self.longest(column, window, cx)).ceil())
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.columns[ix];
        let name = self.title(column, cx);
        let model = self.model.read(cx);
        let total = model.totals.get(&column).map(|t| t.text.clone());
        let help = column.help(model.top_tier());
        let is_sorted = model.settings().sort == column;
        let spoken = is_sorted.then_some(if model.settings().ascending {
            "sorted, lowest first"
        } else {
            "sorted, highest first"
        });
        let spoken: Vec<&str> = total.as_deref().into_iter().chain(spoken).collect();
        let ink = cx.theme().foreground;
        let grey = cx.theme().muted_foreground;
        let side = if model.settings().ascending {
            "up"
        } else {
            "down"
        };
        let arrow = is_sorted.then(|| {
            div()
                .w(px(12.))
                .flex()
                .justify_center()
                .child(icon(side, 8., grey))
        });
        let line = |top: f32| {
            div()
                .absolute()
                .top(px(top))
                .left(INSET)
                // The table keeps 8 points for an arrow of its own.
                .right(INSET - px(8.))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .overflow_hidden()
                .when(column.is_numeric(), |d| d.flex_row_reverse())
        };
        div()
            .id(("head", ix))
            .debug_selector(|| format!("{column:?}"))
            // Around it is the table's own, which has the name alone.
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_value(spoken.join(", "))
            .size_full()
            .relative()
            .on_press(cx.listener(move |table, _, _, cx| {
                cx.stop_propagation();
                table.delegate().model.clone().update(cx, |model, cx| {
                    model.sort(column);
                    cx.notify();
                });
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|table, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let menu = menu::columns(table.delegate().model.read(cx));
                    menu.show(event.position, window, cx);
                }),
            )
            .when_some(help, |d, help| {
                d.aria_description(help.clone())
                    .tip(move |_| Some(help.clone()))
            })
            .child(
                line(6.)
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .font_features(even_digits())
                    .font_weight(draw::MEDIUM)
                    .text_color(ink)
                    .children(total),
            )
            .child(
                line(23.)
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(if is_sorted { ink } else { grey })
                    .when(is_sorted, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(name)
                    .children(arrow),
            )
    }

    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let model = self.model.read(cx);
        let row = div().id(("row", ix)).relative().border_b_0();
        let Some(line) = model.lines.get(ix) else {
            return row;
        };
        let pid = line.pid;
        let row = row
            .on_a11y_action(AccessibleAction::Click, {
                let table = cx.entity();
                move |_, _, cx| table.update(cx, |table, cx| table.set_selected_row(ix, cx))
            })
            .aria_level(usize::from(line.depth) + 1)
            .when(line.has_children, |d| d.aria_expanded(line.is_open));
        let row = row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                table.set_right_clicked_row(Some(ix), cx);
                if let Some(entries) = menu::row(table.delegate().model.read(cx), pid) {
                    menu::native(entries).show(event.position, window, cx);
                }
            }),
        );
        let highlights = model.settings().highlights_changes;
        let tint = if highlights && model.arrangement.is_exited(line.pid) {
            Ink::Red
        } else if model.is_fresh(line.pid) {
            Ink::Green
        } else {
            return row;
        };
        // Not the row's own colour: the table replaces that under the pointer.
        let tint = tint.of(cx).opacity(0.22);
        row.child(div().absolute().inset_0().bg(tint))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let cell = div()
            .size_full()
            .flex()
            .items_center()
            .px(INSET)
            .text_size(px(12.))
            .line_height(px(16.));
        let Some((line, row)) = self.row(row_ix, cx) else {
            return cell.into_any_element();
        };
        let is_selected = self.model.read(cx).selected() == Some(line.pid);
        let cell = cell.when(is_selected, |d| d.text_color(white()));
        let column = self.columns[ix];
        let model = self.model.read(cx);
        let is_dimmed = is_dimmed(model, line.pid, row);
        let text = match column {
            Column::Name | Column::History => String::new(),
            _ => text(column, row, model.arrangement.is_exited(line.pid)),
        };
        let has_tip = tip::has_text(model, column, row, &text);
        let with_tip = |cell: Div, model: &Entity<Model>| {
            if !has_tip {
                return cell.into_any_element();
            }
            let model = model.clone();
            let tip = move |cx: &App| tip::text(model.read(cx), column, line.pid);
            let id = ("tip", line.pid as u32 as u64);
            cell.id(id).tip(tip).into_any_element()
        };
        match column {
            Column::Name => {
                let cell = cell.px_0().child(self.name_cell(line, cx));
                return with_tip(cell, &self.model);
            }
            Column::History => {
                return with_tip(self.history_cell(cell, line.pid, cx), &self.model);
            }
            _ => {}
        }
        // Dimmed text on a shade is hard to read, and a green row is about
        // being new.
        let is_plain = !is_dimmed && !is_selected && !model.is_fresh(line.pid);
        let shade = if is_plain && model.settings().shades_cells {
            columns::shade(column, row)
        } else {
            0
        };
        let is_grey = is_dimmed || (column.is_numeric() && format::is_nothing(&text));
        let cell = cell
            .font_features(even_digits())
            .when(column.is_numeric(), |d| d.justify_end())
            .when(shade > 0, |d| d.bg(draw::shade(shade, cx)))
            .when(is_grey && !is_selected, |d| {
                d.text_color(cx.theme().muted_foreground)
            })
            .child(div().min_w_0().truncate().child(text));
        with_tip(cell, &self.model)
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn cell_label(&self, row_ix: usize, ix: usize, cx: &App) -> Option<SharedString> {
        let (line, row) = self.row(row_ix, cx)?;
        let model = self.model.read(cx);
        let rows = &model.arrangement;
        let column = self.columns[ix];
        let text = match column {
            Column::Name => {
                let mut name = rows.title(line.pid).spoken;
                if rows.is_exited(line.pid) {
                    name += ", ended";
                }
                if rows.pinned().contains(&line.pid) {
                    name += ", pinned";
                }
                // macOS isn't told what the row says about this.
                if line.has_children {
                    name += if line.is_open { ", open" } else { ", closed" };
                }
                if line.depth > 0 {
                    name += &format!(", level {}", line.depth + 1);
                }
                return Some(name.into());
            }
            Column::History => tip::text(model, column, line.pid)?,
            _ => text(column, row, rows.is_exited(line.pid)),
        };
        let text = if text == format::MISSING {
            "unknown"
        } else {
            &text
        };
        (!text.is_empty()).then(|| format!("{} {text}", self.title(column, cx)).into())
    }

    fn row_key(&self, ix: usize, cx: &App) -> Option<SelectionKey> {
        let line = self.model.read(cx).lines.get(ix)?;
        Some((line.pid as u32 as u64).into())
    }
}
