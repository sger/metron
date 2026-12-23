//! What a click on the icon in the menu bar opens: the load, the busiest
//! apps, the last spikes and alerts, and whether the recorder runs. A window
//! of its own, just as high as what is in it.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_model::Event;
use metron_sampler::{Snapshot, SourceStatus};
use metron_view::agent::AgentState;
use metron_view::busiest::{BusyApp, busiest_apps};
use metron_view::events::{MarkerKind, process_names};
use metron_view::format;

use super::fit;
use super::inspector::parts::button;
use super::spoken::{Press, Spoken};
use super::tip::Tip;
use crate::draw::{Ink, even_digits, text_width};
use crate::history::Subject;
use crate::icons::{AppIcons, icon};
use crate::look;
use crate::menu_bar::leave;
use crate::menus::{self, ClosePanel};
use crate::model::Model;
use crate::recorder::Recorder;
use crate::windows::{self, Place};

const PADDING: f32 = 12.;
/// Around the lines between the parts.
const GAP: f32 = 10.;
const FIGURE: f32 = 16.;
const FIGURE_GAP: f32 = 6.;
const HEADING: f32 = 13.;
const LINE: f32 = 15.;
const EVENT: f32 = 15.5;
const LINE_GAP: f32 = 3.;
const BUTTON: f32 = 20.;
const APPS: usize = 5;

/// How high `count` lines are.
fn stack(count: usize, line: f32, gap: f32) -> f32 {
    count as f32 * (line + gap) - if count > 0 { gap } else { 0. }
}

/// A name, how full its bar is, and what it says.
struct Figure {
    name: String,
    load: Option<(f64, Option<Ink>)>,
    value: String,
}

fn figures(s: &Snapshot) -> Vec<Figure> {
    let load = |name: &str, pct: f64, ink, mhz: Option<u32>| {
        let at = mhz.map(|mhz| format!(" · {}", format::ghz(mhz)));
        Figure {
            name: name.to_owned(),
            load: Some((pct, ink)),
            value: format::whole_percent(pct) + &at.unwrap_or_default(),
        }
    };
    let mut all = vec![load("CPU", s.cpu_total_pct, None, None)];
    let tiers = s.tiers.iter().enumerate();
    all.extend(tiers.map(|(i, t)| load(&t.name, t.load_pct, Some(Ink::tier(i)), t.freq_mhz)));
    // Read only while the panel is open, so they come a moment later.
    let is_pending = s.power_status == SourceStatus::NotRead;
    let watts = s.power.as_ref().map(|p| format::watts(p.chip_w));
    let heat = s.temps.as_ref().and_then(|t| t.cpu_c);
    let heat = heat.map(|c| format!("{} °C", c.round() as i64));
    for (name, value) in [("Chip power", watts), ("CPU temperature", heat)] {
        if let Some(value) = value.or_else(|| is_pending.then(|| "–".into())) {
            all.push(Figure {
                name: name.to_owned(),
                load: None,
                value,
            });
        }
    }
    all
}

pub struct Panel {
    model: Entity<Model>,
    recorder: Entity<Recorder>,
    icons: AppIcons,
    focus: FocusHandle,
    /// It has had the keys. Losing them closes it.
    was_active: bool,
    _watch: Vec<Subscription>,
}

impl Panel {
    pub const WIDTH: Pixels = px(290.);

    /// As high as everything in it, line by line as `render` draws it, so
    /// that it opens at its size.
    pub fn height(model: &Model) -> Pixels {
        let top = match &model.snapshot {
            Some(s) => {
                let apps = busiest_apps(s, APPS).len();
                let apps = HEADING + LINE_GAP + stack(apps, LINE, LINE_GAP);
                stack(figures(s).len(), FIGURE, FIGURE_GAP) + GAP * 2. + 1. + apps
            }
            None => FIGURE,
        };
        let events = match model.activity.recent().len() {
            0 => LINE,
            count => stack(count, EVENT, LINE_GAP),
        };
        let lines = 3. * (GAP * 2. + 1.);
        px((top + events + LINE + BUTTON + lines + PADDING * 2.).ceil())
    }

    pub fn new(
        model: Entity<Model>,
        recorder: Entity<Recorder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = vec![
            cx.observe(&recorder, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active() {
                    this.was_active = true;
                } else if this.was_active {
                    window.remove_window();
                }
            }),
        ];
        let panel = Self {
            model,
            recorder,
            icons: AppIcons::new(14),
            focus: cx.focus_handle(),
            was_active: false,
            _watch: watch,
        };
        panel.focus.focus(window, cx);
        panel
    }

    fn figures(all: &[Figure], window: &Window, cx: &App) -> Div {
        let widest = |texts: &mut dyn Iterator<Item = &String>| {
            let width = |t: &String| text_width(t, 13., FontWeight::NORMAL, window, cx);
            px(texts.map(width).fold(0., f32::max).ceil())
        };
        // The bars all start and end at the same place.
        let loads = || all.iter().filter(|f| f.load.is_some());
        let names = widest(&mut loads().map(|f| &f.name));
        let values = widest(&mut loads().map(|f| &f.value));
        let rows = all.iter().map(|figure| {
            let name = div().child(figure.name.clone());
            let bar = figure.load.map(|(pct, ink)| {
                let ink = ink.map_or(cx.theme().foreground, |ink| ink.of(cx));
                let full = (pct / 100.).clamp(0., 1.) as f32;
                let bar = div().h_full().w(relative(full)).rounded_full().bg(ink);
                div()
                    .flex_1()
                    .h(px(5.))
                    .rounded_full()
                    .bg(look::track(cx))
                    .child(bar)
            });
            let has_bar = bar.is_some();
            let value = div().flex().justify_end().child(figure.value.clone());
            let spoken = format!("{}, {}", figure.name, figure.value);
            div()
                .h(px(FIGURE))
                .flex()
                .items_center()
                .gap_2()
                .child(name.flex_none().when(has_bar, |d| d.w(names)))
                .children(bar)
                .when(!has_bar, |d| d.child(div().flex_1()))
                .child(value.flex_none().when(has_bar, |d| d.w(values)))
                .says(figure.name.clone(), spoken)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(FIGURE_GAP))
            .text_size(px(13.))
            .line_height(px(FIGURE))
            .children(rows)
    }

    /// A line that can be clicked, with its figure at the right.
    fn line(
        id: impl Into<ElementId>,
        height: f32,
        picture: AnyElement,
        name: String,
        value: String,
        cx: &App,
    ) -> Stateful<Div> {
        let spoken = name.clone();
        div()
            .id(id)
            .h(px(height))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .ml(px(2.))
                    .text_color(cx.theme().muted_foreground)
                    .child(value.clone()),
            )
            .role(Role::Button)
            .aria_label(spoken)
            .aria_value(value)
    }

    /// Who is busy; a click opens the main window at it.
    fn apps(&mut self, apps: Vec<BusyApp>, cx: &mut Context<Self>) -> Div {
        let title = "Busiest apps";
        let heading = div()
            .h(px(HEADING))
            .text_size(px(10.))
            .line_height(px(HEADING))
            .text_color(cx.theme().muted_foreground)
            .child(title)
            .heads(title);
        let lines: Vec<_> = apps
            .into_iter()
            .map(|app| {
                let picture = match self.icons.picture(app.path.as_deref()) {
                    Some(picture) => img(picture).flex_none().size(px(14.)).into_any_element(),
                    None => div().flex_none().size(px(14.)).into_any_element(),
                };
                let value = format!("{}%", format::percent(app.cpu_pct));
                let id = ("app", app.row_id as u32 as u64);
                let selector = format!("busy {}", app.name);
                Self::line(id, LINE, picture, app.name.clone(), value, cx)
                    .debug_selector(move || selector)
                    .tip(|_| Some("Show it in Metron. 100% is one busy core.".into()))
                    .on_press(cx.listener(move |this, _, window, cx| {
                        let (model, app) = (this.model.clone(), app.clone());
                        this.leave(window, cx, move |cx| {
                            windows::show(Place::Main, cx);
                            model.update(cx, |m, cx| {
                                m.find(&app);
                                cx.notify();
                            });
                        });
                    }))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(LINE_GAP))
            .child(heading)
            .children(lines)
    }

    fn events(&self, cx: &mut Context<Self>) -> Div {
        let model = self.model.read(cx);
        let (events, clock) = (model.activity.recent().to_vec(), model.clock.clone());
        if events.is_empty() {
            let text = "No spikes or alerts";
            let line = div().h(px(LINE)).text_color(cx.theme().muted_foreground);
            return div().child(line.child(text).says_itself(text));
        }
        let line = |(i, event): (usize, Event)| {
            let (picture, ink) = match MarkerKind::of(event.kind) {
                Some(MarkerKind::Alert) => ("alert", Ink::Red),
                _ => ("spike", Ink::Orange),
            };
            let picture = icon(picture, 14., ink.of(cx)).ml(px(-1.)).mr(px(-1.));
            let picture = picture.into_any_element();
            let time = clock.time(event.time_ms);
            let subject = Subject::Moment(event.time_ms, process_names(&event));
            let detail = event.detail;
            // Without the recorder the Timeline doesn't have it.
            let is_recorded = windows::records(cx);
            let help = if is_recorded {
                format!("{detail}. Click to show it in the Timeline.")
            } else {
                format!("{detail}. Click to open Metron.")
            };
            Self::line(("event", i), EVENT, picture, event.name, time, cx)
                .debug_selector(move || format!("event {i}"))
                .tip(move |_| Some(help.clone()))
                .on_press(cx.listener(move |this, _, window, cx| {
                    let subject = subject.clone();
                    this.leave(window, cx, |cx| windows::show_event(subject, cx));
                }))
        };
        let lines: Vec<_> = events.into_iter().enumerate().map(line).collect();
        div().flex().flex_col().gap(px(LINE_GAP)).children(lines)
    }

    fn recording(&self, cx: &App) -> Div {
        let recorder = self.recorder.read(cx);
        let state = recorder.status.as_ref().map(|s| s.state);
        let (picture, ink, text) = if recorder.problem().is_some() {
            let text = "Background recording needs attention";
            ("warning", Ink::Orange.of(cx), text)
        } else if state == Some(AgentState::Recording) {
            ("record", Ink::Red.of(cx), "Recording in the background")
        } else {
            let grey = cx.theme().muted_foreground;
            ("not-recording", grey, "Not recording in the background")
        };
        div()
            .h(px(LINE))
            .flex()
            .items_center()
            .gap(px(5.))
            .child(icon(picture, 18., ink).ml(px(-2.)).mr(px(-1.)))
            .child(div().child(text).says_itself(text))
    }

    /// Closes the panel and goes on in a window.
    fn leave(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut App) + 'static,
    ) {
        leave(window, cx, |cx| {
            then(cx);
            cx.activate(true);
        });
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let small = |id, picture, cx: &App| {
            let ink = cx.theme().foreground;
            button(id, true, cx)
                .w(px(33.5))
                .child(icon(picture, 15., ink))
                .tip(move |_| Some(id.into()))
        };
        let settings =
            small("Settings", "gear", cx).on_press(cx.listener(|this, _, window, cx| {
                this.leave(window, cx, |cx| windows::show(Place::Settings, cx));
            }));
        let quit = small("Quit Metron", "power", cx)
            .on_press(|_, window, cx| window.dispatch_action(Box::new(menus::Quit), cx));
        let open = button("Open Metron", true, cx).child("Open Metron");
        let open = open.on_press(cx.listener(|this, _, window, cx| {
            this.leave(window, cx, |cx| windows::show(Place::Main, cx));
        }));
        let timeline = button("Timeline", true, cx).child("Timeline");
        let timeline = timeline.on_press(cx.listener(|this, _, window, cx| {
            this.leave(window, cx, |cx| windows::show(Place::Timeline, cx));
        }));
        div()
            .h(px(BUTTON))
            .flex()
            .gap_2()
            .child(open)
            .child(timeline)
            .child(div().flex_1())
            .child(settings)
            .child(quit)
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [back, edge] = look::popover(cx);
        let rule = move || {
            let line = div().flex_none().h(px(1.)).w_full();
            line.bg(edge.opacity(0.7))
        };
        let model = self.model.read(cx);
        let mut parts = vec![];
        match (model.snapshot.clone(), model.error.clone()) {
            (Some(s), _) => {
                parts.push(Self::figures(&figures(&s), window, cx));
                parts.push(self.apps(busiest_apps(&s, APPS), cx));
            }
            (None, error) => {
                let text = error.unwrap_or_else(|| "Sampling…".into());
                let line = div().h(px(FIGURE)).text_color(cx.theme().muted_foreground);
                parts.push(div().child(line.child(text.clone()).says_itself(text)));
            }
        }
        parts.push(self.events(cx));
        parts.push(self.recording(cx));
        parts.push(self.buttons(cx));
        let count = parts.len();
        let parts = parts.into_iter().enumerate().flat_map(|(i, part)| {
            let line = (i + 1 < count).then(rule);
            [Some(part.flex_none()), line].into_iter().flatten()
        });
        let content = div()
            .id("panel")
            .debug_selector(|| "panel".into())
            .role(Role::Group)
            .aria_label("Metron")
            .p(px(PADDING))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(parts);
        div()
            .key_context("Panel")
            .track_focus(&self.focus)
            .on_action(|_: &ClosePanel, window, _| window.remove_window())
            .on_action(|_: &menus::CloseWindow, window, _| window.remove_window())
            .size_full()
            .overflow_hidden()
            .bg(back)
            .text_size(px(12.))
            .line_height(px(LINE))
            .text_color(cx.theme().foreground)
            .font_features(even_digits())
            .child(fit(content))
    }
}
