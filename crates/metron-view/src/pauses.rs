//! Times without records in the Timeline, in words: when, how long, and why.
//!
//! A sleeping Mac wakes up for some seconds every quarter of an hour, and the
//! recorder writes a few records then. Taken literally, a night would be
//! thirty gaps; here it is one pause that says so.

use metron_model::history::{AwayKind, Gap};

use crate::Clock;
use crate::happened::length;

/// Awake for no longer than this between two sleeps, it wasn't used.
const WAKES_UP_TO_MS: u64 = 5 * 60_000;

/// One pause, as far as it is in view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pause {
    pub from_ms: u64,
    pub to_ms: u64,
    /// `None` when nobody noted why.
    pub why: Option<AwayKind>,
    /// When it really began and ended, maybe outside the view.
    since_ms: u64,
    until_ms: u64,
    /// How often it woke up for a moment.
    wakes: u32,
}

/// `gaps` in the order of time, those that belong together as one.
pub fn pauses(gaps: &[Gap]) -> Vec<Pause> {
    let mut all: Vec<Pause> = Vec::new();
    for gap in gaps {
        let why = gap.away.map(|a| a.kind);
        let (since, until) = gap
            .away
            .map_or((gap.from_ms, gap.to_ms), |a| (a.from_ms, a.to_ms));
        if why == Some(AwayKind::Asleep)
            && let Some(last) = all.last_mut()
            && last.why == why
            && gap.from_ms.saturating_sub(last.to_ms) <= WAKES_UP_TO_MS
        {
            last.to_ms = gap.to_ms;
            last.until_ms = until;
            last.wakes += 1;
            continue;
        }
        all.push(Pause {
            from_ms: gap.from_ms,
            to_ms: gap.to_ms,
            why,
            since_ms: since,
            until_ms: until,
            wakes: 0,
        });
    }
    all
}

/// The pause at this time.
pub fn pause_at(pauses: &[Pause], time_ms: u64) -> Option<&Pause> {
    let is_there = |p: &&Pause| (p.from_ms..=p.to_ms).contains(&time_ms);
    pauses.iter().find(is_there)
}

impl Pause {
    /// For the grey area in the graph.
    pub fn word(&self) -> &'static str {
        word(self.why)
    }

    /// "The Mac was asleep".
    pub fn title(&self) -> &'static str {
        match self.why {
            Some(AwayKind::Asleep) => "The Mac was asleep",
            Some(AwayKind::Off) => "The Mac was off",
            Some(AwayKind::Stopped) => "Metron wasn't recording",
            None => "Nothing was recorded",
        }
    }

    /// "Yesterday 23:10 – Today 07:05".
    pub fn when(&self, clock: &Clock, now_ms: u64) -> String {
        clock.range(self.since_ms, self.until_ms, now_ms)
    }

    /// "7 h 55 min, woke up briefly 29 times".
    pub fn how_long(&self) -> String {
        let length = length(self.until_ms.saturating_sub(self.since_ms));
        match self.wakes {
            0 => length,
            1 => format!("{length}, woke up briefly once"),
            n => format!("{length}, woke up briefly {n} times"),
        }
    }
}

fn word(why: Option<AwayKind>) -> &'static str {
    match why {
        Some(AwayKind::Asleep) => "Asleep",
        Some(AwayKind::Off) => "Off",
        Some(AwayKind::Stopped) => "Not recording",
        None => "No records",
    }
}

/// All of them for screen readers: "asleep twice, off once"; nothing without
/// any.
pub fn summary(pauses: &[Pause]) -> String {
    use AwayKind::{Asleep, Off, Stopped};
    let count = |why| {
        let times = pauses.iter().filter(|p| p.why == why).count();
        let often = match times {
            0 => return None,
            1 => "once".to_owned(),
            2 => "twice".to_owned(),
            n => format!("{n} times"),
        };
        Some(format!("{} {often}", word(why).to_lowercase()))
    };
    let all = [Some(Asleep), Some(Off), Some(Stopped), None];
    let all: Vec<String> = all.into_iter().filter_map(count).collect();
    all.join(", ")
}
