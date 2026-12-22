//! Which app is in front, and showing files in Finder.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceApplicationKey,
    NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSArray, NSNotification, NSString, NSURL};

/// An app that has just come to the front.
pub struct FrontApp {
    pub pid: i32,
    pub name: String,
    pub bundle: String,
}

/// Listens until it is dropped.
pub struct FrontWatch(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Drop for FrontWatch {
    fn drop(&mut self) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let observer: &AnyObject = self.0.as_ref();
        // SAFETY: it is what the same center handed out.
        unsafe { center.removeObserver(observer) };
    }
}

/// Calls `tell` on the main thread for every app that comes to the front.
pub fn watch_front_app(tell: impl Fn(FrontApp) + 'static) -> FrontWatch {
    let block = RcBlock::new(move |note: NonNull<NSNotification>| {
        // SAFETY: macOS hands over a notification that lives during the call.
        let info = unsafe { note.as_ref() }.userInfo();
        // SAFETY: a constant of the framework.
        let key: &AnyObject = unsafe { NSWorkspaceApplicationKey };
        let app = info.and_then(|info| info.objectForKey(key));
        let Some(app) = app.and_then(|app| app.downcast::<NSRunningApplication>().ok()) else {
            return;
        };
        let pid = app.processIdentifier();
        let bundle = app.bundleIdentifier().map(|b| b.to_string());
        let name = app.localizedName().map(|n| n.to_string());
        let name = name.or_else(|| bundle.clone());
        tell(FrontApp {
            pid,
            name: name.unwrap_or_else(|| format!("pid {pid}")),
            bundle: bundle.unwrap_or_default(),
        });
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: without a queue the block runs where the notification is
    // posted, which for these is the main thread, where it was made.
    let observer = unsafe {
        let name = NSWorkspaceDidActivateApplicationNotification;
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
    };
    FrontWatch(observer)
}

/// Opens Finder with these files selected.
pub fn reveal(files: &[String]) {
    let url = |file: &String| NSURL::fileURLWithPath(&NSString::from_str(file));
    let files: Vec<_> = files.iter().map(url).collect();
    let files = NSArray::from_retained_slice(&files);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&files);
}
