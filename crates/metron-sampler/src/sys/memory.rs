//! Memory of the whole Mac: `host_statistics64` and a few sysctls.

use std::mem;
use std::ptr;

use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_init::mach_host_self;

use super::sysctl;
use crate::raw::{RawMemory, RawPages};

pub(super) fn read() -> Option<RawMemory> {
    let swap = swap()?;
    Some(RawMemory {
        ram_total: sysctl::int("hw.memsize").ok()?,
        ram_used: pages()?.used_bytes(),
        swap_total: swap.xsu_total,
        swap_used: swap.xsu_used,
        free_level: sysctl::int("kern.memorystatus_level")
            .ok()
            .and_then(|v| u8::try_from(v).ok()),
    })
}

fn pages() -> Option<RawPages> {
    // SAFETY: the struct is plain-old-data; zeroed is valid.
    let mut stats: libc::vm_statistics64 = unsafe { mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `stats` has room for `count` integers, and the kernel writes
    // at most that many.
    let kr = unsafe {
        libc::host_statistics64(
            mach_host_self(),
            libc::HOST_VM_INFO64,
            (&mut stats as *mut libc::vm_statistics64).cast(),
            &mut count,
        )
    };
    if kr != KERN_SUCCESS {
        return None;
    }
    // SAFETY: sysconf has no preconditions.
    let page_bytes = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(RawPages {
        page_bytes: u64::try_from(page_bytes).ok()?,
        active: stats.active_count.into(),
        inactive: stats.inactive_count.into(),
        speculative: stats.speculative_count.into(),
        wired: stats.wire_count.into(),
        compressor: stats.compressor_page_count.into(),
        purgeable: stats.purgeable_count.into(),
        external: stats.external_page_count.into(),
    })
}

fn swap() -> Option<libc::xsw_usage> {
    let mut mib = [libc::CTL_VM, libc::VM_SWAPUSAGE];
    // SAFETY: the struct is plain-old-data; zeroed is valid.
    let mut swap: libc::xsw_usage = unsafe { mem::zeroed() };
    let mut size = mem::size_of::<libc::xsw_usage>();
    // SAFETY: `swap` is `size` writable bytes.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut swap as *mut libc::xsw_usage).cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(swap)
}
