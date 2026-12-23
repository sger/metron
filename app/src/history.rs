//! The stretch of the recorded history that the Timeline shows. It is read
//! away from the main thread, one question after the other: whoever zooms or
//! drags asks faster than files can be read, and what is out of date by then
//! is never asked.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AppContext, AsyncApp, Context, EventEmitter, Task};
use metron_model::history::{Timeline, View};
use metron_view::TimelineRange;
use metron_view::timeline::{Bounds, Grip, Span, strip_top};

/// Points of the graphs and of the strip.
const POINTS: u32 = 600;
const STRIP_POINTS: u32 = 400;

/// A history and its clock, which stands still for a made-up one.
#[derive(Clone)]
pub struct Source {
    pub folder: PathBuf,
    pub now: Rc<dyn Fn() -> u64>,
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
        let now = Rc::new(crate::sampling::now_ms);
        Self { folder, now }
    }
}

/// What the graphs show.
pub struct Shown {
    pub range: TimelineRange,
    pub view: View,
}

/// Everything that was recorded, up to a week, for the strip.
pub struct Overview {
    pub from_ms: u64,
    pub to_ms: u64,
    pub view: View,
    /// The CPU % at its upper edge.
    pub top: f64,
}

/// Something was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    Graphs,
    Strip,
}

enum Question {
    Graphs(TimelineRange),
    Strip(u64),
    /// When the last record is.
    Last,
}

enum Answer {
    Graphs {
        shown: Shown,
        is_empty: bool,
    },
    /// Nothing without a history.
    Strip(Option<Overview>),
    Last(Option<u64>),
}

impl Question {
    fn ask(self, timeline: &Timeline, folder: &Path) -> std::io::Result<Answer> {
        match self {
            Self::Graphs(range) => {
                let view = timeline.view(range.from_ms(), range.to_ms(), POINTS)?;
                let is_empty = view.points.is_empty() && timeline.extent()?.is_none();
                let shown = Shown { range, view };
                Ok(Answer::Graphs { shown, is_empty })
            }
            Self::Strip(now) => {
                // A week of minutes takes 126 MB, which `timeline` would
                // keep. The strip needs them for a moment every few minutes.
                let timeline = Timeline::open(folder);
                let Some((first, _)) = timeline.extent()? else {
                    return Ok(Answer::Strip(None));
                };
                // At least an hour, at most a week, always up to now.
                let from = first
                    .max(now.saturating_sub(Span::Week.ms()))
                    .min(now.saturating_sub(Span::Hour.ms()));
                let view = timeline.view(from, now, STRIP_POINTS)?;
                let peaks = view.points.iter().map(|p| p.cpu_pct.max);
                Ok(Answer::Strip(Some(Overview {
                    from_ms: from,
                    to_ms: now,
                    top: strip_top(peaks.fold(0., f64::max)),
                    view,
                })))
            }
            Self::Last => Ok(Answer::Last(timeline.extent()?.map(|(_, last)| last))),
        }
    }
}

/// What has to be read as soon as nothing else is.
#[derive(Default)]
struct Wanted {
    graphs: bool,
    strip: bool,
    last: bool,
}

pub struct History {
    folder: PathBuf,
    timeline: Arc<Timeline>,
    now: Rc<dyn Fn() -> u64>,
    range: TimelineRange,
    /// It trails `range` while something is read.
    shown: Option<Rc<Shown>>,
    overview: Option<Rc<Overview>>,
    /// Nothing has ever been recorded.
    is_empty: bool,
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
            range,
            shown: None,
            overview: None,
            is_empty: false,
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
        self.go(self.range.moved(by, self.now(), true), cx);
    }

    pub fn show_now(&mut self, cx: &mut Context<Self>) {
        self.go(self.range.ending_now(self.now()), cx);
    }

    /// The last thing recorded, when the visible time has nothing.
    pub fn show_last(&mut self, cx: &mut Context<Self>) {
        self.wanted.last = true;
        self.read(cx);
    }

    /// Shows `factor` times as much time. The moment at `share` of the
    /// graph's width stays where it is.
    pub fn zoom(&mut self, factor: f64, share: f64, cx: &mut Context<Self>) {
        let next = self.range.zoomed(factor, share, self.now(), None);
        self.go(next, cx);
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
            limit_ms: self.now(),
            is_now: true,
        })
    }

    fn go(&mut self, next: TimelineRange, cx: &mut Context<Self>) {
        if next == self.range {
            return;
        }
        if reads_minutes(&self.range) && !reads_minutes(&next) {
            // Lets go of the minutes it has read.
            self.timeline = Arc::new(Timeline::open(&self.folder));
        }
        self.range = next;
        self.wanted.graphs = true;
        self.read(cx);
        self.keep_up(cx);
        cx.notify();
    }

    /// Reads what may have changed since.
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        if self.range.follows() {
            self.range = self.range.ending_now(now);
        }
        self.wanted.graphs |= self.range.follows() || self.is_empty || self.shown.is_none();
        self.wanted.strip |= match &self.overview {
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
        if std::mem::take(&mut wanted.last) {
            Some(Question::Last)
        } else if std::mem::take(&mut wanted.graphs) {
            Some(Question::Graphs(self.range))
        } else if std::mem::take(&mut wanted.strip) {
            Some(Question::Strip(self.now()))
        } else {
            None
        }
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
        let folder = self.folder.clone();
        let answer = cx.background_spawn(async move { question.ask(&timeline, &folder) });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.is_reading = false;
                this.take(answer, cx);
                this.read(cx);
            });
        })
        .detach();
    }

    fn take(&mut self, answer: std::io::Result<Answer>, cx: &mut Context<Self>) {
        match answer {
            Ok(Answer::Graphs { shown, is_empty }) => {
                self.shown = Some(Rc::new(shown));
                self.is_empty = is_empty;
                cx.emit(Read::Graphs);
            }
            Ok(Answer::Strip(overview)) => {
                self.overview = overview.map(Rc::new);
                cx.emit(Read::Strip);
            }
            Ok(Answer::Last(Some(last))) => {
                let from = last.saturating_sub(self.range.length_ms());
                self.go(TimelineRange::new(from, last), cx);
            }
            Ok(Answer::Last(None)) => {}
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }
}
