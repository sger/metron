//! Per-core scheduler ticks via `host_processor_info(PROCESSOR_CPU_LOAD_INFO)`.

use std::{mem, ptr, slice};

use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_host::host_processor_info;
use mach2::mach_init::mach_host_self;
use mach2::message::mach_msg_type_number_t;
use mach2::processor_info::processor_info_array_t;
use mach2::traps::mach_task_self;
use mach2::vm::mach_vm_deallocate;
use mach2::vm_types::{integer_t, mach_vm_address_t, mach_vm_size_t, natural_t};

use crate::raw::RawCoreTicks;
use crate::{Error, Result};

/// Frees the buffer returned by `host_processor_info` when dropped.
struct VmBuffer {
    addr: processor_info_array_t,
    count: mach_msg_type_number_t,
}

impl Drop for VmBuffer {
    fn drop(&mut self) {
        if self.addr.is_null() {
            return;
        }
        // SAFETY: `addr`/`count` came from a successful `host_processor_info`
        // call, which allocates `count` integers in our task's address space.
        unsafe {
            mach_vm_deallocate(
                mach_task_self(),
                self.addr as mach_vm_address_t,
                (self.count as usize * mem::size_of::<integer_t>()) as mach_vm_size_t,
            );
        }
    }
}

/// Cumulative ticks for every logical CPU, indexed by logical CPU id.
pub(super) fn read_core_ticks() -> Result<Vec<RawCoreTicks>> {
    let mut ncpu: natural_t = 0;
    let mut buf = VmBuffer {
        addr: ptr::null_mut(),
        count: 0,
    };
    // SAFETY: all out-pointers are valid; on success the kernel hands us a
    // buffer that `VmBuffer` frees with `vm_deallocate`.
    let kr = unsafe {
        host_processor_info(
            mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut ncpu,
            &mut buf.addr,
            &mut buf.count,
        )
    };
    if kr != KERN_SUCCESS {
        return Err(Error::HostProcessorInfo(kr));
    }
    let states = libc::CPU_STATE_MAX as usize;
    let ncpu = ncpu as usize;
    if buf.addr.is_null() || (buf.count as usize) < ncpu * states {
        return Err(Error::HostProcessorInfo(mach2::kern_return::KERN_FAILURE));
    }
    // SAFETY: the buffer holds `buf.count` >= ncpu * CPU_STATE_MAX integers.
    let ints = unsafe { slice::from_raw_parts(buf.addr, ncpu * states) };
    Ok(ints
        .chunks_exact(states)
        .map(|c| RawCoreTicks {
            user: c[libc::CPU_STATE_USER as usize] as u32,
            system: c[libc::CPU_STATE_SYSTEM as usize] as u32,
            idle: c[libc::CPU_STATE_IDLE as usize] as u32,
            nice: c[libc::CPU_STATE_NICE as usize] as u32,
        })
        .collect())
}
