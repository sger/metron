//! One tile per cluster with a bar per core, then GPU, memory, network above
//! disk, and power.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use metron_sampler::Snapshot;
use metron_view::format::{cpu_watts, degrees, ghz, rate, watts};
use metron_view::history::{SystemPoint, graph_top};
use metron_view::{SystemHistory, Tile};

use crate::draw::{Ink, Line, even_digits, lighter, lines, points};
use crate::look;
use crate::model::Model;

const SPACING: Pixels = px(8.);

/// A figure over time and its colour.
type Trace<'a> = (&'a dyn Fn(&SystemPoint) -> Option<f64>, Hsla);

pub struct Tiles(Entity<Model>);

fn clock(mhz: Option<u32>) -> String {
    mhz.map_or("idle".into(), ghz)
}

fn tile(width: f32, color: Hsla, title: String, details: Vec<String>, cx: &App) -> Div {
    let grey = cx.theme().muted_foreground;
    let title = div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().size(px(7.)).rounded_full().bg(color))
        .child(title);
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .w(px(width + 16.))
        .p_2()
        .rounded(px(8.))
        .bg(look::tile(cx))
        .font_features(even_digits())
        .line_height(px(13.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(title)
                .children(details.into_iter().map(|d| {
                    div()
                        .text_size(px(10.))
                        .text_color(grey)
                        .whitespace_nowrap()
                        .child(d)
                })),
        )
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

fn cluster_width(cores: usize) -> f32 {
    (cores as f32 * 20. - 4.).max(96.)
}

impl Tiles {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self(model)
    }

    /// How wide the row is. A cached view can't take it from its contents.
    pub fn width(&self, cx: &App) -> Pixels {
        let Some(s) = &self.0.read(cx).snapshot else {
            return px(0.);
        };
        let clusters = s
            .clusters
            .iter()
            .map(|c| cluster_width(c.logical_ids.len()));
        let gpu = s.gpu.iter().map(|_| 72.);
        let memory = s.memory.iter().map(|_| 84.);
        let widths: Vec<f32> = clusters
            .chain(gpu)
            .chain(memory)
            .chain([116., 124.])
            .collect();
        px(widths.iter().map(|w| w + 16.).sum()) + SPACING * (widths.len() - 1) as f32
    }

    /// Lines over the last five minutes with one scale.
    fn trend(&self, least: f64, of: &[Trace], filled: bool, cx: &App) -> Canvas<()> {
        let model = self.0.read(cx);
        let moments = model.history.points();
        let values = of
            .iter()
            .flat_map(|(value, _)| moments.iter().filter_map(value));
        let top = graph_top(values.fold(0.0, f64::max), least);
        let line = |(value, color): &Trace| {
            let values = moments.iter().filter_map(|m| Some((m.time_ms, value(m)?)));
            let span = SystemHistory::SPAN_MS;
            let mut line = Line::new(points(values, model.now(), span, top), *color);
            line.width = 1.0;
            line.fill = filled.then(|| color.opacity(0.18));
            line
        };
        lines(of.iter().map(line).collect())
    }

    fn clusters(&self, s: &Snapshot, cx: &App) -> Vec<Div> {
        let mut tiles = vec![];
        for tier in &s.tiers {
            for cluster in s.clusters.iter().filter(|c| c.tier == tier.index) {
                let color = Ink::tier(tier.index).of(cx);
                let title = Tile::Cluster(cluster.cluster_id).title(s);
                let load = format!("{:.0}% · {}", cluster.load_pct, clock(cluster.freq_mhz));
                let capacity = cluster.capacity_pct.map(|c| format!("{c:.0}% of capacity"));
                let cores: Vec<_> = s
                    .cores
                    .iter()
                    .filter(|c| c.cluster_id == cluster.cluster_id)
                    .map(|c| (c.total_pct / 100.0, format!("{:.0}", c.total_pct)))
                    .collect();
                let width = cluster_width(cores.len());
                let details = [Some(load), capacity].into_iter().flatten().collect();
                tiles.push(
                    tile(width, color, title, details, cx).child(bars(cores, 16., 4., color, cx)),
                );
            }
        }
        tiles
    }

    fn traffic(
        &self,
        of: Tile,
        rates: Option<[f64; 2]>,
        traces: [Trace; 2],
        marks: [&str; 2],
        s: &Snapshot,
        cx: &App,
    ) -> Div {
        let tile = tile(116., traces[0].1, of.title(s), vec![], cx)
            .flex_1()
            .min_h_0()
            .gap(px(3.));
        let Some(rates) = rates else {
            return tile.child(small(cx).child("unavailable"));
        };
        let rate = |i: usize| {
            let mark = div()
                .text_color(traces[i].1)
                .font_weight(FontWeight::SEMIBOLD)
                .child(marks[i].to_string());
            div()
                .flex_1()
                .flex()
                .gap(px(2.))
                .child(mark)
                .child(rate(rates[i]))
        };
        tile.child(small(cx).flex().child(rate(0)).child(rate(1)))
            .child(
                self.trend(of.graph_least(), &traces, false, cx)
                    .flex_1()
                    .w_full(),
            )
    }

    fn power(&self, s: &Snapshot, cx: &App) -> Div {
        let color = Ink::Orange.of(cx);
        let Some(p) = &s.power else {
            return tile(124., color, "Power".into(), vec!["unavailable".into()], cx);
        };
        let fan = s
            .fans
            .iter()
            .map(|f| f.rpm)
            .max()
            .map(|rpm| format!(" · fan {rpm} rpm"));
        let detail = format!("chip{}", fan.unwrap_or_default());
        let cpu = cpu_watts(p);
        let column = |a: String, b: String| div().child(div().child(a)).child(div().child(b));
        tile(124., color, "Power".into(), vec![detail], cx)
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(watts(p.chip_w)),
            )
            .child(
                self.trend(
                    Tile::Power.graph_least(),
                    &[(&|m| m.chip_w, color)],
                    true,
                    cx,
                )
                .flex_1()
                .w_full(),
            )
            .child(
                small(cx)
                    .flex()
                    .gap(px(6.))
                    .child(column(
                        format!("CPU {cpu}"),
                        format!("ANE {}", watts(p.ane_w)),
                    ))
                    .child(column(
                        format!("GPU {}", watts(p.gpu_w)),
                        format!("DRAM {}", watts(p.ram_w)),
                    )),
            )
    }
}

impl Render for Tiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = div().h_full().flex().gap(SPACING);
        let Some(s) = &self.0.read(cx).snapshot else {
            return row;
        };
        let gpu = s.gpu.as_ref().map(|g| {
            let color = Ink::Cyan.of(cx);
            let beside = small(cx)
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(1.))
                .children(s.power.as_ref().map(|p| watts(p.gpu_w)))
                .children(s.temps.as_ref().and_then(|t| t.gpu_c).map(degrees));
            let bar = bars(
                vec![(g.active_pct / 100.0, format!("{:.0}%", g.active_pct))],
                22.,
                0.,
                color,
                cx,
            );
            tile(72., color, "GPU".into(), vec![clock(g.freq_mhz)], cx).child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap_1p5()
                    .child(bar.flex_none().w(px(22.)))
                    .child(beside),
            )
        });
        let memory = s.memory.as_ref().map(|m| {
            let share = |used: u64, total: u64| {
                if total > 0 {
                    used as f64 / total as f64
                } else {
                    0.0
                }
            };
            let one = |value, name: &str, ink: Ink| {
                bars(vec![(value, name.to_string())], 22., 0., ink.of(cx), cx)
                    .flex_none()
                    .w(px(22.))
            };
            let pressure = m.pressure_pct.map(|p| format!("pressure {p}%"));
            tile(
                84.,
                Ink::Purple.of(cx),
                "Memory".into(),
                pressure.into_iter().collect(),
                cx,
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(10.))
                    .child(one(share(m.ram_used, m.ram_total), "RAM", Ink::Purple))
                    .child(one(share(m.swap_used, m.swap_total), "Swap", Ink::Orange)),
            )
        });
        let net = s.network.as_ref().map(|n| [n.in_per_s, n.out_per_s]);
        let disk = s.disk.as_ref().map(|d| [d.read_per_s, d.written_per_s]);
        let net_lines: [Trace; 2] = [
            (&|m| m.net_in_per_s, Ink::Teal.of(cx)),
            (&|m| m.net_out_per_s, Ink::Pink.of(cx)),
        ];
        let disk_lines: [Trace; 2] = [
            (&|m| m.disk_read_per_s, Ink::Indigo.of(cx)),
            (&|m| m.disk_written_per_s, Ink::Brown.of(cx)),
        ];
        let traffic = div()
            .flex()
            .flex_col()
            .gap(SPACING)
            .child(self.traffic(Tile::Network, net, net_lines, ["↓", "↑"], s, cx))
            .child(self.traffic(Tile::Disk, disk, disk_lines, ["R", "W"], s, cx));
        row.children(self.clusters(s, cx))
            .children(gpu)
            .children(memory)
            .child(traffic)
            .child(self.power(s, cx))
    }
}
