//! Process table via libproc: `proc_listallpids`, `proc_pidinfo`,
//! `proc_pid_rusage`, and `proc_pidfdinfo` for one process on request.
//!
//! Each reader returns `Err(errno)` on its own, so a caller can tell exactly
//! which fields a restricted process is missing.

use std::mem;
use std::sync::OnceLock;

use super::errno;
use super::time::Timebase;
use crate::files::RawDescriptor;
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

/// The kernel cuts names off (16 bytes for `comm`, 32 for `name`). When a
/// name fills its buffer, use the executable's file name instead, if it
/// starts the same.
pub(super) fn full_name(name: &str, path: Option<&str>) -> String {
    let base = path.and_then(|p| p.rsplit('/').next());
    let filled = |limit: usize| name.len() + 1 >= limit;
    match base {
        Some(base) if filled(libc::MAXCOMLEN) && base.starts_with(name) => base.to_owned(),
        _ => name.to_owned(),
    }
}

/// A process, and whether it is darwin-backgrounded ("demoted").
type BsdInfo = (RawBsdInfo, bool);

/// The process put itself in the background (`PROC_FLAG_DARWINBG`), or
/// somebody else did (`PROC_FLAG_EXT_DARWINBG`). Only Apple's open-source
/// headers have these. `getpriority(PRIO_DARWIN_PROCESS)` says 0 for every
/// process but the caller.
const FLAGS_DARWIN_BG: u32 = 0x8000 | 0x1_0000;

/// Who a process is and what it uses, in one call. For the few it refuses,
/// such as zombies, ask [`bsd_info`] and [`task_info`].
pub(super) fn all_info(pid: i32, tb: &Timebase) -> Result<(BsdInfo, RawTaskInfo), i32> {
    let info: libc::proc_taskallinfo = pidinfo(pid, libc::PROC_PIDTASKALLINFO)?;
    Ok((bsd(&info.pbsd), task(&info.ptinfo, tb)))
}

/// Names here and in [`short_bsd_info`] may be cut off: see [`full_name`].
pub(super) fn bsd_info(pid: i32) -> Result<BsdInfo, i32> {
    pidinfo(pid, libc::PROC_PIDTBSDINFO).map(|info| bsd(&info))
}

fn bsd(info: &libc::proc_bsdinfo) -> BsdInfo {
    let mut name = c_chars(&info.pbi_name);
    if name.is_empty() {
        name = c_chars(&info.pbi_comm);
    }
    let raw = RawBsdInfo {
        ppid: info.pbi_ppid as i32,
        uid: info.pbi_uid,
        name,
        nice: info.pbi_nice,
        start_time_us: Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec),
        status: Some(info.pbi_status),
    };
    (raw, info.pbi_flags & FLAGS_DARWIN_BG != 0)
}

/// Fallback when `PROC_PIDTBSDINFO` is refused (other users' processes on
/// recent macOS): `PROC_PIDT_SHORTBSDINFO` for ppid/uid/comm and
/// `getpriority(PRIO_PROCESS)` for nice. No start time is available.
pub(super) fn short_bsd_info(pid: i32) -> Option<RawBsdInfo> {
    let info: libc::proc_bsdshortinfo = pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO).ok()?;
    Some(RawBsdInfo {
        ppid: info.pbsi_ppid as i32,
        uid: info.pbsi_uid,
        name: c_chars(&info.pbsi_comm),
        nice: checked_getpriority(libc::PRIO_PROCESS, pid).unwrap_or(0),
        start_time_us: None,
        status: Some(info.pbsi_status),
    })
}

pub(super) fn task_info(pid: i32, tb: &Timebase) -> Result<RawTaskInfo, i32> {
    pidinfo(pid, libc::PROC_PIDTASKINFO).map(|info| task(&info, tb))
}

fn task(info: &libc::proc_taskinfo, tb: &Timebase) -> RawTaskInfo {
    RawTaskInfo {
        threads: info.pti_threadnum.max(0) as u32,
        // On Apple Silicon these are Mach absolute units, not nanoseconds.
        user_ns: tb.to_ns(info.pti_total_user),
        system_ns: tb.to_ns(info.pti_total_system),
    }
}

/// `PROC_PIDCOALITIONINFO` and its struct from `<sys/proc_info.h>`'s private
/// part; libc doesn't have them.
const PROC_PIDCOALITIONINFO: libc::c_int = 20;

#[repr(C)]
#[allow(dead_code)]
struct CoalitionInfo {
    /// The resource coalition, then the jetsam one.
    ids: [u64; 2],
    reserved: [u64; 3],
}

/// The resource coalition, readable for every process.
pub(super) fn coalition(pid: i32) -> Option<u64> {
    let info: CoalitionInfo = pidinfo(pid, PROC_PIDCOALITIONINFO).ok()?;
    (info.ids[0] != 0).then_some(info.ids[0])
}

/// The process macOS asks for permissions on this one's behalf: a terminal
/// for the programs in it.
pub(super) fn responsible_pid(pid: i32) -> Option<i32> {
    type Lookup = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    // Not in any header, so it may go away: look it up instead of linking.
    static LOOKUP: OnceLock<Option<Lookup>> = OnceLock::new();
    let lookup = (*LOOKUP.get_or_init(|| {
        let name = c"responsibility_get_pid_responsible_for_pid";
        // SAFETY: a NUL-terminated name; RTLD_DEFAULT is always valid.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        // SAFETY: libquarantine's function of this name takes and returns a
        // pid; a null symbol becomes `None`.
        unsafe { mem::transmute::<*mut libc::c_void, Option<Lookup>>(symbol) }
    }))?;
    // SAFETY: a plain lookup by value.
    let responsible = unsafe { lookup(pid) };
    (responsible > 0).then_some(responsible)
}

/// The arguments after the program's own name, own processes only. They can
/// hold passwords: pass them straight to [`script_name`](crate::script) and
/// keep nothing else.
pub(super) fn arguments(pid: i32) -> Option<Vec<String>> {
    /// Enough for any script's name, without copying a huge command line.
    const MOST: usize = 64;
    let mut args = command_line(pid, MOST)?;
    if !args.is_empty() {
        args.remove(0);
    }
    Some(args)
}

/// The program's name as it was started and its first arguments, `most` in
/// all. The environment, which comes after them, is never touched.
pub(super) fn command_line(pid: i32, most: usize) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // macOS returns the end of the area in a buffer that is too small, so
    // ask for the most it can be.
    let mut size = argument_space()?;
    let mut buf = vec![0u8; size];
    // SAFETY: `mib` has 3 entries and `buf` `size` writable bytes.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(size);
    // argc, the executable's path, padding, then the arguments.
    let (argc, rest) = buf.split_first_chunk::<4>()?;
    let argc = usize::try_from(i32::from_ne_bytes(*argc)).ok()?;
    let path_end = rest.iter().position(|&b| b == 0)?;
    let args = rest[path_end..].iter().position(|&b| b != 0)? + path_end;
    Some(
        rest[args..]
            .split(|&b| b == 0)
            .take(argc.min(most))
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
    )
}

/// `struct vnode_fdinfowithpath`, which libc doesn't have.
#[repr(C)]
struct FileWithPath {
    open_flags: u32,
    status: u32,
    offset: libc::off_t,
    kind: i32,
    guard_flags: u32,
    file: libc::vnode_info_path,
}

/// Everything the process has open; `None` when macOS refuses.
pub(super) fn descriptors(pid: i32) -> Option<Vec<RawDescriptor>> {
    const FLAVOR: libc::c_int = libc::PROC_PIDLISTFDS;
    const ONE: usize = mem::size_of::<libc::proc_fdinfo>();
    // SAFETY: a null buffer asks only for the size it needs.
    let size = unsafe { libc::proc_pidinfo(pid, FLAVOR, 0, std::ptr::null_mut(), 0) };
    // Room for some that are opened between the two calls.
    let count = usize::try_from(size).ok().filter(|&n| n > 0)? / ONE + 32;
    let mut fds = Vec::<libc::proc_fdinfo>::with_capacity(count);
    // SAFETY: `fds` has room for `count` entries.
    let size = unsafe {
        let size = (count * ONE) as libc::c_int;
        libc::proc_pidinfo(pid, FLAVOR, 0, fds.as_mut_ptr().cast(), size)
    };
    let read = usize::try_from(size).ok().filter(|&n| n > 0)? / ONE;
    // SAFETY: macOS filled that many, and never more than there is room for.
    unsafe { fds.set_len(read.min(count)) };

    let describe = |fd: &libc::proc_fdinfo| match fd.proc_fdtype as libc::c_int {
        // `None` when it was closed meanwhile.
        libc::PROX_FDTYPE_VNODE => file(pid, fd.proc_fd),
        libc::PROX_FDTYPE_SOCKET => Some(RawDescriptor::Socket),
        libc::PROX_FDTYPE_PIPE => Some(RawDescriptor::Pipe),
        _ => Some(RawDescriptor::Other),
    };
    Some(fds.iter().filter_map(describe).collect())
}

fn file(pid: i32, fd: i32) -> Option<RawDescriptor> {
    /// `PROC_PIDFDVNODEPATHINFO`.
    const FLAVOR: libc::c_int = 2;
    /// `FWRITE`.
    const WRITE: u32 = 2;
    // SAFETY: plain old data, for which all-zero bytes are a valid value.
    let mut info: FileWithPath = unsafe { mem::zeroed() };
    let size = mem::size_of::<FileWithPath>() as libc::c_int;
    // SAFETY: `info` is `size` writable bytes.
    let n = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            FLAVOR,
            (&mut info as *mut FileWithPath).cast(),
            size,
        )
    };
    let stat = &info.file.vip_vi.vi_stat;
    (n == size).then(|| RawDescriptor::File {
        path: c_chars(info.file.vip_path.as_flattened()),
        mode: stat.vst_mode,
        links: stat.vst_nlink,
        writable: info.open_flags & WRITE != 0,
    })
}

/// The folder relative paths start from.
pub(super) fn working_folder(pid: i32) -> Option<String> {
    let info: libc::proc_vnodepathinfo = pidinfo(pid, libc::PROC_PIDVNODEPATHINFO).ok()?;
    Some(c_chars(info.pvi_cdir.vip_path.as_flattened()))
}

/// `kern.argmax`, which never changes.
fn argument_space() -> Option<usize> {
    static MAX: OnceLock<Option<usize>> = OnceLock::new();
    *MAX.get_or_init(|| usize::try_from(super::sysctl::int("kern.argmax").ok()?).ok())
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
            neural_footprint: Some(r.ri_neural_footprint),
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
                neural_footprint: None,
            })
        }
        Err(e) => Err(e),
    }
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
