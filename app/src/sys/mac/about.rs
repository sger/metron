//! The standard About panel, with what Metron never does. The README says
//! the same; change both.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAboutPanelOptionCredits, NSApplication, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSLinkAttributeName, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSTextAlignment,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSMutableAttributedString, NSString, NSURL,
};

const TEXT: &str = "\
Metron changes only what you click, never by itself. Quit always asks first.
No sudo, no kernel extension, no telemetry, no network connections.
It never keeps command lines or looks at what goes over the network.
Background recording is off until you turn it on, and stays on this Mac.
";

pub fn show_about() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let credits: Retained<AnyObject> = credits().into();
    let app = NSApplication::sharedApplication(main);
    // SAFETY: AppKit's constant, and an attributed string is what it wants
    // for the credits.
    unsafe {
        let options = NSDictionary::from_retained_objects(&[NSAboutPanelOptionCredits], &[credits]);
        app.orderFrontStandardAboutPanelWithOptions(&options);
    }
}

fn credits() -> Retained<NSMutableAttributedString> {
    let centred = NSMutableParagraphStyle::new();
    centred.setAlignment(NSTextAlignment::Center);
    centred.setParagraphSpacing(6.0);
    let font = NSFont::systemFontOfSize(NSFont::smallSystemFontSize());
    let part = |text: &str, link: Option<&str>| {
        // SAFETY: AppKit's constants.
        let mut names = unsafe {
            vec![
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSParagraphStyleAttributeName,
            ]
        };
        let mut values: Vec<Retained<AnyObject>> = vec![
            font.clone().into(),
            NSColor::labelColor().into(),
            centred.clone().into(),
        ];
        let link = link.and_then(|link| NSURL::URLWithString(&NSString::from_str(link)));
        if let Some(link) = link {
            // SAFETY: the same.
            names.push(unsafe { NSLinkAttributeName });
            values.push(link.into());
        }
        let style = NSDictionary::from_retained_objects(&names, &values);
        // SAFETY: each value has the type AppKit wants for its name.
        unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(text),
                Some(&style),
            )
        }
    };
    let text = NSMutableAttributedString::new();
    text.appendAttributedString(&part(TEXT, None));
    text.appendAttributedString(&part("Source code on GitHub", Some(crate::HOME)));
    text
}
