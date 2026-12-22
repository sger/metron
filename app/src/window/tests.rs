//! Clicks and keys, simulated in a window that only exists in memory.

use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use metron_view::{Column, Layout, Preset, Scope};

use super::Main;
use super::list::{ShowPreset, ToggleColumn};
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
            (line.map(|l| l.pid), table.delegate().selected)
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
