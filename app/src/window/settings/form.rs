//! What the settings are made of, as macOS groups them.

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::draw::Ink;
use crate::icons::icon;
use crate::look;
use crate::window::spoken::{Press, Spoken};

/// Rows on a common ground, with lines between them.
pub fn section(rows: Vec<Div>, cx: &App) -> Div {
    let [back, rule] = look::form(cx);
    let count = rows.len();
    let rows = rows.into_iter().enumerate().flat_map(move |(i, row)| {
        let line = (i + 1 < count).then(|| div().mx(px(10.)).h(px(1.)).bg(rule));
        [Some(row.p(px(10.))), line].into_iter().flatten()
    });
    div()
        .mx(px(20.))
        .rounded(px(12.))
        .bg(back)
        .text_size(px(13.))
        .line_height(px(16.))
        .children(rows)
}

/// The name of the section below it.
pub fn heading(name: &'static str) -> Stateful<Div> {
    div()
        .mt(px(30.))
        .mb(px(10.))
        .mx(px(30.))
        .text_size(px(13.))
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(name)
        .heads(name)
}

/// A name and what it means below it.
pub fn label(name: impl Into<SharedString>, help: &'static str, cx: &App) -> Div {
    let name = name.into();
    let id = SharedString::from(format!("{name}:"));
    let help = div()
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(cx.theme().muted_foreground)
        .child(help)
        .says_itself(help);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        // Its switch has the name for an id.
        .child(div().child(name.clone()).says(id, name))
        .child(help)
}

/// Something about the state, after its icon.
pub fn note(name: &'static str, ink: Ink, text: impl Into<SharedString>, cx: &App) -> Div {
    let text = text.into();
    // Those of the title bar have more room around them.
    let (side, left) = if name == "warning" {
        (14., 1.)
    } else {
        (19., -1.5)
    };
    let picture = icon(name, side, ink.of(cx));
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .gap(px(10.))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .flex()
                .items_center()
                .child(picture.ml(px(left))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(text.clone())
                .says_itself(text),
        )
}

/// A switch. Coloured only in the window that has the keys, as on macOS.
pub fn switch(
    name: &'static str,
    is_on: bool,
    is_enabled: bool,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let [on, off, dimmed] = look::switch(cx);
    let on = if window.is_window_active() {
        Ink::Accent.of(cx)
    } else {
        on
    };
    let track = match (is_on, is_enabled) {
        (true, true) => on,
        (true, false) => on.opacity(0.5),
        (false, true) => off,
        (false, false) => dimmed,
    };
    let thumb = div()
        .absolute()
        .top(px(1.5))
        .map(|d| {
            if is_on {
                d.right(px(1.5))
            } else {
                d.left(px(1.5))
            }
        })
        .w(px(21.))
        .h(px(13.))
        .rounded_full()
        .bg(white().opacity(if is_enabled { 1. } else { 0.9 }));
    div()
        .id(name)
        .debug_selector(|| name.into())
        .relative()
        .flex_none()
        .w(px(36.))
        .h(px(16.))
        .rounded_full()
        .bg(track)
        .child(thumb)
        .role(Role::Switch)
        .aria_label(name)
        .aria_toggled(is_on.into())
}

/// One of several, side by side. Each has its name and whether it counts.
pub fn choices(
    name: &'static str,
    all: impl IntoIterator<Item = (Stateful<Div>, bool)>,
    cx: &App,
) -> Stateful<Div> {
    let [ground, chosen] = look::choices(cx);
    let all = all.into_iter().map(|(choice, is_chosen)| {
        choice
            .h_full()
            .px(px(12.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .when(is_chosen, |d| d.bg(chosen))
            .role(Role::RadioButton)
            .aria_toggled(is_chosen.into())
    });
    div()
        .id(name)
        .flex_none()
        .h(px(24.))
        .p(px(2.))
        .rounded(px(7.))
        .flex()
        .bg(ground)
        .role(Role::RadioGroup)
        .aria_label(name)
        .children(all)
}

/// A box with a check mark.
pub fn checkbox(id: String, name: impl Into<SharedString>, is_on: bool, cx: &App) -> Stateful<Div> {
    let ink = cx.theme().foreground;
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .flex_none()
        .size(px(16.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .bg(ink.opacity(if is_on { 0.14 } else { 0.1 }))
        .when(is_on, |d| d.child(icon("check", 12., ink)))
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_toggled(is_on.into())
}

/// A button, which does nothing while it is greyed out.
pub fn button(
    name: &'static str,
    is_enabled: bool,
    cx: &App,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let [usual, pressed, disabled] = look::form_button(cx);
    let ink = cx.theme().foreground;
    div()
        .id(name)
        .debug_selector(|| name.into())
        .flex_none()
        .h(px(24.))
        .px(px(12.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .role(Role::Button)
        .aria_label(name)
        .child(name)
        .map(|d| {
            if is_enabled {
                d.bg(usual).active(|d| d.bg(pressed)).on_press(press)
            } else {
                d.bg(disabled).text_color(ink.opacity(0.3))
            }
        })
}
