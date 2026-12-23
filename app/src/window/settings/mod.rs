//! The settings: general ones, alerts, and the background recorder.

mod alerts;
pub(super) mod form;
mod recording;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::spoken::{Press, Spoken};
use super::{follow_appearance, window_actions};
use crate::draw::Ink;
use crate::icons::icon;
use crate::look;
use crate::model::Model;
use crate::recorder::Recorder;
use crate::settings::{SettingsTab, ThemeChoice};
use alerts::Alerts;

/// Title and tabs.
const BAR: f32 = 82.;
const MENU_BAR: &str = "Shows the CPU load, and turns orange after a spike and red after an alert. \
                        Metron then keeps running when you close its windows, without a Dock icon, \
                        and alert notifications still arrive.";

const SYSTEM: &str = if cfg!(target_os = "macos") {
    "Same as macOS"
} else if cfg!(windows) {
    "Same as Windows"
} else {
    "Same as system"
};
const THEMES: [(ThemeChoice, &str); 3] = [
    (ThemeChoice::System, SYSTEM),
    (ThemeChoice::Light, "Light"),
    (ThemeChoice::Dark, "Dark"),
];

const TABS: [(SettingsTab, &str, &str); 3] = [
    (SettingsTab::General, "General", "gear"),
    (SettingsTab::Alerts, "Alerts", "bell"),
    (SettingsTab::Recording, "Recording", "record"),
];

pub struct Settings {
    model: Entity<Model>,
    recorder: Entity<Recorder>,
    alerts: Entity<Alerts>,
    /// Has the keys when nothing else does: menus only reach what is focused.
    focus: FocusHandle,
    watch: Vec<Subscription>,
}

impl Settings {
    pub const SIZE: Size<Pixels> = size(px(620.), px(360. + BAR));

    pub fn options() -> WindowOptions {
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Settings".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            app_owns_titlebar_drag: true,
            ..Default::default()
        }
    }

    pub fn new(
        model: Entity<Model>,
        recorder: Entity<Recorder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = vec![
            cx.observe(&recorder, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            cx.on_release(|this, cx| this.recorder.update(cx, |r, cx| r.watch(false, cx))),
        ];
        let settings = Self {
            alerts: cx.new(|cx| Alerts::new(model.clone(), window, cx)),
            model,
            recorder,
            focus: cx.focus_handle(),
            watch,
        };
        settings.focus.focus(window, cx);
        settings.look_at_recorder(cx);
        settings
    }

    /// Follows the system's light and dark look from now on.
    pub fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.watch.push(follow_appearance(&self.model, window, cx));
    }

    fn tab(&self, cx: &App) -> SettingsTab {
        self.model.read(cx).settings().settings_tab
    }

    fn show(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        // A field that has the keys finishes first.
        self.focus.focus(window, cx);
        self.model
            .update(cx, |m, _| m.change(|s| s.settings_tab = tab));
        self.look_at_recorder(cx);
        cx.notify();
    }

    fn look_at_recorder(&self, cx: &mut Context<Self>) {
        let is_seen = self.tab(cx) == SettingsTab::Recording;
        self.recorder.update(cx, |r, cx| r.watch(is_seen, cx));
    }

    fn bar(&self, shown: SettingsTab, window: &Window, cx: &mut Context<Self>) -> Div {
        let [bar, ..] = look::bar(cx);
        let (ink, grey) = (cx.theme().foreground, cx.theme().muted_foreground);
        let title = TABS.iter().find(|t| t.0 == shown).map_or("", |t| t.1);
        let title_ink = if window.is_window_active() { ink } else { grey };
        let title = div()
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(title_ink)
            // The tab has the same name, and with it the same id.
            .child(
                div()
                    .id("title")
                    .child(title)
                    .role(Role::Heading)
                    .aria_label(title),
            );
        let tabs = TABS.map(|(tab, name, picture)| {
            let is_shown = tab == shown;
            let ink = if is_shown { Ink::Accent.of(cx) } else { grey };
            div()
                .id(name)
                .debug_selector(|| name.into())
                .occlude()
                .min_w(px(62.))
                .h(px(46.))
                .px(px(6.))
                .rounded(px(8.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .when(is_shown, |d| d.bg(cx.theme().foreground.opacity(0.07)))
                .child(icon(picture, 22., ink))
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(ink)
                        .child(name),
                )
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(is_shown)
                .on_press(cx.listener(move |this, _, window, cx| this.show(tab, window, cx)))
        });
        div()
            .flex_none()
            .w_full()
            .h(px(BAR))
            .bg(bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(title)
            .child(div().flex().justify_center().gap(px(4.)).children(tabs))
    }

    /// Light, dark, or whatever the system has.
    fn theme(&self, cx: &mut Context<Self>) -> Div {
        let now = self.model.read(cx).settings().theme;
        let choices = THEMES.map(|(theme, name)| {
            let choice = div()
                .id(name)
                .debug_selector(|| name.into())
                .child(name)
                .aria_label(name)
                .on_press(cx.listener(move |this, _, _, cx| {
                    this.model.update(cx, |m, _| m.change(|s| s.theme = theme));
                    look::choose(theme, cx);
                    cx.notify();
                }));
            (choice, theme == now)
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().child("Theme").says("Theme:", "Theme"))
            .child(form::choices("Theme", choices, cx))
    }

    fn general(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let theme = self.theme(cx);
        let name = "Show Metron in the menu bar";
        let is_on = self.model.read(cx).settings().shows_menu_bar;
        let flip = cx.listener(|this, _, _, cx| {
            this.model.update(cx, |m, cx| {
                m.change(|s| s.shows_menu_bar = !s.shows_menu_bar);
                cx.notify();
            });
            cx.notify();
        });
        let row = div()
            .flex()
            .gap(px(10.))
            .child(form::label(name, MENU_BAR, cx))
            .child(form::switch(name, is_on, true, window, cx).on_press(flip));
        div().pt(px(20.)).child(form::section(vec![theme, row], cx))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.tab(cx);
        let content = match shown {
            SettingsTab::General => self.general(window, cx).into_any_element(),
            SettingsTab::Alerts => self.alerts.clone().into_any_element(),
            SettingsTab::Recording => self.recording(window, cx).into_any_element(),
        };
        window_actions(div().track_focus(&self.focus))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.bar(shown, window, cx))
            .child(
                div()
                    .id("content")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(content),
            )
    }
}
