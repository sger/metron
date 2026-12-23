//! What a mark means, when the pointer is near it. It lies beside the graphs,
//! not in them, so moving the pointer never draws those again.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_view::events::{GraphMarker, MarkerKind};
use metron_view::timeline::Span;

use super::graphs::{Graphs, share};
use crate::draw::even_digits;
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::window::graph;
use crate::window::moment::follow_pointer;

const WIDTH: f32 = 240.;
/// How close, in points, the pointer must be to a mark.
const REACH: f32 = 6.;

pub struct Marks {
    model: Entity<Model>,
    graphs: Entity<Graphs>,
    /// The mark near the pointer, its place, and how wide the plot is.
    near: Option<(GraphMarker, f32, f32)>,
}

impl Marks {
    pub fn new(model: Entity<Model>, graphs: Entity<Graphs>, cx: &mut Context<Self>) -> Self {
        // The graph moves on under the pointer.
        cx.observe(&graphs, |this, _, cx| {
            if let Some((_, x, width)) = this.near.take() {
                this.point_at(Some((x, width)), cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            model,
            graphs,
            near: None,
        }
    }

    fn point_at(&mut self, pointer: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let graphs = self.graphs.read(cx);
        let near = pointer.zip(graphs.range()).and_then(|((x, width), range)| {
            let marks = graphs.marks.iter();
            let marks = marks.map(|m| (m, share(range, m.time_ms) * width));
            let near = marks.filter(|(_, at)| (at - x).abs() <= REACH);
            let near = near.min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()));
            near.map(|(mark, at)| (mark.clone(), at, width))
        });
        if self.near != near {
            self.near = near;
            cx.notify();
        }
    }
}

fn bubble(mark: &GraphMarker, time: String, cx: &App) -> Div {
    let ink = graph::mark(mark.kind).of(cx);
    let (picture, title) = match mark.kind {
        MarkerKind::Spike => ("spike", "CPU spike"),
        MarkerKind::Alert => ("alert", "Alert"),
    };
    div()
        .max_w(px(WIDTH))
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(7.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(look::legend(cx))
        .text_size(px(10.))
        .line_height(px(13.))
        .font_features(even_digits())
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

impl Render for Marks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let watch = follow_pointer(move |at, cx| this.update(cx, |this, cx| this.point_at(at, cx)));
        let layer = div().size_full().relative().child(watch.size_full());
        let Some((mark, at, width)) = &self.near else {
            return layer;
        };
        let clock = &self.model.read(cx).clock;
        let range = self.graphs.read(cx).range();
        let is_long = range.is_some_and(|r| r.length_ms() > Span::Day.ms());
        let mut time = clock.time_with_seconds(mark.time_ms);
        if is_long {
            time = format!("{} at {time}", clock.date(mark.time_ms));
        }
        let bubble = bubble(mark, time, cx)
            .debug_selector(|| "bubble".into())
            .absolute()
            .top(px(4.));
        layer.child(if at + 6. + WIDTH > *width {
            bubble.right(px(width - at + 6.))
        } else {
            bubble.left(px(at + 6.))
        })
    }
}
