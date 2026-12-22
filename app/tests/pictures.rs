//! Draws the window in memory and compares it with `tests/pictures`: no
//! window opens, and the pointer and the focus stay where they are. The data
//! is that of the Swift app's pictures.
//!
//! `scripts/app-tests.sh [--record] [name…]` runs only those whose name
//! contains one of the words; `--record` saves them.
//!
//! Fonts change with macOS, so the pictures only count on the version in
//! `recorded-on.txt`. On another one they are skipped until all of them are
//! recorded again.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::Arc;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{AppContext, HeadlessAppContext, PlatformTextSystem, px, size};
use image::RgbaImage;
use metron_app::model::Model;
use metron_app::{demo, icons, look, window::Main};
use metron_view::{Column, Layout, Preset, Scope};

const DARK: ThemeMode = ThemeMode::Dark;
const LIGHT: ThemeMode = ThemeMode::Light;
/// A difference in a colour that nobody sees, of 255.
const UNSEEN: u8 = 3;

struct Pictures {
    text: Arc<dyn PlatformTextSystem>,
    records: bool,
    words: Vec<String>,
    count: usize,
    failed: Vec<String>,
}

impl Pictures {
    /// The window with `change` applied to it.
    fn window(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        (width, height): (f32, f32),
        change: impl Fn(&mut Model),
    ) {
        for &mode in modes {
            let name = format!("{name}.{}", if mode == DARK { "dark" } else { "light" });
            if self.words.is_empty() || self.words.iter().any(|w| name.contains(w.as_str())) {
                let picture = self.draw(mode, (width, height), &change);
                self.compare(&name, &picture);
            }
        }
    }

    fn draw(&self, mode: ThemeMode, room: (f32, f32), change: &impl Fn(&mut Model)) -> RgbaImage {
        let assets = Arc::new(icons::Assets);
        let mut cx = HeadlessAppContext::with_platform(self.text.clone(), assets, || {
            gpui_platform::current_headless_renderer()
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(mode, None, cx);
            look::apply(cx);
        });
        let model = cx.new(|_| {
            let mut model = demo::filled();
            change(&mut model);
            model
        });
        let opened = cx.open_window(size(px(room.0), px(room.1)), |window, cx| {
            cx.new(|cx| Main::new(model, window, cx))
        });
        let window = opened.expect("a window in memory").into();
        // Pictures of apps come with the second frame.
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("the window is open");
        }
        cx.capture_screenshot(window).expect("a picture")
    }

    fn compare(&mut self, name: &str, new: &RgbaImage) {
        self.count += 1;
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let saved = app.join(format!("tests/pictures/{name}.png"));
        let old = image::open(&saved).ok().map(|p| p.to_rgba8());
        let is_same = old.as_ref().is_some_and(|old| is_same(old, new));
        if is_same {
            return;
        }
        let place = if self.records {
            println!("saved {name}");
            saved
        } else {
            self.failed.push(name.to_owned());
            app.join(format!("target/pictures/{name}.png"))
        };
        std::fs::create_dir_all(place.parent().expect("a folder")).expect("a folder");
        new.save(place).expect("the picture can be saved");
    }
}

fn is_same(old: &RgbaImage, new: &RgbaImage) -> bool {
    let is_near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= UNSEEN;
    old.dimensions() == new.dimensions() && old.as_raw().iter().zip(new.as_raw()).all(is_near)
}

fn draw_all(p: &mut Pictures) {
    let list = (1000., 520.);
    let without_graph = |m: &mut Model| m.change(|s| s.shows_graph = false);

    // As high as the Swift app's picture below its title bar.
    p.window("window", &[LIGHT, DARK], (1280., 772.), |m| {
        m.change(|s| s.graph_height = 320.);
    });
    p.window("window-minimum", &[LIGHT], (900., 640.), |_| {});
    p.window("list-flat", &[LIGHT, DARK], list, |m| {
        without_graph(m);
        m.change(|s| s.layout = Layout::Flat);
    });
    p.window("list-apps", &[LIGHT, DARK], list, |m| {
        without_graph(m);
        m.change(|s| s.layout = Layout::Apps);
    });
    p.window("list-closed", &[LIGHT], list, |m| {
        without_graph(m);
        m.toggle(3305);
        m.hold_order(true);
    });
    p.window("list-active", &[LIGHT], list, |m| {
        without_graph(m);
        m.change(|s| s.scope = Scope::Active);
        m.sort(Column::Footprint);
    });
    p.window("list-found", &[LIGHT], list, |m| {
        without_graph(m);
        m.search("orbit mem:>200".into());
    });
    p.window("list-plain", &[LIGHT], list, |m| {
        without_graph(m);
        m.change(|s| (s.shades_cells, s.highlights_changes) = (false, false));
    });
    p.window("list-everything", &[LIGHT, DARK], (1960., 520.), |m| {
        without_graph(m);
        m.change(|s| s.show_columns(Preset::Everything));
    });
}

/// The version of macOS.
fn system() -> String {
    let asked = Command::new("sw_vers").arg("-productVersion").output();
    let version = asked.expect("sw_vers comes with macOS").stdout;
    String::from_utf8_lossy(&version).trim().to_owned()
}

fn main() -> ExitCode {
    let (options, words): (Vec<String>, Vec<String>) =
        std::env::args().skip(1).partition(|a| a.starts_with('-'));
    let mut pictures = Pictures {
        text: gpui_platform::current_platform(true).text_system(),
        records: options.iter().any(|o| o == "--record"),
        words,
        count: 0,
        failed: vec![],
    };
    let note = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures/recorded-on.txt");
    let here = system();
    let there = std::fs::read_to_string(&note).unwrap_or_default();
    let there = there.trim();
    let is_same_system = here == there;
    if pictures.records && pictures.words.is_empty() {
        std::fs::write(&note, format!("{here}\n")).expect("the version can be saved");
    } else if !is_same_system {
        println!("SKIPPED: the pictures are from macOS {there}, this is {here}.");
        // Some new ones among old ones would never match again together.
        return if pictures.records {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }
    draw_all(&mut pictures);
    println!("{} pictures", pictures.count);
    if pictures.failed.is_empty() {
        return ExitCode::SUCCESS;
    }
    println!(
        "Different: {}. See app/target/pictures.",
        pictures.failed.join(", ")
    );
    ExitCode::FAILURE
}
