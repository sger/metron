//! The figures along the bottom.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::event::duration;
use metron_sampler::{Snapshot, SourceStatus, ThermalState};
use metron_view::busiest::BusyName;
use metron_view::format::{self, whole_percent};
use metron_view::list::ProcessTotals;
use metron_view::sources::power_unavailable_reason;

use super::SelectProcess;
use super::inspector::parts::button;
use super::spoken::{Press, Spoken};
use super::tip::Tip;
use crate::actions::Target;
use crate::draw::{Ink, even_digits};
use crate::feed::Recording;
use crate::icons::icon;
use crate::look;
use crate::menus::ResumeAll;
use crate::model::Model;

pub struct Status(Entity<Model>);

impl Status {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self(model)
    }
}

/// A name, its figure, and what it means when the pointer rests on it.
struct Item {
    name: String,
    value: String,
    help: Option<String>,
    warns: bool,
}

fn item(name: impl Into<String>, value: impl Into<String>) -> Item {
    Item {
        name: name.into(),
        value: value.into(),
        help: None,
        warns: false,
    }
}

impl Item {
    fn help(self, text: impl Into<String>) -> Self {
        let help = Some(text.into());
        Self { help, ..self }
    }

    fn draw(self, cx: &App) -> AnyElement {
        let spoken = format!("{}, {}", self.name, self.value);
        let name = SharedString::from(self.name);
        let text = div()
            .flex()
            .flex_none()
            .gap_1()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(name.clone()),
            )
            .child(
                div()
                    .when(self.warns, |d| d.text_color(Ink::Red.of(cx)))
                    .child(self.value),
            )
            .says(name, spoken);
        match self.help {
            Some(help) => text
                .aria_description(help.clone())
                .tip(move |_| Some(help.clone()))
                .into_any_element(),
            None => text.into_any_element(),
        }
    }
}

/// An icon before a text.
fn label(name: &str, ink: Hsla, text: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(icon(name, 12., ink))
        .child(text)
}

fn power(s: &Snapshot, cx: &App) -> AnyElement {
    match (&s.power, &s.power_status) {
        (Some(p), _) => item("Chip", format!("{:.1} W", p.chip_w)).draw(cx),
        // It comes with the next sample.
        (None, SourceStatus::NotRead) => item("Chip", "–").draw(cx),
        (None, _) => {
            let why = power_unavailable_reason(s).map(str::to_owned);
            label("no-power", cx.theme().foreground, "Power unavailable")
                .flex_none()
                .says("no-power", "Power unavailable")
                .when_some(why.clone(), |d, why| d.aria_description(why))
                .tip(move |_| why.clone())
                .into_any_element()
        }
    }
}

/// "12 · 45.3% CPU · 1.2 GB".
fn found(totals: &ProcessTotals) -> String {
    let cpu = totals.cpu_pct;
    let parts = [
        Some(totals.count.to_string()),
        cpu.map(|c| format!("{}% CPU", format::percent(c))),
        totals.footprint_bytes.map(format::bytes),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn figures(model: &Model, s: &Snapshot, cx: &App) -> Vec<AnyElement> {
    let mut before = vec![item("CPU", whole_percent(s.cpu_total_pct))];
    // The tiles show them already.
    if !model.settings().shows_graph {
        before.extend(s.tiers.iter().map(|tier| {
            let help = format!("Load of the {} {} cores", tier.core_count, tier.name);
            item(tier.name.clone(), whole_percent(tier.load_pct)).help(help)
        }));
    }
    before.extend(s.load_avg.map(|load| {
        item("Load", format::load_average(load)).help(format!(
            "Load average over 1, 5 and 15 minutes: runnable threads, averaged ({} cores)",
            s.cores.len()
        ))
    }));

    let mut after = vec![];
    let celsius = s.temps.as_ref().and_then(|t| t.cpu_c);
    after.extend(celsius.map(|c| item("CPU temp", format::degrees(c))));
    if let Some(m) = &s.memory {
        let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        let used = format!("{:.1} / {:.1} GB", gb(m.ram_used), gb(m.ram_total));
        after.push(item("RAM", used).help(format!(
            "Memory in use of the installed total; swap {}",
            format::gigabytes(m.swap_used)
        )));
        after.extend(m.pressure_pct.map(|p| {
            item("Pressure", format!("{p}%"))
                .help("Memory pressure, as Activity Monitor reports it")
        }));
    }
    after.push(item("Processes", s.process_count.to_string()));
    let rows = &model.arrangement;
    if let Some(totals) = rows.matched() {
        after.push(item("Found", found(totals)).help(
            "The processes the search found, added up. Memory they share counts more than once.",
        ));
    } else if rows.matched_count() != s.process_count {
        after.push(item("Shown", rows.matched_count().to_string()));
    }
    after.push(item("Threads", s.thread_count.to_string()));
    after.extend(s.boot_time_ms.map(|boot| {
        let (date, time) = (model.clock.date(boot), model.clock.time(boot));
        item("Uptime", format::uptime(s.taken_at_ms.saturating_sub(boot)))
            .help(format!("Since {date}, {time}"))
    }));
    after.extend(model.thermal.map(|state| Item {
        warns: state >= ThermalState::Serious,
        ..item("Thermal", state.name()).help("macOS thermal state (ProcessInfo.thermalState)")
    }));

    let mut all: Vec<_> = before.into_iter().map(|i| i.draw(cx)).collect();
    all.push(power(s, cx));
    all.extend(after.into_iter().map(|i| i.draw(cx)));
    all
}

/// Who uses the most CPU right now. A click selects it.
fn busiest(busy: &BusyName, cx: &App) -> impl IntoElement + use<> {
    let pid = busy.pid;
    let help = if busy.count > 1 {
        let count = busy.count;
        format!("{count} processes with this name. Click to select the busiest.")
    } else {
        "Uses the most CPU right now. Click to select it.".to_owned()
    };
    let name = div().flex_none().text_color(cx.theme().muted_foreground);
    let text = format!("{}, {}", busy.name, busy.load());
    let spoken = text.clone();
    div()
        .id("busy")
        .debug_selector(|| "busy".into())
        .max_w(px(220.))
        .flex_none()
        .flex()
        .gap_1()
        .child(name.child("Busy"))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(text),
        )
        .role(Role::Button)
        .aria_label("Busy")
        .aria_value(spoken)
        .aria_description(help.clone())
        .tip(move |_| Some(help.clone()))
        .on_press(move |_, window, cx| {
            window.dispatch_action(Box::new(SelectProcess(pid)), cx);
        })
}

fn recording(now: &Recording, cx: &App) -> impl IntoElement + use<> {
    let red = Ink::Red.of(cx);
    let files = now.files.join("\n");
    let (label, spoken) = match &now.error {
        Some(error) => {
            let text = format!("Recording stopped: {error}");
            let line = div().text_color(red).child(text.clone());
            (label("warning", red, line), text)
        }
        None => {
            let time = duration((now.summary.seconds * 1000.) as u64);
            let rows = now.summary.rows;
            (
                label("recording", red, format!("REC {time} · {rows} rows")),
                format!("Recording, {time}, {rows} rows"),
            )
        }
    };
    label
        .flex_none()
        .says("recording", spoken)
        .tip(move |_| Some(files.clone()))
}

/// What the user paused, and how to let it go on.
fn paused(targets: &[Target], cx: &App) -> Option<impl IntoElement + use<>> {
    let orange = Ink::Orange.of(cx);
    let (what, verb) = match targets {
        [] => return None,
        [one] => (one.name.clone(), "Resume"),
        all => (all.len().to_string(), "Resume All"),
    };
    let names: Vec<&str> = targets.iter().map(|t| t.name.as_str()).collect();
    let names = names.join(", ");
    let help = format!("{names}\nMetron resumes what it paused when you quit it.");
    let text = div().min_w_0().truncate().child(format!("{what} paused"));
    let label = div()
        .flex()
        .items_center()
        .gap(px(8.5))
        .child(icon("paused", 11., orange))
        .child(text)
        .min_w_0()
        .text_color(orange)
        .says("paused", format!("{what} paused"))
        .aria_description(help.clone())
        .debug_selector(|| "paused".into())
        .tip(move |_| Some(help.clone()));
    let resume = button("resume paused", true, cx)
        .h(px(13.))
        .px(px(8.))
        .rounded(px(3.5))
        .text_size(px(9.))
        .aria_label(verb)
        .child(verb)
        .on_press(|_, window, cx| window.dispatch_action(Box::new(ResumeAll), cx));
    let both = div().max_w(px(260.)).flex_none().flex().items_center();
    Some(both.gap(px(6.)).child(label).child(resume))
}

impl Render for Status {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.0.read(cx);
        let figures = model.snapshot.as_ref().map(|s| figures(model, s, cx));
        let newest = model.history.points().back();
        let busiest = newest
            .and_then(|p| p.busiest.first())
            .map(|b| busiest(b, cx));
        let own = model.arrangement.row(std::process::id() as i32);
        let own = own.and_then(|r| {
            let cpu = format::percent(r.cpu_avg_pct?);
            let memory = r.footprint_bytes.map(format::bytes);
            let memory = memory.map(|m| format!(" · {m}")).unwrap_or_default();
            let help = "What Metron itself uses: CPU as % of one core over the last 60 s, \
                        and memory";
            Some(item("Metron", format!("{cpu}%{memory}")).help(help))
        });
        let red = Ink::Red.of(cx);
        let trouble = |name: &str, said: &String| {
            let text = div().min_w_0().truncate().child(said.clone());
            let line = label(name, red, text).min_w_0().text_color(red);
            line.says_itself(said.clone())
        };
        let recorded = model.recording.as_ref().map(|now| recording(now, cx));
        let not_recorded = model.recording_error.as_ref();
        let not_recorded = not_recorded.filter(|_| model.recording.is_none());
        // Scrolls when the window is too narrow for all of it.
        let figures = div()
            .id("figures")
            .flex_1()
            .min_w_0()
            .flex()
            .gap_4()
            .overflow_x_scroll()
            .children(figures.into_iter().flatten());
        div()
            .id("status bar")
            .role(Role::Group)
            .aria_label("Status bar")
            .w_full()
            .h(px(26.))
            .px_4()
            .flex()
            .items_center()
            .gap_4()
            .border_t_1()
            .border_color(look::status_rule(cx))
            .text_size(px(10.))
            .whitespace_nowrap()
            .font_features(even_digits())
            .child(figures)
            .children(paused(model.paused(), cx))
            .children(busiest)
            .children(own.map(|i| i.draw(cx)))
            .children(recorded)
            .children(not_recorded.map(|e| trouble("record", e)))
            .children(model.error.as_ref().map(|e| trouble("warning", e)))
    }
}
