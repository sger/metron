//! Totals per process name, in the Insights window and the Timeline: which
//! columns there are, what their cells say, search and order.

use std::cmp::Ordering;

use metron_model::InsightRow;

use crate::clock::Clock;
use crate::{format, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TotalsColumn {
    Name,
    CpuTime,
    PeakCpu,
    GpuTime,
    Network,
    Spikes,
    LastSpike,
    Starts,
    Exits,
}

/// Less GPU time than this rounds to nothing.
const LEAST_GPU_S: f64 = 0.005;

fn network(row: &InsightRow) -> u64 {
    row.received_bytes + row.sent_bytes
}

fn time(seconds: f64) -> String {
    format::cpu_time((seconds * 1e9) as u64)
}

impl TotalsColumn {
    /// From left to right.
    pub const ALL: [Self; 9] = [
        Self::Name,
        Self::CpuTime,
        Self::PeakCpu,
        Self::GpuTime,
        Self::Network,
        Self::Spikes,
        Self::LastSpike,
        Self::Starts,
        Self::Exits,
    ];

    /// The live totals: GPU and network are only read while something shows
    /// them, so they would miss most of it.
    pub fn live() -> Vec<Self> {
        let is_partial = |c: &Self| matches!(c, Self::GpuTime | Self::Network);
        Self::ALL.into_iter().filter(|c| !is_partial(c)).collect()
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::CpuTime => "CPU time",
            Self::PeakCpu => "Peak CPU %",
            Self::GpuTime => "GPU time",
            Self::Network => "Network",
            Self::Spikes => "Spikes",
            Self::LastSpike => "Last spike",
            Self::Starts => "Starts",
            Self::Exits => "Exits",
        }
    }

    /// Whether its cells stand on the right.
    pub fn is_numeric(self) -> bool {
        !matches!(self, Self::Name | Self::LastSpike)
    }

    /// What the cell says. Nothing instead of a zero, so that the few that
    /// did something stand out.
    pub fn cell(self, row: &InsightRow, clock: &Clock) -> String {
        let count = |n: u32| match n {
            0 => String::new(),
            _ => n.to_string(),
        };
        match self {
            Self::Name => row.name.clone(),
            Self::CpuTime => time(row.cpu_seconds),
            Self::PeakCpu => format::percent(row.peak_cpu_pct),
            Self::GpuTime if row.gpu_seconds < LEAST_GPU_S => String::new(),
            Self::GpuTime => time(row.gpu_seconds),
            Self::Network if network(row) == 0 => String::new(),
            Self::Network => format::bytes(network(row)),
            Self::Spikes => count(row.spikes),
            Self::LastSpike => {
                let time = row.last_spike_ms.map(|ms| clock.time_with_seconds(ms));
                time.unwrap_or_default()
            }
            Self::Starts => count(row.starts),
            Self::Exits => count(row.exits),
        }
    }

    /// What there is to add when the pointer rests on the cell.
    pub fn tooltip(self, row: &InsightRow, clock: &Clock) -> Option<String> {
        match self {
            Self::Name => Some(row.name.clone()),
            Self::PeakCpu => {
                let time = clock.time_with_seconds(row.peak_time_ms?);
                Some(format!("at {time}"))
            }
            Self::Network if network(row) > 0 => {
                let (received, sent) = (row.received_bytes, row.sent_bytes);
                let (received, sent) = (format::bytes(received), format::bytes(sent));
                Some(format!("Received {received}, sent {sent}"))
            }
            _ => None,
        }
    }

    /// The least first.
    fn compare(self, a: &InsightRow, b: &InsightRow) -> Ordering {
        match self {
            Self::Name => text::natural_cmp(&a.name, &b.name),
            Self::CpuTime => a.cpu_seconds.total_cmp(&b.cpu_seconds),
            Self::PeakCpu => a.peak_cpu_pct.total_cmp(&b.peak_cpu_pct),
            Self::GpuTime => a.gpu_seconds.total_cmp(&b.gpu_seconds),
            Self::Network => network(a).cmp(&network(b)),
            Self::Spikes => a.spikes.cmp(&b.spikes),
            // One that never spiked counts as the oldest.
            Self::LastSpike => a.last_spike_ms.cmp(&b.last_spike_ms),
            Self::Starts => a.starts.cmp(&b.starts),
            Self::Exits => a.exits.cmp(&b.exits),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TotalsOrder {
    pub column: TotalsColumn,
    pub ascending: bool,
}

impl Default for TotalsOrder {
    fn default() -> Self {
        Self {
            column: TotalsColumn::CpuTime,
            ascending: false,
        }
    }
}

impl TotalsOrder {
    /// After a click on a column's title: names from A, figures from the
    /// highest, and the other way around with the next click.
    pub fn clicked(self, column: TotalsColumn) -> Self {
        let ascending = if column == self.column {
            !self.ascending
        } else {
            column == TotalsColumn::Name
        };
        Self { column, ascending }
    }
}

/// The places of those rows whose name has `search` in it, in this order.
/// The same figures go by name.
pub fn arrange(rows: &[InsightRow], search: &str, order: TotalsOrder) -> Vec<usize> {
    let word = text::lowercase(search.trim());
    let mut found: Vec<usize> = (0..rows.len())
        .filter(|&ix| text::contains(&rows[ix].name, &word))
        .collect();
    found.sort_by(|&a, &b| {
        let (a, b) = (&rows[a], &rows[b]);
        let by_figure = order.column.compare(a, b);
        let by_figure = if order.ascending {
            by_figure
        } else {
            by_figure.reverse()
        };
        // Names that only differ in case still keep their places.
        let by_name = || text::natural_cmp(&a.name, &b.name).then_with(|| a.name.cmp(&b.name));
        by_figure.then_with(by_name)
    });
    found
}
