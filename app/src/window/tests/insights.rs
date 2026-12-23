//! The totals per name and the report on sources, each in its own window.

use std::time::Duration;

use gpui_kit::component::Root;
use gpui_kit::{
    AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, Window, point, px, size,
};

use super::spoken::{nodes, redraw};
use super::windows::{pass, start, taken};
use super::{click, drag, left};
use crate::menus;
use crate::window::Insights;
use crate::windows::{self, Place};

/// Opens it beside the main window, and gives it as the last of all.
fn show(place: Place, cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(|cx| windows::show(place, cx));
    cx.run_until_parked();
    cx.update(|cx| *cx.windows().last().expect("a window"))
}

fn names(cx: &mut VisualTestContext) -> (Vec<String>, Vec<String>) {
    cx.update(|window, cx| {
        let root = window.root::<Root>().flatten().expect("a window");
        let content = root.read(cx).view().clone();
        let insights = content.downcast::<Insights>().expect("the window");
        insights.read(cx).totals.read(cx).names(cx)
    })
}

fn close(window: AnyWindowHandle, cx: &mut TestAppContext) {
    let close = |_, window: &mut Window, _: &mut gpui_kit::App| window.remove_window();
    window.update(cx, close).expect("the window is open");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_totals_so_far_show_at_once_and_go_on(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    pass(20, cx);
    let seconds = |cx: &TestAppContext| {
        model.read_with(cx, |m, _| {
            let rows = &m.insights.as_ref()?.rows;
            Some(rows.iter().find(|r| r.name == "compiler")?.cpu_seconds)
        })
    };
    assert_eq!(seconds(cx), None, "nobody looks at them");
    let window = show(Place::Insights, cx);
    let first = seconds(cx).expect("they are there without waiting");
    assert!(first > 10., "counted since the start: {first}");
    pass(3, cx);
    assert!(seconds(cx).unwrap() > first);
    close(window, cx);
    pass(2, cx);
    assert_eq!(seconds(cx), None);
}

#[gpui_kit::test]
fn a_reset_starts_from_zero(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    pass(30, cx);
    let window = show(Place::Insights, cx);
    let since = |cx: &TestAppContext| {
        model.read_with(cx, |m, _| m.insights.as_ref().and_then(|i| i.since_ms))
    };
    let before = since(cx).expect("it has counted");
    let mut visual = VisualTestContext::from_window(window, cx);
    click("reset", &mut visual);
    assert_eq!(names(&mut visual).0.len(), 0, "at once");
    assert_eq!(since(cx), None);
    pass(2, cx);
    let after = since(cx).expect("it counts again");
    assert!(after >= before + 29_000, "{before} {after}");
    assert!(!names(&mut visual).0.is_empty());
}

#[gpui_kit::test]
fn titles_sort_and_the_field_searches(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(5, cx);
    let window = show(Place::Insights, cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    cx.run_until_parked();
    assert_eq!(names(cx).0[0], "compiler", "the most CPU time");
    click("total Name", cx);
    let by_name = names(cx).0;
    assert_eq!(by_name[0], "build");
    click("total Name", cx);
    let mut turned = names(cx).0;
    turned.reverse();
    assert_eq!(turned, by_name);

    // The menu's Find reaches this window's field.
    cx.dispatch_action(menus::Find);
    cx.simulate_input("ORBIT h");
    cx.run_until_parked();
    let found = names(cx).0;
    assert_eq!(found, ["Orbit Helper (Renderer)", "Orbit Helper (GPU)"]);
}

#[gpui_kit::test]
fn the_selection_stays_with_its_names(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(5, cx);
    let window = show(Place::Insights, cx);
    let visual = &mut VisualTestContext::from_window(window, cx);
    visual.run_until_parked();
    click("total row 1", visual);
    let third = visual.debug_bounds("total row 2").expect("a third row");
    let secondary = visual.update(|_, cx| Modifiers::secondary_key(cx));
    visual.simulate_click(third.center(), secondary);
    let (all, mut selected) = names(visual);
    assert_eq!(selected, all[1..3]);
    click("total Name", visual);
    pass(3, cx);
    let mut later = names(visual).1;
    later.sort();
    selected.sort();
    assert_eq!(later, selected);
}

#[gpui_kit::test]
fn every_window_gets_only_what_it_shows(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    pass(2, cx);
    let main = cx.update(|cx| cx.windows()[0]);
    let sources = show(Place::Sources, cx);
    show(Place::Insights, cx);
    // Also without the main window.
    close(main, cx);
    let before = taken(&model, cx);
    pass(3, cx);
    assert!(taken(&model, cx) > before);
    assert!(model.read_with(cx, |m, _| m.insights.is_some()));
    // Each is there once.
    show(Place::Sources, cx);
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    close(sources, cx);
    let last = cx.update(|cx| cx.windows()[0]);
    close(last, cx);
    pass(1, cx);
    let before = taken(&model, cx);
    pass(5, cx);
    assert_eq!(taken(&model, cx), before, "nobody looks any more");
}

#[gpui_kit::test]
fn the_report_can_be_copied(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    model.update(cx, |m, _| m.reads = crate::demo::READS);
    pass(2, cx);
    let window = show(Place::Sources, cx);
    let visual = &mut VisualTestContext::from_window(window, cx);
    click("Copy", visual);
    let copied = visual.read_from_clipboard().and_then(|c| c.text());
    let text = copied.expect("a text");
    let version = env!("CARGO_PKG_VERSION");
    let first = format!("Metron {version} on Mac17,9, Apple M5 Pro, macOS 27.3");
    assert_eq!(text.lines().next(), Some(first.as_str()));
    assert!(text.contains("\nMemory: Works\n"), "{text}");
    // For a public bug report.
    for name in ["alex", "Orbit", "compiler"] {
        assert!(!text.contains(name), "{name} in {text}");
    }
    assert!(visual.debug_bounds("Copied").is_some());
}

#[gpui_kit::test]
fn both_windows_are_read_out(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(5, cx);
    for place in [Place::Insights, Place::Sources] {
        let window = show(place, cx);
        let visual = &mut VisualTestContext::from_window(window, cx);
        visual.simulate_accessibility_activation();
        redraw(visual);
        let nodes = nodes(visual);
        for node in &nodes {
            assert!(!node.can_click || !node.label.is_empty(), "{node:?}");
        }
        let has = |role: &str, text: &str| {
            let is_it = |said: &str| said.starts_with(text);
            let mut texts = nodes.iter().filter(|n| n.role == role);
            texts.any(|n| {
                [n.label.as_str(), n.value.as_str()]
                    .iter()
                    .any(|said| is_it(said))
            })
        };
        if place == Place::Insights {
            assert!(has("Button", "Reset") && has("TextInput", "Search"));
            assert!(has("Button", "CPU time") && has("Button", "sorted, highest first"));
            assert!(has("Row", "compiler, CPU time "), "{nodes:#?}");
        } else {
            assert!(has("Label", "Memory: Works."), "{nodes:#?}");
            assert!(has("Button", "Copy"));
        }
    }
}

#[gpui_kit::test]
fn a_dragged_edge_stays_where_it_was_put(cx: &mut TestAppContext) {
    start(vec![], cx);
    pass(5, cx);
    let window = show(Place::Insights, cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    cx.simulate_resize(Insights::SIZE);
    cx.run_until_parked();
    let first = left("total CPU time", cx);
    // What a wider window has to give goes to all seven alike.
    cx.simulate_resize(size(px(900.), px(512.)));
    cx.run_until_parked();
    assert_eq!(left("total CPU time", cx), first + 20.);

    let edge = cx.debug_bounds("total CPU time").expect("the title");
    let from = point(edge.left(), edge.top() + px(12.));
    drag(from, -60., cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
    });
    assert_eq!(left("total CPU time", cx), first - 40.);
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.simulate_resize(size(px(1000.), px(512.)));
    cx.run_until_parked();
    assert_eq!(left("total CPU time", cx), first - 40., "the user's choice");
    assert_eq!(names(cx).0[0], "compiler", "that was no click on a title");
}
