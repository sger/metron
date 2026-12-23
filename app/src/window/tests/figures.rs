//! What the Timeline's graphs can show of the whole Mac, and why there are no
//! records of a time.

use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use metron_model::history::{AwayKind, Figure};

use super::click;
use super::moments::{click_graph, names};
use super::spoken::{nodes, redraw};
use super::timeline::{DAY, MINUTE, NOW, at, open, place, range};
use crate::demo;
use crate::history::{Details, History, Selection, Subject};
use crate::window::Timeline;

fn figure(history: &Entity<History>, cx: &VisualTestContext) -> Figure {
    history.read_with(cx, |h, _| h.figure())
}

/// What a screen reader says about the graphs.
fn said(cx: &mut VisualTestContext) -> (String, String) {
    redraw(cx);
    let nodes = nodes(cx);
    let graphs = nodes.iter().find(|n| n.label.starts_with("Recorded "));
    let graphs = graphs.unwrap_or_else(|| panic!("no graphs: {nodes:#?}"));
    (graphs.label.clone(), graphs.value.clone())
}

/// Whether these words stand somewhere in the window.
fn shows(text: &str, cx: &mut VisualTestContext) -> bool {
    redraw(cx);
    let nodes = nodes(cx);
    nodes
        .iter()
        .any(|n| n.label.contains(text) || n.value.contains(text))
}

#[gpui_kit::test]
fn every_figure_can_be_chosen(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    cx.simulate_accessibility_activation();
    for (name, chosen, label, figures) in [
        ("GPU", Figure::Gpu, "GPU and chip power", "GPU "),
        (
            "Memory",
            Figure::Memory,
            "memory and memory pressure",
            "Memory used ",
        ),
        (
            "Network",
            Figure::Network,
            "network and chip power",
            "Network ",
        ),
        ("Disk", Figure::Disk, "disk and chip power", "Read "),
        (
            "Heat",
            Figure::Heat,
            "temperatures and fans, rpm",
            "CPU temperature ",
        ),
        (
            "Battery",
            Figure::Battery,
            "battery and its power",
            "Battery charge ",
        ),
    ] {
        click(name, cx);
        assert_eq!(figure(&history, cx), chosen);
        let (what, how_much) = said(cx);
        assert_eq!(what, format!("Recorded {label}"));
        assert!(how_much.starts_with(figures), "{how_much}");
        assert!(how_much.ends_with("; not recording once"), "{how_much}");
    }
    // The table goes by what the graph shows.
    let first = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let window = window.root::<Timeline>().flatten().unwrap();
            let totals = window.read(cx).details.read(cx).totals.clone();
            totals.read(cx).names(cx).0[0].clone()
        })
    };
    assert_eq!(first(cx), "compiler", "by CPU time");
    click("Memory", cx);
    assert_eq!(first(cx), "compiler");
    click("Network", cx);
    assert_eq!(first(cx), "syncd");
}

/// Processes have no temperature: their lines come back with the CPU.
#[gpui_kit::test]
fn a_name_leads_from_heat_to_the_cpu(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("draw Quill", cx);
    click("Memory", cx);
    assert!(cx.debug_bounds("take out Quill").is_some());
    let points = history.read_with(cx, |h, _| h.shown().unwrap().lines[0].points.len());
    assert!((50..=60).contains(&points), "one a minute, not {points}");
    // Every place between two of its points has a figure.
    let has_both = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let window = window.root::<Timeline>().flatten().unwrap();
            let graphs = window.read(cx).graphs.read(cx);
            let curves = graphs.curves.clone().unwrap();
            (1_500..1_560).all(|second| curves.figures(at(0) + second * 1000, 10_000).len() == 3)
        })
    };
    assert!(has_both(cx), "used, swap and Quill");
    click("Heat", cx);
    assert!(cx.debug_bounds("take out Quill").is_none());
    click("draw Quill", cx);
    assert_eq!(figure(&history, cx), Figure::Cpu);
    assert_eq!(names(&history, cx), ["Quill"], "it isn't taken away");
    click("Battery", cx);
    history.update(cx, |h, cx| {
        h.open(Subject::Processes(vec!["Tuner".into()]), cx);
    });
    cx.run_until_parked();
    assert_eq!(figure(&history, cx), Figure::Cpu);
    assert_eq!(names(&history, cx), ["Quill", "Tuner"]);
}

/// A CSV recording knows nothing of a battery.
#[gpui_kit::test]
fn the_battery_is_only_offered_where_there_is_one(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    let offers = |cx: &VisualTestContext| {
        history.read_with(cx, |h, _| h.figures().contains(&Figure::Battery))
    };
    assert!(offers(cx) && cx.debug_bounds("Battery").is_some());
    click("Battery", cx);
    click("Open Recording…", cx);
    assert!(!offers(cx) && cx.debug_bounds("Battery").is_none());
    assert_eq!(figure(&history, cx), Figure::Cpu);
    click("Back to History", cx);
    assert!(offers(cx));
}

#[gpui_kit::test]
fn low_memory_opens_the_memory_graph(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    click("7 days", cx);
    click("What happened", cx);
    click("happened 4", cx);
    assert_eq!(figure(&history, cx), Figure::Memory);
    click("Clear", cx);
    click("happened 0", cx);
    assert_eq!(figure(&history, cx), Figure::Heat);
}

// MARK: Why there are no records

/// Why nothing was recorded at the selected moment.
fn why(history: &Entity<History>, cx: &VisualTestContext) -> Option<AwayKind> {
    history.read_with(cx, |h, _| {
        let details = h.details().expect("something");
        assert!(matches!(**details, Details::Moment(None)));
        h.pause().and_then(|p| p.why)
    })
}

#[gpui_kit::test]
fn a_click_on_a_gap_says_why(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    cx.simulate_accessibility_activation();
    click_graph(place(at(15)), cx);
    assert_eq!(why(&history, cx), Some(AwayKind::Stopped));
    assert!(shows("Metron wasn\u{2019}t recording", cx) || shows("Metron wasn't recording", cx));
    assert!(shows("6 min", cx));
    click_graph(place(at(25)), cx);
    let pause = history.read_with(cx, |h, _| h.pause().copied());
    assert_eq!(pause, None, "there is a record");

    // Both nights of the last two days.
    click("7 days", cx);
    let click_at = |time: u64, cx: &mut VisualTestContext| {
        let x = 12. + 972. * (1. - (NOW - time) as f32 / (7 * DAY) as f32);
        click_graph(x, cx);
        why(&history, cx)
    };
    let night = NOW - 6 * 60 * MINUTE;
    assert_eq!(click_at(night, cx), Some(AwayKind::Asleep));
    assert!(shows("The Mac was asleep", cx));
    assert!(shows("4 h, woke up briefly once", cx));
    assert_eq!(click_at(night - DAY, cx), Some(AwayKind::Off));
    assert!(shows("The Mac was off", cx));
    // An older recorder didn't note it.
    assert_eq!(click_at(night - 6 * DAY, cx), None);
    assert!(shows("Nothing was recorded", cx));
}

/// Pointing at one says the same, in every kind of graph.
#[gpui_kit::test]
fn the_pointer_on_a_gap_says_why(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::history::source(), cx);
    let bubble = |minute: i64, cx: &mut VisualTestContext| {
        let at = point(px(place(at(minute))), px(120.));
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        cx.debug_bounds("bubble")
    };
    for name in ["CPU", "Memory", "Heat"] {
        click(name, cx);
        assert!(bubble(15, cx).is_some(), "{name}");
    }
    click("CPU", cx);
    assert!(bubble(5, cx).is_none());
    // It stays inside the graphs, however close the gap is to an edge.
    cx.simulate_resize(size(px(760.), px(480.)));
    click("24 hours", cx);
    let edge = cx.debug_bounds("load").expect("the graph");
    for x in [edge.left() + px(2.), edge.right() - px(2.)] {
        cx.simulate_mouse_move(point(x, px(120.)), None, Modifiers::none());
        cx.run_until_parked();
        if let Some(bubble) = cx.debug_bounds("bubble") {
            assert!(bubble.left() >= edge.left() && bubble.right() <= edge.right());
        }
    }
}

/// The reason comes from the record after it, which isn't in view.
#[gpui_kit::test]
fn a_night_alone_says_why_too(cx: &mut TestAppContext) {
    let (history, cx) = open(demo::history::source(), cx);
    cx.simulate_accessibility_activation();
    let five = NOW - 5 * 60 * MINUTE;
    history.update(cx, |h, cx| h.open(Subject::Moment(five, vec![]), cx));
    cx.run_until_parked();
    let (from, to, _) = range(&history, cx);
    assert!(from < five && five < to);
    history.read_with(cx, |h, _| {
        assert!(h.shown().unwrap().view.points.is_empty());
        assert_eq!(h.selection(), Selection::Moment(five));
    });
    assert_eq!(why(&history, cx), Some(AwayKind::Asleep));
    assert!(shows("The Mac was asleep", cx));
    assert!(cx.debug_bounds("Go to the Last Record").is_some());
}
