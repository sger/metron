//! What the operating system does for the app beyond GPUI. This is the only
//! place in the app with `unsafe`.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{app_icon, clock, show_about};

#[cfg(not(target_os = "macos"))]
mod other {
    use std::path::Path;

    pub fn app_icon(_: &Path) -> Option<Vec<u8>> {
        None
    }

    pub fn clock() -> metron_view::Clock {
        metron_view::Clock::default()
    }

    pub fn show_about() {}
}
#[cfg(not(target_os = "macos"))]
pub use other::{app_icon, clock, show_about};
