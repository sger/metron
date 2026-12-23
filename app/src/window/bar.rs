//! The title bar with its buttons, each where macOS puts it in the app, and
//! its parts for the other windows.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use metron_view::{Layout, Scope};

use super::Main;
use super::spoken::{Press, Spoken};
use crate::draw::{Ink, MEDIUM};
use crate::icons::icon;
use crate::look;
use crate::windows::{self, Place};

pub const HEIGHT: f32 = 52.;
/// The least the search field gets; the buttons left of it keep their width.
const SEARCH: std::ops::RangeInclusive<f32> = 120.0..=324.;
const SCOPE: &str = "All processes, or only those that used at least 0.1% of a core in the \
                     last 60 s";

type Act = fn(&mut Main, &mut Context<Main>);

/// A button by the middle of its icon within its group.
pub struct Item {
    /// Its icon.
    name: &'static str,
    /// What screen readers call it.
    label: &'static str,
    middle: f32,
    /// `None` if it does something once.
    is_on: Option<bool>,
    help: &'static str,
}

impl Item {
    /// One that does something once.
    pub fn once(name: &'static str, label: &'static str, middle: f32, help: &'static str) -> Self {
        Self {
            name,
            label,
            middle,
            is_on: None,
            help,
        }
    }

    /// In a colour of its own.
    fn drawn_with(&self, ink: Hsla, cx: &App) -> Stateful<Div> {
        let help = self.help;
        button(self.name, self.middle, 34., self.is_on == Some(true), cx)
            .role(Role::Button)
            .aria_label(self.label)
            .aria_description(help)
            .when_some(self.is_on, |d, is_on| d.aria_toggled(is_on.into()))
            .child(icon(self.name, 24., ink))
            .tooltip(move |window, cx| Tooltip::new(help).build(window, cx))
    }

    pub fn draw(&self, window: &Window, cx: &App) -> Stateful<Div> {
        self.drawn_with(ink(window, cx), cx)
    }
}

/// Black, or grey in a window that isn't in front.
fn ink(window: &Window, cx: &App) -> Hsla {
    if window.is_window_active() {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    }
}

/// The bar itself with the window's title and a line below it. It moves the
/// window.
pub fn frame(
    title: &'static str,
    line: Option<String>,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let [bar, ..] = look::bar(cx);
    let text = |top: f32, size: f32, line: f32| {
        div()
            .absolute()
            .left(px(108.))
            .top(px(top))
            .text_size(px(size))
            .line_height(px(line))
            .whitespace_nowrap()
    };
    div()
        .id("title bar")
        .role(Role::Toolbar)
        .aria_label("Title bar")
        .relative()
        .flex_none()
        .w_full()
        .h(px(HEIGHT))
        .bg(bar)
        .border_b_1()
        .border_color(cx.theme().border)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
        .child(
            text(11., 13., 16.)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink(window, cx))
                .child(title)
                .says_itself(title),
        )
        .children(line.map(|line| {
            let below = text(27., 11., 14.).text_color(cx.theme().muted_foreground);
            below.child(line.clone()).says_itself(line)
        }))
}

/// The ground of a group of buttons, so far from the right.
pub fn capsule(right: f32, width: f32, cx: &App) -> Div {
    let [_, group, edge, _] = look::bar(cx);
    div()
        .absolute()
        .top(px(8.))
        .right(px(right))
        .w(px(width))
        .h(px(36.))
        .rounded_full()
        .bg(group)
        .border_1()
        .border_color(edge)
        // Pressing a button doesn't move the window.
        .occlude()
}

/// The search field at the right end.
pub fn search(field: &Entity<InputState>, width: f32, window: &Window, cx: &App) -> Div {
    capsule(8., width, cx)
        .flex()
        .items_center()
        .pl(px(9.))
        .pr(px(6.))
        .child(icon("search", 15., ink(window, cx)))
        .child(
            Input::new(field)
                .appearance(false)
                .aria_label("Search")
                .text_size(px(13.))
                .flex_1(),
        )
}

impl Main {
    pub(super) fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let model = self.model.read(cx);
        let chip = model.snapshot.as_ref().map(|s| s.chip.clone());
        let settings = model.settings();
        let (now, layout, shows_graph) = (settings.scope, settings.layout, settings.shows_graph);
        let holds_order = model.holds_order();
        let (shows_events, shows_inspector) = (settings.shows_events, model.shows_inspector());
        let record = if model.recording.is_some() {
            let help = "Stop recording and show the CSV files in Finder";
            ("stop", "Stop Recording", help)
        } else {
            let help = "Record every tick to CSV in Documents/Metron (same format as “metron \
                        record”)";
            ("record", "Record", help)
        };
        let room = f32::from(window.viewport_size().width);
        let width = (room - 956.).clamp(*SEARCH.start(), *SEARCH.end());
        let ink = ink(window, cx);
        let grey = cx.theme().muted_foreground;
        let item = |name, label, middle, is_on, help, action: Option<Act>| {
            let item = Item {
                name,
                label,
                middle,
                is_on,
                help,
            };
            (item, action)
        };

        let scope = [
            ("All", 26., 44., Scope::All),
            ("Active", 79.3, 54., Scope::Active),
        ];
        let scope = scope.map(|(name, middle, width, scope)| {
            button(name, middle, width, now == scope, cx)
                .text_size(px(13.))
                .font_weight(MEDIUM)
                .text_color(ink)
                .child(name)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled((now == scope).into())
                .aria_description(SCOPE)
                .tooltip(|window, cx| Tooltip::new(SCOPE).build(window, cx))
                .on_press(cx.listener(move |this, _, _, cx| {
                    this.tell(cx, |m| m.change(|s| s.scope = scope))
                }))
        });
        let shape = "Show processes as a parent/child tree, one row per app, or a flat list";
        let layout = [
            item("tree", "Tree", 22.2, Some(layout == Layout::Tree), shape, {
                Some(|this, cx| this.tell(cx, |m| m.change(|s| s.layout = Layout::Tree)))
            }),
            item("apps", "Apps", 62.3, Some(layout == Layout::Apps), shape, {
                Some(|this, cx| this.tell(cx, |m| m.change(|s| s.layout = Layout::Apps)))
            }),
            item("flat", "Flat", 103., Some(layout == Layout::Flat), shape, {
                Some(|this, cx| this.tell(cx, |m| m.change(|s| s.layout = Layout::Flat)))
            }),
        ];
        let lock = if holds_order { "locked" } else { "unlocked" };
        let hold = "Keep rows where they are while their figures go on (Space)";
        let rest = [
            item(lock, "Hold Order", 20., Some(holds_order), hold, {
                Some(|this, cx| this.tell(cx, |m| m.hold_order(!m.holds_order())))
            }),
            item(record.0, record.1, 58., None, record.2, {
                Some(|this, cx| this.record(cx))
            }),
            item(
                "timeline",
                "Timeline",
                93.3,
                None,
                "Look back at what was recorded in the background (⇧⌘T)",
                Some(|_, cx| cx.defer(|cx| windows::show(Place::Timeline, cx))),
            ),
            item(
                "insights",
                "Insights",
                129.7,
                None,
                "CPU time, peaks, spikes, starts and exits per process name (⇧⌘I)",
                Some(|_, cx| cx.defer(|cx| windows::show(Place::Insights, cx))),
            ),
            item(
                "events",
                "Events",
                166.3,
                Some(shows_events),
                "Show or hide the event log",
                {
                    Some(|this, cx| {
                        this.tell(cx, |m| m.change(|s| s.shows_events = !s.shows_events));
                    })
                },
            ),
            item(
                "graph",
                "Graph",
                204.7,
                Some(shows_graph),
                "Show or hide the graph and core tiles (⌥⌘G)",
                Some(|this, cx| {
                    this.tell(cx, |m| m.change(|s| s.shows_graph = !s.shows_graph));
                }),
            ),
            item(
                "inspector",
                "Inspector",
                242.,
                Some(shows_inspector),
                "Show or hide the inspector (⌘I)",
                Some(|this, cx| this.tell(cx, |m| m.show_inspector(!m.shows_inspector()))),
            ),
        ];
        let icons = |items: Vec<(Item, Option<Act>)>, role: Role| -> Vec<Stateful<Div>> {
            items
                .into_iter()
                .map(|(item, action)| {
                    let ink = if item.name == "stop" {
                        Ink::Red.of(cx)
                    } else if action.is_some() {
                        ink
                    } else {
                        ink.opacity(0.35)
                    };
                    item.drawn_with(ink, cx)
                        .role(role)
                        .when_some(action, |d, action| {
                            d.on_press(cx.listener(move |this, _, _, cx| action(this, cx)))
                        })
                })
                .collect()
        };
        let (layout, rest) = (
            icons(layout.into(), Role::RadioButton),
            icons(rest.into(), Role::Button),
        );
        let between = div()
            .absolute()
            .left(px(82.3))
            .top(px(7.))
            .w(px(1.))
            .h(px(20.))
            .bg(grey);

        frame(crate::NAME, chip, window, cx)
            .child(capsule(width + 418., 111., cx).children(scope))
            .child(
                capsule(width + 287., 123., cx)
                    .children(layout)
                    .child(between),
            )
            .child(capsule(width + 16., 264., cx).children(rest))
            .child(search(&self.search, width, window, cx))
    }
}

fn button(id: &'static str, middle: f32, width: f32, is_on: bool, cx: &App) -> Stateful<Div> {
    let [.., on] = look::bar(cx);
    div()
        .id(id)
        .debug_selector(|| id.into())
        .absolute()
        // The group's edge takes a point.
        .left(px(middle - width / 2. - 1.))
        .top(px(3.))
        .w(px(width))
        .h(px(28.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(is_on, |d| d.bg(on))
}
