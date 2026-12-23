//! Questions in macOS's own dialog. GPUI's own always gives Return to the
//! first button, which must not be Force Quit.

use std::cell::Cell;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSButton, NSModalResponse,
    NSWindow,
};
use objc2_foundation::NSString;

use crate::actions::{Answer, Dialog, Question};

fn alert(question: &Question, main: MainThreadMarker) -> Retained<NSAlert> {
    let text = NSString::from_str;
    let alert = NSAlert::new(main);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&text(&question.title));
    alert.setInformativeText(&text(&question.text));
    let title = match question.answer {
        // macOS adds OK itself.
        Answer::Fine => return alert,
        Answer::Quit => "Quit",
        Answer::ForceQuit => "Force Quit",
        Answer::DeleteHistory => "Delete History",
    };
    let agree = alert.addButtonWithTitle(&text(title));
    let cancel = alert.addButtonWithTitle(&text("Cancel"));
    if question.answer.is_final() {
        agree.setHasDestructiveAction(true);
        // Return must not end something for good.
        agree.setKeyEquivalent(&text(""));
        cancel.setKeyEquivalent(&text("\r"));
    }
    alert
}

/// Its title, text and buttons with their keys, for the tests. Only on the
/// main thread.
pub fn dialog(question: &Question) -> Option<Dialog> {
    let alert = alert(question, MainThreadMarker::new()?);
    let buttons = alert.buttons();
    let parts = |b: Retained<NSButton>| (b.title().to_string(), b.keyEquivalent().to_string());
    Some(Dialog {
        title: alert.messageText().to_string(),
        text: alert.informativeText().to_string(),
        buttons: buttons.iter().map(parts).collect(),
    })
}

/// Metron's window, also while another app is in front.
fn window(app: &NSApplication) -> Option<Retained<NSWindow>> {
    let seen = || app.windows().iter().find(|w| w.isVisible());
    app.mainWindow().or_else(|| app.keyWindow()).or_else(seen)
}

/// Asks on the window, which stays alive meanwhile. `done` hears whether the
/// user agreed.
pub fn ask(question: Question, done: Box<dyn FnOnce(bool)>) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = window(&NSApplication::sharedApplication(main)) else {
        return;
    };
    let done = Cell::new(Some(done));
    let answered = RcBlock::new(move |answer: NSModalResponse| {
        if let Some(done) = done.take() {
            done(answer == NSAlertFirstButtonReturn);
        }
    });
    alert(&question, main).beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}
