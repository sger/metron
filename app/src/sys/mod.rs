//! What the operating system does for the app beyond GPUI. This is the only
//! place in the app with `unsafe`.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{
    ClickWatch, Processes, StatusItem, allow_notices, app_icon, ask, choose_recording, clock,
    computer, dialog, old_settings, reveal, show_about, signature, signature_problem,
    started_at_login, watch_clicks_elsewhere, watch_front_app,
};

#[cfg(not(target_os = "macos"))]
mod other {
    use std::path::Path;

    use crate::actions::{Dialog, Identity, Question, Refusal, Signal, System};
    use crate::menu_bar::{Label, Spot};

    pub fn app_icon(_: &Path, _: i16) -> Option<Vec<u8>> {
        None
    }

    pub fn clock() -> metron_view::Clock {
        metron_view::Clock::default()
    }

    pub fn computer() -> crate::reads::Computer {
        (crate::reads::Reads::default().computer)()
    }

    pub fn show_about() {}

    pub fn allow_notices() {}

    pub struct FrontApp {
        pub pid: i32,
        pub name: String,
        pub bundle: String,
    }

    pub struct FrontWatch;

    pub fn watch_front_app(_: impl Fn(FrontApp) + 'static) -> FrontWatch {
        FrontWatch
    }

    /// Comes with Windows' own (W2).
    pub struct StatusItem;

    impl StatusItem {
        pub fn new(_: impl Fn() + 'static) -> Option<Self> {
            None
        }

        pub fn show(&self, _: &Label) {}

        pub fn press(&self, _: bool) {}

        pub fn spot(&self) -> Option<Spot> {
            None
        }
    }

    pub struct ClickWatch;

    pub fn watch_clicks_elsewhere(_: impl Fn() + 'static) -> Option<ClickWatch> {
        None
    }

    pub fn started_at_login() -> bool {
        false
    }

    /// There was no older app.
    pub fn old_settings() -> Option<serde_json::Map<String, serde_json::Value>> {
        None
    }

    pub fn reveal(_: &[String]) {}

    pub fn signature(_: &str) -> Option<crate::signature::Signature> {
        None
    }

    pub fn signature_problem(_: &str) -> Option<String> {
        None
    }

    pub fn dialog(_: &Question) -> Option<Dialog> {
        None
    }

    pub fn ask(_: Question, _: Box<dyn FnOnce(bool)>) {}

    pub fn choose_recording(_: crate::history::Chosen) {}

    /// Refuses everything until this system has its own.
    pub struct Processes;

    impl System for Processes {
        fn user(&self) -> u32 {
            u32::MAX
        }

        fn identity(&self, _: i32) -> Result<Identity, Refusal> {
            Err(Refusal::NotYours)
        }

        fn is_app(&self, _: i32) -> bool {
            false
        }

        fn is_main(&self, _: i32, _: &str) -> bool {
            false
        }

        fn ask_to_quit(&self, _: i32) -> bool {
            false
        }

        fn send(&self, _: Signal, _: i32) -> Result<(), Refusal> {
            Err(Refusal::NotYours)
        }

        fn set_background(&self, _: i32, _: bool) -> Result<(), Refusal> {
            Err(Refusal::NotYours)
        }

        fn children(&self, _: i32) -> Vec<i32> {
            vec![]
        }

        fn show(&self, question: Question, done: Box<dyn FnOnce(bool)>) {
            ask(question, done);
        }
    }
}
#[cfg(not(target_os = "macos"))]
pub use other::{
    ClickWatch, Processes, StatusItem, allow_notices, app_icon, ask, choose_recording, clock,
    computer, dialog, old_settings, reveal, show_about, signature, signature_problem,
    started_at_login, watch_clicks_elsewhere, watch_front_app,
};
