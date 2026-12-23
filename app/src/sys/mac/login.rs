//! Whether macOS opened the app at login.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// Only while the app starts: later events say something else.
pub fn started_at_login() -> bool {
    let manager = NSAppleEventManager::sharedAppleEventManager();
    let Some(event) = manager.currentAppleEvent() else {
        return false;
    };
    // `kAEOpenApplication` with `keyAEPropData` = `keyAELaunchedAsLogInItem`.
    // SAFETY: both take and return what the headers say, four-letter codes.
    let (id, why): (u32, Option<Retained<NSAppleEventDescriptor>>) = unsafe {
        let why = msg_send![&*event, paramDescriptorForKeyword: code(b"prdt")];
        (msg_send![&*event, eventID], why)
    };
    id == code(b"oapp") && why.is_some_and(|w| w.enumCodeValue() == code(b"lgit"))
}
