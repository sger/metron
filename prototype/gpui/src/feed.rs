//! Reads the Mac away from the main thread, as the app does: everything once
//! a second while the window can be seen, less every three seconds otherwise.

use std::time::{Duration, Instant};

use anyhow::Result;
use metron_model::{Event, Monitor};
use metron_sampler::{Extras, Sampler, Snapshot, ThermalState, thermal_state};

pub struct Tick {
    pub snapshot: Snapshot,
    pub events: Vec<Event>,
    pub thermal: Option<ThermalState>,
}

pub struct Feed {
    source: Source,
    due: Instant,
}

enum Source {
    Live(Box<Sampler>, Box<Monitor>),
    Demo(i64),
}

impl Feed {
    pub fn new(demo: bool) -> Result<Self> {
        let source = if demo {
            Source::Demo(0)
        } else {
            Source::Live(Box::new(Sampler::new()?), Box::default())
        };
        Ok(Self {
            source,
            due: Instant::now(),
        })
    }

    /// How long until the next sample. Samples stay on a fixed grid.
    pub fn pause(&mut self, visible: bool) -> Duration {
        let every = Duration::from_secs(if visible { 1 } else { 3 });
        let now = Instant::now();
        self.due = (self.due + every).max(now);
        self.due - now
    }

    pub fn tick(&mut self, visible: bool) -> Result<Tick> {
        match &mut self.source {
            Source::Demo(tick) => {
                *tick += 1;
                Ok(Tick {
                    snapshot: crate::demo::snapshot(*tick),
                    events: vec![],
                    thermal: Some(ThermalState::Nominal),
                })
            }
            Source::Live(sampler, monitor) => {
                sampler.set_extras(if visible {
                    Extras::ALL
                } else {
                    Extras::default()
                });
                let snapshot = sampler.tick()?;
                // Events, alerts and totals: work the app does too.
                let events = monitor.ingest(&snapshot).events;
                Ok(Tick {
                    snapshot,
                    events,
                    thermal: thermal_state(),
                })
            }
        }
    }
}
