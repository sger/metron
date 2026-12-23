//! Window › Insights: how much CPU time each process name has used since
//! Metron started, its peak, its spikes, starts and exits.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use metron_view::TotalsColumn;

use super::spoken::{Press, Spoken};
use super::totals::Totals;
use super::{bar, frame, live, window_actions};
use crate::icons::icon;
use crate::menus;
use crate::model::Model;
use crate::sampling::{Sampling, Viewer};

const SEARCH: std::ops::RangeInclusive<f32> = 120.0..=220.;
const EMPTY: &str = "Collecting";
const EMPTY_HELP: &str = "Totals per process name appear after the next tick.";

pub struct Insights {
    model: Entity<Model>,
    /// Counts, unless the data is made up.
    sampling: Option<Entity<Sampling>>,
    pub(super) totals: Entity<Totals>,
    search: Entity<InputState>,
    watch: Vec<Subscription>,
}

impl Insights {
    pub const SIZE: Size<Pixels> = size(px(900.), px(460. + bar::HEIGHT));
    pub const LEAST: Size<Pixels> = size(px(560.), px(300. + bar::HEIGHT));

    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let width = |window: &Window| f32::from(window.viewport_size().width);
        let columns = TotalsColumn::live();
        let totals = cx.new(|cx| Totals::new(columns, None, width(window), window, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let watch = vec![
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = search.read(cx).value().to_string();
                    this.totals.update(cx, |t, cx| t.search(text, cx));
                }
            }),
            cx.observe_window_bounds(window, move |this, window, cx| {
                this.totals.update(cx, |t, cx| t.fit(width(window), cx));
                let frame = frame(window, cx);
                this.model.update(cx, |m, _| {
                    m.adjust(|s| s.insights_window = frame.or(s.insights_window.take()));
                });
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.on_focus_lost(window, |this, window, cx| {
                this.totals.update(cx, |t, cx| t.focus(window, cx));
            }),
        ];
        let mut insights = Self {
            model,
            sampling: None,
            totals,
            search,
            watch,
        };
        insights.totals.update(cx, |t, cx| t.focus(window, cx));
        insights.update(cx);
        insights
    }

    /// Counts on with every sample from now on.
    pub fn sample(
        &mut self,
        sampling: Entity<Sampling>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (viewer, model) = (Viewer::Insights, &self.model);
        let live = live(viewer, model, &sampling, window, cx, Self::update);
        self.watch.extend(live);
        self.sampling = Some(sampling);
    }

    /// Takes over the newest totals.
    fn update(&mut self, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        if let Some(insights) = &model.insights {
            let (rows, clock) = (insights.rows.clone(), model.clock.clone());
            self.totals.update(cx, |t, cx| t.show(rows, clock, cx));
        }
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        if let Some(sampling) = &self.sampling {
            sampling.update(cx, |s, cx| s.reset_insights(cx));
        }
        self.update(cx);
    }

    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let model = self.model.read(cx);
        let since = model.insights.as_ref().and_then(|i| i.since_ms);
        let since = since.map(|ms| format!("since {}", model.clock.time(ms)));
        let room = f32::from(window.viewport_size().width);
        let search = (room - 400.).clamp(*SEARCH.start(), *SEARCH.end());
        let reset = bar::Item::once("reset", "Reset", 18., "Start counting again from now");
        let reset = reset.draw(window, cx);
        let reset = reset.on_press(cx.listener(|this, _, _, cx| this.reset(cx)));
        bar::frame("Insights", since, window, cx)
            .child(bar::capsule(search + 16., 36., cx).child(reset))
            .child(bar::search(&self.search, search, window, cx))
    }

    /// Not while the window waits for its first totals.
    fn nothing_yet(&self, cx: &App) -> Option<Div> {
        let model = self.model.read(cx);
        let is_empty = model.insights.as_ref().is_some_and(|i| i.rows.is_empty());
        if !is_empty && model.snapshot.is_some() {
            return None;
        }
        let grey = cx.theme().muted_foreground;
        let text = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_color(grey)
            .child(icon("insights", 49., grey.opacity(0.6)))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(EMPTY)
                    .says_itself(EMPTY),
            )
            .child(
                div()
                    .mt(px(5.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .child(EMPTY_HELP)
                    .says_itself(EMPTY_HELP),
            );
        Some(text)
    }
}

impl Render for Insights {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window_actions(div())
            .on_action(cx.listener(|this, _: &menus::Find, window, cx| {
                this.search
                    .update(cx, |search, cx| search.focus(window, cx));
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.bar(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.totals.clone())
                    .children(self.nothing_yet(cx)),
            )
    }
}
