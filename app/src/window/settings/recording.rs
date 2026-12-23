//! The background recorder's switch, state and history.

use std::path::Path;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_view::agent::{AgentProblem, AgentState, AppLocation};
use metron_view::format;

use super::{Settings, form};
use crate::NAME;
use crate::draw::Ink;
use crate::recorder::{Recorder, confirmation};
use crate::window::ask;
use crate::window::spoken::{Press, Spoken};

const RECORD: &str = "Record in the background";
const WHAT: &str = "Keeps a history while Metron is closed: every 2 seconds the core, power and \
                    temperature figures and the busiest processes, plus spikes and alerts. It only \
                    reads, and everything stays on this Mac.";
const KEEPS: &str = "Keeps the last 7 days, up to 500 MB.";
const MOVE: &str = "Move Metron to Applications first. This copy is running from a temporary place \
                    that won't be there at the next login.";

fn text(problem: &AgentProblem) -> String {
    match problem {
        AgentProblem::ProgramMissing => {
            "The copy of Metron it runs is gone; it was probably moved.".into()
        }
        AgentProblem::WaitingForApproval => {
            "It hasn't started. macOS may be asking whether it may run: allow it in System \
             Settings › Privacy & Security."
                .into()
        }
        AgentProblem::NotRunning => "It isn't running.".into(),
        AgentProblem::Outdated(version) => format!("It is still running version {version}."),
        AgentProblem::Failing(reason) => format!("Recording is paused: {reason}"),
    }
}

fn repair_title(problem: &AgentProblem) -> &'static str {
    match problem {
        AgentProblem::NotRunning => "Start",
        AgentProblem::WaitingForApproval => "Try Again",
        _ => "Fix",
    }
}

impl Settings {
    fn tell_recorder(
        &self,
        cx: &mut Context<Self>,
        wish: fn(&mut Recorder, &mut Context<Recorder>),
    ) {
        self.recorder.update(cx, wish);
    }

    pub(super) fn recording(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .pt(px(20.))
            .child(form::section(self.state(window, cx), cx))
            .child(form::heading("History"))
            .child(form::section(vec![self.history(cx)], cx))
    }

    fn state(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let recorder = self.recorder.read(cx);
        let is_on = recorder.is_on();
        let is_permanent = recorder.location == AppLocation::Permanent;
        let can_turn = recorder.can_change
            && !recorder.is_busy
            && recorder.status.is_some()
            && (is_permanent || is_on);
        let warns = |text: String| form::note("warning", Ink::Orange, text, cx);
        let press = cx.listener(move |this, _, _, cx| {
            let wish = if is_on {
                Recorder::turn_off
            } else {
                Recorder::turn_on
            };
            this.tell_recorder(cx, wish);
        });
        let switch = form::switch(RECORD, is_on, can_turn, window, cx);
        let mut rows = vec![
            div()
                .flex()
                .gap(px(10.))
                .child(form::label(RECORD, WHAT, cx))
                .child(switch.when(can_turn, |d| d.on_press(press))),
        ];
        if !recorder.can_change {
            let text = format!("{NAME} only shows this. Turn it on or off in Metron.");
            let grey = cx.theme().muted_foreground;
            let line = div().text_color(grey).child(text.clone());
            rows.push(div().child(line.says_itself(text)));
        } else if !is_permanent {
            rows.push(warns(MOVE.into()));
        }
        if recorder.is_busy {
            let grey = cx.theme().muted_foreground;
            let words = div().text_color(grey).child("Working…");
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Spinner::new().small().color(grey))
                    .child(words.says_itself("Working…")),
            );
        } else if let Some(problem) = recorder.problem() {
            let can_repair = problem.can_repair() && is_permanent && recorder.can_change;
            let note = warns(text(&problem));
            rows.push(if can_repair {
                let press = cx.listener(|this, _, _, cx| this.tell_recorder(cx, Recorder::turn_on));
                let button = form::button(repair_title(&problem), true, cx, press);
                // Its text stands beside the first line.
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(note.pt(px(4.)))
                    .child(button)
            } else {
                note
            });
        } else if recorder.status.as_ref().map(|s| s.state) == Some(AgentState::Recording) {
            let text = if is_on {
                "Recording"
            } else {
                "Recording, started with “metron agent run” in Terminal"
            };
            rows.push(form::note("record", Ink::Red, text, cx));
        }
        if let Some(failure) = recorder.failure() {
            rows.push(warns(failure.clone()));
        }
        rows
    }

    fn size(&self, cx: &App) -> String {
        let status = self.recorder.read(cx).status.as_ref();
        let Some(status) = status.filter(|s| s.history_bytes > 0) else {
            return "Nothing recorded yet".into();
        };
        let size = format::file_size(status.history_bytes);
        let clock = &self.model.read(cx).clock;
        match status.first_record_ms {
            Some(first) => format!("{size} since {}", clock.date_and_time(first)),
            None => size,
        }
    }

    fn history(&self, cx: &mut Context<Self>) -> Div {
        let recorder = self.recorder.read(cx);
        let status = recorder.status.as_ref();
        let folder = status.filter(|s| s.history_bytes > 0);
        let folder = folder.map(|s| s.history.clone());
        let has_any = folder.is_some();
        let can_delete = has_any && recorder.can_change && !recorder.is_busy;
        let show = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(folder) = &folder {
                cx.open_with_system(Path::new(folder));
            }
        };
        let delete = cx.listener(|this, _, _, cx| {
            let actions = this.model.read(cx).actions.clone();
            let agreed = |this: &mut Self, cx: &mut Context<Self>| {
                this.tell_recorder(cx, Recorder::delete_history);
            };
            ask(actions, confirmation(), agreed, cx);
        });
        let buttons = div()
            .flex_none()
            .flex()
            .gap(px(10.))
            // Beside the first line.
            .mt(px(-4.))
            .mb(px(-10.))
            .child(form::button("Show in Finder", has_any, cx, show))
            .child(form::button("Delete History…", can_delete, cx, delete));
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(form::label(self.size(cx), KEEPS, cx))
            .child(buttons)
    }
}
