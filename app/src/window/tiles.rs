//! One tile per cluster with a bar per core, then GPU, memory, network above
//! disk, battery and power. A click opens a tile's details.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_sampler::{BatteryInfo, BatteryState, Snapshot};
use metron_view::format::whole_percent;
use metron_view::format::{cpu_power_note, cpu_watts, degrees, ghz, rate, uptime, watts};
use metron_view::tiles::{
    battery_is_low, battery_short_summary, battery_watts, core_help, drive_warns,
};
use metron_view::{Tile, TileSummary};

use super::details::Details;
use super::spoken::Press;
use super::tip::Tip;
use super::trend::{traces, trend};
use crate::draw::{Ink, even_digits, lighter};
use crate::icons::icon;
use crate::look;
use crate::model::Model;

const SPACING: Pixels = px(8.);
/// Between a tile's edge and what it shows.
const PADDING: f32 = 8.;
const BAR: f32 = 16.;
const BAR_GAP: f32 = 4.;

pub struct Tiles {
    model: Entity<Model>,
    details: Entity<Details>,
    /// How often they were drawn.
    #[cfg(test)]
    pub drawn: usize,
}

fn clock(mhz: Option<u32>) -> String {
    mhz.map_or("idle".into(), ghz)
}

/// What stands above a tile's bars or lines.
struct Head {
    ink: Ink,
    lines: Vec<String>,
    /// Turns the dot into a sign.
    warns: bool,
}

impl Head {
    fn new(ink: Ink, lines: impl IntoIterator<Item = String>) -> Self {
        let lines = lines.into_iter().collect();
        let warns = false;
        Self { ink, lines, warns }
    }
}

fn body(tile: Tile, head: Head, s: &Snapshot, cx: &App) -> Div {
    let grey = cx.theme().muted_foreground;
    let dot = div().relative().size(px(7.)).flex_none();
    let dot = if head.warns {
        // Larger than the dot, but nothing moves.
        let sign = icon("warning", 10., Ink::Red.of(cx));
        dot.child(sign.absolute().top(px(-1.5)).left(px(-1.5)))
    } else {
        dot.rounded_full().bg(head.ink.of(cx))
    };
    let title = div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(dot)
        .child(tile.title(s));
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .w(px(width(tile, s) + 2. * PADDING))
        .p(px(PADDING))
        .rounded(px(8.))
        .bg(look::tile(cx))
        .font_features(even_digits())
        .line_height(px(13.))
        .child(div().flex().flex_col().gap(px(1.)).child(title).children(
            head.lines.into_iter().map(|line| {
                div()
                    .text_size(px(10.))
                    .text_color(grey)
                    .whitespace_nowrap()
                    .child(line)
            }),
        ))
}

/// Bars filled from the bottom, each with its caption.
fn bars(values: Vec<(f64, String)>, width: f32, gap: f32, color: Hsla, cx: &App) -> Div {
    let track = look::track(cx);
    let light = lighter(color);
    let captions: Vec<_> = values
        .iter()
        .map(|(_, caption)| {
            div()
                .w(px(width))
                .flex()
                .justify_center()
                .child(caption.clone())
        })
        .collect();
    let bars = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for (i, (value, _)) in values.iter().enumerate() {
                let left = bounds.left() + px((width + gap) * i as f32);
                let height = bounds.size.height * value.clamp(0.0, 1.0) as f32;
                let whole = Bounds::new(
                    point(left, bounds.top()),
                    size(px(width), bounds.size.height),
                );
                let filled = Bounds::new(
                    point(left, bounds.bottom() - height),
                    size(px(width), height),
                );
                let gradient = linear_gradient(
                    180.,
                    linear_color_stop(light, 0.),
                    linear_color_stop(color, 1.),
                );
                window.paint_quad(fill(whole, track).corner_radii(px(3.)));
                window.paint_quad(fill(filled, gradient).corner_radii(px(3.)));
            }
        },
    );
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(bars.flex_1().w_full())
        .child(small(cx).flex().gap(px(gap)).children(captions))
}

fn small(cx: &App) -> Div {
    div()
        .text_size(px(9.))
        .line_height(px(11.))
        .text_color(cx.theme().muted_foreground)
        .whitespace_nowrap()
}

/// How wide what a tile shows is.
fn width(tile: Tile, s: &Snapshot) -> f32 {
    match tile {
        Tile::Cluster(id) => {
            let cluster = s.clusters.iter().find(|c| c.cluster_id == id);
            let cores = cluster.map_or(0, |c| c.logical_ids.len()) as f32;
            (cores * (BAR + BAR_GAP) - BAR_GAP).max(96.)
        }
        Tile::Gpu => 72.,
        Tile::Memory | Tile::Battery => 84.,
        Tile::Network | Tile::Disk => 116.,
        Tile::Power => 124.,
    }
}

/// Side by side; network and disk share one place.
fn columns(tiles: Vec<Tile>) -> Vec<Vec<Tile>> {
    let mut columns: Vec<Vec<Tile>> = vec![];
    for tile in tiles {
        match columns.last_mut() {
            Some(column) if tile == Tile::Disk && column[0] == Tile::Network => column.push(tile),
            _ => columns.push(vec![tile]),
        }
    }
    columns
}

fn cluster(id: u32, s: &Snapshot, cx: &App) -> Div {
    let tile = Tile::Cluster(id);
    let Some(cluster) = s.clusters.iter().find(|c| c.cluster_id == id) else {
        return div();
    };
    let ink = Ink::tier(cluster.tier);
    // Without IOReport the clock is unknown, which isn't "idle".
    let speed = cluster.active_pct.map(|_| clock(cluster.freq_mhz));
    let load = std::iter::once(whole_percent(cluster.load_pct)).chain(speed);
    let load = load.collect::<Vec<_>>().join(" · ");
    let capacity = cluster.capacity_pct;
    let capacity = capacity.map(|c| format!("{} of capacity", whole_percent(c)));
    let cores: Vec<_> = s.cores.iter().filter(|c| c.cluster_id == id).collect();
    let values = cores.iter().map(|core| {
        let load = core.total_pct;
        (load / 100.0, format!("{load:.0}"))
    });
    let tips = cores.iter().enumerate().map(|(i, core)| {
        let help = core_help(core);
        div()
            .id(("core", core.logical_id as u64))
            .absolute()
            .top_0()
            .bottom_0()
            .left(px((BAR + BAR_GAP) * i as f32))
            .w(px(BAR))
            .tip(move |_| Some(help.clone()))
    });
    let bars = bars(values.collect(), BAR, BAR_GAP, ink.of(cx), cx)
        .relative()
        .children(tips);
    body(
        tile,
        Head::new(ink, [load].into_iter().chain(capacity)),
        s,
        cx,
    )
    .child(bars)
}

/// One wide bar with small lines beside its lower end.
fn level(bar: (f64, String), ink: Ink, beside: Vec<String>, cx: &App) -> Div {
    let beside = small(cx)
        .flex()
        .flex_col()
        .justify_end()
        .gap(px(1.))
        .children(beside);
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .gap_1p5()
        .child(wide_bar(bar, ink, cx))
        .child(beside)
}

fn wide_bar(bar: (f64, String), ink: Ink, cx: &App) -> Div {
    bars(vec![bar], 22., 0., ink.of(cx), cx)
        .flex_none()
        .w(px(22.))
}

fn gpu(s: &Snapshot, cx: &App) -> Div {
    let Some(gpu) = &s.gpu else {
        return body(
            Tile::Gpu,
            Head::new(Ink::Cyan, ["unavailable".into()]),
            s,
            cx,
        );
    };
    let power = s.power.as_ref().map(|p| watts(p.gpu_w));
    let celsius = s.temps.as_ref().and_then(|t| t.gpu_c).map(degrees);
    let beside = power.into_iter().chain(celsius).collect();
    let bar = (gpu.active_pct / 100.0, whole_percent(gpu.active_pct));
    body(
        Tile::Gpu,
        Head::new(Ink::Cyan, [clock(gpu.freq_mhz)]),
        s,
        cx,
    )
    .child(level(bar, Ink::Cyan, beside, cx))
}

fn memory(s: &Snapshot, cx: &App) -> Div {
    let memory = s.memory.as_ref();
    let pressure = memory.and_then(|m| m.pressure_pct);
    let pressure = pressure.map_or("unavailable".into(), |p| format!("pressure {p}%"));
    let body = body(Tile::Memory, Head::new(Ink::Purple, [pressure]), s, cx);
    let Some(m) = memory else {
        return body;
    };
    let bar = |used: u64, total: u64, name: &str, ink| {
        let share = if total > 0 {
            used as f64 / total as f64
        } else {
            0.0
        };
        wide_bar((share, name.to_owned()), ink, cx)
    };
    body.child(
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(px(10.))
            .child(bar(m.ram_used, m.ram_total, "RAM", Ink::Purple))
            .child(bar(m.swap_used, m.swap_total, "Swap", Ink::Orange)),
    )
}

fn battery(b: &BatteryInfo, s: &Snapshot, cx: &App) -> Div {
    let warns = battery_is_low(b);
    let head = Head::new(Ink::Green, [battery_short_summary(b).to_owned()]);
    let ink = if warns { Ink::Red } else { Ink::Green };
    let beside = if b.state == BatteryState::Idle {
        vec![]
    } else {
        let left = b.minutes_left.map(|m| uptime(u64::from(m) * 60_000));
        left.into_iter().chain(battery_watts(b)).collect()
    };
    let bar = (b.charge_pct / 100.0, whole_percent(b.charge_pct));
    body(Tile::Battery, Head { warns, ..head }, s, cx).child(level(bar, ink, beside, cx))
}

/// Two rates above their last five minutes, half a tile high.
fn traffic(tile: Tile, model: &Model, s: &Snapshot, cx: &App) -> Div {
    let traces = traces(tile, s);
    let (rates, marks) = if tile == Tile::Network {
        let network = s.network.as_ref();
        (network.map(|n| [n.in_per_s, n.out_per_s]), ["↓", "↑"])
    } else {
        let disk = s.disk.as_ref();
        (disk.map(|d| [d.read_per_s, d.written_per_s]), ["R", "W"])
    };
    let head = Head {
        warns: tile == Tile::Disk && drive_warns(s),
        ..Head::new(traces[0].ink, [])
    };
    let body = body(tile, head, s, cx).gap(px(3.));
    let Some(rates) = rates else {
        return body.child(small(cx).child("unavailable"));
    };
    let rates = [0, 1].map(|i| {
        let mark = div()
            .text_color(traces[i].ink.of(cx))
            .font_weight(FontWeight::SEMIBOLD)
            .child(marks[i]);
        div()
            .flex_1()
            .flex()
            .gap(px(2.))
            .child(mark)
            .child(rate(rates[i]))
    });
    body.child(small(cx).flex().children(rates))
        .child(trend(model, tile, &traces, cx).flex_1().w_full())
}

fn power(model: &Model, s: &Snapshot, cx: &App) -> Div {
    let tile = Tile::Power;
    let Some(p) = &s.power else {
        return body(tile, Head::new(Ink::Orange, ["unavailable".into()]), s, cx);
    };
    // The fastest fan is the one you hear.
    let fan = s.fans.iter().map(|f| f.rpm).max();
    let fan = fan.map(|rpm| format!(" · fan {rpm} rpm"));
    let detail = format!("chip{}", fan.unwrap_or_default());
    let cpu = div().child(format!("CPU {}", cpu_watts(p)));
    let cpu = if cpu_power_note(p).is_some() {
        cpu.text_color(Ink::Orange.of(cx))
    } else {
        cpu
    };
    let line = |name: &str, w: f64| div().child(format!("{name} {}", watts(w)));
    let parts = small(cx)
        .flex()
        .gap(px(6.))
        .child(div().child(cpu).child(line("ANE", p.ane_w)))
        .child(
            div()
                .child(line("GPU", p.gpu_w))
                .child(line("DRAM", p.ram_w)),
        );
    body(tile, Head::new(Ink::Orange, [detail]), s, cx)
        .gap(px(4.))
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(watts(p.chip_w)),
        )
        .child(trend(model, tile, &traces(tile, s), cx).flex_1().w_full())
        .child(parts)
}

impl Tiles {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        let details = cx.new(|cx| Details::new(model.clone(), cx));
        Self {
            model,
            details,
            #[cfg(test)]
            drawn: 0,
        }
    }

    /// How wide the row is. A cached view can't take it from its contents.
    pub fn width(&self, cx: &App) -> Pixels {
        let model = self.model.read(cx);
        let Some(s) = &model.snapshot else {
            return px(0.);
        };
        let columns = columns(model.tiles());
        let widths = columns.iter().map(|c| width(c[0], s) + 2. * PADDING);
        px(widths.sum()) + SPACING * columns.len().saturating_sub(1) as f32
    }

    /// A tile as a button. Screen readers hear its figures, not its bars.
    fn tile(&self, tile: Tile, model: &Model, s: &Snapshot, cx: &Context<Self>) -> Stateful<Div> {
        let body = match tile {
            Tile::Cluster(id) => cluster(id, s, cx),
            Tile::Gpu => gpu(s, cx),
            Tile::Memory => memory(s, cx),
            Tile::Network | Tile::Disk => traffic(tile, model, s, cx),
            Tile::Battery => s.battery.as_ref().map_or(div(), |b| battery(b, s, cx)),
            Tile::Power => power(model, s, cx),
        };
        let is_open = model.open_tile == Some(tile);
        let title = tile.title(s);
        let name = title.clone();
        let shown = self.model.clone();
        let help = move |cx: &App| {
            let model = shown.read(cx);
            tile.help(model.snapshot.as_ref()?)
        };
        body.relative()
            .flex_1()
            .min_h_0()
            .id(SharedString::from(title.clone()))
            .debug_selector(move || format!("tile {name}"))
            .role(Role::Button)
            .aria_label(title)
            .aria_value(TileSummary::new(tile, s).spoken())
            .aria_expanded(is_open)
            .aria_description("Shows the last five minutes and the busiest processes")
            .tip(help)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.details
                    .update(cx, |details, cx| details.toggle(tile, window, cx));
            }))
            .children(is_open.then(|| Details::below(&self.details, cx)))
    }
}

impl Render for Tiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let row = div().h_full().flex().gap(SPACING);
        let model = self.model.read(cx);
        let Some(s) = &model.snapshot else {
            return row;
        };
        row.children(columns(model.tiles()).into_iter().map(|column| {
            let tiles = column.into_iter().map(|tile| self.tile(tile, model, s, cx));
            div()
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .gap(SPACING)
                .children(tiles)
        }))
    }
}
