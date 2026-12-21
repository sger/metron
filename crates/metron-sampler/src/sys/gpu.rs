//! GPU time per client, from the I/O Registry. Undocumented: the driver
//! publishes `AppUsage` for every program that opened the GPU.

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;

use super::iokit::{Services, number, property, property_string, registry_id};
use crate::raw::RawClient;
use crate::usage::UsageSource;

pub(crate) struct GpuClients;

impl UsageSource for GpuClients {
    fn read(&mut self) -> Result<Vec<RawClient>, String> {
        let clients = Services::matching(c"IOAccelerator")
            .flat_map(|gpu| gpu.children())
            .filter_map(|client| {
                Some(RawClient {
                    id: registry_id(&client)?,
                    // "pid 501, WindowServer"
                    pid: pid(&property_string(&client, "IOUserClientCreator")?)?,
                    used: [gpu_ns(&property(&client, "AppUsage")?)?, 0],
                    opened_ns: None,
                })
            })
            .collect::<Vec<_>>();
        // The window server always has one.
        if clients.is_empty() {
            return Err("macOS doesn't list GPU time per process".into());
        }
        Ok(clients)
    }
}

fn pid(creator: &str) -> Option<i32> {
    creator
        .strip_prefix("pid ")?
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

/// One entry per API the client uses; empty until it uses one.
fn gpu_ns(usage: &CFType) -> Option<u64> {
    let list = usage.downcast::<CFArray>()?;
    let key = CFString::from_static_string("accumulatedGPUTime");
    let mut sum = 0;
    for &entry in list.get_all_values().iter() {
        // SAFETY: the array owns its non-null CF objects while `list` lives;
        // the get rule adds a reference of our own.
        let entry = unsafe { CFType::wrap_under_get_rule(entry) };
        let entry = entry.downcast::<CFDictionary>()?;
        sum += number(&entry, &key).and_then(|n| u64::try_from(n).ok())?;
    }
    Some(sum)
}
