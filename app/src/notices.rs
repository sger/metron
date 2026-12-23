//! macOS's notifications, for alerts that ask for one.

use gpui_kit::{App, AppContext, SystemNotification};
use metron_model::{AlertRule, Event};

use crate::windows::{self, Place};
use crate::{NAME, sys};

pub fn post(alert: &Event, cx: &App) {
    cx.show_system_notification(SystemNotification {
        tag: format!("alert-{}-{}", alert.time_ms, alert.name).into(),
        title: format!("{NAME} alert: {}", alert.name).into(),
        body: alert.detail.clone().into(),
        actions: vec![],
    });
}

/// The same as in the bundle.
const ID: &str = "com.spirosgerokostas.metron.next";

/// A click on one leads to the window with its event.
pub fn listen(cx: &App) {
    cx.set_app_identity(ID, NAME);
    cx.on_system_notification_response(|_, cx| {
        windows::show(Place::Main, cx);
        cx.activate(true);
    });
}

/// Asks for permission as soon as a rule wants to notify, not only when it
/// fires. macOS asks the user once and remembers the answer.
pub fn ask_for(rules: &[AlertRule], cx: &App) {
    if rules.iter().any(|r| r.enabled && r.notify) {
        cx.background_spawn(async { sys::allow_notices() }).detach();
    }
}
