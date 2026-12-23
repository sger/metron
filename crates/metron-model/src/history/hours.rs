//! A finished day by the hour. A month of minutes is 200 MB; its hours are a
//! few, and a graph of a month can't show more anyway.
//!
//! They are made from the minutes and can always be made again.

use serde::{Deserialize, Serialize};

use super::record::{MinuteBuilder, MinuteProcess, Names, StoredEvent, is_default};
use super::stretches::{Finder, Stretch};
use super::{HOUR_MS, MINUTE_MS, Minute};
use crate::EventKind;

/// Minutes from the start of the hour, from and to.
type Part = (u8, u8);

/// One hour, as long as any of it was recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    /// Start of the hour, Unix ms.
    #[serde(rename = "t")]
    pub time_ms: u64,
    /// The parts that were recorded.
    #[serde(rename = "rec")]
    pub(super) recorded: Vec<Part>,
    /// All of its minutes as if they were one. Its events are alerts and
    /// thermal changes; spikes are only counted.
    pub sum: Minute,
    /// How much of it comes from rebuilt minutes, which only know the busiest
    /// processes.
    #[serde(rename = "rebuilt", default, skip_serializing_if = "is_default")]
    pub(super) rebuilt_ms: u64,
    /// What began in this hour.
    #[serde(rename = "found", default, skip_serializing_if = "Vec::is_empty")]
    pub(super) stretches: Vec<Stretch>,
}

impl Hour {
    /// When it was recorded, Unix ms, from and to.
    pub(super) fn recorded_ms(&self) -> impl Iterator<Item = (u64, u64)> {
        let at = |minute: u8| self.time_ms + u64::from(minute) * MINUTE_MS;
        self.recorded.iter().map(move |&(a, b)| (at(a), at(b)))
    }
}

struct Open {
    time_ms: u64,
    recorded: Vec<Part>,
    figures: MinuteBuilder,
    names: Names,
    events: Vec<StoredEvent>,
    rebuilt_ms: u64,
}

/// Turns minutes, in the order of time, into hours.
pub(super) struct Hours {
    open: Option<Open>,
    done: Vec<Hour>,
    finder: Finder,
}

impl Hours {
    pub(super) fn new(cores: Option<u32>) -> Self {
        Self {
            open: None,
            done: Vec::new(),
            finder: Finder::new(cores),
        }
    }

    pub(super) fn add(&mut self, m: &Minute) {
        self.finder.add(m);
        let start = m.time_ms - m.time_ms % HOUR_MS;
        if self.open.as_ref().is_none_or(|o| o.time_ms != start) {
            self.close();
            self.open = Some(Open {
                time_ms: start,
                recorded: Vec::new(),
                figures: MinuteBuilder::new(start),
                names: Names::default(),
                events: Vec::new(),
                rebuilt_ms: 0,
            });
        }
        let open = self.open.as_mut().expect("opened above");
        let minute = ((m.time_ms - start) / MINUTE_MS) as u8;
        match open.recorded.last_mut() {
            Some((_, end)) if *end == minute => *end += 1,
            _ => open.recorded.push((minute, minute + 1)),
        }
        open.figures.add_minute(m);
        open.names
            .add(m, m.processes.iter().map(MinuteProcess::part));
        if m.rebuilt {
            open.rebuilt_ms += m.covered_ms;
        }
        let kept = m.events.iter().filter(|e| e.kind != EventKind::Spike);
        open.events.extend(kept.map(|e| StoredEvent {
            time_ms: Some(e.time_ms.unwrap_or(m.time_ms)),
            ..e.clone()
        }));
    }

    fn close(&mut self) {
        let Some(open) = self.open.take() else { return };
        let mut sum = open.figures.finish(open.names.finish());
        sum.events = open.events;
        sum.rebuilt = is_partial(open.rebuilt_ms, sum.covered_ms);
        self.done.push(Hour {
            time_ms: open.time_ms,
            recorded: open.recorded,
            sum,
            rebuilt_ms: open.rebuilt_ms,
            stretches: Vec::new(),
        });
    }

    pub(super) fn finish(mut self) -> Vec<Hour> {
        self.close();
        for s in self.finder.finish() {
            let hour = s.from_ms - s.from_ms % HOUR_MS;
            if let Some(h) = self.done.iter_mut().find(|h| h.time_ms == hour) {
                h.stretches.push(s);
            }
        }
        self.done
    }
}

/// Whether so much came from rebuilt minutes, which only know the busiest
/// processes, that totals should say so: more than 5 %.
pub(super) fn is_partial(rebuilt_ms: u64, covered_ms: u64) -> bool {
    rebuilt_ms * 20 > covered_ms
}
