//! What is selected in the Timeline, the lines of processes, recordings, and
//! the ways into it from the other windows.

use gpui_kit::component::Root;
use gpui_kit::{
    Entity, Modifiers, MouseButton, SystemNotificationResponse, TestAppContext, VisualTestContext,
    point, px,
};
use metron_model::history::{Figure, Moment};
use metron_model::{Event, EventKind};

use super::click;
use super::spoken::{nodes, redraw};
use super::timeline::{DAY, MINUTE, NOW, at, drawn, open, place, range};
use super::windows::{pass, start};
use crate::demo;
use crate::history::{Details, History, Selection, Source, Subject};
use crate::window::Timeline;
use crate::window::menu::Inspect;
use crate::windows::{self, ShowInTimeline, Windows};

const SPIKE: u64 = NOW - 31 * MINUTE - 30_000;

pub fn click_graph(x: f32, cx: &mut VisualTestContext) {
    cx.simulate_click(point(px(x), px(120.)), Modifiers::none());
    cx.run_until_parked();
}

fn drag_graph(from: f32, to: f32, cx: &mut VisualTestContext) {
    let (left, none) = (MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(point(px(from), px(120.)), left, none);
    cx.run_until_parked();
    let before = drawn(cx);
    for step in 1..=4 {
        let x = from + (to - from) * step as f32 / 4.;
        // It goes on where the pointer leaves the graph.
        cx.simulate_mouse_move(point(px(x), px(120. + 60. * step as f32)), left, none);
        cx.run_until_parked();
    }
    assert_eq!(drawn(cx), before, "dragging draws no graph");
    cx.simulate_mouse_up(point(px(to), px(360.)), left, none);
    cx.run_until_parked();
}

fn moment(history: &Entity<History>, cx: &VisualTestContext) -> Option<u64> {
    history.read_with(cx, |h, _| h.moment().map(Moment::time_ms))
}

fn selection(history: &Entity<History>, cx: &VisualTestContext) -> Selection {
    history.read_with(cx, |h, _| h.selection())
}

/// The names in the table, and what is said about them.
fn totals(history: &Entity<History>, cx: &VisualTestContext) -> (Vec<String>, Option<String>) {
    history.read_with(cx, |h, _| match &**h.details().expect("something") {
        Details::Totals { rows, note, .. } => {
            (rows.iter().map(|r| r.name.clone()).collect(), note.clone())
        }
        Details::Moment(_) | Details::Happened(_) => panic!("no totals"),
    })
}

pub fn names(history: &Entity<History>, cx: &VisualTestContext) -> Vec<String> {
    history.read_with(cx, |h, _| {
        let shown = h.shown().expect("the graphs");
        // Everything that was asked for has been read.
        assert_eq!(&shown.drawn, h.drawn());
        assert_eq!(shown.figure, h.figure());
        assert_eq!(shown.lines.len(), h.drawn().entries().len());
        let names = h.drawn().names().into_iter();
        names.map(str::to_owned).collect()
    })
}

fn tell(
    history: &Entity<History>,
    cx: &mut VisualTestContext,
    wish: impl FnOnce(&mut History, &mut gpui_kit::Context<History>),
) {
    history.update(cx, wish);
    cx.run_until_parked();
}

// MARK: Selecting

#[gpui_kit::test]
fn a_click_next_to_a_mark_selects_its_record(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click_graph(place(SPIKE) + 4., cx);
    assert_eq!(selection(&history, cx), Selection::Moment(SPIKE));
    assert_eq!(moment(&history, cx), Some(SPIKE));
    assert_eq!(names(&history, cx), ["syncd"]);

    // The arrow keys go on from there, and over the gap from 9:12 to 9:18.
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(moment(&history, cx), Some(SPIKE + 2000));
    cx.simulate_keystrokes("left left");
    cx.run_until_parked();
    assert_eq!(moment(&history, cx), Some(SPIKE - 2000));
    click("Next", cx);
    assert_eq!(moment(&history, cx), Some(SPIKE));
    tell(&history, cx, |h, cx| h.select(at(12), cx));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(moment(&history, cx), Some(at(18) + 2000));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(selection(&history, cx), Selection::Nothing);
    assert_eq!(totals(&history, cx).0.len(), 5);
}

/// Holding a key down asks faster than files are read.
#[gpui_kit::test]
fn every_step_counts(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    tell(&history, cx, |h, cx| h.select(at(30), cx));
    tell(&history, cx, |h, cx| {
        (0..7).for_each(|_| h.step_moment(true, cx));
        (0..2).for_each(|_| h.step_moment(false, cx));
    });
    assert_eq!(moment(&history, cx), Some(at(30) + 5 * 2000));
}

#[gpui_kit::test]
fn stepping_out_of_the_graph_moves_it(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    tell(&history, cx, |h, cx| {
        h.select_range(at(20), at(30), cx);
        h.zoom_to_selection(cx);
        h.select(at(30), cx);
        h.step_moment(true, cx);
    });
    let next = at(30) + 2000;
    assert_eq!(moment(&history, cx), Some(next));
    let (from, to, _) = range(&history, cx);
    assert!(to - from == 10 * MINUTE && (from..=to).contains(&next));
}

#[gpui_kit::test]
fn dragging_selects_whole_minutes_both_ways(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let whole = totals(&history, cx);
    let (from, to) = (place(at(34)) + 4., place(at(45)) - 4.);
    for (a, b) in [(from, to), (to, from)] {
        drag_graph(a, b, cx);
        assert_eq!(selection(&history, cx), Selection::Range(at(34), at(45)));
        let (_, note) = totals(&history, cx);
        assert_eq!(note.as_deref(), Some("11 m 0 s recorded"));
        click("Clear", cx);
        assert_eq!(totals(&history, cx), whole);
    }
    drag_graph(from, to, cx);
    click("Zoom to Selection", cx);
    assert_eq!(range(&history, cx), (at(34), at(45), false));
    assert_eq!(selection(&history, cx), Selection::Nothing);
    let (_, note) = totals(&history, cx);
    assert_eq!(note.as_deref(), Some("11 m 0 s recorded"));
}

#[gpui_kit::test]
fn a_button_let_go_elsewhere_selects_nothing(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let (left, none) = (MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(point(px(300.), px(120.)), left, none);
    cx.simulate_mouse_move(point(px(400.), px(120.)), None, none);
    cx.simulate_mouse_up(point(px(400.), px(120.)), left, none);
    cx.run_until_parked();
    assert_eq!(selection(&history, cx), Selection::Nothing);
    // Nor does a click on the button over an empty stretch.
    click("7 days", cx);
    click("Earlier", cx);
    click("Go to the Last Record", cx);
    assert_eq!(selection(&history, cx), Selection::Nothing);
}

#[gpui_kit::test]
fn a_moment_opens_in_its_hour(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("Open Recording…", cx);
    assert!(history.read_with(cx, |h, _| h.recording().is_some()));
    tell(&history, cx, |h, cx| {
        h.open(Subject::Moment(at(57), vec![]), cx);
    });
    assert!(history.read_with(cx, |h, _| h.recording().is_none()));
    assert_eq!(range(&history, cx), (at(0), at(60), true));
    assert_eq!(moment(&history, cx), Some(at(57)));
    // Longer ago the hour is around it.
    tell(&history, cx, |h, cx| {
        h.open(Subject::Moment(at(-90), vec![]), cx);
    });
    assert_eq!(range(&history, cx), (at(-120), at(-60), false));
}

/// Neither the figures nor the totals are read for what the pointer does.
#[gpui_kit::test]
fn the_pointer_draws_only_what_follows_it(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    tell(&history, cx, |h, cx| h.toggle("compiler", cx));
    let details = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let window = window.root::<Timeline>().flatten().expect("the window");
            window.read(cx).details.read(cx).drawn
        })
    };
    let before = (drawn(cx), details(cx));
    let mut lefts = vec![];
    for x in [600., 620.] {
        cx.simulate_mouse_move(point(px(x), px(200.)), None, Modifiers::none());
        cx.run_until_parked();
        lefts.push(cx.debug_bounds("bubble").expect("its figures").left());
    }
    assert_eq!(f32::from(lefts[1] - lefts[0]), 20.);
    // In the gap it says why, and stays where it is.
    let mut lefts = vec![];
    for minute in [14, 16] {
        let gap = point(px(place(at(minute))), px(200.));
        cx.simulate_mouse_move(gap, None, Modifiers::none());
        cx.run_until_parked();
        lefts.push(cx.debug_bounds("bubble").expect("the reason").left());
    }
    assert_eq!(lefts[0], lefts[1]);
    assert_eq!((drawn(cx), details(cx)), before);
}

#[gpui_kit::test]
fn the_line_below_the_graphs_can_be_dragged(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::history::source(), cx);
    let y = |cx: &mut VisualTestContext| {
        let line = cx.debug_bounds("divider").expect("the line");
        f32::from(line.center().y)
    };
    let start = y(cx);
    for (by, moved) in [(60., 60.), (-1000., 316.5 - start), (1000., 479.5 - start)] {
        let (from, left) = (y(cx), MouseButton::Left);
        let start = if by == 60. { from } else { start };
        cx.simulate_mouse_down(point(px(500.), px(from)), left, Modifiers::none());
        cx.simulate_mouse_move(point(px(500.), px(from + by)), left, Modifiers::none());
        cx.simulate_mouse_up(point(px(500.), px(from + by)), left, Modifiers::none());
        cx.run_until_parked();
        assert!((y(cx) - start - moved).abs() <= 1., "{by}: {}", y(cx));
    }
}

// MARK: What happened

/// How many there are, or `None` when something else stands there.
fn happened(history: &Entity<History>, cx: &VisualTestContext) -> Option<usize> {
    history.read_with(cx, |h, _| match &**h.details().expect("something") {
        Details::Happened(all) => Some(all.len()),
        _ => None,
    })
}

#[gpui_kit::test]
fn a_long_stretch_is_shown_and_escape_leads_back(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("What happened", cx);
    assert_eq!(happened(&history, cx), Some(0), "a quiet hour");
    click("7 days", cx);
    assert_eq!(happened(&history, cx), Some(5));
    // The newest is the heat of yesterday's build, from 14:18 to 14:52.
    let day = |days: u64, minute: u64| NOW - 600 * MINUTE - days * DAY + minute * MINUTE;
    click("happened 0", cx);
    let part = Selection::Range(day(1, 858), day(1, 892));
    assert_eq!(selection(&history, cx), part);
    assert_eq!(names(&history, cx), ["compiler"]);
    assert!(totals(&history, cx).0.contains(&"compiler".into()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(happened(&history, cx), Some(5));
    // The video that kept the GPU busy, instead of the build's line.
    click("happened 3", cx);
    assert_eq!(names(&history, cx), ["Quill Helper (Renderer)"]);
    assert_eq!(history.read_with(cx, |h, _| h.figure()), Figure::Gpu);
    let part = Selection::Range(day(3, 1230), day(3, 1266));
    assert_eq!(selection(&history, cx), part);
    click("Clear", cx);
    assert_eq!(happened(&history, cx), Some(5));
    click("Totals", cx);
    assert_eq!(totals(&history, cx).0.len(), 5);
}

/// The totals of a selection stay while the switch isn't there.
#[gpui_kit::test]
fn what_happened_follows_the_range(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("What happened", cx);
    for (span, count) in [("24 hours", 2), ("30 days", 5), ("1 hour", 0)] {
        click(span, cx);
        assert_eq!(happened(&history, cx), Some(count), "{span}");
    }
    click_graph(500., cx);
    assert!(happened(&history, cx).is_none() && moment(&history, cx).is_some());
    click("Open Recording…", cx);
    assert_eq!(happened(&history, cx), Some(0), "ten minutes at 40%");
}

// MARK: Lines of processes

#[gpui_kit::test]
fn a_click_on_a_name_draws_it(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let row = |cx: &mut VisualTestContext| cx.debug_bounds("draw syncd").expect("its row");
    let before = row(cx);
    click("draw compiler", cx);
    click("draw syncd", cx);
    assert_eq!(names(&history, cx), ["compiler", "syncd"]);
    assert_eq!(row(cx), before, "the rows stay under the pointer");
    click("draw compiler", cx);
    assert_eq!(names(&history, cx), ["syncd"]);
    click("take out syncd", cx);
    assert!(names(&history, cx).is_empty());
    // The arrow keys and Escape still belong to the Timeline.
    click_graph(500., cx);
    click("draw Quill", cx);
    let first = moment(&history, cx).expect("a record");
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(moment(&history, cx), Some(first + 2000));
    drag_graph(500., 600., cx);
    click("draw Quill", cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(selection(&history, cx), Selection::Nothing);
}

#[gpui_kit::test]
fn lines_follow_the_range_and_the_figure(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let first = |cx: &VisualTestContext| {
        history.read_with(cx, |h, _| {
            let points = &h.shown().unwrap().lines[0].points;
            let last = points.last().unwrap().segment;
            (points[0].time_ms, points[0].value.avg, last)
        })
    };
    click("draw Quill", cx);
    assert_eq!(names(&history, cx), ["Quill"]);
    // Nothing was recorded from 9:12 to 9:18, so there are two parts.
    assert_eq!(first(cx).2, 1);
    click("Network", cx);
    assert_eq!(names(&history, cx), ["Quill"]);
    assert_eq!(first(cx).1, 27_000.);
    let order = cx.update(|window, cx| {
        let window = window.root::<Timeline>().flatten().unwrap();
        let details = window.read(cx).details.read(cx);
        details.totals.read(cx).names(cx).0
    });
    assert_eq!(order[..2], ["syncd", "Tuner"], "by what the graph shows");
    click("7 days", cx);
    assert!(first(cx).0 < NOW - 6 * DAY);
    click("take out Quill", cx);
    assert!(names(&history, cx).is_empty());
}

#[gpui_kit::test]
fn an_alert_draws_the_names_its_pattern_meant(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("draw Tuner", cx);
    click("GPU", cx);
    let show = |time, pattern: &str, cx: &mut VisualTestContext| {
        let subject = Subject::Moment(time, vec![pattern.to_owned()]);
        tell(&history, cx, |h, cx| h.open(subject, cx));
        names(&history, cx)
    };
    assert_eq!(show(at(38), "COMP*", cx), ["Tuner", "compiler"]);
    assert_eq!(history.read_with(cx, |h, _| h.figure()), Figure::Cpu);
    assert_eq!(selection(&history, cx), Selection::Moment(at(38)));
    // The next one takes its place, not that of what the user chose.
    assert_eq!(show(SPIKE, "syncd", cx), ["Tuner", "syncd"]);
    // A pattern that finds nothing isn't a name.
    assert_eq!(show(at(12), "x*", cx), ["Tuner"]);
    tell(&history, cx, |h, cx| {
        h.open(Subject::Processes(vec!["Orbit".into()]), cx);
    });
    assert_eq!(names(&history, cx), ["Tuner", "Orbit"]);
    click("Open Recording…", cx);
    assert!(names(&history, cx).is_empty());
}

// MARK: Recordings

#[gpui_kit::test]
fn a_recording_opens_whole_and_closes_to_the_history(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let strip = |cx: &VisualTestContext| {
        history.read_with(cx, |h, _| {
            let overview = h.overview().expect("the strip");
            (overview.from_ms, overview.to_ms)
        })
    };
    assert_eq!(strip(cx), (NOW - 7 * DAY, NOW));
    click("Open Recording…", cx);
    let file = history.read_with(cx, |h, _| {
        assert!(h.error().is_none() && !h.can_go_earlier() && !h.can_go_later());
        h.recording().expect("it is open").clone()
    });
    assert_eq!(file.name, "metron-2026-01-15-093000.csv");
    assert_eq!(file.to_ms, at(40));
    assert_eq!(strip(cx), (file.from_ms, file.to_ms));
    let (rows, note) = totals(&history, cx);
    assert_eq!(rows.len(), 5);
    assert!(note.expect("a note").ends_with("busiest processes only"));
    assert!(cx.debug_bounds("Now").is_none());

    // A part of it, and all of it again.
    tell(&history, cx, |h, cx| h.zoom(0.5, 0.5, cx));
    let (from, to, _) = range(&history, cx);
    assert!(from > file.from_ms && to < file.to_ms);
    click("Whole Recording", cx);
    let whole = range(&history, cx);
    assert_eq!((whole.1, whole.2), (file.to_ms, false));

    click("Back to History", cx);
    assert!(history.read_with(cx, |h, _| h.recording().is_none()));
    assert_eq!(range(&history, cx), (at(0), at(60), true));
    assert_eq!(strip(cx), (NOW - 7 * DAY, NOW));
}

#[gpui_kit::test]
fn a_broken_file_leaves_the_history_on_screen(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let before = (range(&history, cx), totals(&history, cx));
    let folder = std::env::temp_dir();
    let name = format!("metron-broken-{}.csv", std::process::id());
    let file = folder.join(&name);
    std::fs::write(&file, "name,colour\napple,red\n").unwrap();
    tell(&history, cx, |h, cx| h.open_recording(file.clone(), cx));
    std::fs::remove_file(&file).unwrap();
    history.read_with(cx, |h, _| {
        assert!(h.error().expect("why").contains(&name));
        assert!(h.recording().is_none());
    });
    // Still reading the history, not the file.
    click("Earlier", cx);
    click("Now", cx);
    assert_eq!((range(&history, cx), totals(&history, cx)), before);
    click("Dismiss", cx);
    assert!(history.read_with(cx, |h, _| h.error().is_none()));
}

/// Something is still being read when the user opens a file.
#[gpui_kit::test]
fn an_answer_about_a_closed_source_is_dropped(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    tell(&history, cx, |h, cx| {
        h.open_recording(demo::history::recording(), cx);
    });
    // The graphs of the recording are asked for, and then it is closed.
    tell(&history, cx, |h, cx| {
        h.step(-1, cx);
        h.zoom(0.5, 0.5, cx);
        h.close_recording(cx);
    });
    assert_eq!(range(&history, cx), (at(0), at(60), true));
    let events = history.read_with(cx, |h, _| h.shown().unwrap().view.events.len());
    assert!(events > 0, "a recording has none");
}

// MARK: From elsewhere

/// The history in the last window that was opened.
fn opened(cx: &mut TestAppContext) -> Option<(Selection, Vec<String>)> {
    cx.run_until_parked();
    cx.update(|cx| {
        let mut windows = cx.windows().into_iter();
        windows.find_map(|window| {
            window
                .update(cx, |_, window, cx| {
                    let root = window.root::<Root>().flatten()?;
                    let view = root.read(cx).view().clone();
                    let timeline = view.downcast::<Timeline>().ok()?;
                    let history = timeline.read(cx).history.read(cx);
                    let names = history.drawn().names().into_iter();
                    Some((history.selection(), names.map(str::to_owned).collect()))
                })
                .ok()
                .flatten()
        })
    })
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

#[gpui_kit::test]
fn an_action_opens_the_timeline_or_turns_the_open_one(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(1, cx);
    let main = cx.update(|cx| cx.windows()[0]);
    let visual = &mut VisualTestContext::from_window(main, cx);
    let names = Subject::Processes(strings(&["Orbit", "syncd"]));
    visual.dispatch_action(ShowInTimeline(names));
    let expected = (Selection::Nothing, strings(&["Orbit", "syncd"]));
    assert_eq!(opened(cx), Some(expected));
    let visual = &mut VisualTestContext::from_window(main, cx);
    visual.dispatch_action(ShowInTimeline(Subject::Moment(SPIKE, vec![])));
    let expected = (Selection::Moment(SPIKE), strings(&["Orbit", "syncd"]));
    assert_eq!(opened(cx), Some(expected));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
}

#[gpui_kit::test]
fn an_event_and_the_inspector_lead_there(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    pass(3, cx);
    let main = cx.update(|cx| cx.windows()[0]);
    let visual = &mut VisualTestContext::from_window(main, cx);
    model.update(visual, |m, cx| {
        m.change(|s| s.shows_events = true);
        m.events.append([Event {
            time_ms: at(38),
            kind: EventKind::Alert,
            pid: None,
            name: "comp*".into(),
            detail: "≥ 400% CPU for 30 s".into(),
        }]);
        cx.notify();
    });
    visual.run_until_parked();
    click("event in timeline", visual);
    let expected = (Selection::Moment(at(38)), strings(&["compiler"]));
    assert_eq!(opened(cx), Some(expected));

    let visual = &mut VisualTestContext::from_window(main, cx);
    visual.dispatch_action(Inspect(2101));
    visual.run_until_parked();
    click("Show in Timeline", visual);
    let expected = strings(&["compiler", "Orbit"]);
    assert_eq!(opened(cx).expect("the window").1, expected);
}

#[gpui_kit::test]
fn a_click_on_the_live_graph_says_which_moment(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    // The whole graph.
    pass(300, cx);
    let main = cx.update(|cx| cx.windows()[0]);
    let press = |x: f32, cx: &mut TestAppContext| {
        let visual = &mut VisualTestContext::from_window(main, cx);
        let at = point(px(x), px(150.));
        visual.simulate_mouse_move(at, None, Modifiers::none());
        visual.run_until_parked();
        visual.simulate_click(at, Modifiers::none());
        visual.run_until_parked();
        opened(cx).map(|(selection, _)| match selection {
            Selection::Moment(time) => time,
            other => panic!("{other:?}"),
        })
    };
    // Without the recorder there is nothing to show there.
    let recorder = cx.update(|cx| cx.global::<Windows>().recorder.clone());
    let off = |is_off: bool, cx: &mut TestAppContext| {
        recorder.update(cx, |r, _| {
            r.status = Some(if is_off {
                demo::recorder_off()
            } else {
                demo::recorder_status()
            });
        });
        pass(1, cx);
    };
    off(true, cx);
    assert_eq!(press(200., cx), None);
    off(false, cx);
    let second = press(200., cx).expect("the Timeline");
    let first = press(100., cx).expect("the Timeline");
    assert!(first < second);
    model.read_with(cx, |m, _| {
        let points = m.history.points();
        assert!(points.iter().any(|p| p.time_ms == second));
    });
}

#[gpui_kit::test]
fn a_clicked_notification_leads_to_its_moment(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(1, cx);
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: format!("alert-{}-comp*", at(38)).into(),
            action_id: None,
        });
    };
    answer(cx);
    let expected = (Selection::Moment(at(38)), strings(&["compiler"]));
    assert_eq!(opened(cx), Some(expected));
    // Also when no window is open.
    cx.update(|cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    cx.run_until_parked();
    assert_eq!(opened(cx), None);
    answer(cx);
    let expected = (Selection::Moment(at(38)), strings(&["compiler"]));
    assert_eq!(opened(cx), Some(expected));
}

/// A history that isn't there offers the recorder, and what was clicked
/// waits in vain.
#[gpui_kit::test]
fn nothing_recorded_takes_a_subject_too(cx: &mut TestAppContext) {
    let nowhere = Source {
        folder: "/nowhere".into(),
        ..demo::history::source()
    };
    let (history, cx) = open(nowhere, cx);
    tell(&history, cx, |h, cx| {
        h.open(Subject::Moment(at(38), vec!["comp*".into()]), cx);
    });
    assert!(history.read_with(cx, |h, _| h.is_empty()));
    assert!(cx.debug_bounds("Turn On Background Recording").is_some());
    cx.update(|_, cx| assert!(!windows::records(cx)));
}

#[gpui_kit::test]
fn everything_around_a_moment_has_a_name(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::history::source(), cx);
    cx.simulate_accessibility_activation();
    let check = |state: &str, cx: &mut VisualTestContext| {
        redraw(cx);
        for node in nodes(cx) {
            let is_named = !node.label.is_empty();
            assert!(!node.can_click || is_named, "{state}: {node:?}");
        }
    };
    let has = |label: &str, cx: &mut VisualTestContext| {
        let all = nodes(cx);
        assert!(all.iter().any(|n| n.label == label), "{label}: {all:#?}");
    };
    click("draw compiler", cx);
    check("a line", cx);
    has("Take compiler out of the graph", cx);
    click_graph(500., cx);
    check("a moment", cx);
    has("Previous", cx);
    // Not `drag_graph`: with a screen reader everything is drawn each time.
    let (left, none) = (MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(point(px(500.), px(120.)), left, none);
    cx.simulate_mouse_move(point(px(600.), px(120.)), left, none);
    cx.simulate_mouse_up(point(px(600.), px(120.)), left, none);
    cx.run_until_parked();
    assert!(cx.debug_bounds("Zoom to Selection").is_some());
    check("a range", cx);
    click("Clear", cx);
    click("7 days", cx);
    click("What happened", cx);
    check("what happened", cx);
    has(
        "High GPU, Jan 12 8:30\u{202f}PM – 9:06\u{202f}PM, 36 min, 82% on average, \
         Quill Helper (Renderer), 81%",
        cx,
    );
    click("Open Recording…", cx);
    check("a recording", cx);
}
