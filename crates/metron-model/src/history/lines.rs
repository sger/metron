//! Single processes as lines over time, by name.
//!
//! A sample lists only the busiest processes, so "not listed" can mean two
//! things. When the list would have shown the process had it been busy, it
//! used next to nothing: that is 0. Otherwise nobody knows, and the line has
//! a gap instead of a false 0.

use std::collections::BTreeMap;

use super::record::{
    MIN_BYTES_PER_S, MIN_CPU_PCT, MIN_GPU_PCT, Mean, Part, TOP_OTHERS, TOP_PROCESSES, round2,
};
use super::timeline::Buckets;
use super::{GAP_MS, Minute, Sample};

const MIB: f64 = 1_048_576.0;

/// What a line shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Figure {
    /// Percent of one core.
    Cpu,
    /// Share of the time the GPU worked for it, 0–100.
    Gpu,
    /// Bytes.
    Memory,
    /// Bytes per second, received and sent together.
    Network,
    /// Bytes per second, read and written together.
    Disk,
    /// Degrees Celsius. Only of the whole Mac, like the battery.
    Heat,
    /// Charge, 0–100.
    Battery,
}

impl Figure {
    /// Whether there is such a figure for a single process.
    pub fn has_processes(self) -> bool {
        !matches!(self, Self::Heat | Self::Battery)
    }

    /// Whether it is only known by the minute. A sample lists too few
    /// processes to follow one that holds much memory and does little.
    pub fn is_by_the_minute(self) -> bool {
        matches!(self, Self::Memory | Self::Disk)
    }

    /// A process that can't have used more than this counts as idle.
    fn negligible(self) -> f64 {
        match self {
            Self::Cpu | Self::Gpu => 1.0,
            Self::Network | Self::Disk => 10_000.0,
            // One that isn't listed can still hold some.
            Self::Memory | Self::Heat | Self::Battery => 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinePoint {
    /// The middle of the stretch, Unix ms.
    pub time_ms: u64,
    /// Points on either side of a gap have different segments.
    pub segment: u32,
    pub value: Mean,
}

/// Every process of one name together.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessLine {
    pub name: String,
    /// Empty when the history has no figure for this name in that time.
    pub points: Vec<LinePoint>,
}

/// What one record says about one name.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    /// Its average and peak.
    Used(Mean),
    /// It isn't listed, and used at most this much.
    AtMost(f64),
    Nothing,
}

/// The records of a time turned into one line per name.
pub(super) struct Lines<'a> {
    figure: Figure,
    buckets: Buckets,
    /// The least CPU % a CSV recording lists, which is how it was set up.
    /// `None` for the recorder's own history.
    recording: Option<f64>,
    lines: Vec<(&'a str, LineBuilder)>,
}

impl<'a> Lines<'a> {
    pub(super) fn new(
        names: &'a [String],
        figure: Figure,
        buckets: Buckets,
        recording: Option<f64>,
    ) -> Self {
        let lines = names.iter().map(|n| (n.as_str(), LineBuilder::default()));
        Self {
            figure,
            buckets,
            recording,
            lines: lines.collect(),
        }
    }

    pub(super) fn add_sample(&mut self, s: &Sample) {
        // GPU and network are read less often and then cover more time.
        let span = match self.figure {
            Figure::Cpu | Figure::Memory => Some(s.interval_ms),
            Figure::Disk | Figure::Heat | Figure::Battery => None,
            Figure::Gpu => s.gpu_span_ms,
            Figure::Network => s.net_span_ms,
        };
        let Some(span) = span else { return };
        let mut used: BTreeMap<&str, f64> = BTreeMap::new();
        let mut figures = Vec::new();
        for p in &s.processes {
            let figure = match self.figure {
                Figure::Cpu => p.cpu_pct,
                Figure::Gpu => p.gpu_pct,
                Figure::Network => p.traffic.map(|t| (t.received + t.sent) as f64),
                Figure::Memory => p.memory_mib.map(|m| m as f64 * MIB),
                Figure::Disk | Figure::Heat | Figure::Battery => None,
            };
            if let Some(v) = figure {
                *used.entry(&p.name).or_default() += v;
                figures.push(v);
            }
        }
        let unlisted = self.unlisted(figures);
        let hidden = |name: &str| s.processes.iter().any(|p| p.name == name);
        let start = s.time_ms.saturating_sub(span);
        for (name, line) in &mut self.lines {
            let known = match used.get(name) {
                Some(&v) => Known::Used(Mean::of(v)),
                // Listed, but macOS doesn't tell this figure.
                None if hidden(name) => Known::Nothing,
                None => unlisted,
            };
            line.add(&self.buckets, self.figure, (start, s.time_ms), known);
        }
    }

    /// What a process that a sample doesn't list can have used at most.
    fn unlisted(&self, mut figures: Vec<f64>) -> Known {
        if let Some(least) = self.recording {
            return match self.figure {
                Figure::Cpu => Known::AtMost(least),
                // A CSV file chooses its processes by CPU alone.
                _ => Known::Nothing,
            };
        }
        let (count, least) = match self.figure {
            Figure::Cpu => (TOP_PROCESSES, MIN_CPU_PCT),
            Figure::Gpu => (TOP_OTHERS, MIN_GPU_PCT),
            Figure::Network => (TOP_OTHERS, MIN_BYTES_PER_S),
            _ => return Known::Nothing,
        };
        figures.sort_by(|a, b| b.total_cmp(a));
        // Full up to here, so the next one used no more than the last.
        Known::AtMost(figures.get(count - 1).map_or(least, |v| v.max(least)))
    }

    /// A minute, or part of an hour with the figures of all of it.
    /// `m` is what `parts` belong to; its own processes aren't looked at.
    pub(super) fn add_minutes<'p>(
        &mut self,
        m: &Minute,
        parts: impl Iterator<Item = Part<'p>>,
        span: (u64, u64),
    ) {
        let ms = m.covered_ms.max(1) as f64;
        let mut listed = vec![None; self.lines.len()];
        // Something always writes, unless the recorder didn't note it yet.
        let mut knows_disk = false;
        for p in parts {
            knows_disk |= p.read_kib + p.written_kib > 0;
            for ((name, _), listed) in self.lines.iter().zip(&mut listed) {
                if *name == p.name {
                    *listed = Some(p);
                }
            }
        }
        for ((_, line), listed) in self.lines.iter_mut().zip(listed) {
            let known = match listed {
                _ if self.figure == Figure::Disk && !knows_disk => Known::Nothing,
                Some(p) if self.figure == Figure::Memory => {
                    let bytes = |m: Mean| Mean {
                        avg: m.avg * MIB,
                        max: m.max * MIB,
                    };
                    p.memory_mib
                        .map_or(Known::Nothing, |m| Known::Used(bytes(m)))
                }
                Some(p) => {
                    let per_second = |bytes: u64| bytes as f64 * 1000.0 / ms;
                    let (avg, max) = match self.figure {
                        Figure::Cpu => (p.cpu_seconds * 1e5 / ms, Some(p.peak_cpu_pct)),
                        Figure::Gpu => (p.gpu_seconds * 1e5 / ms, None),
                        Figure::Network => (per_second(p.received_bytes + p.sent_bytes), None),
                        _ => (per_second((p.read_kib + p.written_kib) * 1024), None),
                    };
                    let max = max.map_or(avg, |m| m.max(avg));
                    Known::Used(Mean { avg, max })
                }
                None if self.figure == Figure::Memory => Known::Nothing,
                // A minute lists everyone, unless it was put together from
                // samples.
                None if !m.rebuilt => Known::AtMost(0.0),
                None => match (self.recording, self.figure) {
                    (Some(least), Figure::Cpu) => Known::AtMost(least),
                    _ => Known::Nothing,
                },
            };
            line.add(&self.buckets, self.figure, span, known);
        }
    }

    pub(super) fn finish(self) -> Vec<ProcessLine> {
        let lines = self.lines.into_iter();
        lines
            .map(|(name, line)| ProcessLine {
                name: name.to_owned(),
                points: line.finish(),
            })
            .collect()
    }
}

/// One name's records in buckets.
#[derive(Default)]
struct LineBuilder {
    /// The end of the last record.
    end_ms: Option<u64>,
    segment: u32,
    open: Option<Bucket>,
    points: Vec<LinePoint>,
}

#[derive(Default)]
struct Bucket {
    index: u64,
    start_ms: u64,
    end_ms: u64,
    sum: f64,
    weight: f64,
    max: f64,
    /// Not only records that don't list it.
    known: bool,
}

impl LineBuilder {
    fn add(
        &mut self,
        buckets: &Buckets,
        figure: Figure,
        (start_ms, end_ms): (u64, u64),
        known: Known,
    ) {
        let index = buckets.index(end_ms);
        let gap = self.end_ms.is_some_and(|end| start_ms > end + GAP_MS);
        if gap || self.open.as_ref().is_none_or(|b| b.index != index) {
            self.close();
            self.open = Some(Bucket {
                index,
                start_ms: start_ms.max(buckets.from_ms),
                ..Bucket::default()
            });
        }
        if gap {
            self.break_line();
        }
        self.end_ms = Some(end_ms.max(self.end_ms.unwrap_or(0)));

        let b = self.open.as_mut().expect("opened above");
        b.end_ms = end_ms.min(buckets.to_ms);
        let weight = (end_ms - start_ms).max(1) as f64;
        match known {
            Known::Used(m) => {
                b.known = true;
                b.sum += m.avg * weight;
                b.weight += weight;
                b.max = b.max.max(m.max);
            }
            Known::AtMost(v) if v <= figure.negligible() => {
                b.known = true;
                b.weight += weight;
            }
            // Next to records that list it, the most it can have been is
            // closer to the truth than leaving this time out.
            Known::AtMost(v) => {
                b.sum += v * weight;
                b.weight += weight;
            }
            Known::Nothing => {}
        }
    }

    fn break_line(&mut self) {
        if self
            .points
            .last()
            .is_some_and(|p| p.segment == self.segment)
        {
            self.segment += 1;
        }
    }

    fn close(&mut self) {
        let Some(b) = self.open.take() else { return };
        if !b.known {
            return self.break_line();
        }
        let avg = round2(b.sum / b.weight);
        self.points.push(LinePoint {
            time_ms: b.start_ms.midpoint(b.end_ms),
            segment: self.segment,
            value: Mean {
                avg,
                max: b.max.max(avg),
            },
        });
    }

    /// A name that never used anything has no line: either it didn't run, or
    /// macOS doesn't say what it used.
    fn finish(mut self) -> Vec<LinePoint> {
        self.close();
        if self.points.iter().all(|p| p.value.max == 0.0) {
            self.points.clear();
        }
        self.points
    }
}
