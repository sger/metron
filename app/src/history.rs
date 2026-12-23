//! What the Timeline shows of the recorded history or of a recording: its
//! graphs, the lines of single processes, and one moment or the totals of a
//! stretch. It is read away from the main thread, one question after the
//! other: whoever zooms or drags asks faster than files can be read, and what
//! is out of date by then is never asked.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AppContext, AsyncApp, Context, EventEmitter, Task};
use metron_model::InsightRow;
use metron_model::history::{Figure, Moment, ProcessLine, Stretch, Timeline, View};
use metron_view::TimelineRange;
use metron_view::drawn::{DrawnNames, FIGURES};
use metron_view::events::GraphMarker;
use metron_view::happened;
use metron_view::moment::covered;
use metron_view::pauses::{Pause, pause_at, pauses};
use metron_view::timeline::{Bounds, Grip, Span, strip_top};

/// Points of the graphs and of the strip.
const POINTS: u32 = 600;
const STRIP_POINTS: u32 = 400;

/// Hears which file the user chose.
pub type Chosen = Box<dyn FnOnce(PathBuf)>;

/// A history and its clock, which stands still for a made-up one.
#[derive(Clone)]
pub struct Source {
    pub folder: PathBuf,
    pub now: Rc<dyn Fn() -> u64>,
    /// Asks the user for a recording.
    pub choose: fn(Chosen),
}

impl Source {
    /// What the background recorder of this computer writes.
    pub fn real() -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        let folder = home.join("Library/Application Support/Metron/history");
        Self::of(folder)
    }

    /// Another folder, up to now.
    pub fn of(folder: PathBuf) -> Self {
        Self {
            folder,
            now: Rc::new(crate::sampling::now_ms),
            choose: crate::sys::choose_recording,
        }
    }
}

/// What the Timeline opens at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// A moment, and whose lines to draw: names, or an alert's pattern.
    Moment(u64, Vec<String>),
    /// These names, in whatever time it shows.
    Processes(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Nothing,
    Moment(u64),
    /// Whole minutes, from and to.
    Range(u64, u64),
}

/// What stands below the graphs while nothing is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Below {
    Totals,
    /// The long stretches of high load.
    Happened,
}

/// What the graphs show.
pub struct Shown {
    pub range: TimelineRange,
    pub view: View,
    /// Its gaps, those that belong together as one.
    pub pauses: Vec<Pause>,
    pub figure: Figure,
    /// Whose lines are among them.
    pub drawn: DrawnNames,
    pub lines: Vec<ProcessLine>,
}

/// What is below the graphs.
pub enum Details {
    /// The record closest to the moment, unless nothing was recorded then.
    Moment(Option<Box<Moment>>),
    Totals {
        rows: Arc<[InsightRow]>,
        /// How much they know.
        note: Option<String>,
        /// Over more than a day.
        is_long: bool,
    },
    /// The newest first.
    Happened(Vec<Stretch>),
}

/// Everything that was recorded, up to 30 days, for the strip.
pub struct Overview {
    pub from_ms: u64,
    pub to_ms: u64,
    pub view: View,
    /// The CPU % at its upper edge.
    pub top: f64,
    /// Whether this computer has a battery.
    has_battery: bool,
}

/// A CSV file instead of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub name: String,
    /// The times of its first and last record.
    pub from_ms: u64,
    pub to_ms: u64,
}

/// Something was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    Graphs,
    Strip,
    Details,
}

/// What is selected, and what is wanted when nothing is.
type Part = (Selection, Below);

enum Question {
    Open(PathBuf),
    /// Whom these names and patterns meant at a time.
    Names(Vec<String>, u64),
    /// When the last record is.
    Last,
    /// The record after (true) or before a time.
    Step(u64, bool),
    Graphs(TimelineRange, Figure, DrawnNames),
    /// Of what is selected, or else of all that is visible.
    Details(Part, TimelineRange),
    /// Up to now, or a recording's own times.
    Strip(Option<Recording>, u64),
}

enum Answer {
    Open(PathBuf, io::Result<(Timeline, u64, u64)>),
    Names(Vec<String>),
    Last(Option<u64>),
    Step(Option<u64>),
    Graphs {
        shown: Shown,
        is_empty: bool,
    },
    Details(Part, Details),
    /// Nothing without a history.
    Strip(Option<Overview>),
}

/// The names a pattern stood for then, or a plain name as it is.
fn meant(timeline: &Timeline, name: String, time_ms: u64) -> Vec<String> {
    let found = timeline.names_matching(&name, time_ms).unwrap_or_default();
    // A pattern that finds nothing isn't a name that could be drawn.
    if found.is_empty() && !name.contains('*') {
        vec![name]
    } else {
        found
    }
}

impl Question {
    fn ask(self, timeline: &Timeline, folder: &Path, is_recording: bool) -> io::Result<Answer> {
        match self {
            Self::Open(path) => {
                let opened = Timeline::open_recording(&path).and_then(|timeline| {
                    let extent = timeline.extent()?;
                    let (from, to) = extent.ok_or_else(|| io::Error::other("it has no records"))?;
                    Ok((timeline, from, to))
                });
                Ok(Answer::Open(path, opened))
            }
            Self::Names(names, time) => {
                let found = names.into_iter().flat_map(|n| meant(timeline, n, time));
                Ok(Answer::Names(found.collect()))
            }
            Self::Last => Ok(Answer::Last(timeline.extent()?.map(|(_, last)| last))),
            Self::Step(from, forward) => Ok(Answer::Step(timeline.step(from, forward)?)),
            Self::Graphs(range, figure, drawn) => {
                let (from, to) = (range.from_ms(), range.to_ms());
                let view = timeline.view(from, to, POINTS)?;
                let names: Vec<String> = drawn.names().into_iter().map(str::to_owned).collect();
                let lines = if names.is_empty() {
                    vec![]
                } else {
                    timeline.process_lines(&names, figure, from, to, POINTS)?
                };
                let is_empty = view.points.is_empty() && timeline.extent()?.is_none();
                let shown = Shown {
                    range,
                    pauses: pauses(&view.gaps),
                    view,
                    figure,
                    drawn,
                    lines,
                };
                Ok(Answer::Graphs { shown, is_empty })
            }
            Self::Details(part, visible) => {
                let (from, to) = match part.0 {
                    Selection::Moment(time) => {
                        let details = Details::Moment(timeline.moment(time)?.map(Box::new));
                        return Ok(Answer::Details(part, details));
                    }
                    Selection::Nothing if part.1 == Below::Happened => {
                        let mut found = timeline.stretches(visible.from_ms(), visible.to_ms())?;
                        found.reverse();
                        return Ok(Answer::Details(part, Details::Happened(found)));
                    }
                    Selection::Range(from, to) => (from, to),
                    Selection::Nothing => visible.selection(visible.from_ms(), visible.to_ms()),
                };
                let totals = timeline.totals(from, to)?;
                let details = Details::Totals {
                    note: covered(&totals, is_recording),
                    is_long: to - from > Span::Day.ms(),
                    rows: totals.rows.into(),
                };
                Ok(Answer::Details(part, details))
            }
            Self::Strip(Some(file), _) => {
                let overview = Overview::read(timeline, file.from_ms, file.to_ms)?;
                Ok(Answer::Strip(Some(overview)))
            }
            Self::Strip(None, now) => {
                // `timeline` would keep all the minutes it reads for this. The
                // strip needs them for a moment every few minutes.
                let timeline = Timeline::open(folder);
                let Some((first, _)) = timeline.extent()? else {
                    return Ok(Answer::Strip(None));
                };
                // At least an hour, at most 30 days, always up to now.
                let from = first
                    .max(now.saturating_sub(Span::Month.ms()))
                    .min(now.saturating_sub(Span::Hour.ms()));
                Ok(Answer::Strip(Some(Overview::read(&timeline, from, now)?)))
            }
        }
    }
}

impl Overview {
    fn read(timeline: &Timeline, from_ms: u64, to_ms: u64) -> io::Result<Self> {
        let view = timeline.view(from_ms, to_ms, STRIP_POINTS)?;
        let peaks = view.points.iter().map(|p| p.cpu_pct.max);
        Ok(Self {
            from_ms,
            to_ms,
            top: strip_top(peaks.fold(0., f64::max)),
            has_battery: view.points.iter().any(|p| p.battery_pct.is_some()),
            view,
        })
    }
}

/// What has to be read as soon as nothing else is.
#[derive(Default)]
struct Wanted {
    open: Option<PathBuf>,
    names: Option<(Vec<String>, u64)>,
    last: bool,
    /// So many records on from the selected one, or back below 0.
    steps: i32,
    graphs: bool,
    details: bool,
    strip: bool,
}

pub struct History {
    folder: PathBuf,
    timeline: Arc<Timeline>,
    now: Rc<dyn Fn() -> u64>,
    pub choose: fn(Chosen),
    recording: Option<Recording>,
    /// Counts what was opened and closed: an answer about something else than
    /// what is open now is dropped.
    opened: u32,
    range: TimelineRange,
    figure: Figure,
    drawn: DrawnNames,
    selection: Selection,
    below: Below,
    /// These trail what was asked for while something is read.
    shown: Option<Rc<Shown>>,
    details: Option<(Part, Rc<Details>)>,
    overview: Option<Rc<Overview>>,
    /// Nothing has ever been recorded.
    is_empty: bool,
    /// Why nothing was recorded at the selected moment.
    pause: Option<Pause>,
    error: Option<String>,
    wanted: Wanted,
    is_reading: bool,
    is_seen: bool,
    /// Keeps up with now, this often.
    follow: Task<()>,
    every: u64,
}

impl EventEmitter<Read> for History {}

/// Whether the graphs of this much time come from minutes, not samples.
fn reads_minutes(range: &TimelineRange) -> bool {
    range.length_ms() > 3 * Span::Hour.ms()
}

impl History {
    /// The last hour. It reads nothing before somebody can see it.
    pub fn new(source: Source) -> Self {
        let range = TimelineRange::ending_at(Span::Hour, (source.now)());
        Self {
            timeline: Arc::new(Timeline::open(&source.folder)),
            folder: source.folder,
            now: source.now,
            choose: source.choose,
            recording: None,
            opened: 0,
            range,
            figure: Figure::Cpu,
            drawn: DrawnNames::default(),
            selection: Selection::Nothing,
            below: Below::Totals,
            shown: None,
            details: None,
            overview: None,
            is_empty: false,
            pause: None,
            error: None,
            wanted: Wanted::default(),
            is_reading: false,
            is_seen: false,
            follow: Task::ready(()),
            every: 0,
        }
    }

    pub fn now(&self) -> u64 {
        (self.now)()
    }

    pub fn range(&self) -> &TimelineRange {
        &self.range
    }

    pub fn shown(&self) -> Option<&Rc<Shown>> {
        self.shown.as_ref()
    }

    pub fn overview(&self) -> Option<&Rc<Overview>> {
        self.overview.as_ref()
    }

    pub fn recording(&self) -> Option<&Recording> {
        self.recording.as_ref()
    }

    /// What the graphs show.
    pub fn figure(&self) -> Figure {
        self.figure
    }

    /// What there is to choose from: the battery only if there is one.
    pub fn figures(&self) -> Vec<Figure> {
        let has_battery = self.overview.as_ref().is_some_and(|o| o.has_battery);
        let is_there = |f: &Figure| *f != Figure::Battery || has_battery || self.figure == *f;
        FIGURES.into_iter().filter(is_there).collect()
    }

    pub fn drawn(&self) -> &DrawnNames {
        &self.drawn
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn below(&self) -> Below {
        self.below
    }

    /// What belongs below the graphs now. Without a selection that depends on
    /// what was chosen there.
    fn part(&self) -> Part {
        match self.selection {
            Selection::Nothing => (Selection::Nothing, self.below),
            some => (some, Below::Totals),
        }
    }

    /// Until the ones of the selection are read, those from before.
    pub fn details(&self) -> Option<&Rc<Details>> {
        self.details.as_ref().map(|(_, details)| details)
    }

    /// The selected moment's record.
    pub fn moment(&self) -> Option<&Moment> {
        match &self.details {
            Some((of, details)) if *of == self.part() => match &**details {
                Details::Moment(moment) => moment.as_deref(),
                Details::Totals { .. } | Details::Happened(_) => None,
            },
            _ => None,
        }
    }

    /// What the selected moment lies in when nothing was recorded then.
    pub fn pause(&self) -> Option<&Pause> {
        self.pause.as_ref()
    }

    /// The selected moment: its record's time, as soon as that is known.
    pub fn moment_ms(&self) -> Option<u64> {
        let Selection::Moment(time) = self.selection else {
            return None;
        };
        Some(self.moment().map_or(time, Moment::time_ms))
    }

    pub fn is_empty(&self) -> bool {
        self.is_empty
    }

    pub fn error(&self) -> Option<&String> {
        self.error.as_ref()
    }

    pub fn dismiss_error(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    /// Whether its window can be seen. Nothing is read otherwise.
    pub fn seen(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        if self.is_seen == is_seen {
            return;
        }
        self.is_seen = is_seen;
        if is_seen {
            self.catch_up(cx);
        }
        self.keep_up(cx);
    }

    // MARK: Moving

    /// Where later stops: now, or the recording's end.
    fn limit(&self) -> u64 {
        self.recording
            .as_ref()
            .map_or_else(|| self.now(), |r| r.to_ms)
    }

    pub fn can_go_earlier(&self) -> bool {
        let start = self.recording.as_ref().map(|r| r.from_ms);
        start.is_none_or(|start| self.range.from_ms() > start)
    }

    pub fn can_go_later(&self) -> bool {
        match &self.recording {
            Some(recording) => self.range.to_ms() < recording.to_ms,
            None => !self.range.follows(),
        }
    }

    /// This much time, up to now or to where the range ends.
    pub fn show(&mut self, span: Span, cx: &mut Context<Self>) {
        let now = self.now();
        let next = if self.range.follows() {
            TimelineRange::ending_at(span, now)
        } else {
            TimelineRange::ending_at(span, self.range.to_ms()).moved(0, now, true)
        };
        self.go(next, cx);
    }

    /// Its own length earlier (-1) or later (1).
    pub fn step(&mut self, by: i32, cx: &mut Context<Self>) {
        let is_now = self.recording.is_none();
        self.go(self.range.moved(by, self.limit(), is_now), cx);
    }

    pub fn show_now(&mut self, cx: &mut Context<Self>) {
        self.go(self.range.ending_now(self.now()), cx);
    }

    /// The whole recording.
    pub fn show_all(&mut self, cx: &mut Context<Self>) {
        if let Some(all) = &self.recording {
            self.go(TimelineRange::new(all.from_ms, all.to_ms), cx);
        }
    }

    /// The last thing recorded, when the visible time has nothing.
    pub fn show_last(&mut self, cx: &mut Context<Self>) {
        self.wanted.last = true;
        self.read(cx);
    }

    /// Shows `factor` times as much time. The moment at `share` of the
    /// graph's width stays where it is.
    pub fn zoom(&mut self, factor: f64, share: f64, cx: &mut Context<Self>) {
        let earliest = self.recording.as_ref().map(|r| r.from_ms);
        let next = self.range.zoomed(factor, share, self.limit(), earliest);
        self.go(next, cx);
    }

    pub fn zoom_to_selection(&mut self, cx: &mut Context<Self>) {
        if let Selection::Range(from, to) = self.selection {
            let next = TimelineRange::new(from, to.min(self.limit()));
            self.choose_part(Selection::Nothing, cx);
            self.go(next, cx);
        }
    }

    /// The strip's window or one of its edges was dragged so far since the
    /// range was `start`.
    pub fn drag(&mut self, grip: Grip, by_ms: i64, start: &TimelineRange, cx: &mut Context<Self>) {
        if let Some(bounds) = self.bounds() {
            self.go(start.dragged(grip, by_ms, bounds), cx);
        }
    }

    /// Where a click in the strip puts the window.
    pub fn centered(&self, time_ms: u64) -> TimelineRange {
        self.bounds()
            .map_or(self.range, |bounds| self.range.centered(time_ms, bounds))
    }

    fn bounds(&self) -> Option<Bounds> {
        let overview = self.overview.as_ref()?;
        Some(Bounds {
            earliest_ms: overview.from_ms,
            limit_ms: self.limit(),
            is_now: self.recording.is_none(),
        })
    }

    fn go(&mut self, next: TimelineRange, cx: &mut Context<Self>) {
        if next == self.range {
            return;
        }
        let is_shorter = reads_minutes(&self.range) && !reads_minutes(&next);
        if is_shorter && self.recording.is_none() {
            // Lets go of the minutes it has read.
            self.timeline = Arc::new(Timeline::open(&self.folder));
        }
        self.range = next;
        self.wanted.graphs = true;
        // A moment stays what it is, the totals of everything visible don't.
        self.wanted.details |= self.selection == Selection::Nothing;
        self.read(cx);
        self.keep_up(cx);
        cx.notify();
    }

    // MARK: Selecting

    fn choose_part(&mut self, part: Selection, cx: &mut Context<Self>) {
        if self.selection != part {
            self.selection = part;
            self.wanted.details = true;
        }
        self.wanted.steps = 0;
        self.read(cx);
        cx.notify();
    }

    pub fn select(&mut self, time_ms: u64, cx: &mut Context<Self>) {
        self.choose_part(Selection::Moment(time_ms), cx);
    }

    /// The minutes between two times, in any order.
    pub fn select_range(&mut self, a_ms: u64, b_ms: u64, cx: &mut Context<Self>) {
        let (from, to) = self.range.selection(a_ms, b_ms);
        self.choose_part(Selection::Range(from, to), cx);
    }

    /// A spike or an alert: its record, and its processes.
    pub fn select_mark(&mut self, mark: &GraphMarker, cx: &mut Context<Self>) {
        self.pass(mark.names.clone(), mark.time_ms);
        self.select(mark.time_ms, cx);
    }

    /// Totals, or what happened, for whenever nothing is selected.
    pub fn show_below(&mut self, below: Below, cx: &mut Context<Self>) {
        if self.below != below {
            self.below = below;
            self.wanted.details |= self.selection == Selection::Nothing;
            self.read(cx);
            cx.notify();
        }
    }

    /// One of the long stretches: its totals, and the line of the program
    /// behind it.
    pub fn select_stretch(&mut self, stretch: &Stretch, cx: &mut Context<Self>) {
        let cause = stretch.cause().map(|cause| &cause.name);
        self.drawn.pass(cause.as_slice());
        self.figure = happened::figure(stretch.kind);
        self.lines_changed(cx);
        self.choose_part(Selection::Range(stretch.from_ms, stretch.to_ms), cx);
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.choose_part(Selection::Nothing, cx);
    }

    /// The record after the selected one, or before it. The graphs follow
    /// when it is outside them.
    pub fn step_moment(&mut self, forward: bool, cx: &mut Context<Self>) {
        if matches!(self.selection, Selection::Moment(_)) {
            self.wanted.steps += if forward { 1 } else { -1 };
            self.read(cx);
        }
    }

    fn stepped(&mut self, next: Option<u64>, cx: &mut Context<Self>) {
        let Some(next) = next else {
            self.wanted.steps = 0;
            return;
        };
        if !matches!(self.selection, Selection::Moment(_)) {
            return;
        }
        let steps = self.wanted.steps;
        self.select(next, cx);
        self.wanted.steps = steps;
        if !(self.range.from_ms()..=self.range.to_ms()).contains(&next) {
            let length = self.range.length_ms();
            let end = next + length / 2;
            let around = TimelineRange::new(end.saturating_sub(length), end);
            self.go(around.moved(0, self.limit(), false), cx);
        }
    }

    // MARK: Lines of processes

    /// Draws this name, or takes it away. Processes have no temperature and no
    /// battery, so their lines are drawn with the CPU instead.
    pub fn toggle(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.figure.has_processes() {
            self.drawn.toggle(name);
        } else {
            self.figure = Figure::Cpu;
            self.drawn.draw(&[name]);
        }
        self.lines_changed(cx);
    }

    pub fn show_figure(&mut self, figure: Figure, cx: &mut Context<Self>) {
        if self.figure != figure {
            self.figure = figure;
            self.lines_changed(cx);
        }
    }

    fn lines_changed(&mut self, cx: &mut Context<Self>) {
        self.wanted.graphs = true;
        self.read(cx);
        cx.notify();
    }

    /// Draws whom a spike or an alert was about, instead of the last one's.
    fn pass(&mut self, names: Vec<String>, time_ms: u64) {
        if !names.is_empty() {
            self.wanted.names = Some((names, time_ms));
        }
    }

    // MARK: What to show

    /// What was clicked in another window.
    pub fn open(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.close_recording(cx);
        }
        match subject {
            Subject::Processes(names) => {
                self.drawn.draw(&names);
                if !self.figure.has_processes() {
                    self.figure = Figure::Cpu;
                }
                self.lines_changed(cx);
            }
            Subject::Moment(time, names) => {
                self.pass(names, time);
                self.select(time, cx);
                let (now, hour) = (self.now(), Span::Hour.ms());
                let next = if now.saturating_sub(time) < hour {
                    TimelineRange::ending_at(Span::Hour, now)
                } else {
                    let from = time.saturating_sub(hour / 2);
                    TimelineRange::new(from, from + hour).moved(0, now, false)
                };
                self.go(next, cx);
            }
        }
    }

    /// Shows a CSV file. If it can't be read, everything stays as it is.
    pub fn open_recording(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.wanted.open = Some(path);
        self.read(cx);
    }

    /// Back to the history.
    pub fn close_recording(&mut self, cx: &mut Context<Self>) {
        let timeline = Timeline::open(&self.folder);
        let hour = TimelineRange::ending_at(Span::Hour, self.now());
        self.turn_to(timeline, None, hour, cx);
    }

    fn turn_to(
        &mut self,
        timeline: Timeline,
        recording: Option<Recording>,
        range: TimelineRange,
        cx: &mut Context<Self>,
    ) {
        self.opened += 1;
        self.timeline = Arc::new(timeline);
        (self.recording, self.range) = (recording, range);
        (self.selection, self.drawn) = (Selection::Nothing, DrawnNames::default());
        (self.overview, self.error) = (None, None);
        if self.figure == Figure::Battery {
            // It may not have one.
            self.figure = Figure::Cpu;
        }
        self.wanted = Wanted {
            graphs: true,
            details: true,
            strip: true,
            ..Wanted::default()
        };
        self.read(cx);
        self.keep_up(cx);
        cx.notify();
    }

    fn take_file(
        &mut self,
        path: &Path,
        opened: io::Result<(Timeline, u64, u64)>,
        cx: &mut Context<Self>,
    ) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match opened {
            Ok((timeline, from_ms, to_ms)) => {
                let recording = Recording {
                    name: name.into_owned(),
                    from_ms,
                    to_ms,
                };
                let all = TimelineRange::new(from_ms, to_ms);
                self.turn_to(timeline, Some(recording), all, cx);
            }
            Err(e) => self.error = Some(format!("Can't open “{name}”: {e}")),
        }
    }

    // MARK: Reading

    /// Reads what may have changed since.
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        if self.range.follows() {
            self.range = self.range.ending_now(now);
        }
        let is_old = self.range.follows() || self.is_empty || self.shown.is_none();
        self.wanted.graphs |= is_old;
        self.wanted.details |=
            is_old && self.selection == Selection::Nothing || self.details.is_none();
        self.wanted.strip |= match &self.overview {
            Some(_) if self.recording.is_some() => false,
            // A point of it is wide, so it is read again only now and then.
            Some(o) => {
                let point = (o.to_ms - o.from_ms) / 200;
                now.saturating_sub(o.to_ms) > point.clamp(30_000, 300_000)
            }
            None => true,
        };
        self.read(cx);
        cx.notify();
    }

    fn keep_up(&mut self, cx: &mut Context<Self>) {
        let every = if self.is_seen {
            self.range.refresh_ms()
        } else {
            0
        };
        if std::mem::replace(&mut self.every, every) == every {
            return;
        }
        self.follow = if every == 0 {
            Task::ready(())
        } else {
            let every = std::time::Duration::from_millis(every);
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(every).await;
                    if this.update(cx, |this, cx| this.catch_up(cx)).is_err() {
                        return;
                    }
                }
            })
        };
    }

    fn next(&mut self) -> Option<Question> {
        let wanted = &mut self.wanted;
        if let Some(path) = wanted.open.take() {
            return Some(Question::Open(path));
        }
        if let Some((names, time)) = wanted.names.take() {
            return Some(Question::Names(names, time));
        }
        if std::mem::take(&mut wanted.last) {
            return Some(Question::Last);
        }
        if wanted.steps != 0 {
            let forward = wanted.steps > 0;
            wanted.steps -= wanted.steps.signum();
            return Some(Question::Step(self.moment_ms()?, forward));
        }
        if std::mem::take(&mut wanted.graphs) {
            let drawn = self.drawn.clone();
            return Some(Question::Graphs(self.range, self.figure, drawn));
        }
        if std::mem::take(&mut wanted.details) {
            return Some(Question::Details(self.part(), self.range));
        }
        let strip = std::mem::take(&mut wanted.strip);
        strip.then(|| Question::Strip(self.recording.clone(), self.now()))
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if self.is_reading || !self.is_seen {
            return;
        }
        let Some(question) = self.next() else {
            return;
        };
        self.is_reading = true;
        let timeline = Arc::clone(&self.timeline);
        let (folder, is_recording) = (self.folder.clone(), self.recording.is_some());
        let of = self.opened;
        let answer =
            cx.background_spawn(async move { question.ask(&timeline, &folder, is_recording) });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.is_reading = false;
                if of == this.opened {
                    this.take(answer, cx);
                }
                this.read(cx);
            });
        })
        .detach();
    }

    /// Finds out why the selected moment has no record. Either the graphs
    /// around it or the moment itself may be read first.
    fn explain(&mut self) {
        let (Some((of, details)), Some(shown)) = (&self.details, &self.shown) else {
            return;
        };
        if let (Selection::Moment(time), Details::Moment(None)) = (of.0, &**details)
            && let Some(pause) = pause_at(&shown.pauses, time)
        {
            self.pause = Some(*pause);
        }
    }

    fn take(&mut self, answer: io::Result<Answer>, cx: &mut Context<Self>) {
        match answer {
            Ok(Answer::Open(path, opened)) => self.take_file(&path, opened, cx),
            Ok(Answer::Names(names)) => {
                // Spikes and alerts are about CPU.
                self.drawn.pass(&names);
                self.figure = Figure::Cpu;
                self.wanted.graphs = true;
            }
            Ok(Answer::Last(Some(last))) => {
                let from = last.saturating_sub(self.range.length_ms());
                self.go(TimelineRange::new(from, last), cx);
            }
            Ok(Answer::Last(None)) => {}
            Ok(Answer::Step(next)) => self.stepped(next, cx),
            Ok(Answer::Graphs { shown, is_empty }) => {
                self.shown = Some(Rc::new(shown));
                self.is_empty = is_empty;
                self.explain();
                cx.emit(Read::Graphs);
            }
            Ok(Answer::Details(of, details)) => {
                // Something else may be selected by now; that comes next.
                if of == self.part() {
                    self.pause = None;
                    self.details = Some((of, Rc::new(details)));
                    self.explain();
                    cx.emit(Read::Details);
                }
            }
            Ok(Answer::Strip(overview)) => {
                self.overview = overview.map(Rc::new);
                cx.emit(Read::Strip);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }
}
