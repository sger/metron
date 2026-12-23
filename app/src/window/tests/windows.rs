//! Several windows, one source of samples, and what an alert does.

use std::time::Duration;

use gpui_kit::{
    AppContext, Entity, SystemNotification, SystemNotificationResponse, TestAppContext,
};
use metron_model::{AlertRule, EventKind};

use crate::model::Model;
use crate::recorder::Recorder;
use crate::sampling::{Sampling, Shelf};
use crate::windows::{self, Place, Windows};
use crate::{demo, look, menus, notices};

pub fn start(rules: Vec<AlertRule>, cx: &mut TestAppContext) -> Entity<Model> {
    start_with(rules, demo::recorder(demo::recorder_status()), cx)
}

pub fn start_with(
    rules: Vec<AlertRule>,
    recorder: Recorder,
    cx: &mut TestAppContext,
) -> Entity<Model> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        look::apply(cx);
        let model = cx.new(|_| {
            let mut model = Model::default();
            model.change(|s| s.alert_rules = rules);
            model
        });
        let of = model.clone();
        let sampling = cx.new(|cx| Sampling::new(of, true, Shelf::usual(true), cx));
        let recorder = cx.new(|_| recorder);
        notices::listen(cx);
        windows::begin(
            Windows::new(model.clone(), sampling, recorder, demo::history::source()),
            cx,
        );
        windows::show(Place::Main, cx);
        model
    })
}

pub fn pass(seconds: u64, cx: &mut TestAppContext) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

pub fn taken(model: &Entity<Model>, cx: &TestAppContext) -> u64 {
    model.read_with(cx, |m, _| m.now())
}

#[gpui_kit::test]
fn each_window_exists_once(cx: &mut TestAppContext) {
    let model = start(vec![], cx);
    cx.run_until_parked();
    let count = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    assert_eq!(count(cx), 1);
    for _ in 0..2 {
        // Twice before the first has opened.
        cx.update(|cx| {
            windows::show(Place::Settings, cx);
            windows::show(Place::Settings, cx);
        });
        cx.run_until_parked();
        assert_eq!(count(cx), 2);
    }
    let before = taken(&model, cx);
    pass(3, cx);
    assert!(taken(&model, cx) > before);

    // Without the main window nobody needs samples.
    let main = cx.update(|cx| cx.windows()[0]);
    let close = |_, window: &mut gpui_kit::Window, _: &mut gpui_kit::App| window.remove_window();
    main.update(cx, close).unwrap();
    pass(1, cx);
    let before = taken(&model, cx);
    pass(5, cx);
    assert_eq!(taken(&model, cx), before);
    // The Dock brings it back, and they go on.
    cx.update(|cx| windows::show(Place::Main, cx));
    pass(3, cx);
    assert_eq!(count(cx), 2);
    let before = taken(&model, cx);
    pass(2, cx);
    assert!(taken(&model, cx) > before);
}

#[gpui_kit::test]
fn an_alert_shows_in_the_window_and_as_a_notification(cx: &mut TestAppContext) {
    let rule = |name: &str, notify: bool| AlertRule {
        id: name.to_owned(),
        enabled: true,
        name_match: name.to_owned(),
        threshold_pct: 1.,
        hold_seconds: 2.,
        notify,
    };
    let model = start(vec![rule("comp*", true), rule("Orbit*", false)], cx);
    pass(6, cx);
    let shown: Vec<SystemNotification> = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].title, "Metron Next alert: comp*");
    model.read_with(cx, |m, _| {
        let all = m.events.entries().iter().map(|e| &e.event);
        let mut alerts = all.filter(|e| e.kind == EventKind::Alert);
        let first = alerts.next().expect("both are among the events");
        assert!(!first.detail.is_empty());
        assert_eq!(alerts.count(), 1);
        assert!(shown[0].body == first.detail || first.name != "comp*");
    });
    // They fire once, not every second.
    pass(5, cx);
    assert_eq!(cx.shown_system_notifications().len(), 1);

    // A click on it leads to the window, also to one that was closed.
    cx.update(|cx| windows::show(Place::Settings, cx));
    cx.run_until_parked();
    let main = cx.update(|cx| cx.windows()[0]);
    let close = |_, window: &mut gpui_kit::Window, _: &mut gpui_kit::App| window.remove_window();
    main.update(cx, close).unwrap();
    cx.run_until_parked();
    let count = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    assert_eq!(count(cx), 1);
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: shown[0].tag.clone(),
        action_id: None,
    });
    cx.run_until_parked();
    assert_eq!(count(cx), 2);
}
