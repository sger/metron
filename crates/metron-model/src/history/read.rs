//! Reading back what the [`Writer`](super::Writer) wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::names::Kind;
use super::record::{minute_of, rebuild};
use super::store::{HistoryFile, list};
use super::{GAP_MS, Header, MINUTE_MS, Minute, SCHEMA, Sample};

/// A minute shorter than this may have a better version in the samples: the
/// recorder was restarted in it, or is still in it.
const FULL_MINUTE_MS: u64 = 55_000;
/// How much longer a rebuilt minute must be to replace the written one.
const BETTER_BY_MS: u64 = 1_000;

/// Records in time order.
#[derive(Debug, Clone, PartialEq)]
pub struct History<T> {
    /// The last header read: tier names and chip. `None` without any files.
    pub header: Option<Header>,
    pub records: Vec<T>,
    /// Lines that couldn't be read.
    pub damaged: usize,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            header: None,
            records: Vec::new(),
            damaged: 0,
        }
    }
}

/// What is there, without reading all of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
    pub bytes: u64,
    pub first_ms: Option<u64>,
    pub last_ms: Option<u64>,
}

/// The time of any record.
#[derive(Deserialize)]
struct Time {
    t: u64,
}

#[derive(Debug, Clone)]
pub struct Reader {
    dir: PathBuf,
}

impl Reader {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }

    pub fn info(&self) -> io::Result<Info> {
        let files = list(&self.dir)?;
        let first = |f: &HistoryFile| {
            read_file::<Time>(&f.path)
                .ok()?
                .records
                .first()
                .map(|r| r.t)
        };
        let last = |f: &HistoryFile| read_file::<Time>(&f.path).ok()?.records.last().map(|r| r.t);
        let first_of = |kind| files.iter().filter(|f| f.kind == kind).find_map(first);
        // A minute counts from its start, even if recording began during it.
        let first_ms = match (first_of(Kind::Minutes), first_of(Kind::Samples)) {
            (Some(minute), Some(sample)) if minute_of(sample) > minute => Some(minute),
            (minute, sample) => sample.or(minute),
        };
        Ok(Info {
            bytes: files.iter().map(|f| f.bytes).sum(),
            first_ms,
            last_ms: files
                .iter()
                .rev()
                .filter(|f| f.kind == Kind::Samples)
                .find_map(last),
        })
    }

    /// Samples taken at or after `from_ms` and before `to_ms`.
    pub fn samples(&self, from_ms: u64, to_ms: u64) -> io::Result<History<Sample>> {
        let files = list(&self.dir)?;
        let mut all = read_files(&files, Kind::Samples, from_ms, to_ms, |s: &Sample| {
            s.time_ms
        })?;
        all.records
            .retain(|s| (from_ms..to_ms).contains(&s.time_ms));
        Ok(all)
    }

    /// Minutes that overlap the time from `from_ms` to `to_ms`. A minute the
    /// recorder never finished, such as the current one, is put together
    /// from its samples when those are still there.
    pub fn minutes(&self, from_ms: u64, to_ms: u64) -> io::Result<History<Minute>> {
        let from_ms = minute_of(from_ms);
        let files = list(&self.dir)?;
        let all = read_files(&files, Kind::Minutes, from_ms, to_ms, |m: &Minute| {
            m.time_ms
        })?;
        let (mut header, mut damaged) = (all.header, all.damaged);

        let mut minutes: BTreeMap<u64, Minute> = BTreeMap::new();
        for m in all.records {
            if (from_ms..to_ms).contains(&m.time_ms) {
                // After a restart a minute is there twice: keep the longer.
                let known = minutes.get(&m.time_ms).map_or(0, |k| k.covered_ms);
                if m.covered_ms >= known {
                    minutes.insert(m.time_ms, m);
                }
            }
        }

        for f in files.iter().filter(|f| f.kind == Kind::Samples) {
            let span = f.start_ms..f.start_ms + f.kind.span_ms();
            let wanted: BTreeSet<u64> = span
                .step_by(MINUTE_MS as usize)
                .filter(|t| (from_ms..to_ms).contains(t))
                .filter(|t| minutes.get(t).is_none_or(|m| m.covered_ms < FULL_MINUTE_MS))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let Some(mut samples) = read_listed::<Sample>(f)? else {
                continue;
            };
            damaged += samples.damaged;
            header = samples.header.or(header);
            samples.records.sort_by_key(|s| s.time_ms);
            for group in samples
                .records
                .chunk_by(|a, b| minute_of(a.time_ms) == minute_of(b.time_ms))
            {
                let start = minute_of(group[0].time_ms);
                let known = minutes.get(&start).map_or(0, |m| m.covered_ms);
                if wanted.contains(&start)
                    && let Some(m) = rebuild(group)
                    && m.covered_ms > known + if known > 0 { BETTER_BY_MS } else { 0 }
                {
                    minutes.insert(start, m);
                }
            }
        }
        Ok(History {
            header,
            records: minutes.into_values().collect(),
            damaged,
        })
    }
}

/// The stretches without records: from the last record before to the first
/// one after. `times` are the samples' times, in order.
pub fn gaps(times: impl IntoIterator<Item = u64>) -> Vec<(u64, u64)> {
    let mut gaps = Vec::new();
    let mut previous: Option<u64> = None;
    for t in times {
        if let Some(p) = previous
            && t.saturating_sub(p) > GAP_MS
        {
            gaps.push((p, t));
        }
        previous = Some(t);
    }
    gaps
}

/// Every file of one kind that overlaps the range, as one sorted list.
fn read_files<T: DeserializeOwned>(
    files: &[HistoryFile],
    kind: Kind,
    from_ms: u64,
    to_ms: u64,
    time: impl Fn(&T) -> u64,
) -> io::Result<History<T>> {
    let mut all = History::default();
    for f in files.iter().filter(|f| f.kind == kind) {
        if f.start_ms >= to_ms || f.start_ms + kind.span_ms() <= from_ms {
            continue;
        }
        if let Some(part) = read_listed(f)? {
            all.header = part.header.or(all.header);
            all.records.extend(part.records);
            all.damaged += part.damaged;
        }
    }
    // Already in order unless the clock was set back.
    all.records.sort_by_key(time);
    Ok(all)
}

/// `None` when the recorder deleted the file since it was listed.
fn read_listed<T: DeserializeOwned>(f: &HistoryFile) -> io::Result<Option<History<T>>> {
    match read_file(&f.path) {
        Ok(h) => Ok(Some(h)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Skips lines that aren't a record, and everything after the header of a
/// newer format.
fn read_file<T: DeserializeOwned>(path: &Path) -> io::Result<History<T>> {
    let bytes = fs::read(path)?;
    let mut file = History::default();
    let mut readable = true;
    let mut lines = bytes.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.next() {
        // The last piece has no newline: empty, or still being written.
        if lines.peek().is_none() || line.is_empty() {
            continue;
        }
        if let Ok(header) = serde_json::from_slice::<Header>(line) {
            readable = header.schema <= SCHEMA;
            if readable {
                file.header = Some(header);
            }
        } else if readable {
            match serde_json::from_slice(line) {
                Ok(record) => file.records.push(record),
                Err(_) => file.damaged += 1,
            }
        }
    }
    Ok(file)
}
