//! When to take the next sample: every second while somebody can see a
//! window, every three while nobody can.

use std::time::Instant;

use gpui_kit::{AppContext, AsyncApp, Context, Entity, Task};
use metron_view::pace::Audience;
use metron_view::{SamplingPace, TickSchedule};

use crate::feed::Feed;
use crate::model::Model;

pub struct Sampling {
    model: Entity<Model>,
    /// Away while it takes a sample.
    feed: Option<Feed>,
    schedule: TickSchedule,
    audience: Audience,
    /// Waits for the next sample. Replaced when that is due at another time.
    nap: Task<()>,
    work: Task<()>,
}

impl Sampling {
    pub fn new(model: Entity<Model>, demo: bool, cx: &mut Context<Self>) -> Self {
        let work = cx.spawn(async move |this, cx: &mut AsyncApp| {
            let feed = cx.background_spawn(async move { Feed::new(demo) }).await;
            let _ = this.update(cx, |this, cx| match feed {
                Ok(feed) => {
                    this.feed = Some(feed);
                    this.schedule = TickSchedule::new(Instant::now());
                    this.wait(cx);
                }
                Err(e) => this.fail(&e, cx),
            });
        });
        Self {
            model,
            feed: None,
            schedule: TickSchedule::new(Instant::now()),
            audience: Audience {
                visible: true,
                ..Audience::default()
            },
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

    fn wait(&mut self, cx: &mut Context<Self>) {
        // While a sample is taken, `sample` goes on from there.
        let (Some(_), Some(pace)) = (&self.feed, SamplingPace::new(self.audience)) else {
            return;
        };
        let due = self.schedule.due(pace.interval());
        let pause = due.saturating_duration_since(Instant::now());
        self.nap = cx.spawn(async move |this, cx: &mut AsyncApp| {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| this.sample(pace, cx));
        });
    }

    fn sample(&mut self, pace: SamplingPace, cx: &mut Context<Self>) {
        let Some(mut feed) = self.feed.take() else {
            return;
        };
        self.schedule.ticked(Instant::now(), pace.interval());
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
                this.wait(cx);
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
