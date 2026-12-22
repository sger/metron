//! What a right click on the list offers: macOS's own menus.

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, NoAction};
use metron_view::{Column, Preset};

use crate::model::Model;

/// Shows exactly these columns.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct ShowPreset(pub Preset);

/// Shows or hides one.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct ToggleColumn(pub Column);

/// Pins or unpins every process with this name.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct TogglePin(pub String);

/// Shows a file in Finder.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct Reveal(pub String);

/// Selects a process in the list, where it can be seen there.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct SelectProcess(pub i32);

/// The same, and shows what is known about it.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct Inspect(pub i32);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct CopyText(pub String);

pub enum Entry {
    /// Greyed out without an action.
    Item(String, Option<Box<dyn Action>>),
    Rule,
    Below(&'static str, Vec<Entry>),
}

fn item(title: impl Into<String>, action: Option<impl Action>) -> Entry {
    Entry::Item(title.into(), action.map(|a| Box::new(a) as Box<dyn Action>))
}

pub fn native(entries: Vec<Entry>) -> NativeMenu {
    let menu = NativeMenu::new();
    entries.into_iter().fold(menu, |menu, entry| match entry {
        Entry::Item(title, Some(action)) => menu.menu(title, action),
        Entry::Item(title, None) => menu.menu_with_disabled(title, true, Box::new(NoAction {})),
        Entry::Rule => menu.separator(),
        Entry::Below(title, entries) => menu.submenu(title, native(entries)),
    })
}

/// What to do with a row.
pub fn row(model: &Model, pid: i32) -> Option<Vec<Entry>> {
    let row = model.arrangement.row(pid)?;
    let (name, path) = (&row.name, &row.path);
    let verb = if model.arrangement.pinned().contains(&pid) {
        "Unpin"
    } else {
        "Pin"
    };
    let copy = |text: String| Some(CopyText(text));
    let mut texts = vec![item("Name", copy(name.clone()))];
    // An app has none.
    if pid > 0 {
        texts.push(item("PID", copy(pid.to_string())));
    }
    texts.push(item("Path", path.clone().map(CopyText)));
    Some(vec![
        item(format!("{verb} “{name}”"), Some(TogglePin(name.clone()))),
        item("Show in Inspector", Some(Inspect(pid))),
        Entry::Rule,
        item("Reveal in Finder", path.clone().map(Reveal)),
        Entry::Below("Copy", texts),
    ])
}

/// Which columns to show.
pub fn columns(model: &Model) -> NativeMenu {
    let settings = model.settings();
    let mut menu = NativeMenu::new();
    for preset in Preset::ALL {
        let action = Box::new(ShowPreset(preset));
        menu = menu.menu_with_check(preset.title(), settings.shows(preset), action);
    }
    menu = menu.separator();
    for column in Column::ALL.into_iter().filter(|c| *c != Column::Name) {
        let is_shown = !settings.hidden_columns.contains(&column);
        let title = column.title(model.top_tier());
        menu = menu.menu_with_check(title, is_shown, Box::new(ToggleColumn(column)));
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::{Entry, row};
    use crate::demo::filled;
    use metron_view::Layout;

    /// The titles; what is greyed out in brackets.
    fn titles(entries: &[Entry]) -> Vec<String> {
        let mut titles = vec![];
        for entry in entries {
            match entry {
                Entry::Item(title, Some(_)) => titles.push(title.clone()),
                Entry::Item(title, None) => titles.push(format!("({title})")),
                Entry::Rule => {}
                Entry::Below(title, entries) => {
                    titles.push(format!("{title}: {}", self::titles(entries).join(", ")));
                }
            }
        }
        titles
    }

    #[test]
    fn a_row_offers_what_it_has() {
        let mut model = filled();
        let of = |model: &crate::model::Model, pid| titles(&row(model, pid).unwrap());
        assert_eq!(
            of(&model, 2101),
            [
                "Pin “Orbit”",
                "Show in Inspector",
                "Reveal in Finder",
                "Copy: Name, PID, Path"
            ]
        );
        assert_eq!(of(&model, 2140)[0], "Unpin “Orbit Helper (Renderer)”");
        model.change(|s| s.layout = Layout::Apps);
        let app = model.lines.iter().find(|l| l.pid < 0).unwrap().pid;
        assert_eq!(of(&model, app)[3], "Copy: Name, Path");
        assert!(row(&model, 99_999).is_none());
    }
}
