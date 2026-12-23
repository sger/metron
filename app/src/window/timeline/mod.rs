//! Window › Timeline: the history that the background recorder wrote, as
//! graphs. Below them is all of it as a strip, with a window over the part
//! they show.

mod graphs;
mod marks;
mod strip;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_view::TimelineRange;
use metron_view::agent::{AgentState, AppLocation};
use metron_view::timeline::{Grip, Span, StripPlace, pinch_factor, scroll_factor};

use super::settings::form;
use super::spoken::{Press, Spoken, cached};
use super::tip::Tip;
use super::{follow_appearance, frame, window_actions};
use crate::draw::{Ink, even_digits};
use crate::history::{History, Read};
use crate::icons::icon;
use crate::look;
use crate::menus::{StripEarlier, StripLater};
use crate::model::Model;
use crate::recorder::Recorder;
use crate::settings::SettingsTab;
use crate::sys;
use crate::windows::{self, Place};
use graphs::{Graphs, LABELS, LEGEND};
use marks::Marks;
use strip::{Strip, window_over};

/// Beside the graphs.
const SIDE: f32 = 12.;
const BAR: f32 = 40.;
const LATER: &str = "Comes with a later version";
const STRIP: &str = "Visible part of the history";
const STRIP_HELP: &str = "Drag the window to another time, or its edges to show more or less";
const NOTHING: &str = "Nothing recorded yet";
const OFFER: &str = "Turn on background recording and Metron keeps the last 7 days, up to 500 MB, \
                     also while it is closed. Everything stays on this Mac.";
const IS_ON: &str = "Recording is on. The first records appear here in a few seconds.";
const TURN_ON: &str = "Turn On Background Recording";
const GAP: &str = "Nothing was recorded in this time";

/// What the pointer holds in the strip since it was pressed there.
struct Held {
    grip: Grip,
    /// Where the pointer was, and what the graphs showed.
    from: f32,
    range: TimelineRange,
    place: StripPlace,
}

pub struct Timeline {
    model: Entity<Model>,
    history: Entity<History>,
    recorder: Entity<Recorder>,
    pub(super) graphs: Entity<Graphs>,
    marks: Entity<Marks>,
    pub(super) strip: Entity<Strip>,
    /// Has the keys when nothing else does: menus only reach what is focused.
    focus: FocusHandle,
    strip_focus: FocusHandle,
    held: Option<Held>,
    watch: Vec<Subscription>,
}

impl Timeline {
    pub const TITLE: &str = "Timeline";
    pub const SIZE: Size<Pixels> = size(px(1040.), px(680.));
    pub const LEAST: Size<Pixels> = size(px(760.), px(480.));

    pub fn new(
        model: Entity<Model>,
        history: Entity<History>,
        recorder: Entity<Recorder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = vec![
            cx.observe(&history, |_, _, cx| cx.notify()),
            cx.observe(&recorder, |_, _, cx| cx.notify()),
            // The switch in an empty Timeline follows the recorder.
            cx.subscribe(&history, |this, history, _: &Read, cx| {
                if history.read(cx).is_empty() {
                    this.recorder.update(cx, |r, cx| r.refresh(cx));
                }
            }),
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |this, window, cx| {
                let frame = frame(window, cx);
                this.model.update(cx, |m, _| {
                    m.adjust(|s| s.timeline_window = frame.or(s.timeline_window.take()));
                });
                cx.notify();
            }),
        ];
        let graphs = cx.new(|cx| Graphs::new(model.clone(), &history, cx));
        let timeline = Self {
            marks: cx.new(|cx| Marks::new(model.clone(), graphs.clone(), cx)),
            strip: cx.new(|cx| Strip::new(model.clone(), history.clone(), cx)),
            graphs,
            model,
            history,
            recorder,
            focus: cx.focus_handle(),
            strip_focus: cx.focus_handle().tab_stop(true),
            held: None,
            watch,
        };
        timeline.focus.focus(window, cx);
        timeline.history.update(cx, |h, cx| h.seen(true, cx));
        timeline
    }

    /// Keeps up with the history while it can be seen, and with how the
    /// system looks and writes times.
    pub fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.watch.extend([
            cx.observe_window_visibility(window, |this, visibility, _, cx| {
                this.history
                    .update(cx, |h, cx| h.seen(visibility.is_visible(), cx));
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.model.update(cx, |model, _| model.clock = sys::clock());
                    this.draw_again(cx);
                }
            }),
            follow_appearance(&self.model, window, cx),
        ]);
    }

    /// Everything, because the times are written differently now.
    fn draw_again(&self, cx: &mut Context<Self>) {
        self.graphs.update(cx, |_, cx| cx.notify());
        self.strip.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn tell(&self, cx: &mut Context<Self>, wish: impl FnOnce(&mut History, &mut Context<History>)) {
        self.history.update(cx, wish);
    }

    /// Does this to the history when pressed.
    fn on<E: 'static>(
        cx: &Context<Self>,
        wish: impl Fn(&mut History, &mut Context<History>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &E, _, cx| this.history.update(cx, |h, cx| wish(h, cx)))
    }

    /// Shows `factor` times as much time around the pointer.
    fn zoom(&self, factor: f64, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let width = window.viewport_size().width - px(SIDE * 2. + LABELS);
        if factor != 1. && width > px(0.) {
            let share = f64::from((at.x - px(SIDE)) / width);
            self.tell(cx, |h, cx| h.zoom(factor, share, cx));
        }
    }

    // MARK: The strip

    fn strip_place(&self, window: &Window, cx: &App) -> Option<StripPlace> {
        let overview = self.history.read(cx).overview()?;
        Some(strip::place(overview, window))
    }

    /// Beside its window, a press moves the window's middle there, and
    /// dragging goes on from that place.
    fn hold(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(place) = self.strip_place(window, cx) else {
            return;
        };
        let from = f32::from(event.position.x) - SIDE;
        let history = self.history.read(cx);
        let mut range = *history.range();
        let grip = place.grip(f64::from(from), &range);
        if grip.is_none() {
            range = history.centered(place.time_ms(f64::from(from)));
            self.tell(cx, |h, cx| h.drag(Grip::Window, 0, &range, cx));
        }
        self.held = Some(Held {
            grip: grip.unwrap_or(Grip::Window),
            from,
            range,
            place,
        });
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return self.let_go(cx);
        }
        if let Some(held) = &self.held {
            let by = f32::from(event.position.x) - SIDE - held.from;
            let by = held.place.ms(f64::from(by));
            self.history
                .update(cx, |h, cx| h.drag(held.grip, by, &held.range, cx));
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            cx.notify();
        }
    }

    /// Follows the pointer wherever it goes while it holds the strip.
    fn follow_pointer(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.held.as_ref()?;
        let this = cx.entity();
        let listen = move |_, (), window: &mut Window, _: &mut App| {
            let up = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    this.update(cx, |this, cx| this.drag(event, cx));
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    up.update(cx, |this, cx| this.let_go(cx));
                }
            });
        };
        Some(canvas(|_, _, _| (), listen).absolute().size_0())
    }

    /// With an arrow key, a tenth of what is shown.
    fn nudge(&self, tenths: i64, cx: &mut Context<Self>) {
        self.tell(cx, |h, cx| {
            let range = *h.range();
            h.drag(
                Grip::Window,
                range.length_ms() as i64 / 10 * tenths,
                &range,
                cx,
            );
        });
    }

    fn strip(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let history = self.history.read(cx);
        let said = self.label(cx);
        let whole = StyleRefinement::default().size_full();
        let is_focused = self.strip_focus.is_focused(window);
        let over = self
            .strip_place(window, cx)
            .map(|place| window_over(place, history.range(), is_focused, cx));
        let has_any = over.is_some();
        div()
            .id("strip")
            .debug_selector(|| "strip".into())
            .key_context("Strip")
            .flex_none()
            .relative()
            .h(px(strip::HEIGHT))
            .mr(px(LABELS))
            .when(has_any, |d| {
                d.child(cached(&self.strip, whole, window))
                    .track_focus(&self.strip_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event, window, cx| this.hold(event, window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &StripEarlier, _, cx| this.nudge(-1, cx)))
                    .on_action(cx.listener(|this, _: &StripLater, _, cx| this.nudge(1, cx)))
                    .role(Role::Slider)
                    .aria_label(STRIP)
                    .aria_value(said)
                    .aria_description(STRIP_HELP)
                    .on_a11y_action(AccessibleAction::Increment, {
                        let later = Self::on::<()>(cx, |h, cx| h.step(1, cx));
                        move |_, window, cx| later(&(), window, cx)
                    })
                    .on_a11y_action(AccessibleAction::Decrement, {
                        let earlier = Self::on::<()>(cx, |h, cx| h.step(-1, cx));
                        move |_, window, cx| earlier(&(), window, cx)
                    })
            })
            // A tooltip would cover it while it is dragged.
            .when(has_any && self.held.is_none(), |d| {
                d.tip(|_| Some(STRIP_HELP.into()))
            })
            .children(over)
    }

    // MARK: The bar

    /// "Today 9:00 – 10:00".
    fn label(&self, cx: &App) -> String {
        let history = self.history.read(cx);
        let (range, clock) = (history.range(), &self.model.read(cx).clock);
        clock.range(range.from_ms(), range.to_ms(), history.now())
    }

    fn spans(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let [ground, chosen, rule] = look::segments(cx);
        let shown = self.history.read(cx).range().span();
        let place = |span| Span::ALL.iter().position(|s| Some(*s) == span);
        let now = place(shown);
        let all = Span::ALL.into_iter().enumerate().map(|(i, span)| {
            let is_chosen = now == Some(i);
            // Not beside the one that counts.
            let has_rule = i > 0 && !is_chosen && now != Some(i - 1);
            div()
                .id(span.name())
                .debug_selector(|| span.name().into())
                .relative()
                .w(px(78.))
                .h_full()
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .when(is_chosen, |d| d.bg(chosen))
                .when(has_rule, |d| {
                    let line = div().absolute().left_0().top(px(5.)).w(px(1.));
                    d.child(line.h(px(14.)).bg(rule))
                })
                .child(span.name())
                .role(Role::RadioButton)
                .aria_label(span.name())
                .aria_toggled(is_chosen.into())
                .on_press(Self::on(cx, move |h, cx| h.show(span, cx)))
        });
        let all: Vec<_> = all.collect();
        div()
            .id("Range")
            .flex_none()
            .h(px(24.))
            .rounded(px(6.))
            .bg(ground)
            .flex()
            .role(Role::RadioGroup)
            .aria_label("Range")
            .children(all)
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let follows = self.history.read(cx).range().follows();
        let [usual, pressed, disabled] = look::button(cx);
        let ink = cx.theme().foreground;
        let arrow = |name: &'static str, picture, is_enabled: bool| {
            let ink = if is_enabled { ink } else { ink.opacity(0.3) };
            div()
                .id(name)
                .debug_selector(move || name.into())
                .flex_none()
                .w(px(34.))
                .h(px(21.5))
                .rounded(px(5.5))
                .flex()
                .items_center()
                .justify_center()
                .bg(if is_enabled { usual } else { disabled })
                .when(is_enabled, |d| d.active(|d| d.bg(pressed)))
                .child(icon(picture, 15., ink))
                .role(Role::Button)
                .aria_label(name)
                .tip(move |_| Some(name.into()))
        };
        let earlier = arrow("Earlier", "earlier", true);
        let earlier = earlier.on_press(Self::on(cx, |h, cx| h.step(-1, cx)));
        let later = arrow("Later", "later", !follows).when(!follows, |d| {
            d.on_press(Self::on(cx, |h, cx| h.step(1, cx)))
        });
        let ground = |is_enabled: bool| if is_enabled { usual } else { disabled };
        let now = form::button("Now", !follows, cx, Self::on(cx, |h, cx| h.show_now(cx)));
        let now = now
            .bg(ground(!follows))
            .tip(|_| Some("Show the latest records and keep up with them".into()));
        // Two days with their times need the room in a small window.
        let is_small = window.viewport_size().width < px(860.);
        let open = if is_small {
            "Open…"
        } else {
            "Open Recording…"
        };
        let open = form::button(open, false, cx, |_, _, _| ());
        let open = open.bg(disabled).tip(|_| Some(LATER.into()));
        let label = self.label(cx);
        div()
            .flex_none()
            .h(px(BAR + 1.))
            .px(px(SIDE))
            .border_b_1()
            .border_color(cx.theme().border)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(self.spans(cx))
            .child(div().flex_1())
            .child(earlier)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_features(even_digits())
                    .child(label.clone())
                    .says("shown", label),
            )
            .child(later)
            .child(div().flex_1())
            .child(now)
            .child(open)
    }

    fn error(&self, cx: &mut Context<Self>) -> Option<Div> {
        let error = self.history.read(cx).error()?.clone();
        let ink = Ink::Orange.of(cx);
        let close = div()
            .id("Dismiss")
            .debug_selector(|| "Dismiss".into())
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .child("×")
            .role(Role::Button)
            .aria_label("Dismiss")
            .on_press(Self::on(cx, |h, cx| h.dismiss_error(cx)));
        let line = div()
            .flex_none()
            .px(px(SIDE))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(ink.opacity(0.12))
            .child(icon("warning", 14., ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .child(error.clone())
                    .says_itself(error),
            )
            .child(close);
        Some(line)
    }

    // MARK: Without records

    /// Nothing has ever been recorded: turns the recorder on right here. When
    /// that isn't enough, the settings say why.
    fn nothing(&self, cx: &mut Context<Self>) -> Div {
        let grey = cx.theme().muted_foreground;
        let recorder = self.recorder.read(cx);
        let status = recorder.status.as_ref();
        let is_on = status.is_some_and(|s| s.state == AgentState::Recording);
        let text = match recorder.failure() {
            Some(failure) => failure.clone(),
            None if is_on => IS_ON.into(),
            None => OFFER.into(),
        };
        let is_permanent = recorder.location == AppLocation::Permanent;
        let can_turn = recorder.can_change && is_permanent && !is_on;
        let can_turn = can_turn && status.is_some_and(|s| !s.installed);
        let is_ready = !recorder.is_busy;
        let turn_on = can_turn.then(|| {
            let press = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.recorder.update(cx, |r, cx| r.turn_on(cx));
            });
            let button = form::button(TURN_ON, is_ready, cx, press);
            button.when(is_ready, |d| d.bg(Ink::Accent.of(cx)).text_color(white()))
        });
        let settings = form::button("Recording Settings…", true, cx, {
            cx.listener(|this, _: &ClickEvent, _, cx| {
                this.model.update(cx, |m, cx| {
                    m.change(|s| s.settings_tab = SettingsTab::Recording);
                    cx.notify();
                });
                cx.defer(|cx| windows::show(Place::Settings, cx));
            })
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .text_color(grey)
            .child(icon("timeline", 49., grey.opacity(0.5)))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(NOTHING)
                    .says_itself(NOTHING),
            )
            .child(
                div()
                    .mt(px(5.))
                    .w(px(364.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .child(text.clone())
                    .says_itself(text),
            )
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .gap(px(8.))
                    .text_color(cx.theme().foreground)
                    .children(turn_on)
                    .child(settings.bg(look::button(cx)[0])),
            )
    }

    /// There is a history, but not of this time.
    fn gap(&self, cx: &mut Context<Self>) -> Option<Div> {
        let history = self.history.read(cx);
        let is_gap = history.shown()?.view.points.is_empty();
        let press = Self::on(cx, |h, cx| h.show_last(cx));
        is_gap.then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(GAP)
                        .says_itself(GAP),
                )
                .child(
                    // The gap below it is as grey as a button.
                    form::button("Go to the Last Record", true, cx, press)
                        .bg(cx.theme().background),
                )
        })
    }

    fn plots(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let whole = StyleRefinement::default().size_full();
        let below = self.graphs.read(cx).below_load();
        let marks = div()
            .absolute()
            .top(px(LEGEND))
            .left_0()
            .right(px(LABELS))
            .bottom(px(below))
            .child(self.marks.clone());
        div()
            .id("plots")
            .debug_selector(|| "plots".into())
            .relative()
            .flex_1()
            .min_h_0()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                if !event.modifiers.secondary(cx) {
                    return;
                }
                let delta = match event.delta {
                    ScrollDelta::Pixels(by) => f64::from(by.y),
                    ScrollDelta::Lines(by) => f64::from(by.y),
                };
                let factor = scroll_factor(delta, event.delta.precise());
                this.zoom(factor, event.position, window, cx);
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| {
                let factor = pinch_factor(f64::from(event.delta));
                this.zoom(factor, event.position, window, cx);
            }))
            .child(cached(&self.graphs, whole, window))
            .child(marks)
            .children(self.gap(cx))
    }
}

impl Render for Timeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = self.history.read(cx).is_empty();
        let bar = self.bar(window, cx);
        let error = self.error(cx);
        let content = if is_empty {
            self.nothing(cx)
        } else {
            div()
                .flex_1()
                .min_h_0()
                .px(px(SIDE))
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(self.plots(window, cx))
                .child(self.strip(window, cx))
        };
        window_actions(div().track_focus(&self.focus))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .line_height(px(16.))
            .children(self.follow_pointer(cx))
            .child(bar)
            .children(error)
            .child(content)
    }
}
