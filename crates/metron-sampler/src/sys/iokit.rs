//! Reading the I/O Registry, and from the device tree's `cpus` which logical
//! CPU sits in which cluster.

use std::ffi::CStr;

use core_foundation::base::{CFType, TCFType, kCFAllocatorDefault};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use io_kit_sys::types::{io_iterator_t, io_object_t};
use io_kit_sys::{
    IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperty, IORegistryEntryFromPath,
    IORegistryEntryGetChildIterator, IORegistryEntryGetParentEntry,
    IORegistryEntryGetRegistryEntryID, IORegistryEntrySearchCFProperty,
    IOServiceGetMatchingServices, IOServiceMatching,
};

use crate::raw::RawCpuNode;

/// `kIOMainPortDefault` is `MACH_PORT_NULL`.
const MAIN_PORT_DEFAULT: libc::mach_port_t = 0;

/// Releases an IOKit object when dropped.
pub(super) struct IoObject(io_object_t);

impl Drop for IoObject {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: we own one reference to this object.
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

impl IoObject {
    /// Only valid while this object lives.
    pub(super) fn raw(&self) -> io_object_t {
        self.0
    }

    pub(super) fn parent(&self) -> Option<Self> {
        let mut parent: io_object_t = 0;
        // SAFETY: a valid entry, a NUL-terminated plane and an out-pointer;
        // the parent is ours to release.
        let kr = unsafe {
            IORegistryEntryGetParentEntry(self.0, SERVICE_PLANE.as_ptr(), &raw mut parent)
        };
        (kr == libc::KERN_SUCCESS && parent != 0).then_some(Self(parent))
    }
}

const SERVICE_PLANE: &CStr = c"IOService";

/// Goes through registry entries.
pub(super) struct Services(Option<IoObject>);

impl Services {
    /// Every service of a class, including its subclasses.
    pub(super) fn matching(class: &CStr) -> Self {
        let mut iter: io_iterator_t = 0;
        // SAFETY: a NUL-terminated class name; IOServiceGetMatchingServices
        // takes over the dictionary's reference, and accepts none.
        let kr = unsafe {
            let class = IOServiceMatching(class.as_ptr());
            IOServiceGetMatchingServices(MAIN_PORT_DEFAULT, class.cast_const(), &raw mut iter)
        };
        Self((kr == libc::KERN_SUCCESS).then_some(IoObject(iter)))
    }
}

impl Iterator for Services {
    type Item = IoObject;

    fn next(&mut self) -> Option<IoObject> {
        // SAFETY: a valid iterator; each returned object is owned by us.
        let next = IoObject(unsafe { IOIteratorNext(self.0.as_ref()?.0) });
        (next.0 != 0).then_some(next)
    }
}

impl IoObject {
    /// Everything directly below it. User clients are only found this way:
    /// matching skips them.
    pub(super) fn children(&self) -> Services {
        let mut iter: io_iterator_t = 0;
        // SAFETY: a valid entry, a NUL-terminated plane and an out-pointer.
        let kr = unsafe {
            IORegistryEntryGetChildIterator(self.0, SERVICE_PLANE.as_ptr(), &raw mut iter)
        };
        Services((kr == libc::KERN_SUCCESS).then_some(IoObject(iter)))
    }
}

/// Unique until the next restart.
pub(super) fn registry_id(entry: &IoObject) -> Option<u64> {
    let mut id = 0;
    // SAFETY: a valid entry and out-pointer.
    let kr = unsafe { IORegistryEntryGetRegistryEntryID(entry.0, &raw mut id) };
    (kr == libc::KERN_SUCCESS).then_some(id)
}

/// The property from the entry itself or the closest one above it.
pub(super) fn property_above(entry: &IoObject, key: &str) -> Option<CFType> {
    // kIORegistryIterateRecursively | kIORegistryIterateParents
    const UPWARDS: u32 = 1 | 2;
    let key = CFString::new(key);
    // SAFETY: valid entry, plane and key; the result follows the Create rule.
    let value = unsafe {
        IORegistryEntrySearchCFProperty(
            entry.0,
            SERVICE_PLANE.as_ptr(),
            key.as_concrete_TypeRef(),
            kCFAllocatorDefault,
            UPWARDS,
        )
    };
    if value.is_null() {
        return None;
    }
    // SAFETY: non-null CFTypeRef that we own.
    Some(unsafe { CFType::wrap_under_create_rule(value) })
}

fn value(dictionary: &CFDictionary, key: &CFString) -> Option<CFType> {
    let value = dictionary.find(key.as_CFTypeRef())?;
    // SAFETY: the dictionary holds CF objects and keeps this one alive; the
    // get rule adds a reference of our own.
    Some(unsafe { CFType::wrap_under_get_rule(*value) })
}

pub(super) fn number(dictionary: &CFDictionary, key: &CFString) -> Option<i64> {
    value(dictionary, key)?.downcast::<CFNumber>()?.to_i64()
}

/// True only for a boolean that is set, or a number that isn't 0.
pub(super) fn flag(dictionary: &CFDictionary, key: &CFString) -> bool {
    let Some(value) = value(dictionary, key) else {
        return false;
    };
    let number = value.downcast::<CFNumber>().and_then(|n| n.to_i64());
    number.map_or_else(
        || value.downcast::<CFBoolean>().is_some_and(bool::from),
        |n| n != 0,
    )
}

pub(super) fn text(dictionary: &CFDictionary, key: &CFString) -> Option<String> {
    Some(value(dictionary, key)?.downcast::<CFString>()?.to_string())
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

pub(super) fn property(entry: &IoObject, key: &str) -> Option<CFType> {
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

/// A string; in the device tree that is CFData with an optional trailing NUL.
pub(super) fn property_string(entry: &IoObject, key: &str) -> Option<String> {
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
