//! The colours the Mac app gets from AppKit, light and dark.

use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::*;

use crate::settings::ThemeChoice;

fn pick(cx: &App, light: u32, dark: u32) -> Hsla {
    rgb(if cx.theme().is_dark() { dark } else { light }).into()
}

/// Light or dark, for every window with its title bar, and for the menus and
/// dialogs of the system.
pub fn choose(theme: ThemeChoice, cx: &mut App) {
    let chosen = match theme {
        ThemeChoice::System => None,
        ThemeChoice::Light => Some(WindowAppearance::Light),
        ThemeChoice::Dark => Some(WindowAppearance::Dark),
    };
    cx.set_window_appearance(chosen);
    let appearance = chosen.unwrap_or_else(|| cx.window_appearance());
    Theme::change(appearance, None, cx);
    apply(cx);
}

/// Puts them into the theme. Again after every switch of light and dark.
pub fn apply(cx: &mut App) {
    let label = |cx: &App, light: f32, dark: f32| {
        if cx.theme().is_dark() {
            white().opacity(dark)
        } else {
            black().opacity(light)
        }
    };
    let text = label(cx, 0.85, 0.85);
    let grey = label(cx, 0.5, 0.55);
    let back = pick(cx, 0xffffff, 0x1e1e1e);
    let rule = pick(cx, 0xe5e5e5, 0x393939);
    let chosen = pick(cx, 0x0064e1, 0x0059d1);
    Theme::update(cx, |t| {
        (t.foreground, t.muted_foreground) = (text, grey);
        (t.background, t.table, t.table_head, t.table_even) = (back, back, back, back);
        t.border = rule;
        if cfg!(target_os = "macos") {
            t.mono_font_family = ".AppleSystemUIFontMonospaced".into();
        }
        (t.table_active, t.table_active_border) = (chosen, chosen);
        t.table_row_border = transparent_black();
        t.table_hover = transparent_black();
        // Lists have no frame around them or their row with the keys.
        t.ring = transparent_black();
    });
}

pub fn status_rule(cx: &App) -> Hsla {
    pick(cx, 0xe6e6e6, 0x343434)
}

pub fn chart_rule(cx: &App) -> Hsla {
    pick(cx, 0xdedede, 0x393939)
}

pub fn tile(cx: &App) -> Hsla {
    pick(cx, 0xf4f4f4, 0x282828)
}

/// The empty part of a bar.
pub fn track(cx: &App) -> Hsla {
    pick(cx, 0xdcdcdc, 0x3d3d3d)
}

pub fn legend(cx: &App) -> Hsla {
    pick(cx, 0xf1f1f1, 0x242424).opacity(0.92)
}

/// A button beside a heading: usually, while it is pressed, and greyed out.
pub fn button(cx: &App) -> [Hsla; 3] {
    [
        pick(cx, 0xebebeb, 0x303030),
        pick(cx, 0xdcdcdc, 0x404040),
        pick(cx, 0xf5f5f5, 0x262626),
    ]
}

/// A text field: itself and its edge.
pub fn field(cx: &App) -> [Hsla; 2] {
    [pick(cx, 0xffffff, 0x161616), pick(cx, 0xd9d9d9, 0x333333)]
}

/// A bar of the QoS section: how much, the rest, and its edge.
pub fn share(cx: &App) -> [Hsla; 3] {
    [
        rgb(0xaaaaaa).into(),
        pick(cx, 0xf0f0f0, 0x303030),
        pick(cx, 0xe4e4e4, 0x343434),
    ]
}

/// A group of settings: its ground and the lines in it.
pub fn form(cx: &App) -> [Hsla; 2] {
    [pick(cx, 0xf7f7f7, 0x252525), pick(cx, 0xebebeb, 0x2f2f2f)]
}

/// A button in one: usually, while it is pressed, and greyed out.
pub fn form_button(cx: &App) -> [Hsla; 3] {
    [
        pick(cx, 0xe4e4e4, 0x363636),
        pick(cx, 0xd4d4d4, 0x464646),
        pick(cx, 0xededed, 0x2c2c2c),
    ]
}

/// A switch in a window without the keys: on, off, and off for good.
pub fn switch(cx: &App) -> [Hsla; 3] {
    [
        pick(cx, 0xd5d5d5, 0x434343),
        pick(cx, 0xdfdfdf, 0x3a3a3a),
        pick(cx, 0xeaeaea, 0x2e2e2e),
    ]
}

/// Several choices in one row: the ground, and the one that counts.
pub fn choices(cx: &App) -> [Hsla; 2] {
    [pick(cx, 0xe4e4e4, 0x303030), pick(cx, 0xffffff, 0x545454)]
}

/// Every other row of a short list.
pub fn stripe(cx: &App) -> Hsla {
    pick(cx, 0xf4f5f5, 0x292929)
}

/// The selected row while a field in it has the keys.
pub fn chosen_quietly(cx: &App) -> Hsla {
    pick(cx, 0xdcdcdc, 0x464646)
}

/// Text that can be clicked.
pub fn link(cx: &App) -> Hsla {
    pick(cx, 0x0068da, 0x419cff)
}

/// What opens over the window: itself and its edge.
pub fn popover(cx: &App) -> [Hsla; 2] {
    [pick(cx, 0xf6f6f6, 0x2a2a2a), pick(cx, 0xd0d0d0, 0x4a4a4a)]
}

/// The title bar: itself, a group of buttons, the group's edge, and the
/// button that is on.
pub fn bar(cx: &App) -> [Hsla; 4] {
    [
        pick(cx, 0xf6f6f6, 0x262728),
        pick(cx, 0xffffff, 0x393b3c),
        pick(cx, 0xdadada, 0x191a1b),
        pick(cx, 0xe3e3e3, 0x4d4f50),
    ]
}

/// Time without records.
pub fn gap() -> Hsla {
    Hsla::from(rgb(0x8e8e93)).opacity(0.17)
}

/// One of several choices beside each other in a window: the ground, the one
/// that counts, and the line between two others.
pub fn segments(cx: &App) -> [Hsla; 3] {
    [
        pick(cx, 0xebebeb, 0x303030),
        pick(cx, 0xcdcdcd, 0x4a4a4a),
        pick(cx, 0xc0c0c0, 0x646464),
    ]
}
