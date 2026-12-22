//! When to take the next sample: every second while somebody can see a
//! window or a recording runs, every three otherwise. Also what the user
//! asks of the feed, which is away while it takes one.

use std::path::PathBuf;
use std::time::SystemTime;

use gpui_kit::{AppContext, AsyncApp, Context, Entity, Task};
use metron_view::pace::Audience;
use metron_view::{SamplingPace, TickSchedule};

use crate::feed::Feed;
use crate::model::Model;
use crate::sys;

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

pub struct Sampling {
    model: Entity<Model>,
    /// Away while it takes a sample.
    feed: Option<Feed>,
    schedule: TickSchedule,
    audience: Audience,
    shelf: Shelf,
    /// The user wants to start or stop a recording, as soon as the feed is
    /// back.
    wants_recording: bool,
    /// Waits for the next sample. Replaced when that is due at another time.
    nap: Task<()>,
    work: Task<()>,
}

impl Sampling {
    pub fn new(model: Entity<Model>, demo: bool, shelf: Shelf, cx: &mut Context<Self>) -> Self {
        let work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let feed = cx.background_spawn(async move { Feed::new(demo) }).await;
            let _ = this.update(cx, |this, cx| match feed {
                Ok(feed) => {
                    this.feed = Some(feed);
                    this.schedule = TickSchedule::new(cx.background_executor().now());
                    this.go_on(cx);
                }
                Err(e) => this.fail(&e, cx),
            });
        });
        Self {
            model,
            feed: None,
            schedule: TickSchedule::new(cx.background_executor().now()),
            audience: Audience {
                visible: true,
                ..Audience::default()
            },
            shelf,
            wants_recording: false,
            nap: Task::ready(()),
            work,
        }
    }

    /// Whether any part of the window can be seen.
    pub fn seen(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        if is_seen == self.audience.visible {
            return;
        }
        (self.audience.visible, self.audience.hidden) = (is_seen, !is_seen);
        if is_seen {
            self.schedule.hurry();
            self.model.update(cx, |model, cx| {
                model.look_again();
                cx.notify();
            });
        }
        self.wait(cx);
    }

    /// Starts a recording, or stops the one that runs and shows its files.
    pub fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        self.wants_recording = !self.wants_recording;
        self.go_on(cx);
    }

    /// The feed is back: the user's wish comes before the next sample.
    fn go_on(&mut self, cx: &mut Context<Self>) {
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
                this.feed = Some(feed);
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
        let (Some(_), Some(pace)) = (&self.feed, SamplingPace::new(self.audience)) else {
            return;
        };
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
        let request = match pace {
            SamplingPace::Live => self.model.read(cx).request(),
            SamplingPace::Background(_) => Default::default(),
        };
        self.work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let sample = async move {
                let tick = feed.tick(request);
                (feed, tick)
            };
            let (feed, tick) = cx.background_spawn(sample).await;
            let _ = this.update(cx, |this, cx| {
                this.feed = Some(feed);
                match tick {
                    Ok(tick) => {
                        let is_seen = this.audience.visible;
                        this.model.update(cx, |model, cx| {
                            model.apply(tick, is_seen);
                            // Redrawing what is hidden costs as much as on screen.
                            if is_seen {
                                cx.notify();
                            }
                        });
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
    }
}
