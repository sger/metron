//! Quit, Force Quit, Pause and Background Mode: everything in Metron that
//! changes another process. It happens only in the app, only for the user's
//! own processes, and only when they choose it. Quitting asks first; the
//! others don't, because the same menu item undoes them. Nice values and core
//! affinity are never touched.
//!
//! Who may be touched is decided here. How it is done is up to a `System`.

use std::collections::HashSet;
use std::rc::Rc;

use metron_sampler::ProcessRow;
use metron_view::Arrangement;
use metron_view::list::app_row_id;

use crate::sys;

/// What the operating system does. Made-up processes have a made-up one, as
/// their PIDs may belong to real ones.
pub trait System {
    /// The user this app runs for.
    fn user(&self) -> u32;
    /// Who has this PID right now.
    fn identity(&self, pid: i32) -> Result<Identity, Refusal>;
    fn is_app(&self, pid: i32) -> bool;
    /// Whether it is the main process of the app in this bundle.
    fn is_main(&self, pid: i32, bundle: &str) -> bool;
    /// Asks an app to quit, so that it can save first. Whether it was asked.
    fn ask_to_quit(&self, pid: i32) -> bool;
    fn send(&self, signal: Signal, pid: i32) -> Result<(), Refusal>;
    fn set_background(&self, pid: i32, on: bool) -> Result<(), Refusal>;
    /// What it started, without what those started.
    fn children(&self, pid: i32) -> Vec<i32>;
    /// Shows a dialog on the window. `done` hears whether the user agreed.
    fn show(&self, question: Question, done: Box<dyn FnOnce(bool)>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Terminate,
    Kill,
    Stop,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub user: u32,
    /// Rounded like `ProcessRow::start_time_ms`.
    pub start_time_ms: u64,
    pub state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub is_paused: bool,
    pub background: Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Background {
    #[default]
    Off,
    On,
    /// By the process itself.
    Chosen,
}

/// Who to end, as seen when the user asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub pid: i32,
    /// With the PID it says which process this is: PIDs are used again.
    pub start_time_ms: u64,
    pub name: String,
    /// An app can still ask to save; anything else just ends.
    pub is_app: bool,
    /// The app's other processes that run from inside its bundle, such as a
    /// crash reporter. They don't always end with it, so Force Quit ends
    /// them too.
    pub helpers: Vec<Helper>,
    /// What else belongs to the app, such as programs started from it.
    pub others: usize,
    /// Its executable, if known.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Helper {
    pub pid: i32,
    pub start_time_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Metron,
    NotYours,
    Gone,
    NoMainProcess,
    PartOfMacos,
    Failed(String),
}

impl Refusal {
    pub fn reason(&self) -> &str {
        match self {
            Self::Metron => "This is Metron itself. Quit it from its own menu.",
            Self::NotYours => "It belongs to root or another user.",
            Self::Gone => "It has already ended.",
            Self::NoMainProcess => {
                "It has no main process. Open the row and choose one of its processes."
            }
            Self::PartOfMacos => "It is part of macOS. Pausing it could freeze your Mac.",
            Self::Failed(why) => why,
        }
    }
}

/// What the menus offer for a process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Offer {
    pub state: State,
    /// Why it can't be quit or put in the background.
    pub refusal: Option<Refusal>,
    pub pause_refusal: Option<Refusal>,
}

pub const PAUSE_HELP: &str = "It stands still until you resume it. Programs started from it go \
    on. Its network connections may break, and others may wait for it.";
pub const OWN_BACKGROUND_HELP: &str =
    "It put itself in the background, and only it can change that.";

pub fn background_help(top_tier: Option<&str>) -> String {
    format!(
        "macOS keeps it off the {} cores and slows its disk and network use, also for what it \
         started. It stays that way until you turn it off or it ends.",
        top_tier.unwrap_or("fastest")
    )
}

/// What a dialog says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub text: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Nothing to decide.
    Fine,
    /// Quit or cancel; Return quits.
    Quit,
    /// Force Quit or cancel. Return cancels: it must not end something for
    /// good.
    ForceQuit,
    /// Delete the recorder's history or cancel. Return cancels.
    DeleteHistory,
}

impl Answer {
    /// It can't be undone.
    pub fn is_final(self) -> bool {
        matches!(self, Self::ForceQuit | Self::DeleteHistory)
    }
}

/// A dialog as the system would show it.
#[derive(Debug, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    /// Their titles and keys.
    pub buttons: Vec<(String, String)>,
}

/// How the system shows a question, without showing it.
pub fn dialog(question: &Question) -> Option<Dialog> {
    sys::dialog(question)
}

/// The question before anything ends.
pub fn confirmation(target: &Target, force: bool) -> Question {
    let name = &target.name;
    let mut text = vec![format!("PID {}.", target.pid)];
    let mut say = |sentence: &str| text.push(sentence.to_owned());
    if name == "loginwindow" {
        say("This logs you out, and every open app is closed.");
    } else if force {
        say("It ends at once, and unsaved changes are lost.");
    } else if target.is_app {
        say("It may ask you to save your changes first.");
    } else {
        say("It is asked to end, and may lose what it hasn’t saved.");
    }
    // Quit leaves them to the app, which may still ask to save.
    let helpers = target.helpers.len();
    let ended = if ends_helpers(target, force) {
        helpers
    } else {
        0
    };
    match ended {
        0 => {}
        1 => say("Its other process is ended too."),
        n => say(&format!("Its {n} other processes are ended too.")),
    }
    match (target.others + helpers - ended, ended > 0) {
        (0, _) => {}
        (1, true) => say("One more was started from it and may end with it."),
        (n, true) => say(&format!(
            "{n} more were started from it and may end with it."
        )),
        (1, false) => say("One other process belongs to it and normally ends with it."),
        (n, false) => say(&format!(
            "{n} other processes belong to it and normally end with it."
        )),
    }
    Question {
        title: if force {
            format!("Force “{name}” to quit?")
        } else {
            format!("Quit “{name}”?")
        },
        text: text.join(" "),
        answer: if force {
            Answer::ForceQuit
        } else {
            Answer::Quit
        },
    }
}

/// Why "“Orbit” can’t be `what`".
pub fn explanation(refusal: &Refusal, name: &str, what: &str) -> Question {
    Question {
        title: format!("“{name}” can’t be {what}"),
        text: refusal.reason().to_owned(),
        answer: Answer::Fine,
    }
}

fn ends_helpers(target: &Target, force: bool) -> bool {
    force || !target.is_app
}

/// Whether macOS itself needs it. Apps that come with macOS, such as Safari,
/// aren't meant; neither are tools such as `/usr/bin/make`.
pub fn is_part_of_macos(path: Option<&str>) -> bool {
    let Some(path) = path else {
        return true; // better not to try
    };
    let own = ["/Library/Apple/", "/usr/libexec/", "/usr/sbin/", "/sbin/"];
    path.starts_with("/System/") && !path.contains("/Applications/")
        || own.iter().any(|folder| path.starts_with(folder))
}

/// `/Applications/A.app` for anything inside it, also inside a helper's own
/// bundle.
fn outermost_bundle(path: &str) -> Option<String> {
    let end = path.find(".app/")?;
    Some(format!("{}.app", &path[..end]))
}

fn own_pid() -> i32 {
    std::process::id() as i32
}

/// The rules, on top of a `System`.
#[derive(Clone)]
pub struct Actions(Rc<dyn System>);

impl Actions {
    /// Those of this computer.
    pub fn real() -> Self {
        Self::new(sys::Processes)
    }

    pub fn new(system: impl System + 'static) -> Self {
        Self(Rc::new(system))
    }

    pub fn show(&self, question: Question, done: impl FnOnce(bool) + 'static) {
        self.0.show(question, Box::new(done));
    }

    // Who

    /// The process behind a row of the list, or why it can't be quit. An
    /// app's main process, or its row, stands for the whole app.
    pub fn target(&self, pid: i32, rows: &Arrangement) -> Result<Target, Refusal> {
        let row = rows.row(pid).filter(|_| !rows.is_exited(pid));
        let row = row.ok_or(Refusal::Gone)?;
        let is_group = rows.group(pid).is_some();
        let bundle = if is_group {
            Some(row.path.clone().ok_or(Refusal::NoMainProcess)?)
        } else {
            row.path.as_deref().and_then(outermost_bundle)
        };
        let Some(bundle) = bundle else {
            return self.alone(row);
        };
        if !is_group && (row.app_id.is_none() || !self.0.is_main(pid, &bundle)) {
            return self.alone(row);
        }

        let mut members = rows.app_processes(row.app_id.map_or(pid, app_row_id));
        members.retain(|r| !rows.is_exited(r.pid));
        members.sort_by_key(|r| r.pid);
        let main = members.iter().find(|r| self.0.is_main(r.pid, &bundle));
        let inside = format!("{bundle}/");
        let is_inside = |r: &&&ProcessRow| r.path.as_ref().is_some_and(|p| p.starts_with(&inside));
        let mut helpers: Vec<Target> = members
            .iter()
            .filter(|r| Some(r.pid) != main.map(|m| m.pid))
            .filter(is_inside)
            .filter_map(|r| self.alone(r).ok())
            .collect();
        let mut target = match main {
            Some(main) => self.alone(main)?,
            // The app has quit and left these behind.
            None if helpers.is_empty() => return Err(Refusal::NoMainProcess),
            None => Target {
                name: row.name.clone(),
                is_app: false,
                ..helpers.remove(0)
            },
        };
        target.others = members.len() - 1 - helpers.len();
        let helper = |t: Target| Helper {
            pid: t.pid,
            start_time_ms: t.start_time_ms,
        };
        target.helpers = helpers.into_iter().map(helper).collect();
        Ok(target)
    }

    /// The process alone.
    fn alone(&self, row: &ProcessRow) -> Result<Target, Refusal> {
        let start = row.start_time_ms.ok_or(Refusal::NotYours)?;
        // 0 and negative PIDs mean whole groups to `kill`, and 1 is launchd.
        if row.pid <= 1 || row.uid != Some(self.0.user()) {
            return Err(Refusal::NotYours);
        }
        if row.pid == own_pid() {
            return Err(Refusal::Metron);
        }
        Ok(Target {
            pid: row.pid,
            start_time_ms: start,
            name: row.name.clone(),
            is_app: self.0.is_app(row.pid),
            helpers: vec![],
            others: 0,
            path: row.path.clone(),
        })
    }

    /// Fails unless the PID is one the user may touch, and still belongs to
    /// the process they saw.
    fn check(&self, pid: i32, start_time_ms: u64) -> Result<State, Refusal> {
        if pid <= 1 {
            return Err(Refusal::NotYours);
        }
        if pid == own_pid() {
            return Err(Refusal::Metron);
        }
        let now = self.0.identity(pid)?;
        if now.user != self.0.user() {
            return Err(Refusal::NotYours);
        }
        if now.start_time_ms != start_time_ms {
            return Err(Refusal::Gone);
        }
        Ok(now.state)
    }

    fn check_target(&self, target: &Target) -> Result<State, Refusal> {
        self.check(target.pid, target.start_time_ms)
    }

    /// Those helpers that are still what the user saw.
    fn helpers(&self, target: &Target) -> Vec<(i32, State)> {
        let helpers = target.helpers.iter();
        let found = helpers.filter_map(|h| Some((h.pid, self.check(h.pid, h.start_time_ms).ok()?)));
        found.collect()
    }

    // What is offered

    pub fn offer(&self, target: &Result<Target, Refusal>) -> Offer {
        let refused = |why: Refusal| Offer {
            refusal: Some(why.clone()),
            pause_refusal: Some(why),
            ..Offer::default()
        };
        let target = match target {
            Ok(target) => target,
            Err(why) => return refused(why.clone()),
        };
        match self.check_target(target) {
            Err(why) => refused(why),
            Ok(state) => {
                // Whatever is paused can be resumed.
                let is_refused = !state.is_paused && is_part_of_macos(target.path.as_deref());
                Offer {
                    state,
                    refusal: None,
                    pause_refusal: is_refused.then_some(Refusal::PartOfMacos),
                }
            }
        }
    }

    // Ending

    /// Ends it, if it is still the process the user saw.
    pub fn quit(&self, target: &Target, force: bool) -> Result<(), Refusal> {
        let state = self.check_target(target)?;
        // While it is paused it can't react to being asked.
        if !force && state.is_paused {
            self.resume(target)?;
        }
        // An app gets the chance to save. If it can't be asked that way, the
        // signal below does the same as for any other process.
        if !force && self.0.ask_to_quit(target.pid) {
            return Ok(());
        }
        let signal = if force {
            Signal::Kill
        } else {
            Signal::Terminate
        };
        self.0.send(signal, target.pid)?;
        if !ends_helpers(target, force) {
            return Ok(());
        }
        for (pid, _) in self.helpers(target) {
            match self.0.send(signal, pid) {
                // Most end by themselves as soon as the app is gone.
                Ok(()) | Err(Refusal::Gone) => {}
                Err(why) => return Err(why),
            }
        }
        Ok(())
    }

    // Pausing

    /// Stops it and its helpers until `resume`. Memory and windows stay.
    pub fn pause(&self, target: &Target) -> Result<(), Refusal> {
        if is_part_of_macos(target.path.as_deref()) {
            return Err(Refusal::PartOfMacos);
        }
        self.check_target(target)?;
        self.0.send(Signal::Stop, target.pid)?;
        for (pid, _) in self.helpers(target) {
            // Some may end meanwhile.
            let _ = self.0.send(Signal::Stop, pid);
        }
        Ok(())
    }

    /// Also for what something else stopped, such as ⌃Z in a terminal. If an
    /// app has ended while it was paused, its helpers still go on.
    pub fn resume(&self, target: &Target) -> Result<(), Refusal> {
        let mut found = self.helpers(target);
        found.retain(|(_, state)| state.is_paused);
        let main = self.check_target(target);
        if main.is_err() && found.is_empty() {
            return main.map(|_| ());
        }
        for (pid, _) in found {
            let _ = self.0.send(Signal::Continue, pid);
        }
        match main {
            Ok(state) if state.is_paused => self.0.send(Signal::Continue, target.pid),
            _ => Ok(()),
        }
    }

    /// Whether it, or one of its helpers, stands still.
    pub fn is_paused(&self, target: &Target) -> bool {
        self.check_target(target).is_ok_and(|s| s.is_paused)
            || self.helpers(target).iter().any(|(_, s)| s.is_paused)
    }

    // Background Mode

    /// Turns it on or off for the process, its helpers and everything they
    /// started. New processes take it over from the one that starts them, so
    /// turning it off for one alone would leave the others behind.
    pub fn set_background(&self, target: &Target, on: bool) -> Result<(), Refusal> {
        self.check_target(target)?;
        self.0.set_background(target.pid, on)?;
        let mut open = vec![target.pid];
        for (pid, _) in self.helpers(target) {
            let _ = self.0.set_background(pid, on);
            open.push(pid);
        }
        // Never Metron, which may have been started from a terminal, nor
        // anything below it.
        let mut seen: HashSet<i32> = open.iter().copied().chain([own_pid()]).collect();
        while let Some(parent) = open.pop() {
            for child in self.0.children(parent) {
                if child <= 1 || !seen.insert(child) {
                    continue;
                }
                let is_own = |i: Identity| i.user == self.0.user();
                if self.0.identity(child).is_ok_and(is_own)
                    && self.0.set_background(child, on).is_ok()
                {
                    open.push(child);
                }
            }
        }
        Ok(())
    }
}

/// Touches nothing and knows nobody.
impl Default for Actions {
    fn default() -> Self {
        struct Nothing;
        impl System for Nothing {
            fn user(&self) -> u32 {
                u32::MAX
            }
            fn identity(&self, _: i32) -> Result<Identity, Refusal> {
                Err(Refusal::Gone)
            }
            fn is_app(&self, _: i32) -> bool {
                false
            }
            fn is_main(&self, _: i32, _: &str) -> bool {
                false
            }
            fn ask_to_quit(&self, _: i32) -> bool {
                false
            }
            fn send(&self, _: Signal, _: i32) -> Result<(), Refusal> {
                Err(Refusal::Gone)
            }
            fn set_background(&self, _: i32, _: bool) -> Result<(), Refusal> {
                Err(Refusal::Gone)
            }
            fn children(&self, _: i32) -> Vec<i32> {
                vec![]
            }
            fn show(&self, _: Question, _: Box<dyn FnOnce(bool)>) {}
        }
        Self::new(Nothing)
    }
}

#[cfg(test)]
mod tests;
