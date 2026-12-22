//! The title bar with its buttons, each where macOS puts it in the app.

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::Main;
use crate::draw::MEDIUM;
use crate::icons::icon;
use crate::look;

pub const HEIGHT: f32 = 52.;
/// The least the search field gets; the buttons left of it keep their width.
const SEARCH: std::ops::RangeInclusive<f32> = 120.0..=324.;
const NOT_HERE: &str = "Not in this prototype";

/// A button by the middle of its icon within its group.
struct Item {
    name: &'static str,
    middle: f32,
    is_on: bool,
    help: &'static str,
    action: Option<fn(&mut Main, &mut Context<Main>)>,
}

impl Main {
    pub fn bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let model = self.model.read(cx);
        let chip = model.snapshot.as_ref().map(|s| s.chip.clone());
        let (query, holds_order) = (model.query.clone(), model.holds_order);
        let room = f32::from(window.viewport_size().width);
        let search = (room - 956.).clamp(*SEARCH.start(), *SEARCH.end());
        let ink = if window.is_window_active() {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        };
        let grey = cx.theme().muted_foreground;
        let [bar, group, edge, _] = look::bar(cx);
        let item = |name, middle, is_on, help, action| Item {
            name,
            middle,
            is_on,
            help,
            action,
        };

        let scope = [("All", 26., 44., false), ("Active", 79.3, 54., true)];
        let scope = scope.map(|(name, middle, width, active)| {
            button(name, middle, width, query.only_active == active, cx)
                .text_size(px(13.))
                .font_weight(MEDIUM)
                .text_color(ink)
                .child(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask(cx, |query| query.only_active = active)
                }))
        });
        let layout = [
            item("tree", 22.2, query.tree, "Parents and children", {
                Some(|this, cx| this.ask(cx, |query| query.tree = true))
            }),
            item("apps", 62.3, false, NOT_HERE, None),
            item("flat", 103., !query.tree, "A flat list", {
                Some(|this, cx| this.ask(cx, |query| query.tree = false))
            }),
        ];
        let lock = if holds_order { "locked" } else { "unlocked" };
        let hold = "Keep rows where they are while their figures go on";
        let rest = [
            item(lock, 20., holds_order, hold, {
                Some(|this, cx| {
                    this.model.update(cx, |m, _| m.holds_order = !m.holds_order);
                    cx.notify();
                })
            }),
            item("record", 58., false, NOT_HERE, None),
            item("timeline", 93.3, false, NOT_HERE, None),
            item("insights", 129.7, false, NOT_HERE, None),
            item("events", 166.3, false, NOT_HERE, None),
            item("graph", 204.7, self.shows_band, "Show or hide the graph", {
                Some(|this, cx| {
                    this.shows_band = !this.shows_band;
                    cx.notify();
                })
            }),
            item("inspector", 242., false, NOT_HERE, None),
        ];
        let capsule = |right: f32, width: f32| {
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
        };
        let icons = |items: Vec<Item>| -> Vec<Stateful<Div>> {
            items
                .into_iter()
                .map(|i| {
                    button(i.name, i.middle, 34., i.is_on, cx)
                        .child(icon(i.name, 24., ink))
                        .tooltip(move |window, cx| Tooltip::new(i.help).build(window, cx))
                        .when_some(i.action, |d, action| {
                            d.on_click(cx.listener(move |this, _, _, cx| action(this, cx)))
                        })
                })
                .collect()
        };
        let (layout, rest) = (icons(layout.into()), icons(rest.into()));
        let between = div()
            .absolute()
            .left(px(82.3))
            .top(px(7.))
            .w(px(1.))
            .h(px(20.))
            .bg(grey);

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
                    .text_color(ink)
                    .child("Metron"),
            )
            .children(chip.map(|chip| text(27., 11., 14.).text_color(grey).child(chip)))
            .child(capsule(search + 418., 111.).children(scope))
            .child(capsule(search + 287., 123.).children(layout).child(between))
            .child(capsule(search + 16., 264.).children(rest))
            .child(
                capsule(8., search)
                    .flex()
                    .items_center()
                    .pl(px(9.))
                    .pr(px(6.))
                    .child(icon("search", 15., ink))
                    .child(
                        Input::new(&self.search)
                            .appearance(false)
                            .text_size(px(13.))
                            .flex_1(),
                    ),
            )
    }
}

fn button(id: &'static str, middle: f32, width: f32, is_on: bool, cx: &App) -> Stateful<Div> {
    let [.., on] = look::bar(cx);
    div()
        .id(id)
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
