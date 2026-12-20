//! All macOS FFI lives here. Everything outside `sys/` is safe Rust.
//!
//! Every call in this module is read-only: it reads counters and never
//! changes priority, QoS, affinity or anything else.

mod iokit;
mod libproc;
mod mach;
mod macmon;
mod sysctl;
mod time;
mod users;

pub(crate) use macmon::MacmonWorker;

use crate::Result;
use crate::raw::{RawProcess, RawSample, RawTopologyInput};

pub(crate) fn read_topology_input() -> Result<RawTopologyInput> {
    Ok(RawTopologyInput {
        chip: sysctl::string("machdep.cpu.brand_string").unwrap_or_else(|_| "Unknown".into()),
        perf_levels: sysctl::read_perf_levels()?,
        cpu_nodes: iokit::read_cpu_nodes(),
    })
}

/// Stateful collector: owns caches (uid -> user name, Mach timebase) that
/// don't belong in a raw sample.
pub(crate) struct Collector {
    users: users::UserCache,
    timebase: time::Timebase,
}

impl Collector {
    pub(crate) fn new() -> Self {
        Self {
            users: users::UserCache::default(),
            timebase: time::Timebase::read(),
        }
    }

    pub(crate) fn collect(&mut self) -> Result<RawSample> {
        let monotonic_ns = time::monotonic_ns(&self.timebase);
        let taken_at_ms = time::wall_clock_ms();
        let cores = mach::read_core_ticks()?;
        let pids = libproc::list_all_pids()?;

        let mut processes = Vec::with_capacity(pids.len());
        for pid in pids {
            let bsd = libproc::bsd_info(pid);
            // The process exited between listing and reading: skip it.
            if bsd.as_ref().err() == Some(&libc::ESRCH) {
                continue;
            }
            let bsd_fallback = match bsd {
                Ok(_) => None,
                Err(_) => libproc::short_bsd_info(pid),
            };
            let user = bsd
                .as_ref()
                .ok()
                .or(bsd_fallback.as_ref())
                .and_then(|b| self.users.name(b.uid));
            processes.push(RawProcess {
                pid,
                bsd,
                bsd_fallback,
                task: libproc::task_info(pid, &self.timebase),
                rusage: libproc::rusage(pid, &self.timebase),
                darwin_bg: libproc::darwin_bg(pid),
                user,
            });
        }

        Ok(RawSample {
            taken_at_ms,
            monotonic_ns,
            cores,
            processes,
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
