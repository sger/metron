//! Takes over what the user chose in 0.1.0 and 0.2.0, once. Those kept it in
//! macOS's own settings, which are only read here and stay as they are.

use std::collections::BTreeMap;

use metron_view::{Column, TileKind};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::settings::{Frame, Settings};

const COLUMNS: &str = "NSTableView Columns v3 ProcessGrid.v3";
/// The columns that version had. It hid the others when it met them.
const KNOWN_COLUMNS: &str = "ProcessGrid.knownColumns";
/// Columns that joined after layouts were first saved.
const LATER_COLUMNS: [Column; 3] = [Column::Gpu, Column::Neural, Column::Network];

/// What the older app left behind, as [`Settings`]. Whatever is missing or
/// odd stays as it is for a new user.
pub fn taken_over(old: &Map<String, Value>) -> Settings {
    let mut settings = Settings::default();
    let s = &mut settings;
    take(old, "processScope", &mut s.scope);
    take(old, "processLayout", &mut s.layout);
    if take(old, "processSort", &mut s.sort) {
        s.ascending = is_on(old, "processAscending").unwrap_or(false);
    }
    take(old, "pinnedNames", &mut s.pinned);
    take(old, "alertRules", &mut s.alert_rules);
    take(old, "settingsTab", &mut s.settings_tab);
    for (name, wish) in [
        ("highlightChanges", &mut s.highlights_changes),
        ("shadesCells", &mut s.shades_cells),
        ("showGraph", &mut s.shows_graph),
        ("showEvents", &mut s.shows_events),
        ("showMenuBarItem", &mut s.shows_menu_bar),
        ("welcomed", &mut s.welcomed),
    ] {
        *wish = is_on(old, name).unwrap_or(*wish);
    }
    s.hidden_tiles = each::<TileKind>(old.get("hiddenTiles")).collect();
    let widths = old.get("ProcessGrid.widths").and_then(Value::as_object);
    let widths = widths.into_iter().flatten().filter_map(|(name, width)| {
        let column = read::<Column>(&Value::from(name.as_str()))?;
        Some((column, width.as_f64()?))
    });
    s.widths = widths.collect::<BTreeMap<_, _>>();
    take_columns(old, s);
    s.window = frame(old, "main");
    s.insights_window = frame(old, "insights");
    s.timeline_window = frame(old, "timeline");
    settings.repair();
    settings
}

fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

fn take<T: DeserializeOwned>(old: &Map<String, Value>, name: &str, to: &mut T) -> bool {
    let value = old.get(name).and_then(read);
    let is_there = value.is_some();
    if let Some(value) = value {
        *to = value;
    }
    is_there
}

/// `defaults write` and the older app's start options leave numbers and
/// words where a switch is meant.
fn is_on(old: &Map<String, Value>, name: &str) -> Option<bool> {
    match old.get(name)? {
        Value::Bool(on) => Some(*on),
        Value::Number(number) => Some(number.as_f64() != Some(0.)),
        Value::String(word) => Some(matches!(word.as_str(), "YES" | "yes" | "true" | "1")),
        _ => None,
    }
}

/// One odd entry doesn't cost the others.
fn each<T: DeserializeOwned>(list: Option<&Value>) -> impl Iterator<Item = T> {
    let list = list.and_then(Value::as_array);
    list.into_iter().flatten().filter_map(read)
}

/// Their order, and which are hidden. The widths there were only what fitted
/// the window; those the user chose are saved apart.
fn take_columns(old: &Map<String, Value>, settings: &mut Settings) {
    let Some(saved) = old.get(COLUMNS).and_then(Value::as_array) else {
        return;
    };
    let saved: Vec<(Column, bool)> = saved
        .iter()
        .filter_map(|c| {
            let column = read(c.get("Identifier")?)?;
            let is_hidden = c.get("Hidden").is_some_and(|h| match h {
                Value::Bool(hidden) => *hidden,
                other => other.as_f64().is_some_and(|n| n != 0.),
            });
            Some((column, is_hidden))
        })
        .collect();
    if saved.is_empty() {
        return;
    }
    let known: Vec<Column> = each(old.get(KNOWN_COLUMNS)).collect();
    let is_new = |c: &Column| LATER_COLUMNS.contains(c) && !known.contains(c);
    settings.hidden_columns = saved
        .iter()
        .filter(|(column, is_hidden)| *is_hidden || is_new(column))
        .map(|(column, _)| *column)
        .collect();
    settings.columns = saved.into_iter().map(|(column, _)| column).collect();
}

/// "x y width height", then the same of the screen, each from the lower left
/// corner of the first screen.
fn frame(old: &Map<String, Value>, window: &str) -> Option<Frame> {
    let text = old.get(&format!("NSWindow Frame {window}"))?.as_str()?;
    let numbers: Vec<f32> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let [x, y, width, height, left, bottom, _, screen_height] = numbers[..] else {
        return None;
    };
    let is_real = numbers.iter().all(|n| n.is_finite()) && width >= 1. && height >= 1.;
    // Which other screen it was isn't known by name.
    let is_on_first = left == 0. && bottom == 0.;
    (is_real && is_on_first).then_some(Frame {
        screen: None,
        x,
        y: screen_height - y - height,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::{COLUMNS, taken_over};
    use crate::settings::{Settings, SettingsTab};
    use metron_view::{Column, Layout, Preset, Scope, TileKind};
    use serde_json::{Map, Value, json};

    fn old(value: Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    #[test]
    fn everything_the_user_chose_comes_along() {
        let settings = taken_over(&old(json!({
            "processScope": "active", "processLayout": "apps",
            "processSort": "footprint", "processAscending": true,
            "pinnedNames": ["compiler", "Quill"],
            "highlightChanges": false, "shadesCells": false,
            "showGraph": false, "showEvents": 1, "showMenuBarItem": "YES", "welcomed": true,
            "hiddenTiles": ["battery", "teapot"],
            "settingsTab": "alerts",
            "ProcessGrid.widths": {"diskIO": 120.5, "teapot": 80},
            "alertRules": [{"id": "A", "enabled": true, "nameMatch": "comp*",
                            "thresholdPct": 300.0, "holdSeconds": 10.0, "notify": true}],
            "NSWindow Frame main": "100 200 1300 700 0 0 2560 1440 ",
            "NSWindow Frame insights": "100 200 700 400 -1920 0 1920 1080 ",
            "com.apple.something": {"else": 1},
        })));
        assert_eq!(
            (settings.scope, settings.layout),
            (Scope::Active, Layout::Apps)
        );
        assert_eq!(
            (settings.sort, settings.ascending),
            (Column::Footprint, true)
        );
        assert!(settings.pinned.contains("compiler") && settings.pinned.contains("Quill"));
        assert!(!settings.highlights_changes && !settings.shades_cells && !settings.shows_graph);
        assert!(settings.shows_events && settings.shows_menu_bar && settings.welcomed);
        assert!(settings.hidden_tiles.into_iter().eq([TileKind::Battery]));
        assert_eq!(settings.settings_tab, SettingsTab::Alerts);
        assert!(settings.widths.into_iter().eq([(Column::DiskIo, 120.5)]));
        assert_eq!(settings.alert_rules[0].name_match, "comp*");
        let window = settings.window.expect("its place");
        assert_eq!((window.x, window.y), (100., 540.));
        assert_eq!((window.width, window.height), (1300., 700.));
        assert_eq!(settings.insights_window, None, "on another screen");
    }

    #[test]
    fn the_columns_keep_their_order_and_new_ones_stay_hidden() {
        let column =
            |name: &str, hidden: bool| json!({"Identifier": name, "Width": 90.0, "Hidden": hidden});
        let mut saved = json!({
            COLUMNS: [column("cpu", false), column("name", false), column("pid", true),
                      column("network", false), column("teapot", false)],
            "ProcessGrid.knownColumns": ["name", "pid", "cpu"],
        });
        let settings = taken_over(&old(saved.clone()));
        assert_eq!(settings.columns[..2], [Column::Cpu, Column::Name]);
        assert_eq!(settings.columns.len(), Column::ALL.len());
        let shown = |s: &Settings, c| !s.hidden_columns.contains(&c);
        assert!(shown(&settings, Column::Cpu) && !shown(&settings, Column::Pid));
        assert!(
            !shown(&settings, Column::Network),
            "it didn't know that one"
        );
        assert!(!shown(&settings, Column::Energy), "nor this one");
        saved["ProcessGrid.knownColumns"] = json!(["network"]);
        assert!(shown(&taken_over(&old(saved)), Column::Network));
    }

    #[test]
    fn without_anything_or_with_nonsense_it_is_a_new_users() {
        assert_eq!(taken_over(&Map::new()), Settings::default());
        let odd = taken_over(&old(json!({
            "processSort": 7, "processAscending": true, "pinnedNames": "x",
            "alertRules": "?", COLUMNS: [], "NSWindow Frame main": "1 2 x",
        })));
        assert_eq!(odd, Settings::default());
        assert!(odd.shows(Preset::Essential));
    }
}
