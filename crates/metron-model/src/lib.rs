//! What happened between two snapshots: processes that started, exited or
//! spiked, CPU alerts that fired, and totals per process name.
//!
//! Everything here is plain computation on finished
//! [`Snapshot`](metron_sampler::Snapshot)s, with no clock. Only [`history`]
//! touches files.
//! [`Monitor`] runs all of it in the right order; the app and the background
//! recorder both use it, so they agree on what counts as an event.

#![deny(unsafe_code)]

pub mod alert;
pub mod event;
pub mod history;
pub mod insights;
pub mod report;

use metron_sampler::{ProcessRow, Snapshot};

pub use alert::{AlertEvaluator, AlertFiring, AlertRule};
pub use event::{Event, EventDetector, EventKind};
pub use insights::{InsightRow, Insights};
pub use report::Report;

/// One process: its pid plus start time, so a reused pid is a new process.
/// Restricted rows have no start time and match on the pid alone.
type Key = (i32, Option<u64>);

fn key(row: &ProcessRow) -> Key {
    (row.pid, row.start_time_ms)
}

/// What one tick brought.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tick {
    /// Exits, starts and spikes, in that order.
    pub events: Vec<Event>,
    pub alerts: Vec<AlertFiring>,
}

/// Events, alerts and insights together, fed one snapshot per tick.
#[derive(Debug, Default)]
pub struct Monitor {
    detector: EventDetector,
    rules: Vec<AlertRule>,
    alerts: AlertEvaluator,
    insights: Insights,
}

impl Monitor {
    /// The first snapshot only sets the baseline: nothing "starts" in it.
    pub fn ingest(&mut self, s: &Snapshot) -> Tick {
        let events = self.detector.ingest(s);
        let alerts = self.alerts.evaluate(s, &self.rules);
        self.insights.ingest(s, &events);
        Tick { events, alerts }
    }

    /// Replaces the alert rules from the next tick on. A rule that stays
    /// keeps counting its hold time.
    pub fn set_rules(&mut self, rules: Vec<AlertRule>) {
        self.rules = rules;
    }

    pub fn insights(&self) -> &Insights {
        &self.insights
    }

    /// Hand over the totals so far; see [`Insights::take`].
    pub fn take_insights(&mut self) -> Vec<InsightRow> {
        self.insights.take()
    }

    /// Start the totals again from the next tick.
    pub fn reset_insights(&mut self) {
        self.insights.reset();
    }
}
