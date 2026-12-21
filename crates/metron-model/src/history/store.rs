//! Writing: files, rotation, limits and the lock.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use super::names::{self, Kind};
use super::{DAY_MS, Header, MINUTE_MS, Records};

/// Held by the one recorder that may write to a folder. Its content is up to
/// the recorder (the agent keeps its status there).
pub const LOCK_FILE: &str = "agent.lock";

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
    pub max_age_ms: u64,
    pub max_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_age_ms: 7 * DAY_MS,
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
        let Some((kind, start_ms)) = entry.file_name().to_str().and_then(names::parse) else {
            continue;
        };
        // Gone since it was listed, or not a file: not ours to handle.
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            files.push(HistoryFile {
                kind,
                start_ms,
                bytes: meta.len(),
                modified: meta.modified().ok(),
                path: entry.path(),
            });
        }
    }
    files.sort_by_key(|f| (f.start_ms, f.kind));
    Ok(files)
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
        Ok(())
    }

    /// The open file for `time_ms`, moving on to a new one when needed.
    fn file(&mut self, kind: Kind, time_ms: u64) -> io::Result<&mut File> {
        let path = self.dir.join(kind.file_name(time_ms));
        let slot = match kind {
            Kind::Samples => &mut self.samples,
            Kind::Minutes => &mut self.minutes,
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
            let expired = f.start_ms + f.kind.span_ms() + self.limits.max_age_ms <= now_ms;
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
}

/// One record, one line, one `write` call.
fn append(file: &mut File, record: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    file.write_all(&line)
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
