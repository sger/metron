//! Clicks and keys, simulated in a window that only exists in memory.

mod actions;
mod events;
mod insights;
mod inspector;
mod menu_bar;
mod recording;
mod settings;
mod spoken;
mod welcome;
mod windows;

use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use metron_view::{Column, Layout, Preset, Scope, TileKind};

use super::Main;
use super::menu::{CopyText, ShowPreset, ToggleColumn, TogglePin};
use crate::model::Model;
use crate::{demo, look, menus};

fn open(cx: &mut TestAppContext) -> (Entity<Model>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        menus::init(cx);
        look::apply(cx);
    });
    let model = cx.new(|_| demo::filled());
    let shown = model.clone();
    let (_, cx) = cx.add_window_view(|window, cx| Main::new(shown, window, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked();
    (model, cx)
}

fn click(what: &'static str, cx: &mut VisualTestContext) {
    let place = cx.debug_bounds(what);
    let place = place.unwrap_or_else(|| panic!("no {what} on screen"));
    cx.simulate_click(place.center(), Modifiers::none());
    cx.run_until_parked();
}

fn first_name(model: &Entity<Model>, cx: &VisualTestContext) -> String {
    model.read_with(cx, |m, _| m.arrangement.title(m.lines[0].pid).name)
}

#[gpui_kit::test]
fn the_title_bar_chooses_what_the_list_shows(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("Active", cx);
    click("apps", cx);
    model.read_with(cx, |m, _| {
        assert_eq!(m.settings().scope, Scope::Active);
        assert_eq!(m.settings().layout, Layout::Apps);
    });
    click("All", cx);
    click("flat", cx);
    model.read_with(cx, |m, _| {
        assert_eq!(m.settings().scope, Scope::All);
        assert_eq!(m.settings().layout, Layout::Flat);
        assert!(m.lines.iter().all(|l| l.depth == 0));
    });
    // Those of later steps do nothing yet.
    let before = model.read_with(cx, |m, _| m.settings().clone());
    click("timeline", cx);
    assert_eq!(model.read_with(cx, |m, _| m.settings().clone()), before);
}

#[gpui_kit::test]
fn a_click_on_a_name_sorts_and_another_turns_it_around(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    model.update(cx, |m, _| {
        m.change(|s| {
            s.layout = Layout::Flat;
            s.pinned.clear();
        });
    });
    click("Footprint", cx);
    assert_eq!(first_name(&model, cx), "compiler");
    click("Name", cx);
    assert_eq!(first_name(&model, cx), "build");
    click("Name", cx);
    assert_eq!(first_name(&model, cx), "WindowServer");
    click("History", cx);
    let sort = model.read_with(cx, |m, _| m.settings().sort);
    assert_eq!(sort, Column::Name, "a line has nothing to sort by");
}

#[gpui_kit::test]
fn an_arrow_closes_a_row(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let count = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.lines.len());
    let before = count(cx);
    click("arrow 3305", cx);
    assert_eq!(
        count(cx),
        before - 4,
        "compiler, linker, packager, leftover"
    );
    click("arrow 3305", cx);
    assert_eq!(count(cx), before);
}

#[gpui_kit::test]
fn typing_searches_and_only_the_list_takes_space(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    model.update(cx, |m, _| m.change(|s| s.pinned.clear()));
    cx.dispatch_action(menus::Find);
    cx.simulate_input("cpu:>50 ");
    cx.run_until_parked();
    model.read_with(cx, |m, _| {
        assert!(m.arrangement.is_filtered() && !m.holds_order());
        let rows = &m.snapshot.as_ref().expect("a snapshot").processes;
        let found = rows
            .iter()
            .filter(|p| p.cpu_pct.is_some_and(|c| c > 50.))
            .count();
        assert_eq!(m.arrangement.matched_count(), found);
        assert!(found > 1 && found < rows.len());
    });
    click("name 3311", cx);
    cx.simulate_keystrokes("space");
    model.read_with(cx, |m, _| assert!(m.holds_order()));
    cx.simulate_keystrokes("space");
    model.read_with(cx, |m, _| assert!(!m.holds_order()));
}

#[gpui_kit::test]
fn the_selection_stays_with_its_process(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("name 3311", cx);
    let selected = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let main = window.root::<Main>().flatten().expect("the window");
            let table = main.read(cx).table.read(cx);
            let row = table.selected_row();
            let line = row.and_then(|row| model.read(cx).lines.get(row));
            (line.map(|l| l.pid), model.read(cx).selected())
        })
    };
    assert_eq!(selected(cx), (Some(3311), Some(3311)));
    click("Name", cx);
    assert_eq!(selected(cx), (Some(3311), Some(3311)));
    click("arrow 3305", cx);
    assert_eq!(selected(cx), (None, None), "its row is gone");
}

#[gpui_kit::test]
fn menus_and_keys_change_the_view(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    cx.dispatch_action(menus::ToggleShades);
    cx.dispatch_action(menus::ToggleHighlights);
    cx.dispatch_action(menus::ToggleHold);
    cx.simulate_keystrokes("alt-cmd-g");
    model.read_with(cx, |m, _| {
        let s = m.settings();
        assert!(!s.shades_cells && !s.highlights_changes && !s.shows_graph);
        assert!(m.holds_order());
    });
    cx.dispatch_action(ShowPreset(Preset::Cpu));
    cx.dispatch_action(ToggleColumn(Column::Nice));
    model.read_with(cx, |m, _| {
        assert_eq!(m.columns().len(), Preset::Cpu.columns().len() - 1);
        assert!(!m.request().network, "nothing shows it any more");
    });
    assert!(cx.debug_bounds("Wakeups").is_some() && cx.debug_bounds("Gpu").is_none());
}

#[gpui_kit::test]
fn the_graph_can_be_made_higher(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let height = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.settings().graph_height);
    let mut drag = |by: f32| {
        let from = cx.debug_bounds("graph-edge").expect("the edge").center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        let to = from + point(px(0.), px(by));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        height(cx)
    };
    assert_eq!(drag(40.), 230.);
    assert_eq!(drag(900.), 320.);
    assert_eq!(drag(-900.), 150.);
}

/// Presses the button at `from`, moves on in steps and lets go, with
/// something happening before that.
fn drag(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    by: f32,
    cx: &mut VisualTestContext,
    before_the_end: impl FnOnce(&mut VisualTestContext),
) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for part in [0.1, 0.5, 1.] {
        let to = from + point(px(by * part), px(0.));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }
    before_the_end(cx);
    let to = from + point(px(by), px(0.));
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn left(what: &'static str, cx: &mut VisualTestContext) -> f32 {
    f32::from(cx.debug_bounds(what).expect(what).left()).round()
}

fn next_second(model: &Entity<Model>, second: i64, cx: &mut VisualTestContext) {
    model.update(cx, |m, cx| {
        m.apply(demo::tick(demo::LAST + second), true);
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_column_moves_with_its_name(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let before = model.read_with(cx, |m, _| (m.columns(), m.settings().sort));
    let from = cx.debug_bounds("Energy").expect("the column").center();
    let to = cx.debug_bounds("Cpu").expect("the column").left() + px(5.);
    drag(from, f32::from(to - from.x), cx, |cx| {
        next_second(&model, 1, cx);
    });
    model.read_with(cx, |m, _| {
        let mut expected = before.0.clone();
        expected.retain(|c| *c != Column::Energy);
        expected.insert(1, Column::Energy);
        assert_eq!(m.columns(), expected);
        assert_eq!(m.settings().sort, before.1, "that was no click");
        assert_eq!(m.settings().columns.len(), Column::ALL.len());
    });
    assert!(left("Energy", cx) < left("Cpu", cx));
}

#[gpui_kit::test]
fn a_column_keeps_the_width_it_is_dragged_to(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let (cpu, history) = (left("Cpu", cx), left("History", cx));
    let edge = cx.debug_bounds("Cpu").expect("the column");
    let edge = point(px(history), edge.center().y);
    drag(edge, 60., cx, |cx| {
        assert_eq!(left("History", cx), history + 60.);
        next_second(&model, 1, cx);
        assert_eq!(left("History", cx), history + 60., "after new figures");
    });
    next_second(&model, 2, cx);
    let now = left("History", cx);
    assert!(
        (now - history - 60.).abs() <= 1.,
        "{now} instead of {history} + 60"
    );
    assert_eq!(left("Cpu", cx), cpu);
    model.read_with(cx, |m, _| {
        assert!(
            m.settings().widths.keys().eq([&Column::Cpu]),
            "only its own"
        );
    });
    // As small as it gets, and it stays that way.
    let edge = point(px(now), edge.y);
    let mut least = 0.;
    drag(edge, -900., cx, |cx| least = left("History", cx));
    assert!(least >= cpu + 42. && least < history, "{least}");
    assert_eq!(left("History", cx), least);
}

#[gpui_kit::test]
fn a_double_click_on_an_edge_fits_the_column(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let edge = cx.debug_bounds("Cpu").expect("the column");
    let edge = point(edge.left() - px(1.), edge.center().y);
    let event = gpui_kit::MouseDownEvent {
        position: edge,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    };
    cx.simulate_event(event);
    cx.run_until_parked();
    let width = model.read_with(cx, |m, _| m.settings().widths.get(&Column::Name).copied());
    let width = width.expect("the name has a width now");
    assert!(width > 120. && width < 240., "{width}");
}

fn selected(model: &Entity<Model>, cx: &mut VisualTestContext) -> Option<i32> {
    cx.update(|window, cx| {
        let main = window.root::<Main>().flatten().expect("the window");
        let row = main.read(cx).table.read(cx).selected_row()?;
        Some(model.read(cx).lines.get(row)?.pid)
    })
}

#[gpui_kit::test]
fn the_arrow_keys_move_open_and_close(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let is_open = |pid, cx: &VisualTestContext| {
        model.read_with(cx, |m, _| m.lines.iter().any(|l| l.pid == pid && l.is_open))
    };
    click("name 3311", cx);
    cx.simulate_keystrokes("left");
    assert_eq!(
        selected(&model, cx),
        Some(3305),
        "nothing to close: its parent"
    );
    cx.simulate_keystrokes("left");
    assert!(!is_open(3305, cx));
    cx.simulate_keystrokes("right");
    assert!(is_open(3305, cx));
    cx.simulate_keystrokes("right down");
    assert_eq!(selected(&model, cx), Some(3311));
    cx.simulate_keystrokes("escape");
    assert_eq!(selected(&model, cx), Some(3311));
    // It ends at the last row, and End only scrolls.
    cx.simulate_keystrokes("end");
    assert_eq!(selected(&model, cx), Some(3311));
    let last = model.read_with(cx, |m, _| m.lines.last().map(|l| l.pid));
    for _ in 0..30 {
        cx.simulate_keystrokes("down");
    }
    assert_eq!(selected(&model, cx), last);
}

#[gpui_kit::test]
fn option_opens_and_closes_everything_below(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let count = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.lines.len());
    let before = count(cx);
    let arrow = cx.debug_bounds("arrow 3010").expect("the arrow").center();
    let option = Modifiers {
        alt: true,
        ..Modifiers::none()
    };
    cx.simulate_click(arrow, option);
    click("arrow 3010", cx);
    let shell = |cx: &VisualTestContext| {
        let shell =
            |m: &Model, _: &gpui_kit::App| m.lines.iter().any(|l| l.pid == 3200 && l.is_open);
        model.read_with(cx, shell)
    };
    assert!(!shell(cx) && count(cx) < before);
    click("name 3010", cx);
    cx.simulate_keystrokes("alt-right");
    assert!(shell(cx));
    assert_eq!(count(cx), before);
}

#[gpui_kit::test]
fn a_click_below_the_rows_selects_nothing(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    model.update(cx, |m, cx| {
        m.change(|s| (s.layout, s.shows_graph) = (Layout::Apps, false));
        cx.notify();
    });
    cx.run_until_parked();
    click("name 940", cx);
    assert_eq!(selected(&model, cx), Some(940));
    cx.simulate_click(point(px(300.), px(740.)), Modifiers::none());
    assert_eq!(selected(&model, cx), None);
}

#[gpui_kit::test]
fn the_row_menu_pins_and_copies(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    cx.dispatch_action(TogglePin("syncd".into()));
    assert_eq!(first_name(&model, cx), "Orbit Helper (Renderer)");
    let is_pinned = model.read_with(cx, |m, _| m.arrangement.pinned().contains(&940));
    assert!(is_pinned);
    cx.dispatch_action(CopyText("940".into()));
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("940"));
}

fn main_window(cx: &mut VisualTestContext) -> Entity<Main> {
    cx.update(|window, _| window.root::<Main>().flatten().expect("the window"))
}

/// Moves the pointer without a button.
fn hover(x: f32, y: f32, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_bubble_follows_the_pointer_and_not_the_graph(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let main = main_window(cx);
    let drawn = |cx: &VisualTestContext| {
        main.read_with(cx, |main, cx| {
            let (graph, tiles) = (main.graph.read(cx), main.tiles.read(cx));
            [graph.drawn, tiles.drawn, main.rows.read(cx).drawn]
        })
    };
    let bubble = |cx: &mut VisualTestContext| cx.debug_bounds("bubble");
    assert!(bubble(cx).is_none());
    let before = drawn(cx);
    hover(100., 150., cx);
    let first = bubble(cx).expect("a bubble").left();
    hover(150., 150., cx);
    let second = bubble(cx).expect("a bubble").left();
    assert!((f32::from(second - first) - 50.).abs() <= 2.);
    assert_eq!(drawn(cx), before, "nothing else is");
    // The graph moves on, the bubble stays at the pointer.
    next_second(&model, 1, cx);
    let after = bubble(cx).expect("still there").left();
    assert!(f32::from(after - second).abs() <= 2.);
    assert_eq!(drawn(cx), before.map(|count| count + 1));
    hover(150., 500., cx);
    assert!(bubble(cx).is_none(), "the pointer is over the list");
}

#[gpui_kit::test]
fn a_tile_opens_and_closes_its_details(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let title = |cx: &VisualTestContext| {
        model.read_with(cx, |m, _| {
            let s = m.snapshot.as_ref().expect("a snapshot");
            m.open_tile.map(|tile| tile.title(s))
        })
    };
    let is_open = |cx: &mut VisualTestContext| cx.debug_bounds("details").is_some();
    model.update(cx, |m, _| {
        m.change(|s| s.show_columns(Preset::Cpu));
    });
    let reads_gpu = |cx: &VisualTestContext| model.read_with(cx, |m, _| m.request().gpu);
    assert!(!reads_gpu(cx));
    click("tile GPU", cx);
    assert_eq!(title(cx).as_deref(), Some("GPU"));
    assert!(is_open(cx) && reads_gpu(cx));
    click("tile GPU", cx);
    assert!(title(cx).is_none() && !is_open(cx) && !reads_gpu(cx));
    // From one straight to the next.
    click("tile GPU", cx);
    click("tile Memory", cx);
    assert_eq!(title(cx).as_deref(), Some("Memory"));
    assert!(is_open(cx) && !reads_gpu(cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!is_open(cx));
    // Menus still reach the window after that.
    cx.dispatch_action(menus::ToggleShades);
    assert!(!model.read_with(cx, |m, _| m.settings().shades_cells));
    click("tile Memory", cx);
    cx.simulate_click(point(px(150.), px(150.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!is_open(cx), "a click elsewhere");
}

#[gpui_kit::test]
fn a_process_behind_a_tile_is_selected_in_the_list(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    click("arrow 3010", cx);
    let is_listed =
        |cx: &VisualTestContext| model.read_with(cx, |m, _| m.lines.iter().any(|l| l.pid == 3311));
    assert!(!is_listed(cx));
    click("tile Memory", cx);
    click("behind 3311", cx);
    assert!(is_listed(cx), "what it was in is open");
    assert_eq!(selected(&model, cx), Some(3311));
    // What the search leaves out can't be selected.
    cx.simulate_keystrokes("escape");
    model.update(cx, |m, cx| {
        m.search("syncd".into());
        cx.notify();
    });
    cx.run_until_parked();
    let before = selected(&model, cx);
    click("busy", cx);
    assert_eq!(selected(&model, cx), before);
    assert!(!is_listed(cx));
    model.update(cx, |m, cx| {
        m.search(String::new());
        cx.notify();
    });
    click("name 940", cx);
    click("busy", cx);
    assert_eq!(selected(&model, cx), Some(3311));
}

#[gpui_kit::test]
fn a_hidden_tile_leaves_its_room_to_the_graph(cx: &mut TestAppContext) {
    let (model, cx) = open(cx);
    let start = left("tile GPU", cx);
    click("tile Network", cx);
    cx.dispatch_action(menus::ToggleTile(TileKind::Network));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tile Network").is_none());
    assert!(
        cx.debug_bounds("details").is_none(),
        "they go with their tile"
    );
    assert_eq!(left("tile GPU", cx), start, "Disk still needs that room");
    cx.dispatch_action(menus::ToggleTile(TileKind::Disk));
    cx.run_until_parked();
    assert!(left("tile GPU", cx) > start + 100.);
    model.read_with(cx, |m, _| {
        let hidden = &m.settings().hidden_tiles;
        assert!(hidden.iter().eq([&TileKind::Network, &TileKind::Disk]));
    });
}
