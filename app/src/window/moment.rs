//! The graph under the pointer: a line, and a bubble with that second's
//! figures and who was busy.
//!
//! It keeps where the pointer is, not which moment, because the graph moves
//! on under it. It lies beside the graph, not in it: a view that changes
//! takes those around it along, and the graph is expensive to draw.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_view::events::{GraphMarker, MarkerKind};
use metron_view::format::{watts, whole_percent};
use metron_view::history::SystemPoint;
use metron_view::{SystemHistory, busiest::BusyName};

use super::graph::{self, LABELS, NOW};
use crate::draw::even_digits;
use crate::history::Subject;
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::windows::{self, ShowInTimeline};

const WIDTH: f32 = 220.;
/// How close, in points, the pointer must be to a mark.
const REACH: f32 = 6.;
const OPENS: &str = "Click to open in the Timeline";

pub struct Moment {
    model: Entity<Model>,
    /// Points from the plot's left edge, and how wide that is.
    pointer: Option<(f32, f32)>,
}

impl Moment {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this, _, cx| {
            if this.pointer.is_some() {
                cx.notify();
            }
        })
        .detach();
        Self {
            model,
            pointer: None,
        }
    }

    fn point_at(&mut self, pointer: Option<(f32, f32)>, cx: &mut Context<Self>) {
        if self.pointer != pointer {
            self.pointer = pointer;
            cx.notify();
        }
    }
}

/// Which moment and which mark are at the pointer.
struct Under<'a> {
    moment: &'a SystemPoint,
    mark: Option<&'a GraphMarker>,
    /// The moment's place, from the plot's left edge.
    at: f32,
}

impl Under<'_> {
    /// A mark near the pointer wins, and brings its processes.
    fn subject(&self) -> Subject {
        match self.mark {
            Some(mark) => Subject::Moment(mark.time_ms, mark.names.clone()),
            None => Subject::Moment(self.moment.time_ms, vec![]),
        }
    }
}

fn under<'a>(
    model: &'a Model,
    markers: &'a [GraphMarker],
    (x, width): (f32, f32),
) -> Option<Under<'a>> {
    let start = model.now().saturating_sub(SystemHistory::SPAN_MS);
    let span = SystemHistory::SPAN_MS as f32;
    let time = start + (f64::from(x / width) * SystemHistory::SPAN_MS as f64) as u64;
    let moment = model.history.point_near(time)?;
    let place = |time: u64| time.saturating_sub(start) as f32 / span * width;
    let mark = markers
        .iter()
        .map(|mark| (mark, (place(mark.time_ms) - x).abs()))
        .filter(|(_, away)| *away <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(mark, _)| mark);
    Some(Under {
        moment,
        mark,
        at: place(moment.time_ms),
    })
}

/// Tells where the pointer is over this element, from its left edge, and how
/// wide it is.
pub fn follow_pointer(tell: impl Fn(Option<(f32, f32)>, &mut App) + 'static) -> Canvas<Hitbox> {
    let tell = Rc::new(tell);
    let place = |bounds, window: &mut Window, _: &mut App| {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    };
    let listen = move |bounds: Bounds<Pixels>, plot: Hitbox, window: &mut Window, _: &mut App| {
        let left = Rc::clone(&tell);
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let at = || {
                let x = f32::from(event.position.x - bounds.left());
                (x, f32::from(bounds.size.width))
            };
            tell(plot.is_hovered(window).then(at), cx);
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                left(None, cx);
            }
        });
    };
    canvas(place, listen)
}

/// "CPU 44% · Super 78% · GPU 30%". It wraps between figures only.
fn figures(moment: &SystemPoint, tiers: &[String]) -> String {
    let tiers = tiers.iter().zip(&moment.tier_load_pct);
    let tiers = tiers.map(|(name, load)| format!("{name} {}", whole_percent(*load)));
    let gpu = moment.gpu_pct.map(|p| format!("GPU {}", whole_percent(p)));
    let parts: Vec<String> = std::iter::once(format!("CPU {}", whole_percent(moment.cpu_pct)))
        .chain(tiers)
        .chain(gpu)
        .map(|part| part.replace(' ', "\u{A0}"))
        .collect();
    parts.join(" · ")
}

fn bubble(model: &Model, under: &Under, can_open: bool, cx: &App) -> Div {
    let Under { moment, mark, .. } = *under;
    let grey = cx.theme().muted_foreground;
    let time = model.clock.time_with_seconds(moment.time_ms);
    let head = div()
        .flex()
        .justify_between()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(time))
        .children(
            moment
                .chip_w
                .map(|w| div().text_color(grey).child(watts(w))),
        );
    let mark = mark.map(|mark| {
        let ink = graph::mark(mark.kind).of(cx);
        let name = match mark.kind {
            MarkerKind::Spike => "spike",
            MarkerKind::Alert => "alert",
        };
        div()
            .flex()
            .gap(px(6.))
            .text_color(ink)
            .child(icon(name, 12., ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .child(mark.detail.clone()),
            )
    });
    let busy = |b: &BusyName| {
        let name = if b.count > 1 {
            format!("{} ({})", b.name, b.count)
        } else {
            b.name.clone()
        };
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(name),
            )
            .child(div().flex_none().child(b.load()))
    };
    let busiest = (!moment.busiest.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .children(moment.busiest.iter().map(busy))
    });
    div()
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .gap_1()
        .px_2()
        .py_1p5()
        .rounded(px(6.))
        .bg(look::legend(cx))
        .text_size(px(10.))
        .line_height(px(13.))
        .font_features(even_digits())
        .child(head)
        .children(mark)
        .child(
            div()
                .text_color(grey)
                .line_clamp(2)
                .child(figures(moment, model.history.tier_names())),
        )
        .children(busiest)
        .children(can_open.then(|| div().text_color(grey).child(OPENS)))
}

impl Render for Moment {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let watch = follow_pointer(move |at, cx| this.update(cx, |this, cx| this.point_at(at, cx)));
        let watch = watch.absolute().top_0().left_0();
        let layer = div()
            .absolute()
            .inset_0()
            .child(watch.right(LABELS).bottom(NOW));
        let Some(pointer) = self.pointer else {
            return layer;
        };
        let (_, width) = pointer;
        // Without the recorder the Timeline has nothing of now.
        let can_open = windows::records(cx);
        let layer = layer.children(can_open.then(|| {
            let press = cx.listener(move |this, _: &ClickEvent, window, cx| {
                let model = this.model.read(cx);
                let markers = model.markers().markers;
                let under = this.pointer.and_then(|at| under(model, &markers, at));
                if let Some(subject) = under.map(|u| u.subject()) {
                    window.dispatch_action(Box::new(ShowInTimeline(subject)), cx);
                }
            });
            let plot = div().id("open").absolute().top_0().left_0();
            plot.right(LABELS).bottom(NOW).on_click(press)
        }));
        let model = self.model.read(cx);
        let markers = model.markers().markers;
        let Some(under) = under(model, &markers, pointer) else {
            return layer;
        };
        let at = under.at;
        let whole = width + f32::from(LABELS);
        let left = if at + 8. + WIDTH > whole {
            (at - 8. - WIDTH).max(0.)
        } else {
            at + 8.
        };
        let line = div()
            .absolute()
            .top_0()
            .bottom(NOW)
            .left(px(at))
            .w(px(1.))
            .bg(cx.theme().muted_foreground);
        layer.child(line).child(
            bubble(model, &under, can_open, cx)
                .debug_selector(|| "bubble".into())
                .absolute()
                .top(px(4.))
                .left(px(left)),
        )
    }
}
