//! The Timeline on a made-up week, whose clock stands still at 10:00.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::Root;
use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, PinchEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, WindowVisibility, point, px, size,
};
use metron_view::agent::AppLocation;
use metron_view::timeline::{Grip, Span};

use super::click;
use super::spoken::{nodes, redraw};
use super::windows::{pass, start};
use crate::history::{History, Source};
use crate::settings::SettingsTab;
use crate::window::Timeline;
use crate::windows::{self, Place};
use crate::{demo, look, menus};

pub const MINUTE: u64 = 60_000;
pub const DAY: u64 = 1440 * MINUTE;
pub const NOW: u64 = 1_768_471_200_000;

/// `minutes` after 9:00.
pub fn at(minutes: i64) -> u64 {
    NOW.saturating_add_signed((minutes - 60) * MINUTE as i64)
}

/// The window, 1040 points wide: the graphs go from 12 to 984.
pub fn open(source: Source, cx: &mut TestAppContext) -> (Entity<History>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        look::apply(cx);
    });
    let model = cx.new(|_| demo::filled());
    let history = cx.new(|_| History::new(source));
    let recorder = cx.new(|_| demo::recorder(demo::recorder_off()));
    let shown = history.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut timeline = Timeline::new(model, shown, recorder, window, cx);
        timeline.follow(window, cx);
        timeline
    });
    cx.simulate_resize(size(px(1040.), px(640.)));
    cx.run_until_parked();
    (history, cx)
}

/// A point of the graphs at this time of the last hour.
pub fn place(time_ms: u64) -> f32 {
    12. + 972. * (time_ms - at(0)) as f32 / (60 * MINUTE) as f32
}

pub fn range(history: &Entity<History>, cx: &VisualTestContext) -> (u64, u64, bool) {
    history.read_with(cx, |h, _| {
        let range = h.range();
        // Everything that was asked for has been read.
        let shown = h.shown().expect("the graphs").range;
        assert_eq!(&shown, range);
        (range.from_ms(), range.to_ms(), range.follows())
    })
}

/// How often graphs and strip were drawn.
pub fn drawn(cx: &mut VisualTestContext) -> (usize, usize) {
    cx.update(|window, cx| {
        let window = window.root::<Timeline>().flatten().expect("the window");
        let timeline = window.read(cx);
        let graphs = timeline.graphs.read(cx).drawn;
        (graphs, timeline.strip.read(cx).drawn)
    })
}

fn strip(x: f32, cx: &mut VisualTestContext) -> Point<Pixels> {
    let strip = cx.debug_bounds("strip").expect("the strip");
    point(px(x), strip.center().y)
}

fn drag_strip(from: f32, to: f32, cx: &mut VisualTestContext) {
    let (from, to) = (strip(from, cx), strip(to, cx));
    let (left, none) = (MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(from, left, none);
    cx.run_until_parked();
    let before = drawn(cx);
    for step in 1..=5 {
        let part = from + (to - from) * (step as f32 / 5.);
        cx.simulate_mouse_move(part, left, none);
        cx.run_until_parked();
    }
    let after = drawn(cx);
    assert_eq!(after.1, before.1, "the strip's own graph stays as it is");
    assert!(after.0 <= before.0 + 5, "the others follow what was read");
    cx.simulate_mouse_up(to, left, none);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn earlier_stops_following_and_later_catches_up_again(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    assert_eq!(range(&history, cx), (at(0), at(60), true));
    click("Later", cx);
    click("Now", cx);
    assert_eq!(range(&history, cx), (at(0), at(60), true), "both are grey");
    click("Earlier", cx);
    assert_eq!(range(&history, cx), (at(-60), at(0), false));
    click("Later", cx);
    assert_eq!(range(&history, cx), (at(0), at(60), true));
    click("Earlier", cx);
    click("Earlier", cx);
    click("Now", cx);
    assert_eq!(range(&history, cx), (at(0), at(60), true));
}

#[gpui_kit::test]
fn a_longer_span_keeps_the_end_in_view(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("Earlier", cx);
    click("Earlier", cx);
    click("24 hours", cx);
    assert_eq!(range(&history, cx), (at(-60) - DAY, at(-60), false));
    click("Now", cx);
    click("7 days", cx);
    assert_eq!(range(&history, cx), (NOW - 7 * DAY, NOW, true));
}

/// Two weeks back there is nothing; the button there leads to 10:00.
#[gpui_kit::test]
fn the_last_record_is_found_from_an_empty_stretch(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("7 days", cx);
    assert!(cx.debug_bounds("Go to the Last Record").is_none());
    click("Earlier", cx);
    let count = |cx: &VisualTestContext| {
        history.read_with(cx, |h, _| {
            (h.shown().unwrap().view.points.len(), h.is_empty())
        })
    };
    assert_eq!(count(cx), (0, false));
    click("Go to the Last Record", cx);
    assert!(count(cx).0 > 0);
    let (from, to, _) = range(&history, cx);
    assert!(NOW - to <= 2000 && to - from == 7 * DAY);
}

#[gpui_kit::test]
fn dragging_the_strip_moves_and_zooms(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("24 hours", cx);
    // A week is 972 points wide, so a day is 139 and ends at 984.
    let day = 972. / 7.;
    let near = |a: u64, b: u64| a.abs_diff(b) < 2 * MINUTE;
    drag_strip(984. - day / 2., 984. - day * 1.5, cx);
    let (from, to, follows) = range(&history, cx);
    assert!(near(to, NOW - DAY) && to - from == DAY && !follows);

    // Its left edge, another day to the left.
    drag_strip(984. - day * 2., 984. - day * 3., cx);
    let (from, to, _) = range(&history, cx);
    assert!(near(to, NOW - DAY) && near(from, NOW - 3 * DAY));

    // Beside it: its middle goes there.
    drag_strip(12. + day * 1.5, 12. + day * 1.5, cx);
    let (from, _, _) = range(&history, cx);
    assert!(near(from, NOW - 13 * DAY / 2));

    // As far right as it goes, it follows now again.
    drag_strip(12. + day * 1.5, 1000., cx);
    let (_, to, follows) = range(&history, cx);
    assert!(follows && to == NOW);

    // The arrow keys move it by a tenth.
    cx.simulate_keystrokes("left");
    cx.run_until_parked();
    let (from, to, follows) = range(&history, cx);
    assert!(!follows && NOW - to == (to - from) / 10);
    cx.simulate_keystrokes("right right");
    cx.run_until_parked();
    assert!(range(&history, cx).2);
}

/// Now moves on between two readings.
#[gpui_kit::test]
fn pressing_the_strips_window_keeps_following(cx: &mut TestAppContext) {
    let now = Rc::new(Cell::new(NOW));
    let clock = Rc::clone(&now);
    let source = Source {
        now: Rc::new(move || clock.get()),
        ..demo::history::source()
    };
    let (history, cx) = open(source, cx);
    now.set(NOW + 4000);
    let start = history.read_with(cx, |h, _| *h.range());
    let drag = |grip, by: i64, cx: &mut VisualTestContext| {
        history.update(cx, |h, cx| h.drag(grip, by * MINUTE as i64, &start, cx));
        cx.run_until_parked();
        let (from, to, follows) = range(&history, cx);
        (to - from, follows)
    };
    assert_eq!(drag(Grip::Window, 0, cx), (60 * MINUTE, true));
    assert_eq!(drag(Grip::Start, -10, cx), (70 * MINUTE, true));
    assert_eq!(drag(Grip::Window, -10, cx), (60 * MINUTE, false));
}

/// It reads the newest records every few seconds, but not for nobody.
#[gpui_kit::test]
fn it_keeps_up_only_while_it_is_seen(cx: &mut TestAppContext) {
    let now = Rc::new(Cell::new(NOW));
    let clock = Rc::clone(&now);
    let source = Source {
        now: Rc::new(move || clock.get()),
        ..demo::history::source()
    };
    let (history, cx) = open(source, cx);
    let wait = |seconds: u64, cx: &mut VisualTestContext| {
        now.set(now.get() + seconds * 1000);
        cx.executor().advance_clock(Duration::from_secs(seconds));
        cx.run_until_parked();
        history.read_with(cx, |h, _| h.shown().unwrap().range.to_ms())
    };
    let before = drawn(cx);
    assert_eq!(wait(4, cx), NOW, "not yet");
    assert_eq!(wait(1, cx), NOW + 5000);
    assert_eq!(
        drawn(cx),
        (before.0 + 1, before.1),
        "once, and not the strip"
    );
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    assert_eq!(wait(60, cx), NOW + 5000);
    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked();
    assert_eq!(wait(0, cx), NOW + 65_000, "at once");
    // Each point of a week covers minutes, so that is read less often.
    click("7 days", cx);
    let shown = wait(0, cx);
    assert_eq!(wait(30, cx), shown);
    assert_eq!(wait(30, cx), shown + 60_000);
    // And those of a month whole hours.
    click("30 days", cx);
    let shown = wait(0, cx);
    assert_eq!(wait(60, cx), shown);
    assert_eq!(wait(240, cx), shown + 300_000);
    // An earlier hour doesn't change any more.
    click("1 hour", cx);
    click("Earlier", cx);
    let shown = (wait(0, cx), drawn(cx).0);
    assert_eq!((wait(10, cx), drawn(cx).0), shown);
}

/// Whoever zooms asks faster than files are read.
#[gpui_kit::test]
fn zooming_reads_the_last_range_asked_for(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let before = drawn(cx).0;
    history.update(cx, |h, cx| {
        (0..10).for_each(|_| h.zoom(0.8, 0.5, cx));
        assert_eq!(h.shown().unwrap().range.length_ms(), 60 * MINUTE);
    });
    cx.run_until_parked();
    let (from, to, follows) = range(&history, cx);
    let expected = 60. * MINUTE as f64 * 0.8_f64.powi(10);
    assert!(((to - from) as f64 - expected).abs() < 10. && !follows);
    assert!(((from + to) / 2).abs_diff(at(30)) < 10);
    assert!(
        drawn(cx).0 <= before + 2,
        "ranges in between are never read"
    );
}

#[gpui_kit::test]
fn command_scrolling_and_pinching_zoom(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let position = point(px(12. + 972. / 4.), px(200.));
    let scroll = |modifiers| ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(40.))),
        modifiers,
        ..Default::default()
    };
    let whole = range(&history, cx);
    cx.simulate_event(scroll(Modifiers::none()));
    cx.run_until_parked();
    assert_eq!(
        range(&history, cx),
        whole,
        "without the key it only scrolls"
    );
    let key = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.simulate_event(scroll(key));
    cx.run_until_parked();
    let (from, to, _) = range(&history, cx);
    assert!(to - from < 60 * MINUTE);
    // 9:15 stays under the pointer.
    assert!((from + (to - from) / 4).abs_diff(at(15)) < 1000);
    cx.simulate_event(PinchEvent {
        position,
        delta: -3.,
        ..Default::default()
    });
    cx.run_until_parked();
    let (wide_from, wide_to, _) = range(&history, cx);
    assert!(wide_to - wide_from > 60 * MINUTE);
}

#[gpui_kit::test]
fn a_mark_says_what_it_is_and_nothing_is_drawn_for_it(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::history::source(), cx);
    let before = drawn(cx);
    // syncd's spike at 9:28:30.
    let spike = 12. + 972. * 28.5 / 60.;
    let point_at = |x: f32, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(x), px(200.)), None, Modifiers::none());
        cx.run_until_parked();
        cx.debug_bounds("bubble")
    };
    assert!(point_at(200., cx).is_none());
    let bubble = point_at(spike + 4., cx).expect("near the mark");
    assert!(f32::from(bubble.left()) > spike);
    assert!(point_at(spike + 9., cx).is_none());
    assert_eq!(drawn(cx), before);
}

#[gpui_kit::test]
fn nothing_recorded_offers_the_recorder(cx: &mut TestAppContext) {
    let nowhere = Source {
        folder: "/nowhere".into(),
        ..demo::history::source()
    };
    let (history, cx) = open(nowhere, cx);
    history.read_with(cx, |h, _| {
        assert!(h.is_empty() && h.overview().is_none());
    });
    assert!(cx.debug_bounds("strip").is_none());
    // A drag that comes too late changes nothing.
    history.update(cx, |h, cx| {
        let range = *h.range();
        h.drag(Grip::Window, -600_000, &range, cx);
        assert_eq!(h.range(), &range);
    });
    click("Turn On Background Recording", cx);
    assert!(cx.debug_bounds("Turn On Background Recording").is_none());
}

/// Until this app replaces the other one, it never turns the recorder on.
#[gpui_kit::test]
fn on_the_disk_image_the_recorder_is_not_offered(cx: &mut TestAppContext) {
    let mut recorder = demo::recorder(demo::recorder_off());
    recorder.location = AppLocation::Temporary;
    let model = super::windows::start_with(vec![], recorder, cx);
    cx.update(|cx| {
        cx.global_mut::<windows::Windows>().history.folder = "/nowhere".into();
        windows::show(Place::Timeline, cx);
    });
    cx.run_until_parked();
    let window = cx.update(|cx| *cx.windows().last().expect("a window"));
    let visual = &mut VisualTestContext::from_window(window, cx);
    assert!(
        visual
            .debug_bounds("Turn On Background Recording")
            .is_none()
    );
    click("Recording Settings…", visual);
    let tab = model.read_with(visual, |m, _| m.settings().settings_tab);
    assert_eq!(tab, SettingsTab::Recording);
    assert_eq!(visual.update(|_, cx| cx.windows().len()), 3);
}

#[gpui_kit::test]
fn the_title_bar_the_key_and_the_panel_open_it_once(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    pass(1, cx);
    let main = cx.update(|cx| cx.windows()[0]);
    let visual = &mut VisualTestContext::from_window(main, cx);
    visual.run_until_parked();
    click("timeline", visual);
    visual.simulate_keystrokes("shift-cmd-t");
    visual.run_until_parked();
    assert_eq!(visual.update(|_, cx| cx.windows().len()), 2);
    let window = visual.update(|_, cx| *cx.windows().last().expect("a window"));
    let visual = &mut VisualTestContext::from_window(window, cx);
    let shows = visual.update(|window, cx| {
        let root = window.root::<Root>().flatten().expect("a window");
        let view = root.read(cx).view().clone();
        view.downcast::<Timeline>().is_ok()
    });
    assert!(shows);
    // It comes back where it was.
    visual.simulate_resize(size(px(900.), px(500.)));
    visual.run_until_parked();
    let frame = model.read_with(visual, |m, _| m.settings().timeline_window.clone());
    let frame = frame.expect("a place");
    assert_eq!((frame.width, frame.height), (900., 500.));
}

#[gpui_kit::test]
fn everything_has_a_name(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::history::source(), cx);
    cx.simulate_accessibility_activation();
    redraw(cx);
    let nodes = nodes(cx);
    let find = |role: &str, label: &str| {
        let found = nodes.iter().find(|n| n.role == role && n.label == label);
        found.unwrap_or_else(|| panic!("no {role} {label}: {nodes:#?}"))
    };
    for name in ["1 hour", "24 hours", "7 days", "30 days", "What happened"] {
        find("RadioButton", name);
    }
    for name in ["Earlier", "Later", "Now"] {
        find("Button", name);
    }
    let strip = find("Slider", "Visible part of the history");
    assert_eq!(strip.value, "Today 9:00\u{202f}AM – 10:00\u{202f}AM");
    let graphs = nodes.iter().find(|n| n.label.starts_with("Recorded CPU"));
    let value = &graphs.expect("the graphs").value;
    assert!(
        value.starts_with("CPU ") && value.contains("at most"),
        "{value}"
    );
}

#[gpui_kit::test]
fn a_span_is_chosen_by_its_length(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("24 hours", cx);
    let span = history.read_with(cx, |h, _| h.range().span());
    assert_eq!(span, Some(Span::Day));
    history.update(cx, |h, cx| h.zoom(0.5, 1., cx));
    cx.run_until_parked();
    let (_, to, follows) = range(&history, cx);
    assert!(to == NOW && follows, "zooming at now stays there");
    assert_eq!(history.read_with(cx, |h, _| h.range().span()), None);
}
