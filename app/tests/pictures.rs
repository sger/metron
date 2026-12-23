//! Draws the window in memory and compares it with `tests/pictures`: no
//! window opens, and the pointer and the focus stay where they are. The data
//! is made up.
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
use std::time::Duration;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Entity, HeadlessAppContext, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, PlatformTextSystem,
    Render, Window, point, px, size,
};
use image::RgbaImage;
use metron_app::actions::{Refusal, Target, confirmation, dialog, explanation};
use metron_app::feed::Recording;
use metron_app::history::{History, Source};
use metron_app::model::Model;
use metron_app::recorder::Recorder;
use metron_app::settings::SettingsTab;
use metron_app::window::{Insights, Main, Panel, Settings, Sources, Timeline, Welcome};
use metron_app::{demo, icons, look, recorder};
use metron_model::{Event, EventKind};
use metron_sampler::{BatteryInfo, CpuPowerSource, SourceStatus, ThermalState, UsageReading};
use metron_view::agent::{AgentState, AgentStatus, AppLocation};
use metron_view::{Column, Layout, Preset, Scope, Tile, TileKind};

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
        room: (f32, f32),
        change: impl Fn(&mut Model),
    ) {
        self.shown(name, modes, room, change, |_, _| ());
    }

    /// The same, after the pointer did something in it.
    fn shown(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        room: (f32, f32),
        change: impl Fn(&mut Model),
        act: fn(&mut HeadlessAppContext, AnyWindowHandle),
    ) {
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| {
                        let mut model = demo::filled();
                        change(&mut model);
                        model
                    });
                    cx.new(|cx| Main::new(model, window, cx))
                },
                act,
            )
        });
    }

    /// The settings, of which `change` chooses the part.
    fn settings(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        change: impl Fn(&mut Model),
        recorder: impl Fn() -> Recorder,
    ) {
        let room = (Settings::SIZE.width.into(), Settings::SIZE.height.into());
        let name = format!("settings-{name}");
        self.each(&name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| {
                        let mut model = demo::filled();
                        change(&mut model);
                        model
                    });
                    let recorder = cx.new(|_| recorder());
                    cx.new(|cx| Settings::new(model, recorder, window, cx))
                },
                |_, _| (),
            )
        });
    }

    /// The panel in the menu bar.
    fn panel(&mut self, name: &str, modes: &[ThemeMode], change: impl Fn(&mut Model)) {
        let filled = || {
            let mut model = demo::filled();
            change(&mut model);
            model
        };
        let room = (Panel::WIDTH.into(), Panel::height(&filled()).into());
        let on = || demo::recorder_status();
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| filled());
                    let recorder = cx.new(|cx| {
                        let mut recorder = demo::recorder(on());
                        recorder.refresh(cx);
                        recorder
                    });
                    cx.new(|cx| Panel::new(model, recorder, window, cx))
                },
                |_, _| (),
            )
        });
    }

    fn insights(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        height: f32,
        change: impl Fn(&mut Model),
        act: fn(&mut HeadlessAppContext, AnyWindowHandle),
    ) {
        // As high as the app's usual window below its title bar.
        let room = (Insights::SIZE.width.into(), height + 52.);
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| {
                        let mut model = demo::filled();
                        model.insights = Some(demo::insights());
                        change(&mut model);
                        model
                    });
                    cx.new(|cx| Insights::new(model, window, cx))
                },
                act,
            )
        });
    }

    /// The Timeline, below its title bar as high as this.
    fn timeline(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        room: (f32, f32),
        source: impl Fn() -> Source,
        act: fn(&mut HeadlessAppContext, AnyWindowHandle),
    ) {
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| demo::filled());
                    let history = cx.new(|_| History::new(source()));
                    let recorder = cx.new(|_| demo::recorder(demo::recorder_off()));
                    cx.new(|cx| Timeline::new(model, history, recorder, window, cx))
                },
                act,
            )
        });
    }

    /// What Metron can read here.
    fn sources(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        height: f32,
        change: impl Fn(&mut Model),
    ) {
        let room = (Sources::SIZE.width.into(), height);
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| {
                        let mut model = demo::filled();
                        change(&mut model);
                        model
                    });
                    cx.new(|cx| Sources::new(model, window, cx))
                },
                |_, _| (),
            )
        });
    }

    fn welcome(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        note: f32,
        recorder: impl Fn() -> Recorder,
    ) {
        let height = f32::from(Welcome::SIZE.height) + note;
        let room = (Welcome::SIZE.width.into(), height);
        self.each(name, modes, |this, mode| {
            this.draw(
                mode,
                room,
                |window, cx| {
                    let model = cx.new(|_| demo::filled());
                    let recorder = cx.new(|cx| {
                        let mut recorder = recorder();
                        recorder.refresh(cx);
                        recorder
                    });
                    cx.new(|cx| Welcome::new(model, recorder, window, cx))
                },
                |_, _| (),
            )
        });
    }

    fn each(
        &mut self,
        name: &str,
        modes: &[ThemeMode],
        draw: impl Fn(&Self, ThemeMode) -> RgbaImage,
    ) {
        for &mode in modes {
            let name = format!("{name}.{}", if mode == DARK { "dark" } else { "light" });
            if self.words.is_empty() || self.words.iter().any(|w| name.contains(w.as_str())) {
                let picture = draw(self, mode);
                self.compare(&name, &picture);
            }
        }
    }

    fn draw<V: Render>(
        &self,
        mode: ThemeMode,
        room: (f32, f32),
        view: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
        act: fn(&mut HeadlessAppContext, AnyWindowHandle),
    ) -> RgbaImage {
        let assets = Arc::new(icons::Assets);
        let mut cx = HeadlessAppContext::with_platform(self.text.clone(), assets, || {
            gpui_platform::current_headless_renderer()
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(mode, None, cx);
            look::apply(cx);
        });
        let opened = cx.open_window(size(px(room.0), px(room.1)), view);
        let window = opened.expect("a window in memory").into();
        // Pictures of apps come with the second frame.
        frame(&mut cx, window);
        frame(&mut cx, window);
        act(&mut cx, window);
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

fn frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("the window is open");
}

/// Presses at one place and lets go at another.
fn drag(cx: &mut HeadlessAppContext, window: AnyWindowHandle, from: (f32, f32), to: (f32, f32)) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    let moved = |position, pressed_button| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            modifiers,
            pressed_button,
        })
    };
    let events = [
        moved(at(from), None),
        PlatformInput::MouseDown(MouseDownEvent {
            position: at(from),
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        }),
        moved(at(to), Some(button)),
        PlatformInput::MouseUp(MouseUpEvent {
            position: at(to),
            modifiers,
            button,
            click_count: 1,
        }),
    ];
    for event in events {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("the window is open");
        frame(cx, window);
    }
}

/// Clicks there, or lets the pointer rest until a tooltip comes.
fn point_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: (f32, f32), clicks: bool) {
    let position = point(px(at.0), px(at.1));
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    let mut events = vec![PlatformInput::MouseMove(MouseMoveEvent {
        position,
        modifiers,
        pressed_button: None,
    })];
    if clicks {
        events.push(PlatformInput::MouseDown(MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 1,
            first_mouse: false,
        }));
        events.push(PlatformInput::MouseUp(MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 1,
        }));
    }
    for event in events {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("the window is open");
        frame(cx, window);
    }
    if !clicks {
        cx.advance_clock(Duration::from_secs(2));
    }
    frame(cx, window);
    frame(cx, window);
}

fn is_same(old: &RgbaImage, new: &RgbaImage) -> bool {
    let is_near = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= UNSEEN;
    old.dimensions() == new.dimensions() && old.as_raw().iter().zip(new.as_raw()).all(is_near)
}

fn draw_all(p: &mut Pictures) {
    let list = (1000., 520.);
    let without_graph = |m: &mut Model| m.change(|s| s.shows_graph = false);

    // As high as a usual window below its title bar.
    p.window("window", &[LIGHT, DARK], (1280., 772.), |m| {
        m.change(|s| s.graph_height = 320.);
    });
    p.window("window-minimum", &[LIGHT], (900., 640.), |_| {});
    draw_band(p);
    draw_details(p);
    draw_status(p);
    draw_inspector(p);
    draw_events(p);
    draw_settings(p);
    draw_menu_bar(p);
    draw_welcome(p);
    draw_insights(p);
    draw_sources(p);
    draw_timeline(p);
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
    p.window("list-arranged", &[LIGHT], list, |m| {
        without_graph(m);
        m.change(|s| {
            s.arrange_columns(&[
                Column::Name,
                Column::Footprint,
                Column::Cpu,
                Column::History,
                Column::TopTier,
                Column::Gpu,
                Column::Network,
                Column::Energy,
            ]);
            s.widths.insert(Column::Footprint, 150.);
        });
    });
    p.shown(
        "list-selected",
        &[LIGHT, DARK],
        list,
        without_graph,
        |cx, window| {
            point_at(cx, window, (200., 285.), true);
        },
    );
    p.shown(
        "list-tip",
        &[LIGHT, DARK],
        list,
        without_graph,
        |cx, window| {
            point_at(cx, window, (120., 285.), false);
        },
    );
    p.window("list-everything", &[LIGHT, DARK], (1960., 520.), |m| {
        without_graph(m);
        m.change(|s| s.show_columns(Preset::Everything));
    });
}

/// Graph and tiles.
fn draw_band(p: &mut Pictures) {
    let room = (1440., 340.);
    p.shown(
        "graph-hover",
        &[LIGHT, DARK],
        room,
        demo::with_marks,
        // At the alert, half a minute ago.
        |cx, window| point_at(cx, window, (487., 150.), false),
    );
    p.shown(
        "graph-hover-spike",
        &[LIGHT],
        room,
        |_| (),
        |cx, window| {
            point_at(cx, window, (455., 150.), false);
        },
    );
    p.window("graph-pinned", &[LIGHT], room, |m| {
        m.change(|s| s.graph_height = 150.);
        for name in ["compiler", "Orbit", "Quill", "syncd", "WindowServer"] {
            m.toggle_pin(name);
        }
    });
    p.window("tiles-warnings", &[LIGHT, DARK], room, |m| {
        demo::refilled(m, |s, _| {
            s.battery = Some(demo::weak_charger());
            demo::fail_drive(s);
        });
    });
    p.window("tiles-low", &[LIGHT], (1000., 340.), |m| {
        demo::refilled(m, |s, _| s.battery = Some(demo::battery()));
        m.change(|s| {
            s.graph_height = 150.;
            s.toggle_tile(TileKind::Cores);
        });
    });
    p.window("tiles-some", &[LIGHT], (900., 340.), |m| {
        m.change(|s| {
            for kind in [TileKind::Cores, TileKind::Network, TileKind::Power] {
                s.toggle_tile(kind);
            }
        });
    });
    p.window("tiles-power-estimated", &[LIGHT], room, |m| {
        demo::refilled(m, |s, _| {
            let power = s.power.as_mut().expect("power");
            power.cpu_source = CpuPowerSource::Estimated;
        });
    });
    p.window("tiles-power-stuck", &[LIGHT], room, |m| {
        demo::refilled(m, |s, _| {
            s.power.as_mut().expect("power").cpu_age_ms = 12_000;
        });
    });
    p.window("tiles-power-unavailable", &[LIGHT], room, |m| {
        demo::refilled(m, |s, _| demo::without_sensors(s));
    });
    p.shown(
        "tiles-tip",
        &[LIGHT],
        room,
        |_| (),
        // One core has more to say than its tile.
        |cx, window| point_at(cx, window, (662., 200.), false),
    );
}

/// What a click on each tile opens.
fn draw_details(p: &mut Pictures) {
    let room = (1540., 720.);
    let on_battery = |m: &mut Model| {
        demo::refilled(m, |s, second| {
            let charge_pct = 64.0 + (demo::LAST - second) as f64 / 60.0;
            s.battery = Some(BatteryInfo {
                charge_pct,
                ..demo::battery()
            });
        });
    };
    for (name, tile) in [
        ("super", Tile::Cluster(2)),
        ("performance", Tile::Cluster(0)),
        ("gpu", Tile::Gpu),
        ("memory", Tile::Memory),
        ("network", Tile::Network),
        ("disk", Tile::Disk),
        ("battery", Tile::Battery),
        ("power", Tile::Power),
    ] {
        p.window(&format!("tile-{name}"), &[LIGHT], room, |m| {
            on_battery(m);
            m.toggle_tile(tile);
        });
    }
    p.window("tile-disk", &[DARK], room, |m| {
        demo::refilled(m, |s, _| demo::fail_drive(s));
        m.toggle_tile(Tile::Disk);
    });
    p.window("tile-waiting", &[LIGHT], room, |m| {
        demo::refilled(m, |s, _| s.process_gpu = None);
        m.toggle_tile(Tile::Gpu);
    });
    // They don't fit below the tile there.
    p.window("tile-minimum", &[LIGHT], (900., 640.), |m| {
        m.change(|s| (s.graph_height) = 320.);
        m.toggle_tile(Tile::Cluster(0));
    });
}

/// The inspector is 320 points wide.
fn draw_inspector(p: &mut Pictures) {
    let (room, lower) = ((900., 1252.), (900., 912.));
    fn select(m: &mut Model, pid: i32) {
        m.change(|s| s.shows_graph = false);
        m.select(Some(pid));
    }
    p.window("inspector", &[LIGHT, DARK], room, |m| select(m, 2140));
    p.window("inspector-exited", &[LIGHT, DARK], lower, |m| {
        m.change(|s| s.pinned.clear());
        select(m, 3311);
        demo::refilled(m, |s, second| {
            let is_there = second < demo::LAST;
            s.processes.retain(|r| is_there || r.pid != 3311);
        });
    });
    p.window("inspector-app", &[LIGHT], lower, |m| {
        m.change(|s| {
            s.layout = Layout::Apps;
            s.pinned.clear();
        });
        let quill = |m: &Model, pid| m.arrangement.row(pid).is_some_and(|r| r.name == "Quill");
        let app = m.lines.iter().map(|l| l.pid).find(|pid| quill(m, *pid));
        select(m, app.expect("the app"));
    });
    p.window("inspector-restricted", &[LIGHT], lower, |m| select(m, 160));
    // Where the buttons are depends on what stands above them.
    let fine = |m: &mut Model| select(m, 3010);
    p.shown("inspector-signature-fine", &[LIGHT], room, fine, |cx, w| {
        point_at(cx, w, (835., 903.), true);
    });
    let build = |m: &mut Model| select(m, 3305);
    let name = "inspector-signature-problem";
    p.shown(name, &[LIGHT, DARK], room, build, |cx, w| {
        point_at(cx, w, (835., 943.), true);
    });
    p.window("inspector-signature-unverified", &[LIGHT], room, |m| {
        select(m, 3311);
    });
    p.window("inspector-signature-unsigned", &[LIGHT], room, |m| {
        select(m, 940);
    });
    fn show_private(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
        point_at(cx, window, (859., 1084.), true);
        point_at(cx, window, (859., 1050.), true);
    }
    let higher = (900., 1500.);
    let name = "inspector-open-files";
    p.shown(name, &[LIGHT, DARK], higher, build, show_private);
    let name = "inspector-open-files-search";
    p.shown(name, &[LIGHT], higher, build, |cx, w| {
        show_private(cx, w);
        point_at(cx, w, (700., 1095.), true);
        for key in "a l e x space c a c h e".split(' ') {
            let key = Keystroke::parse(key).expect("a key");
            cx.update_window(w, |_, window, cx| {
                window.dispatch_keystroke(key.with_simulated_ime(), cx);
            })
            .expect("the window is open");
        }
        frame(cx, w);
        // Away from the row it would mark.
        point_at(cx, w, (859., 200.), false);
    });
    p.window("inspector-nothing", &[LIGHT, DARK], (900., 640.), |m| {
        m.change(|s| s.shows_graph = false);
        m.show_inspector(true);
    });
}

fn draw_events(p: &mut Pictures) {
    let room = (900., 440.);
    p.window("events", &[LIGHT, DARK], room, |m| {
        m.change(|s| (s.shows_graph, s.shows_events) = (false, true));
        m.events = Default::default();
        m.events.append(demo::events());
    });
    p.window("events-empty", &[LIGHT], room, |m| {
        m.change(|s| (s.shows_graph, s.shows_events) = (false, true));
        m.events = Default::default();
    });
    p.window("window-everything", &[LIGHT, DARK], (1440., 900.), |m| {
        m.change(|s| s.shows_events = true);
        m.events.append(demo::events());
        m.select(Some(3311));
    });
    p.window("window-minimum-inspector", &[LIGHT], (900., 640.), |m| {
        m.change(|s| s.shows_events = true);
        m.select(Some(3311));
    });
}

fn draw_settings(p: &mut Pictures) {
    fn show(tab: SettingsTab) -> impl Fn(&mut Model) {
        move |m| {
            m.change(|s| (s.settings_tab, s.alert_rules) = (tab, demo::alert_rules()));
        }
    }
    let usual = || demo::recorder(demo::recorder_status());
    p.settings("general", &[LIGHT, DARK], show(SettingsTab::General), usual);
    p.settings("alerts", &[LIGHT, DARK], show(SettingsTab::Alerts), usual);
    let recording = || show(SettingsTab::Recording);
    p.settings("recording", &[LIGHT, DARK], recording(), usual);
    let off = || AgentStatus {
        state: AgentState::Off,
        installed: false,
        history_bytes: 0,
        first_record_ms: None,
        ..demo::recorder_status()
    };
    p.settings("recording-off", &[LIGHT], recording(), || {
        demo::recorder(off())
    });
    p.settings("recording-not-installed", &[LIGHT], recording(), || {
        let mut recorder = demo::recorder(off());
        recorder.location = AppLocation::Temporary;
        recorder
    });
    let full = "can't write the history: No space left on device (os error 28)";
    for (name, state, error) in [
        ("stopped", AgentState::Stopped, None),
        ("waiting", AgentState::Waiting, None),
        ("failing", AgentState::Recording, Some(full.to_owned())),
    ] {
        let name = format!("recording-{name}");
        p.settings(&name, &[LIGHT], recording(), || {
            demo::recorder(AgentStatus {
                state,
                error: error.clone(),
                history_bytes: 820_000,
                ..demo::recorder_status()
            })
        });
    }
    p.settings("recording-without-power", &[LIGHT], recording(), || {
        demo::recorder(AgentStatus {
            power_error: Some("it is still starting".into()),
            ..demo::recorder_status()
        })
    });
}

fn draw_menu_bar(p: &mut Pictures) {
    p.panel("menu-bar-panel", &[LIGHT, DARK], |m| {
        let event = |minutes: u64, kind, name: &str, detail: &str| Event {
            time_ms: m.now() - minutes * 60_000,
            kind,
            pid: None,
            name: name.into(),
            detail: detail.into(),
        };
        let long = "Orbit Helper (Renderer) with a long name";
        let events = [
            event(47, EventKind::Spike, long, "95% CPU"),
            event(12, EventKind::Alert, "compiler", "≥ 400% CPU for 30 s"),
            event(1, EventKind::Spike, "syncd", "140% CPU"),
        ];
        m.activity = Default::default();
        m.activity.note(&events);
    });
    p.panel("menu-bar-panel-quiet", &[LIGHT], |m| {
        demo::refilled(m, |s, _| demo::without_sensors(s));
        m.activity = Default::default();
    });
}

fn draw_insights(p: &mut Pictures) {
    let usual = |_: &mut Model| ();
    p.insights("insights", &[LIGHT, DARK], 460., usual, |_, _| ());
    p.insights("insights-selected", &[LIGHT, DARK], 460., usual, |cx, w| {
        // By the peak, and two names selected.
        point_at(cx, w, (355., 66.), true);
        point_at(cx, w, (60., 145.), true);
        let more = Keystroke::parse("shift-down").expect("a key");
        cx.update_window(w, |_, window, cx| window.dispatch_keystroke(more, cx))
            .expect("the window is open");
        frame(cx, w);
    });
    let empty = |m: &mut Model| m.insights = Some(Default::default());
    p.insights("insights-empty", &[LIGHT], 300., empty, |_, _| ());
}

fn draw_sources(p: &mut Pictures) {
    p.sources("sources", &[LIGHT, DARK], 620., |_| ());
    p.sources("sources-unavailable", &[LIGHT], 720., |m| {
        demo::refilled(m, |s, _| {
            demo::without_sensors(s);
            s.battery = Some(demo::battery());
            let reason = "no GPU driver answers".into();
            s.process_gpu = Some(UsageReading {
                status: SourceStatus::Unavailable { reason },
                interval_ms: None,
            });
            s.process_network = None;
        });
    });
    p.sources("sources-nothing", &[LIGHT], 360., |m| {
        m.snapshot = None;
        m.error = Some("this Mac has no cores Metron knows".into());
    });
}

fn draw_timeline(p: &mut Pictures) {
    let usual = demo::history::source;
    let room = (1040., 640.);
    // Just below the smallest window's edge.
    let small = (760., 480.);
    // Left of a name in the totals, and a time in the graphs of an hour.
    const ROW: [f32; 5] = [417., 441., 465., 489., 513.];
    fn at(minutes: f32) -> f32 {
        12. + 972. * minutes / 60.
    }
    p.timeline("timeline", &[LIGHT, DARK], room, usual, |_, _| ());
    p.timeline("timeline-week", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (207., 20.), true);
    });
    p.timeline("timeline-day-small", &[LIGHT], small, usual, |cx, w| {
        point_at(cx, w, (105., 20.), true);
    });
    // The second half of the switch, in a month of which a week is recorded.
    p.timeline("timeline-happened", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (253., 20.), true);
        point_at(cx, w, (156., 357.), true);
    });
    p.timeline(
        "timeline-happened-small",
        &[LIGHT],
        small,
        usual,
        |cx, w| {
            point_at(cx, w, (167., 20.), true);
            point_at(cx, w, (156., 333.), true);
        },
    );
    // The first of them, on its day.
    p.timeline("timeline-happened-one", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (115., 20.), true);
        point_at(cx, w, (156., 357.), true);
        point_at(cx, w, (300., 417.), true);
    });
    p.timeline(
        "timeline-happened-nothing",
        &[LIGHT],
        room,
        usual,
        |cx, w| {
            point_at(cx, w, (156., 357.), true);
        },
    );
    // The pointer near the spike's mark.
    p.timeline("timeline-spike", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (476., 120.), false);
    });
    // A week earlier there is nothing.
    p.timeline("timeline-gap", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (207., 20.), true);
        point_at(cx, w, (430., 20.), true);
    });
    p.timeline("timeline-moment", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (at(28.55), 120.), true);
        point_at(cx, w, (at(28.55), 600.), false);
        // Without the line its mark drew.
        point_at(cx, w, (60., 152.), true);
    });
    p.timeline("timeline-moment-gap", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (at(15.), 120.), true);
    });
    p.timeline("timeline-moment-small", &[LIGHT], small, usual, |cx, w| {
        point_at(cx, w, (560., 120.), true);
    });
    p.timeline("timeline-range", &[LIGHT, DARK], room, usual, |cx, w| {
        drag(cx, w, (at(34.02), 120.), (at(44.98), 120.));
    });
    p.timeline("timeline-lines", &[LIGHT, DARK], room, usual, |cx, w| {
        for row in [ROW[0], ROW[1], ROW[4]] {
            point_at(cx, w, (60., row), true);
        }
    });
    p.timeline(
        "timeline-lines-hover",
        &[LIGHT, DARK],
        room,
        usual,
        |cx, w| {
            for row in &ROW[..2] {
                point_at(cx, w, (60., *row), true);
            }
            point_at(cx, w, (632.5, 200.), false);
        },
    );
    p.timeline("timeline-lines-small", &[LIGHT], small, usual, |cx, w| {
        point_at(cx, w, (60., 393.), true);
    });
    p.timeline("timeline-alert", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (at(38.), 120.), true);
    });
    p.timeline("timeline-gpu", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (69., 59.), true);
        for row in &ROW[..2] {
            point_at(cx, w, (60., *row), true);
        }
    });
    p.timeline("timeline-memory", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (117., 59.), true);
        for row in &ROW[..2] {
            point_at(cx, w, (60., *row), true);
        }
        point_at(cx, w, (at(38.), 200.), false);
    });
    p.timeline("timeline-disk", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (223., 59.), true);
        point_at(cx, w, (60., ROW[0]), true);
    });
    p.timeline("timeline-heat", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (207., 20.), true);
        point_at(cx, w, (261., 59.), true);
        point_at(cx, w, (704., 120.), false);
    });
    p.timeline("timeline-battery", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (115., 20.), true);
        point_at(cx, w, (306., 59.), true);
    });
    p.timeline("timeline-battery-small", &[LIGHT], small, usual, |cx, w| {
        point_at(cx, w, (105., 20.), true);
        point_at(cx, w, (306., 59.), true);
    });
    // The pointer on last night, and a click on it.
    p.timeline("timeline-asleep", &[LIGHT, DARK], room, usual, |cx, w| {
        point_at(cx, w, (115., 20.), true);
        point_at(cx, w, (12. + 972. * 18. / 24., 120.), true);
    });
    p.timeline("timeline-asleep-alone", &[LIGHT], room, usual, |cx, w| {
        for _ in 0..4 {
            point_at(cx, w, (452., 20.), true);
        }
    });
    p.timeline("timeline-network-small", &[LIGHT], small, usual, |cx, w| {
        point_at(cx, w, (171., 59.), true);
        for row in [393., 417.] {
            point_at(cx, w, (60., row), true);
        }
    });
    p.timeline("timeline-week-lines", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (207., 20.), true);
        for row in &ROW[..2] {
            point_at(cx, w, (60., *row), true);
        }
    });
    p.timeline("timeline-moment-old", &[LIGHT], room, usual, |cx, w| {
        point_at(cx, w, (207., 20.), true);
        point_at(cx, w, (704., 120.), true);
    });
    p.timeline(
        "timeline-recording",
        &[LIGHT, DARK],
        room,
        usual,
        |cx, w| {
            point_at(cx, w, (960., 20.), true);
        },
    );
    p.timeline(
        "timeline-recording-small",
        &[LIGHT],
        small,
        usual,
        |cx, w| {
            point_at(cx, w, (690., 20.), true);
        },
    );
    let nowhere = || Source {
        folder: "/nowhere".into(),
        ..demo::history::source()
    };
    p.timeline(
        "timeline-empty",
        &[LIGHT, DARK],
        (1040., 480.),
        nowhere,
        |_, _| (),
    );
}

fn draw_welcome(p: &mut Pictures) {
    let off = || {
        demo::recorder(AgentStatus {
            state: AgentState::Off,
            installed: false,
            ..demo::recorder_status()
        })
    };
    // A line below a switch, and the rule after it.
    let note = 38.;
    p.welcome("welcome", &[LIGHT, DARK], 0., off);
    p.welcome("welcome-disk-image", &[LIGHT], note, || {
        let mut recorder = off();
        recorder.location = AppLocation::Temporary;
        recorder
    });
    p.welcome("welcome-failed", &[LIGHT], note, || {
        let run = |_: &[&str]| Err("launchctl couldn't load the login item".to_owned());
        Recorder::new(Arc::new(run), AppLocation::Permanent)
    });
}

fn draw_status(p: &mut Pictures) {
    let without_graph = |m: &mut Model| m.change(|s| s.shows_graph = false);
    p.window("status-recording", &[LIGHT, DARK], (1600., 200.), |m| {
        without_graph(m);
        m.recording = Some(demo::recording());
        m.thermal = Some(ThermalState::Serious);
    });
    p.window("status-stopped", &[LIGHT], (1600., 200.), |m| {
        m.recording = Some(Recording {
            error: Some("No space left on device (os error 28)".into()),
            ..demo::recording()
        });
        without_graph(m);
    });
    p.window("status-error", &[LIGHT], (1600., 200.), |m| {
        without_graph(m);
        m.recording_error = Some("Permission denied (os error 13)".into());
        m.error = Some("The settings can't be saved: Permission denied (os error 13)".into());
    });
    p.window("status-search", &[LIGHT], (1280., 200.), |m| {
        m.search("app:quill cpu:>1".into());
        without_graph(m);
    });
    p.window("status-power-unavailable", &[LIGHT], (1280., 200.), |m| {
        demo::refilled(m, |s, _| demo::without_sensors(s));
        without_graph(m);
    });
    p.window("status-paused", &[LIGHT, DARK], (1000., 200.), |m| {
        without_graph(m);
        m.set_paused(2101, true, 1).expect("it can be paused");
    });
    p.window("status-paused-two", &[LIGHT, DARK], (1000., 200.), |m| {
        without_graph(m);
        for pid in [2101, 3311] {
            m.set_paused(pid, true, 1).expect("it can be paused");
        }
    });
    p.window("status-narrow", &[LIGHT], (900., 200.), without_graph);
}

/// macOS's own dialog can't be drawn here, but its texts and keys can be
/// read. AppKit makes one on the main thread only, so this isn't among the
/// other tests.
fn check_dialogs() {
    let target = Target {
        pid: 2101,
        start_time_ms: 1,
        name: "Orbit".into(),
        is_app: true,
        helpers: vec![],
        others: 0,
        path: None,
    };
    let dialog = |question| dialog(&question).expect("this is the main thread");
    let button = |title: &str, key: &str| (title.to_owned(), key.to_owned());
    let quit = dialog(confirmation(&target, false));
    assert_eq!(quit.title, "Quit “Orbit”?");
    let text = "PID 2101. It may ask you to save your changes first.";
    assert_eq!(quit.text, text);
    let keys = [button("Quit", "\r"), button("Cancel", "\u{1b}")];
    assert_eq!(quit.buttons, keys);
    // Return cancels.
    let force = dialog(confirmation(&target, true));
    let keys = [button("Force Quit", ""), button("Cancel", "\r")];
    assert_eq!(force.buttons, keys);
    let history = dialog(recorder::confirmation());
    assert_eq!(history.title, "Delete the recorded history?");
    let keys = [button("Delete History", ""), button("Cancel", "\r")];
    assert_eq!(history.buttons, keys);
    let why = dialog(explanation(&Refusal::Gone, "Orbit", "paused"));
    assert_eq!(why.title, "“Orbit” can’t be paused");
    assert_eq!(why.text, "It has already ended.");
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
    check_dialogs();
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
