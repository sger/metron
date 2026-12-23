//! Totals per process name as a table: for Insights, and for the Timeline.
//! `metron_view::totals` says what stands in it; this draws it, as macOS
//! draws a list with rounded stripes.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::table::{
    Column as TableColumn, DataTable, TableDelegate, TableEvent, TableState,
};
use gpui_kit::component::{ActiveTheme, FocusableExt, SelectionKey, Sizable, Size as Scale};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::InsightRow;
use metron_model::history::Figure;
use metron_view::drawn::DrawnNames;
use metron_view::{Clock, TotalsColumn, TotalsOrder, totals};

use super::menu;
use super::spoken::Press;
use super::tip::Tip;
use crate::draw::{self, even_digits};
use crate::history::Subject;
use crate::icons::icon;
use crate::{look, menus};

const ROW: f32 = 24.;
/// The titles, and the room between them and the first row.
const HEADER: f32 = 33.;
/// The line below the titles.
const RULE: f32 = 27.;
/// Left and right of the rows.
const BESIDE: f32 = 10.;
/// Right of the last column.
const TRAILING: f32 = 11.;
const LEAST_NAME: f32 = 140.;
/// The table keeps this much of a title for an arrow of its own.
const KEPT: f32 = 8.;

/// Before the user changes it, in a small window. What is left in a wider one
/// goes to all of them alike.
fn usual_width(column: TotalsColumn, shows_day: bool) -> f32 {
    match column {
        TotalsColumn::Name => 192.,
        TotalsColumn::LastSpike if shows_day => 135.,
        TotalsColumn::CpuTime | TotalsColumn::PeakCpu => 100.,
        TotalsColumn::LastSpike => 105.,
        TotalsColumn::GpuTime => 95.,
        TotalsColumn::Network => 87.,
        TotalsColumn::Memory | TotalsColumn::Disk => 82.,
        TotalsColumn::Spikes | TotalsColumn::Starts => 70.,
        TotalsColumn::Exits => 62.,
    }
}

fn least_width(column: TotalsColumn) -> f32 {
    match column {
        TotalsColumn::Name => LEAST_NAME,
        // As wide as its title.
        TotalsColumn::Spikes | TotalsColumn::Starts | TotalsColumn::Exits => 60.,
        _ => 80.,
    }
}

struct List {
    columns: Vec<TotalsColumn>,
    widths: Vec<f32>,
    /// The user dragged an edge: the widths stay as they are.
    is_chosen: bool,
    rows: Arc<[InsightRow]>,
    /// What is shown of them: the row's place, and its name as its key.
    shown: Vec<(usize, SharedString)>,
    search: String,
    order: TotalsOrder,
    clock: Clock,
    /// Over more than a day: each time says its day.
    shows_day: bool,
    selected: HashSet<SharedString>,
    /// The names can be drawn, instead of the rows selected.
    drawing: Option<Drawing>,
}

/// What a click on this name does.
type Toggle = Rc<dyn Fn(&str, &mut App)>;

/// Which names the graphs above draw, and what a click on one does.
#[derive(Clone)]
pub struct Drawing {
    pub drawn: DrawnNames,
    pub toggle: Toggle,
}

impl Drawing {
    /// A name with a circle in its line's colour, or an empty one.
    pub fn name(&self, name: &str, cx: &App) -> Stateful<Div> {
        let slot = self.drawn.slot(name);
        let circle = div().flex_none().size(px(8.)).rounded_full();
        let circle = match slot {
            Some(slot) => circle.bg(draw::line_ink(slot, cx)),
            None => {
                let grey = cx.theme().muted_foreground.opacity(0.5);
                circle.border_1().border_color(grey)
            }
        };
        let (toggle, of) = (Rc::clone(&self.toggle), name.to_owned());
        let help = match slot {
            None => format!("Draw “{name}” in the graph"),
            Some(_) => format!("Take “{name}” out of the graph"),
        };
        let selector = of.clone();
        div()
            .id("draw")
            .debug_selector(move || format!("draw {selector}"))
            .size_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(circle)
            .child(div().min_w_0().truncate().child(of.clone()))
            .role(Role::Button)
            .aria_label(name.to_owned())
            .aria_toggled(slot.is_some().into())
            .on_press(move |_, _, cx| toggle(&of, cx))
            .tip(move |_| Some(help.clone()))
    }
}

impl List {
    fn arrange(&mut self) {
        let found = totals::arrange(&self.rows, &self.search, self.order);
        let name = |ix: usize| SharedString::from(self.rows[ix].name.clone());
        self.shown = found.into_iter().map(|ix| (ix, name(ix))).collect();
    }

    fn row(&self, ix: usize) -> Option<&InsightRow> {
        self.rows.get(self.shown.get(ix)?.0)
    }

    fn is_selected(&self, ix: usize) -> bool {
        self.shown
            .get(ix)
            .is_some_and(|(_, name)| self.selected.contains(name))
    }

    /// Gives the names what the other columns leave of this room. Whether
    /// that changes anything.
    fn fit(&mut self, room: f32) -> bool {
        if self.is_chosen {
            return false;
        }
        let usual = self.columns.iter();
        let usual: Vec<f32> = usual.map(|c| usual_width(*c, self.shows_day)).collect();
        let left = room - TRAILING - usual.iter().sum::<f32>();
        let share = left.max(0.) / usual.len() as f32;
        let mut widths: Vec<f32> = usual.iter().map(|w| w + share).collect();
        widths[0] = (widths[0] + left.min(0.)).max(LEAST_NAME);
        std::mem::replace(&mut self.widths, widths) != self.widths
    }

    /// Those a menu on this row is about: all that are selected if it is one
    /// of them.
    fn meant(&self, ix: usize) -> Vec<String> {
        let is_one = self.is_selected(ix);
        let all = self.shown.iter().enumerate();
        all.filter(|(i, _)| *i == ix || is_one && self.is_selected(*i))
            .map(|(_, (_, name))| name.to_string())
            .collect()
    }
}

impl TableDelegate for List {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn column(&self, ix: usize, _: &App) -> TableColumn {
        let column = self.columns[ix];
        TableColumn::new(column.title(), column.title())
            .width(px(self.widths[ix]))
            .min_width(px(least_width(column)))
            .max_width(px(1000.))
            .p_0()
    }

    /// After a double click on a column's edge.
    fn fit_column(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        let column = self.columns[ix];
        let wide = |text: &str, size, weight| draw::text_width(text, size, weight, window, cx);
        // The title and its arrow.
        let title = wide(column.title(), 11., FontWeight::SEMIBOLD) + 11. + 22.;
        let cells = self.shown.iter().map(|(row, _)| {
            let text = column.cell(&self.rows[*row], &self.clock, self.shows_day);
            wide(&text, 13., FontWeight::NORMAL) + 18.
        });
        Some(px(cells.fold(title, f32::max)).ceil())
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.columns[ix];
        let is_sorted = self.order.column == column;
        let (side, spoken) = if self.order.ascending {
            ("up", "sorted, lowest first")
        } else {
            ("down", "sorted, highest first")
        };
        let grey = cx.theme().muted_foreground;
        let edge = div()
            .absolute()
            .right(px(-KEPT))
            .top(px(6.))
            .w(px(1.))
            .h(px(16.))
            .bg(look::chart_rule(cx));
        div()
            .id(("title", ix))
            .debug_selector(|| format!("total {}", column.title()))
            .role(Role::Button)
            .aria_label(column.title())
            .when(is_sorted, |d| d.aria_value(spoken))
            .on_press(cx.listener(move |table, _, _, cx| {
                cx.stop_propagation();
                let list = table.delegate_mut();
                list.order = list.order.clicked(column);
                list.arrange();
                table.refresh(cx);
                cx.notify();
            }))
            .size_full()
            .relative()
            .child(
                div()
                    .absolute()
                    .top(px(7.))
                    .left(px(if ix == 0 { 8. } else { 11. }))
                    .right(px(19. - KEPT))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(cx.theme().foreground)
                    .font_weight(if is_sorted {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .truncate()
                    .child(column.title()),
            )
            .children(is_sorted.then(|| {
                let arrow = div().absolute().top(px(9.5)).right(px(6.5 - KEPT));
                arrow.child(icon(side, 9., grey))
            }))
            .child(edge)
    }

    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row = div()
            .id(("row", ix))
            .debug_selector(|| format!("total row {ix}"))
            .relative()
            .border_b_0()
            .rounded(px(6.));
        let row = row.when(self.drawing.is_none(), |d| {
            let table = cx.entity();
            d.on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                table.update(cx, |table, cx| table.set_selected_rows([ix], cx));
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    table.set_right_clicked_row(Some(ix), cx);
                    let names = table.delegate().meant(ix);
                    let entries = vec![menu::in_timeline(Subject::Processes(names))];
                    menu::native(entries).show(event.position, window, cx);
                }),
            )
        });
        // Not the row's own colour: the table replaces that under the
        // pointer.
        let is_striped = ix % 2 == 1 && !self.is_selected(ix);
        row.when(is_striped, |d| d.child(stripe(cx).absolute().inset_0()))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.columns[ix];
        let cell = div()
            .size_full()
            .flex()
            .items_center()
            .pl(px(if ix == 0 { 6. } else { 9. }))
            .pr(px(if column == TotalsColumn::Exits {
                5.5
            } else {
                9.
            }))
            .text_size(px(13.))
            .line_height(px(16.));
        let Some(row) = self.row(row_ix) else {
            return cell.into_any_element();
        };
        if let (TotalsColumn::Name, Some(drawing)) = (column, &self.drawing) {
            return cell.child(drawing.name(&row.name, cx)).into_any_element();
        }
        let text = column.cell(row, &self.clock, self.shows_day);
        let has_tip = column.tooltip(row, &self.clock, self.shows_day).is_some();
        let cell = cell
            .font_features(even_digits())
            .when(column.is_numeric(), |d| d.justify_end())
            .when(self.is_selected(row_ix), |d| d.text_color(white()))
            .child(div().min_w_0().truncate().child(text));
        if !has_tip {
            return cell.into_any_element();
        }
        let (row, clock, shows_day) = (row.clone(), self.clock.clone(), self.shows_day);
        cell.id("tip")
            .tip(move |_| column.tooltip(&row, &clock, shows_day))
            .into_any_element()
    }

    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn cell_label(&self, row_ix: usize, ix: usize, _: &App) -> Option<SharedString> {
        let column = self.columns[ix];
        let text = column.cell(self.row(row_ix)?, &self.clock, self.shows_day);
        if column == TotalsColumn::Name {
            return Some(text.into());
        }
        (!text.is_empty()).then(|| format!("{} {text}", column.title()).into())
    }

    fn row_key(&self, ix: usize, _: &App) -> Option<SelectionKey> {
        Some(self.shown.get(ix)?.1.clone().into())
    }
}

fn stripe(cx: &App) -> Div {
    div().rounded(px(6.)).bg(look::stripe(cx))
}

pub struct Totals {
    table: Entity<TableState<List>>,
    _watch: [Subscription; 2],
}

impl Totals {
    /// `width` is how wide it will be; see [`Self::fit`].
    pub fn new(
        columns: Vec<TotalsColumn>,
        drawing: Option<Drawing>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_selectable = drawing.is_none();
        let mut list = List {
            widths: columns.iter().map(|c| usual_width(*c, false)).collect(),
            columns,
            is_chosen: false,
            rows: Arc::new([]),
            shown: vec![],
            search: String::new(),
            order: TotalsOrder::default(),
            clock: Clock::default(),
            shows_day: false,
            selected: HashSet::new(),
            drawing,
        };
        list.fit(width - 2. * BESIDE);
        let table = cx.new(|cx| {
            TableState::new(list, window, cx)
                .multiple(true)
                .row_selectable(is_selectable)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        let selection = table.read(cx).selection_events().clone();
        let watch = [
            cx.subscribe(&selection, |this, _, _, cx| this.follow_selection(cx)),
            cx.subscribe(&table, |_, table, event: &TableEvent, cx| {
                if let TableEvent::ColumnWidthsChanged(widths) = event {
                    let widths = widths.iter().map(|w| f32::from(*w)).collect();
                    table.update(cx, |t, _| {
                        let list = t.delegate_mut();
                        (list.widths, list.is_chosen) = (widths, true);
                    });
                }
            }),
        ];
        Self {
            table,
            _watch: watch,
        }
    }

    /// Also has the keys for the menus around it.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.table.focus_handle(cx).focus(window, cx);
    }

    /// Shows these rows; selection, order and search stay.
    pub fn show(&mut self, rows: Arc<[InsightRow]>, clock: Clock, cx: &mut Context<Self>) {
        self.change(cx, |list| (list.rows, list.clock) = (rows, clock));
    }

    /// Whether the rows are of more than a day.
    pub fn show_day(&mut self, shows_day: bool, width: f32, cx: &mut Context<Self>) {
        if self.table.read(cx).delegate().shows_day != shows_day {
            self.change(cx, |list| {
                list.shows_day = shows_day;
                list.fit(width - 2. * BESIDE);
            });
        }
    }

    /// Whose lines are drawn now.
    pub fn draw(&mut self, drawn: DrawnNames, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            if let Some(drawing) = &mut t.delegate_mut().drawing
                && drawing.drawn != drawn
            {
                drawing.drawn = drawn;
                cx.notify();
            }
        });
    }

    /// Who used most of this first.
    pub fn order_by(&mut self, figure: Figure, cx: &mut Context<Self>) {
        self.change(cx, |list| list.order = TotalsOrder::by(figure));
    }

    /// Only the names with this in them.
    pub fn search(&mut self, text: String, cx: &mut Context<Self>) {
        self.change(cx, |list| list.search = text);
    }

    /// The table is this wide now.
    pub fn fit(&mut self, width: f32, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            if t.delegate_mut().fit(width - 2. * BESIDE) {
                t.refresh(cx);
                cx.notify();
            }
        });
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut List)) {
        self.table.update(cx, |t, cx| {
            change(t.delegate_mut());
            t.delegate_mut().arrange();
            // `refresh` takes the widths from here: while the user drags an
            // edge, those on screen count.
            if cx.has_active_drag() {
                let count = t.delegate().columns.len();
                let drawn: Option<Vec<_>> = (0..count).map(|ix| t.col_width(ix)).collect();
                if let Some(drawn) = drawn {
                    t.delegate_mut().widths = drawn.into_iter().map(f32::from).collect();
                }
            }
            t.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let rows = t.selected_rows(cx);
            let list = t.delegate_mut();
            let names = rows.into_iter().filter_map(|ix| list.shown.get(ix));
            list.selected = names.map(|(_, name)| name.clone()).collect();
            cx.notify();
        });
    }

    /// The names on screen and those that are selected, from the top.
    #[cfg(test)]
    pub fn names(&self, cx: &App) -> (Vec<String>, Vec<String>) {
        let table = self.table.read(cx);
        let list = table.delegate();
        let name = |ix: &usize| list.shown[*ix].1.to_string();
        let all = (0..list.shown.len()).collect::<Vec<_>>();
        let selected = table.selected_rows(cx);
        assert!(selected.iter().all(|ix| list.is_selected(*ix)));
        (
            all.iter().map(name).collect(),
            selected.iter().map(name).collect(),
        )
    }

    /// To the row that `to` picks, given those on screen and the last one.
    fn scroll(&mut self, to: fn(std::ops::Range<usize>, usize) -> usize, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let last = t.delegate().shown.len().saturating_sub(1);
            let row = to(t.visible_range().rows().clone(), last);
            t.scroll_to_row(row.min(last), cx);
        });
    }
}

impl Render for Totals {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let table = DataTable::new(&self.table)
            .with_size(Scale::Size(px(ROW)))
            .header_row_height(px(HEADER))
            .bordered(false)
            .focus_ring(false)
            .accessibility_label("Totals per process name");
        // Stripes as far as the window reaches, below the last row.
        let count = self.table.read(cx).delegate().shown.len();
        let reach = (f32::from(window.viewport_size().height) / ROW).ceil() as usize;
        let more = (count..reach).filter(|ix| ix % 2 == 1);
        let more: Vec<Div> = more
            .map(|ix| {
                let top = HEADER + ix as f32 * ROW;
                let stripe = stripe(cx).absolute().top(px(top)).h(px(ROW));
                stripe.left(px(BESIDE)).right(px(BESIDE))
            })
            .collect();
        let rule = div().absolute().top(px(RULE)).left_0().w_full();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .on_action(cx.listener(|this, _: &menus::ScrollToTop, _, cx| {
                this.scroll(|_, _| 0, cx);
            }))
            .on_action(cx.listener(|this, _: &menus::ScrollToEnd, _, cx| {
                this.scroll(|_, last| last, cx);
            }))
            .on_action(cx.listener(|this, _: &menus::ScrollUp, _, cx| {
                this.scroll(|seen, _| (seen.start + 1).saturating_sub(seen.len()), cx);
            }))
            .on_action(cx.listener(|this, _: &menus::ScrollDown, _, cx| {
                this.scroll(|seen, _| seen.end.saturating_sub(1), cx);
            }))
            .child(div().size_full().px(px(BESIDE)).child(table))
            .child(rule.h(px(1.)).bg(cx.theme().border))
            // Over the line the table draws there itself.
            .child(
                div()
                    .absolute()
                    .top(px(HEADER - 1.))
                    .left_0()
                    .w_full()
                    .h(px(1.))
                    .bg(cx.theme().background),
            )
            .children(more)
    }
}
