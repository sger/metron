//! macOS's notifications, for alerts that ask for one.

use gpui_kit::{App, AppContext, SystemNotification};
use metron_model::{AlertRule, Event};

use crate::history::Subject;
use crate::windows;
use crate::{NAME, sys};

/// It is all that comes back when the user clicks a notification, perhaps
/// after Metron was closed.
fn tag(alert: &Event) -> String {
    format!("alert-{}-{}", alert.time_ms, alert.name)
}

/// What the notification with this tag was about.
fn subject(tag: &str) -> Option<Subject> {
    let (time, name) = tag.strip_prefix("alert-")?.split_once('-')?;
    Some(Subject::Moment(time.parse().ok()?, vec![name.to_owned()]))
}

pub fn post(alert: &Event, cx: &App) {
    cx.show_system_notification(SystemNotification {
        tag: tag(alert).into(),
        title: format!("{NAME} alert: {}", alert.name).into(),
        body: alert.detail.clone().into(),
        actions: vec![],
    });
}

/// The same as in the bundle.
const ID: &str = "com.spirosgerokostas.metron.next";

/// A click on one leads to its moment.
pub fn listen(cx: &App) {
    cx.set_app_identity(ID, NAME);
    cx.on_system_notification_response(|response, cx| {
        match subject(&response.tag) {
            Some(subject) => windows::show_event(subject, cx),
            None => windows::show(windows::Place::Main, cx),
        }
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

#[cfg(test)]
mod tests {
    use super::{subject, tag};
    use crate::history::Subject;
    use metron_model::{Event, EventKind};

    #[test]
    fn a_notification_knows_its_alert() {
        let alert = |name: &str| Event {
            time_ms: 1_768_470_000_000,
            kind: EventKind::Alert,
            pid: None,
            name: name.into(),
            detail: "≥ 400% CPU for 30 s".into(),
        };
        for name in ["comp*", "a-b-c", ""] {
            let expected = Subject::Moment(1_768_470_000_000, vec![name.into()]);
            assert_eq!(subject(&tag(&alert(name))), Some(expected));
        }
        for other in ["", "alert-", "alert-x-comp", "news-1-comp"] {
            assert_eq!(subject(other), None);
        }
    }
}
