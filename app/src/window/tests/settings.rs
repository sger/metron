//! The settings: alert rules by hand, and a recorder that only pretends.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::ActiveTheme;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use metron_model::{AlertRule, EventKind};
use metron_view::agent::{AgentState, AgentStatus};

use super::click;
use super::spoken::{nodes, redraw};
use crate::actions::Actions;
use crate::demo::{self, Asked, Pretend};
use crate::model::Model;
use crate::recorder::Recorder;
use crate::settings::{SettingsTab, ThemeChoice};
use crate::window::Settings;
use crate::{look, menus};

fn open(
    tab: SettingsTab,
    recorder: Recorder,
    cx: &mut TestAppContext,
) -> (Entity<Model>, Entity<Recorder>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        look::apply(cx);
    });
    let model = cx.new(|_| {
        let mut model = demo::filled();
        model.change(|s| (s.settings_tab, s.alert_rules) = (tab, demo::alert_rules()));
        model
    });
    let recorder = cx.new(|_| recorder);
    let (of, by) = (model.clone(), recorder.clone());
    let (_, cx) = cx.add_window_view(|window, cx| Settings::new(of, by, window, cx));
    cx.simulate_resize(Settings::SIZE);
    // Fields hear that they lost the keys only in the active window.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (model, recorder, cx)
}

fn alerts(cx: &mut TestAppContext) -> (Entity<Model>, &mut VisualTestContext) {
    let recorder = demo::recorder(demo::recorder_status());
    let (model, _, cx) = open(SettingsTab::Alerts, recorder, cx);
    (model, cx)
}

fn rules(model: &Entity<Model>, cx: &VisualTestContext) -> Vec<AlertRule> {
    model.read_with(cx, |m, _| m.settings().alert_rules.clone())
}

fn type_over(what: &'static str, text: &str, cx: &mut VisualTestContext) {
    click(what, cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_alert_is_added_filled_in_and_removed(cx: &mut TestAppContext) {
    let (model, cx) = alerts(cx);
    // Nothing is selected yet.
    click("Remove the selected alert", cx);
    assert_eq!(rules(&model, cx).len(), 3);

    click("Add an alert", cx);
    // The new one has the keys.
    cx.simulate_input("cargo*");
    type_over("CPU % 3", "250", cx);
    // A number counts once the field is left.
    assert_eq!(rules(&model, cx)[3].threshold_pct, 100.);
    type_over("Hold (s) 3", "5", cx);
    cx.simulate_keystrokes("enter");
    click("Notify 3", cx);
    let all = rules(&model, cx);
    let new = &all[3];
    assert_eq!(new.name_match, "cargo*");
    assert_eq!((new.threshold_pct, new.hold_seconds), (250., 5.));
    assert!(new.enabled && new.notify);
    assert!(all[..3].iter().all(|r| r.id != new.id));

    // Clicking into another row selects that one.
    click("Process name 1", cx);
    click("Remove the selected alert", cx);
    let names =
        |all: &[AlertRule]| -> Vec<String> { all.iter().map(|r| r.name_match.clone()).collect() };
    assert_eq!(names(&rules(&model, cx)), ["comp*", "syncd", "cargo*"]);
    click("On 1", cx);
    assert!(rules(&model, cx)[1].enabled);
}

#[gpui_kit::test]
fn what_is_no_number_changes_nothing(cx: &mut TestAppContext) {
    let (model, cx) = alerts(cx);
    type_over("CPU % 0", "a lot", cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(rules(&model, cx), demo::alert_rules());
    // The field shows again what counts.
    cx.simulate_keystrokes("cmd-a cmd-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("300"));
}

#[gpui_kit::test]
fn a_number_counts_when_the_window_closes_on_it(cx: &mut TestAppContext) {
    let (model, cx) = alerts(cx);
    type_over("Hold (s) 2", "90", cx);
    cx.simulate_keystrokes("cmd-w");
    cx.run_until_parked();
    let all = model.read_with(&cx.cx, |m, _| m.settings().alert_rules.clone());
    assert_eq!(all[2].hold_seconds, 90.);
}

#[gpui_kit::test]
fn the_recorder_goes_off_and_on_and_loses_its_history(cx: &mut TestAppContext) {
    let asked = Asked::default();
    let recorder = demo::recorder_noting(demo::recorder_status(), Arc::clone(&asked));
    let (model, recorder, cx) = open(SettingsTab::Recording, recorder, cx);
    let done = || std::mem::take(&mut *asked.lock().unwrap());
    let is_on = |cx: &VisualTestContext| recorder.read_with(cx, |r, _| r.is_on() && !r.is_busy);
    assert!(is_on(cx));
    click("Record in the background", cx);
    assert!(!is_on(cx));
    click("Record in the background", cx);
    assert!(is_on(cx));
    assert_eq!(done(), ["uninstall", "install"]);

    // Nothing goes before the user agrees.
    for agrees in [false, true] {
        let pretend = Pretend::answering(agrees);
        model.update(cx, |m, _| m.actions = Actions::new(pretend.clone()));
        click("Delete History…", cx);
        assert_eq!(pretend.questions.borrow().len(), 1);
        let bytes = recorder.read_with(cx, |r, _| r.status.as_ref().unwrap().history_bytes);
        assert_eq!(bytes == 0, agrees);
    }
    // The recorder has the files open meanwhile.
    assert_eq!(done(), ["uninstall --delete-history", "install"]);
    assert!(is_on(cx));
    click("Delete History…", cx);
    assert_eq!(done(), Vec::<String>::new(), "there is nothing left");
}

/// Until the app replaces the other one, that one's recorder is its own.
#[gpui_kit::test]
fn a_recorder_of_another_app_is_only_shown(cx: &mut TestAppContext) {
    let asked = Asked::default();
    let status = AgentStatus {
        state: AgentState::Stopped,
        version: Some("0.1.0".into()),
        ..demo::recorder_status()
    };
    let mut recorder = demo::recorder_noting(status, Arc::clone(&asked));
    recorder.can_change = false;
    let (_, recorder, cx) = open(SettingsTab::Recording, recorder, cx);
    click("Record in the background", cx);
    click("Delete History…", cx);
    assert!(cx.debug_bounds("Start").is_none());
    // Nor any other way.
    recorder.update(cx, |r, cx| {
        r.turn_on(cx);
        r.turn_off(cx);
        r.delete_history(cx);
        assert!(!r.is_busy);
    });
    cx.run_until_parked();
    assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());
}

#[gpui_kit::test]
fn its_state_is_read_only_while_somebody_looks(cx: &mut TestAppContext) {
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reads = Arc::clone(&count);
    let run = move |_: &[&str]| {
        reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Err("no such file".to_owned())
    };
    let permanent = metron_view::agent::AppLocation::Permanent;
    let recorder = Recorder::new(Arc::new(run), permanent, true);
    let (_, recorder, cx) = open(SettingsTab::General, recorder, cx);
    let taken = || count.swap(0, std::sync::atomic::Ordering::Relaxed);
    let pass = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.executor().advance_clock(Duration::from_secs(5));
            cx.run_until_parked();
        }
    };
    pass(cx);
    assert_eq!(taken(), 0);
    click("Recording", cx);
    assert_eq!(taken(), 1);
    let failure = recorder.read_with(cx, |r, _| r.failure().cloned());
    assert_eq!(failure.as_deref(), Some("no such file"));
    pass(cx);
    assert_eq!(taken(), 3);
    click("Alerts", cx);
    pass(cx);
    assert_eq!(taken(), 0);
    click("Recording", cx);
    taken();
    cx.simulate_keystrokes("cmd-w");
    pass(cx);
    assert_eq!(taken(), 0, "the window is closed");
}

#[gpui_kit::test]
fn a_stopped_recorder_is_noted_once(cx: &mut TestAppContext) {
    let status = AgentStatus {
        state: AgentState::Stopped,
        ..demo::recorder_status()
    };
    let model = cx.new(|_| Model::default());
    let recorder = cx.new(|_| demo::recorder(status));
    recorder.update(cx, |r, cx| r.begin(model.clone(), cx));
    cx.run_until_parked();
    recorder.update(cx, |r, cx| r.refresh(cx));
    cx.run_until_parked();
    model.read_with(cx, |m, _| {
        let all: Vec<_> = m.events.entries().iter().map(|e| &e.event).collect();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].kind, EventKind::Recording);
        assert_eq!(all[0].name, "Background recording needs attention");
    });
}

#[gpui_kit::test]
fn the_user_chooses_light_or_dark(cx: &mut TestAppContext) {
    let recorder = demo::recorder(demo::recorder_status());
    let (model, _, cx) = open(SettingsTab::General, recorder, cx);
    let state = |cx: &mut VisualTestContext| {
        let is_dark = cx.update(|_, cx| cx.theme().is_dark());
        (model.read_with(cx, |m, _| m.settings().theme), is_dark)
    };
    // The system of the tests is light.
    assert_eq!(state(cx), (ThemeChoice::System, false));
    let back = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.theme().background);
    let light = back(cx);
    click("Dark", cx);
    assert_eq!(state(cx), (ThemeChoice::Dark, true));
    assert_ne!(back(cx), light, "Metron's own colours follow");
    click("Light", cx);
    assert_eq!(state(cx), (ThemeChoice::Light, false));
    click("Dark", cx);
    click("Same as macOS", cx);
    assert_eq!(state(cx), (ThemeChoice::System, false));
    assert_eq!(back(cx), light);
}

#[gpui_kit::test]
fn everything_in_the_settings_has_a_name(cx: &mut TestAppContext) {
    let recorder = demo::recorder(demo::recorder_status());
    let (_, _, cx) = open(SettingsTab::General, recorder, cx);
    cx.simulate_accessibility_activation();
    let mut all = vec![];
    for tab in ["General", "Alerts", "Recording"] {
        click(tab, cx);
        redraw(cx);
        let nodes = nodes(cx);
        for node in &nodes {
            assert!(!node.can_click || !node.label.is_empty(), "{tab}: {node:?}");
        }
        all.extend(nodes);
    }
    let has = |role: &str, label: &str| all.iter().any(|n| n.role == role && n.label == label);
    assert!(has("Switch", "Record in the background"));
    assert!(has("RadioButton", "Same as macOS") && has("RadioGroup", "Theme"));
    assert!(has("CheckBox", "On, comp*") && has("CheckBox", "Notify, syncd"));
    assert!(has("TextInput", "CPU %, comp*"));
    assert!(has("Button", "Add an alert") && has("Button", "Delete History…"));
}
