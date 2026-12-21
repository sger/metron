//! Alert rules: matching, holding, firing once, and the saved format.

mod common;

use common::{row, snapshot};
use metron_model::{AlertEvaluator, AlertRule, EventKind};

fn rule(name: &str, threshold_pct: f64, hold_seconds: f64) -> AlertRule {
    AlertRule {
        id: format!("rule-{name}"),
        enabled: true,
        name_match: name.to_owned(),
        threshold_pct,
        hold_seconds,
        notify: false,
    }
}

#[test]
fn wildcards_match_without_case() {
    let matches = |pattern, name| rule(pattern, 1.0, 0.0).matches(name);
    assert!(matches("cargo", "Cargo"));
    assert!(!matches("cargo", "cargo-clippy"));
    assert!(matches("cargo*", "cargo-clippy"));
    assert!(matches("*helper*", "Google Chrome Helper (Renderer)"));
    assert!(matches("a*b*c", "aXbYbZc"));
    assert!(!matches("a*b*c", "aXbY"));
    assert!(matches("*", ""));
    assert!(matches("É*", "école"));
    assert!(!matches("", "x"));
}

#[test]
fn fires_once_after_the_hold_then_rearms() {
    let mut e = AlertEvaluator::default();
    let rules = [rule("yes", 80.0, 3.0)];
    let fired: Vec<usize> = [100.0, 100.0, 100.0, 100.0, 10.0, 100.0, 100.0, 100.0]
        .iter()
        .zip(1..)
        .map(|(&cpu, second)| {
            let s = snapshot(second, vec![row(1, "yes", Some(cpu))]);
            e.evaluate(&s, &rules).len()
        })
        .collect();
    // Held for 3 s, then once only; it clears at 5 and fires again at 8.
    assert_eq!(fired, [0, 0, 1, 0, 0, 0, 0, 1]);
}

#[test]
fn zero_hold_fires_on_the_first_tick() {
    let mut e = AlertEvaluator::default();
    let notify = AlertRule {
        notify: true,
        ..rule("yes", 80.0, 0.0)
    };
    let fired = e.evaluate(&snapshot(1, vec![row(1, "yes", Some(90.0))]), &[notify]);
    assert_eq!(fired.len(), 1);
    assert!(fired[0].notify);
    assert_eq!(fired[0].event.kind, EventKind::Alert);
    assert_eq!(fired[0].event.name, "yes");
}

#[test]
fn sums_matching_processes_and_ignores_restricted() {
    let mut e = AlertEvaluator::default();
    let rows = vec![
        row(1, "clang", Some(80.0)),
        row(2, "clang++", Some(80.0)),
        row(3, "clang", None),
        row(4, "ld", Some(500.0)),
    ];
    let fired = e.evaluate(&snapshot(1, rows), &[rule("clang*", 150.0, 0.0)]);
    // Equal CPU: by name.
    assert_eq!(
        fired[0].event.detail,
        "160% CPU for 1 s (threshold 150%): clang 80%, clang++ 80%"
    );
}

#[test]
fn disabled_and_removed_rules_forget_their_state() {
    let on = rule("yes", 50.0, 2.0);
    let off = AlertRule {
        enabled: false,
        ..on.clone()
    };
    for away in [vec![off], vec![]] {
        let mut e = AlertEvaluator::default();
        let mut tick = |second, rules: &[AlertRule]| {
            let s = snapshot(second, vec![row(1, "yes", Some(100.0))]);
            e.evaluate(&s, rules).len()
        };
        let on = [on.clone()];
        assert_eq!(tick(1, &on), 0);
        assert_eq!(tick(2, &away), 0);
        // Counting starts over: one tick isn't the 2 s hold.
        assert_eq!(tick(3, &on), 0);
        assert_eq!(tick(4, &on), 1);
    }
}

#[test]
fn a_clock_that_goes_back_counts_from_there() {
    let mut e = AlertEvaluator::default();
    let rules = [rule("yes", 80.0, 3.0)];
    let fired: Vec<usize> = [5000, 100, 101, 102]
        .iter()
        .map(|&second| {
            let s = snapshot(second, vec![row(1, "yes", Some(100.0))]);
            e.evaluate(&s, &rules).len()
        })
        .collect();
    assert_eq!(fired, [0, 0, 0, 1]);
}

/// What the app has saved in its settings since 0.1.0.
#[test]
fn reads_and_writes_the_saved_rules() {
    let saved = r#"[{"enabled":true,"holdSeconds":10,"id":"6F1C2C1E-0D5B-4F0B-9C64-1B8C5F0E7A11","nameMatch":"cargo*","notify":true,"thresholdPct":300}]"#;
    let rules: Vec<AlertRule> = serde_json::from_str(saved).unwrap();
    assert_eq!(
        rules,
        [AlertRule {
            id: "6F1C2C1E-0D5B-4F0B-9C64-1B8C5F0E7A11".into(),
            enabled: true,
            name_match: "cargo*".into(),
            threshold_pct: 300.0,
            hold_seconds: 10.0,
            notify: true,
        }]
    );
    let again: serde_json::Value = serde_json::to_value(&rules).unwrap();
    let keys: Vec<&String> = again[0].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "enabled",
            "holdSeconds",
            "id",
            "nameMatch",
            "notify",
            "thresholdPct"
        ]
    );
}
