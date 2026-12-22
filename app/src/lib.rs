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
pub mod icons;
pub mod look;
mod menus;
pub mod model;
pub mod reads;
mod sampling;
pub mod settings;
pub mod signature;
mod sys;
#[cfg(test)]
mod testing;
pub mod window;

use gpui_kit::component::Theme;
use gpui_kit::{App, AppContext, Bounds, Entity, TaskExt, WindowBounds, point, px, size};
use metron_model::{Event, EventKind};
use std::path::PathBuf;

use actions::Actions;
use model::Model;
use reads::Reads;
use sampling::{Sampling, Shelf, now_ms};
use settings::SettingsFile;
use window::Main;

/// Until it replaces the Swift app, it can run beside it.
pub const NAME: &str = "Metron Next";
const HOME: &str = "https://github.com/sger/metron";

/// `-demo` shows made-up data and keeps no settings, and `-settings <file>`
/// uses other ones. For `scripts/app-cost.sh`: `-aside` puts the window into
/// the lower right corner without taking the focus, `-inspect` selects the app
/// itself, and `-record <folder>` starts a recording there.
struct Options {
    demo: bool,
    aside: bool,
    inspects: bool,
    records: Option<PathBuf>,
    settings: Option<PathBuf>,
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
        let usual = || (!demo).then(SettingsFile::usual_place).flatten();
        Self {
            demo,
            aside: has("-aside"),
            inspects: has("-inspect"),
            records: place("-record"),
            settings: place("-settings").or_else(usual),
        }
    }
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
    gpui_kit::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            menus::init(cx);
            Theme::sync_system_appearance(None, cx);
            look::apply(cx);

            let (file, settings) = SettingsFile::open(options.settings);
            let (display, mut bounds) = window::place(settings.window.as_ref(), cx);
            if options.aside
                && let Some(screen) = cx.primary_display()
            {
                let corner = screen.bounds().bottom_right();
                let room = bounds.size;
                bounds = Bounds::new(point(corner.x - room.width, corner.y - room.height), room);
            }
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
            // Without a menu-bar icon nothing would be left to click.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let window = gpui_kit::WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: display,
                window_min_size: Some(size(px(900.), px(640.))),
                focus: !options.aside,
                ..window::options()
            };
            let opened = gpui_kit::open_window(window, cx, move |window, cx| {
                cx.new(|cx| {
                    let mut main = Main::new(model, window, cx);
                    main.sample(sampling, window, cx);
                    main
                })
            });
            cx.spawn(async move |_| opened.await.map(|_| ()))
                .detach_and_log_err(cx);
            if !options.aside {
                cx.activate(true);
            }
        });
}
