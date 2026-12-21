//! Process table via libproc: `proc_listallpids`, `proc_pidinfo`,
//! `proc_pid_rusage`, plus `getpriority(PRIO_DARWIN_PROCESS)`.
//!
//! Each reader returns `Err(errno)` on its own, so a caller can tell exactly
//! which fields a restricted process is missing.

use std::mem;

use super::errno;
use super::time::Timebase;
use crate::raw::{QosTimes, RawBsdInfo, RawRusage, RawTaskInfo};
use crate::{Error, Result};

/// All pids currently on the system.
pub(super) fn list_all_pids() -> Result<Vec<i32>> {
    // SAFETY: a null buffer asks only for the current pid count.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n <= 0 {
        return Err(Error::ListPids(errno()));
    }
    // Leave headroom for processes spawned between the two calls.
    let mut pids = vec![0i32; n as usize + 256];
    let bytes = (pids.len() * mem::size_of::<i32>()) as libc::c_int;
    // SAFETY: `pids` has room for `bytes` bytes.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n <= 0 {
        return Err(Error::ListPids(errno()));
    }
    pids.truncate(n as usize);
    Ok(pids)
}

/// `proc_pidinfo` into a zeroed `T`; `Err(errno)` unless the full struct came back.
fn pidinfo<T>(pid: i32, flavor: libc::c_int) -> Result<T, i32> {
    // SAFETY: `T` is one of libc's plain-old-data proc_* structs, for which
    // all-zero bytes are a valid value.
    let mut info: T = unsafe { mem::zeroed() };
    let size = mem::size_of::<T>() as libc::c_int;
    // SAFETY: `info` is `size` writable bytes.
    let n = unsafe { libc::proc_pidinfo(pid, flavor, 0, (&mut info as *mut T).cast(), size) };
    if n == size {
        Ok(info)
    } else {
        let e = errno();
        Err(if e == 0 { libc::EPERM } else { e })
    }
}

fn c_chars(chars: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The executable's full path from `proc_pidpath`, if readable.
pub(super) fn path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` has PROC_PIDPATHINFO_MAXSIZE writable bytes.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// The executable's file name from `proc_pidpath`, if readable.
fn path_basename(pid: i32) -> Option<String> {
    path(pid).and_then(|p| p.rsplit('/').next().map(str::to_owned))
}

/// The kernel truncates names (16 bytes for `comm`, 32 for `name`). When a
/// name fills its buffer, use the executable path's file name instead, if it
/// starts with the truncated name.
fn full_name(pid: i32, name: String, limit: usize) -> String {
    if name.len() + 1 < limit {
        return name;
    }
    match path_basename(pid) {
        Some(base) if base.len() > name.len() && base.starts_with(&name) => base,
        _ => name,
    }
}

pub(super) fn bsd_info(pid: i32) -> Result<RawBsdInfo, i32> {
    let info: libc::proc_bsdinfo = pidinfo(pid, libc::PROC_PIDTBSDINFO)?;
    let name = c_chars(&info.pbi_name);
    let name = if name.is_empty() {
        full_name(pid, c_chars(&info.pbi_comm), libc::MAXCOMLEN)
    } else {
        full_name(pid, name, info.pbi_name.len())
    };
    Ok(RawBsdInfo {
        ppid: info.pbi_ppid as i32,
        uid: info.pbi_uid,
        name,
        nice: info.pbi_nice,
        start_time_us: Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec),
        status: Some(info.pbi_status),
    })
}

/// Fallback when `PROC_PIDTBSDINFO` is refused (other users' processes on
/// recent macOS): `PROC_PIDT_SHORTBSDINFO` for ppid/uid/comm and
/// `getpriority(PRIO_PROCESS)` for nice. No start time is available.
pub(super) fn short_bsd_info(pid: i32) -> Option<RawBsdInfo> {
    let info: libc::proc_bsdshortinfo = pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO).ok()?;
    Some(RawBsdInfo {
        ppid: info.pbsi_ppid as i32,
        uid: info.pbsi_uid,
        name: full_name(pid, c_chars(&info.pbsi_comm), libc::MAXCOMLEN),
        nice: checked_getpriority(libc::PRIO_PROCESS, pid).unwrap_or(0),
        start_time_us: None,
        status: Some(info.pbsi_status),
    })
}

pub(super) fn task_info(pid: i32, tb: &Timebase) -> Result<RawTaskInfo, i32> {
    let info: libc::proc_taskinfo = pidinfo(pid, libc::PROC_PIDTASKINFO)?;
    Ok(RawTaskInfo {
        threads: info.pti_threadnum.max(0) as u32,
        // On Apple Silicon these are Mach absolute units, not nanoseconds.
        user_ns: tb.to_ns(info.pti_total_user),
        system_ns: tb.to_ns(info.pti_total_system),
    })
}

const RUSAGE_INFO_V6: libc::c_int = 6;

/// `struct rusage_info_v6` from `<sys/resource.h>` (macOS 13+ SDK layout);
/// libc only goes up to v4.
#[repr(C)]
#[allow(dead_code)]
struct RusageInfoV6 {
    ri_uuid: [u8; 16],
    ri_user_time: u64,
    ri_system_time: u64,
    ri_pkg_idle_wkups: u64,
    ri_interrupt_wkups: u64,
    ri_pageins: u64,
    ri_wired_size: u64,
    ri_resident_size: u64,
    ri_phys_footprint: u64,
    ri_proc_start_abstime: u64,
    ri_proc_exit_abstime: u64,
    ri_child_user_time: u64,
    ri_child_system_time: u64,
    ri_child_pkg_idle_wkups: u64,
    ri_child_interrupt_wkups: u64,
    ri_child_pageins: u64,
    ri_child_elapsed_abstime: u64,
    ri_diskio_bytesread: u64,
    ri_diskio_byteswritten: u64,
    ri_cpu_time_qos_default: u64,
    ri_cpu_time_qos_maintenance: u64,
    ri_cpu_time_qos_background: u64,
    ri_cpu_time_qos_utility: u64,
    ri_cpu_time_qos_legacy: u64,
    ri_cpu_time_qos_user_initiated: u64,
    ri_cpu_time_qos_user_interactive: u64,
    ri_billed_system_time: u64,
    ri_serviced_system_time: u64,
    ri_logical_writes: u64,
    ri_lifetime_max_phys_footprint: u64,
    ri_instructions: u64,
    ri_cycles: u64,
    ri_billed_energy: u64,
    ri_serviced_energy: u64,
    ri_interval_max_phys_footprint: u64,
    ri_runnable_time: u64,
    ri_flags: u64,
    ri_user_ptime: u64,
    ri_system_ptime: u64,
    ri_pinstructions: u64,
    ri_pcycles: u64,
    ri_energy_nj: u64,
    ri_penergy_nj: u64,
    ri_secure_time_in_system: u64,
    ri_secure_ptime_in_system: u64,
    ri_neural_footprint: u64,
    ri_lifetime_max_neural_footprint: u64,
    ri_interval_max_neural_footprint: u64,
    ri_conclave_footprint: u64,
    ri_page_wait_time_mach: u64,
    ri_page_cache_hits: u64,
    ri_reserved: [u64; 6],
}

fn rusage_into<T>(pid: i32, flavor: libc::c_int) -> Result<T, i32> {
    // SAFETY: rusage_info_* are plain-old-data; zeroed is valid.
    let mut info: T = unsafe { mem::zeroed() };
    // SAFETY: `info` is large enough for `flavor`; the API takes the buffer
    // as a `rusage_info_t *` even though it is really a struct pointer.
    let rc = unsafe { libc::proc_pid_rusage(pid, flavor, (&mut info as *mut T).cast()) };
    if rc == 0 { Ok(info) } else { Err(errno()) }
}

/// `proc_pid_rusage`, newest flavor first (V6, then V4).
pub(super) fn rusage(pid: i32, tb: &Timebase) -> Result<RawRusage, i32> {
    match rusage_into::<RusageInfoV6>(pid, RUSAGE_INFO_V6) {
        Ok(r) => Ok(RawRusage {
            flavor: 6,
            user_ns: tb.to_ns(r.ri_user_time),
            system_ns: tb.to_ns(r.ri_system_time),
            phys_footprint: r.ri_phys_footprint,
            disk_read: r.ri_diskio_bytesread,
            disk_written: r.ri_diskio_byteswritten,
            pkg_idle_wakeups: r.ri_pkg_idle_wkups,
            interrupt_wakeups: r.ri_interrupt_wkups,
            energy_nj: Some(r.ri_energy_nj),
            // Mach units like the totals, and part of them.
            top_tier_ns: Some(tb.to_ns(r.ri_user_ptime) + tb.to_ns(r.ri_system_ptime)),
            qos: Some(QosTimes {
                user_interactive: tb.to_ns(r.ri_cpu_time_qos_user_interactive),
                user_initiated: tb.to_ns(r.ri_cpu_time_qos_user_initiated),
                default: tb.to_ns(r.ri_cpu_time_qos_default),
                utility: tb.to_ns(r.ri_cpu_time_qos_utility),
                background: tb.to_ns(r.ri_cpu_time_qos_background),
                maintenance: tb.to_ns(r.ri_cpu_time_qos_maintenance),
                unspecified: tb.to_ns(r.ri_cpu_time_qos_legacy),
            }),
        }),
        // An older kernel rejects the flavor with EINVAL; anything else
        // (EPERM, ESRCH) would fail the same way for V4.
        Err(libc::EINVAL) => {
            let r = rusage_into::<libc::rusage_info_v4>(pid, libc::RUSAGE_INFO_V4)?;
            Ok(RawRusage {
                flavor: 4,
                user_ns: tb.to_ns(r.ri_user_time),
                system_ns: tb.to_ns(r.ri_system_time),
                phys_footprint: r.ri_phys_footprint,
                disk_read: r.ri_diskio_bytesread,
                disk_written: r.ri_diskio_byteswritten,
                pkg_idle_wakeups: r.ri_pkg_idle_wkups,
                interrupt_wakeups: r.ri_interrupt_wkups,
                energy_nj: None,
                top_tier_ns: None,
                qos: None,
            })
        }
        Err(e) => Err(e),
    }
}

/// `getpriority(PRIO_DARWIN_PROCESS, pid)`: non-zero means the process is
/// darwin-backgrounded ("demoted"). Read only; never set.
pub(super) fn darwin_bg(pid: i32) -> Result<bool, i32> {
    checked_getpriority(libc::PRIO_DARWIN_PROCESS, pid).map(|v| v != 0)
}

/// `getpriority`, telling a legitimate -1 from an error via errno.
fn checked_getpriority(which: libc::c_int, pid: i32) -> Result<i32, i32> {
    // SAFETY: `__error` returns this thread's errno slot; clearing it is allowed.
    unsafe { *libc::__error() = 0 };
    // SAFETY: plain syscall, no pointers.
    let rc = unsafe { libc::getpriority(which, pid as libc::id_t) };
    let e = errno();
    if rc == -1 && e != 0 { Err(e) } else { Ok(rc) }
}
