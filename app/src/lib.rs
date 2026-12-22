//! Metron's app: one interface with GPUI for macOS, Windows and Linux.
//!
//! `model` holds what the window shows and `metron-view` decides how it is
//! arranged and said; `window` only draws. `sys` is the only place with
//! `unsafe`.

#![deny(unsafe_code)]

pub mod demo;
mod draw;
pub mod feed;
pub mod icons;
pub mod look;
mod menus;
pub mod model;
mod sampling;
pub mod settings;
mod sys;
pub mod window;

use gpui_kit::component::Theme;
use gpui_kit::{AppContext, Bounds, TaskExt, WindowBounds, point, px, size};
use std::path::PathBuf;

use model::Model;
use sampling::Sampling;
use settings::SettingsFile;
use window::Main;

/// Until it replaces the Swift app, it can run beside it.
pub const NAME: &str = "Metron Next";
const HOME: &str = "https://github.com/sger/metron";

/// `-demo` shows made-up data and keeps no settings, `-settings <file>` uses
/// other ones, and `-aside` puts the window into the lower right corner
/// without taking the focus (`scripts/app-cost.sh`).
struct Options {
    demo: bool,
    aside: bool,
    settings: Option<PathBuf>,
}

impl Options {
    fn read(args: impl Iterator<Item = String>) -> Self {
        let args: Vec<String> = args.collect();
        let has = |name: &str| args.iter().any(|a| a == name);
        let demo = has("-demo");
        let given = args.iter().position(|a| a == "-settings");
        let given = given.and_then(|i| args.get(i + 1)).map(PathBuf::from);
        let usual = || (!demo).then(SettingsFile::usual_place).flatten();
        Self {
            demo,
            aside: has("-aside"),
            settings: given.or_else(usual),
        }
    }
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
            let model = cx.new(|_| Model::new(file, settings));
            let sampling = cx.new(|cx| Sampling::new(model.clone(), options.demo, cx));

            let kept = model.clone();
            cx.on_app_quit(move |cx| {
                kept.update(cx, |model, _| model.save());
                async {}
            })
            .detach();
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
