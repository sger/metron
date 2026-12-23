//! Made-up data, for the tests and for `-demo`: an invented Mac, user and
//! processes. Nothing here comes from a real machine.

pub mod history;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use metron_model::history::Mean;
use metron_model::{AlertRule, Event, EventKind, InsightRow};
use metron_sampler::record::Summary;
use metron_sampler::*;
use metron_view::Column;
use metron_view::agent::{AgentState, AgentStatus, AppLocation};
use metron_view::events::RecordingSpan;

use crate::actions::{Actions, Background, Identity, Question, Refusal, Signal, State, System};
use crate::feed::{Insights, Recording, Tick};
use crate::model::Model;
use crate::reads::{Computer, Reads};
use crate::recorder::Recorder;
use crate::signature::{Signature, Signer};
use crate::sys;

/// The newest second in the pictures.
pub const LAST: i64 = 299;
/// 15 Jan 2026, 10:00:00 UTC.
const NOW_MS: i64 = 1_768_471_200_000;
/// When syncd spikes.
const SPIKE: i64 = 250;
const PINNED: &str = "Orbit Helper (Renderer)";

const ORBIT: u64 = 50;
/// Quill started the shell and everything in it.
const QUILL: u64 = 60;

/// A process and what it uses on average.
#[derive(Clone, Copy)]
struct Proc {
    pid: i32,
    parent: i32,
    name: &'static str,
    user: &'static str,
    /// CPU %, or nothing for a process macOS hides from us.
    cpu: Option<f64>,
    path: Option<&'static str>,
    threads: u32,
    megabytes: u64,
    /// The part of its CPU time on the fastest cores.
    top_share: f64,
    qos: QosClass,
    status: ProcessStatus,
    nice: i32,
    /// Seconds before the first tick.
    age: i64,
    app: Option<u64>,
    script: Option<&'static str>,
    gpu: f64,
    /// KB/s received; a tenth of it is sent.
    network: f64,
}

const P: Proc = Proc {
    pid: 0,
    parent: 1,
    name: "",
    user: "alex",
    cpu: None,
    path: None,
    threads: 8,
    megabytes: 60,
    top_share: 0.5,
    qos: QosClass::Default,
    status: ProcessStatus::Running,
    nice: 0,
    age: 86_400,
    app: None,
    script: None,
    gpu: 0.0,
    network: 0.0,
};

const ORBIT_HELPER: Proc = Proc {
    parent: 2101,
    path: Some("/Applications/Orbit.app/Contents/MacOS/Orbit Helper"),
    app: Some(ORBIT),
    ..P
};

const BUILT: Proc = Proc {
    parent: 3305,
    app: Some(QUILL),
    ..P
};

const PROCS: [Proc; 14] = [
    Proc {
        pid: 1,
        parent: 0,
        name: "launchd",
        user: "root",
        path: Some("/sbin/launchd"),
        ..P
    },
    Proc {
        pid: 160,
        name: "WindowServer",
        user: "_windowserver",
        path: Some("/System/Library/WindowServer"),
        ..P
    },
    Proc {
        pid: 212,
        name: "indexerd",
        user: "root",
        path: Some("/usr/libexec/indexerd"),
        ..P
    },
    Proc {
        pid: 940,
        name: "syncd",
        cpu: Some(1.2),
        path: Some("/usr/libexec/syncd"),
        threads: 4,
        megabytes: 22,
        top_share: 0.0,
        qos: QosClass::Background,
        nice: 5,
        network: 310.0,
        ..P
    },
    Proc {
        pid: 2101,
        name: "Orbit",
        cpu: Some(14.0),
        path: Some("/Applications/Orbit.app/Contents/MacOS/Orbit"),
        threads: 42,
        megabytes: 612,
        top_share: 0.7,
        qos: QosClass::UserInteractive,
        app: Some(ORBIT),
        network: 42.0,
        ..P
    },
    Proc {
        pid: 2138,
        name: "Orbit Helper (GPU)",
        cpu: Some(9.0),
        threads: 18,
        megabytes: 240,
        top_share: 0.8,
        qos: QosClass::UserInteractive,
        gpu: 17.0,
        ..ORBIT_HELPER
    },
    Proc {
        pid: 2140,
        name: PINNED,
        cpu: Some(46.0),
        threads: 24,
        megabytes: 918,
        top_share: 0.9,
        qos: QosClass::UserInitiated,
        ..ORBIT_HELPER
    },
    Proc {
        pid: 2155,
        name: PINNED,
        cpu: Some(0.0),
        threads: 16,
        megabytes: 130,
        qos: QosClass::Utility,
        ..ORBIT_HELPER
    },
    Proc {
        pid: 3010,
        name: "Quill",
        cpu: Some(6.0),
        path: Some("/Applications/Quill.app/Contents/MacOS/Quill"),
        threads: 31,
        megabytes: 488,
        top_share: 0.6,
        qos: QosClass::UserInteractive,
        app: Some(QUILL),
        gpu: 2.5,
        ..P
    },
    Proc {
        pid: 3200,
        parent: 3010,
        name: "shell",
        cpu: Some(0.0),
        path: Some("/bin/shell"),
        threads: 1,
        megabytes: 6,
        ..BUILT
    },
    Proc {
        pid: 3305,
        parent: 3200,
        name: "build",
        cpu: Some(3.0),
        path: Some("/usr/local/bin/build"),
        threads: 12,
        megabytes: 74,
        age: 200,
        script: Some("build.py"),
        ..BUILT
    },
    Proc {
        pid: 3311,
        name: "compiler",
        cpu: Some(310.0),
        path: Some("/usr/local/bin/compiler"),
        threads: 16,
        megabytes: 1420,
        top_share: 0.62,
        age: 180,
        ..BUILT
    },
    Proc {
        pid: 3490,
        parent: 3200,
        name: "paused-job",
        cpu: Some(0.0),
        path: Some("/usr/local/bin/paused-job"),
        threads: 1,
        megabytes: 12,
        status: ProcessStatus::Stopped,
        ..BUILT
    },
    Proc {
        pid: 3502,
        name: "leftover",
        cpu: Some(0.0),
        threads: 0,
        megabytes: 0,
        status: ProcessStatus::Zombie,
        ..BUILT
    },
];

/// Ends in the last second, when the linker starts.
const PACKAGER: Proc = Proc {
    pid: 3400,
    name: "packager",
    cpu: Some(88.0),
    path: Some("/usr/local/bin/packager"),
    threads: 6,
    megabytes: 210,
    age: 60,
    ..BUILT
};

const LINKER: Proc = Proc {
    pid: 3611,
    name: "linker",
    cpu: Some(96.0),
    path: Some("/usr/local/bin/linker"),
    threads: 4,
    megabytes: 540,
    top_share: 0.95,
    ..BUILT
};

/// Five seconds, every forty.
const LINTER: Proc = Proc {
    name: "linter",
    cpu: Some(70.0),
    path: Some("/usr/local/bin/linter"),
    threads: 2,
    megabytes: 34,
    age: 0,
    ..BUILT
};

/// What a sample of the made-up Mac brings.
pub fn tick(second: i64) -> Tick {
    let snapshot = snapshot(second);
    let spike = Event {
        time_ms: snapshot.taken_at_ms,
        kind: EventKind::Spike,
        pid: Some(940),
        name: "syncd".into(),
        detail: "CPU 140% (60 s average 1%)".into(),
    };
    Tick {
        snapshot,
        events: (second == SPIKE).then_some(spike).into_iter().collect(),
        alerts: vec![],
        thermal: Some(ThermalState::Nominal),
        recording: None,
        insights: None,
    }
}

/// A window that has run for five minutes, as the pictures
/// show it.
pub fn filled() -> Model {
    let mut model = Model::default();
    model.change(|s| {
        s.sort = Column::CpuAvg;
        s.pinned.insert(PINNED.into());
    });
    model.reads = READS;
    model.topology = Some(topology());
    model.actions = Actions::new(Pretend::answering(false));
    (model.clock.is_12_hour, model.clock.month_first) = (true, true);
    // The last of them puts the rows in order.
    (-1..=LAST).for_each(|second| model.apply(tick(second), true));
    model
}

fn ago(seconds: i64) -> u64 {
    (NOW_MS - seconds * 1000) as u64
}

/// The same window, on another Mac.
pub fn refilled(model: &mut Model, change: impl Fn(&mut Snapshot, i64)) {
    model.history = Default::default();
    for second in 0..=LAST {
        let mut tick = tick(second);
        tick.events.clear();
        change(&mut tick.snapshot, second);
        model.apply(tick, true);
    }
}

pub fn battery() -> BatteryInfo {
    BatteryInfo {
        charge_pct: 64.0,
        state: BatteryState::Discharging,
        plugged_in: false,
        power_w: Some(-8.4),
        minutes_left: Some(161),
        cycles: Some(212),
        temp_c: Some(31.0),
        max_capacity_pct: Some(91.0),
    }
}

/// Almost empty, although it is plugged in.
pub fn weak_charger() -> BatteryInfo {
    BatteryInfo {
        charge_pct: 9.0,
        plugged_in: true,
        power_w: Some(-5.0),
        minutes_left: None,
        cycles: Some(940),
        temp_c: Some(36.0),
        max_capacity_pct: Some(78.0),
        ..battery()
    }
}

pub fn fail_drive(s: &mut Snapshot) {
    let drives = s.disk.iter_mut().flat_map(|d| &mut d.drives);
    for health in drives.filter_map(|d| d.health.as_mut()) {
        (health.warning, health.media_errors) = (true, 17);
        (health.used_pct, health.spare_pct) = (101, 3);
    }
}

/// Nothing that comes from IOReport.
pub fn without_sensors(s: &mut Snapshot) {
    s.power_status = SourceStatus::Unavailable {
        reason: "IOReport refused the subscription".into(),
    };
    (s.power, s.gpu, s.temps) = (None, None, None);
    s.fans.clear();
    for tier in &mut s.tiers {
        (tier.freq_mhz, tier.active_pct, tier.capacity_pct) = (None, None, None);
    }
    for cluster in &mut s.clusters {
        (cluster.freq_mhz, cluster.active_pct, cluster.capacity_pct) = (None, None, None);
    }
    for core in &mut s.cores {
        (core.freq_mhz, core.active_pct) = (None, None);
    }
}

/// An alert, and a recording that has ended.
pub fn with_marks(model: &mut Model) {
    model.recordings = vec![RecordingSpan {
        start_ms: ago(240),
        end_ms: Some(ago(160)),
    }];
    model.events.append([Event {
        time_ms: ago(30),
        kind: EventKind::Alert,
        pid: Some(3311),
        name: "comp*".into(),
        detail: "310% for 10 s".into(),
    }]);
}

/// Stands in for macOS: remembers what was asked of the made-up processes and
/// touches nothing.
pub struct Pretend {
    /// What the user answers; nothing shows them the real dialog.
    pub answer: Option<bool>,
    pub done: RefCell<Vec<String>>,
    pub questions: RefCell<Vec<Question>>,
    paused: RefCell<HashSet<i32>>,
    background: RefCell<HashSet<i32>>,
    ended: RefCell<HashSet<i32>>,
}

impl Default for Pretend {
    fn default() -> Self {
        let paused = PROCS.iter().filter(|p| p.status == ProcessStatus::Stopped);
        Self {
            answer: None,
            done: RefCell::default(),
            questions: RefCell::default(),
            paused: RefCell::new(paused.map(|p| p.pid).collect()),
            background: RefCell::default(),
            ended: RefCell::default(),
        }
    }
}

impl Pretend {
    /// With the real dialogs.
    pub fn asking() -> Rc<Self> {
        Rc::default()
    }

    pub fn answering(agrees: bool) -> Rc<Self> {
        Rc::new(Self {
            answer: Some(agrees),
            ..Self::default()
        })
    }

    fn note(&self, what: String) {
        self.done.borrow_mut().push(what);
    }
}

impl System for Rc<Pretend> {
    fn user(&self) -> u32 {
        501
    }

    fn identity(&self, pid: i32) -> Result<Identity, Refusal> {
        let everyone = PROCS.iter().chain([&LINKER]);
        let mut known = everyone.filter(|p| p.pid == pid);
        let known = known.next().ok_or(Refusal::Gone)?;
        if self.ended.borrow().contains(&pid) {
            return Err(Refusal::Gone);
        }
        let row = row(known, LAST);
        let background = if known.qos == QosClass::Background {
            Background::Chosen
        } else if self.background.borrow().contains(&pid) {
            Background::On
        } else {
            Background::Off
        };
        Ok(Identity {
            user: row.uid.ok_or(Refusal::NotYours)?,
            start_time_ms: row.start_time_ms.ok_or(Refusal::NotYours)?,
            state: State {
                is_paused: self.paused.borrow().contains(&pid),
                background,
            },
        })
    }

    fn is_app(&self, pid: i32) -> bool {
        [2101, 3010].contains(&pid)
    }

    fn is_main(&self, pid: i32, _: &str) -> bool {
        self.is_app(pid)
    }

    fn ask_to_quit(&self, pid: i32) -> bool {
        self.is_app(pid) && {
            self.note(format!("ask {pid}"));
            true
        }
    }

    fn send(&self, signal: Signal, pid: i32) -> Result<(), Refusal> {
        self.note(format!("{signal:?} {pid}"));
        match signal {
            Signal::Terminate | Signal::Kill => self.ended.borrow_mut().insert(pid),
            Signal::Stop => self.paused.borrow_mut().insert(pid),
            Signal::Continue => self.paused.borrow_mut().remove(&pid),
        };
        Ok(())
    }

    fn set_background(&self, pid: i32, on: bool) -> Result<(), Refusal> {
        self.note(format!("background {on} {pid}"));
        let mut background = self.background.borrow_mut();
        if on {
            background.insert(pid);
        } else {
            background.remove(&pid);
        }
        Ok(())
    }

    fn children(&self, pid: i32) -> Vec<i32> {
        let started = PROCS.iter().filter(|p| p.parent == pid);
        started.map(|p| p.pid).collect()
    }

    fn show(&self, question: Question, done: Box<dyn FnOnce(bool)>) {
        match self.answer {
            Some(answer) => {
                self.questions.borrow_mut().push(question);
                done(answer);
            }
            None => sys::ask(question, done),
        }
    }
}

/// What the settings show.
pub fn alert_rules() -> Vec<AlertRule> {
    let rules = [
        ("comp*", 300., 10., true),
        ("Orbit Helper*", 150., 60., true),
        ("syncd", 50., 120., false),
    ];
    let rule = |(name, threshold_pct, hold_seconds, enabled): (&str, _, _, _)| AlertRule {
        id: name.to_owned(),
        enabled,
        name_match: name.to_owned(),
        threshold_pct,
        hold_seconds,
        notify: false,
    };
    rules.map(rule).into()
}

/// A recorder that has run for a day.
pub fn recorder_status() -> AgentStatus {
    AgentStatus {
        state: AgentState::Recording,
        installed: true,
        program: Some("/metron".into()),
        program_exists: true,
        version: Some(env!("CARGO_PKG_VERSION").into()),
        error: None,
        power_error: None,
        history: "/history".into(),
        history_bytes: 48_300_000,
        first_record_ms: Some(NOW_MS as u64 - 86_400_000),
        last_record_ms: Some(NOW_MS as u64),
    }
}

/// One that was never turned on.
pub fn recorder_off() -> AgentStatus {
    AgentStatus {
        state: AgentState::Off,
        installed: false,
        program: None,
        program_exists: false,
        version: None,
        history_bytes: 0,
        first_record_ms: None,
        last_record_ms: None,
        ..recorder_status()
    }
}

/// What a pretended `metron agent` was asked to do.
pub type Asked = Arc<Mutex<Vec<String>>>;

/// Turns nothing on or off but itself.
pub fn recorder(status: AgentStatus) -> Recorder {
    recorder_noting(status, Asked::default())
}

pub fn recorder_noting(status: AgentStatus, asked: Asked) -> Recorder {
    let state = Mutex::new(status);
    let run = move |arguments: &[&str]| {
        let mut state = state.lock().expect("no test holds it");
        let command = arguments[1..].join(" ");
        match arguments[1] {
            "status" => return Ok(agent_json(&state)),
            "install" => (state.installed, state.state) = (true, AgentState::Recording),
            _ => (state.installed, state.state) = (false, AgentState::Off),
        }
        if command.contains("--delete-history") {
            (state.history_bytes, state.first_record_ms) = (0, None);
        }
        asked.lock().expect("no test holds it").push(command);
        Ok(String::new())
    };
    Recorder::new(Arc::new(run), AppLocation::Permanent)
}

fn agent_json(status: &AgentStatus) -> String {
    let state = match status.state {
        AgentState::Off => "off",
        AgentState::Recording => "recording",
        AgentState::Waiting => "waiting",
        AgentState::Stopped => "stopped",
    };
    serde_json::json!({
        "state": state,
        "installed": status.installed,
        "program": status.program,
        "program_exists": status.program_exists,
        "version": status.version,
        "error": status.error,
        "power_error": status.power_error,
        "history": status.history,
        "history_bytes": status.history_bytes,
        "first_record_ms": status.first_record_ms,
        "last_record_ms": status.last_record_ms,
    })
    .to_string()
}

/// What the inspector asks for.
pub const READS: Reads = Reads {
    signature,
    problem: |path| {
        path.ends_with("/build")
            .then(|| "a sealed resource is missing or invalid".into())
    },
    files: |pid, _| (pid > 1).then(open_files),
    arguments: |pid, _| (pid > 1).then(arguments),
    computer: || Computer {
        model: "Mac17,9".into(),
        system: "macOS 27.3".into(),
    },
};

pub fn topology() -> Topology {
    let tier = |name: &str, core_count, megabytes: u64, cluster_type: &str, cluster_ids| Tier {
        index: usize::from(name != "Super"),
        name: name.into(),
        core_count,
        l2_cache_bytes: megabytes << 20,
        cluster_type: Some(cluster_type.into()),
        cluster_ids,
    };
    Topology {
        chip: "Apple M5 Pro".into(),
        tiers: vec![
            tier("Super", 5, 16, "P", vec![2]),
            tier("Performance", 10, 8, "M", vec![0, 1]),
        ],
        cpus: (0..15)
            .map(|id| CpuInfo {
                logical_id: id,
                tier: usize::from(id < 10),
                cluster_id: id / 5,
            })
            .collect(),
        source: TopologySource::DeviceTree,
        note: None,
    }
}

/// Five minutes of totals.
pub fn insights() -> Insights {
    let row = |name: &str, cpu_seconds, peak_cpu_pct| InsightRow {
        name: name.into(),
        cpu_seconds,
        peak_cpu_pct,
        peak_time_ms: (peak_cpu_pct > 0.).then(|| ago(0)),
        ..InsightRow::default()
    };
    let mut rows = vec![
        row("Orbit", 41.715, 18.),
        row("Orbit Helper (GPU)", 27.085, 12.2),
        row("Orbit Helper (Renderer)", 137.675, 62.4),
        row("Quill", 17.955, 7.8),
        row("build", 9.075, 3.9),
        row("compiler", 924.075, 404.6),
        row("leftover", 0., 0.),
        row("linker", 1.005, 100.1),
        row("linter", 23.595, 91.),
        row("packager", 264.295, 120.),
        row("paused-job", 0., 0.),
        row("shell", 0., 0.),
        row("syncd", 10.585, 140.),
    ];
    // Megabytes held, read and written.
    let held = [
        (412, 31, 88),
        (264, 0, 0),
        (988, 4, 12),
        (215, 9, 40),
        (64, 3, 1),
        (2310, 1840, 6120),
        (12, 0, 0),
        (540, 310, 420),
        (96, 57, 2),
        (180, 720, 910),
        (48, 0, 0),
        (6, 0, 0),
        (22, 150, 33),
    ];
    for (row, (memory, read, written)) in rows.iter_mut().zip(held) {
        let megabytes = |m: u64| (m << 20) as f64;
        row.memory_bytes = Some(Mean {
            avg: megabytes(memory),
            max: megabytes(memory + memory / 5),
        });
        (row.read_bytes, row.written_bytes) = (read << 20, written << 20);
        match row.name.as_str() {
            "linker" => row.starts = 1,
            "linter" => (row.starts, row.exits) = (7, 7),
            "packager" => row.exits = 1,
            "syncd" => (row.spikes, row.last_spike_ms) = (1, Some(ago(LAST - SPIKE))),
            _ => {}
        }
    }
    Insights {
        since_ms: Some(ago(LAST)),
        rows: rows.into(),
    }
}

fn signature(path: &str) -> Option<Signature> {
    let signed = |signer, identifier: &str, is_hardened, is_sandboxed| Signature {
        signer,
        identifier: Some(identifier.into()),
        is_hardened,
        is_sandboxed,
    };
    let orbit = Signer::Developer("Orbit Software Ltd. (AB12CD34EF)".into());
    Some(match path.rsplit('/').next()? {
        "syncd" => Signature::new(Signer::Unsigned),
        "build" => signed(Signer::Unknown, "build", Some(false), false),
        "compiler" => signed(
            Signer::Unverified("Apple Inc.".into()),
            "com.example.fake",
            Some(false),
            false,
        ),
        "Orbit" => {
            let store = Signer::AppStore(Some("AB12CD34EF".into()));
            signed(store, "com.example.notes", Some(true), true)
        }
        name if name.starts_with("Orbit") => {
            signed(orbit, "com.example.orbit.helper", Some(true), true)
        }
        name if name.starts_with("Quill") => {
            let quill = Signer::Developer("Quill Labs (QU12LL34AB)".into());
            signed(quill, "com.example.quill", Some(true), false)
        }
        name => signed(Signer::Apple, &format!("com.apple.{name}"), None, false),
    })
}

fn arguments() -> Vec<String> {
    [
        "build",
        "--jobs=12",
        "--message",
        "a made-up command",
        "/src/quill/main.c",
    ]
    .map(Into::into)
    .into()
}

fn open_files() -> OpenFiles {
    let file = |path: &str, kind, writable, deleted| OpenFile {
        path: path.into(),
        kind,
        writable,
        deleted,
    };
    let caches = "/Users/alex/Library/Caches/Orbit";
    let long = "a-file-with-a-very-long-name-that-does-not-fit.swift";
    OpenFiles {
        files: vec![
            file(&format!("{caches}/index"), OpenFileKind::File, true, false),
            file(&format!("{caches}/old.tmp"), OpenFileKind::File, true, true),
            file(
                "/Users/alex/Projects/quill",
                OpenFileKind::WorkingFolder,
                false,
                false,
            ),
            file(
                &format!("/Users/alex/Projects/quill/{long}"),
                OpenFileKind::File,
                false,
                false,
            ),
            file("/Volumes/Backup", OpenFileKind::Folder, false, false),
            file("/dev/null", OpenFileKind::Device, true, false),
        ],
        sockets: 12,
        pipes: 3,
        others: 2,
    }
}

/// One event of every kind, oldest first.
pub fn events() -> Vec<Event> {
    use EventKind::*;
    let event = |seconds, kind, pid, name: &str, detail: &str| Event {
        time_ms: ago(seconds),
        kind,
        pid,
        name: name.into(),
        detail: detail.into(),
    };
    vec![
        event(272, Frontmost, Some(3010), "Quill", "is frontmost"),
        event(
            240,
            Recording,
            None,
            "Recording started",
            "metron-2026-01-15.csv",
        ),
        event(214, Started, Some(3311), "compiler", "alex · parent build"),
        event(
            188,
            Spike,
            Some(3311),
            "compiler",
            "CPU 310% (60 s average 12%)",
        ),
        event(
            160,
            Recording,
            None,
            "Recording saved",
            "80 rows · CPU average 34%",
        ),
        event(96, Alert, Some(3311), "comp*", "310% for 10 s"),
        event(71, Thermal, None, "Thermal state Fair", "was Nominal"),
        event(
            12,
            Exited,
            Some(3400),
            "packager",
            "ran 5 m 58 s · CPU time 5:15.00",
        ),
    ]
}

pub fn recording() -> Recording {
    Recording {
        files: vec!["/tmp/metron.csv".into(), "/tmp/metron-procs.csv".into()],
        summary: Summary {
            rows: 83,
            seconds: 83.0,
            ..Summary::default()
        },
        error: None,
    }
}

/// Smooth, repeatable movement around an average.
fn wave(average: f64, second: i64, phase: i64) -> f64 {
    let t = (second + phase * 17) as f64;
    (average * (1.0 + 0.25 * (t / 11.0).sin() + 0.12 * (t / 3.7).sin())).max(0.0)
}

fn row(p: &Proc, second: i64) -> ProcessRow {
    let own = p.cpu.is_some();
    let busy = p.cpu.is_some_and(|cpu| cpu > 0.0);
    let known = |v: f64| own.then_some(v);
    let while_busy = |v: f64| known(if busy { v } else { 0.0 });
    let spikes = p.name == "syncd" && (SPIKE..SPIKE + 5).contains(&second);
    let cpu = p.cpu.map(|average| {
        if spikes {
            140.0
        } else {
            wave(average, second, p.pid.into())
        }
    });
    let seconds = p.age as f64 * 0.2 + second as f64;
    let cpu_ns = p.cpu.map(|c| (c / 100.0 * seconds * 1e9).max(0.0) as u64);
    let (megabytes, threads) = (p.megabytes as f64, f64::from(p.threads));
    let mut row = ProcessRow {
        pid: p.pid,
        ppid: Some(p.parent),
        name: p.name.into(),
        uid: Some(if own { 501 } else { 0 }),
        user: Some(p.user.into()),
        start_time_ms: own.then_some((NOW_MS - (LAST + p.age) * 1000) as u64),
        path: p.path.map(Into::into),
        app_id: p.app,
        script: p.script.map(Into::into),
        status: own.then_some(p.status),
        threads: own.then_some(p.threads),
        cpu_pct: cpu,
        cpu_avg_pct: p.cpu,
        top_tier_cpu_pct: cpu.map(|c| c * p.top_share),
        cpu_time_ns: cpu_ns,
        top_tier_time_ns: cpu_ns.map(|ns| (ns as f64 * p.top_share) as u64),
        qos: own.then_some(p.qos),
        qos_times: own.then_some(QosTimes {
            user_initiated: 412_000_000_000,
            default: 96_500_000_000,
            utility: 38_200_000_000,
            background: 1_900_000_000,
            ..QosTimes::default()
        }),
        footprint_bytes: own.then_some(p.megabytes << 20),
        neural_bytes: own.then_some(if p.gpu > 10.0 { 38 << 20 } else { 0 }),
        // GPU use shows for everyone's processes, network only for your own.
        gpu_pct: Some(if p.name == "WindowServer" {
            4.2
        } else {
            wave(p.gpu, second, p.pid.into())
        }),
        net_in_per_s: known(wave(p.network * 1024.0, second, 1)),
        net_out_per_s: known(p.network * 102.0),
        disk_read: own.then_some(p.megabytes << 21),
        disk_written: own.then_some(p.megabytes << 19),
        disk_read_per_s: while_busy(megabytes * 1500.0),
        disk_written_per_s: while_busy(megabytes * 400.0),
        wakeups: own.then_some(u64::from(p.threads) * 5000),
        wakeups_per_s: while_busy(threads * 3.0),
        energy_nj: cpu_ns.map(|ns| ns * 2),
        power_w: cpu.map(|c| c * 0.021),
        nice: Some(p.nice),
        demoted: own.then_some(p.qos == QosClass::Background),
        restricted: !own,
        failed: vec![],
    };
    if !own {
        row.failed.push(FailedField {
            source: FieldSource::BsdInfo,
            errno: 1,
        });
    }
    if p.pid == LINKER.pid {
        row.start_time_ms = Some(NOW_MS as u64 - 400);
        row.cpu_time_ns = Some(380_000_000);
        row.top_tier_time_ns = Some(361_000_000);
    }
    row
}

fn snapshot(second: i64) -> Snapshot {
    let mut processes: Vec<ProcessRow> = PROCS.iter().map(|p| row(p, second)).collect();
    if second >= 40 && second % 40 < 5 {
        let pid = 4000 + (second / 40) as i32;
        processes.push(row(&Proc { pid, ..LINTER }, second));
    }
    let job = if second < LAST { PACKAGER } else { LINKER };
    processes.push(row(&job, second));

    let of_cluster = [
        wave(34.0, second, 2),
        wave(18.0, second, 3),
        wave(62.0, second, 1),
    ];
    let mhz = [2890u32, 2890, 4310];
    let core = |id: u32| {
        let cluster = id as usize / 5;
        let load = (of_cluster[cluster] * (0.6 + 0.2 * f64::from(id % 5))).min(100.0);
        CoreSample {
            logical_id: id,
            tier: usize::from(id < 10),
            cluster_id: id / 5,
            user_pct: load * 0.8,
            system_pct: load * 0.2,
            total_pct: load,
            freq_mhz: Some(mhz[cluster]),
            active_pct: Some(load),
        }
    };
    let cores: Vec<CoreSample> = (0..15).map(core).collect();
    let load = |ids: std::ops::Range<usize>| {
        let count = ids.len() as f64;
        cores[ids].iter().map(|c| c.total_pct).sum::<f64>() / count
    };
    let tier = |index, name: &str, core_count, cluster_ids: &[u32], load_pct| {
        let (now, most) = [(4310, 4608), (2890, 4380)][index];
        TierInfo {
            index,
            name: name.into(),
            core_count,
            cluster_ids: cluster_ids.to_vec(),
            load_pct,
            freq_mhz: Some(now),
            active_pct: Some(load_pct),
            max_freq_mhz: Some(most),
            capacity_pct: Some(load_pct * f64::from(now) / f64::from(most)),
        }
    };
    let clusters = (0..3usize).map(|c| {
        let (load, most) = (load(c * 5..c * 5 + 5), [4380.0, 4380.0, 4608.0][c]);
        ClusterSample {
            cluster_id: c as u32,
            tier: usize::from(c < 2),
            logical_ids: (c as u32 * 5..c as u32 * 5 + 5).collect(),
            load_pct: load,
            freq_mhz: Some(mhz[c]),
            active_pct: Some(load),
            capacity_pct: Some(load * f64::from(mhz[c]) / most),
        }
    });
    let app = |id, name: &str| AppInfo {
        id,
        name: name.into(),
        path: Some(format!("/Applications/{name}.app")),
    };
    let every_second = || UsageReading {
        status: SourceStatus::Available,
        interval_ms: Some(1000.0),
    };
    let total = load(0..15);
    let gb = 1u64 << 30;
    let mb = 1_048_576.0;
    Snapshot {
        taken_at_ms: (NOW_MS - (LAST - second) * 1000) as u64,
        interval_ms: 1000.0,
        chip: "Apple M5 Pro".into(),
        topology_source: TopologySource::DeviceTree,
        tiers: vec![
            tier(0, "Super", 5, &[2], load(10..15)),
            tier(1, "Performance", 10, &[0, 1], load(0..10)),
        ],
        clusters: clusters.collect(),
        power_status: SourceStatus::Available,
        power_note: None,
        power: Some(PowerInfo {
            cpu_w: Some(wave(11.4, second, 4)),
            cpu_source: CpuPowerSource::Measured,
            cpu_age_ms: 0,
            gpu_w: wave(1.9, second, 5),
            ane_w: 0.0,
            ram_w: 0.84,
            chip_w: wave(14.6, second, 4),
            system_w: Some(21.3),
        }),
        gpu: Some(GpuInfo {
            freq_mhz: Some(712),
            active_pct: wave(23.0, second, 5),
        }),
        temps: Some(Temps {
            cpu_c: Some(61.0),
            gpu_c: Some(54.0),
        }),
        fans: vec![FanInfo {
            name: "Fan 1".into(),
            rpm: 1204,
            max_rpm: Some(4900),
        }],
        memory: Some(MemoryInfo {
            ram_total: 48 * gb,
            ram_used: 31 * gb,
            swap_total: 4 * gb,
            swap_used: gb,
            pressure_pct: Some(wave(38.0, second, 6) as u8),
        }),
        network: Some(NetworkInfo {
            in_per_s: wave(380.0 * 1024.0, second, 1),
            out_per_s: wave(46.0 * 1024.0, second, 7),
            vpn_in_per_s: 12.0 * 1024.0,
            vpn_out_per_s: 3.0 * 1024.0,
        }),
        disk: Some(DiskInfo {
            read_per_s: wave(4.1 * mb, second, 8),
            written_per_s: wave(1.3 * mb, second, 9),
            drives: vec![DriveInfo {
                name: "Made-up SSD".into(),
                internal: true,
                health: Some(DriveHealth {
                    warning: false,
                    temp_c: Some(44.0),
                    used_pct: 2,
                    spare_pct: 100,
                    written_bytes: 18_200_000_000_000,
                    media_errors: 0,
                }),
            }],
        }),
        battery: None,
        process_gpu: Some(every_second()),
        process_network: Some(every_second()),
        apps: vec![app(ORBIT, "Orbit"), app(QUILL, "Quill")],
        cpu_user_pct: total * 0.8,
        cpu_system_pct: total * 0.2,
        cpu_total_pct: total,
        process_count: processes.len(),
        thread_count: 214,
        restricted_count: 3,
        load_avg: Some([4.21, 3.87, 3.02]),
        boot_time_ms: Some((NOW_MS - 266_400_000) as u64),
        processes,
        cores,
    }
}
