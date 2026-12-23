//! What lies over the graphs: which figure they show, the names of the
//! lines, what is selected, and what the pointer rests on. It lies beside
//! the graphs, not in them, so moving the pointer never draws those again.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::history::Figure;
use metron_view::TimelineRange;
use metron_view::drawn::{DrawnName, figure_note, figure_text, figure_title};
use metron_view::events::{GraphMarker, MarkerKind};
use metron_view::pauses::Pause;
use metron_view::timeline::Span;

use super::graphs::{BETWEEN, Curves, Graphs, LABELS, Part, choice_width, share};
use super::{Segment, segments};
use crate::draw::{Ink, even_digits, line_ink};
use crate::history::{History, Selection};
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::window::graph;
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;

const MARK_WIDTH: f32 = 240.;
const LINES_WIDTH: f32 = 220.;
const PAUSE_WIDTH: f32 = 280.;
/// How close, in points, the pointer must be to a mark.
const REACH: f32 = 6.;
/// Moving less than this is a click.
const LEAST_DRAG: f32 = 4.;
/// A line counts as near the pointer up to this far, ms.
const LEAST_REACH_MS: u64 = 10_000;

const FIGURE_HELP: &str =
    "What the graph shows, of the whole Mac and of the programs you pick below";
const BY_THE_MINUTE: &str = "Metron notes this once a minute for each program. Programs of macOS \
                             and of other users don't tell what they read and write.";
const NOTE_HELP: &str = "Up to 3 hours, a line is drawn from records that list the ten busiest \
                         processes. A gap means the process wasn't among them, so nobody knows \
                         what it used.";
const NONE_HELP: &str =
    "It used none in this time, or macOS doesn't say how much. Click to take it away.";

/// The pointer over one of the plots: points from its left edge, and how wide
/// it is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pointer {
    part: Part,
    x: f32,
    width: f32,
}

/// What it rests on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Near {
    /// One of the marks.
    Mark(usize),
    /// The lines, at this place.
    Lines(f32),
    /// One of the times without records.
    Pause(usize),
}

/// The button is down since `from`.
struct Held {
    from: Pointer,
    from_ms: u64,
    to_ms: u64,
    /// It is a drag, not a click.
    has_moved: bool,
}

pub struct Overlay {
    model: Entity<Model>,
    history: Entity<History>,
    graphs: Entity<Graphs>,
    pointer: Option<Pointer>,
    held: Option<Held>,
}

fn time_at(range: &TimelineRange, x: f32, width: f32) -> u64 {
    let share = f64::from((x / width.max(1.)).clamp(0., 1.));
    range.from_ms() + (share * range.length_ms() as f64).round() as u64
}

impl Overlay {
    pub fn new(
        model: Entity<Model>,
        history: Entity<History>,
        graphs: Entity<Graphs>,
        cx: &mut Context<Self>,
    ) -> Self {
        // The graphs move on under the pointer.
        cx.observe(&graphs, |_, _, cx| cx.notify()).detach();
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            history,
            graphs,
            pointer: None,
            held: None,
        }
    }

    fn curves<'a>(&self, cx: &'a App) -> Option<&'a Rc<Curves>> {
        self.graphs.read(cx).curves.as_ref()
    }

    /// The closest mark within reach.
    fn mark_at(&self, pointer: Pointer, cx: &App) -> Option<usize> {
        let range = &self.curves(cx)?.range;
        let marks = self.graphs.read(cx).marks.iter().enumerate();
        let away = |m: &GraphMarker| (share(range, m.time_ms) * pointer.width - pointer.x).abs();
        let marks = marks.map(|(i, m)| (i, away(m)));
        let near = marks.filter(|(_, away)| *away <= REACH && pointer.part == Part::Load);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    fn near(&self, cx: &App) -> Option<Near> {
        let pointer = self.pointer?;
        let curves = self.curves(cx)?;
        let time = time_at(&curves.range, pointer.x, pointer.width);
        let pause = || curves.pause_at(time).map(Near::Pause);
        match pointer.part {
            Part::Load => self.mark_at(pointer, cx).map(Near::Mark).or_else(pause),
            Part::Lines if curves.is_gap(time) => pause(),
            Part::Lines => Some(Near::Lines(pointer.x)),
            _ => None,
        }
    }

    fn point_at(&mut self, part: Part, pointer: Option<Pointer>, cx: &mut Context<Self>) {
        // Every plot tells; only the one it was over knows that it left.
        if pointer.is_none() && self.pointer.is_none_or(|p| p.part != part) {
            return;
        }
        let before = (self.near(cx), self.pointer.map(|p| p.part));
        self.pointer = pointer;
        if (self.near(cx), pointer.map(|p| p.part)) != before {
            cx.notify();
        }
    }

    fn press(&mut self, at: Pointer, cx: &mut Context<Self>) {
        let Some(curves) = self.curves(cx) else {
            return;
        };
        let time = time_at(&curves.range, at.x, at.width);
        self.held = Some(Held {
            from: at,
            from_ms: time,
            to_ms: time,
            has_moved: false,
        });
    }

    fn drag(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(range) = self.curves(cx).map(|c| c.range) else {
            return;
        };
        if let Some(held) = &mut self.held {
            held.to_ms = time_at(&range, x, held.from.width);
            held.has_moved |= (x - held.from.x).abs() >= LEAST_DRAG;
            if held.has_moved {
                cx.notify();
            }
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.held.take() else {
            return;
        };
        // Its time is a record's exact time.
        let mark = self.mark_at(held.from, cx);
        let mark = mark.map(|i| self.graphs.read(cx).marks[i].clone());
        self.history.update(cx, |h, cx| {
            if held.has_moved {
                h.select_range(held.from_ms, held.to_ms, cx);
            } else if let Some(mark) = mark {
                h.select_mark(&mark, cx);
            } else {
                h.select(held.from_ms, cx);
            }
        });
        cx.notify();
    }

    /// Tells where the pointer is over this plot, and what the button does.
    fn watch(&self, part: Part, cx: &Context<Self>) -> Canvas<Hitbox> {
        let place = |bounds, window: &mut Window, _: &mut App| {
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        };
        let this = cx.entity();
        let listen =
            move |bounds: Bounds<Pixels>, plot: Hitbox, window: &mut Window, _: &mut App| {
                let at = move |position: Point<Pixels>| Pointer {
                    part,
                    x: f32::from(position.x - bounds.left()),
                    width: f32::from(bounds.size.width),
                };
                let (over, pressed, left) = (this.clone(), this.clone(), this.clone());
                let up = plot.clone();
                // Before anything else hears of it, wherever the pointer is: a
                // quick click is over before the next frame could listen.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    over.update(cx, |this, cx| {
                        let is_held = this.held.as_ref().is_some_and(|h| h.from.part == part);
                        if phase == DispatchPhase::Capture && is_held {
                            if event.pressed_button == Some(MouseButton::Left) {
                                this.drag(at(event.position).x, cx);
                            } else {
                                // It was let go outside.
                                this.held = None;
                                cx.notify();
                            }
                        } else if phase == DispatchPhase::Bubble {
                            let is_over = plot.is_hovered(window);
                            this.point_at(part, is_over.then(|| at(event.position)), cx);
                        }
                    });
                });
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let is_left = event.button == MouseButton::Left;
                    if phase == DispatchPhase::Bubble && is_left && up.is_hovered(window) {
                        pressed.update(cx, |this, cx| this.press(at(event.position), cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    let is_left = event.button == MouseButton::Left;
                    if phase == DispatchPhase::Capture && is_left {
                        this.update(cx, |this, cx| {
                            if this.held.as_ref().is_some_and(|h| h.from.part == part) {
                                this.let_go(cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        left.update(cx, |this, cx| this.point_at(part, None, cx));
                    }
                });
            };
        canvas(place, listen)
    }

    /// What is selected, as a line or a band across a plot.
    fn selection(&self, range: &TimelineRange, cx: &App) -> Option<Div> {
        let history = self.history.read(cx);
        let accent = Ink::Accent.of(cx);
        let band = |a: u64, b: u64| {
            let (from, to) = (share(range, a.min(b)), share(range, a.max(b)));
            (to > from).then(|| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(from))
                    .w(relative(to - from))
                    .bg(accent.opacity(0.18))
                    .border_1()
                    .border_color(accent.opacity(0.6))
            })
        };
        if let Some(held) = self.held.as_ref().filter(|h| h.has_moved) {
            return band(held.from_ms, held.to_ms);
        }
        match history.selection() {
            Selection::Nothing => None,
            Selection::Range(from, to) => band(from, to),
            Selection::Moment(_) => {
                let time = history.moment_ms()?;
                let is_there = (range.from_ms()..=range.to_ms()).contains(&time);
                is_there.then(|| {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(share(range, time)))
                        .ml(px(-0.75))
                        .w(px(1.5))
                        .bg(accent)
                })
            }
        }
    }

    fn time(&self, range: &TimelineRange, time_ms: u64, seconds: bool, cx: &App) -> String {
        let clock = &self.model.read(cx).clock;
        let time = if seconds {
            clock.time_with_seconds(time_ms)
        } else {
            clock.time(time_ms)
        };
        if range.length_ms() > Span::Day.ms() {
            format!("{} at {time}", clock.date(time_ms))
        } else {
            time
        }
    }

    /// What the pointer rests on, in words. It may reach over the parts
    /// below.
    fn bubble(&self, part: Part, curves: &Curves, cx: &App) -> Vec<AnyElement> {
        let Some(pointer) = self.pointer.filter(|p| p.part == part) else {
            return vec![];
        };
        if self.held.as_ref().is_some_and(|h| h.has_moved) {
            return vec![];
        }
        let (range, width) = (&curves.range, pointer.width);
        match self.near(cx) {
            Some(Near::Mark(i)) => {
                let mark = &self.graphs.read(cx).marks[i];
                let at = share(range, mark.time_ms) * width;
                let bubble = mark_bubble(mark, self.time(range, mark.time_ms, true, cx), cx);
                let bubble = if at + 6. + MARK_WIDTH > width {
                    bubble.right(px(width - at + 6.))
                } else {
                    bubble.left(px(at + 6.))
                };
                vec![deferred(bubble).into_any_element()]
            }
            Some(Near::Pause(i)) => {
                let Some(pause) = curves.pauses.get(i) else {
                    return vec![];
                };
                let (from, to) = (share(range, pause.from_ms), share(range, pause.to_ms));
                // In its middle, as far as there is room.
                let left = (from + to) / 2. * width - PAUSE_WIDTH / 2.;
                let left = left.min(width - PAUSE_WIDTH).max(0.);
                let place = div().absolute().top_0().left(px(left)).w(px(PAUSE_WIDTH));
                let place = place.flex().justify_center();
                vec![deferred(place.child(self.pause_bubble(pause, cx))).into_any_element()]
            }
            Some(Near::Lines(x)) => {
                let time = time_at(range, x, width);
                let reach = (REACH / width.max(1.) * range.length_ms() as f32) as u64;
                let figures = curves.figures(time, reach.max(LEAST_REACH_MS));
                if figures.is_empty() {
                    return vec![];
                }
                let line = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(x))
                    .w(px(1.))
                    .bg(cx.theme().muted_foreground);
                let left = if x + 8. + LINES_WIDTH > width {
                    (x - 8. - LINES_WIDTH).max(0.)
                } else {
                    x + 8.
                };
                let row = |(whose, value): (&super::graphs::Whose, f64)| {
                    let ink = whose.ink(cx);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(capsule(10., ink))
                        .child(middle(whose.name()).flex_1())
                        .child(
                            div()
                                .flex_none()
                                .pl(px(3.))
                                .child(figure_text(curves.figure, value)),
                        )
                };
                let grey = cx.theme().muted_foreground;
                let time = self.time(range, time, false, cx);
                let bubble = ground(cx)
                    .w(px(LINES_WIDTH))
                    .gap(px(1.))
                    .top(px(2.))
                    .left(px(left))
                    .child(div().text_color(grey).child(time))
                    .children(figures.into_iter().map(row));
                let bubble = deferred(bubble).into_any_element();
                vec![line.into_any_element(), bubble]
            }
            None => vec![],
        }
    }

    /// Why nothing was recorded, and how long.
    fn pause_bubble(&self, pause: &Pause, cx: &App) -> Div {
        let (clock, now) = (&self.model.read(cx).clock, self.history.read(cx).now());
        let title = div().font_weight(FontWeight::SEMIBOLD);
        let grey = cx.theme().muted_foreground;
        ground(cx)
            .relative()
            .flex_none()
            .mt(px(4.))
            .gap(px(2.))
            .whitespace_nowrap()
            .child(title.child(pause.title()))
            .child(pause.when(clock, now))
            .child(div().text_color(grey).child(pause.how_long()))
    }

    /// CPU, GPU, memory, and so on.
    fn picker(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let history = self.history.read(cx);
        let (now, all) = (history.figure(), history.figures());
        let choice = |figure: Figure| Segment {
            name: figure_title(figure),
            width: choice_width(figure),
            is_chosen: figure == now,
            press: Box::new(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.history.update(cx, |h, cx| h.show_figure(figure, cx));
            })),
        };
        let all = all.into_iter().map(choice).collect();
        segments("Figure", 20., all, cx)
            .text_size(px(11.))
            .tip(|_| Some(FIGURE_HELP.into()))
    }

    /// The names of the lines. A click on one takes it away.
    fn names(&self, place: Div, curves: &Curves, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().foreground.opacity(0.26);
        let name = |entry: &DrawnName| {
            let is_known = curves.knows(&entry.name);
            let (name, ink) = (entry.name.clone(), line_ink(entry.slot, cx));
            let help = if is_known {
                format!("Click to take “{name}” out of the graph")
            } else {
                NONE_HELP.to_owned()
            };
            let text = if is_known {
                name.clone()
            } else {
                format!("{name} (none)")
            };
            let selector = format!("take out {name}");
            let said = format!("Take {name} out of the graph");
            div()
                .id(SharedString::from(name.clone()))
                .debug_selector(move || selector)
                .min_w(px(40.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(capsule(14., ink))
                .child(middle(&text))
                .child(icon("close", 9., quiet))
                .role(Role::Button)
                .aria_label(said)
                .on_press(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.history.update(cx, |h, cx| h.toggle(&name, cx));
                }))
                .tip(move |_| Some(help.clone()))
        };
        let names: Vec<_> = curves.drawn.entries().iter().map(name).collect();
        let note = figure_note(curves.figure);
        let help = match curves.figure {
            Figure::Memory | Figure::Disk => BY_THE_MINUTE,
            _ => NOTE_HELP,
        };
        place
            .pt(px(2.))
            .flex()
            .items_center()
            .gap(px(BETWEEN))
            .text_size(px(10.))
            .line_height(px(13.))
            .text_color(cx.theme().muted_foreground)
            .whitespace_nowrap()
            .children(names)
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .text_color(quiet)
                    .child(note)
                    .says_itself(note)
                    .tip(move |_| Some(help.into())),
            )
    }
}

fn capsule(width: f32, ink: Hsla) -> Div {
    div()
        .flex_none()
        .w(px(width))
        .h(px(2.))
        .rounded_full()
        .bg(ink)
}

/// A name that loses its middle when it is too long.
fn middle(name: &str) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .child(name.to_owned())
}

fn ground(cx: &App) -> Div {
    div()
        .debug_selector(|| "bubble".into())
        .absolute()
        .flex()
        .flex_col()
        .px(px(7.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(look::legend(cx))
        .text_size(px(10.))
        .line_height(px(13.))
        .font_features(even_digits())
}

fn mark_bubble(mark: &GraphMarker, time: String, cx: &App) -> Div {
    let ink = graph::mark(mark.kind).of(cx);
    let (picture, title) = match mark.kind {
        MarkerKind::Spike => ("spike", "CPU spike"),
        MarkerKind::Alert => ("alert", "Alert"),
    };
    ground(cx)
        .max_w(px(MARK_WIDTH))
        .gap(px(2.))
        .top(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(icon(picture, 12., ink))
                .child(title),
        )
        .child(div().line_clamp(6).child(mark.detail.clone()))
        .child(div().text_color(cx.theme().muted_foreground).child(time))
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = div().size_full();
        let Some(curves) = self.curves(cx).cloned() else {
            return layer;
        };
        layer.child(curves.parts.stack(|part, place| match part {
            Part::Legend => place.child(self.picker(cx)),
            Part::Names => self.names(place, &curves, cx),
            Part::Load | Part::Lines | Part::Small => {
                let below = curves.parts.below(part);
                let plot = div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(px(LABELS))
                    .bottom(px(below))
                    .child(self.watch(part, cx).size_full())
                    .children(self.selection(&curves.range, cx))
                    .children(self.bubble(part, &curves, cx))
                    .when(part == Part::Load, |d| d.debug_selector(|| "load".into()));
                place.child(plot)
            }
        }))
    }
}
