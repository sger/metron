//! Bytes per physical drive from the I/O Registry, and an NVMe drive's own
//! health report through Apple's SMART interface. That one only reads a log
//! page; nothing is written to the drive.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use core_foundation::base::{CFType, kCFAllocatorDefault};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation::uuid::{
    CFUUIDBytes, CFUUIDGetConstantUUIDWithBytes, CFUUIDGetUUIDBytes, CFUUIDRef,
};
use io_kit_sys::types::io_object_t;

use super::iokit::{IoObject, Services, number, property, property_above, registry_id, text};
use crate::raw::RawDrive;

/// Health changes over months, and asking wakes the drive.
const HEALTH_EVERY: Duration = Duration::from_secs(600);

/// SMART pages by drive id.
type Pages = HashMap<u64, Vec<u8>>;

/// What never changes about a drive.
#[derive(Clone)]
struct Identity {
    /// The storage device the driver sits on, which the health belongs to.
    id: u64,
    name: String,
    internal: bool,
}

pub(super) struct Drives {
    health: Option<HealthWorker>,
    pages: Pages,
    /// By the driver's registry id; `None` for what isn't a physical drive.
    known: HashMap<u64, Option<Identity>>,
}

impl Drives {
    pub(super) fn new() -> Self {
        Self {
            health: None,
            pages: Pages::new(),
            known: HashMap::new(),
        }
    }

    pub(super) fn read(&mut self) -> Vec<RawDrive> {
        // Started late: a program that takes one sample doesn't need it.
        let worker = self.health.get_or_insert_with(HealthWorker::start);
        if let Some(pages) = worker.pages.try_iter().last() {
            self.pages = pages;
        }
        let read = CFString::from_static_string("Bytes (Read)");
        let written = CFString::from_static_string("Bytes (Write)");
        let mut drives = Vec::new();
        for driver in Services::matching(c"IOBlockStorageDriver") {
            let Some(key) = registry_id(&driver) else {
                continue;
            };
            let known = self.known.entry(key).or_insert_with(|| identify(&driver));
            let Some(drive) = known.clone() else {
                continue;
            };
            let counters = property(&driver, "Statistics").and_then(dictionary);
            let bytes = |key| u64::try_from(number(counters.as_ref()?, key)?).ok();
            if let (Some(read), Some(written)) = (bytes(&read), bytes(&written)) {
                drives.push(RawDrive {
                    smart: self.pages.get(&drive.id).cloned(),
                    id: drive.id,
                    name: drive.name,
                    internal: drive.internal,
                    read,
                    written,
                });
            }
        }
        drives
    }
}

fn identify(driver: &IoObject) -> Option<Identity> {
    let link = dictionary(property_above(driver, "Protocol Characteristics")?)?;
    let part = |name| text(&link, &CFString::from_static_string(name));
    // Disk images live on a drive that is already counted.
    if part("Physical Interconnect").as_deref() == Some("Virtual Interface") {
        return None;
    }
    let device = dictionary(property_above(driver, "Device Characteristics")?)?;
    let name = text(&device, &CFString::from_static_string("Product Name"));
    Some(Identity {
        id: registry_id(&driver.parent()?)?,
        name: name.unwrap_or_default().trim().to_owned(),
        internal: part("Physical Interconnect Location").as_deref() == Some("Internal"),
    })
}

fn dictionary(value: CFType) -> Option<CFDictionary> {
    value.downcast_into::<CFDictionary>()
}

/// Reads the health now and every ten minutes, on a thread of its own: a
/// sleeping drive may take a while to answer.
struct HealthWorker {
    pages: Receiver<Pages>,
    /// The thread ends when this is dropped.
    _stop: Sender<()>,
}

impl HealthWorker {
    fn start() -> Self {
        let (send, pages) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        // Without the thread there is no health, and nothing else changes.
        let _ = thread::Builder::new()
            .name("metron-drives".into())
            .spawn(move || {
                loop {
                    let found = Services::matching(c"IOBlockStorageDevice")
                        .filter_map(|d| Some((registry_id(&d)?, smart_page(&d)?)))
                        .collect();
                    if send.send(found).is_err() {
                        return;
                    }
                    if stopped.recv_timeout(HEALTH_EVERY) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            });
        Self { pages, _stop: stop }
    }
}

// <IOKit/IOCFPlugIn.h>
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOCreatePlugInInterfaceForService(
        service: io_object_t,
        plug_in_type: CFUUIDRef,
        interface_type: CFUUIDRef,
        interface: *mut *mut *mut PlugIn,
        score: *mut i32,
    ) -> libc::kern_return_t;
    fn IODestroyPlugInInterface(interface: *mut *mut PlugIn) -> libc::kern_return_t;
}

type QueryInterface = unsafe extern "C" fn(*mut c_void, CFUUIDBytes, *mut *mut c_void) -> i32;
type Release = unsafe extern "C" fn(*mut c_void) -> u32;

/// The start of `IOCFPlugInInterface`: `IUNKNOWN_C_GUTS`.
#[repr(C)]
struct PlugIn {
    reserved: *mut c_void,
    query_interface: QueryInterface,
    add_ref: *const c_void,
    release: Release,
}

/// The start of `IONVMeSMARTInterface` from
/// `<IOKit/storage/nvme/NVMeSMARTLibExternal.h>`.
#[repr(C)]
struct Smart {
    reserved: *mut c_void,
    query_interface: QueryInterface,
    add_ref: *const c_void,
    release: Release,
    version: u16,
    revision: u16,
    read_data: unsafe extern "C" fn(*mut c_void, *mut [u8; 512]) -> i32,
}

/// The drive's health log page; `None` when it has none.
fn smart_page(device: &IoObject) -> Option<Vec<u8>> {
    // Only NVMe drives name the plug-in.
    property(device, "IOCFPlugInTypes")?;
    // SAFETY: constant bytes; the result is never released (Constant rule).
    let uuid = |b: [u8; 16]| unsafe {
        CFUUIDGetConstantUUIDWithBytes(
            kCFAllocatorDefault,
            b[0],
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            b[7],
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15],
        )
    };
    // kIONVMeSMARTUserClientTypeID, kIOCFPlugInInterfaceID, kIONVMeSMARTInterfaceID
    let client = uuid(0xAA0F_A6F9_C2D6_457F_B10B_59A1_3253_292F_u128.to_be_bytes());
    let plug_in_id = uuid(0xC244_E858_109C_11D4_91D4_0050_E4C6_426F_u128.to_be_bytes());
    let smart_id = uuid(0xCCD1_DB19_FD9A_4DAF_BF95_1245_4B23_0AB6_u128.to_be_bytes());

    let mut plug_in: *mut *mut PlugIn = std::ptr::null_mut();
    let mut score = 0;
    // SAFETY: a valid device, valid UUIDs and out-pointers.
    let rc = unsafe {
        IOCreatePlugInInterfaceForService(
            device.raw(),
            client,
            plug_in_id,
            &raw mut plug_in,
            &raw mut score,
        )
    };
    if rc != libc::KERN_SUCCESS || plug_in.is_null() {
        return None;
    }
    let mut smart: *mut *mut Smart = std::ptr::null_mut();
    // SAFETY: `plug_in` is a live COM-style interface: a pointer to a pointer
    // to its function table, whose start `PlugIn` describes.
    let rc = unsafe {
        ((**plug_in).query_interface)(
            plug_in.cast(),
            CFUUIDGetUUIDBytes(smart_id),
            (&raw mut smart).cast(),
        )
    };
    let mut page = [0; 512];
    let mut read = false;
    if rc == 0 && !smart.is_null() {
        // SAFETY: a live interface of the type asked for; the call fills
        // exactly the 512 bytes of the page, and we release our reference.
        unsafe {
            read = ((**smart).read_data)(smart.cast(), &raw mut page) == libc::KERN_SUCCESS;
            ((**smart).release)(smart.cast());
        }
    }
    // SAFETY: created above and not used afterwards.
    unsafe { IODestroyPlugInInterface(plug_in) };
    read.then(|| page.to_vec())
}
