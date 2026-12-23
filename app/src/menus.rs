//! The menu bar and the keys.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::component::input;
use gpui_kit::{
    Action, App, KeyBinding, Menu, MenuItem, NoAction, OsAction, SystemMenuType, actions,
};
use metron_view::TileKind;

use crate::actions::{Background, OWN_BACKGROUND_HELP, Offer, State};
use crate::model::Model;
use crate::window::Sources;
use crate::{HOME, NAME, sys};

actions!(
    metron,
    [
        About,
        Updates,
        ShowSettings,
        ShowMain,
        ShowInsights,
        ShowTimeline,
        ShowSources,
        Help,
        ShowLicenses,
        Quit,
        Hide,
        HideOthers,
        ShowAll,
        CloseWindow,
        Minimize,
        Zoom,
        FullScreen,
        Find,
        ToggleHighlights,
        ToggleShades,
        ToggleHold,
        ToggleGraph,
        ToggleInspector,
        // For the selected process or app.
        TogglePaused,
        ToggleBackground,
        ResumeAll,
        QuitProcess,
        ForceQuitProcess,
        // In the list, not in a menu.
        OpenRow,
        CloseRow,
        OpenAll,
        CloseAll,
        ScrollToTop,
        ScrollToEnd,
        ScrollUp,
        ScrollDown,
        // With the arrow keys in the Timeline's strip.
        StripEarlier,
        StripLater,
        RecordBefore,
        RecordAfter,
        ClearSelection,
        // The details of a tile, and the panel in the menu bar.
        CloseDetails,
        ClosePanel,
        // The welcome at the first launch.
        Accept,
        Decline,
    ]
);

/// Shows or hides a kind of tiles.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct ToggleTile(pub TileKind);

/// The keys, and what needs no window.
pub fn init(cx: &mut App) {
    let key = |keys| (keys, None::<&str>);
    macro_rules! bind {
        ($($keys:literal => $action:expr),* $(,)?) => {
            cx.bind_keys([$(KeyBinding::new(key($keys).0, $action, key($keys).1)),*])
        };
    }
    bind!(
        "cmd-q" => Quit,
        "cmd-," => ShowSettings,
        "shift-cmd-i" => ShowInsights,
        "shift-cmd-t" => ShowTimeline,
        "cmd-h" => Hide,
        "alt-cmd-h" => HideOthers,
        "cmd-w" => CloseWindow,
        "cmd-m" => Minimize,
        "ctrl-cmd-f" => FullScreen,
        "cmd-f" => Find,
        "alt-cmd-g" => ToggleGraph,
        "cmd-i" => ToggleInspector,
        "alt-cmd-q" => QuitProcess,
    );
    // As in the lists of macOS, instead of the table's own.
    let list = Some("DataTable");
    cx.bind_keys([
        KeyBinding::new("right", OpenRow, list),
        KeyBinding::new("left", CloseRow, list),
        KeyBinding::new("alt-right", OpenAll, list),
        KeyBinding::new("alt-left", CloseAll, list),
        KeyBinding::new("home", ScrollToTop, list),
        KeyBinding::new("end", ScrollToEnd, list),
        KeyBinding::new("pageup", ScrollUp, list),
        KeyBinding::new("pagedown", ScrollDown, list),
        KeyBinding::new("escape", NoAction {}, list),
        KeyBinding::new("left", StripEarlier, Some("Strip")),
        KeyBinding::new("right", StripLater, Some("Strip")),
        KeyBinding::new("left", RecordBefore, Some("Timeline")),
        KeyBinding::new("right", RecordAfter, Some("Timeline")),
        KeyBinding::new("escape", ClearSelection, Some("Timeline")),
        KeyBinding::new("escape", ClearSelection, Some("Timeline > DataTable")),
        KeyBinding::new("escape", CloseDetails, Some("Details")),
        KeyBinding::new("escape", ClosePanel, Some("Panel")),
        KeyBinding::new("escape", Decline, Some("Welcome")),
        KeyBinding::new("enter", Accept, Some("Welcome")),
    ]);
    cx.on_action(|_: &About, _| sys::show_about());
    cx.on_action(|_: &Updates, cx| cx.open_url(&format!("{HOME}/releases")));
    cx.on_action(|_: &Help, cx| cx.open_url(&format!("{HOME}#readme")));
    cx.on_action(|_: &ShowLicenses, cx| {
        if let Some(file) = licenses() {
            cx.open_with_system(&file);
        }
    });
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
}

/// The bundle has them; `scripts/licenses.py` writes them.
fn licenses() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let contents = program.parent()?.parent()?;
    let file = contents.join("Resources/Third-Party Licenses.txt");
    file.exists().then_some(file)
}

/// What has a check mark or is greyed out. The menu bar is only built again
/// when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checks {
    highlights: bool,
    shades: bool,
    holds: bool,
    hidden_tiles: BTreeSet<TileKind>,
    has_battery: bool,
    /// For the selected process.
    offer: Option<Offer>,
    has_paused: bool,
}

impl Checks {
    pub fn of(model: &Model) -> Self {
        let battery = model.snapshot.as_ref().and_then(|s| s.battery.as_ref());
        Self {
            highlights: model.settings().highlights_changes,
            shades: model.settings().shades_cells,
            holds: model.holds_order(),
            hidden_tiles: model.settings().hidden_tiles.clone(),
            has_battery: battery.is_some(),
            offer: model.offer().cloned(),
            has_paused: !model.paused().is_empty(),
        }
    }
}

/// What can be done to the selected process. Quitting explains itself why it
/// can't be done, the others in a grey line.
fn process(checks: &Checks) -> Vec<MenuItem> {
    let offer = checks.offer.as_ref();
    let state = offer.map_or_else(State::default, |o| o.state);
    let refusal = offer.and_then(|o| o.refusal.as_ref());
    let pause_refusal = offer.and_then(|o| o.pause_refusal.as_ref());
    let is_chosen = state.background == Background::Chosen;
    let why = |reason: &str| MenuItem::action(reason.to_owned(), NoAction {}).disabled(true);
    let verb = if state.is_paused { "Resume" } else { "Pause" };
    let cannot_change = offer.is_none() || refusal.is_some() || is_chosen;

    let mut items = vec![
        MenuItem::action(verb, TogglePaused).disabled(offer.is_none() || pause_refusal.is_some()),
    ];
    items.extend(pause_refusal.map(|r| why(r.reason())));
    items.push(
        MenuItem::action("Background Mode", ToggleBackground)
            .checked(state.background != Background::Off)
            .disabled(cannot_change),
    );
    items.extend((is_chosen && refusal.is_none()).then(|| why(OWN_BACKGROUND_HELP)));
    items.extend([
        MenuItem::action("Resume All Paused", ResumeAll).disabled(!checks.has_paused),
        MenuItem::separator(),
        MenuItem::action("Quit Process…", QuitProcess).disabled(offer.is_none()),
        MenuItem::action("Force Quit Process…", ForceQuitProcess).disabled(offer.is_none()),
    ]);
    items
}

pub fn show(checks: &Checks, cx: &App) {
    let menu = |name: &'static str, items| Menu::new(name).items(items);
    let checked = |item: MenuItem, on| item.checked(on);
    let tiles = TileKind::ALL.into_iter();
    let tiles = tiles.filter(|kind| *kind != TileKind::Battery || checks.has_battery);
    let tiles = tiles.map(|kind| {
        let item = MenuItem::action(kind.title(), ToggleTile(kind));
        checked(item, !checks.hidden_tiles.contains(&kind))
    });
    let tiles = MenuItem::submenu(menu("Tiles", tiles.collect()));
    cx.set_menus([
        menu(
            NAME,
            vec![
                MenuItem::action(format!("About {NAME}"), About),
                MenuItem::action("Check for Updates…", Updates),
                MenuItem::separator(),
                MenuItem::action("Settings…", ShowSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(format!("Hide {NAME}"), Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action(format!("Quit {NAME}"), Quit),
            ],
        ),
        menu("File", vec![MenuItem::action("Close", CloseWindow)]),
        menu(
            "Edit",
            vec![
                MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
                MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action("Find", Find),
            ],
        ),
        menu(
            "View",
            vec![
                checked(
                    MenuItem::action("Highlight New and Exited Processes", ToggleHighlights),
                    checks.highlights,
                ),
                checked(
                    MenuItem::action("Shade Busy Cells", ToggleShades),
                    checks.shades,
                ),
                checked(MenuItem::action("Hold Order", ToggleHold), checks.holds),
                tiles,
                MenuItem::separator(),
                MenuItem::action("Enter Full Screen", FullScreen),
            ],
        ),
        menu("Process", process(checks)),
        menu(
            "Window",
            vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::separator(),
                MenuItem::action(NAME, ShowMain),
                MenuItem::action("Insights", ShowInsights),
                MenuItem::action("Timeline", ShowTimeline),
            ],
        ),
        menu(
            "Help",
            vec![
                MenuItem::action(format!("{NAME} Help"), Help),
                MenuItem::action(Sources::TITLE, ShowSources),
                MenuItem::action("Third-Party Licenses", ShowLicenses),
            ],
        ),
    ]);
}
