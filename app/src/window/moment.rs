//! The graph under the pointer: a line, and a bubble with that second's
//! figures and who was busy.
//!
//! It keeps where the pointer is, not which moment, because the graph moves
//! on under it. It lies beside the graph, not in it: a view that changes
//! takes those around it along, and the graph is expensive to draw.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_view::events::{GraphMarker, MarkerKind};
use metron_view::format::{watts, whole_percent};
use metron_view::history::SystemPoint;
use metron_view::{SystemHistory, busiest::BusyName};

use super::graph::{self, LABELS, NOW};
use crate::draw::even_digits;
use crate::icons::icon;
use crate::look;
use crate::model::Model;

const WIDTH: f32 = 220.;
/// How close, in points, the pointer must be to a mark.
const REACH: f32 = 6.;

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

    /// Hears where the pointer is.
    fn watch(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let place = |bounds, window: &mut Window, _: &mut App| {
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        };
        let listen =
            move |bounds: Bounds<Pixels>, plot: Hitbox, window: &mut Window, _: &mut App| {
                let left = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let at = || {
                        let x = f32::from(event.position.x - bounds.left());
                        (x, f32::from(bounds.size.width))
                    };
                    let pointer = plot.is_hovered(window).then(at);
                    this.update(cx, |this, cx| this.point_at(pointer, cx));
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        left.update(cx, |this, cx| this.point_at(None, cx));
                    }
                });
            };
        canvas(place, listen)
            .absolute()
            .top_0()
            .left_0()
            .right(LABELS)
            .bottom(NOW)
    }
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

fn bubble(model: &Model, moment: &SystemPoint, mark: Option<&GraphMarker>, cx: &App) -> Div {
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
}

impl Render for Moment {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = div().absolute().inset_0().child(Self::watch(cx));
        let Some((x, width)) = self.pointer else {
            return layer;
        };
        let model = self.model.read(cx);
        let start = model.now().saturating_sub(SystemHistory::SPAN_MS);
        let span = SystemHistory::SPAN_MS as f32;
        let time = start + (f64::from(x / width) * SystemHistory::SPAN_MS as f64) as u64;
        let Some(moment) = model.history.point_near(time) else {
            return layer;
        };
        let place = |time: u64| time.saturating_sub(start) as f32 / span * width;
        let markers = model.markers().markers;
        let mark = markers
            .iter()
            .map(|mark| (mark, (place(mark.time_ms) - x).abs()))
            .filter(|(_, away)| *away <= REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(mark, _)| mark);
        let at = place(moment.time_ms);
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
            bubble(model, moment, mark, cx)
                .debug_selector(|| "bubble".into())
                .absolute()
                .top(px(4.))
                .left(px(left)),
        )
    }
}
