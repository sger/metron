//! `metron agent`: record in the background, and install, remove or inspect
//! the LaunchAgent that does it.

use std::fs::{self, DirBuilder, File};
use std::io::{self, IsTerminal, Seek, SeekFrom, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use metron_model::AlertRule;
use metron_model::history::{
    AwayFinder, Header, Info, LOCK_FILE, Limits, Reader, Recorder, Writer, away_before,
    delete_history, is_locked, lock,
};
use metron_sampler::{Extras, Sampler, SourceStatus};
use serde_json::{Value, json};

use crate::launchd;

const INTERVAL: Duration = Duration::from_secs(2);
/// GPU and network per process: reading them each time would cost too much.
const EXTRAS_INTERVAL: Duration = Duration::from_secs(10);
/// How long a new agent gets to start recording before `install` says so.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// `status` holds the lock for an instant; try again for this long.
const LOCK_TIMEOUT: Duration = Duration::from_secs(1);
/// So many ticks without power figures are a problem; fewer are a hiccup.
const POWER_PATIENCE: u32 = 5;
/// A start that takes longer is worth a line in the log.
const SLOW_START: Duration = Duration::from_secs(5);

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Record until stopped (this is what runs in the background).
    Run(RunArgs),
    /// Start recording now and at every login.
    ///
    /// Run it again after moving or updating metron.
    Install,
    /// Stop recording and remove the login item. Keeps the history.
    Uninstall {
        /// Also delete everything recorded so far.
        #[arg(long)]
        delete_history: bool,
    },
    /// Show whether it is recording, and how much history there is.
    Status {
        /// Print the status as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
pub struct RunArgs {
    /// Write the history here instead.
    #[arg(long)]
    dir: Option<PathBuf>,
}

/// Where everything lives.
struct Paths {
    history: PathBuf,
    /// The app saves its alert rules here.
    rules: PathBuf,
    log: PathBuf,
    plist: PathBuf,
}

impl Paths {
    fn new() -> Result<Self> {
        let home = std::env::home_dir().context("no home folder")?;
        let metron = home.join("Library/Application Support/Metron");
        Ok(Self {
            history: metron.join("history"),
            rules: metron.join("alert-rules.json"),
            log: metron.join("agent.log"),
            plist: home
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", launchd::LABEL)),
        })
    }
}

pub fn run(command: &AgentCommand) -> Result<()> {
    let paths = Paths::new()?;
    match command {
        AgentCommand::Run(args) => record(&paths, args),
        AgentCommand::Install => install(&paths),
        AgentCommand::Uninstall { delete_history } => uninstall(&paths, *delete_history),
        AgentCommand::Status { json } => {
            let status = Status::read(&paths)?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&status.json())?);
            } else {
                print!("{}", status.text(now_ms()));
            }
            Ok(())
        }
    }
}

// MARK: run

fn record(paths: &Paths, args: &RunArgs) -> Result<()> {
    let dir = args.dir.as_deref().unwrap_or(&paths.history);
    let Some(lock) = wait_for_lock(dir)? else {
        bail!(
            "another `metron agent` is already recording to {}",
            dir.display()
        );
    };
    let mut state = State { file: lock };
    state.write(None, None);

    let begun = Instant::now();
    let mut sampler = Sampler::new().context("starting sampler")?;
    if begun.elapsed() > SLOW_START {
        eprintln!(
            "metron agent: starting took {} s",
            begun.elapsed().as_secs()
        );
    }
    sampler.set_extras(Extras::every(EXTRAS_INTERVAL));
    let topology = sampler.topology();
    let tiers = topology.tiers.iter().map(|t| t.name.clone()).collect();
    let cores = topology.cpus.len() as u32;
    let header = Header::new(env!("CARGO_PKG_VERSION"), &topology.chip, tiers).with_cores(cores);
    let mut writer = Writer::new(dir, header, Limits::default());
    let mut recorder = Recorder::default();
    // The last record is read before the first one is written.
    let mut last_ms = Reader::new(dir).info().ok().and_then(|info| info.last_ms);
    let mut sleep = AwayFinder::default();
    let mut rules = Rules::new(&paths.rules);
    if io::stderr().is_terminal() {
        eprintln!(
            "Recording every {} s to {}. Ctrl-C stops.",
            INTERVAL.as_secs(),
            dir.display()
        );
    }

    let mut problem: Option<String> = None;
    let mut power = Power::default();
    let mut next = Instant::now();
    loop {
        // `Instant` stands still while the Mac sleeps, so waking up doesn't
        // cause a burst of ticks.
        next = (next + INTERVAL).max(Instant::now());
        thread::sleep(next.saturating_duration_since(Instant::now()));
        if let Some(rules) = rules.changed() {
            recorder.set_rules(rules);
        }
        let now = match sampler.tick() {
            Ok(snapshot) => {
                if power.hear(&snapshot.power_status) {
                    match &power.problem {
                        Some(e) => eprintln!("metron agent: {WITHOUT_POWER}: {e}; trying again"),
                        None => eprintln!("metron agent: power figures are back"),
                    }
                    state.write(problem.as_deref(), power.problem.as_deref());
                }
                let end = snapshot.taken_at_ms;
                let start = end.saturating_sub(snapshot.interval_ms.round() as u64);
                if let Some(last) = last_ms.take() {
                    recorder.was_away(away_before(last, start, &metron_sampler::boots()));
                }
                recorder.was_away(sleep.sample(start, end, metron_sampler::asleep_ms()));
                writer.write(&recorder.ingest(&snapshot, metron_sampler::thermal_state()));
                writer
                    .error()
                    .map(|e| format!("can't write the history: {e}"))
            }
            Err(e) => Some(format!("can't read this Mac: {e}")),
        };
        if now != problem {
            match &now {
                Some(e) => eprintln!("metron agent: {e}; trying again"),
                None => eprintln!("metron agent: recording again"),
            }
            state.write(now.as_deref(), power.problem.as_deref());
            problem = now;
        }
    }
}

fn wait_for_lock(dir: &Path) -> Result<Option<File>> {
    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        let lock = lock(dir).with_context(|| format!("opening {}", dir.display()))?;
        if lock.is_some() || Instant::now() > deadline {
            return Ok(lock);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

const WITHOUT_POWER: &str = "recording without power, temperatures and frequencies";

/// Whether the power figures are missing for longer than a moment.
#[derive(Default)]
struct Power {
    /// Ticks since the last figures.
    missing: u32,
    problem: Option<String>,
}

impl Power {
    /// Returns whether `problem` has changed.
    fn hear(&mut self, status: &SourceStatus) -> bool {
        let problem = match status {
            // Nothing was read this time, which says nothing.
            SourceStatus::NotRead => return false,
            SourceStatus::Available => {
                self.missing = 0;
                None
            }
            SourceStatus::Unavailable { reason } => {
                self.missing = self.missing.saturating_add(1);
                if self.missing < POWER_PATIENCE {
                    return false;
                }
                Some(reason.clone())
            }
        };
        let has_changed = problem != self.problem;
        self.problem = problem;
        has_changed
    }
}

/// What the running agent says about itself, kept in its lock file.
struct State {
    file: File,
}

impl State {
    /// Best effort: on a full disk this may fail too.
    fn write(&mut self, error: Option<&str>, power_error: Option<&str>) {
        let state = json!({
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "error": error,
            "power_error": power_error,
        });
        let written = self
            .file
            .seek(SeekFrom::Start(0))
            .and_then(|_| self.file.set_len(0))
            .and_then(|()| self.file.write_all(state.to_string().as_bytes()));
        if let Err(e) = written {
            eprintln!("metron agent: can't write its status: {e}");
        }
    }
}

/// The app's alert rules, read again whenever the file changes.
struct Rules {
    path: PathBuf,
    /// When the file read last was modified; `None` while there is none.
    modified: Option<SystemTime>,
}

impl Rules {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            modified: None,
        }
    }

    /// The new rules after a change. An unreadable file keeps the old ones.
    fn changed(&mut self) -> Option<Vec<AlertRule>> {
        let modified = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if modified == self.modified {
            return None;
        }
        self.modified = modified;
        if modified.is_none() {
            return Some(Vec::new());
        }
        let rules = fs::read(&self.path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| Ok(serde_json::from_slice(&bytes)?));
        rules
            .inspect_err(|e| eprintln!("metron agent: can't read {}: {e}", self.path.display()))
            .ok()
    }
}

// MARK: install, uninstall

fn install(paths: &Paths) -> Result<()> {
    if metron_sampler::current_uid() == 0 {
        bail!("run this as yourself, without sudo: Metron needs no root");
    }
    // Not canonical: Homebrew's symlink survives an upgrade, its target
    // doesn't.
    let program = std::path::absolute(std::env::current_exe().context("finding metron")?)?;
    let program = program.to_str().context("metron's path isn't UTF-8")?;
    if let Some(reason) = temporary(program) {
        bail!("{reason}");
    }
    launchd::unload()?;
    if is_locked(&paths.history) {
        bail!("another `metron agent run` is recording; stop it first");
    }
    if let Some(dir) = paths.log.parent() {
        let mut private = DirBuilder::new();
        private.recursive(true).mode(0o700).create(dir)?;
    }
    let log = paths.log.to_str().context("the home folder isn't UTF-8")?;
    launchd::write_plist(&paths.plist, program, log)
        .with_context(|| format!("writing {}", paths.plist.display()))?;
    launchd::load(&paths.plist)?;

    let deadline = Instant::now() + START_TIMEOUT;
    while !is_locked(&paths.history) {
        if Instant::now() > deadline {
            bail!(
                "installed, but it hasn't started. macOS may be asking whether metron may run: \
                 allow it in System Settings › Privacy & Security, then run this again. \
                 Errors go to {log}"
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    println!(
        "Recording every {} s, now and after every login.",
        INTERVAL.as_secs()
    );
    println!("History: {}", paths.history.display());
    println!("`metron agent uninstall` turns it off.");
    Ok(())
}

/// Why a program at this path may not be there at the next login.
fn temporary(program: &str) -> Option<&'static str> {
    if program.contains("/AppTranslocation/") {
        Some("macOS is running this copy from a temporary place: move Metron to Applications first")
    } else if program.starts_with("/Volumes/") {
        Some("this copy is on a disk that may not be there at login: copy it to this Mac first")
    } else {
        None
    }
}

fn uninstall(paths: &Paths, with_history: bool) -> Result<()> {
    let installed = paths.plist.exists();
    launchd::unload()?;
    if installed {
        fs::remove_file(&paths.plist)
            .with_context(|| format!("deleting {}", paths.plist.display()))?;
        println!("Background recording is off.");
    } else {
        println!("Background recording wasn't installed.");
    }
    // Nothing writes to it any more; without a log there is nothing to do.
    let _ = fs::remove_file(&paths.log);
    if with_history {
        delete_history(&paths.history)
            .with_context(|| format!("deleting {}", paths.history.display()))?;
        println!("The history is deleted.");
    } else if paths.history.exists() {
        println!("The history stays in {}.", paths.history.display());
    }
    Ok(())
}

// MARK: status

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activity {
    Off,
    Recording,
    /// The process exists but hasn't started: macOS is asking the user.
    Waiting,
    /// Installed, but not running.
    Stopped,
}

impl Activity {
    fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Recording => "recording",
            Self::Waiting => "waiting",
            Self::Stopped => "stopped",
        }
    }
}

struct Status {
    activity: Activity,
    installed: bool,
    /// What the LaunchAgent runs.
    program: Option<PathBuf>,
    pid: Option<i64>,
    /// The running agent's version, not this command's.
    version: Option<String>,
    error: Option<String>,
    /// Why it records without power, temperatures and frequencies.
    power_error: Option<String>,
    history: PathBuf,
    info: Info,
}

impl Status {
    fn read(paths: &Paths) -> Result<Self> {
        let plist = fs::read_to_string(&paths.plist).ok();
        let recording = is_locked(&paths.history);
        let state: Value = recording
            .then(|| fs::read(paths.history.join(LOCK_FILE)).ok())
            .flatten()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let job = launchd::job()?;
        let activity = match job {
            _ if recording => Activity::Recording,
            Some(job) if job.pid.is_some() => Activity::Waiting,
            _ if plist.is_some() => Activity::Stopped,
            _ => Activity::Off,
        };
        let text = |key: &str| state[key].as_str().map(str::to_owned);
        Ok(Self {
            activity,
            installed: plist.is_some(),
            program: plist.as_deref().and_then(launchd::program),
            pid: state["pid"].as_i64(),
            version: text("version"),
            error: text("error"),
            power_error: text("power_error"),
            history: paths.history.clone(),
            info: Reader::new(&paths.history)
                .info()
                .context("reading the history")?,
        })
    }

    fn json(&self) -> Value {
        json!({
            "state": self.activity.name(),
            "installed": self.installed,
            "program": self.program,
            "program_exists": self.program.as_ref().is_some_and(|p| p.exists()),
            "pid": self.pid,
            "version": self.version,
            "error": self.error,
            "power_error": self.power_error,
            "history": self.history,
            "history_bytes": self.info.bytes,
            "first_record_ms": self.info.first_ms,
            "last_record_ms": self.info.last_ms,
        })
    }

    fn text(&self, now_ms: u64) -> String {
        let mut lines = vec![match self.activity {
            Activity::Off => {
                "Background recording: off (`metron agent install` turns it on)".into()
            }
            Activity::Recording => {
                let pid = self.pid.map_or(String::new(), |p| format!(", pid {p}"));
                let version = self.version.as_deref().unwrap_or("?");
                format!("Background recording: on (metron {version}{pid})")
            }
            Activity::Waiting => "Background recording: waiting. macOS may be asking whether \
                                  metron may run; see System Settings › Privacy & Security"
                .into(),
            Activity::Stopped => {
                "Background recording: installed but not running (`metron agent install` starts it)"
                    .into()
            }
        }];
        if let Some(e) = &self.error {
            lines.push(format!("Problem:  {e}"));
        }
        if let Some(e) = &self.power_error {
            lines.push(format!("Problem:  {WITHOUT_POWER}: {e}"));
        }
        if let Some(p) = &self.program {
            let missing = if p.exists() { "" } else { " (missing)" };
            lines.push(format!("Program:  {}{missing}", p.display()));
        }
        lines.push(format!("History:  {}", self.history.display()));
        if let (Some(first), Some(last)) = (self.info.first_ms, self.info.last_ms) {
            lines.push(format!(
                "          {} from {} ago to {} ago",
                size(self.info.bytes),
                metron_model::event::duration(now_ms.saturating_sub(first)),
                metron_model::event::duration(now_ms.saturating_sub(last)),
            ));
        } else {
            lines.push("          empty".into());
        }
        lines.join("\n") + "\n"
    }
}

fn size(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_places_are_refused() {
        assert!(
            temporary("/private/var/folders/x/T/AppTranslocation/1/d/Metron.app/metron").is_some()
        );
        assert!(temporary("/Volumes/Metron 0.2.0/Metron.app/Contents/Helpers/metron").is_some());
        assert!(temporary("/Applications/Metron.app/Contents/Helpers/metron").is_none());
    }

    #[test]
    fn rules_are_read_again_only_after_a_change() {
        let path = std::env::temp_dir().join(format!("metron-rules-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);
        let save = |text: &str, second| {
            fs::write(&path, text).unwrap();
            let time = UNIX_EPOCH + Duration::from_secs(second);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        let mut rules = Rules::new(&path);
        assert_eq!(rules.changed(), None); // no file, no rules

        let rule = r#"[{"id":"1","enabled":true,"nameMatch":"cargo*","thresholdPct":100,"holdSeconds":5,"notify":true}]"#;
        save(rule, 1);
        assert_eq!(rules.changed().unwrap()[0].name_match, "cargo*");
        assert_eq!(rules.changed(), None);
        save("half a fi", 2);
        assert_eq!(rules.changed(), None);
        save("[]", 3);
        assert_eq!(rules.changed(), Some(Vec::new()));
        fs::remove_file(&path).unwrap();
        assert_eq!(rules.changed(), Some(Vec::new()));
    }

    #[test]
    fn status_text() {
        let status = Status {
            activity: Activity::Recording,
            installed: true,
            program: Some("/nowhere/metron".into()),
            pid: Some(42),
            version: Some("0.2.0".into()),
            error: Some("can't write the history: disk full".into()),
            power_error: Some("it is still starting".into()),
            history: "/h".into(),
            info: Info {
                bytes: 12_340_000,
                first_ms: Some(0),
                last_ms: Some(3_598_000),
            },
        };
        assert_eq!(
            status.text(3_600_000),
            "Background recording: on (metron 0.2.0, pid 42)\n\
             Problem:  can't write the history: disk full\n\
             Problem:  recording without power, temperatures and frequencies: \
             it is still starting\n\
             Program:  /nowhere/metron (missing)\n\
             History:  /h\n\
             \u{20}         12.3 MB from 1 h 0 m ago to 2 s ago\n"
        );
        assert_eq!(size(34_100), "35 KB");
        assert_eq!(status.json()["state"], "recording");
        assert_eq!(status.json()["program_exists"], false);
        assert_eq!(status.json()["power_error"], "it is still starting");
    }

    #[test]
    fn missing_power_is_a_problem_only_when_it_lasts() {
        let missing = |reason: &str| SourceStatus::Unavailable {
            reason: reason.into(),
        };
        let mut power = Power::default();
        for _ in 1..POWER_PATIENCE {
            assert!(!power.hear(&missing("starting")));
        }
        assert!(!power.hear(&SourceStatus::Available), "it was a hiccup");
        for _ in 1..POWER_PATIENCE {
            assert!(!power.hear(&missing("starting")));
        }
        assert_eq!(power.problem, None);
        assert!(power.hear(&missing("starting")));
        assert_eq!(power.problem.as_deref(), Some("starting"));
        assert!(!power.hear(&missing("starting")), "said once");
        assert!(!power.hear(&SourceStatus::NotRead));
        assert!(power.hear(&missing("failed")));
        assert!(power.hear(&SourceStatus::Available));
        assert_eq!(power.problem, None);
    }
}
