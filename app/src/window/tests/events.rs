//! The list of what happened.

use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::{click, next_second, open, selected};
use crate::demo;

#[gpui_kit::test]
fn an_event_selects_its_process(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    assert!(cx.debug_bounds("events list").is_none());
    model.update(cx, |m, _| {
        m.events = Default::default();
        m.events.append(demo::events());
    });
    click("events", cx);
    let events = model.read_with(cx, |m, _| {
        let entries = m.events.entries().iter().rev();
        entries.map(|e| e.event.clone()).collect::<Vec<_>>()
    });
    // The newest on top: packager ended, so there is nothing to select.
    assert_eq!(events[0].name, "packager");
    click("event 0", cx);
    assert_eq!(selected(&model, cx), None);
    // The alert's rule isn't a process, but it says which one it was.
    click("event 2", cx);
    assert_eq!(
        (events[2].pid, selected(&model, cx)),
        (Some(3311), Some(3311))
    );
    // New ones push the others down.
    next_second(&model, 1, cx);
    let before = model.read_with(cx, |m, _| m.events.entries().len());
    model.update(cx, |m, cx| {
        m.note(events[4].clone());
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        model.read_with(cx, |m, _| m.events.entries().len()),
        before + 1
    );
    click("events", cx);
    assert!(cx.debug_bounds("events list").is_none());
}

#[gpui_kit::test]
fn they_can_be_made_higher(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("events", cx);
    let height = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.settings().events_height);
    let mut drag = |by: f32| {
        let from = cx.debug_bounds("events-edge").expect("the edge").center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        let to = from + point(px(0.), px(by));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        height(cx)
    };
    let usual = 150.;
    assert_eq!(drag(-40.), usual + 40.);
    let range = crate::window::events::HEIGHT;
    assert_eq!(drag(900.), *range.start());
    assert_eq!(drag(-2000.), *range.end());
}
