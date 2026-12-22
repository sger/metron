//! The figures along the bottom.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_view::format;

use crate::draw::even_digits;
use crate::look;
use crate::model::Model;

pub struct Status(Entity<Model>);

impl Status {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self(model)
    }
}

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
        let matched = model.arrangement.matched_count();
        let mut items = vec![("CPU", format!("{:.0}%", s.cpu_total_pct))];
        items.extend(s.load_avg.map(|load| ("Load", format::load_average(load))));
        items.extend(
            s.power
                .as_ref()
                .map(|p| ("Chip", format!("{:.1} W", p.chip_w))),
        );
        items.extend(
            s.temps
                .as_ref()
                .and_then(|t| t.cpu_c)
                .map(|c| ("CPU temp", format::degrees(c))),
        );
        if let Some(m) = &s.memory {
            items.push((
                "RAM",
                format!("{:.1} / {:.1} GB", gb(m.ram_used), gb(m.ram_total)),
            ));
            items.extend(m.pressure_pct.map(|p| ("Pressure", format!("{p}%"))));
        }
        items.push(("Processes", s.process_count.to_string()));
        if matched != s.process_count {
            items.push(("Shown", matched.to_string()));
        }
        items.push(("Threads", s.thread_count.to_string()));
        items.extend(
            s.boot_time_ms
                .map(|b| ("Uptime", format::uptime(s.taken_at_ms.saturating_sub(b)))),
        );
        items.extend(model.thermal.map(|t| ("Thermal", format!("{t:?}"))));
        let newest = model.history.points().back();
        let busiest = newest
            .and_then(|p| p.busiest.first())
            .map(|b| ("Busy", format!("{}, {}", b.name, b.load())));
        let own = model.arrangement.row(std::process::id() as i32);
        let own = own.and_then(|r| {
            let cpu = format::percent(r.cpu_avg_pct?);
            let memory = r.footprint_bytes.map(format::bytes);
            let memory = memory.map(|m| format!(" · {m}")).unwrap_or_default();
            Some(("Metron", format!("{cpu}%{memory}")))
        });
        let item = |(name, value): (&'static str, String)| {
            div()
                .flex()
                .flex_shrink_0()
                .gap_1()
                .child(div().text_color(grey).child(name))
                .child(value)
        };
        // Scrolls when the window is too narrow for all of it.
        let figures = div()
            .id("figures")
            .flex_1()
            .min_w_0()
            .flex()
            .gap_4()
            .overflow_x_scroll()
            .children(items.into_iter().map(item));
        bar.child(figures)
            .children(busiest.map(item))
            .children(own.map(item))
    }
}
