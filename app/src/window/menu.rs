//! What a right click on the list offers: macOS's own menus.

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, NoAction, Pixels, Point};
use metron_view::{Column, Preset};

use crate::actions::{Background, OWN_BACKGROUND_HELP, State};
use crate::history::Subject;
use crate::model::Model;
use crate::windows::ShowInTimeline;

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

/// Pauses a process or lets it go on.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct SetPaused(pub i32, pub bool);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct SetBackground(pub i32, pub bool);

/// Asks, then quits it or forces it to.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct End {
    pub pid: i32,
    pub force: bool,
}

/// Opens the menu of what can be done to a process, at this place.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct ShowActions(pub i32, pub Point<Pixels>);

pub enum Entry {
    /// Greyed out without an action.
    Item(String, Option<Box<dyn Action>>),
    /// Something that is on or off.
    Switch(&'static str, bool, Box<dyn Action>),
    Rule,
    Below(&'static str, Vec<Entry>),
}

fn item(title: impl Into<String>, action: Option<impl Action>) -> Entry {
    Entry::Item(title.into(), action.map(|a| Box::new(a) as Box<dyn Action>))
}

/// Opens the Timeline at something that is listed elsewhere.
pub fn in_timeline(subject: Subject) -> Entry {
    item("Show in Timeline", Some(ShowInTimeline(subject)))
}

pub fn native(entries: Vec<Entry>) -> NativeMenu {
    let menu = NativeMenu::new();
    entries.into_iter().fold(menu, |menu, entry| match entry {
        Entry::Item(title, Some(action)) => menu.menu(title, action),
        Entry::Item(title, None) => menu.menu_with_disabled(title, true, Box::new(NoAction {})),
        Entry::Switch(title, is_on, action) => menu.menu_with_check(title, is_on, action),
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
    let names = model.arrangement.history_names(pid);
    let names = names.into_iter().map(str::to_owned).collect();
    let mut entries = vec![
        item(format!("{verb} “{name}”"), Some(TogglePin(name.clone()))),
        item("Show in Inspector", Some(Inspect(pid))),
        in_timeline(Subject::Processes(names)),
        Entry::Rule,
        item("Reveal in Finder", path.clone().map(Reveal)),
        Entry::Below("Copy", texts),
        Entry::Rule,
    ];
    entries.extend(actions(model, pid));
    Some(entries)
}

/// What can be done to the process. macOS's menus could say why not in a
/// tooltip, but not from here, so it stands below as a grey line.
pub fn actions(model: &Model, pid: i32) -> Vec<Entry> {
    let offer = model.offer_for(pid);
    let State {
        is_paused,
        background,
    } = offer.state;
    let why = |reason: &str| item(reason, None::<NoAction>);
    let verb = if is_paused { "Resume" } else { "Pause" };
    let can_pause = offer.pause_refusal.is_none();
    let mut entries = vec![item(verb, can_pause.then_some(SetPaused(pid, !is_paused)))];
    if let (None, Some(refusal)) = (&offer.refusal, &offer.pause_refusal) {
        entries.push(why(refusal.reason()));
    }
    let title = "Background Mode";
    if offer.refusal.is_some() {
        entries.push(why(title));
    } else if background == Background::Chosen {
        entries.extend([why(title), why(OWN_BACKGROUND_HELP)]);
    } else {
        let is_on = background == Background::On;
        let action = Box::new(SetBackground(pid, !is_on));
        entries.push(Entry::Switch(title, is_on, action));
    }
    entries.push(Entry::Rule);
    let end = |force| offer.refusal.is_none().then_some(End { pid, force });
    entries.extend([item("Quit…", end(false)), item("Force Quit…", end(true))]);
    if let Some(refusal) = &offer.refusal {
        entries.push(why(refusal.reason()));
    }
    entries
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
    use super::{Entry, actions, row};
    use crate::actions::Refusal;
    use crate::demo::filled;
    use metron_view::Layout;

    /// The titles; what is greyed out in brackets.
    fn titles(entries: &[Entry]) -> Vec<String> {
        let mut titles = vec![];
        for entry in entries {
            match entry {
                Entry::Item(title, Some(_)) => titles.push(title.clone()),
                Entry::Item(title, None) => titles.push(format!("({title})")),
                Entry::Switch(title, is_on, _) => {
                    titles.push(format!("{title}{}", if *is_on { " ✓" } else { "" }));
                }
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
                "Show in Timeline",
                "Reveal in Finder",
                "Copy: Name, PID, Path",
                "Pause",
                "Background Mode",
                "Quit…",
                "Force Quit…"
            ]
        );
        assert_eq!(of(&model, 2140)[0], "Unpin “Orbit Helper (Renderer)”");
        model.change(|s| s.layout = Layout::Apps);
        let app = model.lines.iter().find(|l| l.pid < 0).unwrap().pid;
        assert_eq!(of(&model, app)[4], "Copy: Name, Path");
        assert!(row(&model, 99_999).is_none());
    }

    #[test]
    fn what_cannot_be_done_says_why() {
        let mut model = filled();
        let of = |model: &crate::model::Model, pid| titles(&actions(model, pid));
        let refused = |why: &str| {
            let all = ["Pause", "Background Mode", "Quit…", "Force Quit…", why];
            all.map(|title| format!("({title})"))
        };
        assert_eq!(of(&model, 160), refused(Refusal::NotYours.reason()));
        assert_eq!(of(&model, 3400), refused(Refusal::Gone.reason()));
        // It chose the background itself, and macOS needs it.
        let syncd = [
            "(Pause)",
            "(It is part of macOS. Pausing it could freeze your Mac.)",
            "(Background Mode)",
            "(It put itself in the background, and only it can change that.)",
            "Quit…",
            "Force Quit…",
        ];
        assert_eq!(of(&model, 940), syncd);
        // Something else stopped it. That can be undone.
        assert_eq!(of(&model, 3490)[0], "Resume");
        model.set_background(3311, true, 1).unwrap();
        assert_eq!(of(&model, 3311)[1], "Background Mode ✓");
    }
}
