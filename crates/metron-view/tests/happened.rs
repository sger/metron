//! Long stretches in words.

use metron_model::history::{Figure, Stretch, StretchKind};
use metron_view::Clock;
use metron_view::happened::{Happened, count, figure};
use serde_json::{Value, json};

/// 15 Jan 2026 10:00 UTC.
const NOW: u64 = 1_768_471_200_000;
const MINUTE: u64 = 60_000;

/// `minutes` long and an hour ago, with these fields too.
fn stretch(kind: &str, minutes: u64, more: Value) -> Stretch {
    let from = NOW - 60 * MINUTE;
    let mut all = json!({
        "kind": kind, "from": from, "to": from + minutes * MINUTE, "dt": minutes * MINUTE,
    });
    let fields = more.as_object().unwrap().clone();
    all.as_object_mut().unwrap().extend(fields);
    serde_json::from_value(all).unwrap()
}

/// How much, and who.
fn says(kind: &str, more: Value) -> (String, String) {
    let text = Happened::new(&stretch(kind, 10, more), &Clock::default(), NOW);
    (text.how_much, text.program)
}

fn texts(how_much: &str, program: &str) -> (String, String) {
    (how_much.to_owned(), program.to_owned())
}

#[test]
fn it_says_when_and_how_long() {
    let of = |minutes| {
        let more = json!({"v": {"avg": 84.4, "max": 99}, "all": 7200, "known": 7000,
            "procs": [{"name": "compiler", "v": 6000}]});
        Happened::new(
            &stretch("cpu", minutes, more),
            &Clock::default(),
            NOW + 24 * 60 * MINUTE,
        )
    };
    let text = of(10);
    assert_eq!(text.when, "Yesterday 9:00 – 9:10");
    assert_eq!(text.length, "10 min");
    assert_eq!(
        text.sentence(),
        "High CPU, Yesterday 9:00 – 9:10, 10 min, 84% on average, compiler, 1000%"
    );
    assert_eq!(of(120).length, "2 h");
    assert_eq!(of(150).length, "2 h 30 min");
}

#[test]
fn each_kind_has_its_own_words() {
    let program = json!({"v": {"avg": 98.6, "max": 120}, "procs": [{"name": "syncd", "v": 590}]});
    assert_eq!(says("program", program), texts("99% of a core", "syncd"));
    let gpu = json!({"v": {"avg": 82, "max": 90}, "all": 492, "known": 480,
        "procs": [{"name": "Quill", "v": 480}]});
    assert_eq!(says("gpu", gpu), texts("82% on average", "Quill, 80%"));
    let memory = |grown: f64| json!({"v": {"avg": 87, "max": 91}, "procs": [{"name": "Quill", "v": 5120, "grew": grown}]});
    let quill = "Quill, 5.0 GB, grew by 2.0 GB";
    assert_eq!(says("memory", memory(2048.)), texts("87% pressure", quill));
    let same = texts("87% pressure", "Quill, 5.0 GB");
    assert_eq!(says("memory", memory(99.)), same);
    assert_eq!(says("memory", memory(-500.)), same);
}

/// macOS reports heat by its own rules, also where the CPU isn't that hot.
#[test]
fn heat_says_who_reported_it() {
    let by = json!([{"name": "compiler", "v": 500}]);
    let hot = json!({"v": {"avg": 91, "max": 96.4}, "procs": by});
    assert_eq!(says("heat", hot), texts("Up to 96 °C", "compiler"));
    let warm = json!({"v": {"avg": 71, "max": 74}, "macos": true, "procs": by});
    assert_eq!(says("heat", warm), texts("Reported by macOS", "compiler"));
    let unknown = json!({"macos": true});
    let nobody = texts("Reported by macOS", "Not recorded");
    assert_eq!(says("heat", unknown), nobody);
}

/// A small program must not get the blame for what Metron can't read.
#[test]
fn nobody_is_blamed_without_proof() {
    let unreadable = "Mostly processes Metron can't read";
    let load = |known: f64, all: Value| {
        json!({"v": {"avg": 80, "max": 90}, "known": known, "all": all,
            "procs": [{"name": "Quill", "v": known}]})
    };
    assert_eq!(says("cpu", load(3000., 7200.into())).1, unreadable);
    assert_eq!(says("cpu", load(3600., 7200.into())).1, "Quill, 600%");
    // Older records don't say how many cores there were: at least six. Ten
    // minutes at 80% are then 2880 s.
    assert_eq!(says("cpu", load(1400., Value::Null)).1, unreadable);
    assert_eq!(says("cpu", load(1500., Value::Null)).1, "Quill, 250%");
}

#[test]
fn a_line_shows_the_figure_it_is_about() {
    assert_eq!(figure(StretchKind::Gpu), Figure::Gpu);
    assert_eq!(figure(StretchKind::Heat), Figure::Heat);
    assert_eq!(figure(StretchKind::Memory), Figure::Memory);
    assert_eq!(count(1), "1 long stretch");
    assert_eq!(count(12), "12 long stretches, newest first");
}
