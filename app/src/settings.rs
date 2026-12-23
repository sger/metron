//! What Metron remembers between launches: a JSON file of its own in the
//! user's Application Support folder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use metron_model::AlertRule;
use metron_view::{Column, Layout, Preset, Scope, TileKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub scope: Scope,
    pub layout: Layout,
    pub sort: Column,
    pub ascending: bool,
    /// Process names kept at the top.
    pub pinned: BTreeSet<String>,
    /// Tint new processes and keep ended ones for a moment.
    pub highlights_changes: bool,
    /// Shade the list's cells by how much a process uses.
    pub shades_cells: bool,
    pub shows_graph: bool,
    pub graph_height: f32,
    pub shows_events: bool,
    pub events_height: f32,
    pub inspector_width: f32,
    pub hidden_tiles: BTreeSet<TileKind>,
    /// Every column in its place, also those that are hidden.
    pub columns: Vec<Column>,
    pub hidden_columns: BTreeSet<Column>,
    /// What the user chose; see [`metron_view::ColumnWidths`].
    pub widths: BTreeMap<Column, f64>,
    pub window: Option<Frame>,
    pub insights_window: Option<Frame>,
    pub timeline_window: Option<Frame>,
    pub alert_rules: Vec<AlertRule>,
    /// Which part of the settings window was shown last.
    pub settings_tab: SettingsTab,
    pub theme: ThemeChoice,
    /// An icon there with the CPU load, also without a window.
    pub shows_menu_bar: bool,
    /// The first launch is over.
    pub welcomed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeChoice {
    /// As the system is, also when that changes.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingsTab {
    #[default]
    General,
    Alerts,
    Recording,
}

/// Where the window was, from the upper left corner of its screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Which screen, as the system names it.
    pub screen: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            scope: Scope::default(),
            layout: Layout::default(),
            sort: Column::Cpu,
            ascending: false,
            pinned: BTreeSet::new(),
            highlights_changes: true,
            shades_cells: true,
            shows_graph: true,
            graph_height: 190.0,
            shows_events: false,
            events_height: 150.0,
            inspector_width: 320.0,
            hidden_tiles: BTreeSet::new(),
            columns: Column::ALL.to_vec(),
            hidden_columns: BTreeSet::new(),
            widths: BTreeMap::new(),
            window: None,
            insights_window: None,
            timeline_window: None,
            alert_rules: vec![],
            settings_tab: SettingsTab::default(),
            theme: ThemeChoice::default(),
            shows_menu_bar: false,
            welcomed: false,
        };
        settings.show_columns(Preset::Essential);
        settings
    }
}

impl Settings {
    /// Reads what [`Self::text`] wrote. What this version doesn't know or
    /// can't read is left out, so one odd entry never costs the others.
    pub fn read(text: &str) -> Self {
        let mut settings = Self::default();
        let Ok(serde_json::Value::Object(saved)) = serde_json::from_str(text) else {
            return settings;
        };
        for (key, value) in saved {
            let Ok(mut all) = serde_json::to_value(&settings) else {
                continue;
            };
            all[key] = value;
            if let Ok(read) = serde_json::from_value(all) {
                settings = read;
            }
        }
        settings.repair();
        settings
    }

    pub fn text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Columns that joined since it was saved stand at the end, hidden.
    pub fn repair(&mut self) {
        let mut seen = BTreeSet::new();
        self.columns.retain(|column| seen.insert(*column));
        for column in Column::ALL {
            if !seen.contains(&column) {
                self.columns.push(column);
                self.hidden_columns.insert(column);
            }
        }
        // The list needs it to open and close rows.
        self.hidden_columns.remove(&Column::Name);
        let usual = Self::default();
        for (size, usual) in [
            (&mut self.graph_height, usual.graph_height),
            (&mut self.events_height, usual.events_height),
            (&mut self.inspector_width, usual.inspector_width),
        ] {
            if !size.is_finite() {
                *size = usual;
            }
        }
    }

    pub fn show_columns(&mut self, preset: Preset) {
        let shown = preset.columns();
        self.hidden_columns = Column::ALL
            .into_iter()
            .filter(|column| !shown.contains(column))
            .collect();
    }

    /// Whether exactly these are shown.
    pub fn shows(&self, preset: Preset) -> bool {
        let shown = preset.columns();
        let is_as_wanted = |c: &Column| shown.contains(c) != self.hidden_columns.contains(c);
        Column::ALL.iter().all(is_as_wanted)
    }

    /// Puts the columns on screen into this order. The hidden ones keep
    /// their places among them.
    pub fn arrange_columns(&mut self, shown: &[Column]) {
        let mut next = shown.iter();
        for column in &mut self.columns {
            if shown.contains(column)
                && let Some(new) = next.next()
            {
                *column = *new;
            }
        }
    }

    pub fn toggle_tile(&mut self, kind: TileKind) {
        if !self.hidden_tiles.remove(&kind) {
            self.hidden_tiles.insert(kind);
        }
    }

    pub fn toggle_column(&mut self, column: Column) {
        if column != Column::Name && !self.hidden_columns.remove(&column) {
            self.hidden_columns.insert(column);
        }
    }
}

/// The settings on disk.
#[derive(Debug, Default)]
pub struct SettingsFile {
    /// `None` keeps nothing, for tests and made-up data.
    path: Option<PathBuf>,
    /// What the file says.
    saved: String,
    /// Where the background recorder looks for the alert rules.
    rules: Option<PathBuf>,
}

impl SettingsFile {
    /// `~/Library/Application Support/Metron/settings.json`, beside the
    /// recorder's files.
    pub fn usual_place() -> Option<PathBuf> {
        let home = std::env::home_dir()?;
        let folder = home.join("Library/Application Support").join(crate::NAME);
        Some(folder.join("settings.json"))
    }

    /// Without a file, the first ones come from `first`.
    pub fn open(path: Option<PathBuf>, first: impl FnOnce() -> Settings) -> (Self, Settings) {
        let text = path.as_ref().map(std::fs::read_to_string);
        let is_missing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
        let settings = match &text {
            Some(Ok(text)) => Settings::read(text),
            Some(Err(e)) if is_missing(e) => first(),
            _ => Settings::default(),
        };
        let saved = text.and_then(Result::ok).unwrap_or_default();
        let rules = None;
        (Self { path, saved, rules }, settings)
    }

    /// From now on the background recorder gets the alert rules too. Only
    /// for the user's own settings, not for a trial with other ones.
    pub fn share_rules(&mut self) {
        self.rules = self
            .path
            .as_ref()
            .map(|p| p.with_file_name("alert-rules.json"));
    }

    /// Writes them if they changed.
    pub fn save(&mut self, settings: &Settings) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = settings.text();
        if text != self.saved {
            replace(path, &text)?;
            self.saved = text;
        }
        if let Some(rules) = &self.rules {
            share(rules, &settings.alert_rules)?;
        }
        Ok(())
    }
}

/// The recorder reads the file again whenever its date changes, so it stays
/// alone while it says the same.
fn share(path: &Path, rules: &[AlertRule]) -> io::Result<()> {
    let there = std::fs::read_to_string(path);
    let is_same = match &there {
        Ok(text) => serde_json::from_str::<Vec<AlertRule>>(text).is_ok_and(|there| there == rules),
        Err(_) => rules.is_empty(),
    };
    if is_same {
        return Ok(());
    }
    replace(path, &serde_json::to_string(rules)?)
}

/// All at once, so that a crash never leaves half a file.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        let mut new = std::fs::DirBuilder::new();
        // The history is in there too, and only for the user.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
        new.recursive(true).create(folder)?;
    }
    let new = path.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::{Frame, Settings, SettingsFile};
    use metron_model::AlertRule;
    use metron_view::{Column, Layout, Preset, TileKind};

    #[test]
    fn they_come_back_as_they_were_saved() {
        let folder = std::env::temp_dir().join(format!("metron-settings-{}", std::process::id()));
        let path = Some(folder.join("deeper/settings.json"));
        let (mut file, mut settings) = SettingsFile::open(path.clone(), Settings::default);
        assert_eq!(settings, Settings::default());
        settings.layout = Layout::Apps;
        settings.pinned.insert("compiler".into());
        settings.widths.insert(Column::DiskIo, 120.0);
        settings.toggle_column(Column::Pid);
        settings.toggle_tile(TileKind::Battery);
        settings.shows_events = true;
        (settings.events_height, settings.inspector_width) = (212.0, 401.0);
        settings.window = Some(Frame {
            screen: None,
            x: 10.0,
            y: -20.5,
            width: 1300.0,
            height: 700.0,
        });
        file.save(&settings).unwrap();
        assert_eq!(
            SettingsFile::open(path, || panic!("it is there")).1,
            settings
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_first_ones_come_from_the_older_app() {
        let folder = std::env::temp_dir().join(format!("metron-first-{}", std::process::id()));
        let path = Some(folder.join("settings.json"));
        let older = || Settings {
            shows_events: true,
            ..Settings::default()
        };
        let (mut file, settings) = SettingsFile::open(path.clone(), older);
        assert!(settings.shows_events);
        file.save(&Settings::default()).unwrap();
        // It is asked only once.
        assert!(!SettingsFile::open(path.clone(), older).1.shows_events);
        // A file that is there but can't be read isn't a first start.
        std::fs::write(path.as_ref().unwrap(), [0xff, 0xfe]).unwrap();
        assert!(!SettingsFile::open(path, older).1.shows_events);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_recorder_gets_the_alert_rules() {
        let folder = std::env::temp_dir().join(format!("metron-rules-{}", std::process::id()));
        let rules = folder.join("alert-rules.json");
        let (mut file, mut settings) =
            SettingsFile::open(Some(folder.join("settings.json")), Settings::default);
        settings.alert_rules = crate::demo::alert_rules();
        file.save(&settings).unwrap();
        assert!(!rules.exists(), "a trial with other settings");
        file.share_rules();
        file.save(&settings).unwrap();
        let read = || -> Vec<AlertRule> {
            serde_json::from_str(&std::fs::read_to_string(&rules).unwrap()).unwrap()
        };
        assert_eq!(read(), settings.alert_rules);
        let date = || std::fs::metadata(&rules).unwrap().modified().unwrap();
        let before = date();
        settings.shows_events = true;
        file.save(&settings).unwrap();
        assert_eq!(date(), before, "nothing new for the recorder");
        // The last rule is gone, not the file.
        settings.alert_rules.clear();
        file.save(&settings).unwrap();
        assert!(read().is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_entry_that_cannot_be_read_costs_only_itself() {
        let text = r#"{"layout": "hexagons", "scope": "active", "later": 1, "ascending": true,
                       "columns": ["cpu", "name", "cpu"], "hiddenColumns": ["name"]}"#;
        let settings = Settings::read(text);
        assert_eq!(settings.layout, Layout::Tree);
        assert_eq!(settings.scope, metron_view::Scope::Active);
        assert!(settings.ascending);
        assert_eq!(settings.columns[..2], [Column::Cpu, Column::Name]);
        assert_eq!(settings.columns.len(), Column::ALL.len());
        assert!(!settings.hidden_columns.contains(&Column::Name));
        assert!(settings.hidden_columns.contains(&Column::Pid));
        assert_eq!(Settings::read("not JSON"), Settings::default());
    }

    #[test]
    fn hidden_columns_keep_their_places() {
        use Column::{Cpu, CpuAvg, History, Name, Pid};
        let mut settings = Settings {
            columns: vec![Name, Pid, Cpu, CpuAvg, History],
            ..Settings::default()
        };
        settings.arrange_columns(&[History, Name, Cpu]);
        assert_eq!(settings.columns, [History, Pid, Name, CpuAvg, Cpu]);
    }

    #[test]
    fn a_preset_is_recognised() {
        let mut settings = Settings::default();
        assert!(settings.shows(Preset::Essential));
        settings.toggle_column(Column::Nice);
        assert!(!settings.shows(Preset::Essential));
        settings.show_columns(Preset::Everything);
        assert!(settings.shows(Preset::Everything) && settings.hidden_columns.is_empty());
        settings.toggle_column(Column::Name);
        assert!(settings.hidden_columns.is_empty(), "the name always stays");
    }
}
