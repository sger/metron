//! The selected process or app: its CPU beside each tier's load, every
//! figure the sampler has, where it comes from, who signed it, and on a
//! click what it has open and how it was started.

mod chart;
mod files;
pub(super) mod parts;
mod signature;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metron_sampler::{OpenFiles, ProcessRow};
use metron_view::history::ProcessKey;
use metron_view::list::Arrangement;
use metron_view::{Column, format, inspector as words};

use super::menu::{SelectProcess, ShowActions, TogglePin};
use super::spoken::{Press, Spoken};
use super::tip::Tip;
use crate::actions::{PAUSE_HELP, background_help};
use crate::draw::{Ink, wrapped_width};
use crate::icons::{AppIcons, icon};
use crate::look;
use crate::model::{Inspected, Model};
use crate::signature::Signature;
use signature::Check;

/// How wide it can be.
pub const WIDTH: std::ops::RangeInclusive<f32> = 260.0..=480.0;

/// How wide it is, whatever the settings say.
pub fn width(model: &Model) -> f32 {
    let width = model.settings().inspector_width;
    width.clamp(*WIDTH.start(), *WIDTH.end()).round()
}

/// What is private, and read only when the user asks.
#[derive(Default)]
enum Asked<T> {
    #[default]
    No,
    /// macOS doesn't tell.
    Refused,
    Shown(T),
}

pub struct Inspector {
    model: Entity<Model>,
    icons: AppIcons,
    /// Whose open files and command line these are.
    process: Option<ProcessKey>,
    files: Asked<Rc<OpenFiles>>,
    search: Entity<InputState>,
    arguments: Asked<SharedString>,
    /// Whose signature this is.
    path: Option<String>,
    signature: Option<Signature>,
    check: Option<Check>,
    /// Dropped, and with it what it reads, when the user selects something
    /// else.
    reads_files: Task<()>,
    reads_arguments: Task<()>,
    reads_signature: Task<()>,
    _watch: [Subscription; 2],
}

impl Inspector {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search paths"));
        let watch = [
            cx.observe_in(&model, window, |this, _, window, cx| {
                this.follow(window, cx);
                cx.notify();
            }),
            cx.subscribe(&search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            model,
            icons: AppIcons::new(32),
            process: None,
            files: Asked::No,
            search,
            arguments: Asked::No,
            path: None,
            signature: None,
            check: None,
            reads_files: Task::ready(()),
            reads_arguments: Task::ready(()),
            reads_signature: Task::ready(()),
            _watch: watch,
        };
        this.follow(window, cx);
        this
    }

    /// Forgets what belonged to another process.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let inspected = model.inspected().filter(|_| model.shows_inspector());
        // Only a running process of one's own has anything to show.
        let is_readable = |i: &&Inspected| {
            i.row.pid > 0 && !i.row.restricted && !i.is_exited && i.row.start_time_ms.is_some()
        };
        let process = inspected.filter(is_readable);
        let process = process.map(|i| ProcessKey::from(&i.row));
        let path = inspected.and_then(|i| i.row.path.clone());
        let signature = model.reads.signature;
        if process != self.process {
            self.process = process;
            self.hide_files(window, cx);
            self.hide_arguments();
        }
        if path != self.path {
            self.path.clone_from(&path);
            (self.signature, self.check) = (None, None);
            self.reads_signature = Task::ready(());
            if let Some(path) = path {
                self.reads_signature = self.read(
                    cx,
                    move || signature(&path),
                    |this, found| this.signature = found,
                );
            }
        }
    }

    /// Reads something away from the main thread.
    fn read<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        read: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
    ) -> Task<()> {
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let found = cx.background_spawn(async move { read() }).await;
            let _ = this.update(cx, |this, cx| {
                done(this, found);
                cx.notify();
            });
        })
    }

    fn show_files(&mut self, cx: &mut Context<Self>) {
        let Some((pid, start)) = self.process.and_then(|p| Some((p.pid, p.start_time_ms?))) else {
            return;
        };
        let files = self.model.read(cx).reads.files;
        self.reads_files = self.read(
            cx,
            move || files(pid, start),
            |this, found| {
                this.files = found.map_or(Asked::Refused, |f| Asked::Shown(Rc::new(f)));
            },
        );
    }

    fn hide_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reads_files = Task::ready(());
        self.files = Asked::No;
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
    }

    fn show_arguments(&mut self, cx: &mut Context<Self>) {
        let Some((pid, start)) = self.process.and_then(|p| Some((p.pid, p.start_time_ms?))) else {
            return;
        };
        let arguments = self.model.read(cx).reads.arguments;
        self.reads_arguments = self.read(
            cx,
            move || arguments(pid, start),
            |this, found| {
                let text = found.map(|a| format::command_line(&a).into());
                this.arguments = text.map_or(Asked::Refused, Asked::Shown);
            },
        );
    }

    fn hide_arguments(&mut self) {
        self.reads_arguments = Task::ready(());
        self.arguments = Asked::No;
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let problem = self.model.read(cx).reads.problem;
        self.check = Some(Check::Running);
        self.reads_signature = self.read(
            cx,
            move || problem(&path),
            |this, problem| {
                this.check = Some(problem.map_or(Check::Fine, Check::Problem));
            },
        );
    }

    fn command_line(&self, cx: &mut Context<Self>) -> Div {
        let button = |id| parts::button(id, true, cx);
        let head = parts::heading("Command line");
        let head =
            match &self.arguments {
                Asked::Shown(text) => {
                    let text = text.to_string();
                    head.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("Copy command line").child("Copy").on_press(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                },
                            ))
                            .child(button("Hide command line").child("Hide").on_press(
                                cx.listener(|this, _, _, cx| {
                                    this.hide_arguments();
                                    cx.notify();
                                }),
                            )),
                    )
                }
                _ => head.child(
                    button("Show command line")
                        .child("Show")
                        .tip(|_| {
                            let why = "Arguments can hold passwords, so Metron reads them only now \
                                   and doesn't keep them";
                            Some(why.to_owned())
                        })
                        .on_press(cx.listener(|this, _, _, cx| this.show_arguments(cx))),
                ),
            };
        let body = match &self.arguments {
            Asked::No => None,
            Asked::Refused => Some(parts::caption("macOS doesn't show it.", cx).into_any_element()),
            Asked::Shown(text) => {
                let text = parts::text("arguments", text.clone(), cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(10.))
                    .line_height(px(13.));
                let text = div().id("argument-lines").max_h(px(160.)).child(text);
                Some(text.overflow_y_scrollbar().into_any_element())
            }
        };
        parts::section().child(head).children(body)
    }
}

/// The "…" button: what can be done to the process.
fn actions(model: &Model, inspected: &Inspected, cx: &App) -> Stateful<Div> {
    let is_enabled = !inspected.is_exited && !inspected.row.restricted;
    let ink = cx.theme().foreground;
    let ink = if is_enabled { ink } else { ink.opacity(0.3) };
    // Its menu opens below it, wherever that is.
    let place = Rc::new(Cell::new(Bounds::default()));
    let drawn = Rc::clone(&place);
    let place_it = canvas(move |bounds, _, _| drawn.set(bounds), |_, (), _, _| ());
    // What the menu can't say itself.
    let help = format!(
        "Pause, Background Mode, Quit\n\nPause: {PAUSE_HELP}\n\nBackground Mode: {}",
        background_help(model.top_tier())
    );
    let pid = inspected.row.pid;
    parts::button("actions", is_enabled, cx)
        .relative()
        .h(px(24.))
        .w(px(62.))
        .rounded(px(6.))
        .justify_start()
        .pl(px(11.5))
        .gap(px(17.))
        .child(icon("more", 15., ink))
        .child(icon("down", 10., ink))
        .child(place_it.absolute().inset_0())
        .aria_label("Actions")
        .tip(move |_| Some(help.clone()))
        .when(is_enabled, |d| {
            d.on_press(move |_, window, cx| {
                let at = place.get().bottom_left() + point(px(0.), px(4.));
                window.dispatch_action(Box::new(ShowActions(pid, at)), cx);
            })
        })
}

fn header(
    model: &Model,
    inspected: &Inspected,
    icons: &mut AppIcons,
    window: &Window,
    cx: &App,
) -> Div {
    let Inspected { row, is_exited } = inspected;
    let grey = cx.theme().muted_foreground;
    let is_pinned = model.settings().pinned.contains(&row.name);
    let (sign, verb) = if is_pinned {
        ("unpin", "Unpin")
    } else {
        ("pin-outline", "Pin")
    };
    let pin_help = if is_pinned {
        format!("Stop keeping “{}” at the top", row.name)
    } else {
        format!("Keep every “{}” at the top and on the CPU graph", row.name)
    };
    let name = row.name.clone();
    let pin = parts::button("pin process", true, cx)
        .h(px(25.))
        .w(px(39.))
        .rounded(px(6.))
        .child(icon(sign, 16., cx.theme().foreground))
        .aria_label(verb)
        .tip(move |_| Some(pin_help.clone()))
        .on_press(move |_, window, cx| {
            window.dispatch_action(Box::new(TogglePin(name.clone())), cx);
        });
    let actions = actions(model, inspected, cx);
    let picture = icons.picture(row.path.as_deref());
    let picture = div()
        .flex_none()
        .size(px(32.))
        .children(picture.map(|p| img(p).size(px(32.))));
    let title = parts::text("name", row.name.clone(), cx)
        .flex_1()
        .min_w_0()
        .text_size(px(15.))
        .line_height(px(19.5))
        .font_weight(FontWeight::SEMIBOLD)
        .line_clamp(2);

    let who = match model.arrangement.group(row.pid) {
        _ if row.pid > 0 => format!("PID {}", row.pid),
        app => format!("{} processes", app.map_or(0, |a| a.count)),
    };
    let who = div().child(who.clone()).says("who", who);
    let user = row.user.as_ref().map(|user| {
        let text = div().child(format!("· {user}"));
        text.says("user", user.clone())
    });
    let status = row.status.filter(|_| !is_exited).map(|status| {
        let is_notable = format::notable_status(Some(status)).is_some();
        let help = format::tooltip(Column::Status, row);
        let text = format::status(Some(status));
        div()
            .when(is_notable, |d| d.text_color(Ink::Orange.of(cx)))
            .child(format!("· {text}"))
            .says("status", text)
            .when_some(help, |d, help| d.tip(move |_| Some(help.clone())))
    });
    let red = Ink::Red.of(cx);
    let exited = is_exited.then(|| {
        div()
            .debug_selector(|| "exited".into())
            .px(px(5.))
            .rounded_full()
            .bg(red.opacity(0.15))
            .text_color(red)
            .text_size(px(10.))
            .line_height(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child("Exited")
            .says_itself("Exited")
    });
    let line = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .line_height(px(15.))
        .text_color(grey)
        .child(who)
        .children(user)
        .children(status)
        .children(exited);

    let now = (!is_exited).then(|| model.now());
    let started = words::started(row, now, &model.clock);
    let path = row.path.clone().map(|path| {
        // What the edges, the arrow and the gap before it leave. The arrow
        // follows the text, also when that takes several lines.
        let room = width(model) - 32. - 13. - 6.;
        let mono = cx.theme().mono_font_family.clone();
        let text = parts::text("path", path.clone(), cx)
            .w(wrapped_width(&path, mono, 10., room, window).ceil())
            .flex_none()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(10.))
            .line_height(px(13.))
            .text_color(grey)
            .line_clamp(3);
        div()
            .pt(px(2.5))
            .pb(px(0.5))
            .flex()
            .gap(px(6.))
            .child(text)
            .child(parts::reveal("reveal", path, 13., cx))
    });
    parts::section()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(picture)
                .child(title)
                .child(pin)
                .child(actions),
        )
        .child(line)
        .children(started.map(|text| parts::caption(text, cx).h(px(12.)).line_height(px(12.))))
        .children(path)
}

fn details(model: &Model, row: &ProcessRow, window: &Window, cx: &App) -> Div {
    let snapshot = model.snapshot.as_ref();
    let app = row.app_id.filter(|_| row.pid > 0).and_then(|id| {
        let app = snapshot?.apps.iter().find(|a| a.id == id)?;
        Some(app.name.as_str())
    });
    let figures = words::figures(row, app, model.top_tier());
    let width = parts::widest(figures.iter().map(|(name, _)| name.as_str()), window, cx);
    let rows = figures.into_iter().map(|(name, value)| {
        let id = SharedString::from(name.clone());
        let value = parts::text(id, value, cx).flex_1().min_w_0();
        parts::row(name, width, cx).items_center().child(value)
    });
    let why = format::tooltip(Column::Name, row).filter(|_| row.pid > 0);
    parts::section()
        .child(parts::heading("Details"))
        .child(div().flex().flex_col().gap(px(3.)).children(rows))
        .children(why.map(|why| parts::caption(why, cx)))
}

fn qos(row: &ProcessRow, window: &Window, cx: &App) -> Option<Div> {
    let shares = words::qos_shares(row.qos_times.as_ref()?);
    let is_empty = shares.is_empty();
    let width = parts::widest(shares.iter().map(|s| s.name), window, cx);
    let percent = parts::widest(shares.iter().map(|s| s.percent.as_str()), window, cx);
    let [full, track, edge] = look::share(cx);
    let grey = cx.theme().muted_foreground;
    let rows = shares.into_iter().map(|share| {
        let empty = div()
            .size_full()
            .rounded_full()
            .bg(track)
            .border(px(0.5))
            .border_color(edge);
        let bar = div()
            .relative()
            .flex_none()
            .w(px(80.))
            .h(px(8.))
            .child(empty)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    // Round at both ends, however little it is.
                    .w(px((80. * share.share as f32).max(4.)))
                    .rounded_full()
                    .bg(full),
            );
        parts::row(share.name, width, cx)
            .h(px(20.))
            .items_center()
            .child(bar)
            .child({
                let spoken = format!("{}, {}", share.percent, share.time);
                let text = div().w(percent).flex_none().child(share.percent);
                text.says(share.name, spoken)
            })
            .child(div().text_color(grey).child(share.time))
    });
    let heading = parts::heading("QoS").id("qos").tip(|_| {
        let help = "How urgent macOS considers the process's work. Background work runs on the \
                    slower tier.";
        Some(help.to_owned())
    });
    Some(
        parts::section()
            .child(heading)
            .children(is_empty.then(|| parts::caption("No CPU time yet.", cx)))
            .child(div().flex().flex_col().gap(px(3.)).children(rows)),
    )
}

/// A process that is selected with a click.
fn link(row: &ProcessRow, cx: &App) -> Stateful<Div> {
    let pid = row.pid;
    div()
        .id(("process", pid as u32 as u64))
        .debug_selector(|| format!("link {pid}"))
        .text_color(look::link(cx))
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(row.name.clone())
        .on_press(move |_, window, cx| {
            window.dispatch_action(Box::new(SelectProcess(pid)), cx);
        })
}

fn parents(row: &ProcessRow, rows: &Arrangement, cx: &App) -> Div {
    let chain = words::ancestors(row, rows);
    let is_empty = chain.is_empty();
    let half = look::link(cx).opacity(0.5);
    let links = chain.into_iter().enumerate().map(|(depth, parent)| {
        link(parent, cx)
            .ml(px(10. * depth as f32))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(13.))
            .line_height(px(16.))
            .whitespace_nowrap()
            .child(icon("parent", 13., look::link(cx).opacity(0.25)))
            .child(div().min_w_0().truncate().child(parent.name.clone()))
            .child(div().text_color(half).child(parent.pid.to_string()))
    });
    parts::section()
        .child(parts::heading("Parent chain"))
        .children(is_empty.then(|| parts::caption("No parent in the process table.", cx)))
        .children(links)
}

/// An app's busiest processes.
fn busiest(row: &ProcessRow, rows: &Arrangement, window: &Window, cx: &App) -> Div {
    let all = words::busiest_of_app(row.pid, rows);
    let figure = |row: &ProcessRow| match format::cell(Column::CpuAvg, row) {
        text if text == format::MISSING => text,
        text => text + "%",
    };
    let figures: Vec<String> = all.iter().map(|row| figure(row)).collect();
    let names = parts::widest(all.iter().map(|r| r.name.as_str()), window, cx);
    let width = parts::widest(figures.iter().map(String::as_str), window, cx);
    let rows = all.iter().zip(figures).map(|(row, figure)| {
        let name = link(row, cx).aria_value(figure.clone());
        let name = name.w(names).min_w_0().truncate();
        div()
            .flex()
            .gap_3()
            .text_size(px(12.))
            .line_height(px(15.))
            .font_features(crate::draw::even_digits())
            .child(name.child(row.name.clone()))
            .child(div().w(width).flex_none().text_right().child(figure))
    });
    parts::section()
        .child(parts::heading("Busiest processes, last 60 s"))
        .child(div().flex().flex_col().gap(px(3.)).children(rows))
}

const HOW: &str = "Select a process in the list to inspect it.";

/// Nothing is selected.
fn nothing(cx: &App) -> Div {
    let grey = cx.theme().muted_foreground;
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .p_4()
        .text_center()
        .child(icon("inspector", 46., grey))
        .child(
            div()
                .text_size(px(17.))
                .line_height(px(22.))
                .font_weight(FontWeight::BOLD)
                .child("No Process Selected")
                .heads("No Process Selected"),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(14.))
                .text_color(grey)
                .child(HOW)
                .says_itself(HOW),
        )
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = self.model.clone();
        let model = entity.read(cx);
        let Some(inspected) = model.inspected() else {
            return nothing(cx).into_any_element();
        };
        let row = &inspected.row;
        let rows = &model.arrangement;
        let relatives = if row.pid < 0 {
            busiest(row, rows, window, cx)
        } else {
            parents(row, rows, cx)
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p_4()
            .child(header(model, inspected, &mut self.icons, window, cx))
            .child(chart::chart(model, inspected, cx))
            .child(details(model, row, window, cx))
            .children(qos(row, window, cx))
            .child(relatives);
        let signature = self.signature_section(window, cx);
        let private = self.process.is_some().then(|| {
            let files = self.files_section(cx);
            [files, self.command_line(cx)]
        });
        let content = content
            .children(signature)
            .children(private.into_iter().flatten());
        div()
            .id("inspector")
            .debug_selector(|| "inspector panel".into())
            .role(Role::Group)
            .aria_label("Inspector")
            .size_full()
            .overflow_y_scrollbar()
            .child(content)
            .into_any_element()
    }
}
