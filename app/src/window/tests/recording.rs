//! From the button to the files, with made-up samples and no Finder.

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use metron_model::EventKind;

use super::{click, main_window, open};
use crate::model::Model;
use crate::sampling::{Sampling, Shelf, Viewer};
use crate::testing::Folder;

/// The window, with samples coming in.
fn sampling(
    shelf: Shelf,
    cx: &mut TestAppContext,
) -> (Entity<Model>, Entity<Sampling>, &mut VisualTestContext) {
    let (model, cx) = open(cx);
    let of = model.clone();
    let sampling = cx.new(|cx| Sampling::new(of, true, shelf, cx));
    let main = main_window(cx);
    main.update(cx, |main, _| main.sampling = Some(sampling.clone()));
    cx.run_until_parked();
    (model, sampling, cx)
}

fn pass(seconds: u64, cx: &mut VisualTestContext) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn rows(model: &Entity<Model>, cx: &VisualTestContext) -> Option<usize> {
    model.read_with(cx, |m, _| m.recording.as_ref().map(|r| r.summary.rows))
}

fn files(folder: &Path) -> Vec<String> {
    let found = fs::read_dir(folder).expect("the folder");
    let mut names: Vec<_> = found
        .map(|f| f.expect("a file").file_name().display().to_string())
        .collect();
    names.sort();
    names
}

fn last_event(model: &Entity<Model>, cx: &VisualTestContext) -> (String, String) {
    model.read_with(cx, |m, _| {
        let mut all = m.events.entries().iter().rev().map(|e| &e.event);
        let last = all.find(|e| e.kind == EventKind::Recording).expect("one");
        (last.name.clone(), last.detail.clone())
    })
}

static SHOWN: Mutex<Vec<String>> = Mutex::new(vec![]);

#[gpui_kit::test]
fn a_click_starts_it_and_another_shows_the_files(cx: &mut TestAppContext) {
    let folder = Folder::new("click");
    let shelf = Shelf {
        folder: folder.path().join("Metron"),
        reveal: |files| SHOWN.lock().unwrap().extend_from_slice(files),
    };
    let (model, _, cx) = sampling(shelf, cx);
    assert!(cx.debug_bounds("stop").is_none());
    click("record", cx);
    assert!(cx.debug_bounds("stop").is_some() && cx.debug_bounds("record").is_none());
    assert_eq!(last_event(&model, cx).0, "Recording started");
    pass(3, cx);
    let count = rows(&model, cx).expect("it runs");
    assert!(count >= 3, "{count}");
    let is_running = |m: &Model, _: &gpui_kit::App| m.recordings[0].end_ms.is_none();
    assert!(model.read_with(cx, is_running));

    click("stop", cx);
    assert_eq!(rows(&model, cx), None);
    assert!(!model.read_with(cx, is_running));
    let (name, detail) = last_event(&model, cx);
    assert_eq!(name, "Recording saved");
    assert!(detail.starts_with(&format!("{count} rows")), "{detail}");
    let names = files(&folder.path().join("Metron"));
    assert_eq!(names.len(), 2);
    let shown = SHOWN.lock().unwrap().clone();
    let shown = shown.iter().map(|f| f.rsplit('/').next().unwrap());
    assert!(shown.eq(["", "-procs"].map(|end| {
        let stamp = names[1].trim_end_matches(".csv");
        let stamp = stamp.trim_end_matches("-procs");
        format!("{stamp}{end}.csv")
    })));
    pass(2, cx);
    assert_eq!(rows(&model, cx), None, "nothing goes on");
}

#[gpui_kit::test]
fn a_hidden_window_records_every_second(cx: &mut TestAppContext) {
    let folder = Folder::new("hidden");
    let shelf = Shelf {
        folder: folder.path().to_owned(),
        reveal: |_| (),
    };
    let (model, sampling, cx) = sampling(shelf, cx);
    let taken = |cx: &VisualTestContext| {
        model.read_with(cx, |m, _| m.snapshot.as_ref().map(|s| s.taken_at_ms))
    };
    let samples = |cx: &mut VisualTestContext, seconds| {
        let before = taken(cx).expect("a snapshot");
        pass(seconds, cx);
        (taken(cx).expect("a snapshot") - before) / 1000
    };
    pass(1, cx);
    assert_eq!(samples(cx, 6), 6);
    sampling.update(cx, |s, cx| s.seen(Viewer::Main, false, cx));
    pass(3, cx);
    assert_eq!(samples(cx, 6), 2, "every three seconds");
    sampling.update(cx, |s, cx| s.toggle_recording(cx));
    pass(1, cx);
    assert_eq!(samples(cx, 6), 6);
    assert!(rows(&model, cx) >= Some(6));
    sampling.update(cx, |s, cx| s.toggle_recording(cx));
    pass(3, cx);
    assert_eq!(samples(cx, 6), 2, "slowly again");
}

#[gpui_kit::test]
fn without_a_place_to_write_it_does_not_start(cx: &mut TestAppContext) {
    let folder = Folder::new("refused");
    let file = folder.path().join("file");
    fs::write(&file, "").unwrap();
    let shelf = Shelf {
        folder: file,
        reveal: |_| panic!("there is nothing to show"),
    };
    let (model, _, cx) = sampling(shelf, cx);
    click("record", cx);
    assert!(cx.debug_bounds("record").is_some());
    assert!(model.read_with(cx, |m, _| m.recording_error.is_some()));
    assert_eq!(last_event(&model, cx).0, "Recording failed");
    let before = model.read_with(cx, |m, _| m.snapshot.as_ref().map(|s| s.taken_at_ms));
    pass(2, cx);
    let after = model.read_with(cx, |m, _| m.snapshot.as_ref().map(|s| s.taken_at_ms));
    assert_ne!(before, after, "the samples go on");
}
