//! When it opens and closes, whom it is about, and what it reads.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use gpui_kit::base::Root;
use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use metron_view::Layout;

use super::{click, left, main_window, next_second, open, selected};
use crate::model::Model;
use crate::reads::Reads;
use crate::window::Main;
use crate::window::menu::Inspect;
use crate::{demo, menus};

fn is_open(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("inspector-edge").is_some()
}

fn about(model: &Entity<Model>, cx: &VisualTestContext) -> Option<(i32, bool)> {
    model.read_with(cx, |m, _| m.inspected().map(|i| (i.row.pid, i.is_exited)))
}

/// So high that everything in it can be seen and clicked.
fn high(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1280.), px(1700.)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn it_comes_and_goes_with_the_selection(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    assert!(!is_open(cx));
    click("name 3311", cx);
    assert!(is_open(cx) && cx.debug_bounds("inspector panel").is_some());
    assert_eq!(about(&model, cx), Some((3311, false)));
    click("name 940", cx);
    assert_eq!(about(&model, cx), Some((940, false)));
    // Its row goes, the selection with it, and so does the inspector.
    click("name 3311", cx);
    click("arrow 3305", cx);
    assert!(!is_open(cx) && about(&model, cx).is_none());
}

#[gpui_kit::test]
fn closed_it_stays_closed_until_the_user_opens_it(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("name 3311", cx);
    click("inspector", cx);
    assert!(!is_open(cx));
    click("name 940", cx);
    assert!(!is_open(cx), "the user closed it");
    cx.simulate_keystrokes("cmd-i");
    assert!(is_open(cx));
    assert_eq!(about(&model, cx), Some((940, false)));
    cx.simulate_keystrokes("cmd-i");
    click("name 3311", cx);
    assert!(!is_open(cx));
    // A double-click asks for it, and so does the menu of a row.
    let row = cx.debug_bounds("name 940").expect("the row").center();
    for click_count in [1, 2] {
        cx.simulate_event(gpui_kit::MouseDownEvent {
            position: row,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui_kit::MouseUpEvent {
            position: row,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
    assert!(is_open(cx));
    assert_eq!(about(&model, cx), Some((940, false)));
    cx.simulate_keystrokes("cmd-i");
    cx.dispatch_action(Inspect(3305));
    cx.run_until_parked();
    assert!(is_open(cx));
    assert_eq!(about(&model, cx), Some((3305, false)));
}

#[gpui_kit::test]
fn opened_without_a_selection_it_stays(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    cx.dispatch_action(menus::ToggleInspector);
    assert!(is_open(cx) && about(&model, cx).is_none());
    model.update(cx, |m, cx| {
        m.change(|s| (s.layout, s.shows_graph) = (Layout::Apps, false));
        cx.notify();
    });
    cx.run_until_parked();
    click("name 940", cx);
    cx.simulate_click(point(px(300.), px(740.)), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected(&model, cx), None);
    assert!(is_open(cx), "the user opened it, not the selection");
}

#[gpui_kit::test]
fn a_click_on_a_parent_selects_it(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    high(cx);
    click("name 3311", cx);
    click("link 3305", cx);
    assert_eq!(selected(&model, cx), Some(3305));
    assert_eq!(about(&model, cx), Some((3305, false)));
    click("pin process", cx);
    let pinned = |m: &Model, _: &gpui_kit::App| m.settings().pinned.contains("build");
    assert!(model.read_with(cx, pinned));
}

/// The next second, with something changed in it.
fn then(
    model: &Entity<Model>,
    second: i64,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Vec<metron_sampler::ProcessRow>),
) {
    let mut tick = demo::tick(demo::LAST + second);
    change(&mut tick.snapshot.processes);
    model.update(cx, |m, cx| {
        m.apply(tick, true);
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_ended_process_keeps_its_last_figures_until_its_row_goes(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("name 3311", cx);
    let cpu = |cx: &VisualTestContext| {
        model.read_with(cx, |m, _| m.inspected().and_then(|i| i.row.cpu_pct))
    };
    let last = cpu(cx);
    assert!(cx.debug_bounds("exited").is_none());
    then(&model, 1, cx, |rows| rows.retain(|r| r.pid != 3311));
    assert_eq!(about(&model, cx), Some((3311, true)));
    assert!(cx.debug_bounds("exited").is_some());
    assert_eq!(cpu(cx), last);
    for second in 2..8 {
        then(&model, second, cx, |rows| rows.retain(|r| r.pid != 3311));
    }
    assert_eq!(about(&model, cx), None);
    assert!(!is_open(cx));
}

#[gpui_kit::test]
fn a_new_process_does_not_take_the_place_of_one_with_its_pid(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("name 3311", cx);
    let start = |cx: &VisualTestContext| {
        model.read_with(cx, |m, _| m.inspected().and_then(|i| i.row.start_time_ms))
    };
    let first = start(cx);
    let reborn = |rows: &mut Vec<metron_sampler::ProcessRow>| {
        for row in rows.iter_mut().filter(|r| r.pid == 3311) {
            row.start_time_ms = row.start_time_ms.map(|ms| ms + 200_000);
        }
    };
    then(&model, 1, cx, reborn);
    assert_eq!(about(&model, cx), Some((3311, true)));
    assert_eq!(start(cx), first);
}

static SIGNATURES: AtomicUsize = AtomicUsize::new(0);
static PROBLEMS: AtomicUsize = AtomicUsize::new(0);
static FILES: AtomicUsize = AtomicUsize::new(0);
static ARGUMENTS: AtomicUsize = AtomicUsize::new(0);

const COUNTED: Reads = Reads {
    signature: |path| {
        SIGNATURES.fetch_add(1, Relaxed);
        (demo::READS.signature)(path)
    },
    problem: |path| {
        PROBLEMS.fetch_add(1, Relaxed);
        (demo::READS.problem)(path)
    },
    files: |pid, start| {
        FILES.fetch_add(1, Relaxed);
        (demo::READS.files)(pid, start)
    },
    arguments: |pid, start| {
        ARGUMENTS.fetch_add(1, Relaxed);
        (demo::READS.arguments)(pid, start)
    },
    computer: demo::READS.computer,
};

fn reads() -> [usize; 4] {
    [&SIGNATURES, &PROBLEMS, &FILES, &ARGUMENTS].map(|count| count.load(Relaxed))
}

/// Paths and arguments are private, and checking every file takes time.
/// Only this test may use the counters.
#[gpui_kit::test]
fn what_is_private_is_read_on_a_click_and_forgotten(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    model.update(cx, |m, _| m.reads = COUNTED);
    high(cx);
    click("name 3305", cx);
    next_second(&model, 1, cx);
    assert_eq!(reads(), [1, 0, 0, 0], "only who signed it");
    click("Check All Files", cx);
    click("Show command line", cx);
    click("Show open files", cx);
    next_second(&model, 2, cx);
    assert_eq!(reads(), [1, 1, 1, 1], "once each, not every second");
    assert!(cx.debug_bounds("file 5").is_some());

    click("Copy command line", cx);
    let copied = |cx: &mut VisualTestContext| {
        let item = cx.read_from_clipboard();
        item.and_then(|c| c.text()).unwrap_or_default()
    };
    assert!(copied(cx).starts_with("build --jobs=12 --message 'a made-up command'"));
    click("Refresh", cx);
    assert_eq!(reads(), [1, 1, 2, 1]);
    // Only what the search leaves is copied.
    let list = cx.debug_bounds("file 0").expect("the first file");
    let search = point(list.left() + px(60.), list.top() - px(16.));
    cx.simulate_click(search, Modifiers::none());
    cx.simulate_input("alex cache");
    cx.run_until_parked();
    assert!(cx.debug_bounds("file 1").is_some() && cx.debug_bounds("file 2").is_none());
    click("Copy open files", cx);
    let paths = copied(cx);
    assert_eq!(paths.lines().count(), 2);
    assert!(paths.lines().all(|path| path.contains("Caches")), "{paths}");

    // Another one, and back: nothing of it was kept.
    click("name 3010", cx);
    click("name 3305", cx);
    assert!(cx.debug_bounds("file 0").is_none());
    assert!(cx.debug_bounds("Show command line").is_some());
    assert!(cx.debug_bounds("Copy command line").is_none());
    assert_eq!(reads(), [3, 1, 2, 1]);
    click("Show open files", cx);
    assert!(
        cx.debug_bounds("file 5").is_some(),
        "the search is gone too"
    );
    click("Hide open files", cx);
    assert!(cx.debug_bounds("file 0").is_none());
}

#[gpui_kit::test]
fn others_have_nothing_private_to_show(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    high(cx);
    let shows = |cx: &mut VisualTestContext| cx.debug_bounds("Show open files").is_some();
    click("name 3010", cx);
    assert!(shows(cx));
    // Another user's.
    click("name 160", cx);
    assert!(!shows(cx) && is_open(cx));
    // An app.
    click("apps", cx);
    let app = |m: &Model, _: &gpui_kit::App| m.lines.iter().map(|l| l.pid).find(|p| *p < 0);
    let app = model.read_with(cx, app).expect("an app");
    cx.dispatch_action(Inspect(app));
    cx.run_until_parked();
    assert_eq!(about(&model, cx), Some((app, false)));
    assert!(!shows(cx));
}

#[gpui_kit::test]
fn gpu_and_network_are_read_for_it(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    model.update(cx, |m, _| {
        m.change(|s| s.show_columns(metron_view::Preset::Cpu));
    });
    let request =
        |cx: &VisualTestContext| model.read_with(cx, |m, _| (m.request().gpu, m.request().network));
    assert_eq!(request(cx), (false, false));
    click("name 3311", cx);
    assert_eq!(request(cx), (true, true));
    click("inspector", cx);
    assert_eq!(request(cx), (false, false));
}

#[gpui_kit::test]
fn its_edge_makes_it_wider_and_closes_it(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("name 3311", cx);
    let width = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.settings().inspector_width);
    let mut drag = |to: f32| {
        let from = cx
            .debug_bounds("inspector-edge")
            .expect("the edge")
            .center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        let to = point(px(to), from.y);
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        (width(cx), is_open(cx))
    };
    assert_eq!(drag(1280. - 400.), (400., true));
    assert_eq!(drag(100.), (480., true));
    assert_eq!(drag(1280. - 200.), (260., true));
    assert_eq!(drag(1275.), (260., false));
    // The list has all the room again.
    assert!(main_window(cx).read_with(cx, |main, _| main.drag.is_none()));
    let wide = left("Energy", cx);
    cx.simulate_keystrokes("cmd-i");
    cx.run_until_parked();
    assert!(left("Energy", cx) < wide);
}

/// As in the real window: the selection belongs to the kit's root view.
#[gpui_kit::test]
fn its_texts_can_be_selected_and_copied(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        crate::look::apply(cx);
    });
    let model = cx.new(|_| demo::filled());
    let shown = model.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let main = cx.new(|cx| Main::new(shown, window, cx));
        Root::new(main, window, cx)
    });
    high(cx);
    click("name 940", cx);
    let panel = cx.debug_bounds("inspector panel").expect("the inspector");
    // Across the path below name, PID and start.
    let from = panel.origin + point(px(17.), px(96.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let to = from + point(px(290.), px(0.));
    for x in [100., 290.] {
        let at = from + point(px(x), px(0.));
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let path = model.read_with(cx, |m, _| m.inspected().and_then(|i| i.row.path.clone()));
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(copied(cx), path);
    // The same from the menu, also after new figures.
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("another".into()));
    next_second(&model, 1, cx);
    cx.dispatch_action(gpui_kit::component::input::Copy);
    assert_eq!(copied(cx), path);
}
