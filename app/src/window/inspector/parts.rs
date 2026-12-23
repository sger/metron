//! What the inspector's sections are made of.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::draw::{MEDIUM, even_digits, text_width};
use crate::icons::icon;
use crate::look;
use crate::window::Reveal;
use crate::window::spoken::{Press, Spoken};
use crate::window::tip::Tip;

pub fn section() -> Div {
    div().flex().flex_col().gap(px(4.))
}

/// The name of a section, and what stands at its right end.
pub fn heading(name: &'static str) -> Div {
    let name = div()
        .text_size(px(13.))
        .line_height(px(16.))
        .font_weight(FontWeight::BOLD)
        .child(name)
        .heads(name);
    div().flex().items_center().justify_between().child(name)
}

/// Text that can be selected and copied.
pub fn text(id: impl Into<ElementId>, text: impl Into<SharedString>, cx: &App) -> Label {
    Label::new(text)
        .id(id)
        .selectable(true)
        .line_height(px(15.))
        .text_color(cx.theme().foreground)
}

/// A smaller sentence below figures.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let text = text.into();
    div()
        .text_size(px(10.))
        .line_height(px(13.))
        .text_color(cx.theme().muted_foreground)
        .child(text.clone())
        .says_itself(text)
}

/// The smallest text there is, which macOS makes a little bolder.
pub fn footnote(text: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    caption(text, cx).font_weight(MEDIUM)
}

/// The width of the longest name, so that the values stand in one line.
pub fn widest<'a>(names: impl Iterator<Item = &'a str>, window: &Window, cx: &App) -> Pixels {
    let width = |name| text_width(name, 12., FontWeight::NORMAL, window, cx);
    px(names.map(width).fold(0., f32::max)).ceil()
}

/// A name and its value.
pub fn row(name: impl Into<SharedString>, width: Pixels, cx: &App) -> Div {
    let name = name.into();
    let id = SharedString::from(format!("{name}:"));
    let name = div()
        .w(width)
        .flex_none()
        .text_color(cx.theme().muted_foreground)
        .child(name.clone())
        .says(id, name);
    div()
        .flex()
        .gap_3()
        .text_size(px(12.))
        .line_height(px(15.))
        .font_features(even_digits())
        .child(name)
}

/// A small button; without a place to click it is greyed out.
pub fn button(id: &'static str, is_enabled: bool, cx: &App) -> Stateful<Div> {
    let [usual, pressed, disabled] = look::button(cx);
    let ink = cx.theme().foreground;
    div()
        .id(id)
        .debug_selector(|| id.into())
        .flex_none()
        .h(px(20.))
        .px(px(10.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .role(Role::Button)
        .aria_label(id)
        .map(|d| {
            if is_enabled {
                d.bg(usual).active(|d| d.bg(pressed))
            } else {
                d.bg(disabled).text_color(ink.opacity(0.3))
            }
        })
}

/// The round arrow that shows a file in Finder.
pub fn reveal(id: impl Into<ElementId>, path: String, side: f32, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .child(icon("reveal", side, cx.theme().muted_foreground))
        .role(Role::Button)
        .aria_label("Reveal in Finder")
        .tip(|_| Some("Reveal in Finder".to_owned()))
        .on_press(move |_, window, cx| {
            window.dispatch_action(Box::new(Reveal(path.clone())), cx);
        })
}
