//! CSV session recording: one wide row per tick for the system, and an
//! optional long-format file with one row per busy process per tick.
//!
//! Columns are fixed by the first snapshot and never change within a file.
//! A value that isn't available is written as an empty cell.

use std::fmt::Write as _;
use std::io::{self, Write};

use crate::snapshot::{ProcessRow, Snapshot};

/// Wide per-tick system CSV.
pub struct SystemCsv<W: Write> {
    out: W,
    start_ms: u64,
    /// Column names from the first snapshot, used to keep rows aligned.
    tiers: Vec<String>,
    clusters: Vec<u32>,
    cores: usize,
}

impl<W: Write> SystemCsv<W> {
    /// Write the header for the shape of `first` (its tiers, clusters and
    /// cores). `start_ms` is the session start (wall clock, Unix ms) that
    /// `elapsed_s` counts from.
    pub fn new(mut out: W, first: &Snapshot, start_ms: u64) -> io::Result<Self> {
        let tiers: Vec<String> = first.tiers.iter().map(|t| column_name(&t.name)).collect();
        let clusters: Vec<u32> = first.clusters.iter().map(|c| c.cluster_id).collect();
        let cores = first.cores.len();

        let mut h: Vec<String> = [
            "t_ms",
            "elapsed_s",
            "interval_ms",
            "cpu_pct",
            "cpu_user_pct",
            "cpu_sys_pct",
        ]
        .map(String::from)
        .to_vec();
        for t in &tiers {
            for s in ["load_pct", "mhz", "active_pct"] {
                h.push(format!("{t}_{s}"));
            }
        }
        for c in &clusters {
            for s in ["load_pct", "mhz", "active_pct"] {
                h.push(format!("c{c}_{s}"));
            }
        }
        for i in 0..cores {
            for s in ["pct", "mhz", "active_pct"] {
                h.push(format!("cpu{i}_{s}"));
            }
        }
        h.extend(
            [
                "cpu_w",
                "gpu_w",
                "ane_w",
                "ram_w",
                "chip_w",
                "system_w",
                "gpu_mhz",
                "gpu_active_pct",
                "cpu_temp_c",
                "gpu_temp_c",
                "ram_used",
                "swap_used",
                "mem_pressure_pct",
                "processes",
                "threads",
                "restricted",
            ]
            .map(String::from),
        );
        writeln!(out, "{}", h.join(","))?;
        Ok(Self {
            out,
            start_ms,
            tiers,
            clusters,
            cores,
        })
    }

    /// Append one row and flush, so an interrupted session loses nothing.
    pub fn write(&mut self, s: &Snapshot) -> io::Result<()> {
        let mut r = Row::default();
        r.int(s.taken_at_ms);
        r.num(
            s.taken_at_ms.saturating_sub(self.start_ms) as f64 / 1000.0,
            3,
        );
        r.num(s.interval_ms, 1);
        r.num(s.cpu_total_pct, 2);
        r.num(s.cpu_user_pct, 2);
        r.num(s.cpu_system_pct, 2);
        for i in 0..self.tiers.len() {
            let t = s.tiers.get(i);
            r.opt(t.map(|t| t.load_pct), 2);
            r.opt_int(t.and_then(|t| t.freq_mhz));
            r.opt(t.and_then(|t| t.active_pct), 2);
        }
        for id in &self.clusters {
            let c = s.clusters.iter().find(|c| c.cluster_id == *id);
            r.opt(c.map(|c| c.load_pct), 2);
            r.opt_int(c.and_then(|c| c.freq_mhz));
            r.opt(c.and_then(|c| c.active_pct), 2);
        }
        for i in 0..self.cores {
            let c = s.cores.get(i);
            r.opt(c.map(|c| c.total_pct), 2);
            r.opt_int(c.and_then(|c| c.freq_mhz));
            r.opt(c.and_then(|c| c.active_pct), 2);
        }
        let p = s.power.as_ref();
        r.opt(p.map(|p| p.cpu_w), 3);
        r.opt(p.map(|p| p.gpu_w), 3);
        r.opt(p.map(|p| p.ane_w), 3);
        r.opt(p.map(|p| p.ram_w), 3);
        r.opt(p.map(|p| p.chip_w), 3);
        r.opt(p.and_then(|p| p.system_w), 3);
        r.opt_int(s.gpu.as_ref().and_then(|g| g.freq_mhz));
        r.opt(s.gpu.as_ref().map(|g| g.active_pct), 2);
        r.opt(s.temps.as_ref().and_then(|t| t.cpu_c), 1);
        r.opt(s.temps.as_ref().and_then(|t| t.gpu_c), 1);
        r.opt_int(s.memory.as_ref().map(|m| m.ram_used));
        r.opt_int(s.memory.as_ref().map(|m| m.swap_used));
        r.opt_int(s.memory.as_ref().and_then(|m| m.pressure_pct));
        r.int(s.process_count);
        r.int(s.thread_count);
        r.int(s.restricted_count);
        writeln!(self.out, "{}", r.finish())?;
        self.out.flush()
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

/// Long-format per-process CSV: one row per process per tick whose CPU %
/// is at least `min_cpu_pct`. Restricted processes (no CPU figure) are skipped.
pub struct ProcessCsv<W: Write> {
    out: W,
    start_ms: u64,
    min_cpu_pct: f64,
}

impl<W: Write> ProcessCsv<W> {
    pub fn new(mut out: W, start_ms: u64, min_cpu_pct: f64) -> io::Result<Self> {
        writeln!(
            out,
            "t_ms,elapsed_s,pid,ppid,name,user,cpu_pct,cpu_avg_pct,cpu_time_ns,footprint_bytes,threads,\
             disk_read_per_s,disk_written_per_s,wakeups_per_s,power_w,demoted"
        )?;
        Ok(Self {
            out,
            start_ms,
            min_cpu_pct,
        })
    }

    /// Append this tick's busy processes, busiest first, and flush.
    /// Returns the number of rows written.
    pub fn write(&mut self, s: &Snapshot) -> io::Result<usize> {
        let mut rows: Vec<&ProcessRow> = s
            .processes
            .iter()
            .filter(|p| p.cpu_pct.is_some_and(|c| c >= self.min_cpu_pct))
            .collect();
        rows.sort_by(|a, b| {
            b.cpu_pct
                .unwrap_or(0.0)
                .total_cmp(&a.cpu_pct.unwrap_or(0.0))
        });
        let elapsed = s.taken_at_ms.saturating_sub(self.start_ms) as f64 / 1000.0;
        let count = rows.len();
        for p in rows {
            let mut r = Row::default();
            r.int(s.taken_at_ms);
            r.num(elapsed, 3);
            r.int(p.pid);
            r.opt_int(p.ppid);
            r.text(&p.name);
            r.text(p.user.as_deref().unwrap_or(""));
            r.opt(p.cpu_pct, 2);
            r.opt(p.cpu_avg_pct, 2);
            r.opt_int(p.cpu_time_ns);
            r.opt_int(p.footprint_bytes);
            r.opt_int(p.threads);
            r.opt(p.disk_read_per_s, 0);
            r.opt(p.disk_written_per_s, 0);
            r.opt(p.wakeups_per_s, 1);
            r.opt(p.power_w, 4);
            r.text(match p.demoted {
                Some(true) => "1",
                Some(false) => "0",
                None => "",
            });
            writeln!(self.out, "{}", r.finish())?;
        }
        self.out.flush()?;
        Ok(count)
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

/// `"Super"` -> `"super"`, `"Efficiency 2"` -> `"efficiency_2"`.
fn column_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Quote a field if it contains a comma, quote or newline (RFC 4180).
pub fn escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

#[derive(Default)]
struct Row {
    buf: String,
    started: bool,
}

impl Row {
    fn sep(&mut self) {
        if self.started {
            self.buf.push(',');
        }
        self.started = true;
    }
    fn int(&mut self, v: impl std::fmt::Display) {
        self.sep();
        let _ = write!(self.buf, "{v}");
    }
    fn num(&mut self, v: f64, decimals: usize) {
        self.sep();
        let _ = write!(self.buf, "{v:.decimals$}");
    }
    fn opt(&mut self, v: Option<f64>, decimals: usize) {
        match v {
            Some(v) => self.num(v, decimals),
            None => self.sep(),
        }
    }
    fn opt_int(&mut self, v: Option<impl std::fmt::Display>) {
        match v {
            Some(v) => self.int(v),
            None => self.sep(),
        }
    }
    fn text(&mut self, v: &str) {
        self.sep();
        self.buf.push_str(&escape(v));
    }
    fn finish(self) -> String {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_quotes_only_when_needed() {
        assert_eq!(escape("cargo"), "cargo");
        assert_eq!(escape("a,b"), "\"a,b\"");
        assert_eq!(escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn column_names_are_lowercase_identifiers() {
        assert_eq!(column_name("Super"), "super");
        assert_eq!(column_name("Efficiency 2"), "efficiency_2");
    }

    #[test]
    fn row_leaves_missing_values_empty() {
        let mut r = Row::default();
        r.int(1);
        r.opt(None, 2);
        r.opt(Some(2.5), 1);
        r.opt_int(None::<u32>);
        assert_eq!(r.finish(), "1,,2.5,");
    }
}
