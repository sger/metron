//! Asks whether Metron may send notifications. GPUI does so only when it
//! shows the first one, and that would hide the first alert.

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::NSBundle;

/// Sounds and banners, as `UNAuthorizationOptions` has them.
const SOUND_AND_ALERT: usize = 1 << 1 | 1 << 2;

/// Waits for macOS's notification service, so not on the main thread.
pub fn allow_notices() {
    // Outside an app bundle macOS would end the program for asking.
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let Some(class) = AnyClass::get(c"UNUserNotificationCenter") else {
        return;
    };
    let done = RcBlock::new(|_: Bool, _: *mut AnyObject| ());
    // SAFETY: both methods exist since macOS 10.14 with these arguments. The
    // center lives as long as the app and may be used on any thread; it
    // copies the block, which holds nothing.
    unsafe {
        let center: Retained<AnyObject> = msg_send![class, currentNotificationCenter];
        let _: () = msg_send![
            &*center,
            requestAuthorizationWithOptions: SOUND_AND_ALERT,
            completionHandler: &*done,
        ];
    }
}
