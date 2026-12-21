//! Reading back what the [`Writer`](super::Writer) wrote.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::names::Kind;
use super::record::{minute_of, rebuild};
use super::store::{HistoryFile, list};
use super::{Header, MINUTE_MS, Minute, SCHEMA, Sample};

/// A minute shorter than this may have a better version in the samples: the
/// recorder was restarted in it, or is still in it.
const FULL_MINUTE_MS: u64 = 55_000;
/// How much longer a rebuilt minute must be to replace the written one.
const BETTER_BY_MS: u64 = 1_000;

/// How much of each kind to keep in memory, in bytes on disk (they take up
/// to twice that): about ten hours of samples, a week of minutes.
const KEEP_SAMPLES: u64 = 24_000_000;
const KEEP_MINUTES: u64 = 48_000_000;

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

/// A record in a file that is kept in memory: cheap to pass around.
#[derive(Debug)]
pub(super) struct Shared<T> {
    records: Arc<Vec<T>>,
    index: usize,
}

impl<T> Shared<T> {
    pub(super) fn all(records: &Arc<Vec<T>>) -> impl Iterator<Item = Self> {
        (0..records.len()).map(|index| Self {
            records: Arc::clone(records),
            index,
        })
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.records[self.index]
    }
}

/// Reads one history folder. Files it has read stay in memory, up to a
/// limit, and are read again once they change.
#[derive(Debug)]
pub struct Reader {
    dir: PathBuf,
    samples: Mutex<Cache<Sample>>,
    minutes: Mutex<Cache<Minute>>,
}

impl Reader {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            samples: Mutex::new(Cache::new(KEEP_SAMPLES)),
            minutes: Mutex::new(Cache::new(KEEP_MINUTES)),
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
        Ok(owned(self.shared_samples(from_ms, to_ms)?))
    }

    /// Minutes that overlap the time from `from_ms` to `to_ms`. A minute the
    /// recorder never finished, such as the current one, is put together
    /// from its samples when those are still there.
    pub fn minutes(&self, from_ms: u64, to_ms: u64) -> io::Result<History<Minute>> {
        Ok(owned(self.shared_minutes(from_ms, to_ms)?))
    }

    pub(super) fn files(&self) -> io::Result<Vec<HistoryFile>> {
        list(&self.dir)
    }

    /// One file of samples.
    pub(super) fn samples_in(&self, file: &HistoryFile) -> io::Result<Loaded<Sample>> {
        lock(&self.samples).load(file)
    }

    pub(super) fn shared_samples(
        &self,
        from_ms: u64,
        to_ms: u64,
    ) -> io::Result<History<Shared<Sample>>> {
        let mut cache = lock(&self.samples);
        read_files(
            &self.files()?,
            Kind::Samples,
            &mut cache,
            from_ms,
            to_ms,
            |s| s.time_ms,
        )
    }

    pub(super) fn shared_minutes(
        &self,
        from_ms: u64,
        to_ms: u64,
    ) -> io::Result<History<Shared<Minute>>> {
        let from_ms = minute_of(from_ms);
        let files = self.files()?;
        let all = {
            let mut cache = lock(&self.minutes);
            read_files(&files, Kind::Minutes, &mut cache, from_ms, to_ms, |m| {
                m.time_ms
            })?
        };
        let (mut header, mut damaged) = (all.header, all.damaged);

        let mut minutes: BTreeMap<u64, Shared<Minute>> = BTreeMap::new();
        for m in all.records {
            // After a restart a minute is there twice: keep the longer.
            let known = minutes.get(&m.time_ms).map_or(0, |k| k.covered_ms);
            if m.covered_ms >= known {
                minutes.insert(m.time_ms, m);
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
            let read = read_lines::<Sample>(&f.path, |t| wanted.contains(&minute_of(t)));
            let Some(mut samples) = still_there(read)? else {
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
                    let alone = Shared {
                        records: Arc::new(vec![m]),
                        index: 0,
                    };
                    minutes.insert(start, alone);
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

fn owned<T: Clone>(shared: History<Shared<T>>) -> History<T> {
    History {
        header: shared.header,
        records: shared.records.iter().map(|r| T::clone(r)).collect(),
        damaged: shared.damaged,
    }
}

fn lock<T>(cache: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A panic elsewhere can't leave a cache half written.
    cache.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A file's content, shared with the cache.
#[derive(Debug)]
pub(super) struct Loaded<T> {
    header: Option<Header>,
    pub(super) records: Arc<Vec<T>>,
    damaged: usize,
}

impl<T> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        Self {
            header: self.header.clone(),
            records: Arc::clone(&self.records),
            damaged: self.damaged,
        }
    }
}

/// Files kept in memory, least recently used first out.
#[derive(Debug)]
struct Cache<T> {
    entries: HashMap<PathBuf, Entry<T>>,
    max_bytes: u64,
    /// Counts uses, to tell which entry is the oldest.
    clock: u64,
}

#[derive(Debug)]
struct Entry<T> {
    bytes: u64,
    modified: Option<SystemTime>,
    used: u64,
    file: Loaded<T>,
}

impl<T: DeserializeOwned> Cache<T> {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: HashMap::new(),
            max_bytes,
            clock: 0,
        }
    }

    fn load(&mut self, f: &HistoryFile) -> io::Result<Loaded<T>> {
        self.clock += 1;
        if let Some(e) = self.entries.get_mut(&f.path)
            && (e.bytes, e.modified) == (f.bytes, f.modified)
        {
            e.used = self.clock;
            return Ok(e.file.clone());
        }
        let read = read_file(&f.path)?;
        let file = Loaded {
            header: read.header,
            records: Arc::new(read.records),
            damaged: read.damaged,
        };
        let entry = Entry {
            bytes: f.bytes,
            modified: f.modified,
            used: self.clock,
            file: file.clone(),
        };
        self.entries.insert(f.path.clone(), entry);
        while self.entries.values().map(|e| e.bytes).sum::<u64>() > self.max_bytes
            && self.entries.len() > 1
        {
            let oldest = self.entries.iter().min_by_key(|(_, e)| e.used);
            let oldest = oldest.map(|(path, _)| path.clone()).expect("not empty");
            self.entries.remove(&oldest);
        }
        Ok(file)
    }
}

/// Every record of one kind in the range, as one sorted list.
fn read_files<T: DeserializeOwned>(
    files: &[HistoryFile],
    kind: Kind,
    cache: &mut Cache<T>,
    from_ms: u64,
    to_ms: u64,
    time: impl Fn(&T) -> u64,
) -> io::Result<History<Shared<T>>> {
    let mut all = History::default();
    for f in files.iter().filter(|f| f.kind == kind) {
        if f.start_ms >= to_ms || f.start_ms + kind.span_ms() <= from_ms {
            continue;
        }
        if let Some(part) = still_there(cache.load(f))? {
            all.header = part.header.or(all.header);
            all.damaged += part.damaged;
            all.records
                .extend(Shared::all(&part.records).filter(|r| (from_ms..to_ms).contains(&time(r))));
        }
    }
    // Already in order unless the clock was set back.
    all.records.sort_by_key(|r| time(r));
    Ok(all)
}

/// `None` when the recorder deleted the file since it was listed.
pub(super) fn still_there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(h) => Ok(Some(h)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn read_file<T: DeserializeOwned>(path: &Path) -> io::Result<History<T>> {
    read_lines(path, |_| true)
}

/// Skips lines that aren't a record, everything after the header of a newer
/// format, and records whose time isn't `wanted` (without parsing those).
fn read_lines<T: DeserializeOwned>(
    path: &Path,
    wanted: impl Fn(u64) -> bool,
) -> io::Result<History<T>> {
    let bytes = fs::read(path)?;
    let mut file = History::default();
    let mut readable = true;
    let mut lines = bytes.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.next() {
        // The last piece has no newline: empty, or still being written.
        if lines.peek().is_none() || line.is_empty() {
            continue;
        }
        let time = leading_time(line);
        if time.is_none()
            && let Ok(header) = serde_json::from_slice::<Header>(line)
        {
            readable = header.schema <= SCHEMA;
            if readable {
                file.header = Some(header);
            }
        } else if readable && time.is_none_or(&wanted) {
            match serde_json::from_slice(line) {
                Ok(record) => file.records.push(record),
                Err(_) => file.damaged += 1,
            }
        }
    }
    Ok(file)
}

/// The time of a line that starts the way Metron writes records.
fn leading_time(line: &[u8]) -> Option<u64> {
    let digits = line.strip_prefix(br#"{"t":"#)?;
    let end = digits.iter().position(|b| !b.is_ascii_digit())?;
    std::str::from_utf8(&digits[..end]).ok()?.parse().ok()
}
