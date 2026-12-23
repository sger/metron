//! The background recorder: what it says about itself, and turning it on and
//! off. Everything goes through the bundled `metron agent …`, so it works the
//! same here and in Terminal.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AppContext, AsyncApp, Context, Entity, Task};
use metron_view::agent::{AgentProblem, AgentStatus, AppLocation};

use crate::actions::{Answer, Question};
use crate::model::Model;
use crate::sampling::now_ms;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How often its state is read while somebody looks at it.
const EVERY: Duration = Duration::from_secs(5);

/// Runs `metron` with these arguments: what it printed, or why it failed.
pub type Run = Arc<dyn Fn(&[&str]) -> Result<String, String> + Send + Sync>;

pub struct Recorder {
    run: Run,
    pub location: AppLocation,
    /// Until this app replaces the other one, that one's recorder is only
    /// looked at: turning it on here would take it over.
    pub can_change: bool,
    pub status: Option<AgentStatus>,
    /// A command is running; installing can take a few seconds.
    pub is_busy: bool,
    command_failure: Option<String>,
    status_failure: Option<String>,
    /// Hears about a problem once, after the start.
    tells: Option<Entity<Model>>,
    work: Task<()>,
    watch: Task<()>,
}

impl Recorder {
    /// The one that belongs to this copy of the app.
    pub fn real() -> Self {
        let program = std::env::current_exe().unwrap_or_default();
        let location = AppLocation::of(&program.to_string_lossy());
        let contents = program.parent().and_then(|p| p.parent());
        let metron = contents.map(|c| c.join("Helpers/metron"));
        let run = move |arguments: &[&str]| {
            let missing = || "The metron command isn't in this copy of the app.".to_owned();
            let metron = metron.as_ref().filter(|m| m.exists()).ok_or_else(missing)?;
            let mut command = Command::new(metron);
            let command = command.args(arguments).stdin(Stdio::null());
            let output = command.output().map_err(|e| e.to_string())?;
            if output.status.success() {
                return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
            }
            let error = String::from_utf8_lossy(&output.stderr);
            let error = error.trim();
            Err(error.strip_prefix("Error: ").unwrap_or(error).to_owned())
        };
        Self::new(Arc::new(run), location, false)
    }

    pub fn new(run: Run, location: AppLocation, can_change: bool) -> Self {
        Self {
            run,
            location,
            can_change,
            status: None,
            is_busy: false,
            command_failure: None,
            status_failure: None,
            tells: None,
            work: Task::ready(()),
            watch: Task::ready(()),
        }
    }

    pub fn is_on(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.installed)
    }

    /// Why turning it on or off, or reading its status, failed.
    pub fn failure(&self) -> Option<&String> {
        self.command_failure
            .as_ref()
            .or(self.status_failure.as_ref())
    }

    pub fn problem(&self) -> Option<AgentProblem> {
        let problem = self.status.as_ref()?.problem(VERSION)?;
        // The other app's recorder has that app's version.
        let is_ours = self.can_change || !matches!(problem, AgentProblem::Outdated(_));
        is_ours.then_some(problem)
    }

    /// Reads its state for the first time. `model` notes a problem among the
    /// events.
    pub fn begin(&mut self, model: Entity<Model>, cx: &mut Context<Self>) {
        self.tells = Some(model);
        self.refresh(cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.is_busy {
            self.perform(vec![], cx);
        }
    }

    /// Reads its state every few seconds as long as somebody looks at it.
    pub fn watch(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        self.watch = if is_seen {
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                while this.update(cx, |this, cx| this.refresh(cx)).is_ok() {
                    cx.background_executor().timer(EVERY).await;
                }
            })
        } else {
            Task::ready(())
        };
    }

    /// Also repairs: installing again points the login item at this app and
    /// restarts the recorder.
    pub fn turn_on(&mut self, cx: &mut Context<Self>) {
        self.change(vec![vec!["agent", "install"]], cx);
    }

    pub fn turn_off(&mut self, cx: &mut Context<Self>) {
        self.change(vec![vec!["agent", "uninstall"]], cx);
    }

    pub fn delete_history(&mut self, cx: &mut Context<Self>) {
        // The recorder has the files open, so it stops for a moment.
        let mut commands = vec![vec!["agent", "uninstall", "--delete-history"]];
        if self.is_on() {
            commands.push(vec!["agent", "install"]);
        }
        self.change(commands, cx);
    }

    fn change(&mut self, commands: Vec<Vec<&'static str>>, cx: &mut Context<Self>) {
        if self.is_busy || !self.can_change {
            return;
        }
        self.is_busy = true;
        self.command_failure = None;
        cx.notify();
        self.perform(commands, cx);
    }

    /// Runs them until one fails, then reads the state.
    fn perform(&mut self, commands: Vec<Vec<&'static str>>, cx: &mut Context<Self>) {
        let run = Arc::clone(&self.run);
        let work = cx.background_spawn(async move {
            let failure = commands.iter().find_map(|c| run(c).err());
            let status = run(&["agent", "status", "--json"])
                .and_then(|json| AgentStatus::decode(&json).map_err(|e| e.to_string()));
            (failure, status)
        });
        self.work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let (failure, status) = work.await;
            let _ = this.update(cx, |this, cx| this.done(failure, status, cx));
        });
    }

    fn done(
        &mut self,
        failure: Option<String>,
        status: Result<AgentStatus, String>,
        cx: &mut Context<Self>,
    ) {
        let state = |this: &Self| (this.is_busy, this.failure().cloned(), this.status.clone());
        let before = state(self);
        if self.is_busy {
            self.is_busy = false;
            self.command_failure = failure;
        }
        match status {
            Ok(status) => (self.status, self.status_failure) = (Some(status), None),
            Err(e) => self.status_failure = Some(e),
        }
        if let Some(model) = self.tells.take()
            && self.problem().is_some()
        {
            model.update(cx, |model, cx| {
                model.note_stopped_recorder(now_ms());
                cx.notify();
            });
        }
        if state(self) != before {
            cx.notify();
        }
    }
}

/// Before the history goes.
pub fn confirmation() -> Question {
    Question {
        title: "Delete the recorded history?".into(),
        text: "This can't be undone. CSV recordings aren't affected.".into(),
        answer: Answer::DeleteHistory,
    }
}
