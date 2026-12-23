//! The first launch: what Metron is, and the two things that go on when its
//! window is closed. Both are off until the user turns them on.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_view::agent::AppLocation;

use super::fit;
use super::settings::form;
use super::spoken::{Press, Spoken};
use crate::NAME;
use crate::draw::Ink;
use crate::menus::{Accept, Decline};
use crate::model::Model;
use crate::recorder::Recorder;

const TITLE: &str = "Welcome to Metron";
const WHAT: &str = "See what every process does and which cores it runs on. Metron changes only \
                    what you click, never by itself. Quit always asks first.";
const BOTH: &str = "Two things can go on while its window is closed. Both are off until you turn \
                    them on.";
const RECORD: &str = "Record in the background";
const RECORD_HELP: &str = "Look up later what your Mac was doing. Every 2 seconds it notes the \
                           load, power and busiest processes. It keeps the last 7 days, up to 500 \
                           MB, and everything stays on this Mac.";
const MENU_BAR: &str = "Show Metron in the menu bar";
const MENU_BAR_HELP: &str = "The CPU load at a glance, and alerts while no window is open.";
const LATER: &str = "You can change both in Settings.";
const MOVE: &str = "Move Metron to Applications to turn this on.";

pub struct Welcome {
    model: Entity<Model>,
    recorder: Entity<Recorder>,
    records: bool,
    menu_bar: bool,
    /// Continue was pressed, and the recorder is being turned on.
    is_waiting: bool,
    focus: FocusHandle,
    _watch: [Subscription; 2],
}

impl Welcome {
    /// Without a note. It grows by itself.
    pub const SIZE: Size<Pixels> = size(px(520.), px(358.));

    pub fn new(
        model: Entity<Model>,
        recorder: Entity<Recorder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = [
            cx.observe_in(&recorder, window, |this, recorder, window, cx| {
                let is_done = this.is_waiting && !recorder.read(cx).is_busy;
                if is_done {
                    this.is_waiting = false;
                    // Otherwise it stays and says why.
                    if recorder.read(cx).failure().is_none() {
                        this.close(window, cx);
                    }
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        ];
        let welcome = Self {
            menu_bar: model.read(cx).settings().shows_menu_bar,
            model,
            recorder,
            records: false,
            is_waiting: false,
            focus: cx.focus_handle(),
            _watch: watch,
        };
        welcome.focus.focus(window, cx);
        welcome
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        // On the disk image it can't record, so it asks again in Applications.
        if self.recorder.read(cx).location == AppLocation::Permanent {
            self.model
                .update(cx, |m, _| m.change(|s| s.welcomed = true));
        }
        window.remove_window();
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_waiting {
            return;
        }
        let menu_bar = self.menu_bar;
        self.model.update(cx, |m, cx| {
            m.change(|s| s.shows_menu_bar = menu_bar);
            cx.notify();
        });
        if !self.records {
            return self.close(window, cx);
        }
        self.is_waiting = true;
        self.recorder.update(cx, |r, cx| r.turn_on(cx));
        cx.notify();
    }

    fn rows(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let recorder = self.recorder.read(cx);
        let can_wait = !self.is_waiting;
        let is_permanent = recorder.location == AppLocation::Permanent;
        let can_record = can_wait && is_permanent && recorder.can_change;
        let warns = |text: String| form::note("warning", Ink::Orange, text, cx);
        let row = |name, help, switch: Stateful<Div>| {
            let label = form::label(name, help, cx);
            // The text ends well before the switch.
            let label = label.max_w(px(400.));
            div()
                .flex()
                .justify_between()
                .gap(px(10.))
                .child(label)
                .child(switch)
        };
        let record = form::switch(RECORD, self.records, can_record, window, cx);
        let record = record.when(can_record, |d| {
            d.on_press(cx.listener(|this, _, _, cx| {
                this.records = !this.records;
                cx.notify();
            }))
        });
        let menu_bar = form::switch(MENU_BAR, self.menu_bar, can_wait, window, cx);
        let menu_bar = menu_bar.when(can_wait, |d| {
            d.on_press(cx.listener(|this, _, _, cx| {
                this.menu_bar = !this.menu_bar;
                cx.notify();
            }))
        });
        let mut rows = vec![row(RECORD, RECORD_HELP, record)];
        if !recorder.can_change {
            rows.push(warns(format!("{NAME} can't turn this on yet.")));
        } else if !is_permanent {
            rows.push(warns(MOVE.into()));
        }
        rows.push(row(MENU_BAR, MENU_BAR_HELP, menu_bar));
        if let Some(failure) = recorder.failure().filter(|_| can_wait) {
            rows.push(warns(failure.clone()));
        }
        rows
    }

    fn buttons(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let grey = cx.theme().muted_foreground;
        let is_ready = !self.is_waiting;
        let not_now = cx.listener(|this, _, window, cx| this.close(window, cx));
        let accept = cx.listener(|this, _, window, cx| this.accept(window, cx));
        // The one that Return presses.
        let is_marked = is_ready && window.is_window_active();
        let accept = form::button("Continue", is_ready, cx, accept);
        let accept = accept.when(is_marked, |d| d.bg(Ink::Accent.of(cx)).text_color(white()));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(grey)
                    .child(div().child(LATER).says_itself(LATER)),
            )
            .children(self.is_waiting.then(|| Spinner::new().small().color(grey)))
            .child(form::button("Not Now", is_ready, cx, not_now))
            .child(accept)
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = |text: &'static str| div().child(text).says_itself(text);
        let title = div()
            .text_size(px(22.))
            .line_height(px(26.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(TITLE)
            .heads(TITLE);
        let words = div()
            .p(px(24.))
            .pb(px(19.5))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(title)
            .child(text(WHAT))
            .child(text(BOTH).text_color(cx.theme().muted_foreground));
        let content = div()
            .id("welcome")
            .role(Role::Group)
            .aria_label(TITLE)
            .w_full()
            .child(words)
            .child(form::section(self.rows(window, cx), cx))
            .child(self.buttons(window, cx).p(px(24.)));
        div()
            .key_context("Welcome")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Decline, window, cx| {
                if !this.is_waiting {
                    this.close(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Accept, window, cx| this.accept(window, cx)))
            .size_full()
            .bg(cx.theme().background)
            .text_size(px(13.))
            .line_height(px(16.))
            .text_color(cx.theme().foreground)
            .child(fit(content))
    }
}
