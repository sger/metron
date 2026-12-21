//! The battery, from the I/O Registry, and its health from IOKit's power
//! sources, where System Settings gets it.

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;

use super::iokit::{Services, number, property};
use crate::raw::RawBattery;

// <IOKit/ps/IOPowerSources.h>
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSCopyPowerSourcesList(info: CFTypeRef) -> CFArrayRef;
    fn IOPSGetPowerSourceDescription(info: CFTypeRef, source: CFTypeRef) -> CFDictionaryRef;
}

pub(super) fn read() -> Option<RawBattery> {
    let entry = Services::matching(c"AppleSmartBattery").next()?;
    let flag = |key| {
        let value = property(&entry, key).and_then(|v| v.downcast::<CFBoolean>());
        value.is_some_and(bool::from)
    };
    if !flag("BatteryInstalled") {
        return Some(RawBattery::default());
    }
    // Amperes are stored as an unsigned number; `to_i64` gives the sign back.
    let int = |key| property(&entry, key)?.downcast::<CFNumber>()?.to_i64();
    Some(RawBattery {
        installed: true,
        charge: charge(int("CurrentCapacity"), int("MaxCapacity")),
        charging: flag("IsCharging"),
        plugged_in: flag("ExternalConnected"),
        fully_charged: flag("FullyCharged"),
        milliamps: int("InstantAmperage").or_else(|| int("Amperage")),
        millivolts: int("Voltage"),
        minutes_left: int("TimeRemaining"),
        cycles: int("CycleCount"),
        centi_celsius: int("Temperature"),
        max_capacity: max_capacity(),
    })
}

/// Already percent on Apple silicon, where the maximum is 100.
fn charge(current: Option<i64>, max: Option<i64>) -> Option<i64> {
    let max = max.filter(|&m| m > 0)?;
    Some((current? * 100 + max / 2) / max)
}

fn max_capacity() -> Option<i64> {
    // SAFETY: no arguments; the result follows the Copy rule.
    let info = unsafe { IOPSCopyPowerSourcesInfo() };
    if info.is_null() {
        return None;
    }
    // SAFETY: non-null and owned by us.
    let info = unsafe { CFType::wrap_under_create_rule(info) };
    // SAFETY: a valid info object; the result follows the Copy rule.
    let list = unsafe { IOPSCopyPowerSourcesList(info.as_CFTypeRef()) };
    if list.is_null() {
        return None;
    }
    // SAFETY: non-null and owned by us.
    let list: CFArray = unsafe { CFArray::wrap_under_create_rule(list) };
    let key = CFString::from_static_string("Maximum Capacity Percent");
    list.get_all_values().iter().find_map(|&source| {
        // SAFETY: a source from this very list and info.
        let about = unsafe { IOPSGetPowerSourceDescription(info.as_CFTypeRef(), source) };
        if about.is_null() {
            return None;
        }
        // SAFETY: non-null and owned by `info` (Get rule).
        let about: CFDictionary = unsafe { CFDictionary::wrap_under_get_rule(about) };
        number(&about, &key)
    })
}
