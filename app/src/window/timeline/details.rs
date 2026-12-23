//! Under the graphs: one moment with its busiest processes, or the totals of
//! a range or of everything visible.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::Event;
use metron_model::history::{AwayKind, Figure, Moment, Stretch};
use metron_view::drawn::DrawnNames;
use metron_view::happened::{self, Happened};
use metron_view::moment::{self, MomentColumn, MomentProcess};
use metron_view::pauses::Pause;
use metron_view::{Clock, TotalsColumn};

use super::{OnClick, SIDE, Segment, arrow, segments};
use crate::draw::{Ink, MEDIUM, even_digits, text_width};
use crate::history::{self, Below, History, Selection};
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::window::settings::form;
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;
use crate::window::totals::{Drawing, Totals};

/// The figures of a moment; the rest is for its processes.
const FIGURES: f32 = 360.;
const ROW: f32 = 24.;
const TITLES: f32 = 33.;
/// Beside the rows, as in every list.
const BESIDE: f32 = 10.;
const TRAILING: f32 = 11.;
/// An event, and as much of them as is shown at once.
const EVENT: f32 = 19.;
const EVENTS: f32 = 88.;

const MINUTE: &str = "average of this minute; the 2-second records are already deleted";
const PARTLY: &str = "A minute the recorder didn't finish, and every CSV recording, only list the \
                      busiest processes of each record.";
const UNRECORDED: &str = "Nothing was recorded in this time";
/// In what happened: when, how long, what, how much. The program has the rest.
const WHEN: [f32; 4] = [262., 96., 118., 142.];
/// The same where the window is as small as that.
const NARROW: [f32; 4] = [204., 82., 112., 128.];
const SMALL: f32 = 860.;
const IDLE: &str = "No process used at least 0.5% CPU, or none were recorded";

/// What it depends on; the history tells of much else too.
#[derive(PartialEq)]
struct Seen {
    selection: Selection,
    below: Below,
    details: Option<*const history::Details>,
    pause: Option<Pause>,
    drawn: DrawnNames,
    figure: Figure,
}

pub struct Details {
    model: Entity<Model>,
    history: Entity<History>,
    pub(in crate::window) totals: Entity<Totals>,
    seen: Seen,
    figures: ScrollHandle,
    /// Where the list of what happened is scrolled to. It stays while one of
    /// them is looked at.
    list: UniformListScrollHandle,
    /// How often it was drawn.
    #[cfg(test)]
    pub drawn: usize,
}

fn width(window: &Window) -> f32 {
    window.viewport_size().width.into()
}

impl Details {
    pub fn new(
        model: Entity<Model>,
        history: Entity<History>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let columns = TotalsColumn::ALL.to_vec();
        let drawing = Self::drawing(&history, cx);
        let totals = cx.new(|cx| Totals::new(columns, Some(drawing), width(window), window, cx));
        cx.observe_in(&history, window, |this, _, window, cx| {
            this.follow(window, cx);
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            this.totals.update(cx, |t, cx| t.fit(width(window), cx));
            cx.notify();
        })
        .detach();
        let seen = Seen {
            selection: Selection::Nothing,
            below: Below::Totals,
            details: None,
            pause: None,
            drawn: DrawnNames::default(),
            figure: Figure::Cpu,
        };
        let mut details = Self {
            model,
            history,
            totals,
            seen,
            figures: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            #[cfg(test)]
            drawn: 0,
        };
        details.follow(window, cx);
        details
    }

    fn drawing(history: &Entity<History>, cx: &App) -> Drawing {
        let wish = history.clone();
        Drawing {
            drawn: history.read(cx).drawn().clone(),
            toggle: Rc::new(move |name, cx| wish.update(cx, |h, cx| h.toggle(name, cx))),
        }
    }

    /// Takes over what was read and chosen since.
    fn follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let history = self.history.read(cx);
        let details = history.details().cloned();
        let seen = Seen {
            selection: history.selection(),
            below: history.below(),
            details: details.as_ref().map(Rc::as_ptr),
            pause: history.pause().copied(),
            drawn: history.drawn().clone(),
            figure: history.figure(),
        };
        if seen == self.seen {
            return;
        }
        let before = std::mem::replace(&mut self.seen, seen);
        let (drawn, figure) = (self.seen.drawn.clone(), self.seen.figure);
        let has_read = before.details != self.seen.details;
        let clock = self.model.read(cx).clock.clone();
        self.totals.update(cx, |totals, cx| {
            totals.draw(drawn, cx);
            if before.figure != figure {
                totals.order_by(figure, cx);
            }
            if let (true, Some(details)) = (has_read, details)
                && let history::Details::Totals { rows, is_long, .. } = &*details
            {
                totals.show_day(*is_long, width(window), cx);
                totals.show(rows.clone(), clock, cx);
            }
        });
        cx.notify();
    }

    /// The times are written differently now.
    pub fn draw_again(&mut self, cx: &mut Context<Self>) {
        let clock = self.model.read(cx).clock.clone();
        let details = self.history.read(cx).details().cloned();
        if let Some(details) = details
            && let history::Details::Totals { rows, .. } = &*details
        {
            self.totals
                .update(cx, |t, cx| t.show(rows.clone(), clock, cx));
        }
        cx.notify();
    }

    /// Does this to the history when pressed.
    fn on(
        cx: &Context<Self>,
        wish: impl Fn(&mut History, &mut Context<History>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.history.update(cx, |h, cx| wish(h, cx));
        })
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let history = self.history.read(cx);
        let clock = &self.model.read(cx).clock;
        let (grey, now) = (cx.theme().muted_foreground, history.now());
        let title = |text: String| {
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(even_digits())
                .child(text.clone())
                .says("title", text)
        };
        let more = |text: String| {
            let line = div().min_w_0().truncate().text_color(grey);
            line.child(text.clone()).says("note", text)
        };
        let note = match history.details().map(|d| &**d) {
            Some(history::Details::Totals { note, .. }) => note.clone(),
            Some(history::Details::Happened(all)) if !all.is_empty() => {
                Some(happened::count(all.len()))
            }
            _ => None,
        };
        let note = note.map(|text| {
            let is_partial = text.contains('·');
            more(text).when(is_partial, |d| d.tip(|_| Some(PARTLY.into())))
        });
        let button = |name, help: Option<&'static str>, press| {
            let button = form::button(name, true, cx, press).bg(look::button(cx)[0]);
            button.when_some(help, |d, help| d.tip(move |_| Some(help.into())))
        };
        let clear = |cx: &Context<Self>| {
            let help = match self.seen.below {
                Below::Totals => "Back to the totals for the whole graph (Esc)",
                Below::Happened => "Back to what happened (Esc)",
            };
            let press: OnClick = Box::new(Self::on(cx, |h, cx| h.clear_selection(cx)));
            button("Clear", Some(help), press)
        };
        let line = div()
            .flex_none()
            .px(px(SIDE))
            .py(px(7.))
            .flex()
            .items_center()
            .gap(px(8.))
            .whitespace_nowrap();
        let space = div().flex_1();
        match history.selection() {
            Selection::Nothing => line.py(px(5.)).child(self.switch(cx)).children(note),
            Selection::Range(from, to) => {
                let zoom: OnClick = Box::new(Self::on(cx, |h, cx| h.zoom_to_selection(cx)));
                line.child(title(clock.range(from, to, now)))
                    .children(note)
                    .child(space)
                    .child(button("Zoom to Selection", None, zoom))
                    .child(clear(cx))
            }
            Selection::Moment(_) => {
                let time = history.moment_ms().unwrap_or(now);
                let is_minute = matches!(history.moment(), Some(Moment::Minute(_)));
                let text = if is_minute {
                    clock.minute(time, now)
                } else {
                    clock.moment(time, now)
                };
                let step = |name, picture, help: &'static str, forward| {
                    arrow(name, picture, true, cx)
                        .tip(move |_| Some(help.into()))
                        .map(|d| d.on_press(Self::on(cx, move |h, cx| h.step_moment(forward, cx))))
                };
                line.child(step("Previous", "earlier", "The record before (←)", false))
                    .child(step("Next", "later", "The record after (→)", true))
                    .child(title(text))
                    .children(is_minute.then(|| more(MINUTE.into())))
                    .child(space)
                    .child(clear(cx))
            }
        }
    }

    /// Totals, or what happened.
    fn switch(&self, cx: &Context<Self>) -> Stateful<Div> {
        let now = self.history.read(cx).below();
        let choice = |name, below| Segment {
            name,
            width: 96.,
            is_chosen: now == below,
            press: Box::new(Self::on(cx, move |h, cx| h.show_below(below, cx))),
        };
        let all = vec![
            choice("Totals", Below::Totals),
            choice("What happened", Below::Happened),
        ];
        segments("Below the graphs", 20., all, cx)
            .text_size(px(11.))
            .tip(|_| Some(happened::RULES.into()))
    }

    // MARK: What happened

    fn happened(&self, all: &[Stretch], window: &Window, cx: &mut Context<Self>) -> Div {
        let widths = if width(window) < SMALL { NARROW } else { WHEN };
        let titles = ["When", "How long", "What", "How much", "Program"];
        let titles = titles.into_iter().enumerate().map(|(i, name)| {
            let title = title(i, name.into(), cx);
            match widths.get(i) {
                Some(width) => title.flex_none().w(px(*width)),
                None => title.flex_1().min_w_0(),
            }
        });
        let titles: Vec<_> = titles.collect();
        let history = self.history.clone();
        let model = self.model.clone();
        let list = uniform_list("what happened", all.len(), move |range, _, cx| {
            let details = history.read(cx).details().cloned();
            let Some(history::Details::Happened(all)) = details.as_deref() else {
                return vec![];
            };
            let (clock, now) = (&model.read(cx).clock, history.read(cx).now());
            let rows = range.filter_map(|ix| {
                let stretch = all.get(ix)?;
                let text = Happened::new(stretch, clock, now);
                let (history, stretch) = (history.clone(), stretch.clone());
                let press = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    history.update(cx, |h, cx| h.select_stretch(&stretch, cx));
                };
                Some(happened_row(ix, text, widths, cx).on_press(press))
            });
            rows.collect()
        });
        let list = list.track_scroll(&self.list).size_full().px(px(BESIDE));
        let text = if self.is_unrecorded(cx) {
            UNRECORDED
        } else {
            happened::NOTHING
        };
        let nothing = all.is_empty().then(|| {
            let whole = div().absolute().inset_0().flex().flex_col();
            let whole = whole.items_center().justify_center().px(px(SIDE));
            whole
                .text_center()
                .text_color(cx.theme().muted_foreground)
                .child(div().child(text).says_itself(text))
                .when(text == happened::NOTHING, |d| {
                    let rules = div().mt(px(6.)).max_w(px(520.)).text_size(px(11.));
                    let rules = rules.line_height(px(15.)).child(happened::RULES);
                    d.child(rules.says_itself(happened::RULES))
                })
        });
        let has_any = !all.is_empty();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(has_any, |d| {
                d.child(head(titles, cx)).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(stripes(all.len(), window, cx))
                        .child(list),
                )
            })
            .children(nothing)
    }

    /// There can't be anything in the list then.
    fn is_unrecorded(&self, cx: &App) -> bool {
        let shown = self.history.read(cx).shown();
        shown.is_some_and(|s| s.view.points.is_empty())
    }

    // MARK: A moment

    fn figures(&self, moment: &Moment, tiers: &[String], window: &Window, cx: &App) -> Div {
        let grey = cx.theme().muted_foreground;
        let all = moment::figures(moment, tiers);
        let wide = |f: &moment::MomentFigure| {
            let dot = if f.tier.is_some() { 12. } else { 0. };
            text_width(&f.name, 13., FontWeight::NORMAL, window, cx) + dot
        };
        let names = all.iter().map(wide).fold(0., f32::max);
        let rows = all.into_iter().map(|f| {
            let dot = f.tier.map(|tier| {
                let dot = div().flex_none().size(px(7.)).rounded_full();
                dot.bg(Ink::tier(tier).of(cx))
            });
            let said = format!("{} {}", f.name, f.value);
            div()
                .flex()
                .gap(px(12.))
                .child(
                    div()
                        .flex_none()
                        .w(px(names.ceil()))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_color(grey)
                        .children(dot)
                        .child(f.name),
                )
                .child(div().min_w_0().child(f.value))
                .says_itself(said)
        });
        let rows: Vec<_> = rows.collect();
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .font_features(even_digits())
            .children(rows)
    }

    fn events(&self, events: &[Event], cx: &App) -> Stateful<Div> {
        let grey = cx.theme().muted_foreground;
        let lines = events.iter().enumerate().map(|(i, e)| {
            div()
                .flex()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(div().flex_none().font_weight(MEDIUM).child(e.name.clone()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(grey)
                        .child(e.detail.clone()),
                )
                .says(("event", i), format!("{} {}", e.name, e.detail))
        });
        let lines: Vec<_> = lines.collect();
        div()
            .id("events then")
            .flex_none()
            .h(px((events.len() as f32 * EVENT + 12.).min(EVENTS)))
            .px(px(12.))
            .py(px(6.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_size(px(12.))
            .line_height(px(17.))
            .children(lines)
    }

    fn processes(&self, all: &[MomentProcess], tiers: &[String], window: &Window, cx: &App) -> Div {
        let room = width(window) - FIGURES - 1. - 2. * BESIDE - TRAILING;
        let usual = |column: MomentColumn| match column {
            MomentColumn::Name => 201.,
            MomentColumn::Pid => 67.,
            MomentColumn::Cpu => 71.,
            MomentColumn::TopTier => 85.,
            MomentColumn::Memory => 87.,
            MomentColumn::Qos => 121.,
        };
        let columns = MomentColumn::ALL;
        let sum: f32 = columns.iter().map(|c| usual(*c)).sum();
        // What is left in a wide window goes to all alike. In a small one
        // the names give up some; the rest is reached by scrolling.
        let left = room - sum;
        let wide = |column: MomentColumn| {
            let gives = if column == MomentColumn::Name {
                left.clamp(-70., 0.)
            } else {
                0.
            };
            px(usual(column) + left.max(0.) / columns.len() as f32 + gives)
        };
        let whole: Pixels = columns.iter().map(|c| wide(*c)).sum();
        let whole = whole + px(TRAILING);

        let titles = columns.into_iter().enumerate().map(|(i, column)| {
            let title = title(i, column.title(tiers), cx);
            title.flex_none().w(wide(column))
        });
        let titles: Vec<_> = titles.collect();
        let drawing = Self::drawing(&self.history, cx);
        let row = |(ix, process): (usize, &MomentProcess)| {
            let cell = |column: MomentColumn| {
                let cell = div()
                    .flex_none()
                    .w(wide(column))
                    .h_full()
                    .flex()
                    .items_center();
                if column == MomentColumn::Name {
                    return cell
                        .pl(px(6.))
                        .pr(px(9.))
                        .child(drawing.name(&process.name, cx));
                }
                let text = column.cell(process);
                let text = div().min_w_0().truncate().child(text);
                cell.px(px(9.))
                    .when(column.is_numeric(), |d| d.justify_end())
                    .child(text)
            };
            let said = columns[1..].iter().filter_map(|c| {
                let text = c.cell(process);
                (!text.is_empty()).then(|| format!("{} {text}", c.title(tiers)))
            });
            let said = said.collect::<Vec<_>>().join(", ");
            div()
                .flex_none()
                .h(px(ROW))
                .rounded(px(6.))
                .flex()
                .when(ix % 2 == 1, |d| d.bg(look::stripe(cx)))
                .children(columns.map(cell))
                .says(("process", ix), said)
        };
        let count = all.len();
        let rows: Vec<_> = all.iter().enumerate().map(row).collect();
        let body = div()
            .id("processes then")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(BESIDE))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .font_features(even_digits())
                    .children(rows),
            );
        let table = div()
            .size_full()
            .min_w(whole + px(2. * BESIDE))
            .flex()
            .flex_col()
            .child(head(titles, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(stripes(count, window, cx))
                    .child(body),
            );
        let idle = (count == 0).then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(SIDE))
                .text_color(cx.theme().muted_foreground)
                .child(div().child(IDLE).says_itself(IDLE))
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .id("columns then")
                    .size_full()
                    .overflow_x_scroll()
                    .child(table),
            )
            .children(idle)
    }

    fn moment(&self, moment: &Moment, window: &Window, cx: &App) -> Div {
        let shown = self.history.read(cx).shown();
        let tiers = shown.map_or(&[][..], |s| &s.view.tiers);
        let events = moment::events(moment);
        let rule = cx.theme().border;
        let events = (!events.is_empty()).then(|| {
            let line = div().flex_none().h(px(1.)).w_full().bg(rule);
            [
                self.events(&events, cx).into_any_element(),
                line.into_any_element(),
            ]
        });
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("figures then")
                    .flex_none()
                    .w(px(FIGURES))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.figures)
                    .child(self.figures(moment, tiers, window, cx)),
            )
            .child(div().flex_none().w(px(1.)).h_full().bg(rule))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .children(events.into_iter().flatten())
                    .child(self.processes(&moment::processes(moment), tiers, window, cx)),
            )
    }
}

/// The title of a column.
fn title(i: usize, name: String, cx: &App) -> Stateful<Div> {
    let edge = div().absolute().right_0().top(px(6.)).w(px(1.)).h(px(16.));
    div()
        .relative()
        .h_full()
        .pt(px(7.))
        .pl(px(if i == 0 { 8. } else { 11. }))
        .text_size(px(11.))
        .line_height(px(14.))
        .child(name.clone())
        .child(edge.bg(look::chart_rule(cx)))
        .heads(name)
}

fn head(titles: Vec<Stateful<Div>>, cx: &App) -> Div {
    let rule = div().absolute().left_0().right_0().top(px(27.)).h(px(1.));
    div()
        .flex_none()
        .h(px(TITLES))
        .relative()
        .px(px(BESIDE))
        .flex()
        .children(titles)
        .child(rule.bg(cx.theme().border))
}

/// Below `count` rows, as far as the window can reach.
fn stripes(count: usize, window: &Window, cx: &App) -> Div {
    let reach = (f32::from(window.viewport_size().height) / ROW).ceil() as usize;
    let more = (count..reach.max(count)).map(|ix| {
        let stripe = div().absolute().left_0().right_0().h(px(ROW));
        let stripe = stripe.top(px(ix as f32 * ROW)).rounded(px(6.));
        stripe.when(ix % 2 == 1, |d| d.bg(look::stripe(cx)))
    });
    let more: Vec<_> = more.collect();
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(BESIDE))
        .right(px(BESIDE))
        .children(more)
}

/// One long stretch. A click shows it in the graphs.
fn happened_row(ix: usize, text: Happened, widths: [f32; 4], cx: &App) -> Stateful<Div> {
    let said = text.sentence();
    let grey = cx.theme().muted_foreground;
    let hover = cx.theme().foreground.opacity(0.06);
    let cell = |i: usize, text: String| {
        let cell = div().pl(px(if i == 0 { 8. } else { 11. })).pr(px(6.));
        let cell = match widths.get(i) {
            Some(width) => cell.flex_none().w(px(*width)),
            None => cell.flex_1().min_w_0(),
        };
        cell.child(div().truncate().child(text))
    };
    div()
        .id(ix)
        .debug_selector(move || format!("happened {ix}"))
        .h(px(ROW))
        .w_full()
        .rounded(px(6.))
        .flex()
        .items_center()
        .font_features(even_digits())
        .when(ix % 2 == 1, |d| d.bg(look::stripe(cx)))
        .hover(|d| d.bg(hover))
        .child(cell(0, text.when))
        .child(cell(1, text.length).text_color(grey))
        .child(cell(2, text.what.to_owned()).font_weight(MEDIUM))
        .child(cell(3, text.how_much))
        .child(cell(4, text.program))
        .role(Role::Button)
        .aria_label(said)
}

/// The moment is in a gap.
fn nothing(pause: Option<&Pause>, clock: &Clock, now_ms: u64, cx: &App) -> Div {
    let grey = cx.theme().muted_foreground;
    let picture = match pause.and_then(|p| p.why) {
        Some(AwayKind::Asleep) => "asleep",
        Some(AwayKind::Off) => "power",
        Some(AwayKind::Stopped) | None => "not-recording",
    };
    let title = pause.map_or("Nothing was recorded then", Pause::title);
    let more = pause.map(|p| [p.when(clock, now_ms), p.how_long()]);
    let more = more.into_iter().flatten().map(|text| {
        let line = div().text_size(px(13.)).font_features(even_digits());
        line.child(text.clone()).says_itself(text)
    });
    let more: Vec<_> = more.collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .text_color(grey)
        .child(icon(picture, 49., grey.opacity(0.6)))
        .child(
            div()
                .mt(px(12.))
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::BOLD)
                .child(title)
                .says_itself(title),
        )
        .children(more)
}

impl Render for Details {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let header = self.header(cx);
        let details = self.history.read(cx).details().cloned();
        let content = match details.as_deref() {
            None => div().into_any_element(),
            Some(history::Details::Moment(None)) => {
                let history = self.history.read(cx);
                let clock = &self.model.read(cx).clock;
                nothing(history.pause(), clock, history.now(), cx).into_any_element()
            }
            Some(history::Details::Moment(Some(moment))) => {
                self.moment(moment, window, cx).into_any_element()
            }
            Some(history::Details::Totals { .. }) => self.totals.clone().into_any_element(),
            Some(history::Details::Happened(all)) => {
                self.happened(all, window, cx).into_any_element()
            }
        };
        let rule = div().flex_none().h(px(1.)).w_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(rule.bg(cx.theme().border))
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}
