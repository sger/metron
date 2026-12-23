//! The stretch of history the Timeline shows, and how it moves.

/// The lengths to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Span {
    Hour,
    Day,
    Week,
    Month,
}

impl Span {
    pub const ALL: [Self; 4] = [Self::Hour, Self::Day, Self::Week, Self::Month];

    pub fn ms(self) -> u64 {
        match self {
            Self::Hour => 3_600_000,
            Self::Day => 86_400_000,
            Self::Week => 604_800_000,
            Self::Month => 2_592_000_000,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hour => "1 hour",
            Self::Day => "24 hours",
            Self::Week => "7 days",
            Self::Month => "30 days",
        }
    }
}

/// What of the range the user drags in the overview strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grip {
    Window,
    Start,
    End,
}

/// How far a range can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// When the history or the recording begins.
    pub earliest_ms: u64,
    /// Now, or a recording's end.
    pub limit_ms: u64,
    /// The limit is now, so a range that reaches it moves along.
    pub is_now: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineRange {
    from: u64,
    to: u64,
    follows: bool,
}

const MINUTE_MS: u64 = 60_000;

impl TimelineRange {
    /// Shorter than this there is nothing to see: 30 samples.
    pub const SHORTEST_MS: u64 = 60_000;

    pub fn ending_at(span: Span, now_ms: u64) -> Self {
        Self::make(now_ms.saturating_sub(span.ms()), now_ms, true)
    }

    /// Part of the history, or a whole recording.
    pub fn new(from_ms: u64, to_ms: u64) -> Self {
        Self::make(from_ms, to_ms, false)
    }

    fn make(from: u64, to: u64, follows: bool) -> Self {
        Self {
            from,
            to: to.max(from + Self::SHORTEST_MS),
            follows,
        }
    }

    pub fn from_ms(&self) -> u64 {
        self.from
    }

    pub fn to_ms(&self) -> u64 {
        self.to
    }

    /// Ends now, and moves along with it.
    pub fn follows(&self) -> bool {
        self.follows
    }

    pub fn length_ms(&self) -> u64 {
        self.to - self.from
    }

    /// The span with exactly this length, if there is one.
    pub fn span(&self) -> Option<Span> {
        Span::ALL.into_iter().find(|s| s.ms() == self.length_ms())
    }

    /// The same length, ending now.
    pub fn ending_now(&self, now_ms: u64) -> Self {
        Self::make(now_ms.saturating_sub(self.length_ms()), now_ms, true)
    }

    /// Its own length earlier or later. It never goes past `limit_ms` (now,
    /// or a recording's end); reaching now, it follows it.
    pub fn moved(&self, steps: i32, limit_ms: u64, limit_is_now: bool) -> Self {
        let length = self.length_ms();
        let to = shifted(self.to, length as i64 * i64::from(steps));
        if to < limit_ms {
            Self::make(to.saturating_sub(length), to, false)
        } else {
            Self::make(limit_ms.saturating_sub(length), limit_ms, limit_is_now)
        }
    }

    /// Shows `factor` times as much time, with the moment at `share` (0 is
    /// the left edge, 1 the right one) staying where it is. The history has
    /// no `earliest_ms`, only a longest span; a recording never shows more
    /// than itself.
    pub fn zoomed(&self, factor: f64, share: f64, limit_ms: u64, earliest_ms: Option<u64>) -> Self {
        let length = self.length_ms();
        let longest = match earliest_ms {
            Some(earliest) => limit_ms.saturating_sub(earliest),
            None => Span::Month.ms().max(length),
        };
        let new = ((length as f64 * factor).round() as u64)
            .clamp(Self::SHORTEST_MS, longest.max(Self::SHORTEST_MS));
        if new == length {
            return *self;
        }
        let by = (length as f64 - new as f64) * share.clamp(0.0, 1.0);
        let from = shifted(self.from, by.round() as i64).max(earliest_ms.unwrap_or(0));
        if from + new < limit_ms {
            Self::make(from, from + new, false)
        } else {
            let from = limit_ms.saturating_sub(new);
            Self::make(from, limit_ms, earliest_ms.is_none())
        }
    }

    /// The range after its window or one edge was dragged by `by_ms`. It
    /// stays within the bounds.
    pub fn dragged(&self, grip: Grip, by_ms: i64, bounds: Bounds) -> Self {
        let (mut from, mut to) = (self.from, self.to);
        let limit = bounds.limit_ms;
        match grip {
            Grip::Window => {
                let length = self.length_ms();
                to = shifted(to, by_ms)
                    .max(bounds.earliest_ms + length)
                    .min(limit);
                from = to.saturating_sub(length);
            }
            Grip::Start => {
                from = shifted(from, by_ms)
                    .max(bounds.earliest_ms.min(from))
                    .min(to - Self::SHORTEST_MS);
            }
            Grip::End => {
                let least = from + Self::SHORTEST_MS;
                to = shifted(to, by_ms).max(least).min(limit.max(least));
            }
        }
        // Now has moved on since a range that follows it was read, so its
        // end counts as now until it is dragged back.
        let stays = self.follows && (grip == Grip::Start || by_ms >= 0);
        Self::make(from, to, bounds.is_now && (stays || to >= limit))
    }

    /// The same length with `time_ms` in its middle.
    pub fn centered(&self, time_ms: u64, bounds: Bounds) -> Self {
        let middle = self.from + self.length_ms() / 2;
        self.dragged(Grip::Window, time_ms as i64 - middle as i64, bounds)
    }

    /// How often a range that follows now is worth reading again: a point of
    /// its graph is this wide, but the recorder writes no faster than this.
    pub fn refresh_ms(&self) -> u64 {
        if self.length_ms() <= 3 * Span::Hour.ms() {
            5_000
        } else if !is_by_the_hour(self.length_ms()) {
            60_000
        } else {
            300_000
        }
    }

    /// Two ends of a drag as whole minutes inside the range, because the
    /// per-process totals are kept by the minute.
    pub fn selection(&self, a_ms: u64, b_ms: u64) -> (u64, u64) {
        let low = a_ms.min(b_ms).max(self.from);
        let high = a_ms.max(b_ms).min(self.to);
        let start = low / MINUTE_MS * MINUTE_MS;
        let end = high.div_ceil(MINUTE_MS) * MINUTE_MS;
        (start, end.max(start + MINUTE_MS))
    }
}

/// Whether so much time is read from the summaries of whole hours.
pub fn is_by_the_hour(length_ms: u64) -> bool {
    length_ms > 8 * Span::Day.ms()
}

/// How many times as much time a pinch shows. Spread fingers (above 0) show
/// less of it.
pub fn pinch_factor(delta: f64) -> f64 {
    (-delta).exp()
}

/// The same for scrolling with the Command key, upwards above 0. A wheel
/// counts notches, a trackpad points.
pub fn scroll_factor(delta: f64, is_precise: bool) -> f64 {
    (-delta * if is_precise { 0.006 } else { 0.12 }).exp()
}

/// The figure at the top of the power graph: 5, 10, 20, 50 …, so that the
/// scale doesn't jump about while the graph follows now.
pub fn watts_top(peak: f64) -> f64 {
    let round = [5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
    round
        .into_iter()
        .find(|top| *top >= peak)
        .unwrap_or(peak.ceil())
}

/// The CPU % that fills the strip's height. Most of the time a computer is
/// nearly idle, which would be flat on a scale up to 100 %.
pub fn strip_top(peak: f64) -> f64 {
    peak.clamp(25.0, 100.0)
}

/// Times and places in the strip below the graphs, which shows everything
/// that was recorded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripPlace {
    pub from_ms: u64,
    pub to_ms: u64,
    /// In points.
    pub width: f64,
}

impl StripPlace {
    /// An hour of a month would be too thin to see and to hold.
    pub const NARROWEST: f64 = 10.0;
    /// How far beside an edge the pointer still holds it.
    const REACH: f64 = 7.0;

    fn length_ms(&self) -> f64 {
        self.to_ms.saturating_sub(self.from_ms).max(1) as f64
    }

    pub fn x(&self, time_ms: u64) -> f64 {
        let time = time_ms.clamp(self.from_ms, self.to_ms.max(self.from_ms));
        self.width * (time - self.from_ms) as f64 / self.length_ms()
    }

    pub fn time_ms(&self, x: f64) -> u64 {
        shifted(self.from_ms, self.ms(x))
    }

    /// How much time so many points are.
    pub fn ms(&self, points: f64) -> i64 {
        if self.width > 0.0 {
            (self.length_ms() * points / self.width).round() as i64
        } else {
            0
        }
    }

    /// Where the window over `range` begins and ends.
    pub fn window(&self, range: &TimelineRange) -> (f64, f64) {
        let (low, high) = (self.x(range.from_ms()), self.x(range.to_ms()));
        if high - low >= Self::NARROWEST {
            return (low, high);
        }
        let most = (self.width - Self::NARROWEST).max(0.0);
        let start = ((low + high - Self::NARROWEST) / 2.0).clamp(0.0, most);
        (start, start + Self::NARROWEST)
    }

    /// What a press at `x` holds; `None` beside the window. The edges are
    /// held mostly from outside, so a narrow window can still be moved.
    pub fn grip(&self, x: f64, range: &TimelineRange) -> Option<Grip> {
        let (low, high) = self.window(range);
        let inside = Self::REACH.min((high - low) / 4.0);
        if (low - Self::REACH..low + inside).contains(&x) {
            Some(Grip::Start)
        } else if (high - inside..high + Self::REACH).contains(&x) {
            Some(Grip::End)
        } else {
            (low..=high).contains(&x).then_some(Grip::Window)
        }
    }
}

fn shifted(time_ms: u64, by_ms: i64) -> u64 {
    time_ms.saturating_add_signed(by_ms)
}
