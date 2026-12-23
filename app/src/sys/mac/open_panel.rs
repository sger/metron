//! Asks for a recording in macOS's own dialog. GPUI's can neither say which
//! files are meant nor where to begin.

use std::cell::Cell;
use std::path::PathBuf;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSModalResponse, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSString, NSURL};

use crate::history::Chosen;
use crate::sampling::Shelf;

const MESSAGE: &str = "Choose a recording. Its “-procs” file is found by itself.";

/// Opens it on the window in front; `done` hears of a file, not of Cancel.
pub fn choose_recording(done: Chosen) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(window) = app.keyWindow().or_else(|| app.mainWindow()) else {
        return;
    };
    let panel = NSOpenPanel::openPanel(main);
    panel.setMessage(Some(&NSString::from_str(MESSAGE)));
    // The newer way needs another package, only for the name of this type.
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
        "csv",
    )])));
    let folder = Shelf::usual(false).folder;
    if folder.is_dir() {
        let path = NSString::from_str(&folder.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&path)));
    }
    let done = Cell::new(Some(done));
    let of = panel.clone();
    let answered = RcBlock::new(move |answer: NSModalResponse| {
        let path = of.URL().and_then(|url| url.path());
        if let (true, Some(path), Some(done)) = (answer == NSModalResponseOK, path, done.take()) {
            done(PathBuf::from(path.to_string()));
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &answered);
}
