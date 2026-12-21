//! All macOS FFI lives here. Everything outside `sys/` is safe Rust.
//!
//! Every call in this module is read-only: it reads counters and never
//! changes priority, QoS, affinity or anything else.

mod iokit;
mod libproc;
mod mach;
mod macmon;
mod sysctl;
mod thermal;
mod time;
mod users;

pub(crate) use macmon::MacmonWorker;
pub(crate) use thermal::thermal_state;

use std::collections::HashMap;

use crate::Result;
use crate::raw::{RawBsdInfo, RawProcess, RawSample, RawTopologyInput};

pub(crate) fn read_topology_input() -> Result<RawTopologyInput> {
    Ok(RawTopologyInput {
        chip: sysctl::string("machdep.cpu.brand_string").unwrap_or_else(|_| "Unknown".into()),
        perf_levels: sysctl::read_perf_levels()?,
        cpu_nodes: iokit::read_cpu_nodes(),
    })
}

/// Stateful collector: owns caches (uid -> user name, pid -> path, Mach
/// timebase, boot time) that don't belong in a raw sample.
pub(crate) struct Collector {
    users: users::UserCache,
    paths: PathCache,
    timebase: time::Timebase,
    boot_time_ms: Option<u64>,
}

/// `proc_pidpath` results by pid, so each process costs one call in its
/// life rather than one per tick. An entry is reused while the start time
/// and name still match; a new name means the process `exec`ed.
#[derive(Default)]
struct PathCache {
    entries: HashMap<i32, PathEntry>,
}

struct PathEntry {
    start_time_us: Option<u64>,
    name: String,
    path: Option<String>,
}

impl PathCache {
    fn path(&mut self, pid: i32, bsd: Option<&RawBsdInfo>) -> Option<String> {
        let start_time_us = bsd.and_then(|b| b.start_time_us);
        let name = bsd.map_or("", |b| b.name.as_str());
        if let Some(e) = self.entries.get(&pid)
            && e.start_time_us == start_time_us
            && e.name == name
        {
            return e.path.clone();
        }
        let path = libproc::path(pid);
        self.entries.insert(
            pid,
            PathEntry {
                start_time_us,
                name: name.to_owned(),
                path: path.clone(),
            },
        );
        path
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
            paths: PathCache::default(),
            timebase: time::Timebase::read(),
            boot_time_ms: sysctl::boot_time_ms(),
        }
    }

    pub(crate) fn collect(&mut self) -> Result<RawSample> {
        let monotonic_ns = time::monotonic_ns(&self.timebase);
        let taken_at_ms = time::wall_clock_ms();
        let cores = mach::read_core_ticks()?;
        let pids = libproc::list_all_pids()?;
        self.paths.retain(&pids);

        let mut processes = Vec::with_capacity(pids.len());
        for &pid in &pids {
            let bsd = libproc::bsd_info(pid);
            // The process exited between listing and reading: skip it.
            if bsd.as_ref().err() == Some(&libc::ESRCH) {
                continue;
            }
            let bsd_fallback = match bsd {
                Ok(_) => None,
                Err(_) => libproc::short_bsd_info(pid),
            };
            let info = bsd.as_ref().ok().or(bsd_fallback.as_ref());
            let user = info.and_then(|b| self.users.name(b.uid));
            let path = self.paths.path(pid, info);
            processes.push(RawProcess {
                pid,
                bsd,
                bsd_fallback,
                task: libproc::task_info(pid, &self.timebase),
                rusage: libproc::rusage(pid, &self.timebase),
                darwin_bg: libproc::darwin_bg(pid),
                user,
                path,
            });
        }

        Ok(RawSample {
            taken_at_ms,
            monotonic_ns,
            cores,
            processes,
            load_avg: sysctl::load_avg(),
            boot_time_ms: self.boot_time_ms,
        })
    }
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
