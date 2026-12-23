//! The app's list of events, the marks they leave on the graphs, and what
//! the menu-bar item says about them.
//!
//! `metron-model` finds process starts, exits, spikes and alerts; the app
//! adds thermal, frontmost-app and recording events.

use std::collections::{HashMap, VecDeque};

use metron_model::event::duration;
use metron_model::{Event, EventKind};
use metron_sampler::record::Summary;

use crate::history::push_bounded;

/// An event with a number of its own, so a list can tell two alike apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub id: u64,
    pub event: Event,
}

#[derive(Debug, Clone, Default)]
pub struct EventLog {
    entries: VecDeque<LogEntry>,
    next_id: u64,
}

impl EventLog {
    pub const CAPACITY: usize = 2000;

    /// Oldest first.
    pub fn entries(&self) -> &VecDeque<LogEntry> {
        &self.entries
    }

    pub fn append(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            let id = self.next_id;
            push_bounded(&mut self.entries, LogEntry { id, event }, Self::CAPACITY);
            self.next_id += 1;
        }
    }
}

/// Whose lines the Timeline draws for an event. An alert's name is its rule's
/// pattern. A summary ("25 processes started") is about nobody.
pub fn process_names(event: &Event) -> Vec<String> {
    let is_about_one = match event.kind {
        EventKind::Spike | EventKind::Alert => true,
        EventKind::Started | EventKind::Exited | EventKind::Quit | EventKind::Action => {
            event.pid.is_some()
        }
        EventKind::Thermal | EventKind::Frontmost | EventKind::Recording => false,
    };
    is_about_one
        .then(|| event.name.clone())
        .into_iter()
        .collect()
}

/// "80 rows over 1 m 20 s · CPU avg 34.0% · chip avg 14.6 W · 1168 J".
pub fn recorded(summary: &Summary, error: Option<&str>) -> String {
    let time = duration((summary.seconds * 1000.) as u64);
    let parts = [
        Some(format!("{} rows over {time}", summary.rows)),
        summary.cpu_avg_pct.map(|c| format!("CPU avg {c:.1}%")),
        summary.chip_avg_w.map(|w| format!("chip avg {w:.1} W")),
        summary.energy_j.map(|j| format!("{j:.0} J")),
        error.map(|e| format!("stopped early: {e}")),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// One recording session; `end_ms` is `None` while it is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordingSpan {
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    Spike,
    Alert,
}

impl MarkerKind {
    /// Only spikes and alerts have a mark.
    pub fn of(kind: EventKind) -> Option<Self> {
        match kind {
            EventKind::Spike => Some(Self::Spike),
            EventKind::Alert => Some(Self::Alert),
            _ => None,
        }
    }
}

/// A thin line at the time of a CPU spike or an alert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphMarker {
    pub time_ms: u64,
    pub kind: MarkerKind,
    /// The process names: "cargo", "cargo, rustc", "cargo, rustc +3".
    pub label: String,
    /// Every name in it: processes for spikes, the rule's pattern for
    /// alerts.
    pub names: Vec<String>,
    /// One line per event, for the tooltip.
    pub detail: String,
}

/// What a graph draws over its lines: spikes and alerts as marks, and
/// recordings as shaded spans.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphMarkers {
    /// Oldest first. Events of one kind in the same second share a marker.
    pub markers: Vec<GraphMarker>,
    /// Recordings clipped to the window; an open one runs to its end.
    pub spans: Vec<(u64, u64)>,
}

impl GraphMarkers {
    /// More names than this in one marker become "+N".
    const NAMES_SHOWN: usize = 2;

    /// `events` come oldest first, as the event log keeps them; only the
    /// tail inside the window is read. Events of one kind share a marker
    /// when they fall into the same `group_ms`: a second for the live graph,
    /// more when a point of the graph covers more.
    pub fn new<'a>(
        (from_ms, to_ms): (u64, u64),
        events: impl DoubleEndedIterator<Item = &'a Event>,
        recordings: &[RecordingSpan],
        group_ms: u64,
    ) -> Self {
        // Newest first, both the groups and the events in them.
        let mut groups: Vec<(MarkerKind, Vec<&Event>)> = Vec::new();
        let mut slots: HashMap<(MarkerKind, u64), usize> = HashMap::new();
        for event in events.rev().take_while(|e| e.time_ms >= from_ms) {
            let Some(kind) = MarkerKind::of(event.kind).filter(|_| event.time_ms <= to_ms) else {
                continue;
            };
            let slot = (kind, event.time_ms / group_ms.max(1));
            let group = *slots.entry(slot).or_insert_with(|| {
                groups.push((kind, Vec::new()));
                groups.len() - 1
            });
            groups[group].1.push(event);
        }
        let marker = |(kind, mut events): (MarkerKind, Vec<&Event>)| {
            let time_ms = events[0].time_ms; // its newest event's
            events.reverse();
            let mut names: Vec<String> = Vec::new();
            for e in &events {
                if !names.contains(&e.name) {
                    names.push(e.name.clone());
                }
            }
            let mut label = names[..names.len().min(Self::NAMES_SHOWN)].join(", ");
            if names.len() > Self::NAMES_SHOWN {
                label += &format!(" +{}", names.len() - Self::NAMES_SHOWN);
            }
            let lines = events.iter().map(|e| format!("{}: {}", e.name, e.detail));
            GraphMarker {
                time_ms,
                kind,
                label,
                names,
                detail: lines.collect::<Vec<_>>().join("\n"),
            }
        };
        let spans = recordings.iter().filter_map(|r| {
            let start = r.start_ms.max(from_ms);
            let end = r.end_ms.unwrap_or(to_ms).min(to_ms);
            (start < end).then_some((start, end))
        });
        Self {
            markers: groups.into_iter().rev().map(marker).collect(),
            spans: spans.collect(),
        }
    }
}

/// What the menu-bar item says about spikes and alerts: a colour for a
/// while, and the last few in its panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuBarActivity {
    recent: Vec<Event>,
    last_spike_ms: Option<u64>,
    last_alert_ms: Option<u64>,
}

impl MenuBarActivity {
    pub const ATTENTION_MS: u64 = 300_000;
    pub const LISTED: usize = 5;

    /// The last spikes and alerts, newest first.
    pub fn recent(&self) -> &[Event] {
        &self.recent
    }

    /// Returns whether there was a spike or an alert among them.
    pub fn note(&mut self, events: &[Event]) -> bool {
        let mut noted = false;
        for event in events {
            match MarkerKind::of(event.kind) {
                Some(MarkerKind::Spike) => self.last_spike_ms = Some(event.time_ms),
                Some(MarkerKind::Alert) => self.last_alert_ms = Some(event.time_ms),
                None => continue,
            }
            self.recent.insert(0, event.clone());
            self.recent.truncate(Self::LISTED);
            noted = true;
        }
        noted
    }

    /// What the item's colour is for. An alert outranks a spike.
    pub fn attention(&self, now_ms: u64) -> Option<MarkerKind> {
        let is_fresh =
            |time: Option<u64>| time.is_some_and(|t| now_ms.saturating_sub(t) < Self::ATTENTION_MS);
        if is_fresh(self.last_alert_ms) {
            Some(MarkerKind::Alert)
        } else if is_fresh(self.last_spike_ms) {
            Some(MarkerKind::Spike)
        } else {
            None
        }
    }

    /// The user looked: the colour goes, the list stays.
    pub fn mark_seen(&mut self) {
        self.last_spike_ms = None;
        self.last_alert_ms = None;
    }
}
