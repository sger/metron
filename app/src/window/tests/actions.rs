//! Quitting and pausing from the window. Made-up processes stand in: nothing
//! real is touched and no dialog opens.

use std::rc::Rc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, next_second, open};
use crate::actions::{Actions, Answer};
use crate::demo::{LAST, Pretend};
use crate::menus;
use crate::model::Model;
use crate::window::menu::{End, SetBackground, SetPaused};

/// A window whose user answers every question the same way.
fn answering(
    agrees: bool,
    cx: &mut TestAppContext,
) -> (Rc<Pretend>, Entity<Model>, &mut VisualTestContext) {
    let (model, cx) = open(cx);
    let system = Pretend::answering(agrees);
    model.update(cx, |m, _| {
        m.actions = Actions::new(Rc::clone(&system));
        m.events = Default::default();
    });
    (system, model, cx)
}

fn events(model: &Entity<Model>, cx: &VisualTestContext) -> Vec<String> {
    model.read_with(cx, |m, _| {
        let entries = m.events.entries().iter().map(|e| &e.event);
        entries
            .map(|e| format!("{}: {}", e.name, e.detail))
            .collect()
    })
}

#[gpui_kit::test]
fn quitting_asks_first(cx: &mut TestAppContext) {
    let (system, model, cx) = answering(false, cx);
    cx.dispatch_action(End {
        pid: 2101,
        force: false,
    });
    cx.dispatch_action(End {
        pid: 3311,
        force: true,
    });
    cx.run_until_parked();
    let asked: Vec<_> = system.questions.take();
    let titles: Vec<_> = asked.iter().map(|q| q.title.as_str()).collect();
    assert_eq!(titles, ["Quit “Orbit”?", "Force “compiler” to quit?"]);
    assert_eq!(asked[1].answer, Answer::ForceQuit);
    assert!(system.done.borrow().is_empty(), "the user cancelled");
    assert!(events(&model, cx).is_empty());
}

#[gpui_kit::test]
fn the_user_agrees(cx: &mut TestAppContext) {
    let (system, model, cx) = answering(true, cx);
    // Without a selection there is nobody to quit.
    cx.simulate_keystrokes("alt-cmd-q");
    cx.run_until_parked();
    assert!(system.questions.borrow().is_empty());

    click("name 3311", cx);
    cx.simulate_keystrokes("alt-cmd-q");
    cx.run_until_parked();
    assert_eq!(system.done.take(), ["Terminate 3311"]);
    click("name 2101", cx);
    cx.dispatch_action(menus::ForceQuitProcess);
    cx.run_until_parked();
    let whole = ["Kill 2101", "Kill 2138", "Kill 2140", "Kill 2155"];
    assert_eq!(system.done.take(), whole);
    cx.dispatch_action(End {
        pid: 3010,
        force: false,
    });
    cx.run_until_parked();
    assert_eq!(system.done.take(), ["ask 3010"], "it may want to save");
    let expected = [
        "compiler: you asked it to quit",
        "Orbit: you forced it to quit",
        "Quill: you asked it to quit",
    ];
    assert_eq!(events(&model, cx), expected);

    // It has ended meanwhile: a dialog says so.
    system.questions.take();
    cx.dispatch_action(SetPaused(3311, true));
    cx.run_until_parked();
    let why = system.questions.take();
    assert_eq!(why[0].title, "“compiler” can’t be paused");
    assert_eq!(why[0].text, "It has already ended.");
    assert_eq!(why[0].answer, Answer::Fine);
}

#[gpui_kit::test]
fn pausing_shows_at_the_bottom_until_it_is_resumed(cx: &mut TestAppContext) {
    let (system, model, cx) = answering(true, cx);
    assert!(cx.debug_bounds("paused").is_none());
    click("name 2101", cx);
    cx.dispatch_action(menus::TogglePaused);
    cx.dispatch_action(SetPaused(3311, true));
    cx.run_until_parked();
    let stopped = [
        "Stop 2101",
        "Stop 2138",
        "Stop 2140",
        "Stop 2155",
        "Stop 3311",
    ];
    assert_eq!(system.done.take(), stopped);
    assert!(cx.debug_bounds("paused").is_some());
    next_second(&model, LAST + 1, cx);
    assert_eq!(model.read_with(cx, |m, _| m.paused().len()), 2);

    // The selected one alone, then the rest.
    cx.dispatch_action(menus::TogglePaused);
    cx.run_until_parked();
    assert_eq!(system.done.take().len(), 4);
    let paused = |cx: &VisualTestContext| {
        let name = |t: &crate::actions::Target| t.name.clone();
        model.read_with(cx, |m, _| m.paused().iter().map(name).collect::<Vec<_>>())
    };
    assert_eq!(paused(cx), ["compiler"]);
    click("resume paused", cx);
    assert_eq!(system.done.take(), ["Continue 3311"]);
    assert!(paused(cx).is_empty() && cx.debug_bounds("paused").is_none());
    assert!(system.questions.borrow().is_empty(), "nothing to ask");
    let expected = [
        "Orbit: you paused it",
        "compiler: you paused it",
        "Orbit: you resumed it",
        "compiler: you resumed it",
    ];
    assert_eq!(events(&model, cx), expected);
}

#[gpui_kit::test]
fn background_mode_goes_on_and_off(cx: &mut TestAppContext) {
    let (system, model, cx) = answering(true, cx);
    click("name 3305", cx);
    cx.dispatch_action(menus::ToggleBackground);
    let done = system.done.take();
    assert!(done.contains(&"background true 3305".to_owned()));
    assert!(done.contains(&"background true 3311".to_owned()), "a child");
    cx.dispatch_action(menus::ToggleBackground);
    assert!(
        system
            .done
            .take()
            .contains(&"background false 3311".to_owned())
    );
    cx.dispatch_action(SetBackground(160, true));
    cx.run_until_parked();
    assert!(system.done.borrow().is_empty());
    let why = system.questions.take();
    assert_eq!(
        why[0].title,
        "“WindowServer” can’t be put in Background Mode"
    );
    assert_eq!(events(&model, cx).len(), 2);
}

#[gpui_kit::test]
fn what_is_paused_goes_on_when_metron_quits(cx: &mut TestAppContext) {
    let system = {
        let (system, model, cx) = answering(true, cx);
        cx.update(|_, cx| crate::tidy_up_on_quit(&model, cx));
        cx.dispatch_action(SetPaused(3311, true));
        cx.run_until_parked();
        assert_eq!(system.done.take(), ["Stop 3311"]);
        system
    };
    cx.quit();
    // The other one was stopped by something else.
    assert_eq!(system.done.take(), ["Continue 3311"]);
}
