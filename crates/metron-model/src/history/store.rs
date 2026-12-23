//! Writing: files, rotation, limits and the lock.

use std::collections::HashSet;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use super::gzip::{self, Decoder, Sum};
use super::names::{self, Kind};
use super::read::make_hours;
use super::stretches::RULES;
use super::{DAY_MS, Header, MINUTE_MS, Records};

/// Held by the one recorder that may write to a folder. Its content is up to
/// the recorder (the agent keeps its status there).
pub const LOCK_FILE: &str = "agent.lock";

/// How much of a file is read at once.
const PIECE: usize = 64 * 1024;

/// After a write error, wait this long before trying again.
const RETRY_MS: u64 = MINUTE_MS;

// `open` flags from <fcntl.h>, the same on every macOS version. Locking
// while opening needs no `unsafe`, unlike `flock`.
const O_NONBLOCK: i32 = 0x0004;
const O_SHLOCK: i32 = 0x0010;
const O_EXLOCK: i32 = 0x0020;

/// History older or larger than this is deleted, oldest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// For the samples, which take most of the space.
    pub samples_ms: u64,
    /// For minutes and hours.
    pub minutes_ms: u64,
    pub max_bytes: u64,
}

impl Limits {
    fn age_ms(&self, kind: Kind) -> u64 {
        match kind {
            Kind::Samples => self.samples_ms,
            Kind::Minutes | Kind::Hours => self.minutes_ms,
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            samples_ms: 7 * DAY_MS,
            minutes_ms: 30 * DAY_MS,
            max_bytes: 500_000_000,
        }
    }
}

/// Take the folder's lock, creating the folder if needed. `None` when another
/// recorder has it. The lock lasts as long as the file stays open, so it
/// can't outlive a crash.
pub fn lock(dir: &Path) -> io::Result<Option<File>> {
    create_dir(dir)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_EXLOCK | O_NONBLOCK)
        .open(dir.join(LOCK_FILE));
    match file {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether a recorder holds the folder's lock. Changes nothing, but holds a
/// shared lock for an instant, so whoever starts at that moment must try
/// [`lock`] again.
pub fn is_locked(dir: &Path) -> bool {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_SHLOCK | O_NONBLOCK)
        .open(dir.join(LOCK_FILE))
        .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
}

fn create_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// Deletes every history file in `dir` and the folder itself if nothing else
/// is in it. Fails with `WouldBlock` while a recorder is running.
pub fn delete_history(dir: &Path) -> io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let Some(_lock) = lock(dir)? else {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "a recorder is still writing to it",
        ));
    };
    for file in list(dir)? {
        fs::remove_file(file.path)?;
    }
    remove_drafts(dir)?;
    fs::remove_file(dir.join(LOCK_FILE))?;
    match fs::remove_dir(dir) {
        // Something that isn't Metron's: leave it alone.
        Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        done => done,
    }
}

/// One of Metron's files.
#[derive(Debug)]
pub(super) struct HistoryFile {
    pub(super) kind: Kind,
    pub(super) start_ms: u64,
    pub(super) is_packed: bool,
    pub(super) bytes: u64,
    pub(super) modified: Option<SystemTime>,
    pub(super) path: PathBuf,
}

/// Metron's files in `dir`, oldest first. Anything else is ignored; a folder
/// that doesn't exist is empty.
pub(super) fn list(dir: &Path) -> io::Result<Vec<HistoryFile>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Some((kind, start_ms, is_packed)) = entry.file_name().to_str().and_then(names::parse)
        else {
            continue;
        };
        // Gone since it was listed, or not a file: not ours to handle.
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            files.push(HistoryFile {
                kind,
                start_ms,
                is_packed,
                bytes: meta.len(),
                modified: meta.modified().ok(),
                path: entry.path(),
            });
        }
    }
    // After the clock was set back an hour can have both: the compressed one
    // is older.
    files.sort_by_key(|f| (f.start_ms, f.kind, !f.is_packed));
    Ok(files)
}

impl HistoryFile {
    pub(super) fn end_ms(&self) -> u64 {
        self.start_ms + self.kind.span_ms()
    }

    /// Its content, unpacked.
    pub(super) fn open(&self) -> io::Result<Box<dyn BufRead>> {
        match File::open(&self.path) {
            Ok(file) => Ok(content(file, self.is_packed)),
            // The recorder compressed it since it was listed.
            Err(e) if e.kind() == io::ErrorKind::NotFound && !self.is_packed => {
                Ok(content(File::open(names::packed(&self.path))?, true))
            }
            Err(e) => Err(e),
        }
    }
}

fn content(file: File, is_packed: bool) -> Box<dyn BufRead> {
    let file = BufReader::with_capacity(PIECE, file);
    if is_packed {
        Box::new(BufReader::with_capacity(PIECE, Decoder::new(file)))
    } else {
        Box::new(file)
    }
}

/// What a crash left of files that were being compressed.
fn remove_drafts(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(names::is_draft) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Writes a private file next to where it belongs and then renames it, so
/// nobody ever sees half of it.
fn replace(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    check: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let draft = names::draft(path);
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&draft)?;
        write(&mut file)?;
        // On the disk before anything it replaces is deleted.
        file.sync_all()?;
        check(&draft)?;
        fs::rename(&draft, names::packed(path))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&draft);
    }
    written
}

/// Compresses a finished file. A crash at any point leaves all of its records
/// readable: it is only deleted after what replaces it was read back.
pub(super) fn pack(path: &Path) -> io::Result<()> {
    let packed = names::packed(path);
    let earlier = match File::open(&packed) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if let Some(mut file) = earlier.as_ref()
        && last_sum(&mut file)? == Sum::of(File::open(path)?)?
    {
        // A crash came between the last two steps.
        return fs::remove_file(path);
    }
    let mut sum = Sum::default();
    replace(
        path,
        |draft| {
            // The clock was set back: these records belong to the same time.
            if let Some(mut file) = earlier {
                file.seek(SeekFrom::Start(0))?;
                io::copy(&mut file, draft)?;
            }
            let mut to = BufWriter::new(draft);
            sum = gzip::compress(&mut File::open(path)?, &mut to)?;
            to.flush()
        },
        |draft| {
            // Reading it compares every member with its checksum.
            let mut file = File::open(draft)?;
            io::copy(&mut content(file.try_clone()?, true), &mut io::sink())?;
            if last_sum(&mut file)? == Sum::of(File::open(path)?)? {
                Ok(())
            } else {
                Err(io::Error::other("it changed while it was compressed"))
            }
        },
    )?;
    fs::remove_file(path)
}

/// What the last member of a gzip file unpacks to.
fn last_sum(file: &mut (impl Read + Seek)) -> io::Result<Sum> {
    let mut trailer = [0; gzip::TRAILER];
    file.seek(SeekFrom::End(-(gzip::TRAILER as i64)))?;
    file.read_exact(&mut trailer)?;
    Ok(Sum::from_trailer(trailer))
}

/// Lines as a compressed file: `path` with `.gz` at the end.
pub(super) fn write_packed(path: &Path, lines: &[u8]) -> io::Result<()> {
    replace(
        path,
        |draft| gzip::compress(&mut &lines[..], draft).map(|_| ()),
        |_| Ok(()),
    )
}

#[derive(Debug)]
struct Open {
    path: PathBuf,
    file: File,
}

/// Appends records to the files they belong in.
///
/// It never fails for good: after an error it stops writing, tries again a
/// minute later and keeps the reason in [`error`](Self::error).
#[derive(Debug)]
pub struct Writer {
    dir: PathBuf,
    header: Header,
    limits: Limits,
    samples: Option<Open>,
    minutes: Option<Open>,
    error: Option<String>,
    failed_at_ms: u64,
    has_tidied: bool,
    /// Finished files that couldn't be tidied. They get another chance every
    /// hour, as a disk may be full only for a while.
    given_up: Vec<PathBuf>,
    /// The days whose hours are known to be there.
    has_hours: HashSet<u64>,
}

/// What a finished file needs.
#[derive(Clone, Copy)]
enum Work {
    Pack,
    /// The hours of its day.
    Hours,
}

impl Writer {
    pub fn new(dir: &Path, header: Header, limits: Limits) -> Self {
        Self {
            dir: dir.to_owned(),
            header,
            limits,
            samples: None,
            minutes: None,
            error: None,
            failed_at_ms: 0,
            has_tidied: false,
            given_up: Vec::new(),
            has_hours: HashSet::new(),
        }
    }

    /// Why nothing is being written right now.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn write(&mut self, records: &Records) {
        let now = records.sample.time_ms;
        // `abs_diff`, so a clock set back doesn't stretch the pause.
        if self.error.is_some() && now.abs_diff(self.failed_at_ms) < RETRY_MS {
            return;
        }
        match self.try_write(records) {
            Ok(()) => self.error = None,
            Err(e) => {
                self.error = Some(e.to_string());
                self.failed_at_ms = now;
                // Reopening repairs a line that was cut short.
                self.samples = None;
                self.minutes = None;
            }
        }
    }

    fn try_write(&mut self, records: &Records) -> io::Result<()> {
        let time = records.sample.time_ms;
        if let Some(minute) = &records.minute {
            // The user may have deleted the files under us.
            for open in [&mut self.samples, &mut self.minutes] {
                open.take_if(|o| !o.path.exists());
            }
            let file = self.file(Kind::Minutes, minute.time_ms)?;
            append(file, minute)?;
        }
        let new_file = self
            .samples
            .as_ref()
            .is_none_or(|o| o.path != self.dir.join(Kind::Samples.file_name(time)));
        append(self.file(Kind::Samples, time)?, &records.sample)?;
        if new_file || records.minute.is_some() {
            self.trim(time)?;
        }
        if new_file {
            self.given_up.clear();
        }
        if records.minute.is_some() {
            self.tidy(time);
        }
        Ok(())
    }

    /// The open file for `time_ms`, moving on to a new one when needed.
    fn file(&mut self, kind: Kind, time_ms: u64) -> io::Result<&mut File> {
        let path = self.dir.join(kind.file_name(time_ms));
        let slot = if kind == Kind::Samples {
            &mut self.samples
        } else {
            &mut self.minutes
        };
        slot.take_if(|open| open.path != path);
        if slot.is_none() {
            create_dir(&self.dir)?;
            let mut file = OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(&path)?;
            end_last_line(&mut file)?;
            append(&mut file, &self.header)?;
            *slot = Some(Open { path, file });
        }
        Ok(&mut slot.as_mut().expect("opened above").file)
    }

    fn in_use(&self, path: &Path) -> bool {
        let open = [&self.samples, &self.minutes];
        open.into_iter().flatten().any(|o| o.path == path)
    }

    /// Delete what is too old, then the oldest samples, then the oldest
    /// minutes, until everything fits. The files in use always stay.
    fn trim(&self, now_ms: u64) -> io::Result<()> {
        let mut files = list(&self.dir)?;
        files.retain(|f| {
            let expired = f.end_ms() + self.limits.age_ms(f.kind) <= now_ms;
            !(expired && !self.in_use(&f.path) && fs::remove_file(&f.path).is_ok())
        });
        let mut bytes: u64 = files.iter().map(|f| f.bytes).sum();
        files.sort_by_key(|f| (f.kind, f.start_ms));
        for f in files {
            if bytes <= self.limits.max_bytes {
                break;
            }
            if !self.in_use(&f.path) && fs::remove_file(&f.path).is_ok() {
                bytes -= f.bytes;
            }
        }
        Ok(())
    }

    /// Does one piece of work on finished files. It is called once a minute,
    /// so that a history from before 0.4.0 changes over without anyone
    /// noticing. What fails is left as it is: the records in it are fine.
    fn tidy(&mut self, now_ms: u64) {
        if !self.has_tidied {
            self.has_tidied = true;
            let _ = remove_drafts(&self.dir);
        }
        let Ok(files) = list(&self.dir) else { return };
        let Some((file, work)) = self.next_work(&files, now_ms) else {
            return;
        };
        let done = match work {
            Work::Pack => {
                // The hours would lack what is about to join older minutes.
                if file.kind == Kind::Minutes {
                    self.has_hours.remove(&file.start_ms);
                    let _ = fs::remove_file(self.hours_path(file.start_ms));
                }
                pack(&file.path)
            }
            Work::Hours => self.write_hours(&files, file.start_ms),
        };
        match (done, work) {
            (Ok(()), Work::Hours) => {
                self.has_hours.insert(file.start_ms);
            }
            (Ok(()), Work::Pack) => {}
            (Err(_), _) => self.given_up.push(file.path.clone()),
        }
    }

    /// Files are compressed first, then days get their hours, oldest first.
    fn next_work<'a>(
        &mut self,
        files: &'a [HistoryFile],
        now_ms: u64,
    ) -> Option<(&'a HistoryFile, Work)> {
        let finished: Vec<_> = files
            .iter()
            .filter(|f| f.end_ms() <= now_ms && !self.in_use(&f.path))
            .filter(|f| !self.given_up.contains(&f.path))
            .collect();
        if let Some(f) = finished.iter().find(|f| !f.is_packed) {
            return Some((f, Work::Pack));
        }
        finished.into_iter().find_map(|f| {
            if f.kind != Kind::Minutes || self.has_hours.contains(&f.start_ms) {
                return None;
            }
            let hours = files
                .iter()
                .find(|h| h.kind == Kind::Hours && h.start_ms == f.start_ms);
            if hours.and_then(header_of).and_then(|h| h.rules) == Some(RULES) {
                self.has_hours.insert(f.start_ms);
                return None;
            }
            Some((f, Work::Hours))
        })
    }

    /// Without `.gz`.
    fn hours_name(&self, day: u64) -> PathBuf {
        self.dir.join(Kind::Hours.file_name(day))
    }

    fn hours_path(&self, day: u64) -> PathBuf {
        names::packed(&self.hours_name(day))
    }

    fn write_hours(&self, files: &[HistoryFile], day: u64) -> io::Result<()> {
        let (header, hours) = make_hours(files, day)?;
        let header = Header {
            rules: Some(RULES),
            ..header.unwrap_or_else(|| self.header.clone())
        };
        let mut lines = line(&header)?;
        for hour in &hours {
            lines.extend(line(hour)?);
        }
        write_packed(&self.hours_name(day), &lines)
    }
}

fn header_of(file: &HistoryFile) -> Option<Header> {
    let mut first = Vec::new();
    file.open().ok()?.read_until(b'\n', &mut first).ok()?;
    serde_json::from_slice(&first).ok()
}

fn line(record: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    Ok(line)
}

/// One record, one line, one `write` call.
fn append(file: &mut File, record: &impl Serialize) -> io::Result<()> {
    file.write_all(&line(record)?)
}

/// A crash or full disk may have cut the last line short: start a new one, so
/// only that record is lost.
fn end_last_line(file: &mut File) -> io::Result<()> {
    if file.seek(SeekFrom::End(0))? == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    if last != *b"\n" {
        file.write_all(b"\n")?;
    }
    Ok(())
}
