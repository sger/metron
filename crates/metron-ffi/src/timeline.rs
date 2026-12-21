//! The recorded history: what the Timeline window shows.

use std::path::Path;
use std::sync::Arc;

use metron_model::history as mh;

use crate::{InsightRow, MetronError, MetronEvent, QosClass};

/// How many processes a moment lists. Only a CSV recording knows more.
const PROCESSES: usize = mh::TOP_PROCESSES;

/// Reads the background recorder's history, or one CSV recording. It is
/// independent of the [`Sampler`](crate::Sampler), so a slow question never
/// holds up the live view.
#[derive(uniffi::Object)]
pub struct Timeline {
    inner: mh::Timeline,
}

#[uniffi::export]
impl Timeline {
    /// The history in `folder`, which may be empty or missing.
    #[uniffi::constructor]
    pub fn history(folder: String) -> Arc<Self> {
        Arc::new(Self {
            inner: mh::Timeline::open(Path::new(&folder)),
        })
    }

    /// A CSV file from the Record button or `metron record`.
    #[uniffi::constructor]
    pub fn recording(path: String) -> Result<Arc<Self>, MetronError> {
        let inner = mh::Timeline::open_recording(Path::new(&path)).map_err(failed)?;
        Ok(Arc::new(Self { inner }))
    }

    /// The first and last record's time; `None` when nothing is recorded.
    pub fn extent(&self) -> Result<Option<TimeSpan>, MetronError> {
        let extent = self.inner.extent().map_err(failed)?;
        Ok(extent.map(TimeSpan::from))
    }

    /// The graph between two times, in about `points` points.
    pub fn view(&self, from_ms: u64, to_ms: u64, points: u32) -> Result<HistoryView, MetronError> {
        let view = self.inner.view(from_ms, to_ms, points).map_err(failed)?;
        Ok(view.into())
    }

    /// A line per name, in the same points as `view`.
    pub fn process_lines(
        &self,
        names: Vec<String>,
        figure: Figure,
        from_ms: u64,
        to_ms: u64,
        points: u32,
    ) -> Result<Vec<ProcessLine>, MetronError> {
        let lines = self
            .inner
            .process_lines(&names, figure.into(), from_ms, to_ms, points)
            .map_err(failed)?;
        Ok(lines.into_iter().map(ProcessLine::from).collect())
    }

    /// The names an alert's pattern meant at a time, busiest first.
    pub fn names_matching(
        &self,
        pattern: String,
        time_ms: u64,
    ) -> Result<Vec<String>, MetronError> {
        self.inner.names_matching(&pattern, time_ms).map_err(failed)
    }

    /// The record closest to a time; `None` when nothing was recorded then.
    pub fn moment(&self, time_ms: u64) -> Result<Option<HistoryMoment>, MetronError> {
        let moment = self.inner.moment(time_ms).map_err(failed)?;
        Ok(moment.map(HistoryMoment::from))
    }

    /// The time of the next (or previous) record.
    pub fn step(&self, time_ms: u64, forward: bool) -> Result<Option<u64>, MetronError> {
        self.inner.step(time_ms, forward).map_err(failed)
    }

    /// Totals per process name between two whole minutes.
    pub fn totals(&self, from_ms: u64, to_ms: u64) -> Result<HistoryTotals, MetronError> {
        let totals = self.inner.totals(from_ms, to_ms).map_err(failed)?;
        Ok(HistoryTotals {
            rows: totals.rows.into_iter().map(InsightRow::from).collect(),
            partial: totals.partial,
            covered_ms: totals.covered_ms,
        })
    }
}

fn failed(e: std::io::Error) -> MetronError {
    MetronError::History {
        message: e.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct TimeSpan {
    pub from_ms: u64,
    pub to_ms: u64,
}

/// A short stretch's average and peak.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Mean {
    pub avg: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HistoryPoint {
    pub time_ms: u64,
    /// A line only connects points of the same segment.
    pub segment: u32,
    pub cpu_pct: Mean,
    /// In the order of `HistoryView.tiers`.
    pub tiers: Vec<Mean>,
    pub pressure_pct: Option<Mean>,
    pub chip_w: Option<Mean>,
    pub gpu_pct: Option<Mean>,
    /// Bytes per second, received and sent together.
    pub traffic: Option<Mean>,
}

/// What a process's line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Figure {
    /// Percent of one core.
    Cpu,
    /// Percent of the GPU's time.
    Gpu,
    /// Bytes per second, received and sent together.
    Network,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LinePoint {
    pub time_ms: u64,
    /// A line only connects points of the same segment.
    pub segment: u32,
    pub value: Mean,
}

/// Every process of one name together.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProcessLine {
    pub name: String,
    /// Empty when nothing is known about this name in that time.
    pub points: Vec<LinePoint>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HistoryView {
    pub tiers: Vec<String>,
    pub points: Vec<HistoryPoint>,
    /// Time in which nothing was recorded.
    pub gaps: Vec<TimeSpan>,
    /// Spikes, alerts and thermal changes, oldest first.
    pub events: Vec<MetronEvent>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MomentTier {
    pub load_pct: f64,
    pub freq_mhz: Option<u32>,
    pub capacity_pct: Option<f64>,
}

/// A process at one moment; in a minute summary, all of one name together.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MomentProcess {
    pub pid: Option<i32>,
    pub name: String,
    pub cpu_pct: f64,
    pub top_tier_cpu_pct: Option<f64>,
    pub memory_mib: Option<u64>,
    pub qos: Option<QosClass>,
}

/// One record: a sample, or a whole minute's averages where the samples are
/// already deleted.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HistoryMoment {
    pub time_ms: u64,
    pub is_minute: bool,
    pub cpu_pct: f64,
    /// In the order of `HistoryView.tiers`.
    pub tiers: Vec<MomentTier>,
    pub cpu_w: Option<f64>,
    pub cpu_w_estimated: bool,
    pub chip_w: Option<f64>,
    pub system_w: Option<f64>,
    pub gpu_pct: Option<f64>,
    pub cpu_c: Option<f64>,
    pub fan_rpm: Option<u32>,
    pub memory_used_mib: Option<u64>,
    pub pressure_pct: Option<f64>,
    /// "Nominal", "Fair", "Serious" or "Critical".
    pub thermal: Option<String>,
    /// Busiest first.
    pub processes: Vec<MomentProcess>,
    pub events: Vec<MetronEvent>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HistoryTotals {
    pub rows: Vec<InsightRow>,
    /// Part of it only knows each sample's busiest processes.
    pub partial: bool,
    /// How much of the time was recorded.
    pub covered_ms: u64,
}

// ---- Conversions ----------------------------------------------------------

impl From<(u64, u64)> for TimeSpan {
    fn from((from_ms, to_ms): (u64, u64)) -> Self {
        Self { from_ms, to_ms }
    }
}

impl From<mh::Mean> for Mean {
    fn from(m: mh::Mean) -> Self {
        Self {
            avg: m.avg,
            max: m.max,
        }
    }
}

impl From<mh::View> for HistoryView {
    fn from(v: mh::View) -> Self {
        Self {
            tiers: v.tiers,
            points: v.points.into_iter().map(HistoryPoint::from).collect(),
            gaps: v.gaps.into_iter().map(TimeSpan::from).collect(),
            events: v.events.into_iter().map(MetronEvent::from).collect(),
        }
    }
}

impl From<mh::ViewPoint> for HistoryPoint {
    fn from(p: mh::ViewPoint) -> Self {
        Self {
            time_ms: p.time_ms,
            segment: p.segment,
            cpu_pct: p.cpu_pct.into(),
            tiers: p.tiers.into_iter().map(Mean::from).collect(),
            pressure_pct: p.pressure_pct.map(Mean::from),
            chip_w: p.chip_w.map(Mean::from),
            gpu_pct: p.gpu_pct.map(Mean::from),
            traffic: p.traffic.map(Mean::from),
        }
    }
}

impl From<Figure> for mh::Figure {
    fn from(f: Figure) -> Self {
        match f {
            Figure::Cpu => Self::Cpu,
            Figure::Gpu => Self::Gpu,
            Figure::Network => Self::Network,
        }
    }
}

impl From<mh::ProcessLine> for ProcessLine {
    fn from(l: mh::ProcessLine) -> Self {
        let points = l.points.into_iter().map(|p| LinePoint {
            time_ms: p.time_ms,
            segment: p.segment,
            value: p.value.into(),
        });
        Self {
            name: l.name,
            points: points.collect(),
        }
    }
}

impl From<mh::Moment> for HistoryMoment {
    fn from(m: mh::Moment) -> Self {
        match m {
            mh::Moment::Sample(s) => s.into(),
            mh::Moment::Minute(m) => m.into(),
        }
    }
}

impl From<mh::Sample> for HistoryMoment {
    fn from(s: mh::Sample) -> Self {
        let events = s.events.iter().map(|e| e.event(s.time_ms).into()).collect();
        Self {
            time_ms: s.time_ms,
            is_minute: false,
            cpu_pct: s.cpu_pct,
            tiers: s
                .tiers
                .iter()
                .map(|t| MomentTier {
                    load_pct: t.load_pct,
                    freq_mhz: t.freq_mhz,
                    capacity_pct: t.capacity_pct,
                })
                .collect(),
            cpu_w: s.watts.and_then(|w| w.cpu),
            cpu_w_estimated: s.watts.is_some_and(|w| w.cpu_estimated),
            chip_w: s.watts.map(|w| w.chip),
            system_w: s.watts.and_then(|w| w.system),
            gpu_pct: s.gpu_pct,
            cpu_c: s.cpu_c,
            fan_rpm: s.fans_rpm.iter().max().copied(),
            memory_used_mib: s.memory.map(|m| m.used_mib),
            pressure_pct: s.memory.and_then(|m| m.pressure_pct).map(f64::from),
            thermal: s.thermal.map(|t| t.name().to_owned()),
            processes: s
                .processes
                .into_iter()
                .filter_map(|p| {
                    Some(MomentProcess {
                        pid: Some(p.pid),
                        name: p.name,
                        // The list is about CPU; one without a figure is only
                        // in the sample for its GPU use.
                        cpu_pct: p.cpu_pct?,
                        top_tier_cpu_pct: p.top_tier_cpu_pct,
                        memory_mib: p.memory_mib,
                        qos: p.qos.map(QosClass::from),
                    })
                })
                .take(PROCESSES)
                .collect(),
            events,
        }
    }
}

impl From<mh::Minute> for HistoryMoment {
    fn from(m: mh::Minute) -> Self {
        let events = m.events.iter().map(|e| e.event(m.time_ms).into()).collect();
        let seconds = m.covered_ms.max(1) as f64 / 1000.0;
        let mut processes = m.processes;
        processes.sort_by(|a, b| b.cpu_seconds.total_cmp(&a.cpu_seconds));
        let avg = |mean: Option<mh::Mean>| mean.map(|m| m.avg);
        Self {
            time_ms: m.time_ms,
            is_minute: true,
            cpu_pct: m.cpu_pct.avg,
            tiers: m
                .tiers
                .iter()
                .map(|t| MomentTier {
                    load_pct: t.load_pct.avg,
                    freq_mhz: None,
                    capacity_pct: avg(t.capacity_pct),
                })
                .collect(),
            cpu_w: avg(m.cpu_w),
            cpu_w_estimated: false,
            chip_w: avg(m.chip_w),
            system_w: avg(m.system_w),
            gpu_pct: avg(m.gpu_pct),
            cpu_c: avg(m.cpu_c),
            fan_rpm: None,
            memory_used_mib: m.memory_used_mib.map(|m| m.avg as u64),
            pressure_pct: avg(m.pressure_pct),
            thermal: m.thermal.map(|t| t.name().to_owned()),
            processes: processes
                .into_iter()
                .filter(|p| p.cpu_seconds > 0.0)
                .take(PROCESSES)
                .map(|p| MomentProcess {
                    pid: None,
                    name: p.name,
                    cpu_pct: p.cpu_seconds / seconds * 100.0,
                    top_tier_cpu_pct: None,
                    memory_mib: None,
                    qos: None,
                })
                .collect(),
            events,
        }
    }
}
