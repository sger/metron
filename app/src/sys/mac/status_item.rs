//! Metron in the menu bar. AppKit draws the icon there and says when it is
//! clicked; the panel below it is a window of the app's own.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSCellImagePosition, NSColor, NSCompositingOperation, NSEvent, NSEventMask,
    NSFont, NSFontWeightRegular, NSImage, NSRectFillUsingOperation, NSScreen, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSNumber, NSObject, NSRect, NSSize, NSString, ns_string};

use metron_view::events::MarkerKind;

use crate::menu_bar::{Label, Spot};

const ICON: &[u8] = include_bytes!("../../../icons/cpu.svg");
const SIDE: f64 = 17.;

define_class!(
    // SAFETY: NSObject asks nothing of the classes made from it, and this
    // one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Box<dyn Fn()>]
    struct Target;

    impl Target {
        // SAFETY: the signature of every AppKit action.
        #[unsafe(method(clicked:))]
        fn clicked(&self, _: Option<&AnyObject>) {
            (self.ivars())();
        }
    }
);

/// It is there until it is dropped.
pub struct StatusItem {
    item: Retained<NSStatusItem>,
    /// The button doesn't keep it.
    _target: Retained<Target>,
    main: MainThreadMarker,
}

impl Drop for StatusItem {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

impl StatusItem {
    /// `clicked` runs on the main thread. `None` away from it.
    pub fn new(clicked: impl Fn() + 'static) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let target = Target::alloc(main).set_ivars(Box::new(clicked));
        // SAFETY: NSObject's `init`, on an object that has its variables.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        let button = item.button(main)?;
        // SAFETY: the target has this action and lives as long as the item.
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(clicked:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        button.setImagePosition(NSCellImagePosition::ImageLeading);
        let size = NSFont::menuBarFontOfSize(0.).pointSize();
        // SAFETY: a constant of the framework.
        let weight = unsafe { NSFontWeightRegular };
        button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
            size, weight,
        )));
        Some(Self {
            item,
            _target: target,
            main,
        })
    }

    pub fn show(&self, label: &Label) {
        let Some(button) = self.item.button(self.main) else {
            return;
        };
        let color = label.attention.map(|attention| match attention {
            MarkerKind::Alert => NSColor::systemRedColor(),
            MarkerKind::Spike => NSColor::systemOrangeColor(),
        });
        button.setImage(icon(color).as_deref());
        button.setTitle(&NSString::from_str(&label.text()));
        button.setAccessibilityLabel(Some(&NSString::from_str(&label.spoken())));
    }

    /// Looks pressed while its panel is open.
    pub fn press(&self, is_pressed: bool) {
        if let Some(button) = self.item.button(self.main) {
            button.highlight(is_pressed);
        }
    }

    /// Where it is now, if it is on any screen.
    pub fn spot(&self) -> Option<Spot> {
        let window = self.item.button(self.main)?.window()?;
        let (frame, screen) = (window.frame(), window.screen()?);
        let whole = screen.frame();
        // AppKit counts from the lower left corner.
        let bottom = whole.origin.y + whole.size.height - frame.origin.y;
        Some(Spot {
            screen: number(&screen)?,
            x: (frame.origin.x - whole.origin.x) as f32,
            bottom: bottom as f32,
            width: frame.size.width as f32,
        })
    }
}

/// How GPUI names a screen.
fn number(screen: &NSScreen) -> Option<u64> {
    let number = screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    Some(u64::from(number.downcast::<NSNumber>().ok()?.as_u32()))
}

/// Without a colour it is a template, which the menu bar draws in its own.
fn icon(color: Option<Retained<NSColor>>) -> Option<Retained<NSImage>> {
    let plain = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(ICON))?;
    let size = NSSize::new(SIDE, SIDE);
    plain.setSize(size);
    let Some(color) = color else {
        plain.setTemplate(true);
        return Some(plain);
    };
    let draw = RcBlock::new(move |all: NSRect| {
        plain.drawInRect(all);
        color.set();
        NSRectFillUsingOperation(all, NSCompositingOperation::SourceIn);
        Bool::YES
    });
    Some(NSImage::imageWithSize_flipped_drawingHandler(
        size, false, &draw,
    ))
}

/// Listens until it is dropped.
pub struct ClickWatch(Retained<AnyObject>);

impl Drop for ClickWatch {
    fn drop(&mut self) {
        // SAFETY: it is what `addGlobalMonitor…` handed out, removed once.
        unsafe { NSEvent::removeMonitor(&self.0) };
    }
}

/// Calls `tell` for every click outside Metron. macOS needs no permission
/// for this: it says that there was one, and the app never sees what for.
pub fn watch_clicks_elsewhere(tell: impl Fn() + 'static) -> Option<ClickWatch> {
    let block = RcBlock::new(move |_: NonNull<NSEvent>| tell());
    let clicks = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    NSEvent::addGlobalMonitorForEventsMatchingMask_handler(clicks, &block).map(ClickWatch)
}
