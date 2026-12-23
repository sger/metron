//! What the Timeline window asks: a graph of some hours or days, one moment
//! of it, and the totals of a stretch.

use std::io;
use std::path::Path;
use std::sync::Arc;

use super::compact::{Kept, Minutes};
use super::hours::is_partial;
use super::lines::{Figure, Lines, ProcessLine};
use super::names::Kind;
use super::read::{Shared, still_there};
use super::record::{MeanBuilder, MinuteProcess, Names, Part, minute_of, rebuild};
use super::stretches::{Finder, Stretch, join, reaches_back, reaches_on};
use super::{Away, DAY_MS, GAP_MS, HOUR_MS, Header, MINUTE_MS, Mean, Minute, Reader, Sample, csv};
use crate::alert::name_matches;
use crate::{Event, EventKind, InsightRow};

/// Up to this length a view is drawn from samples, beyond it from minutes.
const SAMPLES_UP_TO_MS: u64 = 3 * HOUR_MS;
/// And up to this from minutes, beyond it from hours: a month of minutes
/// would take half a gigabyte.
const MINUTES_UP_TO_MS: u64 = 8 * DAY_MS;

const MIB: f64 = 1_048_576.0;

/// A point of the graph: the records of a short stretch together.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewPoint {
    /// The middle of the stretch, Unix ms.
    pub time_ms: u64,
    /// Points on either side of a gap have different segments: the line
    /// must not connect them.
    pub segment: u32,
    pub cpu_pct: Mean,
    /// In the order of [`View::tiers`].
    pub tiers: Vec<Mean>,
    pub pressure_pct: Option<Mean>,
    pub chip_w: Option<Mean>,
    pub gpu_pct: Option<Mean>,
    /// Bytes per second, received and sent together.
    pub traffic: Option<Mean>,
    /// Bytes.
    pub memory: Option<Mean>,
    pub swap: Option<Mean>,
    /// Bytes per second.
    pub disk_read: Option<Mean>,
    pub disk_written: Option<Mean>,
    pub cpu_c: Option<Mean>,
    pub gpu_c: Option<Mean>,
    /// The fastest fan.
    pub fan_rpm: Option<Mean>,
    pub battery_pct: Option<Mean>,
    /// Into the battery; negative while it is being used up.
    pub battery_w: Option<Mean>,
}

/// Time without records, as much of it as is in view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub from_ms: u64,
    pub to_ms: u64,
    /// Why, if the recorder knew, and how long that really lasted.
    pub away: Option<Away>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub tiers: Vec<String>,
    pub points: Vec<ViewPoint>,
    pub gaps: Vec<Gap>,
    /// Spikes, alerts and thermal changes, oldest first.
    pub events: Vec<Event>,
}

/// The records closest to one point in time.
#[derive(Debug, Clone, PartialEq)]
pub enum Moment {
    Sample(Sample),
    /// The samples of that time are already deleted.
    Minute(Minute),
}

impl Moment {
    pub fn time_ms(&self) -> u64 {
        match self {
            Self::Sample(s) => s.time_ms,
            Self::Minute(m) => m.time_ms,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    /// By name.
    pub rows: Vec<InsightRow>,
    /// Some of it only knows the busiest processes of each sample.
    pub partial: bool,
    /// How much of the stretch was recorded, in ms.
    pub covered_ms: u64,
}

#[derive(Debug)]
enum Source {
    Folder(Box<Reader>),
    /// A CSV file, all of it in memory.
    Recording {
        header: Header,
        samples: Arc<Vec<Sample>>,
        minutes: Arc<Minutes>,
    },
}

/// A sample, a minute or part of an hour, as the graph sees it.
struct Piece<'a> {
    start_ms: u64,
    end_ms: u64,
    weight: f64,
    cpu: Mean,
    tiers: &'a mut dyn Iterator<Item = Mean>,
    pressure: Option<Mean>,
    chip_w: Option<Mean>,
    gpu: Option<Mean>,
    traffic: Option<Mean>,
    memory_mib: Option<Mean>,
    swap_mib: Option<Mean>,
    disk_read: Option<Mean>,
    disk_written: Option<Mean>,
    cpu_c: Option<Mean>,
    gpu_c: Option<Mean>,
    fan_rpm: Option<Mean>,
    battery_pct: Option<Mean>,
    battery_w: Option<Mean>,
}

/// The history of this Mac, or one CSV recording.
#[derive(Debug)]
pub struct Timeline {
    source: Source,
}

impl Timeline {
    /// The background recorder's folder. It may be empty or missing.
    pub fn open(dir: &Path) -> Self {
        Self {
            source: Source::Folder(Box::new(Reader::new(dir))),
        }
    }

    /// A CSV file from `metron record` or the app's Record button.
    pub fn open_recording(path: &Path) -> io::Result<Self> {
        let recording = csv::read(path)?;
        let by_minute = recording
            .samples
            .chunk_by(|a, b| minute_of(a.time_ms) == minute_of(b.time_ms));
        Ok(Self {
            source: Source::Recording {
                header: recording.header,
                minutes: Arc::new(by_minute.filter_map(rebuild).collect::<Vec<_>>().into()),
                samples: Arc::new(recording.samples),
            },
        })
    }

    /// The first and the last record's time; `None` when there is nothing.
    pub fn extent(&self) -> io::Result<Option<(u64, u64)>> {
        match &self.source {
            Source::Folder(reader) => {
                let info = reader.info()?;
                Ok(info.first_ms.zip(info.last_ms))
            }
            Source::Recording { samples, .. } => {
                let first = samples.first().map(|s| s.time_ms - s.interval_ms);
                Ok(first.zip(samples.last().map(|s| s.time_ms)))
            }
        }
    }

    /// The graph from `from_ms` to `to_ms`, in about `buckets` points at
    /// most (a gap adds one).
    pub fn view(&self, from_ms: u64, to_ms: u64, buckets: u32) -> io::Result<View> {
        let mut view = ViewBuilder::new(from_ms, to_ms, buckets);
        let header = if self.uses_samples(from_ms, to_ms)? {
            // A sample covers the time before it.
            let (header, samples) = self.samples(from_ms + 1, to_ms + 1)?;
            for s in &samples {
                view.add(Piece {
                    start_ms: s.time_ms.saturating_sub(s.interval_ms),
                    end_ms: s.time_ms,
                    weight: s.interval_ms.max(1) as f64,
                    cpu: Mean::of(s.cpu_pct),
                    tiers: &mut s.tiers.iter().map(|t| Mean::of(t.load_pct)),
                    pressure: s
                        .memory
                        .and_then(|m| m.pressure_pct)
                        .map(|p| Mean::of(f64::from(p))),
                    chip_w: s.watts.map(|w| Mean::of(w.chip)),
                    gpu: s.gpu_pct.map(Mean::of),
                    traffic: s.traffic.map(|t| Mean::of((t.received + t.sent) as f64)),
                    memory_mib: s.memory.map(|m| Mean::of(m.used_mib as f64)),
                    swap_mib: s.memory.map(|m| Mean::of(m.swap_mib as f64)),
                    disk_read: s.disk.map(|d| Mean::of(d.read as f64)),
                    disk_written: s.disk.map(|d| Mean::of(d.written as f64)),
                    cpu_c: s.cpu_c.map(Mean::of),
                    gpu_c: s.gpu_c.map(Mean::of),
                    fan_rpm: s.fans_rpm.iter().max().map(|&v| Mean::of(f64::from(v))),
                    battery_pct: s.battery.map(|b| Mean::of(b.charge_pct)),
                    battery_w: s.battery.and_then(|b| b.power_w).map(Mean::of),
                });
                view.away.extend(&s.away);
                let marks = s.events.iter().filter(|e| is_mark(e.kind));
                view.events.extend(marks.map(|e| e.event(s.time_ms)));
            }
            header
        } else if let Some(reader) = self.by_the_hour(from_ms, to_ms) {
            let hours = reader.shared_hours(from_ms, to_ms)?;
            for h in &hours.records {
                view.away.extend(&h.sum.away);
                for (start, end) in h.recorded_ms() {
                    if end > from_ms && start < to_ms {
                        view.add_minutes(&h.sum, start, end);
                    }
                }
                let events = h.sum.events.iter().map(|e| e.event(h.time_ms));
                view.events
                    .extend(events.filter(|e| (from_ms..to_ms).contains(&e.time_ms)));
            }
            hours.header
        } else {
            let (header, minutes) = self.minutes(from_ms, to_ms)?;
            for m in &minutes {
                let m = m.figures();
                view.add_minutes(m, m.time_ms, m.time_ms + MINUTE_MS);
                view.away.extend(&m.away);
                view.events
                    .extend(m.events.iter().map(|e| e.event(m.time_ms)));
            }
            header
        };
        // The record that is under way when the range ends.
        if let Source::Recording { samples, .. } = &self.source
            && let Some(next) = samples.iter().find(|s| s.time_ms > to_ms)
        {
            view.covered_from(next.time_ms.saturating_sub(next.interval_ms));
        }
        if view.ends_in_a_gap() {
            view.away.extend(self.away_after(to_ms)?);
        }
        Ok(view.finish(header.map_or_else(Vec::new, |h| h.tiers)))
    }

    /// Whether a view of this time is drawn from samples. Those are deleted
    /// long before the minutes: where only these are left, they have to do.
    fn uses_samples(&self, from_ms: u64, to_ms: u64) -> io::Result<bool> {
        if to_ms.saturating_sub(from_ms) > SAMPLES_UP_TO_MS {
            return Ok(false);
        }
        let Source::Folder(reader) = &self.source else {
            return Ok(true);
        };
        let files = reader.files()?;
        let oldest = files.iter().find(|f| f.kind == Kind::Samples);
        let samples_from = oldest.map_or(u64::MAX, |f| f.start_ms);
        if samples_from <= from_ms {
            return Ok(true);
        }
        let (_, before) = self.minutes(from_ms, to_ms.min(samples_from))?;
        Ok(before.is_empty())
    }

    /// What the first record after `time_ms` says about the time before it.
    fn away_after(&self, time_ms: u64) -> io::Result<Vec<Away>> {
        if matches!(self.source, Source::Recording { .. }) {
            return Ok(vec![]);
        }
        // A minute's time is its start, so the next one may begin right there.
        let Some(next) = self.step(time_ms.saturating_sub(1), true)? else {
            return Ok(vec![]);
        };
        Ok(match self.moment(next)? {
            Some(Moment::Sample(s)) => s.away,
            Some(Moment::Minute(m)) => m.away,
            None => vec![],
        })
    }

    /// A line for each of `names` from `from_ms` to `to_ms`, in the same
    /// buckets as [`Timeline::view`]. Up to three hours it comes from samples,
    /// which list the ten busiest processes, beyond that from minutes or
    /// hours. Memory and disk use are only known by the minute.
    pub fn process_lines(
        &self,
        names: &[String],
        figure: Figure,
        from_ms: u64,
        to_ms: u64,
        buckets: u32,
    ) -> io::Result<Vec<ProcessLine>> {
        let buckets = Buckets::new(from_ms, to_ms, buckets);
        let mut lines = Lines::new(names, figure, buckets, self.least_listed());
        if !figure.has_processes() {
            return Ok(lines.finish());
        }
        let by_sample = match self.source {
            Source::Folder(_) if figure.is_by_the_minute() => false,
            // Its minutes are put together from samples and don't know more.
            Source::Recording { .. } if figure.is_by_the_minute() => true,
            _ => self.uses_samples(from_ms, to_ms)?,
        };
        if by_sample {
            for s in &self.samples(from_ms + 1, to_ms + 1)?.1 {
                lines.add_sample(s);
            }
        } else if let Some(reader) = self.by_the_hour(from_ms, to_ms) {
            for h in &reader.shared_hours(from_ms, to_ms)?.records {
                for part in h.recorded_ms() {
                    if part.1 > from_ms && part.0 < to_ms {
                        lines.add_minutes(
                            &h.sum,
                            h.sum.processes.iter().map(MinuteProcess::part),
                            part,
                        );
                    }
                }
            }
        } else {
            for m in &self.minutes(from_ms, to_ms)?.1 {
                let start = m.figures().time_ms;
                lines.add_minutes(m.figures(), m.parts(), (start, start + MINUTE_MS));
            }
        }
        Ok(lines.finish())
    }

    /// The least CPU % in a recording: it lists every process above that.
    fn least_listed(&self) -> Option<f64> {
        let Source::Recording { samples, .. } = &self.source else {
            return None;
        };
        let listed = samples.iter().flat_map(|s| &s.processes);
        let least = listed.filter_map(|p| p.cpu_pct).min_by(f64::total_cmp);
        Some(least.unwrap_or(f64::INFINITY))
    }

    /// The names an alert's pattern meant at `time_ms`, busiest first.
    pub fn names_matching(&self, pattern: &str, time_ms: u64) -> io::Result<Vec<String>> {
        let mut found: Vec<(f64, String)> = Vec::new();
        let mut add = |cpu: f64, name: &str| match found.iter_mut().find(|(_, n)| n == name) {
            Some((total, _)) => *total += cpu,
            None if name_matches(pattern, name) => found.push((cpu, name.to_owned())),
            None => {}
        };
        match self.moment(time_ms)? {
            Some(Moment::Sample(s)) => {
                for p in &s.processes {
                    add(p.cpu_pct.unwrap_or(0.0), &p.name);
                }
            }
            Some(Moment::Minute(m)) => {
                for p in &m.processes {
                    add(p.cpu_seconds, &p.name);
                }
            }
            None => {}
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(found.into_iter().map(|(_, name)| name).collect())
    }

    /// The record closest to `time_ms`; `None` inside a gap.
    pub fn moment(&self, time_ms: u64) -> io::Result<Option<Moment>> {
        // A sample covers the time before it, which can be long in a CSV.
        let around = |s: &Shared<Sample>| {
            let start = s.time_ms.saturating_sub(s.interval_ms);
            start
                .saturating_sub(time_ms)
                .max(time_ms.saturating_sub(s.time_ms))
                <= GAP_MS
        };
        let (_, samples) =
            self.samples(time_ms.saturating_sub(HOUR_MS / 60), time_ms + MINUTE_MS)?;
        let nearest = samples
            .iter()
            .filter(|s| around(s))
            .min_by_key(|s| s.time_ms.abs_diff(time_ms));
        if let Some(s) = nearest {
            return Ok(Some(Moment::Sample(Sample::clone(s))));
        }
        let (_, minutes) = self.minutes(time_ms, time_ms + 1)?;
        let minute = minutes.first();
        Ok(minute.map(|m| Moment::Minute(m.minute())))
    }

    /// The time of the next or previous record, across gaps and files.
    pub fn step(&self, time_ms: u64, forward: bool) -> io::Result<Option<u64>> {
        let reader = match &self.source {
            Source::Folder(reader) => reader,
            Source::Recording { samples, .. } => return Ok(neighbour(samples, time_ms, forward)),
        };
        let files = reader.files()?;
        let of = |kind| files.iter().filter(move |f| f.kind == kind);
        // Before the oldest samples there are only minutes.
        let samples_from = of(Kind::Samples).next().map_or(u64::MAX, |f| f.start_ms);

        let next_minute = |time: u64| -> io::Result<Option<u64>> {
            let first = of(Kind::Minutes).next().map_or(u64::MAX, |f| f.start_ms);
            let (from, to) = if forward {
                (time.saturating_add(1), samples_from)
            } else {
                (first, time.min(samples_from))
            };
            // A day at a time, as there can be a month of them.
            let mut days: Vec<_> = of(Kind::Minutes)
                .map(|f| (f.start_ms.max(from), f.end_ms().min(to)))
                .filter(|(from, to)| from < to)
                .collect();
            days.dedup();
            if !forward {
                days.reverse();
            }
            for (from, to) in days {
                let (_, minutes) = self.minutes(from, to)?;
                let mut times = minutes.iter().map(|m| m.figures().time_ms);
                let found = if forward {
                    times.find(|&t| t > time)
                } else {
                    times.rfind(|&t| t < time)
                };
                if found.is_some() {
                    return Ok(found);
                }
            }
            Ok(None)
        };
        let next_sample = || -> io::Result<Option<u64>> {
            let mut candidates: Vec<_> = of(Kind::Samples)
                .filter(|f| {
                    if forward {
                        f.start_ms + f.kind.span_ms() > time_ms
                    } else {
                        f.start_ms < time_ms
                    }
                })
                .collect();
            if !forward {
                candidates.reverse();
            }
            for f in candidates {
                let file = still_there(reader.samples_in(f))?;
                let found = file.and_then(|file| neighbour(&file.records, time_ms, forward));
                if found.is_some() {
                    return Ok(found);
                }
            }
            Ok(None)
        };
        Ok(if forward {
            match next_minute(time_ms)? {
                Some(t) => Some(t),
                None => next_sample()?,
            }
        } else {
            match next_sample()? {
                Some(t) => Some(t),
                None => next_minute(time_ms)?,
            }
        })
    }

    /// What each process name used in every minute from `from_ms` to
    /// `to_ms`. Minutes count whole, so pass whole minutes for an exact
    /// answer.
    pub fn totals(&self, from_ms: u64, to_ms: u64) -> io::Result<Totals> {
        let mut sum = Summing::default();
        if let Some(reader) = self.by_the_hour(from_ms, to_ms) {
            // Whole hours from their summaries, what is beside them exactly.
            let first = from_ms.next_multiple_of(HOUR_MS);
            let last = to_ms - to_ms % HOUR_MS;
            for m in &self.minutes(from_ms, first)?.1 {
                sum.add_minute(m);
            }
            for h in &reader.shared_hours(first, last)?.records {
                if (first..last).contains(&h.time_ms) {
                    let parts = h.sum.processes.iter().map(MinuteProcess::part);
                    sum.add(&h.sum, parts, h.rebuilt_ms);
                }
            }
            for m in &self.minutes(last, to_ms)?.1 {
                sum.add_minute(m);
            }
        } else {
            for m in &self.minutes(from_ms, to_ms)?.1 {
                sum.add_minute(m);
            }
        }
        let is_recording = matches!(self.source, Source::Recording { .. });
        Ok(Totals {
            partial: is_recording || is_partial(sum.rebuilt_ms, sum.covered_ms),
            covered_ms: sum.covered_ms,
            rows: sum.names.finish().into_iter().map(Into::into).collect(),
        })
    }

    /// Long stretches of high CPU, GPU, heat or memory that overlap the time
    /// from `from_ms` to `to_ms`, by time. Each has its true start and end,
    /// also beyond that time.
    pub fn stretches(&self, from_ms: u64, to_ms: u64) -> io::Result<Vec<Stretch>> {
        let mut found = Vec::new();
        match &self.source {
            Source::Recording { minutes, .. } => {
                let mut finder = Finder::new(None);
                for m in Kept::each(minutes) {
                    finder.add(&m.minute());
                }
                found = finder.finish();
            }
            Source::Folder(reader) => {
                let day_of = |time: u64| time - time % DAY_MS;
                let on = |from, to| -> io::Result<Vec<Stretch>> {
                    let hours = reader.shared_hours(from, to)?.records;
                    let all = hours.iter().flat_map(|h| h.stretches.iter().cloned());
                    Ok(all.collect())
                };
                let (mut start, mut end) = (day_of(from_ms), to_ms.next_multiple_of(DAY_MS));
                found.extend(on(start, end)?);
                // Midnight may have cut one in two, even several times.
                while start > 0 && reaches_back(&found, start) {
                    let before = on(start - DAY_MS, start)?;
                    start -= DAY_MS;
                    if before.is_empty() {
                        break;
                    }
                    found.extend(before);
                }
                while reaches_on(&found, end) {
                    let after = on(end, end + DAY_MS)?;
                    end += DAY_MS;
                    if after.is_empty() {
                        break;
                    }
                    found.extend(after);
                }
            }
        }
        let mut found = join(found);
        found.retain(|s| s.from_ms < to_ms && s.to_ms > from_ms);
        Ok(found)
    }

    /// Where to read so much time by the hour; `None` when minutes do.
    fn by_the_hour(&self, from_ms: u64, to_ms: u64) -> Option<&Reader> {
        match &self.source {
            Source::Folder(reader) if to_ms.saturating_sub(from_ms) > MINUTES_UP_TO_MS => {
                Some(reader)
            }
            _ => None,
        }
    }

    fn samples(&self, from: u64, to: u64) -> io::Result<(Option<Header>, Vec<Shared<Sample>>)> {
        match &self.source {
            Source::Folder(reader) => {
                let found = reader.shared_samples(from, to)?;
                Ok((found.header, found.records))
            }
            Source::Recording {
                header, samples, ..
            } => {
                let inside = Shared::all(samples).filter(|s| (from..to).contains(&s.time_ms));
                Ok((Some(header.clone()), inside.collect()))
            }
        }
    }

    fn minutes(&self, from: u64, to: u64) -> io::Result<(Option<Header>, Vec<Kept>)> {
        match &self.source {
            Source::Folder(reader) => {
                let found = reader.shared_minutes(from, to)?;
                Ok((found.header, found.records))
            }
            Source::Recording {
                header, minutes, ..
            } => {
                let range = minute_of(from)..to;
                let inside = Kept::each(minutes).filter(|m| range.contains(&m.figures().time_ms));
                Ok((Some(header.clone()), inside.collect()))
            }
        }
    }
}

/// Totals of minutes and hours.
#[derive(Default)]
struct Summing {
    names: Names,
    covered_ms: u64,
    rebuilt_ms: u64,
}

impl Summing {
    fn add_minute(&mut self, m: &Kept) {
        let figures = m.figures();
        let rebuilt_ms = if figures.rebuilt {
            figures.covered_ms
        } else {
            0
        };
        self.add(figures, m.parts(), rebuilt_ms);
    }

    fn add<'a>(&mut self, m: &Minute, parts: impl Iterator<Item = Part<'a>>, rebuilt_ms: u64) {
        self.names.add(m, parts);
        self.covered_ms += m.covered_ms;
        self.rebuilt_ms += rebuilt_ms;
    }
}

fn is_mark(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Spike | EventKind::Alert | EventKind::Thermal
    )
}

/// The time next to `time_ms` in one file. It may be out of order after the
/// clock was set back, so this looks at all of it.
fn neighbour(samples: &[Sample], time_ms: u64, forward: bool) -> Option<u64> {
    let times = samples.iter().map(|s| s.time_ms);
    if forward {
        times.filter(|&t| t > time_ms).min()
    } else {
        times.filter(|&t| t < time_ms).max()
    }
}

/// A stretch of time in equal parts.
#[derive(Debug, Clone, Copy)]
pub(super) struct Buckets {
    pub(super) from_ms: u64,
    pub(super) to_ms: u64,
    count: u64,
}

impl Buckets {
    fn new(from_ms: u64, to_ms: u64, count: u32) -> Self {
        Self {
            from_ms,
            to_ms,
            count: u64::from(count.max(1)),
        }
    }

    /// The part a record that ends at `end_ms` belongs to.
    pub(super) fn index(&self, end_ms: u64) -> u64 {
        let span = self.to_ms.saturating_sub(self.from_ms).max(1);
        let last_ms = end_ms.saturating_sub(1).min(self.to_ms);
        last_ms.saturating_sub(self.from_ms) * self.count / span
    }
}

/// A time without records, in as many parts as it has reasons. Minutes begin
/// before their first sample and end after their last, so less than one at
/// an edge isn't a part of its own.
fn explained((from_ms, to_ms): (u64, u64), away: &[Away]) -> Vec<Gap> {
    let mut parts: Vec<Gap> = Vec::new();
    let mut at = from_ms;
    for a in away {
        let (from, to) = (a.from_ms.max(at), a.to_ms.min(to_ms));
        if to <= from {
            continue;
        }
        if from - at > MINUTE_MS {
            parts.push(Gap {
                from_ms: at,
                to_ms: from,
                away: None,
            });
            at = from;
        }
        parts.push(Gap {
            from_ms: at,
            to_ms: to,
            away: Some(*a),
        });
        at = to;
    }
    match parts.last_mut() {
        Some(last) if to_ms - at <= MINUTE_MS => last.to_ms = to_ms,
        _ => parts.push(Gap {
            from_ms: at,
            to_ms,
            away: None,
        }),
    }
    parts
}

/// Puts records into buckets, starting a new one after every gap.
struct ViewBuilder {
    buckets: Buckets,
    segment: u32,
    /// The end of the last record.
    end_ms: u64,
    open: Option<Bucket>,
    points: Vec<ViewPoint>,
    gaps: Vec<(u64, u64)>,
    away: Vec<Away>,
    events: Vec<Event>,
}

#[derive(Default)]
struct Bucket {
    index: u64,
    segment: u32,
    start_ms: u64,
    end_ms: u64,
    cpu: MeanBuilder,
    tiers: Vec<MeanBuilder>,
    pressure: MeanBuilder,
    chip_w: MeanBuilder,
    gpu: MeanBuilder,
    traffic: MeanBuilder,
    memory_mib: MeanBuilder,
    swap_mib: MeanBuilder,
    disk_read: MeanBuilder,
    disk_written: MeanBuilder,
    cpu_c: MeanBuilder,
    gpu_c: MeanBuilder,
    fan_rpm: MeanBuilder,
    battery_pct: MeanBuilder,
    battery_w: MeanBuilder,
}

impl ViewBuilder {
    fn new(from_ms: u64, to_ms: u64, buckets: u32) -> Self {
        Self {
            buckets: Buckets::new(from_ms, to_ms, buckets),
            segment: 0,
            end_ms: from_ms,
            open: None,
            points: Vec::new(),
            gaps: Vec::new(),
            away: Vec::new(),
            events: Vec::new(),
        }
    }

    fn add(&mut self, s: Piece<'_>) {
        if s.start_ms > self.end_ms + GAP_MS {
            self.gaps.push((self.end_ms, s.start_ms));
            self.segment += 1;
        }
        self.end_ms = self.end_ms.max(s.end_ms);

        let index = self.buckets.index(s.end_ms);
        let same = |b: &Bucket| b.index == index && b.segment == self.segment;
        if !self.open.as_ref().is_some_and(same) {
            self.close();
            self.open = Some(Bucket {
                index,
                segment: self.segment,
                start_ms: s.start_ms.max(self.buckets.from_ms),
                ..Bucket::default()
            });
        }
        let b = self.open.as_mut().expect("opened above");
        b.end_ms = s.end_ms.min(self.buckets.to_ms);
        b.cpu.add_mean(Some(s.cpu), s.weight);
        for (i, load) in s.tiers.enumerate() {
            if b.tiers.len() == i {
                b.tiers.push(MeanBuilder::default());
            }
            b.tiers[i].add_mean(Some(load), s.weight);
        }
        for (builder, mean) in [
            (&mut b.pressure, s.pressure),
            (&mut b.chip_w, s.chip_w),
            (&mut b.gpu, s.gpu),
            (&mut b.traffic, s.traffic),
            (&mut b.memory_mib, s.memory_mib),
            (&mut b.swap_mib, s.swap_mib),
            (&mut b.disk_read, s.disk_read),
            (&mut b.disk_written, s.disk_written),
            (&mut b.cpu_c, s.cpu_c),
            (&mut b.gpu_c, s.gpu_c),
            (&mut b.fan_rpm, s.fan_rpm),
            (&mut b.battery_pct, s.battery_pct),
            (&mut b.battery_w, s.battery_w),
        ] {
            builder.add_mean(mean, s.weight);
        }
    }

    /// A minute, or part of an hour with the figures of all of it.
    fn add_minutes(&mut self, m: &Minute, start_ms: u64, end_ms: u64) {
        let is_minute = end_ms - start_ms == MINUTE_MS;
        self.add(Piece {
            start_ms,
            end_ms,
            weight: if is_minute {
                m.covered_ms.max(1) as f64
            } else {
                (end_ms - start_ms) as f64
            },
            cpu: m.cpu_pct,
            tiers: &mut m.tiers.iter().map(|t| t.load_pct),
            pressure: m.pressure_pct,
            chip_w: m.chip_w,
            gpu: m.gpu_pct,
            // The two may peak at different times; there is no closer figure
            // for both together.
            traffic: m.net_in.zip(m.net_out).map(|(received, sent)| Mean {
                avg: received.avg + sent.avg,
                max: received.max.max(sent.max).max(received.avg + sent.avg),
            }),
            memory_mib: m.memory_used_mib,
            swap_mib: m.swap_mib,
            disk_read: m.disk_r,
            disk_written: m.disk_w,
            cpu_c: m.cpu_c,
            gpu_c: m.gpu_c,
            fan_rpm: m
                .fans_rpm
                .iter()
                .copied()
                .max_by(|a, b| a.avg.total_cmp(&b.avg)),
            battery_pct: m.battery_pct,
            battery_w: m.battery_w,
        });
    }

    /// Something after the range covers it from `start_ms` on.
    fn covered_from(&mut self, start_ms: u64) {
        if start_ms <= self.end_ms + GAP_MS {
            self.end_ms = self.buckets.to_ms.max(self.end_ms);
        }
    }

    fn ends_in_a_gap(&self) -> bool {
        self.buckets.to_ms > self.end_ms + GAP_MS
    }

    fn close(&mut self) {
        let Some(b) = self.open.take() else { return };
        let none = Mean::of(0.0);
        let bytes = |mib: MeanBuilder| {
            let m = mib.finish()?;
            Some(Mean {
                avg: m.avg * MIB,
                max: m.max * MIB,
            })
        };
        self.points.push(ViewPoint {
            time_ms: b.start_ms.midpoint(b.end_ms),
            segment: b.segment,
            cpu_pct: b.cpu.finish().unwrap_or(none),
            tiers: b
                .tiers
                .into_iter()
                .map(|t| t.finish().unwrap_or(none))
                .collect(),
            pressure_pct: b.pressure.finish(),
            chip_w: b.chip_w.finish(),
            gpu_pct: b.gpu.finish(),
            traffic: b.traffic.finish(),
            memory: bytes(b.memory_mib),
            swap: bytes(b.swap_mib),
            disk_read: b.disk_read.finish(),
            disk_written: b.disk_written.finish(),
            cpu_c: b.cpu_c.finish(),
            gpu_c: b.gpu_c.finish(),
            fan_rpm: b.fan_rpm.finish(),
            battery_pct: b.battery_pct.finish(),
            battery_w: b.battery_w.finish(),
        });
    }

    fn finish(mut self, tiers: Vec<String>) -> View {
        self.close();
        if self.ends_in_a_gap() {
            self.gaps.push((self.end_ms, self.buckets.to_ms));
        }
        self.away.sort_unstable_by_key(|a| (a.from_ms, a.to_ms));
        self.away.dedup();
        let away = &self.away;
        let gaps = self.gaps.iter().flat_map(|&gap| explained(gap, away));
        self.events.sort_by_key(|e| e.time_ms);
        View {
            tiers,
            points: self.points,
            gaps: gaps.collect(),
            events: self.events,
        }
    }
}
