//! The app's windows. Each exists once; all of them share one model and one
//! source of samples.

use std::collections::BTreeMap;

use gpui_kit::{
    Action, ActivationPolicy, AnyWindowHandle, App, AppContext, Bounds, Entity, Global, Pixels,
    TaskExt, TitlebarOptions, WeakEntity, WindowBounds, WindowKind, WindowOptions, point, px, size,
};

use metron_view::timeline::Span;

use crate::history::{History, Source, Subject};
use crate::menu_bar::MenuBar;
use crate::model::Model;
use crate::recorder::Recorder;
use crate::sampling::{Sampling, Viewer};
use crate::window::{self, Insights, Main, Settings, Sources, Timeline, Welcome};
use crate::{look, menus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Main,
    Settings,
    Insights,
    Timeline,
    /// What Metron can read on this computer.
    Sources,
    /// A sheet of the main window.
    Welcome,
}

impl Place {
    /// As the command line calls it.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "main" => Some(Self::Main),
            "settings" => Some(Self::Settings),
            "insights" => Some(Self::Insights),
            "timeline" => Some(Self::Timeline),
            "sources" => Some(Self::Sources),
            "welcome" => Some(Self::Welcome),
            _ => None,
        }
    }

    /// As whom it needs samples.
    fn viewer(self) -> Option<Viewer> {
        match self {
            Self::Main => Some(Viewer::Main),
            Self::Insights => Some(Viewer::Insights),
            Self::Sources => Some(Viewer::Sources),
            // It shows what was recorded, not what is going on.
            Self::Timeline => None,
            Self::Settings | Self::Welcome => None,
        }
    }
}

/// Opens the Timeline at something. Every window's menus and buttons can ask
/// for it.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = metron, no_json)]
pub struct ShowInTimeline(pub Subject);

pub struct Windows {
    pub model: Entity<Model>,
    pub sampling: Entity<Sampling>,
    pub recorder: Entity<Recorder>,
    /// What the Timeline reads.
    pub history: Source,
    /// What the open Timeline shows, and what the next one opens at.
    timeline: WeakEntity<History>,
    opens_at: Option<Subject>,
    /// The main window in the lower right corner, another one in the lower
    /// left, without taking the focus.
    pub is_aside: bool,
    /// The list moves up and down by itself, to measure what that costs.
    pub scrolls: bool,
    /// What the Timeline opens with, if not the last hour.
    pub span: Option<Span>,
    /// Whether the first launch still has to be told what Metron is.
    pub welcomes: bool,
    /// From `begin` on.
    pub menu_bar: Option<Entity<MenuBar>>,
    /// `None` while a window is on its way.
    open: BTreeMap<Place, Option<AnyWindowHandle>>,
}

impl Global for Windows {}

impl Windows {
    pub fn new(
        model: Entity<Model>,
        sampling: Entity<Sampling>,
        recorder: Entity<Recorder>,
        history: Source,
    ) -> Self {
        Self {
            model,
            sampling,
            recorder,
            history,
            timeline: WeakEntity::new_invalid(),
            opens_at: None,
            is_aside: false,
            scrolls: false,
            span: None,
            welcomes: false,
            menu_bar: None,
            open: BTreeMap::new(),
        }
    }
}

/// From now on `show` works, and the app ends with its last window, unless
/// it stays in the menu bar.
pub fn begin(mut windows: Windows, cx: &mut App) {
    let (model, sampling) = (windows.model.clone(), windows.sampling.clone());
    let recorder = windows.recorder.clone();
    let menu_bar = cx.new(|cx| MenuBar::new(model, sampling, recorder, cx));
    windows.menu_bar = Some(menu_bar.clone());
    let recorder = windows.recorder.clone();
    cx.set_global(windows);
    cx.observe(&recorder, |_, cx| welcome(cx)).detach();
    cx.on_action(|_: &menus::ShowMain, cx| show(Place::Main, cx));
    cx.on_action(|_: &menus::ShowSettings, cx| show(Place::Settings, cx));
    cx.on_action(|_: &menus::ShowInsights, cx| show(Place::Insights, cx));
    cx.on_action(|_: &menus::ShowTimeline, cx| show(Place::Timeline, cx));
    cx.on_action(|_: &menus::ShowSources, cx| show(Place::Sources, cx));
    cx.on_action(|at: &ShowInTimeline, cx| show_in_timeline(at.0.clone(), cx));
    cx.on_window_closed(move |cx, id| {
        menu_bar.update(cx, |m, cx| m.window_closed(id, cx));
        let windows = cx.global_mut::<Windows>();
        let is_it = |w: &Option<AnyWindowHandle>| w.is_some_and(|w| w.window_id() == id);
        let place = windows.open.iter().find(|(_, w)| is_it(w)).map(|(p, _)| *p);
        if let Some(place) = place {
            windows.open.remove(&place);
        }
        if let Some(viewer) = place.and_then(Place::viewer) {
            let sampling = windows.sampling.clone();
            sampling.update(cx, |s, cx| s.closed(viewer, cx));
        }
        if place.is_none() || !cx.global::<Windows>().open.is_empty() {
            return;
        }
        if menu_bar.read(cx).is_on() {
            hide_from_dock(cx);
        } else {
            // Nothing would be left to click.
            cx.quit();
        }
    })
    .detach();
}

/// As a click on the icon does.
pub fn show_panel(cx: &mut App) {
    if let Some(menu_bar) = cx.global::<Windows>().menu_bar.clone() {
        menu_bar.update(cx, MenuBar::clicked);
    }
}

/// Only in the menu bar from now on, until a window opens.
pub fn hide_from_dock(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Accessory);
}

/// Whether the Timeline has what is on screen now: unless it is known that
/// nothing records in the background.
pub fn records(cx: &App) -> bool {
    cx.try_global::<Windows>().is_some_and(|windows| {
        let recorder = windows.recorder.read(cx);
        recorder.failure().is_none() && (recorder.status.is_none() || recorder.is_on())
    })
}

/// Where a spike or an alert can be looked at: in the Timeline if that has
/// it, or else in the main window with its list of events.
pub fn show_event(subject: Subject, cx: &mut App) {
    if records(cx) {
        show_in_timeline(subject, cx);
    } else {
        show(Place::Main, cx);
    }
}

/// Opens the Timeline at this, or turns the open one to it.
pub fn show_in_timeline(subject: Subject, cx: &mut App) {
    let Some(windows) = cx.try_global::<Windows>() else {
        return;
    };
    match windows.timeline.upgrade() {
        Some(history) => history.update(cx, |h, cx| h.open(subject, cx)),
        None => cx.global_mut::<Windows>().opens_at = Some(subject),
    }
    show(Place::Timeline, cx);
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
    // The system may have become light or dark while there was no window.
    let theme = windows.model.read(cx).settings().theme;
    look::choose(theme, cx);
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.global_mut::<Windows>().open.insert(place, None);
    match place {
        Place::Main => open_main(cx),
        Place::Settings => open_settings(cx),
        Place::Insights => open_insights(cx),
        Place::Timeline => open_timeline(cx),
        Place::Sources => open_sources(cx),
        Place::Welcome => open_welcome(cx),
    }
}

/// Welcomes the user once, as soon as it is known whether the recorder is on
/// and the main window is in front: the sheet belongs to it.
pub fn welcome(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let main = windows.open.get(&Place::Main).copied().flatten();
    let (true, Some(main)) = (windows.welcomes, main) else {
        return;
    };
    let recorder = windows.recorder.read(cx);
    if recorder.status.is_none() && recorder.failure().is_none() {
        return;
    }
    let (is_on, model) = (recorder.is_on(), windows.model.clone());
    if is_on {
        // Whoever turned it on has made the choice already.
        cx.global_mut::<Windows>().welcomes = false;
        model.update(cx, |m, _| m.change(|s| s.welcomed = true));
        return;
    }
    // The window may be the one that asks, and then it is busy.
    cx.defer(move |cx| {
        let is_active = main.update(cx, |_, window, _| window.is_window_active());
        if is_active.unwrap_or(false) && cx.global::<Windows>().welcomes {
            cx.global_mut::<Windows>().welcomes = false;
            show(Place::Welcome, cx);
        }
    });
}

fn is_open(place: Place, window: AnyWindowHandle, cx: &mut App) {
    cx.global_mut::<Windows>().open.insert(place, Some(window));
}

fn open_main(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, sampling) = (windows.model.clone(), windows.sampling.clone());
    let (is_aside, scrolls) = (windows.is_aside, windows.scrolls);
    let frame = model.read(cx).settings().window.clone();
    let (display, mut bounds) = window::place(frame.as_ref(), window::USUAL, cx);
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
        ..window::options(crate::NAME)
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Main, window.window_handle(), cx);
        cx.new(|cx| {
            let mut main = Main::new(model, window, cx);
            main.sample(sampling, window, cx);
            if scrolls {
                main.keep_scrolling(window);
            }
            cx.observe_window_activation(window, |_, _, cx| welcome(cx))
                .detach();
            main
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}

/// Where a window opens, and whether it takes the focus: see `is_aside`.
fn beside(usual: Bounds<Pixels>, cx: &App) -> (Bounds<Pixels>, bool) {
    match cx.primary_display() {
        Some(screen) if cx.global::<Windows>().is_aside => {
            let corner = screen.bounds().bottom_left();
            let origin = point(corner.x, corner.y - usual.size.height);
            (Bounds::new(origin, usual.size), false)
        }
        _ => (usual, true),
    }
}

fn open_insights(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, sampling) = (windows.model.clone(), windows.sampling.clone());
    let frame = model.read(cx).settings().insights_window.clone();
    let (display, bounds) = window::place(frame.as_ref(), Insights::SIZE, cx);
    let (bounds, focus) = beside(bounds, cx);
    // First, so that the window has its figures from the start.
    sampling.update(cx, |s, cx| s.seen(Viewer::Insights, true, cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        window_min_size: Some(Insights::LEAST),
        focus,
        ..window::options("Insights")
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Insights, window.window_handle(), cx);
        cx.new(|cx| {
            let mut insights = Insights::new(model, window, cx);
            insights.sample(sampling, window, cx);
            insights
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}

fn open_timeline(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, recorder) = (windows.model.clone(), windows.recorder.clone());
    let source = windows.history.clone();
    let frame = model.read(cx).settings().timeline_window.clone();
    let (display, bounds) = window::place(frame.as_ref(), Timeline::SIZE, cx);
    let (bounds, focus) = beside(bounds, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        window_min_size: Some(Timeline::LEAST),
        focus,
        titlebar: Some(TitlebarOptions {
            title: Some(Timeline::TITLE.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Timeline, window.window_handle(), cx);
        // What it has read goes with the window.
        let history = cx.new(|cx| {
            let mut history = History::new(source);
            if let Some(span) = cx.global::<Windows>().span {
                history.show(span, cx);
            }
            if let Some(subject) = cx.global_mut::<Windows>().opens_at.take() {
                history.open(subject, cx);
            }
            history
        });
        cx.global_mut::<Windows>().timeline = history.downgrade();
        cx.new(|cx| {
            let mut timeline = Timeline::new(model, history, recorder, window, cx);
            timeline.follow(window, cx);
            timeline
        })
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}

fn open_sources(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, sampling) = (windows.model.clone(), windows.sampling.clone());
    sampling.update(cx, |s, cx| s.seen(Viewer::Sources, true, cx));
    let (bounds, focus) = beside(Bounds::centered(None, Sources::SIZE, cx), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(Sources::LEAST),
        focus,
        titlebar: Some(TitlebarOptions {
            title: Some(Sources::TITLE.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Sources, window.window_handle(), cx);
        cx.new(|cx| {
            let mut sources = Sources::new(model, window, cx);
            sources.sample(sampling, window, cx);
            sources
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

fn open_welcome(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (model, recorder) = (windows.model.clone(), windows.recorder.clone());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            Welcome::SIZE,
            cx,
        ))),
        kind: WindowKind::Dialog,
        titlebar: None,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        is_open(Place::Welcome, window.window_handle(), cx);
        cx.new(|cx| Welcome::new(model, recorder, window, cx))
    });
    cx.spawn(async move |_| opened.await.map(|_| ()))
        .detach_and_log_err(cx);
}
