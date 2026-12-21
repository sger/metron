//! GPU time and network traffic per process.
//!
//! macOS counts both per *client*: a process has one per GPU connection and
//! one per network connection, and its counter goes away with it. So the
//! change is taken per client and added up per process afterwards. The other
//! way round, a process whose old client closes seems to go backwards and
//! one whose client is first seen late seems to jump.
//!
//! Reading them costs extra, so a [`Meter`] reads only as often as it is
//! asked to. Both sources are undocumented; when one fails, its figures say
//! so and everything else stays as it is.

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::raw::RawClient;
use crate::snapshot::{Snapshot, SourceStatus};

/// How often to read what is off by default. `None` is never, zero is every
/// tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extras {
    pub process_gpu: Option<Duration>,
    pub process_network: Option<Duration>,
}

impl Extras {
    /// Everything on every tick.
    pub const ALL: Self = Self::every(Duration::ZERO);

    pub const fn every(interval: Duration) -> Self {
        Self {
            process_gpu: Some(interval),
            process_network: Some(interval),
        }
    }
}

/// Anything that can list every client with its counters so far.
pub trait UsageSource: Send {
    fn read(&mut self) -> Result<Vec<RawClient>, String>;
}

/// A reading of a source that isn't read on every tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageReading {
    #[serde(flatten)]
    pub status: SourceStatus,
    /// The time the figures cover, which can be longer than the snapshot's.
    /// `None` for the first reading: there is nothing to compare it with.
    pub interval_ms: Option<f64>,
}

/// One reading with its figures per process, per second.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub reading: UsageReading,
    pub per_s: HashMap<i32, [f64; 2]>,
}

/// Turns counters per client into rates per process.
#[derive(Debug, Default)]
pub struct UsageTracker {
    last: Option<Last>,
}

#[derive(Debug)]
struct Last {
    taken_ns: u64,
    used: HashMap<u64, [u64; 2]>,
}

impl UsageTracker {
    pub fn rates(&mut self, taken_ns: u64, clients: Result<Vec<RawClient>, String>) -> Usage {
        let clients = match clients {
            Ok(clients) => clients,
            Err(reason) => {
                self.last = None;
                return Usage {
                    reading: UsageReading {
                        status: SourceStatus::Unavailable { reason },
                        interval_ms: None,
                    },
                    per_s: HashMap::new(),
                };
            }
        };
        let last = self.last.take();
        let mut per_s: HashMap<i32, [f64; 2]> = HashMap::new();
        let interval_ns = last
            .as_ref()
            .map(|l| taken_ns.saturating_sub(l.taken_ns))
            .filter(|&ns| ns > 0);
        if let (Some(last), Some(interval_ns)) = (&last, interval_ns) {
            for c in &clients {
                let before = match last.used.get(&c.id) {
                    Some(&used) => used,
                    // Missed last time: what it used before then is unknown.
                    None if c.opened_ns.is_some_and(|t| t < last.taken_ns) => continue,
                    None => [0, 0],
                };
                let sum = per_s.entry(c.pid).or_default();
                for ((sum, now), before) in sum.iter_mut().zip(c.used).zip(before) {
                    *sum += now.saturating_sub(before) as f64 * 1e9 / interval_ns as f64;
                }
            }
        }
        self.last = Some(Last {
            taken_ns,
            used: clients.into_iter().map(|c| (c.id, c.used)).collect(),
        });
        Usage {
            reading: UsageReading {
                status: SourceStatus::Available,
                interval_ms: interval_ns.map(|ns| ns as f64 / 1e6),
            },
            per_s,
        }
    }
}

impl Usage {
    /// Sets `gpu_pct`. Every process's clients can be seen, so one without
    /// any used no GPU.
    pub fn apply_gpu(self, s: &mut Snapshot) {
        if self.reading.interval_ms.is_some() {
            for p in &mut s.processes {
                let used = self.per_s.get(&p.pid);
                p.gpu_pct = Some(used.map_or(0.0, |u| u[0] / 1e7));
            }
        }
        s.process_gpu = Some(self.reading);
    }

    /// Sets the bytes per second. Other users' connections are hidden, so
    /// their processes have no figure rather than 0.
    pub fn apply_network(self, s: &mut Snapshot) {
        if self.reading.interval_ms.is_some() {
            for p in &mut s.processes {
                let used = match self.per_s.get(&p.pid) {
                    Some(&used) => Some(used),
                    None => (!p.restricted).then_some([0.0, 0.0]),
                };
                p.net_in_per_s = used.map(|u| u[0]);
                p.net_out_per_s = used.map(|u| u[1]);
            }
        }
        s.process_network = Some(self.reading);
    }
}

/// Reads one source as often as it is asked to.
#[derive(Default)]
pub struct Meter {
    on: Option<On>,
}

struct On {
    source: Box<dyn UsageSource>,
    every: Duration,
    read_ns: u64,
    tracker: UsageTracker,
}

impl Meter {
    /// Turns it on, off or to another pace. `start` is only called to turn
    /// it on. The first reading is taken now, so the next one has figures.
    pub fn set(
        &mut self,
        every: Option<Duration>,
        now_ns: u64,
        start: impl FnOnce() -> Box<dyn UsageSource>,
    ) {
        let Some(every) = every else {
            self.on = None;
            return;
        };
        if let Some(on) = &mut self.on {
            on.every = every;
            return;
        }
        let mut source = start();
        let mut tracker = UsageTracker::default();
        tracker.rates(now_ns, source.read());
        self.on = Some(On {
            source,
            every,
            read_ns: now_ns,
            tracker,
        });
    }

    /// A reading when one is due. `now_ns` is a monotonic clock.
    pub fn tick(&mut self, now_ns: u64) -> Option<Usage> {
        let on = self.on.as_mut()?;
        let since = now_ns.saturating_sub(on.read_ns);
        // Ticks are never exactly on time: a tenth early is close enough.
        if u128::from(since) < on.every.as_nanos() * 9 / 10 {
            return None;
        }
        on.read_ns = now_ns;
        Some(on.tracker.rates(now_ns, on.source.read()))
    }
}
