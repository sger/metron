//! Everything that was recorded as one small graph under the others, with a
//! window over the part they show.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::history::{Mean, ViewPoint};
use metron_view::TimelineRange;
use metron_view::timeline::{Span, StripPlace, is_by_the_hour};

use super::graphs::LABELS;
use crate::draw::Ink;
use crate::history::{History, Overview, Read};
use crate::look;
use crate::model::Model;

pub const HEIGHT: f32 = 30.;

/// Where times are in it, in this window.
pub fn place(overview: &Overview, window: &Window) -> StripPlace {
    let width = f32::from(window.viewport_size().width) - super::SIDE * 2. - LABELS;
    StripPlace {
        from_ms: overview.from_ms,
        to_ms: overview.to_ms,
        width: f64::from(width.max(0.)),
    }
}

/// The graph itself. It depends only on what was read, so moving the window
/// doesn't draw it again.
pub struct Strip {
    model: Entity<Model>,
    history: Entity<History>,
    /// How often it was drawn.
    #[cfg(test)]
    pub drawn: usize,
}

impl Strip {
    pub fn new(model: Entity<Model>, history: Entity<History>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&history, |_, _, read, cx| {
            if *read == Read::Strip {
                cx.notify();
            }
        })
        .detach();
        Self {
            model,
            history,
            #[cfg(test)]
            drawn: 0,
        }
    }
}

/// Everything below a figure's line, one shape for each stretch between two
/// gaps.
fn areas(overview: &Overview, place: StripPlace, value: fn(&Mean) -> f64) -> Vec<Vec<(f32, f32)>> {
    let point = |p: &ViewPoint| {
        let high = (value(&p.cpu_pct) / overview.top).clamp(0., 1.) as f32;
        (place.x(p.time_ms) as f32, HEIGHT * (1. - high))
    };
    let stretches = overview.view.points.chunk_by(|a, b| a.segment == b.segment);
    stretches.map(|s| s.iter().map(point).collect()).collect()
}

fn paint_area(points: &[(f32, f32)], color: Hsla, origin: Point<Pixels>, window: &mut Window) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let at = |x: f32, y: f32| origin + point(px(x), px(y));
    let mut path = PathBuilder::fill();
    path.move_to(at(first.0, HEIGHT));
    points.iter().for_each(|&(x, y)| path.line_to(at(x, y)));
    path.line_to(at(last.0, HEIGHT));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let ink = cx.theme().foreground;
        let ground = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .rounded(px(4.))
            .bg(ink.opacity(0.04));
        let Some(overview) = self.history.read(cx).overview() else {
            return ground;
        };
        let place = place(overview, window);
        let gaps: Vec<(f32, f32)> = overview
            .view
            .gaps
            .iter()
            .map(|gap| (place.x(gap.from_ms) as f32, place.x(gap.to_ms) as f32))
            .collect();
        let peaks = areas(overview, place, |cpu| cpu.max);
        let load = areas(overview, place, |cpu| cpu.avg);
        let gap = look::gap();
        let graph = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for &(from, to) in &gaps {
                    let corner = bounds.origin + point(px(from), px(0.));
                    let room = size(px(to - from), bounds.size.height);
                    window.paint_quad(fill(Bounds::new(corner, room), gap));
                }
                for (areas, alpha) in [(&peaks, 0.18), (&load, 0.45)] {
                    for area in areas {
                        paint_area(area, ink.opacity(alpha), bounds.origin, window);
                    }
                }
            },
        );
        // Midnights with room for their name. In a month a weekday alone
        // doesn't say which.
        let clock = &self.model.read(cx).clock;
        let (from, to) = (overview.from_ms, overview.to_ms);
        let days: Vec<(u64, String)> = if is_by_the_hour(to - from) {
            clock.axis(from, to)
        } else if place.ms(30.) < Span::Day.ms() as i64 {
            let days = clock.days(from, to).into_iter();
            days.map(|day| (day, clock.weekday(day).to_owned()))
                .collect()
        } else {
            vec![]
        };
        let days = days.into_iter().filter_map(|(day, name)| {
            let x = place.x(day);
            let name = div()
                .absolute()
                .top(px(1.))
                .left(px(4.))
                .text_size(px(9.))
                .line_height(px(12.))
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .child(name);
            let line = div()
                .absolute()
                .top_0()
                .left(px(x as f32))
                .w(px(1.))
                .h_full()
                .bg(look::chart_rule(cx));
            (place.width - x > 30.).then(|| line.child(name))
        });
        ground.child(graph.absolute().inset_0()).children(days)
    }
}

/// The bright window over what the graphs show.
pub fn window_over(place: StripPlace, range: &TimelineRange, is_focused: bool, cx: &App) -> Div {
    let (low, high) = place.window(range);
    let (low, high, width) = (low as f32, high as f32, place.width as f32);
    let accent = Ink::Accent.of(cx);
    let shade = || {
        let shade = div().absolute().top_0().h_full();
        shade.bg(cx.theme().background.opacity(0.55))
    };
    let handle = || {
        let handle = div().absolute().top(px((HEIGHT - 12.) / 2.));
        handle.w(px(3.)).h(px(12.)).rounded_full().bg(accent)
    };
    let edge = px(if is_focused { 2.5 } else { 1.5 });
    let frame = div()
        .debug_selector(|| "strip window".into())
        .absolute()
        .top_0()
        .left(px(low))
        .w(px(high - low))
        .h_full()
        .rounded(px(4.))
        .bg(accent.opacity(0.12))
        .border(edge)
        .border_color(accent);
    div()
        .absolute()
        .inset_0()
        .child(shade().left_0().w(px(low)))
        .child(shade().left(px(high)).w(px((width - high).max(0.))))
        .child(frame)
        .when(high - low >= 30., |d| {
            d.child(handle().left(px(low + 4.)))
                .child(handle().left(px(high - 7.)))
        })
}
