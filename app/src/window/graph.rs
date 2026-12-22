//! The last five minutes: total CPU with a light fill, every tier's load,
//! memory pressure (dotted) and pinned names (dashed). The legend shows the
//! newest figures, a thin rule marks a sudden spike.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_view::SystemHistory;
use metron_view::events::{GraphMarkers, MarkerKind};
use metron_view::history::SystemPoint;

use crate::draw::{Ink, Line, even_digits, lines, paint_line, points};
use crate::look;
use crate::model::Model;

/// Room for the labels, right of the plot and below it.
const LABELS: Pixels = px(32.);
const NOW: Pixels = px(18.);

const DOTTED: &[Pixels] = &[px(2.), px(2.)];
const DASHED: &[Pixels] = &[px(5.), px(3.)];
const MINUTE: &[Pixels] = &[px(2.), px(3.)];

pub struct Graph(Entity<Model>);

const SPAN: u64 = SystemHistory::SPAN_MS;
const MINUTES: u64 = SPAN / 60_000;

struct Series {
    label: String,
    now: Option<f64>,
    line: Line,
}

impl Graph {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self(model)
    }

    /// The lines, and the figure at the upper edge.
    fn series(&self, cx: &App) -> (Vec<Series>, f64) {
        let model = self.0.read(cx);
        let moments = model.history.points();
        let pinned = &model.settings().pinned;
        // Pinned processes can use several cores.
        let peak = moments
            .iter()
            .flat_map(|m| &m.pinned_cpu_pct)
            .filter(|(name, _)| pinned.contains(*name))
            .fold(100.0, |top, (_, cpu)| cpu.max(top));
        let top = (peak / 100.0).ceil() * 100.0;
        let make = |label: &str, color: Hsla, value: &dyn Fn(&SystemPoint) -> Option<f64>| {
            let values = moments.iter().filter_map(|m| Some((m.time_ms, value(m)?)));
            Series {
                label: label.into(),
                now: moments.back().and_then(value),
                line: Line::new(points(values, model.now(), SPAN, top), color),
            }
        };
        let ink = cx.theme().foreground;
        let mut total = make("CPU", ink, &|m| Some(m.cpu_pct));
        (total.line.width, total.line.fill) = (2.0, Some(ink.opacity(0.08)));
        let mut all = vec![total];
        for (i, tier) in model.history.tier_names().iter().enumerate() {
            let color = Ink::tier(i).of(cx);
            all.push(make(tier, color, &|m| m.tier_load_pct.get(i).copied()));
        }
        let mut pressure = make("Memory pressure", Ink::Purple.of(cx), &|m| {
            m.memory_pressure_pct
        });
        pressure.line.dash = DOTTED;
        if moments.iter().any(|m| m.memory_pressure_pct.is_some()) {
            all.push(pressure);
        }
        for (i, name) in pinned.iter().enumerate() {
            let ink = [Ink::Orange, Ink::Pink, Ink::Brown, Ink::Indigo][i % 4];
            let mut pinned = make(name, ink.of(cx), &|m| m.pinned_cpu_pct.get(name).copied());
            pinned.line.dash = DASHED;
            all.push(pinned);
        }
        (all, top)
    }
}

fn legend(series: &[Series], cx: &App) -> Div {
    let column = || div().flex().flex_col().gap(px(1.)).line_height(px(13.));
    let swatches = series.iter().map(|s| {
        let mut swatch = s.line.clone();
        (swatch.points, swatch.fill) = (vec![(0.0, 0.5), (1.0, 0.5)], None);
        div()
            .h(px(13.))
            .flex()
            .items_center()
            .child(lines(vec![swatch]).w(px(14.)).h(px(8.)))
    });
    let names = series.iter().map(|s| div().child(s.label.clone()));
    let figures = series.iter().map(|s| {
        let text = s.now.map_or("—".into(), |v| format!("{v:.0}%"));
        div().flex().justify_end().child(text)
    });
    div()
        .absolute()
        .top(px(6.))
        .left(px(6.))
        .flex()
        .gap(px(6.))
        .px(px(7.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(look::legend(cx))
        .text_size(px(10.))
        .whitespace_nowrap()
        .font_features(even_digits())
        .child(column().children(swatches))
        .child(column().children(names))
        .child(column().children(figures))
}

impl Render for Graph {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (series, top) = self.series(cx);
        let model = self.0.read(cx);
        let (grey, rule) = (cx.theme().muted_foreground, look::chart_rule(cx));
        let legend = legend(&series, cx);
        let shown: Vec<Line> = series.into_iter().map(|s| s.line).collect();
        let scale: Vec<f64> = (1..=(top / 50.0) as usize)
            .map(|half| half as f64 * 50.0)
            .filter(|v| top <= 200.0 || *v == 50.0 || v % 100.0 == 50.0)
            .collect();
        let heights: Vec<f32> = scale.iter().map(|v| 1.0 - (v / top) as f32).collect();
        let window_ms = (model.now().saturating_sub(SPAN), model.now());
        let events = model.events.entries().iter().map(|e| &e.event);
        let marks = GraphMarkers::new(window_ms, events, &[], 1000).markers;
        let marked: Vec<(f32, Hsla)> = marks
            .iter()
            .map(|mark| {
                let ink = match mark.kind {
                    MarkerKind::Spike => Ink::Orange,
                    MarkerKind::Alert => Ink::Red,
                };
                let at = (mark.time_ms - window_ms.0) as f32 / SPAN as f32;
                (at, ink.of(cx).opacity(0.5))
            })
            .collect();
        let plot = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for part in heights {
                    let y = bounds.top() + bounds.size.height * part - px(0.5);
                    let line =
                        Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
                    window.paint_quad(fill(line, rule));
                }
                for minute in 1..MINUTES {
                    let x = minute as f32 / MINUTES as f32;
                    let line = Line {
                        width: 0.75,
                        dash: MINUTE,
                        ..Line::new(vec![(x, 1.0), (x, 0.0)], rule)
                    };
                    paint_line(&line, bounds, window);
                }
                shown.iter().for_each(|l| paint_line(l, bounds, window));
                for (x, color) in marked {
                    let left = bounds.left() + bounds.size.width * x - px(0.5);
                    let line =
                        Bounds::new(point(left, bounds.top()), size(px(1.), bounds.size.height));
                    window.paint_quad(fill(line, color));
                }
            },
        );
        let label = |text: String| {
            div()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(grey)
                .whitespace_nowrap()
                .child(text)
        };
        // Beside the plot, each centred on its line.
        let labels = div().absolute().top_0().right_0().bottom(NOW).w(LABELS);
        let labels = labels.children(scale.iter().map(|v| {
            label(format!("{v:.0}%"))
                .absolute()
                .left(px(4.))
                .top(relative(1.0 - (v / top) as f32))
                .mt(px(-6.))
        }));
        div()
            .size_full()
            .relative()
            .child(plot.absolute().top_0().left_0().right(LABELS).bottom(NOW))
            .child(labels)
            .child(
                label("now".into())
                    .absolute()
                    .bottom_0()
                    .right(LABELS + px(4.)),
            )
            .when(model.snapshot.is_some(), |d| d.child(legend))
    }
}
