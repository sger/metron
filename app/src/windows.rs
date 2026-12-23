//! The app's windows. Each exists once; all of them share one model and one
//! source of samples.

use std::collections::BTreeMap;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Global, TaskExt, WindowBounds, WindowOptions,
    point, px, size,
};

use crate::menus;
use crate::model::Model;
use crate::recorder::Recorder;
use crate::sampling::{Sampling, Viewer};
use crate::window::{self, Main, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Main,
    Settings,
}

impl Place {
    /// As the command line calls it.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "main" => Some(Self::Main),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

pub struct Windows {
    pub model: Entity<Model>,
    pub sampling: Entity<Sampling>,
    pub recorder: Entity<Recorder>,
    /// In the lower right corner, without taking the focus.
    pub is_aside: bool,
    /// `None` while a window is on its way.
    open: BTreeMap<Place, Option<AnyWindowHandle>>,
}

impl Global for Windows {}

impl Windows {
    pub fn new(
        model: Entity<Model>,
        sampling: Entity<Sampling>,
        recorder: Entity<Recorder>,
    ) -> Self {
        Self {
            model,
            sampling,
            recorder,
            is_aside: false,
            open: BTreeMap::new(),
        }
    }
}

/// From now on `show` works, and the app ends with its last window.
pub fn begin(windows: Windows, cx: &mut App) {
    cx.set_global(windows);
    cx.on_action(|_: &menus::ShowMain, cx| show(Place::Main, cx));
    cx.on_action(|_: &menus::ShowSettings, cx| show(Place::Settings, cx));
    cx.on_window_closed(|cx, id| {
        let windows = cx.global_mut::<Windows>();
        let is_it = |w: &Option<AnyWindowHandle>| w.is_some_and(|w| w.window_id() == id);
        let place = windows.open.iter().find(|(_, w)| is_it(w)).map(|(p, _)| *p);
        if let Some(place) = place {
            windows.open.remove(&place);
        }
        if place == Some(Place::Main) {
            let sampling = windows.sampling.clone();
            sampling.update(cx, |s, cx| s.closed(Viewer::Main, cx));
        }
        // Without a menu-bar icon nothing would be left to click.
        if cx.global::<Windows>().open.is_empty() {
            cx.quit();
        }
    })
    .detach();
}

/// Opens it, or brings it to the front if it is open.
pub fn show(place: Place, cx: &mut App) {
    let Some(windows) = cx.try_global::<Windows>() else {
        return;
    };
    match windows.open.get(&place) {
        Some(None) => return,
        Some(Some(window)) => {
            let window = *window;
            let _ = window.update(cx, |_, window, _| window.activate_window());
            return;
        }
        None => {}
    }
    cx.global_mut::<Windows>().open.insert(place, None);
    match place {
        Place::Main => open_main(cx),
        Place::Settings => open_settings(cx),
    }
}

fn is_open(place: Place, window: AnyWindowHandle, cx: &mut App) {
    cx.global_mut::<Windows>().open.insert(place, Some(window));
}

fn open_main(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, sampling) = (windows.model.clone(), windows.sampling.clone());
    let is_aside = windows.is_aside;
    let frame = model.read(cx).settings().window.clone();
    let (display, mut bounds) = window::place(frame.as_ref(), cx);
    if is_aside && let Some(screen) = cx.primary_display() {
        let corner = screen.bounds().bottom_right();
        let room = bounds.size;
        bounds = Bounds::new(point(corner.x - room.width, corner.y - room.height), room);
    }
    sampling.update(cx, |s, cx| s.seen(Viewer::Main, true, cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        window_min_size: Some(size(px(900.), px(640.))),
        focus: !is_aside,
        ..window::options()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Main, window.window_handle(), cx);
        cx.new(|cx| {
            let mut main = Main::new(model, window, cx);
            main.sample(sampling, window, cx);
            main
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}

fn open_settings(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, recorder) = (windows.model.clone(), windows.recorder.clone());
    let bounds = Bounds::centered(None, Settings::SIZE, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        is_resizable: false,
        is_minimizable: false,
        ..Settings::options()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Settings, window.window_handle(), cx);
        cx.new(|cx| {
            let mut settings = Settings::new(model, recorder, window, cx);
            settings.follow(window, cx);
            settings
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}
