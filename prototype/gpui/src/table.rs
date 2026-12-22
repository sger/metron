//! The process list on screen.

use gpui_kit::component::table::{Column as TableColumn, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme, SelectionKey};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use metron_sampler::ProcessStatus;

use crate::draw::{self, Ink, Line, even_digits, points};
use crate::format;
use crate::icons::{AppIcons, Look, icon};
use crate::list::{Column, Line as Row};
use crate::model::{LIST_S, Model};

/// From a cell's edge to its text.
const INSET: Pixels = px(7.);
/// What keeps a column apart from the next one.
const GAP: f32 = 6.;
/// Further apart, figures are hard to follow.
const MOST_STRETCH: f32 = 1.6;

pub struct List {
    pub model: Entity<Model>,
    /// What a wide window stretches: the usual widths, or the user's.
    base: Vec<f32>,
    stretch: f32,
    pub selected: Option<i32>,
    icons: AppIcons,
}

impl List {
    pub fn new(model: Entity<Model>) -> Self {
        Self {
            model,
            base: Column::ALL.map(Column::width).to_vec(),
            stretch: 1.,
            selected: None,
            icons: AppIcons::default(),
        }
    }

    /// Whether the columns change for a window this wide.
    pub fn fit(&mut self, room: Pixels) -> bool {
        let gaps = GAP * self.base.len() as f32;
        let stretch = (f32::from(room) - gaps) / self.base.iter().sum::<f32>();
        let stretch = stretch.clamp(1., MOST_STRETCH);
        std::mem::replace(&mut self.stretch, stretch) != stretch
    }

    /// The user dragged a column's edge.
    pub fn resized(&mut self, widths: &[Pixels]) {
        for (ix, width) in widths.iter().enumerate() {
            if *width != self.width(ix) {
                let gap = if ix == 0 { 0. } else { GAP };
                self.base[ix] = (f32::from(*width) - gap) / self.stretch;
            }
        }
    }

    fn width(&self, ix: usize) -> Pixels {
        let gap = if ix == 0 { 0. } else { GAP };
        // A hair more, or 1.6 times 240 is rounded down to 383.
        px((self.base[ix] * self.stretch + 0.01).floor() + gap)
    }

    fn title(&self, ix: usize, cx: &App) -> SharedString {
        let top_tier = || {
            let tiers = &self.model.read(cx).snapshot.as_ref()?.tiers;
            Some(format!("{} %", tiers.iter().min_by_key(|t| t.index)?.name))
        };
        match Column::ALL[ix] {
            Column::Name => "Name".into(),
            Column::Cpu => "CPU %".into(),
            Column::History => "CPU, 60 s".into(),
            Column::TopTier => top_tier().unwrap_or("Fast tier".into()).into(),
            Column::Gpu => "GPU %".into(),
            Column::Memory => "Memory".into(),
            Column::Network => "Network".into(),
            Column::Energy => "Energy".into(),
            Column::Average => "Average".into(),
        }
    }

    /// A click on a column's name: sort by it, or turn the order around.
    fn sort(&mut self, column: Column, cx: &mut App) {
        self.model.update(cx, |model, _| {
            let query = &mut model.query;
            query.ascending = if query.sort == column {
                !query.ascending
            } else {
                column == Column::Name
            };
            query.sort = column;
            model.arrange();
        });
    }

    fn toggle(&mut self, pid: i32, cx: &mut App) {
        self.model.update(cx, |model, _| {
            if !model.query.closed.remove(&pid) {
                model.query.closed.insert(pid);
            }
            model.arrange();
        });
    }

    fn name_cell(&mut self, line: Row, cx: &mut Context<TableState<Self>>) -> Div {
        let model = self.model.read(cx);
        let Some(row) = model.rows.get(&line.pid) else {
            return div();
        };
        let selected = self.selected == Some(line.pid);
        let grey = if selected {
            white().opacity(0.75)
        } else {
            cx.theme().muted_foreground
        };
        let is_dimmed = line.context || row.restricted || model.exited.contains(&line.pid);
        let is_paused = row.status == Some(ProcessStatus::Stopped) && !row.restricted;
        let paused = if cx.theme().is_dark() {
            Ink::Orange.of(cx)
        } else {
            rgb(0xb85900).into()
        };
        let detail = if is_paused {
            Some(("Paused".to_string(), paused))
        } else {
            row.script.clone().map(|script| (script, grey))
        };
        let hidden = model.arrangement.totals.get(&line.pid).map(|t| t.1);
        let look = self.icons.look(row.path.as_deref());
        let name = SharedString::from(row.name.clone());

        let arrow = line.has_children.then(|| {
            let side = if line.is_open { "down" } else { "right" };
            div()
                .id(("arrow", line.pid as u64))
                .absolute()
                .left(px(1. + 14. * f32::from(line.depth)))
                .top_0()
                .size(px(16.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(side, 11., grey))
                .on_click(cx.listener(move |table, _, _, cx| {
                    cx.stop_propagation();
                    table.delegate_mut().toggle(line.pid, cx);
                    cx.notify();
                }))
        });
        let picture = match look {
            Look::App(image) => img(image).size(px(16.)).into_any_element(),
            Look::Page => div()
                .size(px(14.))
                .child(icon("page", 14., white()).absolute())
                .child(icon("edge", 14., black().opacity(0.25)))
                .into_any_element(),
            Look::Program => program().into_any_element(),
        };
        let badge = hidden.map(|count| {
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
                .child(count.to_string())
        });
        div()
            .size_full()
            .relative()
            .flex()
            .items_center()
            .pl(px(17. + 14. * f32::from(line.depth)))
            .pr(INSET)
            .children(arrow)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .child(picture),
            )
            .children(
                line.pinned
                    .then(|| icon("pin", 10., Ink::Orange.of(cx)).ml(px(4.)).mr(px(-1.))),
            )
            .child(
                div()
                    .ml(px(6.))
                    .min_w_0()
                    .font_weight(draw::MEDIUM)
                    .truncate()
                    .when(is_dimmed, |d| d.text_color(grey))
                    .child(name),
            )
            .children(badge.map(|b| b.ml(px(7.))))
            .children(detail.map(|(text, color)| {
                div()
                    .ml(px(9.5))
                    .min_w_0()
                    .truncate()
                    .text_color(color)
                    .child(text)
            }))
    }
}

/// Any program that isn't an app.
fn program() -> Div {
    div()
        .size(px(14.))
        .rounded(px(3.2))
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x2e2e2e), 0.),
            linear_color_stop(rgb(0x111111), 1.),
        ))
        .pt(px(1.5))
        .pl(px(2.))
        .text_size(px(4.))
        .line_height(px(4.))
        .text_color(rgb(0x3fcf5a))
        .child("exec")
}

impl TableDelegate for List {
    fn columns_count(&self, _: &App) -> usize {
        Column::ALL.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.model.read(cx).arrangement.lines.len()
    }

    fn column(&self, ix: usize, cx: &App) -> TableColumn {
        TableColumn::new(format!("{:?}", Column::ALL[ix]), self.title(ix, cx))
            .width(self.width(ix))
            .p_0()
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (column, name) = (Column::ALL[ix], self.title(ix, cx));
        let model = self.model.read(cx);
        let total = model
            .snapshot
            .as_ref()
            .and_then(|s| column.total(s, model.arrangement.matched));
        let is_sorted = model.query.sort == column;
        let is_left = matches!(column, Column::Name | Column::History);
        let ink = cx.theme().foreground;
        let grey = cx.theme().muted_foreground;
        let side = if model.query.ascending { "up" } else { "down" };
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
                .when(!is_left, |d| d.flex_row_reverse())
        };
        div()
            .id(("head", ix))
            .size_full()
            .relative()
            .when(column != Column::History, |d| {
                d.on_click(cx.listener(move |table, _, _, cx| {
                    table.delegate_mut().sort(column, cx);
                    cx.notify();
                }))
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
        let Some(line) = model.arrangement.lines.get(ix) else {
            return row;
        };
        let tint = if model.exited.contains(&line.pid) {
            Ink::Red
        } else if model.is_new(line.pid) {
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
        let model = self.model.read(cx);
        let cell = div()
            .size_full()
            .flex()
            .items_center()
            .px(INSET)
            .text_size(px(12.))
            .line_height(px(16.));
        let Some(&line) = model.arrangement.lines.get(row_ix) else {
            return cell;
        };
        let is_selected = self.selected == Some(line.pid);
        let cell = cell.when(is_selected, |d| d.text_color(white()));
        match Column::ALL[ix] {
            Column::Name => cell.px_0().child(self.name_cell(line, cx)),
            Column::History => {
                let Some(track) = model.tracks.get(&line.pid) else {
                    return cell;
                };
                let values = || track.cpu.iter().map(|(at, v)| (*at, f64::from(*v)));
                let top = values().map(|v| v.1).fold(10.0, f64::max);
                let points = points(values(), model.now(), LIST_S * 1000, top);
                let color = if is_selected {
                    white()
                } else {
                    Ink::Accent.of(cx)
                };
                let line = Line {
                    width: 1.0,
                    ..Line::new(points, color)
                };
                cell.py(px(4.)).child(draw::lines(vec![line]).size_full())
            }
            column => {
                let closed = model.arrangement.totals.get(&line.pid).map(|t| &t.0);
                let Some(row) = closed.or(model.rows.get(&line.pid)) else {
                    return cell;
                };
                let text = column.text(row);
                let is_dimmed = line.context || row.restricted || model.exited.contains(&line.pid);
                let is_plain = !is_dimmed && !is_selected && !model.is_new(line.pid);
                let shade = if is_plain { column.shade(row) } else { 0 };
                let is_grey = (is_dimmed || format::is_nothing(&text)) && !is_selected;
                cell.justify_end()
                    .font_features(even_digits())
                    .when(shade > 0, |d| d.bg(draw::shade(shade, cx)))
                    .when(is_grey, |d| d.text_color(cx.theme().muted_foreground))
                    .child(text)
            }
        }
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn cell_label(&self, row_ix: usize, ix: usize, cx: &App) -> Option<SharedString> {
        let model = self.model.read(cx);
        let row = model.rows.get(&model.arrangement.lines.get(row_ix)?.pid)?;
        match Column::ALL[ix] {
            Column::Name => Some(row.name.clone().into()),
            Column::History => None,
            column => Some(column.text(row).into()),
        }
    }

    fn row_key(&self, ix: usize, cx: &App) -> Option<SelectionKey> {
        self.model
            .read(cx)
            .arrangement
            .lines
            .get(ix)
            .map(|l| (l.pid as u64).into())
    }
}
