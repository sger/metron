//! Reading back what the [`Writer`](super::Writer) wrote.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead};
use std::ops::{ControlFlow, Deref};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::compact::{Kept, Minutes};
use super::hours::Hours;
use super::names::Kind;
use super::record::{minute_of, rebuild};
use super::store::{HistoryFile, list};
use super::stretches::RULES;
use super::{DAY_MS, Header, Hour, MINUTE_MS, Minute, SCHEMA, Sample};

/// A minute shorter than this may have a better version in the samples: the
/// recorder was restarted in it, or is still in it.
const FULL_MINUTE_MS: u64 = 55_000;
/// How much longer a rebuilt minute must be to replace the written one.
const BETTER_BY_MS: u64 = 1_000;

/// How much of each kind to keep in memory, in unpacked bytes: about ten hours
/// of samples and more than a month of hours, which take up to twice that, and
/// nine days of minutes on a busy Mac, which take half. A view of eight days
/// touches nine files, and one that does not fit would be read again each time.
const KEEP_SAMPLES: u64 = 24_000_000;
const KEEP_MINUTES: u64 = 110_000_000;
const KEEP_HOURS: u64 = 16_000_000;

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

/// What decides which version of a minute is the best.
#[derive(Deserialize)]
struct Covered {
    t: u64,
    dt: u64,
}

/// A record in a file that is kept in memory: cheap to pass around.
#[derive(Debug)]
pub(super) struct Shared<T> {
    records: Arc<Vec<T>>,
    index: usize,
}

impl<T> Shared<T> {
    pub(super) fn all(records: &Arc<Vec<T>>) -> impl Iterator<Item = Self> + use<T> {
        let records = Arc::clone(records);
        (0..records.len()).map(move |index| Self {
            records: Arc::clone(&records),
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
    samples: Mutex<Cache<Vec<Sample>>>,
    minutes: Mutex<Cache<Minutes>>,
    hours: Mutex<Cache<Vec<Hour>>>,
    /// Hours made here, because the recorder has none for the day (yet).
    made: Mutex<HashMap<u64, Made>>,
}

/// The hours of a day, and the files they were made from.
#[derive(Debug)]
struct Made {
    from: Vec<(PathBuf, u64, Option<SystemTime>)>,
    header: Option<Header>,
    hours: Arc<Vec<Hour>>,
}

impl Reader {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            samples: Mutex::new(Cache::new(KEEP_SAMPLES)),
            minutes: Mutex::new(Cache::new(KEEP_MINUTES)),
            hours: Mutex::new(Cache::new(KEEP_HOURS)),
            made: Mutex::default(),
        }
    }

    pub fn info(&self) -> io::Result<Info> {
        let files = list(&self.dir)?;
        let first = |f: &HistoryFile| {
            let mut first = None;
            let mut note = |r: Time| {
                first = Some(r.t);
                ControlFlow::Break(())
            };
            each_record(f, |_| true, &mut note).ok()?;
            first
        };
        let last = |f: &HistoryFile| {
            let mut last = None;
            let mut note = |r: Time| {
                last = Some(r.t);
                ControlFlow::Continue(())
            };
            each_record(f, |_| true, &mut note).ok()?;
            last
        };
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
        let found = self.shared_samples(from_ms, to_ms)?;
        Ok(found.map(|s| Sample::clone(&s)))
    }

    /// Minutes that overlap the time from `from_ms` to `to_ms`. A minute the
    /// recorder never finished, such as the current one, is put together
    /// from its samples when those are still there.
    pub fn minutes(&self, from_ms: u64, to_ms: u64) -> io::Result<History<Minute>> {
        Ok(self.shared_minutes(from_ms, to_ms)?.map(|m| m.minute()))
    }

    pub(super) fn files(&self) -> io::Result<Vec<HistoryFile>> {
        list(&self.dir)
    }

    /// One file of samples.
    pub(super) fn samples_in(&self, file: &HistoryFile) -> io::Result<Loaded<Vec<Sample>>> {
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
            Shared::all,
            |s| s.time_ms,
        )
    }

    pub(super) fn shared_minutes(&self, from_ms: u64, to_ms: u64) -> io::Result<History<Kept>> {
        let from_ms = minute_of(from_ms);
        let files = self.files()?;
        let all = {
            let mut cache = lock(&self.minutes);
            read_files(
                &files,
                Kind::Minutes,
                &mut cache,
                from_ms,
                to_ms,
                Kept::each,
                |m| m.figures().time_ms,
            )?
        };
        let (mut header, mut damaged) = (all.header, all.damaged);

        let mut minutes: BTreeMap<u64, Kept> = BTreeMap::new();
        let covered = |m: &Kept| m.figures().covered_ms;
        for m in all.records {
            // After a restart a minute is there twice: keep the longer.
            let time = m.figures().time_ms;
            if covered(&m) >= minutes.get(&time).map_or(0, covered) {
                minutes.insert(time, m);
            }
        }

        let known = |t: u64| minutes.get(&t).map(covered);
        let better = better_minutes(&files, from_ms, to_ms, known)?;
        damaged += better.damaged;
        header = better.header.or(header);
        for m in better.records {
            minutes.insert(m.time_ms, Kept::alone(m));
        }
        Ok(History {
            header,
            records: minutes.into_values().collect(),
            damaged,
        })
    }

    /// The hours of every day that overlaps the time from `from_ms` to
    /// `to_ms`, all of each day.
    pub(super) fn shared_hours(
        &self,
        from_ms: u64,
        to_ms: u64,
    ) -> io::Result<History<Shared<Hour>>> {
        let files = self.files()?;
        let mut all = History::default();
        let days: BTreeSet<u64> = files
            .iter()
            .map(|f| f.start_ms - f.start_ms % DAY_MS)
            .filter(|day| *day < to_ms && day + DAY_MS > from_ms)
            .collect();
        for day in days {
            let (header, hours) = self.hours_of(day, &files)?;
            all.header = header.or(all.header);
            all.records.extend(Shared::all(&hours));
        }
        Ok(all)
    }

    fn hours_of(
        &self,
        day: u64,
        files: &[HistoryFile],
    ) -> io::Result<(Option<Header>, Arc<Vec<Hour>>)> {
        let of_day = |f: &&HistoryFile| f.start_ms - f.start_ms % DAY_MS == day;
        let written = files.iter().filter(of_day);
        if let Some(f) = written.clone().find(|f| f.kind == Kind::Hours)
            && let Some(file) = still_there(lock(&self.hours).load(f))?
            && let Some(header) = file.header
            && header.rules == Some(RULES)
        {
            return Ok((Some(header), file.records));
        }
        let from: Vec<_> = written
            .filter(|f| f.kind != Kind::Hours)
            .map(|f| (f.path.clone(), f.bytes, f.modified))
            .collect();
        if let Some(made) = lock(&self.made).get(&day)
            && made.from == from
        {
            return Ok((made.header.clone(), Arc::clone(&made.hours)));
        }
        let (header, hours) = make_hours(files, day)?;
        let hours = Arc::new(hours);
        let made = Made {
            from,
            header: header.clone(),
            hours: Arc::clone(&hours),
        };
        lock(&self.made).insert(day, made);
        Ok((header, hours))
    }
}

/// The hours of one day. It holds one minute at a time, as the recorder does
/// this too and must stay small.
pub(super) fn make_hours(
    files: &[HistoryFile],
    day: u64,
) -> io::Result<(Option<Header>, Vec<Hour>)> {
    let of_day = || {
        let all = files.iter().filter(|f| f.kind == Kind::Minutes);
        all.filter(|f| f.start_ms == day)
    };
    // First which minutes there are, and the longest version of each.
    let mut best: BTreeMap<u64, u64> = BTreeMap::new();
    let (mut header, mut last, mut is_sorted) = (None, 0, true);
    for f in of_day() {
        let mut note = |c: Covered| {
            is_sorted &= c.t >= last;
            last = c.t;
            let known = best.entry(c.t).or_default();
            *known = c.dt.max(*known);
            ControlFlow::Continue(())
        };
        let read = each_record(f, |_| true, &mut note);
        header = still_there(read)?.and_then(|r| r.header).or(header);
    }
    let better = better_minutes(files, day, day + DAY_MS, |t| best.get(&t).copied())?;
    let header = header.or(better.header);
    let mut better: BTreeMap<u64, Minute> =
        better.records.into_iter().map(|m| (m.time_ms, m)).collect();
    for time in better.keys() {
        best.remove(time);
    }

    let mut hours = Hours::new(header.as_ref().and_then(|h| h.cores));
    if !is_sorted {
        // The clock was set back, which is rare: take all of it at once.
        for f in of_day() {
            let mut note = |m: Minute| {
                if best.get(&m.time_ms) == Some(&m.covered_ms) {
                    best.remove(&m.time_ms);
                    better.insert(m.time_ms, m);
                }
                ControlFlow::Continue(())
            };
            still_there(each_record(f, |_| true, &mut note))?;
        }
    }
    for f in of_day().filter(|_| is_sorted) {
        let mut note = |m: Minute| {
            if best.get(&m.time_ms) == Some(&m.covered_ms) {
                best.remove(&m.time_ms);
                while let Some(first) = better.first_entry()
                    && *first.key() < m.time_ms
                {
                    hours.add(&first.remove());
                }
                hours.add(&m);
            }
            ControlFlow::Continue(())
        };
        still_there(each_record(f, |_| true, &mut note))?;
    }
    for m in better.into_values() {
        hours.add(&m);
    }
    Ok((header, hours.finish()))
}

/// Minutes that the recorder never finished, put together from their samples
/// where those know more than what it wrote. `known` is how much of a minute
/// that covers.
fn better_minutes(
    files: &[HistoryFile],
    from_ms: u64,
    to_ms: u64,
    known: impl Fn(u64) -> Option<u64>,
) -> io::Result<History<Minute>> {
    let mut found = History::default();
    for f in files.iter().filter(|f| f.kind == Kind::Samples) {
        let wanted: BTreeSet<u64> = (f.start_ms..f.end_ms())
            .step_by(MINUTE_MS as usize)
            .filter(|t| (from_ms..to_ms).contains(t))
            .filter(|&t| known(t).is_none_or(|covered| covered < FULL_MINUTE_MS))
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let read = read_lines::<Sample>(f, |t| wanted.contains(&minute_of(t)));
        let Some((mut samples, _)) = still_there(read)? else {
            continue;
        };
        found.damaged += samples.damaged;
        found.header = samples.header.or(found.header);
        samples.records.sort_by_key(|s| s.time_ms);
        for group in samples
            .records
            .chunk_by(|a, b| minute_of(a.time_ms) == minute_of(b.time_ms))
        {
            let start = minute_of(group[0].time_ms);
            let enough = known(start).map_or(0, |covered| covered + BETTER_BY_MS);
            if wanted.contains(&start)
                && let Some(m) = rebuild(group)
                && m.covered_ms > enough
            {
                found.records.push(m);
            }
        }
    }
    Ok(found)
}

impl<T> History<T> {
    fn map<U>(self, f: impl FnMut(T) -> U) -> History<U> {
        History {
            header: self.header,
            records: self.records.into_iter().map(f).collect(),
            damaged: self.damaged,
        }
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
    pub(super) records: Arc<T>,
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
    /// Unpacked.
    size: u64,
    used: u64,
    file: Loaded<T>,
}

impl<T> Cache<T> {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: HashMap::new(),
            max_bytes,
            clock: 0,
        }
    }

    fn load<R>(&mut self, f: &HistoryFile) -> io::Result<Loaded<T>>
    where
        R: DeserializeOwned,
        T: From<Vec<R>>,
    {
        self.clock += 1;
        if let Some(e) = self.entries.get_mut(&f.path)
            && (e.bytes, e.modified) == (f.bytes, f.modified)
        {
            e.used = self.clock;
            return Ok(e.file.clone());
        }
        let (read, size) = read_file::<R>(f)?;
        let file = Loaded {
            header: read.header,
            records: Arc::new(read.records.into()),
            damaged: read.damaged,
        };
        let entry = Entry {
            bytes: f.bytes,
            modified: f.modified,
            size,
            used: self.clock,
            file: file.clone(),
        };
        self.entries.insert(f.path.clone(), entry);
        while self.entries.values().map(|e| e.size).sum::<u64>() > self.max_bytes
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
fn read_files<T, R, U>(
    files: &[HistoryFile],
    kind: Kind,
    cache: &mut Cache<T>,
    from_ms: u64,
    to_ms: u64,
    each: impl Fn(&Arc<T>) -> U,
    time: impl Fn(&U::Item) -> u64,
) -> io::Result<History<U::Item>>
where
    R: DeserializeOwned,
    T: From<Vec<R>>,
    U: IntoIterator,
{
    let mut all = History::default();
    for f in files.iter().filter(|f| f.kind == kind) {
        if f.start_ms >= to_ms || f.end_ms() <= from_ms {
            continue;
        }
        if let Some(part) = still_there(cache.load(f))? {
            all.header = part.header.or(all.header);
            all.damaged += part.damaged;
            let records = each(&part.records).into_iter();
            all.records
                .extend(records.filter(|r| (from_ms..to_ms).contains(&time(r))));
        }
    }
    // Already in order unless the clock was set back.
    all.records.sort_by_key(|r| time(r));
    // A file that is being replaced by its compressed version can be read
    // twice. Minutes have a rule of their own for this.
    if kind == Kind::Samples {
        all.records.dedup_by_key(|r| time(r));
    }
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

/// All records of a file and its unpacked size.
fn read_file<T: DeserializeOwned>(file: &HistoryFile) -> io::Result<(History<T>, u64)> {
    read_lines(file, |_| true)
}

fn read_lines<T: DeserializeOwned>(
    file: &HistoryFile,
    wanted: impl Fn(u64) -> bool,
) -> io::Result<(History<T>, u64)> {
    let mut records = Vec::new();
    let mut keep = |r| {
        records.push(r);
        ControlFlow::Continue(())
    };
    let done = each_record(file, wanted, &mut keep)?;
    let history = History {
        header: done.header,
        records,
        damaged: done.damaged,
    };
    Ok((history, done.size))
}

/// What reading a file told besides its records.
#[derive(Default)]
struct Done {
    header: Option<Header>,
    damaged: usize,
    size: u64,
}

/// Hands over one record after the other until it is told to stop. Skips
/// lines that aren't a record, everything after the header of a newer format,
/// and records whose time isn't `wanted` (without parsing those).
fn each_record<T: DeserializeOwned>(
    file: &HistoryFile,
    wanted: impl Fn(u64) -> bool,
    each: &mut impl FnMut(T) -> ControlFlow<()>,
) -> io::Result<Done> {
    let mut from = file.open()?;
    let mut done = Done::default();
    let mut readable = true;
    let mut line = Vec::new();
    loop {
        line.clear();
        match from.read_until(b'\n', &mut line) {
            Ok(read) => done.size += read as u64,
            // A damaged compressed file: what came before it is still good.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
            {
                done.damaged += 1;
                return Ok(done);
            }
            Err(e) => return Err(e),
        }
        // The last piece has no newline: empty, or still being written.
        if line.pop() != Some(b'\n') {
            return Ok(done);
        }
        if line.is_empty() {
            continue;
        }
        let time = leading_time(&line);
        if time.is_none()
            && let Ok(header) = serde_json::from_slice::<Header>(&line)
        {
            readable = header.schema <= SCHEMA;
            if readable {
                done.header = Some(header);
            }
        } else if readable && time.is_none_or(&wanted) {
            match serde_json::from_slice(&line) {
                Ok(record) => {
                    if each(record).is_break() {
                        return Ok(done);
                    }
                }
                Err(_) => done.damaged += 1,
            }
        }
    }
}

/// The time of a line that starts the way Metron writes records.
fn leading_time(line: &[u8]) -> Option<u64> {
    let digits = line.strip_prefix(br#"{"t":"#)?;
    let end = digits.iter().position(|b| !b.is_ascii_digit())?;
    std::str::from_utf8(&digits[..end]).ok()?.parse().ok()
}
