//! What macOS does to other processes. Whether it may is decided in
//! `actions.rs`, which is the only caller.

use std::ffi::c_int;
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::time::Duration;

use libc::{pid_t, proc_bsdinfo};
use objc2_app_kit::NSRunningApplication;

use super::alert;
use crate::actions::{Background, Identity, Question, Refusal, Signal, State, System};
use crate::sampling::now_ms;

/// From Apple's `sys/proc_info.h`; libc hasn't got it.
const PROC_PPID_ONLY: u32 = 6;
/// PROC_FLAG_DARWINBG and PROC_FLAG_EXT_DARWINBG: only Apple's open-source
/// headers have them.
const CHOSE_BACKGROUND: u32 = 0x8000;
const PUT_IN_BACKGROUND: u32 = 0x1_0000;

/// The processes of this Mac.
pub struct Processes;

fn signal(pid: i32, signal: c_int) -> Result<(), Refusal> {
    // SAFETY: plain numbers.
    match unsafe { libc::kill(pid, signal) } {
        0 => Ok(()),
        _ => Err(failure()),
    }
}

/// Why the last call failed.
fn failure() -> Refusal {
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Refusal::Gone,
        Some(code) => {
            // Without Rust's "(os error 1)".
            let text = error.to_string();
            let end = format!(" (os error {code})");
            Refusal::Failed(text.strip_suffix(&end).unwrap_or(&text).to_owned())
        }
        None => Refusal::Failed(error.to_string()),
    }
}

fn app(pid: i32) -> Option<objc2::rc::Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

/// So long after its start a process may still become another program.
const YOUNG_MS: u64 = 1000;
/// In milliseconds; the longest seen was 12.
const SETTLED: u32 = 25;

impl Processes {
    /// A process normally stands still at once. But while it turns into
    /// another program (`exec`), as most do right after their start, macOS
    /// loses the signal, or says that it stands still and lets it go on
    /// some milliseconds later. So a young one has to stand still for a while.
    fn stop(&self, pid: i32) -> Result<(), Refusal> {
        let is_young = now_ms().saturating_sub(self.identity(pid)?.start_time_ms) < YOUNG_MS;
        let enough = if is_young { SETTLED } else { 1 };
        let mut still = 0;
        for _ in 0..SETTLED * 8 {
            if self.identity(pid)?.state.is_paused {
                still += 1;
            } else {
                signal(pid, libc::SIGSTOP)?;
                still = u32::from(self.identity(pid)?.state.is_paused);
            }
            if still >= enough {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
}

impl System for Processes {
    fn user(&self) -> u32 {
        // SAFETY: it takes nothing and can't fail.
        unsafe { libc::getuid() }
    }

    fn identity(&self, pid: i32) -> Result<Identity, Refusal> {
        let mut info = MaybeUninit::<proc_bsdinfo>::uninit();
        let size = size_of::<proc_bsdinfo>() as c_int;
        // SAFETY: the buffer is as large as said.
        let written = unsafe {
            let buffer = info.as_mut_ptr().cast();
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, buffer, size)
        };
        if written != size {
            let is_refused = io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
            return Err(if is_refused {
                Refusal::NotYours
            } else {
                Refusal::Gone
            });
        }
        // SAFETY: macOS has filled all of it.
        let info = unsafe { info.assume_init() };
        let background = if info.pbi_flags & PUT_IN_BACKGROUND != 0 {
            Background::On
        } else if info.pbi_flags & CHOSE_BACKGROUND != 0 {
            Background::Chosen
        } else {
            Background::Off
        };
        Ok(Identity {
            user: info.pbi_uid,
            start_time_ms: (info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec) / 1000,
            state: State {
                is_paused: info.pbi_status == libc::SSTOP,
                background,
            },
        })
    }

    fn is_app(&self, pid: i32) -> bool {
        app(pid).is_some()
    }

    fn is_main(&self, pid: i32, bundle: &str) -> bool {
        let path = app(pid).and_then(|app| app.bundleURL()?.path());
        path.is_some_and(|path| path.to_string() == bundle)
    }

    fn ask_to_quit(&self, pid: i32) -> bool {
        app(pid).is_some_and(|app| app.terminate())
    }

    fn send(&self, kind: Signal, pid: i32) -> Result<(), Refusal> {
        // `actions.rs` never asks for these, but they would mean whole
        // groups of processes, and 1 is launchd.
        if pid <= 1 {
            return Err(Refusal::NotYours);
        }
        match kind {
            Signal::Terminate => signal(pid, libc::SIGTERM),
            Signal::Kill => signal(pid, libc::SIGKILL),
            Signal::Stop => self.stop(pid),
            Signal::Continue => signal(pid, libc::SIGCONT),
        }
    }

    fn set_background(&self, pid: i32, on: bool) -> Result<(), Refusal> {
        // 0 would mean Metron itself.
        let who = u32::try_from(pid).ok().filter(|pid| *pid > 1);
        let who = who.ok_or(Refusal::NotYours)?;
        let wanted = if on { libc::PRIO_DARWIN_BG } else { 0 };
        // SAFETY: plain numbers.
        match unsafe { libc::setpriority(libc::PRIO_DARWIN_PROCESS, who, wanted) } {
            0 => Ok(()),
            _ => Err(failure()),
        }
    }

    fn children(&self, pid: i32) -> Vec<i32> {
        let Ok(parent) = u32::try_from(pid) else {
            return vec![];
        };
        // SAFETY: without a buffer it only says how much room it wants.
        let wanted =
            unsafe { libc::proc_listpids(PROC_PPID_ONLY, parent, std::ptr::null_mut(), 0) };
        let Ok(wanted) = usize::try_from(wanted) else {
            return vec![];
        };
        // Room for some that start meanwhile.
        let mut pids: Vec<pid_t> = vec![0; wanted / size_of::<pid_t>() + 16];
        let bytes = size_of_val(pids.as_slice()) as c_int;
        // SAFETY: the buffer is as large as said.
        let written =
            unsafe { libc::proc_listpids(PROC_PPID_ONLY, parent, pids.as_mut_ptr().cast(), bytes) };
        pids.truncate(usize::try_from(written).unwrap_or(0) / size_of::<pid_t>());
        pids
    }

    fn show(&self, question: Question, done: Box<dyn FnOnce(bool)>) {
        alert::ask(question, done);
    }
}
