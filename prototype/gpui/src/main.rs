//! Metron's main window in GPUI, to measure what it costs. Not an app to use.
//!
//! `-size 1280x772`, `-parts blgts` (title bar, list, graph, tiles, status
//! bar), `-band 200` (height of graph and tiles), `-dark`, `-light`, `-demo`
//! (made-up data), `-corner` (bottom right, unfocused), and with the feature
//! `picture` `-picture <file>` (made-up data, saves the window and quits;
//! `-after 5` lets it run five seconds first, `-live` shows this Mac).

use std::time::Duration;

mod bar;
mod demo;
mod draw;
mod feed;
mod format;
mod graph;
mod icons;
mod list;
mod look;
mod model;
mod status;
mod table;
mod tiles;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme, Sizable, Size as Scale, Theme, ThemeMode};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use feed::{Feed, Tick};
use graph::Graph;
use list::Query;
use model::Model;
use status::Status;
use table::List;
use tiles::Tiles;

#[derive(Clone)]
struct Options {
    size: (f32, f32),
    /// How high graph and tiles are.
    band: f32,
    parts: String,
    mode: Option<ThemeMode>,
    demo: bool,
    corner: bool,
    picture: Option<String>,
    /// Seconds of running before the picture, instead of a filled window.
    after: Option<u64>,
}

impl Options {
    fn read() -> Self {
        let args: Vec<String> = std::env::args().collect();
        let after = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let has = |name: &str| args.iter().any(|a| a == name);
        let size = after("-size").and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        let mode = match (has("-dark"), has("-light")) {
            (true, _) => Some(ThemeMode::Dark),
            (_, true) => Some(ThemeMode::Light),
            _ => None,
        };
        let picture = after("-picture");
        Self {
            size: size.unwrap_or((1280., 772.)),
            band: after("-band").and_then(|b| b.parse().ok()).unwrap_or(200.),
            parts: after("-parts").unwrap_or("blgts".into()),
            mode,
            demo: has("-demo") || picture.is_some() && !has("-live"),
            corner: has("-corner"),
            picture,
            after: after("-after").and_then(|s| s.parse().ok()),
        }
    }

    fn has(&self, part: char) -> bool {
        self.parts.contains(part)
    }
}

struct Main {
    model: Entity<Model>,
    table: Entity<TableState<List>>,
    graph: Entity<Graph>,
    tiles: Entity<Tiles>,
    status: Entity<Status>,
    search: Entity<InputState>,
    options: Options,
    shows_band: bool,
    /// Where the pointer took the edge below the band, and its height then.
    drag: Option<(Pixels, f32)>,
    error: Option<String>,
    _feed: Task<()>,
    _watch: Vec<Subscription>,
}

impl Main {
    fn new(options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = cx.new(|_| Model::default());
        let stands_still = options.picture.is_some() && options.after.is_none();
        if stands_still {
            model.update(cx, |m, _| {
                m.query.only_active = false;
                m.query.sort = list::Column::Average;
                m.query.pinned.insert(demo::PINNED.into());
                (-1..=demo::LAST).for_each(|second| m.apply(demo::snapshot(second), true));
                m.spikes = [m.now() - (demo::LAST - demo::SPIKE) as u64 * 1000].into();
                m.thermal = Some(metron_sampler::ThermalState::Nominal);
            });
        }
        let mut list = List::new(model.clone());
        list.fit(window.viewport_size().width);
        let table = cx.new(|cx| {
            TableState::new(list, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name, app or cpu:>50"));
        let mut watch = vec![
            cx.subscribe(&table, |this, table, event, cx| match event {
                TableEvent::ColumnWidthsChanged(widths) => {
                    table.update(cx, |t, _| t.delegate_mut().resized(widths));
                }
                TableEvent::SelectRow(row) => {
                    let lines = &this.model.read(cx).arrangement.lines;
                    let pid = lines.get(*row).map(|l| l.pid);
                    table.update(cx, |t, _| t.delegate_mut().selected = pid);
                }
                TableEvent::ClearSelection => {
                    table.update(cx, |t, _| t.delegate_mut().selected = None);
                }
                _ => {}
            }),
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = search.read(cx).value().to_string();
                    this.ask(cx, |query| query.filter = text);
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                let room = window.viewport_size().width;
                this.table.update(cx, |t, cx| {
                    if t.delegate_mut().fit(room) {
                        t.refresh(cx);
                    }
                });
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        ];
        // What it missed while hidden shows at once; the next sample follows.
        watch.push(
            cx.observe_window_visibility(window, |this, visibility, _, cx| {
                if visibility.is_visible() {
                    this.model.update(cx, |m, _| m.arrange());
                    this.redraw(cx);
                }
            }),
        );
        if options.mode.is_none() {
            watch.push(cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
                look::apply(cx);
            }));
        }
        let feed = if stands_still {
            Task::ready(())
        } else {
            Self::follow(options.demo, options.picture.is_some(), window, cx)
        };
        Self {
            graph: cx.new(|_| Graph(model.clone())),
            tiles: cx.new(|_| Tiles(model.clone())),
            status: cx.new(|_| Status(model.clone())),
            model,
            table,
            search,
            shows_band: options.has('g') || options.has('t'),
            drag: None,
            options,
            error: None,
            _feed: feed,
            _watch: watch,
        }
    }

    /// Samples for as long as the window is open. `always`: for a picture, also
    /// while other windows cover it.
    fn follow(demo: bool, always: bool, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut feed = match cx.background_spawn(async move { Feed::new(demo) }).await {
                Ok(feed) => feed,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error = Some(e.to_string());
                        cx.notify();
                    });
                    return;
                }
            };
            loop {
                let Ok(visible) = cx.update(|window, _| always || window.is_visible()) else {
                    return;
                };
                cx.background_executor().timer(feed.pause(visible)).await;
                let (back, tick) = cx
                    .background_spawn(async move {
                        let tick = feed.tick(visible);
                        (feed, tick)
                    })
                    .await;
                feed = back;
                let shown = this.update(cx, |this, cx| match tick {
                    Ok(tick) => this.apply(tick, visible, cx),
                    Err(e) => {
                        this.error = Some(e.to_string());
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        })
    }

    /// Another question for the list, answered at once.
    fn ask(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Query)) {
        self.model.update(cx, |model, _| {
            change(&mut model.query);
            model.arrange();
        });
        self.table.update(cx, |t, cx| {
            t.refresh(cx);
            cx.notify();
        });
        self.status.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn apply(&mut self, tick: Tick, visible: bool, cx: &mut Context<Self>) {
        let width = self.tiles.read(cx).width(cx);
        self.model.update(cx, |m, _| {
            m.note(&tick.events);
            m.thermal = tick.thermal;
            m.apply(tick.snapshot, visible);
        });
        if visible {
            self.redraw(cx);
        }
        if width != self.tiles.read(cx).width(cx) {
            cx.notify();
        }
    }

    /// Each part is drawn again only when it is told to.
    fn redraw(&self, cx: &mut Context<Self>) {
        self.graph.update(cx, |_, cx| cx.notify());
        self.tiles.update(cx, |_, cx| cx.notify());
        self.status.update(cx, |_, cx| cx.notify());
        self.table.update(cx, |t, cx| {
            t.refresh(cx);
            cx.notify();
        });
    }
}

/// The least room the graph gets while the tiles still fit.
const LEAST_GRAPH: f32 = 300.;

impl Main {
    /// Graph and tiles, and the edge below them that makes them higher.
    fn band(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = || StyleRefinement::default().size_full();
        let has = |part| self.options.has(part);
        let width = self.tiles.read(cx).width(cx);
        let room = window.viewport_size().width - px(34.) - width;
        let graph = has('g').then(|| self.graph.clone().cached(whole()));
        let tiles = has('t').then(|| self.tiles.clone().cached(whole().w(width).flex_none()));
        let fits = room >= px(LEAST_GRAPH);
        let graph = graph.map(|graph| {
            let frame = div().h_full().min_w_0().child(graph);
            if fits {
                frame.flex_1()
            } else {
                frame.w(px(LEAST_GRAPH)).flex_none()
            }
        });
        // Without room for both, the tiles scroll sideways.
        let tiles = tiles.map(|tiles| {
            let frame = div().id("tiles").h_full().child(tiles);
            if fits {
                frame.flex_none()
            } else {
                frame.flex_1().min_w_0().overflow_x_scroll()
            }
        });
        let edge = div()
            .absolute()
            .bottom(px(-4.))
            .w_full()
            .h(px(8.))
            .cursor_row_resize()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.drag = Some((event.position.y, this.options.band));
                }),
            );
        div()
            .relative()
            .flex_none()
            .h(px(self.options.band + 1.))
            .border_b_1()
            .border_color(cx.theme().border)
            .flex()
            .gap(px(10.))
            .px_3()
            .py(px(10.))
            .children(graph)
            .children(tiles)
            .child(edge)
    }
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has = |part| self.options.has(part);
        let list = DataTable::new(&self.table)
            .with_size(Scale::Size(px(24.)))
            .header_row_height(px(44.))
            .bordered(false)
            .accessibility_label("Processes");
        let bar = has('b').then(|| self.bar(window, cx));
        let band = self.shows_band.then(|| self.band(window, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some((from, height)) = this.drag else {
                    return;
                };
                if event.pressed_button == Some(MouseButton::Left) {
                    let height = height + f32::from(event.position.y - from);
                    this.options.band = height.clamp(150., 320.);
                    cx.notify();
                } else {
                    this.drag = None;
                }
            }))
            .children(bar)
            .children(self.error.clone())
            .children(band)
            .when(has('l'), |d| d.child(div().flex_1().min_h_0().child(list)))
            .when(has('s'), |d| {
                d.child(
                    self.status
                        .clone()
                        .cached(StyleRefinement::default().w_full().h(px(26.)).flex_none()),
                )
            })
    }
}

fn main() {
    let options = Options::read();
    gpui_kit::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            match options.mode {
                Some(mode) => Theme::change(mode, None, cx),
                None => Theme::sync_system_appearance(None, cx),
            }
            look::apply(cx);
            let (w, h) = options.size;
            let mut bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            if options.corner
                && let Some(screen) = cx.primary_display()
            {
                let edge = screen.bounds().bottom_right();
                bounds.origin = point(edge.x - px(w), edge.y - px(h));
            }
            let window = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Metron GPUI".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(19.), px(19.))),
                }),
                app_owns_titlebar_drag: true,
                window_min_size: Some(size(px(860.), px(480.))),
                focus: !options.corner,
                ..Default::default()
            };
            let picture = options.picture.clone();
            let wait = Duration::from_millis(options.after.map_or(700, |s| s * 1000));
            let opened = gpui_kit::open_window(window, cx, move |window, cx| {
                cx.new(|cx| Main::new(options, window, cx))
            });
            cx.spawn(async move |cx| {
                let (window, _) = opened.await?;
                if let Some(file) = picture {
                    save(window, &file, wait, cx).await?;
                    cx.update(|cx| cx.quit());
                }
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(feature = "picture")]
async fn save(
    window: AnyWindowHandle,
    file: &str,
    wait: Duration,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.background_executor().timer(wait).await;
    // A covered window hasn't drawn its newest figures, and icons only come
    // with the second frame.
    for _ in 0..2 {
        window.update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
    }
    let image = window.update(cx, |_, window, _| window.render_to_image())??;
    Ok(image.save(file)?)
}

#[cfg(not(feature = "picture"))]
async fn save(_: AnyWindowHandle, _: &str, _: Duration, _: &mut AsyncApp) -> anyhow::Result<()> {
    anyhow::bail!("built without the feature `picture`")
}
