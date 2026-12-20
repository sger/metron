//! IODeviceTree `cpus`: which logical CPU sits in which cluster.

use core_foundation::base::{CFType, TCFType, kCFAllocatorDefault};
use core_foundation::data::CFData;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use io_kit_sys::types::{io_iterator_t, io_object_t};
use io_kit_sys::{
    IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperty, IORegistryEntryFromPath,
    IORegistryEntryGetChildIterator,
};

use crate::raw::RawCpuNode;

/// `kIOMainPortDefault` is `MACH_PORT_NULL`.
const MAIN_PORT_DEFAULT: libc::mach_port_t = 0;

/// Releases an IOKit object when dropped.
struct IoObject(io_object_t);

impl Drop for IoObject {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: we own one reference to this object.
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

/// Read every `cpus/cpuN` node. `None` if the tree or any expected property
/// is missing, so topology can fall back to perflevel ordering.
pub(super) fn read_cpu_nodes() -> Option<Vec<RawCpuNode>> {
    let mut path = *b"IODeviceTree:/cpus\0";
    // SAFETY: `path` is NUL-terminated; the API does not keep the pointer.
    let cpus =
        IoObject(unsafe { IORegistryEntryFromPath(MAIN_PORT_DEFAULT, path.as_mut_ptr().cast()) });
    if cpus.0 == 0 {
        return None;
    }

    let mut iter: io_iterator_t = 0;
    let plane = c"IODeviceTree";
    // SAFETY: `cpus.0` is a valid registry entry and `iter` a valid out-pointer.
    let kr = unsafe { IORegistryEntryGetChildIterator(cpus.0, plane.as_ptr(), &mut iter) };
    if kr != libc::KERN_SUCCESS {
        return None;
    }
    let iter = IoObject(iter);

    let mut nodes = Vec::new();
    loop {
        // SAFETY: `iter.0` is a valid iterator; each returned object is owned by us.
        let child = IoObject(unsafe { IOIteratorNext(iter.0) });
        if child.0 == 0 {
            break;
        }
        nodes.push(RawCpuNode {
            logical_id: property_u32(&child, "logical-cpu-id")?,
            cluster_id: property_u32(&child, "cluster-id")?,
            cluster_type: property_string(&child, "cluster-type")?,
        });
    }
    if nodes.is_empty() {
        return None;
    }
    nodes.sort_by_key(|n| n.logical_id);
    Some(nodes)
}

fn property(entry: &IoObject, key: &str) -> Option<CFType> {
    let key = CFString::new(key);
    // SAFETY: valid entry and key; the result follows the Create rule.
    let value = unsafe {
        IORegistryEntryCreateCFProperty(entry.0, key.as_concrete_TypeRef(), kCFAllocatorDefault, 0)
    };
    if value.is_null() {
        return None;
    }
    // SAFETY: non-null CFTypeRef that we own.
    Some(unsafe { CFType::wrap_under_create_rule(value) })
}

/// A device-tree integer: either a CFNumber or little-endian CFData.
fn property_u32(entry: &IoObject, key: &str) -> Option<u32> {
    let value = property(entry, key)?;
    if let Some(n) = value.downcast::<CFNumber>() {
        return n.to_i64().and_then(|v| u32::try_from(v).ok());
    }
    let data = value.downcast::<CFData>()?;
    let bytes = data.bytes();
    let mut le = [0u8; 4];
    let len = bytes.len().min(4);
    le[..len].copy_from_slice(&bytes[..len]);
    Some(u32::from_le_bytes(le))
}

/// A device-tree string: CFData with an optional trailing NUL.
fn property_string(entry: &IoObject, key: &str) -> Option<String> {
    let value = property(entry, key)?;
    if let Some(s) = value.downcast::<CFString>() {
        return Some(s.to_string());
    }
    let data = value.downcast::<CFData>()?;
    let bytes: Vec<u8> = data
        .bytes()
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect();
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
