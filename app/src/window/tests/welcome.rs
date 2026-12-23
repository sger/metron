//! The first launch.

use std::sync::Arc;

use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use metron_view::agent::{AgentState, AgentStatus, AppLocation};

use super::spoken::{nodes, redraw};
use super::windows::start_with;
use super::{click, demo};
use crate::demo::Asked;
use crate::model::Model;
use crate::recorder::Recorder;
use crate::window::Welcome;
use crate::windows::{self, Windows};
use crate::{look, menus};

const RECORD: &str = "Record in the background";
const MENU_BAR: &str = "Show Metron in the menu bar";

fn off() -> AgentStatus {
    AgentStatus {
        state: AgentState::Off,
        installed: false,
        ..demo::recorder_status()
    }
}

fn open(recorder: Recorder, cx: &mut TestAppContext) -> (Entity<Model>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        look::apply(cx);
    });
    let (model, recorder) = (cx.new(|_| Model::default()), cx.new(|_| recorder));
    let of = model.clone();
    let (_, cx) = cx.add_window_view(|window, cx| Welcome::new(of, recorder, window, cx));
    cx.run_until_parked();
    (model, cx)
}

fn state(model: &Entity<Model>, cx: &mut VisualTestContext) -> (bool, bool, bool) {
    let is_open = cx.update(|_, cx| !cx.windows().is_empty());
    let settings = model.read_with(cx, |m, _| m.settings().clone());
    (is_open, settings.welcomed, settings.shows_menu_bar)
}

#[gpui_kit::test]
fn both_are_off_until_the_user_turns_them_on(cx: &mut TestAppContext) {
    let asked = Asked::default();
    let recorder = demo::recorder_noting(off(), Arc::clone(&asked));
    let (model, cx) = open(recorder, cx);
    click(MENU_BAR, cx);
    assert_eq!(
        state(&model, cx),
        (true, false, false),
        "not before Continue"
    );
    click(RECORD, cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), ["install"]);
    let settings = model.read_with(cx, |m, _| m.settings().clone());
    assert!(settings.welcomed && settings.shows_menu_bar);
}

#[gpui_kit::test]
fn not_now_changes_nothing(cx: &mut TestAppContext) {
    let asked = Asked::default();
    let (model, cx) = open(demo::recorder_noting(off(), Arc::clone(&asked)), cx);
    click(MENU_BAR, cx);
    click(RECORD, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(asked.lock().unwrap().is_empty());
    let settings = model.read_with(cx, |m, _| m.settings().clone());
    assert!(settings.welcomed && !settings.shows_menu_bar);
}

#[gpui_kit::test]
fn a_recorder_that_does_not_start_keeps_it_open(cx: &mut TestAppContext) {
    let run = |arguments: &[&str]| match arguments[1] {
        "install" => Err("launchctl couldn't load the login item".to_owned()),
        _ => Err("no status".to_owned()),
    };
    let recorder = Recorder::new(Arc::new(run), AppLocation::Permanent, true);
    let (model, cx) = open(recorder, cx);
    let before = cx.update(|window, _| window.bounds().size.height);
    click(RECORD, cx);
    click("Continue", cx);
    redraw(cx);
    assert_eq!(state(&model, cx), (true, false, false));
    let after = cx.update(|window, _| window.bounds().size.height);
    assert!(after > before, "with a line that says why");
}

#[gpui_kit::test]
fn on_the_disk_image_it_asks_again_later(cx: &mut TestAppContext) {
    let asked = Asked::default();
    let mut recorder = demo::recorder_noting(off(), Arc::clone(&asked));
    recorder.location = AppLocation::Temporary;
    let (model, cx) = open(recorder, cx);
    click(RECORD, cx);
    click(MENU_BAR, cx);
    click("Continue", cx);
    assert!(asked.lock().unwrap().is_empty());
    let settings = model.read_with(cx, |m, _| m.settings().clone());
    assert!(!settings.welcomed && settings.shows_menu_bar);
}

/// Metron's first launch with such a recorder. How many windows there are
/// in the end.
fn first_launch(status: AgentStatus, windows: usize, cx: &mut TestAppContext) {
    let model = start_with(vec![], demo::recorder(status), cx);
    cx.run_until_parked();
    cx.update(|cx| cx.global_mut::<Windows>().welcomes = true);
    let main = cx.update(|cx| cx.windows()[0]);
    main.update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1, "it isn't known yet");
    let recorder = cx.update(|cx| cx.global::<Windows>().recorder.clone());
    recorder.update(cx, |r, cx| r.refresh(cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
    let is_done = model.read_with(cx, |m, _| m.settings().welcomed);
    assert_eq!(is_done, windows == 1);
    // Never twice.
    cx.update(windows::welcome);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);
}

#[gpui_kit::test]
fn it_comes_once(cx: &mut TestAppContext) {
    first_launch(off(), 2, cx);
}

#[gpui_kit::test]
fn whoever_records_already_has_made_the_choice(cx: &mut TestAppContext) {
    first_launch(demo::recorder_status(), 1, cx);
}

#[gpui_kit::test]
fn everything_in_it_has_a_name(cx: &mut TestAppContext) {
    let (_, cx) = open(demo::recorder(off()), cx);
    cx.simulate_accessibility_activation();
    redraw(cx);
    let all = nodes(cx);
    for node in &all {
        assert!(!node.can_click || !node.label.is_empty(), "{node:?}");
    }
    let has = |role: &str, label: &str| all.iter().any(|n| n.role == role && n.label == label);
    assert!(has("Heading", "Welcome to Metron"));
    assert!(has("Switch", RECORD) && has("Switch", MENU_BAR));
    assert!(has("Button", "Continue") && has("Button", "Not Now"));
}
