//! The recorded load with its peaks, tiers and memory pressure, or another
//! figure of the whole Mac, the lines of single processes, and a small graph
//! of what belongs to it, below each other on one time axis. Drawn only when
//! something new was read: what follows the pointer lies beside it.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_model::history::{Figure, LinePoint, Mean, ViewPoint};
use metron_view::drawn::{
    DrawnNames, figure_label, figure_text, figure_top, figure_word, round_up, value_at,
};
use metron_view::events::GraphMarker;
use metron_view::format::whole_percent;
use metron_view::pauses::{self, Pause, pause_at};
use metron_view::timeline::watts_top;
use metron_view::{GraphMarkers, TimelineRange};

use crate::draw::{Ink, Line, Points, line_ink, paint_line, text_width};
use crate::history::{History, Read, Shown};
use crate::look;
use crate::model::Model;
use crate::window::graph;
use crate::window::spoken::Spoken;

/// The names of the lines.
const LEGEND: f32 = 20.;
/// The names of the processes.
const NAMES: f32 = 15.;
/// Right of the plots.
pub const LABELS: f32 = 44.;
/// The times below the lowest plot.
const TIMES: f32 = 17.;
/// The small graph with its times.
const SMALL: f32 = 64.;
const GAP: f32 = 4.;
/// Between two names in a legend.
pub const BETWEEN: f32 = 12.;

/// A minute's figure stands in its middle.
const HALF_A_MINUTE_MS: u64 = 30_000;

/// As much as there is room for.
const HINTS: [&str; 2] = if cfg!(target_os = "macos") {
    [
        "Click for a moment, drag for a range, ⌘-scroll to zoom",
        "⌘-scroll to zoom",
    ]
} else {
    [
        "Click for a moment, drag for a range, Ctrl-scroll to zoom",
        "Ctrl-scroll to zoom",
    ]
};
const DOTTED: &[Pixels] = &[px(2.), px(2.)];
const DASHED: &[Pixels] = &[px(4.), px(2.5)];
const TICK: &[Pixels] = &[px(2.), px(3.)];

/// What lies below each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Legend,
    Load,
    Names,
    Lines,
    /// Chip power, or what belongs to the figure above.
    Small,
}

/// Which of them there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    load: bool,
    names: bool,
    lines: bool,
    small: bool,
}

impl Parts {
    /// How far a plot ends above its part's lower edge: the lowest has the
    /// times there.
    pub fn below(self, part: Part) -> f32 {
        let is_last = match part {
            Part::Load => !self.lines && !self.small,
            Part::Lines => !self.small,
            Part::Small => true,
            Part::Legend | Part::Names => false,
        };
        if is_last { TIMES } else { 0. }
    }

    /// All of them in their places, each with what `fill` puts into it. The
    /// graphs and what lies over them both use it, so they always fit.
    pub fn stack(self, mut fill: impl FnMut(Part, Div) -> Div) -> Div {
        let all = [
            (Part::Legend, true),
            (Part::Load, self.load),
            (Part::Names, self.names),
            (Part::Lines, self.lines),
            (Part::Small, self.small),
        ];
        let all = all.into_iter().filter(|(_, is_there)| *is_there);
        let all = all.map(|(part, _)| {
            let place = div().relative().w_full();
            let place = match part {
                Part::Legend => place.flex_none().h(px(LEGEND)),
                Part::Names => place.flex_none().h(px(NAMES)),
                Part::Small => place.flex_none().h(px(SMALL)),
                Part::Load | Part::Lines => place.flex_1().min_h_0(),
            };
            fill(part, place)
        });
        let all: Vec<Div> = all.collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(all)
    }
}

/// One stretch between two gaps: the place in time, the average and the peak.
type Stretch = Vec<(f32, f32, f32)>;

/// A figure over the whole range.
struct Curve {
    stretches: Vec<Stretch>,
}

impl Curve {
    fn new(points: &[LinePoint], range: &TimelineRange, top: f64) -> Self {
        let high = |v: f64| (v / top).clamp(0., 1.) as f32;
        let point = |p: &LinePoint| {
            let (low, peak) = (high(p.value.avg), high(p.value.max));
            (share(range, p.time_ms), low, peak)
        };
        let stretches = points.chunk_by(|a, b| a.segment == b.segment);
        Self {
            stretches: stretches.map(|s| s.iter().map(point).collect()).collect(),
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

/// One of the figures, as a line has them.
fn points_of(points: &[ViewPoint], value: impl Fn(&ViewPoint) -> Option<Mean>) -> Vec<LinePoint> {
    let point = |p: &ViewPoint| {
        Some(LinePoint {
            time_ms: p.time_ms,
            segment: p.segment,
            value: value(p)?,
        })
    };
    points.iter().filter_map(point).collect()
}

fn highest(points: &[LinePoint], value: fn(&Mean) -> f64) -> f64 {
    points.iter().map(|p| value(&p.value)).fold(0., f64::max)
}

/// Whose line it is: the whole computer's, or that of a process, which has a
/// colour of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    /// What it stands for, in the legend and for screen readers.
    Mac(&'static str, &'static str),
    /// The same for a second one, which is dashed.
    MacToo(&'static str, &'static str),
    Process(String, usize),
}

impl Whose {
    pub fn name(&self) -> &str {
        match self {
            Self::Mac(name, _) | Self::MacToo(name, _) => name,
            Self::Process(name, _) => name,
        }
    }

    pub fn is_process(&self) -> bool {
        matches!(self, Self::Process(..))
    }

    pub fn ink(&self, cx: &App) -> Hsla {
        match self {
            Self::Mac(..) => cx.theme().foreground,
            Self::MacToo(..) => cx.theme().muted_foreground,
            Self::Process(_, slot) => line_ink(*slot, cx),
        }
    }

    fn dash(&self) -> &'static [Pixels] {
        match self {
            Self::MacToo(..) => DASHED,
            Self::Mac(..) | Self::Process(..) => &[],
        }
    }
}

type Value = fn(&ViewPoint) -> Option<Mean>;

/// The whole Mac's lines for a figure.
fn of_the_mac(figure: Figure) -> Vec<(Whose, Value)> {
    use Whose::{Mac, MacToo};
    const ALL: &str = "This Mac";
    match figure {
        Figure::Cpu => vec![(Mac(ALL, "CPU"), |p| Some(p.cpu_pct))],
        Figure::Gpu => vec![(Mac(ALL, "GPU"), |p| p.gpu_pct)],
        Figure::Network => vec![(Mac(ALL, "Network"), |p| p.traffic)],
        Figure::Memory => vec![
            (Mac("Used", "Memory used"), |p| p.memory),
            (MacToo("Swap", "Swap"), |p| p.swap),
        ],
        Figure::Disk => vec![
            (Mac("Read", "Read"), |p| p.disk_read),
            (MacToo("Written", "Written"), |p| p.disk_written),
        ],
        Figure::Heat => vec![
            (Mac("CPU", "CPU temperature"), |p| p.cpu_c),
            (MacToo("GPU", "GPU temperature"), |p| p.gpu_c),
        ],
        Figure::Battery => vec![(Mac("Charge", "Battery charge"), |p| p.battery_pct)],
    }
}

struct DrawnLine {
    whose: Whose,
    points: Vec<LinePoint>,
    curve: Curve,
}

/// The small graph below the others.
struct Small {
    name: &'static str,
    ink: Ink,
    curve: Curve,
    has_peaks: bool,
    /// The lines across, with what they stand for.
    labels: Vec<(f32, String)>,
}

impl Small {
    /// What explains the figure above, or else what the chip used.
    fn new(figure: Figure, points: &[ViewPoint], range: &TimelineRange) -> Option<Self> {
        let of = |value: Value| {
            let points = points_of(points, value);
            (!points.is_empty()).then_some(points)
        };
        let own = match figure {
            Figure::Memory => of(|p| p.pressure_pct).map(|points| Self {
                name: "Memory pressure",
                ink: Ink::Purple,
                curve: Curve::new(&points, range, 100.),
                has_peaks: true,
                labels: vec![(1., "100%".to_owned())],
            }),
            Figure::Heat => of(|p| p.fan_rpm).map(|points| {
                let top = round_up(highest(&points, |v| v.max), 1000.);
                Self {
                    name: "Fans, rpm",
                    ink: Ink::Teal,
                    curve: Curve::new(&points, range, top),
                    has_peaks: true,
                    labels: vec![(1., format!("{top:.0}"))],
                }
            }),
            Figure::Battery => of(|p| p.battery_w).map(|mut points| {
                let most = points.iter().map(|p| p.value.avg.abs());
                let top = watts_top(most.fold(0., f64::max));
                // Charging above the middle, using it up below.
                for p in &mut points {
                    let avg = p.value.avg + top;
                    p.value = Mean { avg, max: avg };
                }
                Self {
                    name: "Charging (+) or using it up (−)",
                    ink: Ink::Green,
                    curve: Curve::new(&points, range, 2. * top),
                    has_peaks: false,
                    labels: vec![(1., format!("+{top:.0} W")), (0.5, "0 W".to_owned())],
                }
            }),
            Figure::Cpu | Figure::Gpu | Figure::Network | Figure::Disk => None,
        };
        own.or_else(|| {
            let points = of(|p| p.chip_w)?;
            let top = watts_top(highest(&points, |v| v.max));
            Some(Self {
                name: "Chip power",
                ink: Ink::Orange,
                curve: Curve::new(&points, range, top),
                has_peaks: true,
                labels: vec![(1., format!("{top:.0} W"))],
            })
        })
    }

    fn paint(curves: &Rc<Curves>, cx: &App) -> Paint {
        let of = Rc::clone(curves);
        let ink = of.small.as_ref().map(|s| s.ink.of(cx));
        Box::new(move |bounds, window| {
            let (Some(small), Some(ink)) = (&of.small, ink) else {
                return;
            };
            if small.has_peaks {
                small.curve.paint_peaks(ink.opacity(0.18), bounds, window);
            }
            small.curve.paint(&Line::new(vec![], ink), bounds, window);
        })
    }
}

/// What was read, ready to be drawn.
pub struct Curves {
    pub range: TimelineRange,
    pub figure: Figure,
    pub drawn: DrawnNames,
    pub parts: Parts,
    gaps: Vec<(u64, u64)>,
    pub pauses: Vec<Pause>,
    total: Curve,
    tiers: Vec<(String, Curve)>,
    pressure: Curve,
    /// The whole computer first, unless the graph above has it.
    lines: Vec<DrawnLine>,
    /// The figure at the top of the lines' graph.
    top: f64,
    small: Option<Small>,
    is_empty: bool,
    /// For screen readers.
    summary: String,
}

impl Curves {
    fn new(shown: &Shown) -> Self {
        let (view, figure, range) = (&shown.view, shown.figure, shown.range);
        let of = |value: &dyn Fn(&ViewPoint) -> Option<Mean>| points_of(&view.points, value);
        let of_all =
            |value: &dyn Fn(&ViewPoint) -> Option<Mean>, top| Curve::new(&of(value), &range, top);
        let tier = |(i, name): (usize, &String)| {
            let curve = of_all(&|p| p.tiers.get(i).copied(), 100.);
            (name.clone(), curve)
        };
        let small = Small::new(figure, &view.points, &range);

        let has_load = figure == Figure::Cpu;
        let mac = of_the_mac(figure).into_iter();
        let mac: Vec<_> = mac.map(|(whose, v)| (whose, of(&v))).collect();
        let mut summary: Vec<String> = Vec::new();
        for (whose, points) in &mac {
            let (Whose::Mac(_, what) | Whose::MacToo(_, what)) = whose else {
                continue;
            };
            if points.is_empty() {
                continue;
            }
            let sum: f64 = points.iter().map(|p| p.value.avg).sum();
            let text = |value| match figure {
                Figure::Cpu => whole_percent(value),
                _ => figure_text(figure, value),
            };
            let usual = text(sum / points.len() as f64);
            let most = text(highest(points, |v| v.max));
            summary.push(format!("{what} {usual} on average, at most {most}"));
        }
        if view.points.is_empty() {
            summary = vec!["nothing was recorded".to_owned()];
        } else if summary.is_empty() {
            summary = vec![format!("no {} figures", figure_word(figure))];
        }
        let shows_names = !shown.drawn.is_empty() && figure.has_processes();
        if shows_names {
            summary.push(format!("with {}", shown.drawn.names().join(", ")));
        }
        if !shown.pauses.is_empty() {
            summary.push(pauses::summary(&shown.pauses));
        }
        // The graph above has the load already.
        let mac = mac.into_iter();
        let mac = mac.filter(|(_, points)| !has_load && !points.is_empty());
        let own = shown.lines.iter().filter_map(|line| {
            let slot = shown.drawn.slot(&line.name)?;
            let whose = Whose::Process(line.name.clone(), slot);
            Some((whose, line.points.clone()))
        });
        let lines: Vec<_> = mac.chain(own).collect();
        let averages = lines.iter().map(|(_, points)| highest(points, |v| v.avg));
        // Only a single line shows its peaks.
        let peak = match &lines[..] {
            [(Whose::Process(..), points)] => highest(points, |v| v.max),
            _ => averages.fold(0., f64::max),
        };
        let top = figure_top(figure, peak);
        let lines = lines.into_iter().map(|(whose, points)| DrawnLine {
            curve: Curve::new(&points, &range, top),
            whose,
            points,
        });

        Self {
            parts: Parts {
                load: has_load,
                names: shows_names,
                lines: !has_load || shows_names,
                small: small.is_some(),
            },
            gaps: view.gaps.iter().map(|g| (g.from_ms, g.to_ms)).collect(),
            pauses: shown.pauses.clone(),
            total: of_all(&|p| Some(p.cpu_pct), 100.),
            tiers: view.tiers.iter().enumerate().map(tier).collect(),
            pressure: of_all(&|p| p.pressure_pct, 100.),
            lines: lines.collect(),
            top,
            small,
            is_empty: view.points.is_empty(),
            summary: summary.join("; "),
            drawn: shown.drawn.clone(),
            figure,
            range,
        }
    }

    /// Whether anything is known about this process in this time.
    pub fn knows(&self, name: &str) -> bool {
        let mut lines = self.lines.iter();
        let line = lines.find(|l| l.whose.is_process() && l.whose.name() == name);
        line.is_none_or(|l| !l.points.is_empty())
    }

    /// Why there are no records at this time, if that is so.
    pub fn pause_at(&self, time_ms: u64) -> Option<usize> {
        let found = pause_at(&self.pauses, time_ms)?;
        self.pauses.iter().position(|p| p == found)
    }

    /// Whether it lies between two records. A Mac that is asleep writes a few
    /// now and then.
    pub fn is_gap(&self, time_ms: u64) -> bool {
        let is_there = |(from, to): &(u64, u64)| (*from..*to).contains(&time_ms);
        self.gaps.iter().any(is_there)
    }

    /// Every line's figure at a time: the computer's, then the largest first.
    pub fn figures(&self, time_ms: u64, reach_ms: u64) -> Vec<(&Whose, f64)> {
        // Points of whole minutes are further apart.
        let reach_ms = if self.figure.is_by_the_minute() {
            reach_ms.max(HALF_A_MINUTE_MS)
        } else {
            reach_ms
        };
        let value = |l: &'_ DrawnLine| value_at(&l.points, time_ms, reach_ms);
        let known = self.lines.iter();
        let mut known: Vec<_> = known.filter_map(|l| Some((&l.whose, value(l)?))).collect();
        known.sort_by(|(a, x), (b, y)| {
            let first = a.is_process().cmp(&b.is_process());
            first.then_with(|| match a.is_process() {
                true => y.total_cmp(x),
                false => std::cmp::Ordering::Equal,
            })
        });
        known
    }
}

pub struct Graphs {
    model: Entity<Model>,
    pub curves: Option<Rc<Curves>>,
    pub marks: Rc<[GraphMarker]>,
    /// The room that the choice of figures takes from the legend.
    picker: f32,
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
            // Only the strip knows whether there is a battery to choose.
            let picker = picker_width(history.read(cx));
            if std::mem::replace(&mut this.picker, picker) != picker {
                cx.notify();
            }
        })
        .detach();
        let mut graphs = Self {
            model,
            curves: None,
            marks: Rc::new([]),
            picker: picker_width(history.read(cx)),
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
        let range = shown.range;
        let window = (range.from_ms(), range.to_ms());
        // Marks closer than three points or so become one.
        let group = range.length_ms() / 300;
        let marks = GraphMarkers::new(window, shown.view.events.iter(), &[], group);
        self.marks = marks.markers.into();
        self.curves = Some(Rc::new(Curves::new(shown)));
        cx.notify();
    }
}

/// A short piece of a line.
fn sample(color: Hsla, dash: &'static [Pixels]) -> Canvas<()> {
    let line = Line {
        width: 2.,
        dash,
        ..Line::new(vec![(0., 0.5), (1., 0.5)], color)
    };
    crate::draw::lines(vec![line]).w(px(14.)).h(px(2.))
}

/// How wide a figure's name is among the choices.
pub fn choice_width(figure: Figure) -> f32 {
    match figure {
        Figure::Cpu | Figure::Gpu | Figure::Disk | Figure::Heat => 38.,
        Figure::Memory | Figure::Network => 58.,
        Figure::Battery => 53.,
    }
}

fn picker_width(history: &History) -> f32 {
    history.figures().into_iter().map(choice_width).sum()
}

/// `width` is how wide the graphs are with their labels, `picker` what stands
/// in front of the legend.
fn legend(
    place: Div,
    curves: &Curves,
    (width, picker): (f32, f32),
    window: &Window,
    cx: &App,
) -> Div {
    let ink = cx.theme().foreground;
    let mut items: Vec<(&str, Hsla, &[Pixels])> = vec![];
    if curves.parts.load {
        items.push(("CPU", ink, &[]));
        let tiers = curves.tiers.iter().enumerate();
        items.extend(tiers.map(|(i, (name, _))| (name.as_str(), Ink::tier(i).of(cx), &[][..])));
        if !curves.pressure.is_empty() {
            items.push(("Memory pressure", Ink::Purple.of(cx), DOTTED));
        }
    } else {
        let mac = curves.lines.iter().map(|l| &l.whose);
        let mac = mac.filter(|whose| !whose.is_process());
        items.extend(mac.map(|whose| (whose.name(), whose.ink(cx), whose.dash())));
    }
    if let Some(small) = &curves.small {
        items.push((small.name, small.ink.of(cx), &[]));
    }
    let wide = |text: &str| text_width(text, 10., FontWeight::NORMAL, window, cx);
    let names: f32 = items.iter().map(|(n, ..)| wide(n) + 18. + BETWEEN).sum();
    let room = width - picker - BETWEEN - names;
    let hint = HINTS.into_iter().find(|hint| wide(hint) <= room);
    let items = items.into_iter().map(|(name, color, dash)| {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(sample(color, dash))
            .child(name.to_owned())
    });
    let items: Vec<Div> = items.collect();
    let hint = hint.map(|hint| {
        div()
            .flex_none()
            .text_color(ink.opacity(0.26))
            .child(hint)
            .says_itself(hint)
    });
    place
        .pl(px(picker + BETWEEN))
        .flex()
        .items_center()
        .gap(px(BETWEEN))
        .text_size(px(10.))
        .text_color(cx.theme().muted_foreground)
        .whitespace_nowrap()
        .overflow_hidden()
        .children(items)
        .child(div().flex_1())
        .children(hint)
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

/// Every plot's ground, and what comes on top of it.
type Paint = Box<dyn Fn(Bounds<Pixels>, &mut Window)>;

impl Graphs {
    fn load(&self, curves: &Rc<Curves>, cx: &App) -> Paint {
        let ink = cx.theme().foreground;
        let tiers: Vec<Hsla> = (0..curves.tiers.len())
            .map(|i| Ink::tier(i).of(cx))
            .collect();
        let purple = Ink::Purple.of(cx);
        let mark = |m: &GraphMarker| {
            let color = graph::mark(m.kind).of(cx).opacity(0.6);
            (share(&curves.range, m.time_ms), color)
        };
        let marks: Vec<(f32, Hsla)> = self.marks.iter().map(mark).collect();
        let of = Rc::clone(curves);
        Box::new(move |bounds, window| {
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
        })
    }
}

fn paint_lines(curves: &Rc<Curves>, cx: &App) -> Paint {
    let inks: Vec<Hsla> = curves.lines.iter().map(|l| l.whose.ink(cx)).collect();
    let of = Rc::clone(curves);
    Box::new(move |bounds, window| {
        // One line has room for its peaks, several would hide each other.
        if let ([line], [ink]) = (&of.lines[..], &inks[..])
            && line.whose.is_process()
        {
            line.curve.paint_peaks(ink.opacity(0.2), bounds, window);
        }
        for (line, ink) in of.lines.iter().zip(&inks) {
            let look = Line {
                width: if line.whose.is_process() { 2. } else { 1.5 },
                dash: line.whose.dash(),
                ..Line::new(vec![], *ink)
            };
            line.curve.paint(&look, bounds, window);
        }
    })
}

/// Why nothing was recorded, in the middle of each pause that has room for it.
fn words(curves: &Curves, plot_width: f32, window: &Window, cx: &App) -> Vec<Div> {
    if curves.is_empty {
        return vec![];
    }
    let words = curves.pauses.iter().filter_map(|pause| {
        let from = share(&curves.range, pause.from_ms) * plot_width;
        let to = share(&curves.range, pause.to_ms) * plot_width;
        let wide = text_width(pause.word(), 10., FontWeight::NORMAL, window, cx);
        (to - from >= wide + 8.).then(|| {
            div()
                .absolute()
                // Just below the line at half the height.
                .top(relative(0.5))
                .mt(px(3.))
                .left(px(from))
                .w(px(to - from))
                .flex()
                .justify_center()
                .text_size(px(10.))
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .child(pause.word())
        })
    });
    words.collect()
}

impl Render for Graphs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let root = div().id("graphs").size_full();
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
        let width = f32::from(window.viewport_size().width) - super::SIDE * 2.;
        let (rule, gap) = (look::chart_rule(cx), look::gap());
        let grey = cx.theme().muted_foreground;
        let label = |text: String| {
            div()
                .absolute()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(grey)
                .whitespace_nowrap()
                .child(text)
        };

        let parts = curves.parts;
        let stack = parts.stack(|part, place| {
            // The lines across, with what they stand for; then the curves.
            let of = |value: f64| figure_label(curves.figure, value);
            let (labels, paint) = match part {
                Part::Legend => return legend(place, &curves, (width, self.picker), window, cx),
                Part::Names => return place,
                Part::Load => {
                    let labels = vec![(1., "100%".to_owned()), (0.5, "50%".to_owned())];
                    (labels, self.load(&curves, cx))
                }
                Part::Lines => {
                    let labels = vec![(1., of(curves.top)), (0.5, of(curves.top / 2.))];
                    (labels, paint_lines(&curves, cx))
                }
                Part::Small => {
                    let labels = curves.small.as_ref().map(|s| s.labels.clone());
                    (labels.unwrap_or_default(), Small::paint(&curves, cx))
                }
            };
            let heights: Vec<f32> = labels.iter().map(|(share, _)| *share).collect();
            let gaps = curves.gaps.iter();
            let gaps = gaps.map(|&(from, to)| (share(&range, from), share(&range, to)));
            let (gaps, at) = (gaps.collect::<Vec<_>>(), Rc::clone(&times));
            let plot = canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    paint_grid(&heights, &at, rule, bounds, window);
                    paint_gaps(&gaps, gap, bounds, window);
                    paint(bounds, window);
                },
            );
            let below = parts.below(part);
            let scale = div().absolute().top_0().right_0().w(px(LABELS));
            let labels = labels.into_iter().map(|(share, text)| {
                let label = label(text).left(px(4.));
                label.top(relative(1. - share)).mt(px(-6.5))
            });
            let nothing = part == Part::Lines
                && !curves.is_empty
                && curves.lines.iter().all(|l| l.points.is_empty());
            let nothing = nothing.then(|| {
                let text = format!("No {} figures in this time", figure_word(curves.figure));
                let whole = div().absolute().inset_0().flex().text_size(px(12.));
                let text = div().child(text.clone()).says_itself(text);
                let whole = whole.items_center().justify_center();
                whole.text_color(grey).child(text)
            });
            // Beside its line, and only where all of it has room.
            let plot_width = width - LABELS;
            // In the uppermost plot only.
            let is_first = part == Part::Load || part == Part::Lines && !parts.load;
            let words = is_first.then(|| {
                let words = words(&curves, plot_width, window, cx);
                let room = div().absolute().top_0().left_0().bottom(px(below));
                room.w(px(plot_width)).children(words)
            });
            let times = axis.iter().filter_map(|(x, text)| {
                let left = x * plot_width + 4.;
                let fits = below > 0. && left + 50. <= plot_width + LABELS / 2.;
                fits.then(|| label(text.clone()).bottom(px(1.)).left(px(left)))
            });
            let plot = plot.absolute().top_0().left_0().right(px(LABELS));
            place
                .child(plot.bottom(px(below)))
                .child(scale.bottom(px(below)).children(labels))
                .children(words)
                .children(nothing)
                .children(times)
        });
        let what = match curves.figure {
            Figure::Cpu => "CPU, tier load, memory pressure",
            Figure::Heat => "temperatures",
            figure => figure_word(figure),
        };
        let small = match (&curves.small, curves.figure) {
            (None, _) => String::new(),
            (Some(_), Figure::Battery) => " and its power".to_owned(),
            (Some(small), _) => format!(" and {}", small.name.to_lowercase()),
        };
        root.child(stack)
            .role(Role::Image)
            .aria_label(format!("Recorded {what}{small}"))
            .aria_value(curves.summary.clone())
    }
}
