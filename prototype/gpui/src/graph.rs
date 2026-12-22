//! The last five minutes: total CPU with a light fill, every tier's load,
//! memory pressure (dotted) and pinned names (dashed). The legend shows the
//! newest figures, a thin rule marks a sudden spike.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::draw::{Ink, Line, even_digits, lines, paint_line, points};
use crate::look;
use crate::model::{GRAPH_S, Model, Moment};

/// Room for the labels, right of the plot and below it.
const LABELS: Pixels = px(32.);
const NOW: Pixels = px(18.);

const DOTTED: &[Pixels] = &[px(2.), px(2.)];
const DASHED: &[Pixels] = &[px(5.), px(3.)];
const MINUTE: &[Pixels] = &[px(2.), px(3.)];

pub struct Graph(pub Entity<Model>);

struct Series {
    label: String,
    now: Option<f64>,
    line: Line,
}

impl Graph {
    /// The lines, and the figure at the upper edge.
    fn series(&self, cx: &App) -> (Vec<Series>, f64) {
        let model = self.0.read(cx);
        let Some(s) = &model.snapshot else {
            return (vec![], 100.0);
        };
        let of = |m: &Moment, name: &str| m.pinned.iter().find(|p| p.0 == name).map(|p| p.1);
        // Pinned processes can use several cores.
        let peak = model
            .moments
            .iter()
            .flat_map(|m| &m.pinned)
            .filter(|p| model.query.pinned.contains(&p.0))
            .fold(100.0, |top, p| p.1.max(top));
        let top = (peak / 100.0).ceil() * 100.0;
        let make = |label: &str, color: Hsla, value: &dyn Fn(&Moment) -> Option<f64>| {
            let values = model
                .moments
                .iter()
                .filter_map(|m| Some((m.at_ms, value(m)?)));
            Series {
                label: label.into(),
                now: model.moments.back().and_then(value),
                line: Line::new(points(values, model.now(), GRAPH_S * 1000, top), color),
            }
        };
        let ink = cx.theme().foreground;
        let mut total = make("CPU", ink, &|m| Some(m.cpu));
        (total.line.width, total.line.fill) = (2.0, Some(ink.opacity(0.08)));
        let mut all = vec![total];
        for (i, tier) in s.tiers.iter().enumerate() {
            let color = Ink::tier(tier.index).of(cx);
            all.push(make(&tier.name, color, &|m| m.tiers.get(i).copied()));
        }
        let mut pressure = make("Memory pressure", Ink::Purple.of(cx), &|m| m.pressure);
        pressure.line.dash = DOTTED;
        if pressure.now.is_some() {
            all.push(pressure);
        }
        for (i, name) in model.query.pinned.iter().enumerate() {
            let ink = [Ink::Orange, Ink::Pink, Ink::Brown, Ink::Indigo][i % 4];
            let mut pinned = make(name, ink.of(cx), &|m| of(m, name));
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
        let marks: Vec<f64> = (1..=(top / 50.0) as usize)
            .map(|half| half as f64 * 50.0)
            .filter(|v| top <= 200.0 || *v == 50.0 || v % 100.0 == 50.0)
            .collect();
        let heights: Vec<f32> = marks.iter().map(|v| 1.0 - (v / top) as f32).collect();
        let now = model.now();
        let spikes: Vec<f32> = model
            .spikes
            .iter()
            .map(|at| 1.0 - (now - at) as f32 / (GRAPH_S * 1000) as f32)
            .collect();
        let spike = Ink::Orange.of(cx).opacity(0.5);
        let plot = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for part in heights {
                    let y = bounds.top() + bounds.size.height * part - px(0.5);
                    let line =
                        Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
                    window.paint_quad(fill(line, rule));
                }
                for minute in 1..GRAPH_S / 60 {
                    let x = (minute * 60) as f32 / GRAPH_S as f32;
                    let line = Line {
                        width: 0.75,
                        dash: MINUTE,
                        ..Line::new(vec![(x, 1.0), (x, 0.0)], rule)
                    };
                    paint_line(&line, bounds, window);
                }
                shown.iter().for_each(|l| paint_line(l, bounds, window));
                for x in spikes {
                    let left = bounds.left() + bounds.size.width * x - px(0.5);
                    let line =
                        Bounds::new(point(left, bounds.top()), size(px(1.), bounds.size.height));
                    window.paint_quad(fill(line, spike));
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
        let scale = div().absolute().top_0().right_0().bottom(NOW).w(LABELS);
        let scale = scale.children(marks.iter().map(|v| {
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
            .child(scale)
            .child(
                label("now".into())
                    .absolute()
                    .bottom_0()
                    .right(LABELS + px(4.)),
            )
            .when(model.snapshot.is_some(), |d| d.child(legend))
    }
}
