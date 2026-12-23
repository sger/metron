//! Metron's app: one interface with GPUI for macOS, Windows and Linux.
//!
//! `model` holds what the window shows and `metron-view` decides how it is
//! arranged and said; `window` only draws. `sys` is the only place with
//! `unsafe`.

#![deny(unsafe_code)]

pub mod actions;
pub mod demo;
mod draw;
pub mod feed;
pub mod history;
pub mod icons;
pub mod look;
mod menu_bar;
mod menus;
pub mod model;
mod notices;
mod old_settings;
pub mod reads;
pub mod recorder;
mod sampling;
pub mod settings;
pub mod signature;
mod sys;
#[cfg(test)]
mod testing;
pub mod window;
mod windows;

use gpui_kit::{App, AppContext, Entity};
use metron_model::{Event, EventKind};
use std::path::PathBuf;
use std::time::Duration;

use actions::Actions;
use history::{Source, Subject};
use metron_view::timeline::Span;
use model::Model;
use reads::Reads;
use recorder::Recorder;
use sampling::{Sampling, Shelf, Viewer, now_ms};
use settings::{Settings, SettingsFile};
use windows::{Place, Windows};

pub const NAME: &str = "Metron";
/// The bundle's, and where 0.2.0 kept its settings.
const ID: &str = "com.spirosgerokostas.metron";
const HOME: &str = "https://github.com/sger/metron";

/// `-demo` shows made-up data and keeps no settings, and `-settings <file>`
/// uses other ones. For `scripts/app-cost.sh`: `-aside` puts the window into
/// the lower right corner without taking the focus, `-inspect` selects the app
/// itself, `-record <folder>` starts a recording there, `-open settings` opens
/// that window too, and `-closed` opens none if Metron is in the menu bar.
/// `-panel` opens the panel there. `-history <folder>` shows another history
/// in the Timeline, `-draw <name,name>` opens that with these lines, and
/// `-span 7` with so many days.
/// `-scroll` keeps the list moving.
struct Options {
    demo: bool,
    aside: bool,
    inspects: bool,
    scrolls: bool,
    records: Option<PathBuf>,
    history: Option<PathBuf>,
    settings: Option<PathBuf>,
    opens: Vec<Place>,
    closed: bool,
    panel: bool,
    draws: Vec<String>,
    span: Option<Span>,
}

impl Options {
    fn read(args: impl Iterator<Item = String>) -> Self {
        let args: Vec<String> = args.collect();
        let has = |name: &str| args.iter().any(|a| a == name);
        let demo = has("-demo");
        let place = |name: &str| {
            let at = args.iter().position(|a| a == name)?;
            args.get(at + 1).map(PathBuf::from)
        };
        let words = |name: &str| -> Vec<String> {
            let words = place(name);
            let words = words.as_ref().and_then(|w| w.to_str()).unwrap_or_default();
            let words = words.split(',').filter(|w| !w.is_empty());
            words.map(str::to_owned).collect()
        };
        let usual = || (!demo).then(SettingsFile::usual_place).flatten();
        Self {
            demo,
            aside: has("-aside"),
            inspects: has("-inspect"),
            scrolls: has("-scroll"),
            records: place("-record"),
            history: place("-history"),
            settings: place("-settings").or_else(usual),
            closed: has("-closed"),
            panel: has("-panel"),
            draws: words("-draw"),
            span: words("-span").first().and_then(|days| match days.as_str() {
                "1" => Some(Span::Day),
                "7" => Some(Span::Week),
                "30" => Some(Span::Month),
                _ => None,
            }),
            opens: words("-open")
                .iter()
                .filter_map(|w| Place::named(w))
                .collect(),
        }
    }
}

/// For the first start of this app.
fn first_settings() -> Settings {
    sys::old_settings().map_or_else(Settings::default, |old| old_settings::taken_over(&old))
}

/// Notes whenever another app comes to the front.
fn follow_front_app(model: &Entity<Model>, cx: &mut App) {
    let (model, app) = (model.downgrade(), cx.to_async());
    let watch = sys::watch_front_app(move |front| {
        let event = Event {
            time_ms: now_ms(),
            kind: EventKind::Frontmost,
            pid: Some(front.pid),
            name: front.name,
            detail: front.bundle,
        };
        // Not from in here: the app may be busy with something else. The
        // next sample shows it.
        let model = model.clone();
        app.spawn(async move |cx| model.update(cx, |model, _| model.note(event)))
            .detach();
    });
    cx.on_app_quit(move |_| {
        let _ = &watch;
        async {}
    })
    .detach();
}

/// What the user paused goes on without Metron, which couldn't resume it any
/// more.
fn tidy_up_on_quit(model: &Entity<Model>, cx: &mut App) {
    let model = model.clone();
    cx.on_app_quit(move |cx| {
        model.update(cx, |model, _| {
            model.resume_all(now_ms());
            model.save();
        });
        async {}
    })
    .detach();
}

pub fn run() {
    let options = Options::read(std::env::args());
    let app = gpui_kit::application().with_assets(icons::Assets);
    // A click on the icon in the Dock.
    app.on_reopen(|cx| windows::show(Place::Main, cx));
    app.run(move |cx| {
        gpui_kit::init(cx);
        menus::init(cx);

        let is_usual = options.settings == SettingsFile::usual_place();
        let (mut file, settings) = SettingsFile::open(options.settings, first_settings);
        if is_usual && !options.demo {
            file.share_rules();
        }
        look::choose(settings.theme, cx);
        let mut shown = Model::new(file, settings);
        shown.reads = if options.demo {
            demo::READS
        } else {
            Reads::REAL
        };
        shown.actions = if options.demo {
            Actions::new(demo::Pretend::asking())
        } else {
            Actions::real()
        };
        if options.inspects {
            shown.select(i32::try_from(std::process::id()).ok());
        }
        // Also after a start with an older app's settings.
        shown.save();
        let model = cx.new(|_| shown);
        let mut shelf = Shelf::usual(options.demo);
        let records = options.records.is_some();
        shelf.folder = options.records.unwrap_or(shelf.folder);
        let sampling = cx.new(|cx| Sampling::new(model.clone(), options.demo, shelf, cx));
        if records {
            sampling.update(cx, |s, cx| s.toggle_recording(cx));
        }
        if !options.demo {
            follow_front_app(&model, cx);
        }

        tidy_up_on_quit(&model, cx);
        let recorder = cx.new(|cx| {
            let mut recorder = if options.demo {
                demo::recorder(demo::recorder_status())
            } else {
                Recorder::real()
            };
            recorder.begin(model.clone(), cx);
            recorder
        });
        notices::listen(cx);
        let history = match options.history {
            Some(folder) => Source::of(folder),
            None if options.demo => demo::history::source(),
            None => Source::real(),
        };
        let mut shared = Windows::new(model.clone(), sampling.clone(), recorder, history);
        shared.span = options.span;
        shared.is_aside = options.aside;
        shared.scrolls = options.scrolls;
        shared.welcomes = !options.demo && !model.read(cx).settings().welcomed;
        windows::begin(shared, cx);
        notices::ask_for(&model.read(cx).settings().alert_rules, cx);
        if options.panel {
            // The icon needs a moment to get its place.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                cx.update(windows::show_panel);
            })
            .detach();
        }
        let has_icon = model.read(cx).settings().shows_menu_bar;
        if has_icon && (options.closed || sys::started_at_login()) {
            sampling.update(cx, |s, cx| s.closed(Viewer::Main, cx));
            windows::hide_from_dock(cx);
            return;
        }
        windows::show(Place::Main, cx);
        for place in options.opens {
            windows::show(place, cx);
        }
        if !options.draws.is_empty() {
            windows::show_in_timeline(Subject::Processes(options.draws), cx);
        }
        if !options.aside {
            cx.activate(true);
        }
    });
}
