//! Help › What Metron Can Read Here: every source, and why one is missing.
//! The copy for a bug report has no process, user or drive names.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_view::SourceReport;
use metron_view::sources::{Machine, SourceLine, SourceState};

use super::settings::form;
use super::spoken::Spoken;
use super::{live, window_actions};
use crate::draw::Ink;
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::sampling::{Sampling, Viewer};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const NOTE: &str = "Something missing or wrong? Copy this into a bug report. It has no process or \
                    user names.";

pub struct Sources {
    model: Entity<Model>,
    is_copied: bool,
    /// Has the keys: menus only reach what is focused.
    focus: FocusHandle,
    watch: Vec<Subscription>,
}

impl Sources {
    pub const TITLE: &str = "What Metron Can Read Here";
    pub const SIZE: Size<Pixels> = size(px(620.), px(620.));
    pub const LEAST: Size<Pixels> = size(px(520.), px(360.));

    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let watch = vec![
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            cx.observe_window_bounds(window, |_, _, cx| cx.notify()),
        ];
        Self {
            model,
            is_copied: false,
            focus,
            watch,
        }
    }

    /// Looks again with every sample from now on.
    pub fn sample(
        &mut self,
        sampling: Entity<Sampling>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (viewer, model) = (Viewer::Sources, &self.model);
        let live = live(viewer, model, &sampling, window, cx, |_, cx| cx.notify());
        self.watch.extend(live);
    }

    fn report(&self, cx: &App) -> Option<SourceReport> {
        let model = self.model.read(cx);
        let (snapshot, topology) = (model.snapshot.as_ref()?, model.topology.as_ref()?);
        Some(SourceReport::new(snapshot, topology))
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(report) = self.report(cx) else {
            return;
        };
        let model = self.model.read(cx);
        let computer = (model.reads.computer)();
        let chip = model.topology.as_ref().map_or("?", |t| &t.chip);
        let text = report.text(Machine {
            version: VERSION,
            model: &computer.model,
            chip,
            system: &computer.system,
        });
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.is_copied = true;
        cx.notify();
    }

    /// Until the first sample, or if there is none.
    fn nothing(&self, cx: &App) -> Div {
        let grey = cx.theme().muted_foreground;
        let content = div()
            .size_full()
            .p(px(20.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .text_color(grey);
        let Some(error) = self.model.read(cx).error.clone() else {
            let text = SourceState::Waiting.text();
            return content.child(div().child(text).says_itself(text));
        };
        let title = "Metron can’t read anything";
        content
            .child(icon("warning", 40., grey))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(px(17.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .child(title)
                    .says_itself(title),
            )
            .child(div().mt(px(5.)).child(error.clone()).says_itself(error))
    }
}

fn sign(state: SourceState, cx: &App) -> Svg {
    let grey = cx.theme().muted_foreground;
    let (name, ink) = match state {
        SourceState::Works => ("works", Ink::Green.of(cx)),
        SourceState::Partly => ("partly", Ink::Orange.of(cx)),
        SourceState::Fails => ("fails", Ink::Red.of(cx)),
        SourceState::Absent => ("absent", grey),
        SourceState::Waiting => ("waiting", grey),
    };
    icon(name, 14., ink)
}

/// "Fans: Works. 1 fan."
fn sentence(line: &SourceLine) -> String {
    let text = format!("{}: {}.", line.name, line.state.text());
    if line.detail.is_empty() {
        text
    } else {
        format!("{text} {}", line.detail)
    }
}

fn row(line: &SourceLine, is_last: bool, cx: &App) -> Stateful<Div> {
    let grey = cx.theme().muted_foreground;
    let detail = (!line.detail.is_empty()).then(|| {
        div()
            .mt(px(1.))
            .text_size(px(12.))
            .line_height(px(15.))
            .text_color(grey)
            .child(line.detail.clone())
    });
    let text = div()
        .flex_1()
        .min_w_0()
        .pt(px(5.))
        .pb(px(4.))
        .when(!is_last, |d| d.border_b_1())
        .border_color(cx.theme().border)
        .flex()
        .child(div().w(px(178.)).flex_none().child(line.name))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(line.state.text())
                .children(detail),
        );
    div()
        .mx(px(16.))
        .flex()
        .child(
            div()
                .w(px(26.))
                .flex_none()
                .pt(px(6.5))
                .pl(px(2.))
                .child(sign(line.state, cx)),
        )
        .child(text)
        .says(line.name, sentence(line))
}

impl Render for Sources {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = window_actions(div().track_focus(&self.focus))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .line_height(px(16.));
        let Some(report) = self.report(cx) else {
            return root.child(self.nothing(cx));
        };
        let last = report.lines.len() - 1;
        let lines = report.lines.iter().enumerate();
        let lines: Vec<_> = lines.map(|(i, l)| row(l, i == last, cx)).collect();
        let name = if self.is_copied { "Copied" } else { "Copy" };
        let copy = cx.listener(|this, _: &ClickEvent, _, cx| this.copy(cx));
        let foot = div()
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .p(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .text_color(cx.theme().muted_foreground)
                    .child(NOTE)
                    .says_itself(NOTE),
            )
            .child(form::button(name, true, cx, copy).bg(look::button(cx)[0]));
        root.child(
            div()
                .id("sources")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .py(px(10.))
                .children(lines),
        )
        .child(foot)
    }
}
