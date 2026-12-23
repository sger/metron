//! Quitting, pausing and Background Mode, against processes these tests
//! start themselves.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use metron_model::EventKind;
use metron_sampler::{AppInfo, ProcessRow, Snapshot};
use metron_view::list::{app_row_id, arrange};
use metron_view::{Arrangement, Layout, Query, Scope};

use super::{
    Actions, Background, Helper, Identity, Offer, Question, Refusal, Signal, State, System, Target,
    confirmation, is_part_of_macos, own_pid,
};
use crate::demo::{LAST, tick};
use crate::feed::Tick;
use crate::model::Model;
use crate::sys::Processes;

/// The real ones, but with nobody to answer, and with a main process of the
/// test's choice.
struct Real {
    main: Option<i32>,
}

impl System for Real {
    fn user(&self) -> u32 {
        Processes.user()
    }
    fn identity(&self, pid: i32) -> Result<Identity, Refusal> {
        Processes.identity(pid)
    }
    fn is_app(&self, pid: i32) -> bool {
        Processes.is_app(pid)
    }
    fn is_main(&self, pid: i32, _: &str) -> bool {
        self.main == Some(pid)
    }
    fn ask_to_quit(&self, pid: i32) -> bool {
        Processes.ask_to_quit(pid)
    }
    fn send(&self, signal: Signal, pid: i32) -> Result<(), Refusal> {
        Processes.send(signal, pid)
    }
    fn set_background(&self, pid: i32, on: bool) -> Result<(), Refusal> {
        Processes.set_background(pid, on)
    }
    fn children(&self, pid: i32) -> Vec<i32> {
        Processes.children(pid)
    }
    fn show(&self, _: Question, _: Box<dyn FnOnce(bool)>) {
        panic!("a test shows no dialogs");
    }
}

fn real(main: Option<i32>) -> Actions {
    Actions::new(Real { main })
}

/// Something that would run for a minute. Ends with the test, also when that
/// fails.
struct Sleeper(Child);

impl Sleeper {
    fn new(script: &str) -> Self {
        let shell = Command::new("/bin/sh").args(["-c", script]).spawn();
        Self(shell.unwrap())
    }

    fn pid(&self) -> i32 {
        self.0.id() as i32
    }

    fn row(&self) -> ProcessRow {
        let start = Processes.identity(self.pid()).unwrap().start_time_ms;
        row(self.pid(), Some(start))
    }

    fn target(&self) -> Target {
        real(None).alone(&self.row()).unwrap()
    }

    fn state(&self) -> State {
        Processes.identity(self.pid()).unwrap().state
    }

    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }

    /// The signal that ended it.
    fn ended_by(&mut self) -> Option<i32> {
        self.0.wait().unwrap().signal()
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        // Only its own child, which can't be another process before `wait`.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn sleeper() -> Sleeper {
    Sleeper::new("exec sleep 60")
}

fn row(pid: i32, start_time_ms: Option<u64>) -> ProcessRow {
    let mut rows = tick(LAST).snapshot.processes.into_iter();
    ProcessRow {
        pid,
        start_time_ms,
        name: "sh".into(),
        uid: Some(Processes.user()),
        app_id: None,
        ..rows.find(|r| r.name == "Quill").unwrap()
    }
}

fn arranged(processes: Vec<ProcessRow>, apps: Vec<AppInfo>, layout: Layout) -> Arrangement {
    let snapshot = Snapshot {
        processes,
        apps,
        ..tick(LAST).snapshot
    };
    let query = Query {
        layout,
        scope: Scope::All,
        ..Query::default()
    };
    arrange(&Arc::new(snapshot), &[], &query, &Default::default())
}

fn send(signal: Signal, pid: i32) {
    Processes.send(signal, pid).unwrap();
}

const TERMINATED: Option<i32> = Some(15);
const KILLED: Option<i32> = Some(9);

#[test]
fn quit_asks_with_a_terminate_signal() {
    let mut process = sleeper();
    let target = process.target();
    assert!(!target.is_app);
    real(None).quit(&target, false).unwrap();
    assert_eq!(process.ended_by(), TERMINATED);
    // The PID is free now, and may be somebody else's any moment.
    assert_eq!(real(None).quit(&target, true), Err(Refusal::Gone));
}

#[test]
fn force_quit_does_not_ask() {
    let mut process = Sleeper::new("trap '' TERM; exec sleep 60");
    real(None).quit(&process.target(), true).unwrap();
    assert_eq!(process.ended_by(), KILLED);
}

/// The PID is in use again, by a process the user never saw.
#[test]
fn another_process_with_that_pid_is_spared() {
    let mut process = sleeper();
    let mut target = process.target();
    target.start_time_ms -= 1;
    let actions = real(None);
    assert_eq!(actions.quit(&target, true), Err(Refusal::Gone));
    assert_eq!(actions.pause(&target), Err(Refusal::Gone));
    assert_eq!(actions.set_background(&target, true), Err(Refusal::Gone));
    assert!(process.is_running() && process.state() == State::default());
    let offer = actions.offer(&Ok(target));
    assert_eq!(offer.pause_refusal, Some(Refusal::Gone));
}

#[test]
fn others_are_refused() {
    let actions = real(None);
    let refusal = |row: &ProcessRow| actions.alone(row).unwrap_err();
    assert_eq!(refusal(&row(own_pid(), Some(1))), Refusal::Metron);
    let of_root = ProcessRow {
        uid: Some(0),
        ..row(500, Some(1))
    };
    assert_eq!(refusal(&of_root), Refusal::NotYours);
    assert_eq!(refusal(&row(500, None)), Refusal::NotYours, "restricted");
    // `kill` takes most of these for whole groups of processes.
    for pid in [1, 0, -1, -500, own_pid()] {
        let why = if pid == own_pid() {
            Refusal::Metron
        } else {
            Refusal::NotYours
        };
        assert_eq!(refusal(&row(pid, Some(1))), why);
        let target = target(pid, "x", false);
        assert_eq!(actions.quit(&target, true), Err(why.clone()));
        assert_eq!(actions.quit(&target, false), Err(why.clone()));
        assert_eq!(actions.pause(&target), Err(why.clone()));
        assert_eq!(actions.resume(&target), Err(why.clone()));
        assert_eq!(actions.set_background(&target, true), Err(why.clone()));
        assert_eq!(actions.offer(&Ok(target)).refusal, Some(why));
    }
    for pid in [1, 0, -1] {
        assert_eq!(Processes.send(Signal::Kill, pid), Err(Refusal::NotYours));
        assert_eq!(Processes.set_background(pid, true), Err(Refusal::NotYours));
    }
    let launchd = Processes.identity(1);
    assert_eq!(launchd, Err(Refusal::NotYours));
}

#[test]
fn rows_without_a_process() {
    let model = crate::demo::filled();
    let refusal = |pid| model.actions.target(pid, &model.arrangement).unwrap_err();
    assert!(model.arrangement.is_exited(3400));
    assert_eq!(
        (refusal(3400), refusal(99_999)),
        (Refusal::Gone, Refusal::Gone)
    );
}

/// An app made of processes that sleep: its main one, a crash reporter that
/// runs on its own, and a program started from it. Only the paths are made
/// up: macOS kills copies of its own programs at once.
fn made_up_app() -> ([Sleeper; 3], Vec<ProcessRow>, AppInfo) {
    let paths = [
        "/Applications/Quitter.app/Contents/MacOS/Quitter",
        "/Applications/Quitter.app/Contents/Helpers/crash",
        "/usr/local/bin/build",
    ];
    let app = AppInfo {
        id: 7,
        name: "Quitter".into(),
        path: Some("/Applications/Quitter.app".into()),
    };
    let processes = paths.map(|_| sleeper());
    let rows = processes
        .iter()
        .zip(paths)
        .map(|(process, path)| ProcessRow {
            name: path.rsplit('/').next().unwrap().into(),
            path: Some(path.into()),
            app_id: Some(app.id),
            ..process.row()
        });
    let rows = rows.collect();
    (processes, rows, app)
}

/// Whether the user picks the app's row or its main process in the tree.
#[test]
fn force_quit_ends_the_whole_app() {
    for layout in [Layout::Apps, Layout::Tree] {
        let (mut processes, rows, app) = made_up_app();
        let [main, helper] = [rows[0].pid, rows[1].pid];
        let picked = if layout == Layout::Apps {
            app_row_id(app.id)
        } else {
            main
        };
        let list = arranged(rows, vec![app], layout);
        let actions = real(Some(main));
        let target = actions.target(picked, &list).unwrap();
        let helpers: Vec<i32> = target.helpers.iter().map(|h| h.pid).collect();
        assert_eq!(
            (target.pid, helpers, target.others),
            (main, vec![helper], 1)
        );

        // A helper alone is only itself.
        let alone = actions.target(helper, &list).unwrap();
        assert!(alone.helpers.is_empty() && alone.others == 0);

        assert!(processes.iter_mut().all(Sleeper::is_running));
        actions.quit(&target, true).unwrap();
        assert_eq!(processes[0].ended_by(), KILLED);
        assert_eq!(processes[1].ended_by(), KILLED);
        // Not part of the app, only started from it.
        assert!(processes[2].is_running());
    }
}

/// The app is gone, its crash reporter isn't.
#[test]
fn leftovers_can_be_quit() {
    let (mut processes, rows, app) = made_up_app();
    let actions = real(None);
    let row = app_row_id(app.id);
    let list = |rows: &[ProcessRow]| arranged(rows.to_vec(), vec![app.clone()], Layout::Apps);
    let left = actions.target(row, &list(&rows[1..])).unwrap();
    assert_eq!((left.pid, left.name.as_str()), (rows[1].pid, "Quitter"));
    assert_eq!((left.is_app, left.others), (false, 1));
    actions.quit(&left, false).unwrap();
    assert_eq!(processes[1].ended_by(), TERMINATED);
    assert!(processes[2].is_running());
    // Nothing of the app itself is left.
    let nothing = actions.target(row, &list(&rows[2..]));
    assert_eq!(nothing, Err(Refusal::NoMainProcess));
}

// Pausing

#[test]
fn pausing_and_resuming() {
    let mut process = sleeper();
    let (actions, target) = (real(None), process.target());
    assert_eq!(actions.offer(&Ok(target.clone())), Offer::default());
    actions.pause(&target).unwrap();
    assert!(process.state().is_paused && process.is_running());
    assert!(actions.offer(&Ok(target.clone())).state.is_paused);
    actions.resume(&target).unwrap();
    assert!(!process.state().is_paused);
}

/// It could never react, and Quit would seem to do nothing.
#[test]
fn quitting_what_is_paused_works() {
    let mut process = sleeper();
    let (actions, target) = (real(None), process.target());
    actions.pause(&target).unwrap();
    actions.quit(&target, false).unwrap();
    assert_eq!(process.ended_by(), TERMINATED);
}

#[test]
fn an_app_is_paused_with_its_helpers() {
    let (mut processes, rows, app) = made_up_app();
    let actions = real(Some(rows[0].pid));
    let row = app_row_id(app.id);
    let target = actions
        .target(row, &arranged(rows, vec![app], Layout::Apps))
        .unwrap();
    let paused = |processes: &[Sleeper; 3]| processes.each_ref().map(|p| p.state().is_paused);
    actions.pause(&target).unwrap();
    // What was only started from it goes on.
    assert_eq!(paused(&processes), [true, true, false]);
    actions.resume(&target).unwrap();
    assert_eq!(paused(&processes), [false; 3]);

    // The app is killed while it is paused: its helper must not stay behind.
    actions.pause(&target).unwrap();
    send(Signal::Kill, processes[0].pid());
    assert_eq!(processes[0].ended_by(), KILLED);
    assert!(actions.is_paused(&target));
    actions.resume(&target).unwrap();
    assert!(!processes[1].state().is_paused && !actions.is_paused(&target));
    assert_eq!(actions.resume(&target), Err(Refusal::Gone));
}

#[test]
fn macos_itself_is_never_paused() {
    let own = [
        "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder",
        "/usr/libexec/secd",
        "/usr/sbin/cfprefsd",
        "/System/Library/Frameworks/WebKit.framework/x",
        "/Library/Apple/System/Library/x",
    ];
    assert!(own.iter().all(|path| is_part_of_macos(Some(path))));
    assert!(is_part_of_macos(None));
    let others = [
        "/Applications/Orbit.app/Contents/MacOS/Orbit",
        "/usr/bin/make",
        "/bin/sleep",
        "/opt/homebrew/bin/node",
        "/System/Applications/Notes.app/Contents/MacOS/Notes",
        "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari",
    ];
    assert!(!others.iter().any(|path| is_part_of_macos(Some(path))));

    let process = sleeper();
    let actions = real(None);
    let target = Target {
        path: Some("/usr/libexec/something".into()),
        ..process.target()
    };
    assert_eq!(actions.pause(&target), Err(Refusal::PartOfMacos));
    assert!(!process.state().is_paused);
    let offer = actions.offer(&Ok(target.clone()));
    assert_eq!(offer.pause_refusal, Some(Refusal::PartOfMacos));
    assert_eq!(offer.refusal, None);
    // Something else stopped it: that can be undone.
    send(Signal::Stop, target.pid);
    assert_eq!(actions.offer(&Ok(target.clone())).pause_refusal, None);
    actions.resume(&target).unwrap();
    assert!(!process.state().is_paused);
}

// Background Mode

/// `script` prints lines and then waits.
fn talker(program: &str, args: &[&str], lines: usize) -> (Sleeper, Vec<String>) {
    let mut command = Command::new(program);
    command.args(args);
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut process = Sleeper(command.spawn().unwrap());
    let output = BufReader::new(process.0.stdout.take().unwrap());
    let said = output.lines().take(lines).map(Result::unwrap).collect();
    (process, said)
}

/// The children end when the test does: they wait for its input to close.
#[test]
fn background_mode_reaches_what_it_started() {
    // A shell that starts another one, which starts a third.
    let third = "echo $$; read _";
    let second = format!("echo $$; sh -c '{third}'; :");
    let first = format!("sh -c \"{}\"; :", second.replace('$', "\\$"));
    let (mut process, said) = talker("/bin/sh", &["-c", &first], 2);
    let children: Vec<i32> = said.iter().map(|pid| pid.parse().unwrap()).collect();
    let (actions, target) = (real(None), process.target());
    let all = [target.pid, children[0], children[1]];
    let background = || all.map(|pid| Processes.identity(pid).unwrap().state.background);
    actions.set_background(&target, true).unwrap();
    assert_eq!(background(), [Background::On; 3]);
    // Not Metron, whose child this is.
    let own = Processes.identity(own_pid()).unwrap();
    assert_eq!(own.state.background, Background::Off);
    actions.set_background(&target, false).unwrap();
    assert_eq!(background(), [Background::Off; 3]);
    let mut input = process.0.stdin.take().unwrap();
    input.write_all(b"\n").unwrap();
    process.0.wait().unwrap();
}

/// `taskpolicy -b` makes the program ask for it itself.
#[test]
fn what_a_process_chose_itself_stays() {
    let args = ["-b", "/bin/sh", "-c", "echo; read _"];
    let (process, _) = talker("/usr/sbin/taskpolicy", &args, 1);
    assert_eq!(process.state().background, Background::Chosen);
}

// From the app

/// A list with one process of ours in it.
fn show(row: &ProcessRow, model: &mut Model) {
    let mut snapshot = tick(LAST).snapshot;
    snapshot.apps.clear();
    snapshot.processes = vec![row.clone()];
    let tick = Tick {
        snapshot,
        events: vec![],
        alerts: vec![],
        thermal: None,
        recording: None,
        insights: None,
    };
    model.apply(tick, true);
}

fn model(process: &Sleeper) -> Model {
    let mut model = Model::default();
    model.actions = real(None);
    show(&process.row(), &mut model);
    model.select(Some(process.pid()));
    model
}

#[test]
fn the_model_remembers_what_it_paused() {
    let process = sleeper();
    let (row, pid) = (process.row(), process.pid());
    let mut model = model(&process);
    assert_eq!(model.offer(), Some(&Offer::default()));
    model.set_paused(pid, true, 1).unwrap();
    assert!(process.state().is_paused);
    assert!(model.offer().unwrap().state.is_paused);
    show(&row, &mut model);
    assert_eq!(model.paused().len(), 1);

    // Something else resumes it.
    send(Signal::Continue, pid);
    show(&row, &mut model);
    assert!(model.paused().is_empty() && !model.offer().unwrap().state.is_paused);

    model.set_paused(pid, true, 2).unwrap();
    model.resume_all(3);
    assert!(!process.state().is_paused && model.paused().is_empty());
    model.set_background(pid, true, 4).unwrap();
    assert_eq!(model.offer().unwrap().state.background, Background::On);
    model.set_background(pid, false, 5).unwrap();
    assert_eq!(process.state().background, Background::Off);

    let events = model.events.entries().iter().map(|e| &e.event);
    let events: Vec<_> = events.collect();
    let details: Vec<&str> = events.iter().map(|e| e.detail.as_str()).collect();
    let expected = [
        "you paused it",
        "you paused it",
        "you resumed it",
        "you turned Background Mode on",
        "you turned Background Mode off",
    ];
    assert_eq!(details, expected);
    let is_right = |e: &&metron_model::Event| e.kind == EventKind::Action && e.pid == Some(pid);
    assert!(events.iter().all(is_right));
}

/// macOS loses the signal while a program replaces itself, as these do right
/// after their start: each is paused at another moment of it.
#[test]
fn a_pause_always_works() {
    for round in 0..60 {
        let process = sleeper();
        let mut model = model(&process);
        std::thread::sleep(Duration::from_micros(round * 60));
        model.set_paused(process.pid(), true, 1).unwrap();
        assert_eq!(model.paused().len(), 1, "round {round}");
        std::thread::sleep(Duration::from_millis(3));
        assert!(process.state().is_paused, "round {round}");
        model.resume_all(2);
        assert!(!process.state().is_paused, "round {round}");
    }
}

#[test]
fn only_what_metron_paused_is_resumed() {
    let (process, other) = (sleeper(), sleeper());
    send(Signal::Stop, other.pid());
    let mut model = model(&process);
    model.set_paused(process.pid(), true, 1).unwrap();
    model.resume_all(2);
    assert!(!process.state().is_paused && other.state().is_paused);
}

fn target(pid: i32, name: &str, is_app: bool) -> Target {
    Target {
        pid,
        start_time_ms: 1,
        name: name.into(),
        is_app,
        helpers: vec![],
        others: 0,
        path: Some("/bin/x".into()),
    }
}

#[test]
fn the_question_says_what_happens() {
    let orbit = target(2101, "Orbit", true);
    let quit = confirmation(&orbit, false);
    assert_eq!(quit.title, "Quit “Orbit”?");
    assert_eq!(
        quit.text,
        "PID 2101. It may ask you to save your changes first."
    );
    assert_eq!(confirmation(&orbit, true).title, "Force “Orbit” to quit?");
    let text = |target: &Target| confirmation(target, false).text;
    assert!(text(&target(2101, "Orbit", false)).contains("may lose"));
    assert!(text(&target(2101, "loginwindow", true)).contains("logs you out"));

    let whole = |helpers: i32, others, force| {
        let helper = |i| Helper {
            pid: 3000 + i,
            start_time_ms: 1,
        };
        let whole = Target {
            helpers: (0..helpers).map(helper).collect(),
            others,
            ..orbit.clone()
        };
        let text = confirmation(&whole, force).text;
        text.splitn(3, ". ").nth(2).unwrap().to_owned()
    };
    assert_eq!(
        whole(3, 2, false),
        "5 other processes belong to it and normally end with it."
    );
    assert_eq!(
        whole(0, 1, false),
        "One other process belongs to it and normally ends with it."
    );
    assert_eq!(whole(3, 0, true), "Its 3 other processes are ended too.");
    assert_eq!(
        whole(1, 2, true),
        "Its other process is ended too. 2 more were started from it and may end with it."
    );
    assert_eq!(
        whole(1, 1, true),
        "Its other process is ended too. One more was started from it and may end with it."
    );
}
