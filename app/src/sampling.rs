//! When to take the next sample: every second while somebody can see a
//! window or a recording runs, every three otherwise. Also what the user
//! asks of the feed, which is away while it takes one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use gpui_kit::{AppContext, AsyncApp, Context, Entity, EventEmitter, Task};
use metron_sampler::SourceStatus;
use metron_view::pace::Audience;
use metron_view::{SamplingPace, TickSchedule};

use crate::feed::{Feed, Insights};
use crate::model::Model;
use crate::{notices, sys};

/// Where recordings go, and how the user gets to see them.
pub struct Shelf {
    pub folder: PathBuf,
    pub reveal: fn(&[String]),
}

impl Shelf {
    /// `~/Documents/Metron`, but made-up figures don't belong among real
    /// ones.
    pub fn usual(is_demo: bool) -> Self {
        let home = std::env::home_dir().filter(|_| !is_demo);
        let documents = home.map(|home| home.join("Documents"));
        Self {
            folder: documents.unwrap_or_else(std::env::temp_dir).join("Metron"),
            reveal: sys::reveal,
        }
    }
}

/// Unix ms.
pub fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as u64)
}

/// A window that needs samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Viewer {
    Main,
    Insights,
    /// What Metron can read here: it has to try everything.
    Sources,
}

/// There is a new sample, or a reason why there is none.
pub struct Sampled;

impl EventEmitter<Sampled> for Sampling {}

pub struct Sampling {
    model: Entity<Model>,
    demo: bool,
    /// Away while it takes a sample, and gone while nobody needs any.
    feed: Option<Feed>,
    is_busy: bool,
    /// The open windows, and whether any part of them can be seen.
    viewers: BTreeMap<Viewer, bool>,
    schedule: TickSchedule,
    audience: Audience,
    shelf: Shelf,
    /// The user wants to start or stop a recording, as soon as the feed is
    /// back.
    wants_recording: bool,
    /// The user wants the totals to start again, also as soon as it is back.
    wants_reset: bool,
    /// Waits for the next sample. Replaced when that is due at another time.
    nap: Task<()>,
    work: Task<()>,
}

impl Sampling {
    pub fn new(model: Entity<Model>, demo: bool, shelf: Shelf, cx: &mut Context<Self>) -> Self {
        let mut sampling = Self {
            model,
            demo,
            feed: None,
            is_busy: false,
            viewers: BTreeMap::from([(Viewer::Main, true)]),
            schedule: TickSchedule::new(cx.background_executor().now()),
            audience: Audience {
                visible: true,
                ..Audience::default()
            },
            shelf,
            wants_recording: false,
            wants_reset: false,
            nap: Task::ready(()),
            work: Task::ready(()),
        };
        sampling.start(cx);
        sampling
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.is_busy = true;
        let demo = self.demo;
        self.work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let feed = cx.background_spawn(async move { Feed::new(demo) }).await;
            let _ = this.update(cx, |this, cx| {
                this.is_busy = false;
                match feed {
                    Ok(feed) => {
                        let topology = Some(feed.topology());
                        this.model.update(cx, |m, _| m.topology = topology);
                        this.feed = Some(feed);
                        this.schedule = TickSchedule::new(cx.background_executor().now());
                        this.go_on(cx);
                    }
                    Err(e) => this.fail(&e, cx),
                }
            });
        });
    }

    /// Whether any part of an open window can be seen.
    pub fn seen(&mut self, viewer: Viewer, is_seen: bool, cx: &mut Context<Self>) {
        if self.viewers.insert(viewer, is_seen) == Some(is_seen) {
            return;
        }
        if is_seen {
            self.schedule.hurry();
            self.model.update(cx, |model, cx| {
                if viewer == Viewer::Main {
                    model.look_again();
                    cx.notify();
                }
                // What was counted so far shows at once.
                if viewer == Viewer::Insights
                    && let Some(feed) = &mut self.feed
                {
                    model.insights = Some(feed.insights());
                }
            });
        }
        self.count_viewers(cx);
    }

    /// The window has been closed.
    pub fn closed(&mut self, viewer: Viewer, cx: &mut Context<Self>) {
        if self.viewers.remove(&viewer).is_some() {
            if viewer == Viewer::Insights {
                self.model.update(cx, |model, _| model.insights = None);
            }
            self.count_viewers(cx);
        }
    }

    /// Starts the totals per name again from now.
    pub fn reset_insights(&mut self, cx: &mut Context<Self>) {
        self.model
            .update(cx, |model, _| model.insights = Some(Insights::default()));
        self.wants_reset = true;
        self.reset();
    }

    /// At once, or when the feed comes back.
    fn reset(&mut self) {
        if let Some(feed) = &mut self.feed
            && std::mem::take(&mut self.wants_reset)
        {
            feed.reset_insights();
        }
    }

    /// The icon in the menu bar is there, or gone.
    pub fn menu_bar(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.audience.menu_bar = is_on;
        self.wait(cx);
    }

    /// Its panel opened or closed.
    pub fn panel(&mut self, is_open: bool, cx: &mut Context<Self>) {
        self.audience.panel = is_open;
        if is_open {
            self.schedule.hurry();
        }
        self.wait(cx);
    }

    fn count_viewers(&mut self, cx: &mut Context<Self>) {
        self.audience.visible = self.viewers.values().any(|is_seen| *is_seen);
        self.audience.hidden = !self.audience.visible && !self.viewers.is_empty();
        self.wait(cx);
    }

    /// Whether any part of that window can be seen.
    pub fn sees(&self, viewer: Viewer) -> bool {
        self.viewers.get(&viewer) == Some(&true)
    }

    /// Starts a recording, or stops the one that runs and shows its files.
    pub fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        self.wants_recording = !self.wants_recording;
        self.go_on(cx);
    }

    /// The feed is back: the user's wish comes before the next sample.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.reset();
        if !self.wants_recording {
            return self.wait(cx);
        }
        let Some(mut feed) = self.feed.take() else {
            return;
        };
        self.wants_recording = false;
        let stops = self.model.read(cx).recording.is_some();
        let now = now_ms();
        let stamp = self.model.read(cx).clock.file_stamp(now);
        let folder = self.shelf.folder.clone();
        self.nap = Task::ready(());
        self.is_busy = true;
        self.work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let change = async move {
                let recording = if stops {
                    Ok(feed.stop_recording())
                } else {
                    feed.start_recording(&folder, &stamp, now).map(Some)
                };
                (feed, recording)
            };
            let (feed, recording) = cx.background_spawn(change).await;
            let _ = this.update(cx, |this, cx| {
                (this.feed, this.is_busy) = (Some(feed), false);
                this.model.update(cx, |model, cx| {
                    match recording {
                        Ok(Some(ended)) if stops => {
                            model.recording_ended(&ended, now);
                            (this.shelf.reveal)(&ended.files);
                        }
                        Ok(Some(started)) => model.recording_started(started, now),
                        Ok(None) => model.recording = None,
                        Err(e) => model.recording_failed(e.to_string(), now),
                    }
                    cx.notify();
                });
                this.listen(cx);
                this.go_on(cx);
            });
        });
    }

    /// Whether every second counts, for the recording.
    fn listen(&mut self, cx: &Context<Self>) {
        let recording = self.model.read(cx).recording.as_ref();
        self.audience.recording = recording.is_some_and(|r| r.error.is_none());
    }

    fn wait(&mut self, cx: &mut Context<Self>) {
        // While a sample is taken, `sample` goes on from there.
        if self.is_busy {
            return;
        }
        let Some(pace) = SamplingPace::new(self.audience) else {
            // Its figures would be old when somebody needs them again.
            (self.feed, self.nap) = (None, Task::ready(()));
            return;
        };
        if self.feed.is_none() {
            return self.start(cx);
        }
        let due = self.schedule.due(pace.interval());
        let pause = due.saturating_duration_since(cx.background_executor().now());
        self.nap = cx.spawn(async move |this, cx: &mut AsyncApp| {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| this.sample(pace, cx));
        });
    }

    fn sample(&mut self, pace: SamplingPace, cx: &mut Context<Self>) {
        let Some(mut feed) = self.feed.take() else {
            return;
        };
        let now = cx.background_executor().now();
        self.schedule.ticked(now, pace.interval());
        self.is_busy = true;
        let mut request = if self.sees(Viewer::Main) {
            self.model.read(cx).request()
        } else {
            Default::default()
        };
        request.insights = self.sees(Viewer::Insights);
        if self.sees(Viewer::Sources) {
            (request.gpu, request.network) = (true, true);
        }
        // The icon alone has no use for it.
        request.power = !self.viewers.is_empty() || self.audience.panel;
        let rules = self.model.read(cx).settings().alert_rules.clone();
        self.work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let sample = async move {
                feed.set_rules(rules);
                let tick = feed.tick(request);
                (feed, tick)
            };
            let (feed, tick) = cx.background_spawn(sample).await;
            let _ = this.update(cx, |this, cx| {
                (this.feed, this.is_busy) = (Some(feed), false);
                match tick {
                    Ok(mut tick) => {
                        if this.wants_reset {
                            // They are from before.
                            tick.insights = None;
                        }
                        // It wasn't read before somebody opened a window.
                        let lacks_power = tick.snapshot.power_status == SourceStatus::NotRead;
                        if lacks_power && (this.audience.visible || this.audience.panel) {
                            this.schedule.hurry();
                        }
                        let is_seen = this.sees(Viewer::Main);
                        for alert in tick.alerts.iter().filter(|a| a.notify) {
                            notices::post(&alert.event, cx);
                        }
                        this.model.update(cx, |model, cx| {
                            model.apply(tick, is_seen);
                            // Redrawing what is hidden costs as much as on
                            // screen. The other windows listen to `Sampled`.
                            if is_seen {
                                cx.notify();
                            }
                        });
                        cx.emit(Sampled);
                    }
                    Err(e) => this.fail(&e, cx),
                }
                this.listen(cx);
                this.go_on(cx);
            });
        });
    }

    fn fail(&self, error: &anyhow::Error, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            model.error = Some(error.to_string());
            cx.notify();
        });
        cx.emit(Sampled);
    }
}
