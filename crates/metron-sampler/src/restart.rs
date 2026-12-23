//! Starts what reads power, and starts it again when it fails.
//!
//! Right after login the Mac can be so busy that a start takes longer than
//! anyone wants to wait for the first sample. Up to 0.3.0 that meant no
//! power, temperatures or memory until the next login.

use std::time::Duration;

use crate::power::PowerSource;
use crate::raw::PowerReading;

/// A source that needs time to start and may end by itself.
pub(crate) trait Worker: Send {
    /// How far its start is, after waiting for it at most this long.
    fn startup(&mut self, wait: Duration) -> Startup;
    /// `Err` when it has ended; it can't be asked again then.
    fn read(&mut self) -> Result<PowerReading, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Startup {
    Ready,
    Pending,
    Failed(String),
}

type Start = Box<dyn FnMut() -> Result<Box<dyn Worker>, String> + Send>;

enum State {
    Starting(Box<dyn Worker>),
    Running {
        worker: Box<dyn Worker>,
        /// Its next reading goes back to its start, not to the last tick.
        is_late: bool,
    },
    Down {
        reason: String,
        again_at_ns: u64,
    },
}

/// Never has two workers at once: one that hangs would hang again.
pub(crate) struct Restarting {
    start: Start,
    state: State,
    /// Since the last reading that worked.
    failures: u32,
    now_ns: fn() -> u64,
}

/// How long to wait before the next start, after so many failures.
fn pause(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 30,
        2 => 60,
        _ => 300,
    })
}

impl Restarting {
    /// Starts it and waits for it at most this long. It goes on starting
    /// after that.
    pub(crate) fn begin(start: Start, wait: Duration, now_ns: fn() -> u64) -> Self {
        let mut this = Self {
            start,
            state: State::Down {
                reason: String::new(),
                again_at_ns: 0,
            },
            failures: 0,
            now_ns,
        };
        this.launch(now_ns());
        this.look(wait, false);
        this
    }

    /// Why there is no reading right now.
    pub(crate) fn problem(&self) -> Option<String> {
        match &self.state {
            State::Starting(_) => Some("it is still starting".into()),
            State::Running { .. } => None,
            State::Down { reason, .. } => Some(reason.clone()),
        }
    }

    fn launch(&mut self, now_ns: u64) {
        match (self.start)() {
            Ok(worker) => self.state = State::Starting(worker),
            Err(reason) => self.fail(reason, now_ns),
        }
    }

    fn fail(&mut self, reason: String, now_ns: u64) {
        self.failures += 1;
        self.state = State::Down {
            reason,
            again_at_ns: now_ns + pause(self.failures).as_nanos() as u64,
        };
    }

    /// Whether a start has come to an end.
    fn look(&mut self, wait: Duration, is_late: bool) {
        let State::Starting(worker) = &mut self.state else {
            return;
        };
        match worker.startup(wait) {
            Startup::Pending => {}
            Startup::Failed(reason) => self.fail(reason, (self.now_ns)()),
            Startup::Ready => {
                let down = State::Down {
                    reason: String::new(),
                    again_at_ns: 0,
                };
                if let State::Starting(worker) = std::mem::replace(&mut self.state, down) {
                    self.state = State::Running { worker, is_late };
                }
            }
        }
    }
}

impl PowerSource for Restarting {
    fn read(&mut self) -> PowerReading {
        let now_ns = (self.now_ns)();
        if let State::Down { again_at_ns, .. } = self.state
            && now_ns >= again_at_ns
        {
            self.launch(now_ns);
        }
        self.look(Duration::ZERO, true);
        if let State::Running { worker, is_late } = &mut self.state {
            match worker.read() {
                Ok(PowerReading::Available(_)) if *is_late => {
                    *is_late = false;
                    self.failures = 0;
                    return PowerReading::NotRead;
                }
                Ok(reading) => {
                    if matches!(reading, PowerReading::Available(_)) {
                        self.failures = 0;
                    }
                    return reading;
                }
                Err(reason) => self.fail(reason, now_ns),
            }
        }
        PowerReading::Unavailable(self.problem().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::raw::RawPowerSample;

    /// What a pretend worker does, one entry per question.
    #[derive(Default)]
    struct Script {
        startups: VecDeque<Startup>,
        reads: VecDeque<Result<(), String>>,
    }

    type Scripts = Arc<Mutex<VecDeque<Script>>>;

    impl Worker for Script {
        fn startup(&mut self, _: Duration) -> Startup {
            self.startups.pop_front().unwrap_or(Startup::Ready)
        }

        fn read(&mut self) -> Result<PowerReading, String> {
            let sample = || PowerReading::Available(sample());
            self.reads.pop_front().unwrap_or(Ok(())).map(|()| sample())
        }
    }

    fn sample() -> RawPowerSample {
        serde_json::from_str(
            r#"{"tiers":[],"cpu_w":1.0,"gpu_w":0.0,"ane_w":0.0,"ram_w":0.0,"chip_w":2.0,
                "system_w":null,"gpu_freq_mhz":0,"gpu_active_ratio":0.0,"cpu_temp_c":40.0,
                "gpu_temp_c":null,"ram_total":1,"ram_used":1,"swap_total":0,"swap_used":0,
                "mem_pressure_pct":null}"#,
        )
        .unwrap()
    }

    fn begin(scripts: Vec<Script>, now_ns: fn() -> u64) -> (Restarting, Scripts) {
        let scripts: Scripts = Arc::new(Mutex::new(scripts.into()));
        let left = scripts.clone();
        let start = move || {
            let script = left.lock().unwrap().pop_front();
            let script = script.expect("one start more than planned");
            Ok(Box::new(script) as Box<dyn Worker>)
        };
        let source = Restarting::begin(Box::new(start), Duration::from_secs(10), now_ns);
        (source, scripts)
    }

    fn read(source: &mut Restarting) -> &'static str {
        match source.read() {
            PowerReading::Available(_) => "figures",
            PowerReading::NotRead => "thrown away",
            PowerReading::Unavailable(reason) => reason.leak(),
        }
    }

    #[test]
    fn a_quick_start_counts_from_the_first_tick() {
        let (mut source, _) = begin(vec![Script::default()], || 0);
        assert_eq!(source.problem(), None);
        assert_eq!(read(&mut source), "figures");
    }

    /// The published 0.3.0 gave up here.
    #[test]
    fn a_late_start_is_picked_up() {
        let late = Script {
            startups: [Startup::Pending, Startup::Pending, Startup::Ready].into(),
            ..Script::default()
        };
        let (mut source, _) = begin(vec![late], || 0);
        assert_eq!(read(&mut source), "it is still starting");
        // That one would go back to the start.
        assert_eq!(read(&mut source), "thrown away");
        assert_eq!(read(&mut source), "figures");
    }

    #[test]
    fn a_failed_start_is_tried_again_less_and_less_often() {
        static NOW: AtomicU64 = AtomicU64::new(0);
        let at = |s: u64| NOW.store(s * 1_000_000_000, Relaxed);
        let failing = |reason: &str| Script {
            startups: [Startup::Failed(reason.into())].into(),
            ..Script::default()
        };
        let scripts = vec![
            failing("one"),
            failing("two"),
            failing("three"),
            failing("four"),
            Script::default(),
        ];
        let (mut source, left) = begin(scripts, || NOW.load(Relaxed));
        // When each start may come, and what is said until the next.
        for (after_s, before, then) in [
            (30, "one", "two"),
            (60, "two", "three"),
            (300, "three", "four"),
            (300, "four", "thrown away"),
        ] {
            let began = NOW.load(Relaxed) / 1_000_000_000;
            at(began + after_s - 1);
            assert_eq!(read(&mut source), before);
            at(began + after_s);
            assert_eq!(read(&mut source), then);
        }
        assert_eq!(read(&mut source), "figures");
        assert!(left.lock().unwrap().is_empty());
    }

    #[test]
    fn one_that_ends_is_started_again() {
        static NOW: AtomicU64 = AtomicU64::new(0);
        let ends = || Script {
            reads: [Ok(()), Ok(()), Err("ended".to_owned())].into(),
            ..Script::default()
        };
        let (mut source, _) = begin(vec![ends(), ends(), ends()], || NOW.load(Relaxed));
        assert_eq!(read(&mut source), "figures");
        assert_eq!(read(&mut source), "figures");
        // It worked in between, so the pause doesn't grow.
        for _ in 0..2 {
            assert_eq!(read(&mut source), "ended");
            assert_eq!(read(&mut source), "ended");
            NOW.fetch_add(30_000_000_000, Relaxed);
            assert_eq!(read(&mut source), "thrown away");
            assert_eq!(read(&mut source), "figures");
        }
    }
}
