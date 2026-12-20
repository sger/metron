//! Clocks and the Mach timebase.

use std::time::{SystemTime, UNIX_EPOCH};

use mach2::mach_time::{mach_absolute_time, mach_timebase_info};

/// Converts Mach absolute time units to nanoseconds.
/// On Apple Silicon this is 125/3, not 1/1.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timebase {
    numer: u32,
    denom: u32,
}

impl Timebase {
    pub(super) fn read() -> Self {
        let mut info = mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: `info` is a valid out-pointer.
        let rc = unsafe { mach_timebase_info(&mut info) };
        if rc != 0 || info.denom == 0 {
            return Self { numer: 1, denom: 1 };
        }
        Self {
            numer: info.numer,
            denom: info.denom,
        }
    }

    pub(super) fn to_ns(self, abs: u64) -> u64 {
        (u128::from(abs) * u128::from(self.numer) / u128::from(self.denom)) as u64
    }
}

/// `mach_absolute_time` in nanoseconds (the `CLOCK_UPTIME_RAW` clock: it
/// does not advance while asleep, matching the scheduler tick counters).
pub(super) fn monotonic_ns(tb: &Timebase) -> u64 {
    // SAFETY: plain clock read, no pointers.
    tb.to_ns(unsafe { mach_absolute_time() })
}

pub(super) fn wall_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
