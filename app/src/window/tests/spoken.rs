//! What screen readers get: names for everything that can be clicked, and
//! every figure with what it is about.

use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use metron_view::Column;
use serde_json::Value;

use super::{click, open};
use crate::demo;
use crate::model::Model;

/// Something that is read out.
#[derive(Debug)]
pub struct Node {
    pub role: String,
    pub label: String,
    pub value: String,
    pub toggled: Option<String>,
    pub can_click: bool,
}

impl Node {
    fn text(&self) -> String {
        let parts = [self.label.as_str(), self.value.as_str()];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(": ")
    }
}

pub fn nodes(cx: &mut VisualTestContext) -> Vec<Node> {
    let json = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree: Value = serde_json::from_str(&json.expect("a tree")).expect("JSON");
    if let Ok(file) = std::env::var("METRON_SPOKEN") {
        std::fs::write(file, tree.to_string()).expect("a file");
    }
    let text = |aria: &Value, name: &str| aria[name].as_str().unwrap_or_default().to_owned();
    let nodes = tree["nodes"].as_object().expect("nodes").values();
    nodes
        .map(|node| {
            let aria = &node["aria"];
            let actions = aria["on_action"].as_array();
            Node {
                role: text(aria, "role"),
                label: text(aria, "label"),
                value: text(aria, "value"),
                toggled: aria.get("toggled").map(Value::to_string),
                can_click: actions.is_some_and(|a| a.iter().any(|a| a == "Click")),
            }
        })
        .collect()
}

/// A window with a screen reader connected.
fn heard(cx: &mut TestAppContext) -> (Entity<Model>, &mut VisualTestContext) {
    let (model, cx) = open(cx);
    cx.simulate_accessibility_activation();
    redraw(cx);
    (model, cx)
}

pub fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[track_caller]
fn says(nodes: &[Node], role: &str, text: &str) {
    let found = nodes.iter().any(|n| n.role == role && n.text() == text);
    let all: Vec<_> = nodes.iter().filter(|n| n.role == role).collect();
    assert!(found, "no {role} “{text}” in {all:#?}");
}

/// Every state in which there is something else to click.
#[gpui_kit::test]
fn everything_that_can_be_clicked_has_a_name(cx: &mut TestAppContext) {
    let (model, cx) = heard(cx);
    let check = |state: &str, cx: &mut VisualTestContext| {
        redraw(cx);
        for node in nodes(cx) {
            let is_silent = node.label.is_empty();
            assert!(!node.can_click || !is_silent, "{state}: {node:?}");
            // Icons and ids aren't names.
            for word in ["unlocked", "locked", "pin-outline", "no-power"] {
                assert_ne!(node.label, word, "{state}");
                assert_ne!(node.value, word, "{state}");
            }
        }
    };
    // Wide enough for all tiles beside the inspector.
    cx.simulate_resize(size(px(1700.), px(800.)));
    check("nothing selected", cx);
    click("name 3311", cx);
    check("a process", cx);
    // Reads its processes only now.
    click("tile Network", cx);
    check("tile Network", cx);
    cx.simulate_keystrokes("escape");
    for tile in [
        "tile Super",
        "tile GPU",
        "tile Memory",
        "tile Disk",
        "tile Power",
    ] {
        click(tile, cx);
        check(tile, cx);
        let is_process = |n: &Node| n.role == "Button" && n.label.starts_with("Orbit");
        let has_figure = |n: &Node| is_process(n) && !n.value.is_empty();
        assert!(nodes(cx).iter().any(has_figure), "{tile}");
        cx.simulate_keystrokes("escape");
    }
    model.update(cx, |m, cx| {
        m.change(|s| s.shows_events = true);
        m.events.append(demo::events());
        m.recording = Some(demo::recording());
        cx.notify();
    });
    check("events and a recording", cx);
    click("apps", cx);
    check("apps", cx);
}

#[gpui_kit::test]
fn the_title_bar_says_what_is_on(cx: &mut TestAppContext) {
    let (_, cx) = heard(cx);
    let state = |cx: &mut VisualTestContext, name: &str| {
        redraw(cx);
        let nodes = nodes(cx);
        let mut found = nodes.into_iter().filter(|n| n.label == name);
        let node = found.next().unwrap_or_else(|| panic!("no {name}"));
        (node.role, node.toggled)
    };
    let on = |cx: &mut VisualTestContext, name| state(cx, name).1.unwrap().contains("rue");
    assert!(on(cx, "All") && !on(cx, "Active"));
    click("Active", cx);
    assert!(!on(cx, "All") && on(cx, "Active"));
    assert!(on(cx, "Tree") && !on(cx, "Hold Order") && on(cx, "Graph"));
    assert_eq!(state(cx, "Tree").0, "RadioButton");
    assert_eq!(state(cx, "Record"), ("Button".into(), None));
    assert_eq!(state(cx, "Search").0, "TextInput");
}

#[gpui_kit::test]
fn figures_come_with_their_names(cx: &mut TestAppContext) {
    let (model, cx) = heard(cx);
    model.update(cx, |m, cx| {
        m.change(|s| s.shows_events = true);
        m.events.append(demo::events());
        cx.notify();
    });
    click("name 3311", cx);
    redraw(cx);
    let nodes = nodes(cx);
    let cells: Vec<_> = nodes.iter().filter(|n| n.role == "Cell").collect();
    assert!(cells.iter().any(|n| n.label.starts_with("CPU % ")));
    assert!(cells.iter().any(|n| n.label.starts_with("CPU, 60 s Peak ")));
    assert!(cells.iter().any(|n| n.label == "Memory unknown"));
    says(&nodes, "Button", "Close Orbit");
    says(&nodes, "Label", "CPU, 34%");
    says(&nodes, "Label", "PID 3311");
    says(&nodes, "Heading", "Details");
    // One that has ended can't be selected any more.
    let of = |name: &str| {
        let find = |n: &&Node| n.text().contains(name);
        nodes.iter().find(find).expect(name).role.clone()
    };
    assert_eq!(of("compiler, started, alex · parent build"), "Button");
    assert_eq!(of("packager, ended, ran 5 m 58 s"), "Label");
}

/// GPUI forgets what a view says that isn't drawn again.
#[gpui_kit::test]
fn nothing_is_lost_when_only_a_part_is_drawn(cx: &mut TestAppContext) {
    let (model, cx) = heard(cx);
    let before = nodes(cx).len();
    let main = cx.update(|window, _| window.root::<super::Main>().flatten().expect("the window"));
    let moment = main.read_with(cx, |m, _| m.moment.clone());
    moment.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(nodes(cx).len(), before);
    // The names follow the model, too.
    model.update(cx, |m, cx| {
        m.change(|s| s.sort = Column::Name);
        cx.notify();
    });
    cx.run_until_parked();
    let nodes = nodes(cx);
    let sorted = nodes.iter().find(|n| n.value.contains("sorted"));
    let sorted = sorted.map(|n| (n.role.as_str(), n.label.as_str()));
    assert_eq!(sorted, Some(("Button", "Name")));
}

/// What is only read on a click has names as well.
#[gpui_kit::test]
fn open_files_and_the_command_line_are_read_out(cx: &mut TestAppContext) {
    let (_, cx) = heard(cx);
    // High enough to have all of the inspector on screen.
    cx.simulate_resize(size(px(1280.), px(1800.)));
    cx.run_until_parked();
    click("name 3311", cx);
    click("Show command line", cx);
    click("Show open files", cx);
    redraw(cx);
    let nodes = nodes(cx);
    says(&nodes, "Button", "Hide open files");
    says(&nodes, "Button", "Copy command line");
    says(
        &nodes,
        "Label",
        "old.tmp, deleted, /Users/alex/Library/Caches/Orbit",
    );
    let search = |n: &Node| n.role == "TextInput" && n.label == "Search paths";
    assert!(nodes.iter().any(search));
}
