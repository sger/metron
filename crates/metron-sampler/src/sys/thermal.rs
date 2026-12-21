//! The system's thermal pressure, as `ProcessInfo.thermalState` reports it.
//!
//! macOS publishes the level as the state of a Darwin notification, which any
//! process can read. Nothing is posted and nothing is changed.

use std::ffi::{CStr, c_char, c_int};
use std::sync::OnceLock;

use crate::raw::ThermalState;

const NAME: &CStr = c"com.apple.system.thermalpressurelevel";

// <notify.h>, part of libSystem.
unsafe extern "C" {
    fn notify_register_check(name: *const c_char, out_token: *mut c_int) -> u32;
    fn notify_get_state(token: c_int, state: *mut u64) -> u32;
}

/// `None` when macOS doesn't publish a level.
pub(crate) fn thermal_state() -> Option<ThermalState> {
    // One registration for the life of the process.
    static TOKEN: OnceLock<Option<c_int>> = OnceLock::new();
    let token = (*TOKEN.get_or_init(|| {
        let mut token = 0;
        // SAFETY: a NUL-terminated name and a valid out-pointer.
        (unsafe { notify_register_check(NAME.as_ptr(), &raw mut token) } == 0).then_some(token)
    }))?;
    let mut level = 0;
    // SAFETY: a token from a successful registration and a valid out-pointer.
    if unsafe { notify_get_state(token, &raw mut level) } != 0 {
        return None;
    }
    ThermalState::from_level(level)
}
