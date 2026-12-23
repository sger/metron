//! The recorded load with its peaks, tiers and memory pressure, and the
//! chip's power below it, on one time axis. Drawn only when something new was
//! read: what follows the pointer lies beside it.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_model::history::{Mean, View, ViewPoint};
use metron_view::events::GraphMarker;
use metron_view::format::whole_percent;
use metron_view::timeline::watts_top;
use metron_view::{GraphMarkers, TimelineRange};

use crate::draw::{Ink, Line, Points, paint_line};
use crate::history::{History, Read};
use crate::look;
use crate::model::Model;
use crate::window::graph;
use crate::window::spoken::Spoken;

/// The names of the lines, and the room below them.
pub const LEGEND: f32 = 24.;
/// Right of the plots.
pub const LABELS: f32 = 44.;
/// The times below the lowest plot.
const TIMES: f32 = 17.;
/// The power graph with its times, and the room above it.
const POWER: f32 = 64.;
const GAP: f32 = 4.;

const HINT: &str = if cfg!(target_os = "macos") {
    "⌘-scroll to zoom"
} else {
    "Ctrl-scroll to zoom"
};
const DOTTED: &[Pixels] = &[px(2.), px(2.)];
const TICK: &[Pixels] = &[px(2.), px(3.)];

/// One stretch between two gaps: the place in time, the average and the peak.
type Stretch = Vec<(f32, f32, f32)>;

/// A figure over the whole range.
struct Curve {
    stretches: Vec<Stretch>,
}

impl Curve {
    fn new(
        (view, range): (&View, &TimelineRange),
        top: f64,
        value: impl Fn(&ViewPoint) -> Option<Mean>,
    ) -> Self {
        let high = |v: f64| (v / top).clamp(0., 1.) as f32;
        let point = |p: &ViewPoint| {
            let mean = value(p)?;
            Some((share(range, p.time_ms), high(mean.avg), high(mean.max)))
        };
        let stretches = view.points.chunk_by(|a, b| a.segment == b.segment);
        let stretches = stretches.map(|s| s.iter().filter_map(point).collect::<Stretch>());
        Self {
            stretches: stretches.filter(|s| !s.is_empty()).collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.stretches.is_empty()
    }

    fn paint(&self, line: &Line, bounds: Bounds<Pixels>, window: &mut Window) {
        for stretch in &self.stretches {
            if let [(x, y, _)] = stretch[..] {
                // Alone between two gaps, a line wouldn't show it.
                let side = px(3.);
                let at = bounds.origin + place(bounds.size, x, y) - point(side / 2., side / 2.);
                let dot = fill(Bounds::new(at, size(side, side)), line.color);
                window.paint_quad(dot.corner_radii(side / 2.));
                continue;
            }
            let points: Points = stretch.iter().map(|&(x, y, _)| (x, y)).collect();
            let line = Line {
                points,
                ..line.clone()
            };
            paint_line(&line, bounds, window);
        }
    }

    /// From the average up to the peak: short spikes stay visible however
    /// much time one point covers.
    fn paint_peaks(&self, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
        for stretch in self.stretches.iter().filter(|s| s.len() > 1) {
            if stretch.iter().all(|(_, low, high)| high - low < 0.002) {
                continue;
            }
            let at = |x, y| bounds.origin + place(bounds.size, x, y);
            let mut path = PathBuilder::fill();
            path.move_to(at(stretch[0].0, stretch[0].2));
            stretch[1..]
                .iter()
                .for_each(|&(x, _, high)| path.line_to(at(x, high)));
            let back = stretch.iter().rev();
            back.for_each(|&(x, low, _)| path.line_to(at(x, low)));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    }
}

fn place(room: Size<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    point(room.width * x, room.height * (1. - y))
}

/// Where a time is, from the left edge (0) to the right one (1).
pub fn share(range: &TimelineRange, time_ms: u64) -> f32 {
    let time = time_ms.clamp(range.from_ms(), range.to_ms());
    ((time - range.from_ms()) as f64 / range.length_ms() as f64) as f32
}

/// What was read, ready to be drawn.
struct Curves {
    range: TimelineRange,
    gaps: Vec<(f32, f32)>,
    total: Curve,
    tiers: Vec<(String, Curve)>,
    pressure: Curve,
    power: Curve,
    /// The figure at the top of the power graph.
    watts: f64,
    /// For screen readers.
    summary: String,
}

impl Curves {
    fn new(view: &View, range: TimelineRange) -> Self {
        let of = (view, &range);
        let peak = |value: fn(&ViewPoint) -> Option<Mean>| {
            let peaks = view.points.iter().filter_map(value).map(|m| m.max);
            peaks.fold(0., f64::max)
        };
        let watts = watts_top(peak(|p| p.chip_w));
        let tier = |(i, name): (usize, &String)| {
            let curve = Curve::new(of, 100., |p| p.tiers.get(i).copied());
            (name.clone(), curve)
        };
        let sum: f64 = view.points.iter().map(|p| p.cpu_pct.avg).sum();
        let summary = if view.points.is_empty() {
            "nothing was recorded".to_owned()
        } else {
            let usual = whole_percent(sum / view.points.len() as f64);
            let most = whole_percent(peak(|p| Some(p.cpu_pct)));
            format!("CPU {usual} on average, at most {most}")
        };
        let gap = |&(from, to): &(u64, u64)| (share(&range, from), share(&range, to));
        Self {
            gaps: view.gaps.iter().map(gap).collect(),
            total: Curve::new(of, 100., |p| Some(p.cpu_pct)),
            tiers: view.tiers.iter().enumerate().map(tier).collect(),
            pressure: Curve::new(of, 100., |p| p.pressure_pct),
            power: Curve::new(of, watts, |p| p.chip_w),
            watts,
            summary,
            range,
        }
    }
}

pub struct Graphs {
    model: Entity<Model>,
    curves: Option<Rc<Curves>>,
    pub marks: Rc<[GraphMarker]>,
    /// How often it was drawn.
    #[cfg(test)]
    pub drawn: usize,
}

impl Graphs {
    pub fn new(model: Entity<Model>, history: &Entity<History>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(history, |this, history, read, cx| {
            if *read == Read::Graphs {
                this.take(&history, cx);
            }
        })
        .detach();
        let mut graphs = Self {
            model,
            curves: None,
            marks: Rc::new([]),
            #[cfg(test)]
            drawn: 0,
        };
        graphs.take(history, cx);
        graphs
    }

    fn take(&mut self, history: &Entity<History>, cx: &mut Context<Self>) {
        let Some(shown) = history.read(cx).shown() else {
            return;
        };
        let (view, range) = (&shown.view, shown.range);
        let window = (range.from_ms(), range.to_ms());
        // Marks closer than three points or so become one.
        let group = range.length_ms() / 300;
        let marks = GraphMarkers::new(window, view.events.iter(), &[], group);
        self.marks = marks.markers.into();
        self.curves = Some(Rc::new(Curves::new(view, range)));
        cx.notify();
    }

    /// The range that is drawn.
    pub fn range(&self) -> Option<&TimelineRange> {
        Some(&self.curves.as_ref()?.range)
    }

    /// How far the load graph ends above the lower edge.
    pub fn below_load(&self) -> f32 {
        match &self.curves {
            Some(curves) if !curves.power.is_empty() => POWER + GAP,
            _ => TIMES,
        }
    }
}

fn legend(curves: &Curves, cx: &App) -> Div {
    let grey = cx.theme().muted_foreground;
    let item = |name: &str, color: Hsla, dash: &'static [Pixels]| {
        let line = Line {
            width: 2.,
            dash,
            ..Line::new(vec![(0., 0.5), (1., 0.5)], color)
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(crate::draw::lines(vec![line]).w(px(14.)).h(px(2.)))
            .child(name.to_owned())
    };
    let mut items = vec![item("CPU", cx.theme().foreground, &[])];
    for (i, (name, _)) in curves.tiers.iter().enumerate() {
        items.push(item(name, Ink::tier(i).of(cx), &[]));
    }
    if !curves.pressure.is_empty() {
        items.push(item("Memory pressure", Ink::Purple.of(cx), DOTTED));
    }
    if !curves.power.is_empty() {
        items.push(item("Chip power", Ink::Orange.of(cx), &[]));
    }
    div()
        .h(px(LEGEND - GAP))
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(10.))
        .text_color(grey)
        .whitespace_nowrap()
        .overflow_hidden()
        .children(items)
        .child(div().flex_1())
        .child(
            div()
                .text_color(cx.theme().foreground.opacity(0.26))
                .child(HINT)
                .says_itself(HINT),
        )
}

/// The lines of a plot, straight across and at the times of the axis.
fn paint_grid(
    heights: &[f32],
    times: &[f32],
    rule: Hsla,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    for part in heights {
        let y = bounds.top() + bounds.size.height * (1. - part) - px(0.5);
        let line = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
        window.paint_quad(fill(line, rule));
    }
    for &x in times {
        let line = Line {
            width: 0.75,
            dash: TICK,
            ..Line::new(vec![(x, 1.), (x, 0.)], rule)
        };
        paint_line(&line, bounds, window);
    }
}

fn paint_gaps(gaps: &[(f32, f32)], color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    for (from, to) in gaps {
        let left = point(bounds.left() + bounds.size.width * *from, bounds.top());
        let room = size(bounds.size.width * (to - from), bounds.size.height);
        window.paint_quad(fill(Bounds::new(left, room), color));
    }
}

impl Render for Graphs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let root = div().id("graphs").size_full().relative();
        let Some(curves) = self.curves.clone() else {
            return root;
        };
        let clock = &self.model.read(cx).clock;
        let range = curves.range;
        let axis = clock.axis(range.from_ms(), range.to_ms());
        let axis: Vec<(f32, String)> = axis
            .into_iter()
            .map(|(ms, text)| (share(&range, ms), text))
            .collect();
        let times: Rc<[f32]> = axis.iter().map(|(x, _)| *x).collect();
        let below = self.below_load();
        let has_power = !curves.power.is_empty();
        let (rule, gap, ink) = (look::chart_rule(cx), look::gap(), cx.theme().foreground);
        let tiers: Vec<Hsla> = (0..curves.tiers.len())
            .map(|i| Ink::tier(i).of(cx))
            .collect();
        let (purple, orange) = (Ink::Purple.of(cx), Ink::Orange.of(cx));
        let marks: Vec<(f32, Hsla)> = self
            .marks
            .iter()
            .map(|m| {
                (
                    share(&range, m.time_ms),
                    graph::mark(m.kind).of(cx).opacity(0.6),
                )
            })
            .collect();

        let (of, at) = (Rc::clone(&curves), Rc::clone(&times));
        let load = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_grid(&[0.5, 1.], &at, rule, bounds, window);
                paint_gaps(&of.gaps, gap, bounds, window);
                of.total.paint_peaks(ink.opacity(0.14), bounds, window);
                let pressure = Line {
                    dash: DOTTED,
                    ..Line::new(vec![], purple)
                };
                of.pressure.paint(&pressure, bounds, window);
                for ((_, curve), color) in of.tiers.iter().zip(&tiers) {
                    curve.paint(&Line::new(vec![], *color), bounds, window);
                }
                let total = Line {
                    width: 2.,
                    ..Line::new(vec![], ink)
                };
                of.total.paint(&total, bounds, window);
                for &(x, color) in &marks {
                    let left = bounds.left() + bounds.size.width * x - px(0.5);
                    let line = size(px(1.), bounds.size.height);
                    let line = Bounds::new(point(left, bounds.top()), line);
                    window.paint_quad(fill(line, color));
                }
            },
        );
        let of = Rc::clone(&curves);
        let power = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_grid(&[1.], &times, rule, bounds, window);
                paint_gaps(&of.gaps, gap, bounds, window);
                of.power.paint_peaks(orange.opacity(0.18), bounds, window);
                of.power.paint(&Line::new(vec![], orange), bounds, window);
            },
        );
        let label = |text: String| {
            div()
                .absolute()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .child(text)
        };
        let beside = |share: f32, text: &str| {
            let label = label(text.to_owned()).left(px(4.));
            label.top(relative(share)).mt(px(-6.5))
        };
        let scale = |top: f32, bottom: f32| {
            let column = div().absolute().right_0().w(px(LABELS));
            column.top(px(top)).bottom(px(bottom))
        };
        let width = f32::from(window.viewport_size().width) - super::SIDE * 2. - LABELS;
        // Beside its line, and only where all of it has room.
        let times = axis.into_iter().filter_map(|(x, text)| {
            let left = x * width + 4.;
            (left + 50. <= width + LABELS / 2.).then(|| label(text).bottom(px(1.)).left(px(left)))
        });
        let plot = |canvas: Canvas<()>| canvas.absolute().left_0().right(px(LABELS));
        let watts = has_power.then(|| {
            let plot = plot(power).h(px(POWER - TIMES)).bottom(px(TIMES));
            let top = div()
                .absolute()
                .right_0()
                .w(px(LABELS))
                .bottom(px(TIMES))
                .h(px(POWER - TIMES))
                .child(beside(0., &format!("{:.0} W", curves.watts)));
            [plot.into_any_element(), top.into_any_element()]
        });
        root.child(legend(&curves, cx))
            .child(plot(load).top(px(LEGEND)).bottom(px(below)))
            .child(
                scale(LEGEND, below)
                    .child(beside(0., "100%"))
                    .child(beside(0.5, "50%")),
            )
            .children(watts.into_iter().flatten())
            .children(times)
            .role(Role::Image)
            .aria_label("Recorded CPU, tier load, memory pressure and chip power")
            .aria_value(curves.summary.clone())
    }
}
