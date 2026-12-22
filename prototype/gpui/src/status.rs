//! The figures along the bottom.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::draw::even_digits;
use crate::format;
use crate::look;
use crate::model::Model;

pub struct Status(pub Entity<Model>);

impl Render for Status {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.0.read(cx);
        let grey = cx.theme().muted_foreground;
        let bar = div()
            .w_full()
            .h(px(26.))
            .px_4()
            .flex()
            .items_center()
            .gap_4()
            .border_t_1()
            .border_color(look::status_rule(cx))
            .text_size(px(10.))
            .font_features(even_digits());
        let Some(s) = &model.snapshot else {
            return bar;
        };
        let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        let mut items = vec![("CPU", format!("{:.0}%", s.cpu_total_pct))];
        items.extend(
            s.load_avg
                .map(|[a, b, c]| ("Load", format!("{a:.2} {b:.2} {c:.2}"))),
        );
        items.extend(
            s.power
                .as_ref()
                .map(|p| ("Chip", format!("{:.1} W", p.chip_w))),
        );
        items.extend(
            s.temps
                .as_ref()
                .and_then(|t| t.cpu_c)
                .map(|c| ("CPU temp", format!("{c:.0} °C"))),
        );
        if let Some(m) = &s.memory {
            items.push((
                "RAM",
                format!("{:.1} / {:.1} GB", gb(m.ram_used), gb(m.ram_total)),
            ));
            items.extend(m.pressure_pct.map(|p| ("Pressure", format!("{p}%"))));
        }
        items.push(("Processes", s.process_count.to_string()));
        if model.arrangement.matched != s.process_count {
            items.push(("Shown", model.arrangement.matched.to_string()));
        }
        items.push(("Threads", s.thread_count.to_string()));
        items.extend(
            s.boot_time_ms
                .map(|b| ("Uptime", format::uptime(s.taken_at_ms.saturating_sub(b)))),
        );
        items.extend(model.thermal.map(|t| ("Thermal", format!("{t:?}"))));
        let busiest = model.rows.values().max_by(|a, b| {
            a.cpu_pct
                .unwrap_or(0.0)
                .total_cmp(&b.cpu_pct.unwrap_or(0.0))
        });
        let busiest = busiest.map(|r| {
            let cpu = r.cpu_pct.unwrap_or(0.0);
            let load = if cpu >= 99.95 {
                format!("{:.1} cores", cpu / 100.0)
            } else {
                format!("{cpu:.0}%")
            };
            ("Busy", format!("{}, {load}", r.name))
        });
        let own = model.rows.get(&(std::process::id() as i32)).map(|r| {
            let memory = r
                .footprint_bytes
                .map(|b| format!(" · {}", format::bytes(b)))
                .unwrap_or_default();
            (
                "Metron",
                format!("{:.1}%{memory}", r.cpu_avg_pct.unwrap_or(0.0)),
            )
        });
        let item = |(name, value): (&'static str, String)| {
            div()
                .flex()
                .flex_shrink_0()
                .gap_1()
                .child(div().text_color(grey).child(name))
                .child(value)
        };
        bar.children(items.into_iter().map(item))
            .child(div().flex_1())
            .children(busiest.map(item))
            .children(own.map(item))
    }
}
