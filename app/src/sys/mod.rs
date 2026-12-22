//! What the operating system does for the app beyond GPUI. This is the only
//! place in the app with `unsafe`.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{app_icon, clock, reveal, show_about, signature, signature_problem, watch_front_app};

#[cfg(not(target_os = "macos"))]
mod other {
    use std::path::Path;

    pub fn app_icon(_: &Path, _: i16) -> Option<Vec<u8>> {
        None
    }

    pub fn clock() -> metron_view::Clock {
        metron_view::Clock::default()
    }

    pub fn show_about() {}

    pub struct FrontApp {
        pub pid: i32,
        pub name: String,
        pub bundle: String,
    }

    pub struct FrontWatch;

    pub fn watch_front_app(_: impl Fn(FrontApp) + 'static) -> FrontWatch {
        FrontWatch
    }

    pub fn reveal(_: &[String]) {}

    pub fn signature(_: &str) -> Option<crate::signature::Signature> {
        None
    }

    pub fn signature_problem(_: &str) -> Option<String> {
        None
    }
}
#[cfg(not(target_os = "macos"))]
pub use other::{
    app_icon, clock, reveal, show_about, signature, signature_problem, watch_front_app,
};
