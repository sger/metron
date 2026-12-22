//! Reads the Mac away from the main thread, one sample per call.

use std::time::Duration;

use anyhow::Result;
use metron_model::{Event, Monitor};
use metron_sampler::{Extras, Sampler, Snapshot, ThermalState, thermal_state};

use crate::demo;

/// What the window shows that costs extra to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Request {
    pub gpu: bool,
    pub network: bool,
}

#[derive(Debug, Clone)]
pub struct Tick {
    pub snapshot: Snapshot,
    pub events: Vec<Event>,
    pub thermal: Option<ThermalState>,
}

/// The CSV files being written, and how far they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub files: Vec<String>,
    pub rows: usize,
    pub seconds: f64,
    /// Why nothing more is written.
    pub error: Option<String>,
}

pub enum Feed {
    Live(Box<Sampler>, Box<Monitor>),
    /// Made-up data, by the second.
    Demo(i64),
}

impl Feed {
    /// Takes about 120 ms.
    pub fn new(demo: bool) -> Result<Self> {
        Ok(if demo {
            Self::Demo(0)
        } else {
            Self::Live(Box::new(Sampler::new()?), Box::default())
        })
    }

    pub fn tick(&mut self, request: Request) -> Result<Tick> {
        match self {
            Self::Demo(second) => {
                *second += 1;
                Ok(demo::tick(*second))
            }
            Self::Live(sampler, monitor) => {
                let every_tick = |on: bool| on.then_some(Duration::ZERO);
                sampler.set_extras(Extras {
                    process_gpu: every_tick(request.gpu),
                    process_network: every_tick(request.network),
                });
                let snapshot = sampler.tick()?;
                Ok(Tick {
                    events: monitor.ingest(&snapshot).events,
                    snapshot,
                    thermal: thermal_state(),
                })
            }
        }
    }
}
