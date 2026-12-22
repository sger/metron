//! How often to take a sample, and when the next one is due.

use std::time::{Duration, Instant};

/// Who needs samples.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Audience {
    /// Somebody can see a window.
    pub visible: bool,
    /// A window is open, but covered or minimised.
    pub hidden: bool,
    /// The menu-bar panel is open.
    pub panel: bool,
    /// The menu-bar item is there.
    pub menu_bar: bool,
    /// A CSV recording runs, which has a line per second.
    pub recording: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplingPace {
    /// Every second, with everything the windows show.
    Live,
    /// Without the list and the processes' histories.
    Background(Duration),
}

impl SamplingPace {
    /// `None` when nobody needs any.
    pub fn new(audience: Audience) -> Option<Self> {
        let background = |seconds| Some(Self::Background(Duration::from_secs(seconds)));
        if audience.visible {
            Some(Self::Live)
        } else if audience.recording || audience.panel {
            background(1)
        } else if audience.hidden || audience.menu_bar {
            background(3)
        } else {
            None
        }
    }

    pub fn interval(self) -> Duration {
        match self {
            Self::Live => Duration::from_secs(1),
            Self::Background(interval) => interval,
        }
    }
}

/// Keeps samples on a fixed grid: one that comes late doesn't move the next.
#[derive(Debug, Clone)]
pub struct TickSchedule {
    last: Instant,
    is_hurried: bool,
}

impl TickSchedule {
    /// The least time between two samples, so that the figures mean
    /// something.
    pub const SOON: Duration = Duration::from_millis(500);

    pub fn new(start: Instant) -> Self {
        Self {
            last: start,
            is_hurried: false,
        }
    }

    /// Somebody just started looking: the next sample shouldn't wait.
    pub fn hurry(&mut self) {
        self.is_hurried = true;
    }

    pub fn due(&self, interval: Duration) -> Instant {
        self.last
            + if self.is_hurried {
                interval.min(Self::SOON)
            } else {
                interval
            }
    }

    /// A sample was taken at `now`. After a long pause, such as a night
    /// asleep, the grid starts again from there.
    pub fn ticked(&mut self, now: Instant, interval: Duration) {
        let due = self.due(interval);
        let is_far_off = now.saturating_duration_since(due) >= interval;
        self.last = if self.is_hurried || is_far_off {
            now
        } else {
            due
        };
        self.is_hurried = false;
    }
}
