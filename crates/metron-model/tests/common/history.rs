//! A history folder that deletes itself, and ticks to fill it with.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use metron_model::history::{Header, Limits, Reader, Recorder, Records, Writer};
use metron_sampler::{ProcessRow, Snapshot, TierInfo};

use super::{row, snapshot, started};

/// 2026-12-21 10:00:00 UTC, in seconds.
pub const TEN: u64 = 1_797_847_200;
pub const HOUR: u64 = 3600;
pub const DAY: u64 = 24 * HOUR;

/// A folder of its own, deleted at the end.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("metron-history-{}-{n}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    pub fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    pub fn append(&self, name: &str, bytes: &[u8]) {
        let path = self.0.join(name);
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    pub fn reader(&self) -> Reader {
        Reader::new(&self.0)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn header() -> Header {
    Header::new("0.2.0", "Test", vec!["Super".into(), "Performance".into()])
}

pub fn writer(dir: &Path) -> Writer {
    Writer::new(dir, header(), Limits::default())
}

/// A two-second tick.
pub fn tick(second: u64, processes: Vec<ProcessRow>) -> Snapshot {
    Snapshot {
        interval_ms: 2000.0,
        ..snapshot(second, processes)
    }
}

/// `cargo` at `cpu` % and a restricted process.
pub fn busy(second: u64, cpu: f64) -> Snapshot {
    let mut s = tick(
        second,
        vec![started(7, "cargo", cpu, 5), row(1, "launchd", None)],
    );
    s.cpu_total_pct = cpu / 10.0;
    s.tiers = vec![TierInfo {
        index: 0,
        name: "Super".into(),
        core_count: 5,
        cluster_ids: vec![2],
        load_pct: cpu / 5.0,
        freq_mhz: Some(4000),
        active_pct: None,
        max_freq_mhz: None,
        capacity_pct: Some(cpu / 6.0),
    }];
    s
}

/// Records one tick every two seconds from `from` until before `to`.
pub fn record(recorder: &mut Recorder, writer: &mut Writer, from: u64, to: u64) -> Vec<Records> {
    let ticks = (from..to).step_by(2);
    ticks
        .map(|t| {
            let records = recorder.ingest(&busy(t, 50.0), None);
            writer.write(&records);
            records
        })
        .collect()
}

pub fn ms(second: u64) -> u64 {
    second * 1000
}
