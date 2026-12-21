//! Mirrors of `metron-model`: events, alerts and insights.

use metron_model as mm;

use crate::Snapshot;

/// One tick: the numbers, and what changed since the last one.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Tick {
    pub snapshot: Snapshot,
    /// Exits, starts and spikes, in that order.
    pub events: Vec<MetronEvent>,
    pub alerts: Vec<AlertFiring>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EventKind {
    Started,
    Exited,
    Spike,
    Alert,
    /// The last three come from the app itself.
    Thermal,
    Frontmost,
    Recording,
    /// The user quit a process from the app.
    Quit,
    /// The user paused or resumed a process from the app, or turned its
    /// Background Mode on or off.
    Action,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MetronEvent {
    /// Wall clock, Unix ms.
    pub time_ms: u64,
    pub kind: EventKind,
    /// The process, when the event is about exactly one.
    pub pid: Option<i32>,
    pub name: String,
    pub detail: String,
}

/// "When processes named `name_match` use at least `threshold_pct` CPU
/// together for `hold_seconds`." `*` in the name matches anything.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertRule {
    pub id: String,
    pub enabled: bool,
    pub name_match: String,
    /// Percent of one core.
    pub threshold_pct: f64,
    pub hold_seconds: f64,
    /// Also post a macOS notification when the alert fires.
    pub notify: bool,
}

/// One alert that fired this tick.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertFiring {
    pub notify: bool,
    pub event: MetronEvent,
}

/// What the processes with one name did since counting began.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct InsightRow {
    pub name: String,
    /// Restricted processes don't report CPU, so they add none.
    pub cpu_seconds: f64,
    /// The highest per-tick CPU % of all of them together.
    pub peak_cpu_pct: f64,
    pub peak_time_ms: Option<u64>,
    pub spikes: u32,
    pub last_spike_ms: Option<u64>,
    pub starts: u32,
    pub exits: u32,
    /// GPU time and network bytes, while Metron read them per process.
    #[uniffi(default = 0.0)]
    pub gpu_seconds: f64,
    #[uniffi(default = 0)]
    pub received_bytes: u64,
    #[uniffi(default = 0)]
    pub sent_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Insights {
    /// When counting began, Unix ms; `None` before the first tick.
    pub since_ms: Option<u64>,
    pub rows: Vec<InsightRow>,
}

// ---- Conversions ----------------------------------------------------------

impl From<mm::EventKind> for EventKind {
    fn from(k: mm::EventKind) -> Self {
        match k {
            mm::EventKind::Started => Self::Started,
            mm::EventKind::Exited => Self::Exited,
            mm::EventKind::Spike => Self::Spike,
            mm::EventKind::Alert => Self::Alert,
            mm::EventKind::Thermal => Self::Thermal,
            mm::EventKind::Frontmost => Self::Frontmost,
            mm::EventKind::Recording => Self::Recording,
            mm::EventKind::Quit => Self::Quit,
            mm::EventKind::Action => Self::Action,
        }
    }
}

impl From<mm::Event> for MetronEvent {
    fn from(e: mm::Event) -> Self {
        Self {
            time_ms: e.time_ms,
            kind: e.kind.into(),
            pid: e.pid,
            name: e.name,
            detail: e.detail,
        }
    }
}

impl From<AlertRule> for mm::AlertRule {
    fn from(r: AlertRule) -> Self {
        Self {
            id: r.id,
            enabled: r.enabled,
            name_match: r.name_match,
            threshold_pct: r.threshold_pct,
            hold_seconds: r.hold_seconds,
            notify: r.notify,
        }
    }
}

impl From<mm::AlertFiring> for AlertFiring {
    fn from(f: mm::AlertFiring) -> Self {
        Self {
            notify: f.notify,
            event: f.event.into(),
        }
    }
}

impl From<&mm::Insights> for Insights {
    fn from(i: &mm::Insights) -> Self {
        Self {
            since_ms: i.since_ms(),
            rows: i
                .rows()
                .into_iter()
                .cloned()
                .map(InsightRow::from)
                .collect(),
        }
    }
}

impl From<mm::InsightRow> for InsightRow {
    fn from(r: mm::InsightRow) -> Self {
        Self {
            name: r.name,
            cpu_seconds: r.cpu_seconds,
            peak_cpu_pct: r.peak_cpu_pct,
            peak_time_ms: r.peak_time_ms,
            spikes: r.spikes,
            last_spike_ms: r.last_spike_ms,
            starts: r.starts,
            exits: r.exits,
            gpu_seconds: r.gpu_seconds,
            received_bytes: r.received_bytes,
            sent_bytes: r.sent_bytes,
        }
    }
}
