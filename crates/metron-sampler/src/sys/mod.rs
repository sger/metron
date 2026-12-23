//! All macOS FFI lives here. Everything outside `sys/` is safe Rust.
//!
//! Every call in this module is read-only: it reads counters and never
//! changes priority, QoS, affinity or anything else.

mod battery;
mod boots;
mod disk;
mod gpu;
mod interfaces;
mod iokit;
mod libproc;
mod mach;
mod macmon;
mod memory;
mod network;
mod sysctl;
mod thermal;
mod time;
mod users;

pub(crate) use boots::boots;
pub(crate) use gpu::GpuClients;
pub(crate) use macmon::power_source;
pub(crate) use network::NetworkClients;
pub(crate) use thermal::thermal_state;
pub(crate) use time::asleep_ms;

use std::collections::HashMap;
use std::time::Duration;

use crate::Result;
use crate::kept::Kept;
use crate::raw::{
    RawBattery, RawBsdInfo, RawOrigin, RawProcess, RawRusage, RawSample, RawSystem,
    RawTopologyInput,
};
use crate::script::{is_interpreter, script_name};

pub(crate) fn read_topology_input() -> Result<RawTopologyInput> {
    Ok(RawTopologyInput {
        chip: sysctl::string("machdep.cpu.brand_string").unwrap_or_else(|_| "Unknown".into()),
        perf_levels: sysctl::read_perf_levels()?,
        cpu_nodes: iokit::read_cpu_nodes(),
    })
}

/// Charge changes slowly, and reading it is what costs the battery most.
const BATTERY_EVERY: Duration = Duration::from_secs(30);

/// How long the details of a process that doesn't run are repeated.
const DETAILS_EVERY: Duration = Duration::from_secs(10);

/// Stateful collector: owns caches (uid -> user name, pid -> path and
/// origin, Mach timebase, boot time) that don't belong in a raw sample.
pub(crate) struct Collector {
    users: users::UserCache,
    programs: ProgramCache,
    drives: disk::Drives,
    interfaces: interfaces::Interfaces,
    /// The last reading and when it was taken.
    battery: Option<(u64, Option<RawBattery>)>,
    timebase: time::Timebase,
    boot_time_ms: Option<u64>,
}

/// What stays the same for a process's whole life, so it costs these calls
/// once rather than on every tick. An entry is reused while the start time,
/// owner and name still match; a new name means the process `exec`ed.
#[derive(Default)]
struct ProgramCache {
    entries: HashMap<i32, Program>,
}

struct Program {
    start_time_us: Option<u64>,
    uid: u32,
    /// As the kernel gives it, maybe cut off.
    kernel_name: String,
    name: String,
    path: Option<String>,
    origin: RawOrigin,
    /// It belongs to someone else and answered everything with EPERM. Asking
    /// again gets the same answer.
    refused: bool,
    /// Its CPU time and the details that belong to it.
    details: Kept<(u64, RawRusage)>,
}

impl ProgramCache {
    fn program(&mut self, pid: i32, bsd: &RawBsdInfo) -> &mut Program {
        let known = self.entries.get(&pid).is_some_and(|e| {
            e.start_time_us == bsd.start_time_us && e.uid == bsd.uid && e.kernel_name == bsd.name
        });
        if !known {
            let path = libproc::path(pid);
            let name = libproc::full_name(&bsd.name, path.as_deref());
            let origin = RawOrigin {
                coalition: libproc::coalition(pid),
                responsible_pid: libproc::responsible_pid(pid),
                script: is_interpreter(&name)
                    .then(|| script_name(&libproc::arguments(pid)?))
                    .flatten(),
            };
            let program = Program {
                start_time_us: bsd.start_time_us,
                uid: bsd.uid,
                kernel_name: bsd.name.clone(),
                name,
                path,
                origin,
                refused: false,
                details: Kept::new(DETAILS_EVERY),
            };
            self.entries.insert(pid, program);
        }
        self.entries.get_mut(&pid).expect("inserted above")
    }

    /// Who the process is, if it refused everything the last time and is
    /// still the same one.
    fn refused(&self, pid: i32) -> Option<RawBsdInfo> {
        let known = self.entries.get(&pid).filter(|e| e.refused)?;
        let info = libproc::short_bsd_info(pid)?;
        (info.uid == known.uid && info.name == known.kernel_name).then_some(info)
    }

    /// The details of a process that hasn't run since they were read. They
    /// can only have changed a little: disk writes that were still going on,
    /// memory that macOS took away.
    fn unchanged(&self, pid: i32, bsd: &RawBsdInfo, cpu_ns: u64, now_ns: u64) -> Option<RawRusage> {
        let known = self.entries.get(&pid)?;
        let (then_ns, details) = known.details.get()?;
        let is_same = known.start_time_us == bsd.start_time_us && *then_ns == cpu_ns;
        (is_same && !known.details.is_due(now_ns)).then(|| details.clone())
    }

    /// Forget pids that are gone.
    fn retain(&mut self, live: &[i32]) {
        if self.entries.len() > live.len() {
            let live: std::collections::HashSet<i32> = live.iter().copied().collect();
            self.entries.retain(|pid, _| live.contains(pid));
        }
    }
}

impl Collector {
    pub(crate) fn new() -> Self {
        Self {
            users: users::UserCache::default(),
            programs: ProgramCache::default(),
            drives: disk::Drives::new(),
            interfaces: interfaces::Interfaces::default(),
            battery: None,
            timebase: time::Timebase::read(),
            boot_time_ms: sysctl::boot_time_ms(),
        }
    }

    pub(crate) fn collect(&mut self) -> Result<RawSample> {
        let monotonic_ns = time::monotonic_ns(&self.timebase);
        let taken_at_ms = time::wall_clock_ms();
        let cores = mach::read_core_ticks()?;
        let pids = libproc::list_all_pids()?;
        self.programs.retain(&pids);

        let mut processes = Vec::with_capacity(pids.len());
        for &pid in &pids {
            processes.extend(self.process(pid, monotonic_ns));
        }

        Ok(RawSample {
            taken_at_ms,
            monotonic_ns,
            cores,
            processes,
            load_avg: sysctl::load_avg(),
            boot_time_ms: self.boot_time_ms,
            system: RawSystem {
                interfaces: self.interfaces.read(),
                drives: Some(self.drives.read()),
                battery: self.battery(monotonic_ns),
                memory: memory::read(),
            },
        })
    }

    /// `None` when it ended between listing and reading.
    fn process(&mut self, pid: i32, now_ns: u64) -> Option<RawProcess> {
        let mut fresh = None;
        let (bsd, bsd_fallback, task, rusage, darwin_bg);
        if let Some(info) = self.programs.refused(pid) {
            bsd = Err(libc::EPERM);
            bsd_fallback = Some(info);
            task = Err(libc::EPERM);
            rusage = Err(libc::EPERM);
            darwin_bg = Err(libc::EPERM);
        } else {
            let who;
            (who, task) = match libproc::all_info(pid, &self.timebase) {
                Ok((who, task)) => (Ok(who), Ok(task)),
                Err(_) => (
                    libproc::bsd_info(pid),
                    libproc::task_info(pid, &self.timebase),
                ),
            };
            (bsd, darwin_bg) = match who {
                Ok((bsd, background)) => (Ok(bsd), Ok(background)),
                Err(e) => (Err(e), Err(e)),
            };
            if bsd.as_ref().err() == Some(&libc::ESRCH) {
                return None;
            }
            bsd_fallback = match bsd {
                Ok(_) => None,
                Err(_) => libproc::short_bsd_info(pid),
            };
            let cpu_ns = task.as_ref().ok().map(|t| t.user_ns + t.system_ns);
            let unchanged = match (&bsd, cpu_ns) {
                (Ok(bsd), Some(cpu_ns)) => self.programs.unchanged(pid, bsd, cpu_ns, now_ns),
                _ => None,
            };
            rusage = match unchanged {
                Some(details) => Ok(details),
                None => {
                    let details = libproc::rusage(pid, &self.timebase);
                    fresh = cpu_ns.zip(details.as_ref().ok().cloned());
                    details
                }
            };
        }
        let refused = [
            bsd.as_ref().err(),
            task.as_ref().err(),
            rusage.as_ref().err(),
            darwin_bg.as_ref().err(),
        ] == [Some(&libc::EPERM); 4];
        let mut p = RawProcess {
            pid,
            bsd,
            bsd_fallback,
            task,
            rusage,
            darwin_bg,
            user: None,
            path: None,
            origin: RawOrigin::default(),
        };
        let Some(info) = p.bsd.as_mut().ok().or(p.bsd_fallback.as_mut()) else {
            p.path = libproc::path(pid);
            return Some(p);
        };
        let program = self.programs.program(pid, info);
        program.refused = refused;
        if let Some(details) = fresh {
            program.details.keep(details, now_ns);
        }
        info.name.clone_from(&program.name);
        p.user = self.users.name(info.uid);
        p.path.clone_from(&program.path);
        p.origin.clone_from(&program.origin);
        Some(p)
    }

    fn battery(&mut self, now_ns: u64) -> Option<RawBattery> {
        let (read_ns, battery) = self
            .battery
            .get_or_insert_with(|| (now_ns, battery::read()));
        // Without a battery there never will be one.
        let installed = battery.as_ref().is_some_and(|b| b.installed);
        if installed && now_ns.saturating_sub(*read_ns) >= BATTERY_EVERY.as_nanos() as u64 {
            (*read_ns, *battery) = (now_ns, battery::read());
        }
        battery.clone()
    }
}

/// The clock of [`RawSample::monotonic_ns`].
pub(crate) fn now_ns() -> u64 {
    time::monotonic_ns(&time::Timebase::read())
}

/// See [`crate::command_line`].
pub(crate) fn command_line(pid: i32, start_time_ms: u64) -> Option<Vec<String>> {
    let args = libproc::command_line(pid, usize::MAX)?;
    is_still(pid, start_time_ms).then_some(args)
}

/// See [`crate::open_files`].
pub(crate) fn open_files(pid: i32, start_time_ms: u64) -> Option<crate::OpenFiles> {
    let open = crate::OpenFiles::new(libproc::descriptors(pid)?, libproc::working_folder(pid));
    is_still(pid, start_time_ms).then_some(open)
}

/// Whether the PID belongs to the process that started then. Ask after
/// reading: then the reading was of that process.
fn is_still(pid: i32, start_time_ms: u64) -> bool {
    let info = libproc::bsd_info(pid).ok();
    info.and_then(|(bsd, _)| bsd.start_time_us)
        .is_some_and(|us| us / 1000 == start_time_ms)
}

/// The real uid of this process.
pub(crate) fn current_uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// The calling thread's current `errno`.
fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads this test's own process, which certainly has details.
    #[test]
    fn details_are_repeated_only_while_nothing_ran() {
        let timebase = time::Timebase::read();
        let pid = std::process::id() as i32;
        let (bsd, _) = libproc::bsd_info(pid).unwrap();
        let details = libproc::rusage(pid, &timebase).unwrap();
        let mut programs = ProgramCache::default();
        assert_eq!(programs.unchanged(pid, &bsd, 7, 0), None, "never read");

        let second = 1_000_000_000;
        let program = programs.program(pid, &bsd);
        program.details.keep((7, details.clone()), 0);
        let again = programs.unchanged(pid, &bsd, 7, 5 * second);
        assert_eq!(again, Some(details));
        assert_eq!(programs.unchanged(pid, &bsd, 8, 5 * second), None, "it ran");
        assert_eq!(programs.unchanged(pid, &bsd, 7, 10 * second), None, "old");
        let another = RawBsdInfo {
            start_time_us: Some(1),
            ..bsd
        };
        assert_eq!(programs.unchanged(pid, &another, 7, 5 * second), None);
    }
}
