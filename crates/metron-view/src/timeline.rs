//! The stretch of history the Timeline shows, and how it moves.

/// The lengths to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Span {
    Hour,
    Day,
    Week,
}

impl Span {
    pub const ALL: [Self; 3] = [Self::Hour, Self::Day, Self::Week];

    pub fn ms(self) -> u64 {
        match self {
            Self::Hour => 3_600_000,
            Self::Day => 86_400_000,
            Self::Week => 604_800_000,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hour => "1 hour",
            Self::Day => "24 hours",
            Self::Week => "7 days",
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
            None => Span::Week.ms().max(length),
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
        } else {
            60_000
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

fn shifted(time_ms: u64, by_ms: i64) -> u64 {
    time_ms.saturating_add_signed(by_ms)
}
