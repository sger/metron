//! What the background recorder says about itself, and whether it needs help.

use std::cmp::Ordering;

use serde::Deserialize;

use crate::text::natural_cmp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Off,
    Recording,
    /// macOS keeps it from starting until the user approves it.
    Waiting,
    Stopped,
}

/// The output of `metron agent status --json`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentStatus {
    pub state: AgentState,
    /// It starts at login.
    pub installed: bool,
    pub program: Option<String>,
    pub program_exists: bool,
    pub version: Option<String>,
    /// Why the last write failed.
    pub error: Option<String>,
    /// Why it records without power, temperatures, frequencies and memory.
    #[serde(default)]
    pub power_error: Option<String>,
    /// The folder with its history.
    pub history: String,
    pub history_bytes: u64,
    pub first_record_ms: Option<u64>,
    pub last_record_ms: Option<u64>,
}

/// What the user can do something about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentProblem {
    /// The app was moved or deleted.
    ProgramMissing,
    WaitingForApproval,
    NotRunning,
    /// It still runs this older version.
    Outdated(String),
    Failing(String),
    /// It records, but without power, temperatures, frequencies and memory.
    WithoutPower(String),
}

impl AgentProblem {
    /// Turning it off and on again helps.
    pub fn can_repair(&self) -> bool {
        !matches!(self, Self::Failing(_))
    }
}

impl AgentStatus {
    pub fn decode(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn problem(&self, app_version: &str) -> Option<AgentProblem> {
        if !self.installed {
            return None;
        }
        // The file can be gone while the process that came from it runs on.
        if !self.program_exists {
            return Some(AgentProblem::ProgramMissing);
        }
        match self.state {
            AgentState::Waiting => Some(AgentProblem::WaitingForApproval),
            AgentState::Off | AgentState::Stopped => Some(AgentProblem::NotRunning),
            AgentState::Recording => {
                if let Some(error) = &self.error {
                    return Some(AgentProblem::Failing(error.clone()));
                }
                let old = self
                    .version
                    .clone()
                    .filter(|v| natural_cmp(v, app_version) == Ordering::Less);
                let power = self.power_error.clone();
                old.map(AgentProblem::Outdated)
                    .or(power.map(AgentProblem::WithoutPower))
            }
        }
    }
}

/// Whether the app is where it will still be tomorrow. From a disk image or
/// a quarantine copy the recorder could not start again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppLocation {
    Permanent,
    Temporary,
}

impl AppLocation {
    pub fn of(path: &str) -> Self {
        if path.contains("/AppTranslocation/") || path.starts_with("/Volumes/") {
            Self::Temporary
        } else {
            Self::Permanent
        }
    }
}
