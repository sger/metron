//! The icon in the menu bar: what it says, its panel, and Metron without a
//! window.

use std::time::Duration;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext, px};
use metron_model::{Event, EventKind};
use metron_view::Layout;
use metron_view::events::MarkerKind;

use super::spoken::nodes;
use super::windows::{pass, start, taken};
use super::{click, demo};
use crate::menu_bar::{Label, MenuBar};
use crate::model::Model;
use crate::windows::{self, Place, Windows};

fn bar(cx: &mut TestAppContext) -> Entity<MenuBar> {
    let bar = cx.update(|cx| cx.global::<Windows>().menu_bar.clone());
    bar.expect("since the start")
}

fn label(cx: &mut TestAppContext) -> Label {
    bar(cx).read_with(cx, |b, _| b.label.clone())
}

fn panel(cx: &mut TestAppContext) -> Option<AnyWindowHandle> {
    bar(cx).read_with(cx, |b, _| b.panel())
}

fn click_icon(cx: &mut TestAppContext) {
    bar(cx).update(cx, |b, cx| b.clicked(cx));
    cx.run_until_parked();
}

fn open_panel(cx: &mut TestAppContext) -> VisualTestContext {
    click_icon(cx);
    let window = panel(cx).expect("the panel is open");
    VisualTestContext::from_window(window, cx)
}

fn switch(is_on: bool, model: &Entity<Model>, cx: &mut TestAppContext) {
    model.update(cx, |m, cx| {
        m.change(|s| s.shows_menu_bar = is_on);
        cx.notify();
    });
    cx.run_until_parked();
}

fn close_main(cx: &mut TestAppContext) {
    let main = cx.update(|cx| cx.windows()[0]);
    main.update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

fn count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| cx.windows().len())
}

/// Metron with the icon and without a window.
fn alone(cx: &mut TestAppContext) -> Entity<Model> {
    let model = start(vec![], cx);
    switch(true, &model, cx);
    pass(2, cx);
    close_main(cx);
    assert_eq!(count(cx), 0);
    model
}

#[gpui_kit::test]
fn with_the_icon_it_goes_on_without_a_window(cx: &mut TestAppContext) {
    let model = alone(cx);
    pass(3, cx);
    let (before, said) = (taken(&model, cx), label(cx));
    assert!(said.text().ends_with('%'), "{said:?}");
    pass(30, cx);
    // The made-up data goes on by a second with each sample.
    assert_eq!((taken(&model, cx) - before) / 1000, 10, "every 3 s");
    // Nobody sees power and temperatures, so nobody reads them.
    let s = model.read_with(cx, |m, _| m.snapshot.clone()).unwrap();
    assert!(s.power.is_none() && s.temps.is_none());
    assert!(s.memory.is_some(), "it costs next to nothing");

    cx.update(|cx| windows::show(Place::Main, cx));
    pass(2, cx);
    let s = model.read_with(cx, |m, _| m.snapshot.clone()).unwrap();
    assert!(s.power.is_some());
    // Without the icon, a window more or less decides again.
    switch(false, &model, cx);
    let before = taken(&model, cx);
    pass(2, cx);
    assert!(taken(&model, cx) > before);
}

#[gpui_kit::test]
fn a_click_opens_the_panel_and_another_closes_it(cx: &mut TestAppContext) {
    let model = alone(cx);
    let mut inside = open_panel(cx);
    assert!(inside.debug_bounds("panel").is_some());
    // Every second now, with power and temperatures.
    pass(2, cx);
    let before = taken(&model, cx);
    pass(5, cx);
    assert_eq!((taken(&model, cx) - before) / 1000, 5);
    let s = model.read_with(cx, |m, _| m.snapshot.clone()).unwrap();
    assert!(s.power.is_some());
    click_icon(cx);
    assert!(panel(cx).is_none() && count(cx) == 0);

    // A click on the icon first takes the keys from the panel.
    pass(1, cx);
    open_panel(cx);
    let window = panel(cx).unwrap();
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    click_icon(cx);
    assert!(panel(cx).is_none(), "it was the same click");
    cx.executor().advance_clock(Duration::from_millis(400));
    click_icon(cx);
    assert!(panel(cx).is_some());
    let mut inside = VisualTestContext::from_window(panel(cx).unwrap(), cx);
    inside.simulate_keystrokes("escape");
    inside.run_until_parked();
    assert!(panel(cx).is_none() && count(cx) == 0);
    let before = taken(&model, cx);
    pass(6, cx);
    assert!(taken(&model, cx) > before, "Metron is still there");
}

#[gpui_kit::test]
fn the_panel_is_as_high_as_what_is_in_it(cx: &mut TestAppContext) {
    let model = alone(cx);
    let check = |cx: &mut TestAppContext| {
        pass(1, cx);
        let mut inside = open_panel(cx);
        let drawn = inside.debug_bounds("panel").expect("the panel").size.height;
        let counted = model.read_with(&inside, |m, _| super::super::Panel::height(m));
        assert!((drawn - counted).abs() < px(1.), "{drawn} {counted}");
        // The test's own windows don't tell their content of a new size.
        let window = inside.update(|window, _| window.bounds().size.height);
        assert_eq!(window, counted);
        click_icon(cx);
    };
    check(cx);
    model.update(cx, |m, _| m.activity.note(&demo::events()));
    check(cx);
    model.update(cx, |m, _| m.snapshot = None);
    check(cx);
}

#[gpui_kit::test]
fn a_busy_app_leads_to_its_row(cx: &mut TestAppContext) {
    let model = alone(cx);
    for (layout, pid_is_app) in [(Layout::Tree, false), (Layout::Apps, true)] {
        model.update(cx, |m, _| m.change(|s| s.layout = layout));
        pass(1, cx);
        let mut inside = open_panel(cx);
        click("busy Quill", &mut inside);
        assert!(panel(cx).is_none());
        assert_eq!(count(cx), 1, "the main window");
        model.read_with(cx, |m, _| {
            let pid = m.selected().expect("a selected row");
            assert_eq!(pid < 0, pid_is_app);
            assert!(m.lines.iter().any(|l| l.pid == pid), "it can be seen");
            assert!(m.shows_inspector());
        });
        model.update(cx, |m, _| m.select(None));
        close_main(cx);
    }
    // The other buttons.
    for (button, windows) in [("Timeline", 1), ("Open Metron", 2), ("Settings", 3)] {
        if panel(cx).is_none() {
            pass(1, cx);
            open_panel(cx);
        }
        let mut inside = VisualTestContext::from_window(panel(cx).unwrap(), cx);
        click(button, &mut inside);
        assert_eq!(count(cx), windows, "{button}");
    }
}

#[gpui_kit::test]
fn a_spike_colours_the_icon_until_somebody_looks(cx: &mut TestAppContext) {
    let model = alone(cx);
    pass(3, cx);
    // The made-up data has spikes of its own.
    open_panel(cx);
    click_icon(cx);
    assert_eq!(label(cx).attention, None);
    let event = |kind| Event {
        time_ms: model.read_with(cx, |m, _| m.now()),
        kind,
        pid: None,
        name: "compiler".into(),
        detail: "310% for 10 s".into(),
    };
    let alert = event(EventKind::Alert);
    model.update(cx, |m, _| m.activity.note(&[alert]));
    pass(3, cx);
    assert_eq!(label(cx).attention, Some(MarkerKind::Alert));
    let mut inside = open_panel(cx);
    assert_eq!(label(cx).attention, None, "seen");
    click("event 0", &mut inside);
    assert_eq!(
        count(cx),
        1,
        "the Timeline with a recorder, else the main window"
    );
}

#[gpui_kit::test]
fn everything_in_the_panel_has_a_name(cx: &mut TestAppContext) {
    let model = alone(cx);
    model.update(cx, |m, _| m.activity.note(&demo::events()));
    let mut inside = open_panel(cx);
    inside.simulate_accessibility_activation();
    super::spoken::redraw(&mut inside);
    let all = nodes(&mut inside);
    for node in &all {
        assert!(!node.can_click || !node.label.is_empty(), "{node:?}");
    }
    let has = |role: &str, label: &str| all.iter().any(|n| n.role == role && n.label == label);
    for name in ["Quill", "Settings", "Quit Metron", "Open Metron"] {
        assert!(has("Button", name), "{name}");
    }
    let says = |start: &str| all.iter().any(|n| n.value.starts_with(start));
    assert!(says("CPU, ") && says("Super, ") && says("Recording in the background"));
}
