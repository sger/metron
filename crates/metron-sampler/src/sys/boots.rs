//! When this Mac was started and shut down, from the records behind
//! `last reboot shutdown`. Any user can read them.

use std::sync::Mutex;

use crate::raw::Boot;

// <utmpx.h>, part of libSystem.
unsafe extern "C" {
    fn setutxent_wtmp(forward: libc::c_int);
    fn getutxent_wtmp() -> *mut libc::utmpx;
    fn endutxent_wtmp();
}

/// Every start that is still on record, oldest first.
pub(crate) fn boots() -> Vec<Boot> {
    // The functions share one buffer.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock();

    let mut records = Vec::new();
    // SAFETY: called by one thread at a time, see above. Each pointer is only
    // used until the next call, and the list is closed at the end.
    unsafe {
        setutxent_wtmp(1);
        loop {
            let entry = getutxent_wtmp();
            if entry.is_null() {
                break;
            }
            let (kind, time) = ((*entry).ut_type, (*entry).ut_tv);
            let is_start = kind == libc::BOOT_TIME;
            if (is_start || kind == libc::SHUTDOWN_TIME) && time.tv_sec > 0 {
                let ms = time.tv_sec as u64 * 1000 + time.tv_usec.max(0) as u64 / 1000;
                records.push((ms, is_start));
            }
        }
        endutxent_wtmp();
    }
    crate::boots::pair(records, super::sysctl::boot_time_ms())
}
