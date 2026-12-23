//! Process starts and exits, CPU spikes, alerts, the thermal state, the app
//! in front and recordings, newest first. A click selects the process.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::{Event, EventKind};
use metron_view::Clock;
use metron_view::events::process_names;

use super::spoken::{Press, Spoken};
use super::tip::Tip;
use super::{SelectProcess, menu};
use crate::draw::{Ink, even_digits};
use crate::history::Subject;
use crate::icons::icon;
use crate::model::Model;
use crate::windows::ShowInTimeline;

/// How high they can be.
pub const HEIGHT: std::ops::RangeInclusive<f32> = 80.0..=400.0;
const NOTHING: &str = "Nothing yet. Process starts and exits, CPU spikes, alerts and app \
                       switches appear here.";
const ROW: Pixels = px(21.);

pub struct Events {
    model: Entity<Model>,
    scroll: UniformListScrollHandle,
}

impl Events {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

fn sign(kind: EventKind, cx: &App) -> Svg {
    let grey = cx.theme().muted_foreground;
    let of = |ink: Ink| ink.of(cx);
    let (name, ink) = match kind {
        EventKind::Started => ("started", of(Ink::Green)),
        EventKind::Exited => ("exited", grey),
        EventKind::Spike => ("spike", of(Ink::Orange)),
        EventKind::Alert => ("alert", of(Ink::Red)),
        EventKind::Thermal => ("thermal", of(Ink::Red)),
        EventKind::Frontmost => ("front", of(Ink::Blue)),
        EventKind::Recording => ("record", of(Ink::Red)),
        EventKind::Quit => ("quit", grey),
        EventKind::Action => ("action", grey),
    };
    // This one is drawn smaller, for the title bar.
    let side = if name == "record" { 15. } else { 12. };
    icon(name, side, ink)
}

/// The process to select: one that has ended can't be.
fn target(event: &Event) -> Option<i32> {
    let has_ended = matches!(event.kind, EventKind::Exited | EventKind::Quit);
    event.pid.filter(|_| !has_ended)
}

/// What the icon says.
fn word(kind: EventKind) -> Option<&'static str> {
    match kind {
        EventKind::Started => Some("started"),
        EventKind::Exited => Some("ended"),
        EventKind::Spike => Some("spike"),
        EventKind::Alert => Some("alert"),
        // Their texts say it.
        EventKind::Thermal
        | EventKind::Frontmost
        | EventKind::Recording
        | EventKind::Quit
        | EventKind::Action => None,
    }
}

/// "10:01:26 AM, compiler, started, alex · parent build".
fn sentence(event: &Event, clock: &Clock) -> String {
    let time = clock.time_with_seconds(event.time_ms);
    let word = word(event.kind).unwrap_or_default();
    let parts = [&time, &event.name, word, &event.detail];
    let parts = parts.into_iter().filter(|p| !p.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

/// Beside what one wants to look at more closely.
fn to_timeline(subject: Subject, cx: &App) -> Stateful<Div> {
    let title = "Show in Timeline";
    div()
        .id(title)
        .debug_selector(|| "event in timeline".into())
        .flex_none()
        .child(icon("timeline", 12., cx.theme().muted_foreground))
        .role(Role::Button)
        .aria_label(title)
        .on_press(move |_, window, cx| {
            cx.stop_propagation();
            window.dispatch_action(Box::new(ShowInTimeline(subject.clone())), cx);
        })
        .tip(move |_| Some(title.into()))
}

fn row(ix: usize, event: &Event, is_last: bool, clock: &Clock, cx: &App) -> Stateful<Div> {
    let grey = cx.theme().muted_foreground;
    let subject = Subject::Moment(event.time_ms, process_names(event));
    let is_notable = matches!(event.kind, EventKind::Spike | EventKind::Alert);
    let look_closer = is_notable.then(|| to_timeline(subject.clone(), cx));
    let pid = event
        .pid
        .map(|pid| div().text_color(grey).child(pid.to_string()));
    div()
        .id(("event", ix))
        .debug_selector(|| format!("event {ix}"))
        .w_full()
        .h(ROW)
        .pl_2()
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            let entries = vec![menu::in_timeline(subject.clone())];
            menu::native(entries).show(event.position, window, cx);
        })
        .child(
            div()
                .size_full()
                .pr_2()
                .flex()
                .items_center()
                .gap_2()
                .when(!is_last, |d| d.border_b_1().border_color(cx.theme().border))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_color(grey)
                        .child(clock.time_with_seconds(event.time_ms)),
                )
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .child(sign(event.kind, cx)),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(400.))
                        .truncate()
                        .child(event.name.clone()),
                )
                .children(pid.map(|p| p.flex_none()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(grey)
                        .child(event.detail.clone()),
                )
                .children(look_closer),
        )
        .map(|d| match target(event) {
            Some(_) => d.role(Role::Button).aria_label(sentence(event, clock)),
            None => d.role(Role::Label).aria_value(sentence(event, clock)),
        })
        .when_some(target(event), |d, pid| {
            d.on_press(move |_, window, cx| {
                window.dispatch_action(Box::new(SelectProcess(pid)), cx);
            })
        })
}

impl Render for Events {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.model.read(cx).events.entries().len();
        let grey = cx.theme().muted_foreground;
        let head = div()
            .flex_none()
            .h(px(22.))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Events")
                    .heads("Events"),
            )
            .child(
                div()
                    .text_color(grey)
                    .child(count.to_string())
                    .says("count", format!("{count} events")),
            );
        let body = if count == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .px_4()
                .text_color(grey)
                .child(NOTHING)
                .says_itself(NOTHING)
                .into_any_element()
        } else {
            let model = self.model.clone();
            uniform_list("events", count, move |range, _, cx| {
                let model = model.read(cx);
                let entries = model.events.entries();
                let newest_first = range.filter_map(|ix| {
                    let entry = entries.get(entries.len().checked_sub(ix + 1)?)?;
                    let is_last = ix + 1 == entries.len();
                    Some(row(ix, &entry.event, is_last, &model.clock, cx))
                });
                newest_first.collect::<Vec<_>>()
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };
        div()
            .debug_selector(|| "events list".into())
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(10.))
            .line_height(px(13.))
            .whitespace_nowrap()
            .font_features(even_digits())
            .child(head)
            .child(body)
    }
}
