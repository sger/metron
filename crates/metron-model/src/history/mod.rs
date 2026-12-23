//! History on disk: what the background recorder writes and the app reads.
//!
//! A [`Recorder`] turns each snapshot into a [`Sample`] and, once a minute, a
//! [`Minute`]. A [`Writer`] appends them as NDJSON to two sets of files:
//!
//! - `samples-2026-12-21T10.ndjson`: every sample of one UTC hour;
//! - `minutes-2026-12-21.ndjson`: every minute of one UTC day.
//!
//! Once such a file is finished it is compressed (`.ndjson.gz`), and a
//! finished day also gets `hours-2026-12-21.ndjson.gz`, made from its minutes.
//!
//! The first line of a file (and the first one after each restart) is a
//! [`Header`]. A [`Reader`] skips lines it can't read, so a file cut short by
//! a crash or a full disk costs one record.
//!
//! This is the only module of the crate that touches files. It takes the time
//! from the records, never from the clock.

mod away;
mod compact;
mod csv;
mod gzip;
mod hours;
mod lines;
mod names;
mod read;
mod record;
mod store;
mod stretches;
mod timeline;

pub use away::{Away, AwayFinder, AwayKind, away_before};
pub use hours::Hour;
pub use lines::{Figure, LinePoint, ProcessLine};
pub use read::{History, Info, Reader};
pub use record::{
    Battery, DiskTraffic, Header, MIN_CPU_PCT, Mean, Memory, Minute, MinuteProcess, MinuteTier,
    Recorder, Records, SCHEMA, Sample, SampleProcess, StoredEvent, TOP_OTHERS, TOP_PROCESSES,
    TierLoad, Traffic, Watts,
};
pub use store::{LOCK_FILE, Limits, Writer, delete_history, is_locked, lock};
pub use stretches::{Behind, Stretch, StretchKind};
pub use timeline::{Gap, Moment, Timeline, Totals, View, ViewPoint};

/// Time that no record covers is a gap when it is longer than this: the Mac
/// slept, or nothing was recording.
pub const GAP_MS: u64 = 10_000;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;
