//! Plain-text frame for `metron top`. Pure: Snapshot in, String out.

use std::fmt::Write;

use metron_sampler::{ProcessRow, Snapshot, Topology, TopologySource};

const BAR_WIDTH: usize = 30;
const NAME_WIDTH: usize = 24;
const DASH: &str = "—";

pub fn frame(s: &Snapshot, topo: &Topology, count: usize) -> String {
    let mut out = String::new();
    header(&mut out, s, topo);
    cores(&mut out, s);
    processes(&mut out, s, count);
    out
}

fn header(out: &mut String, s: &Snapshot, topo: &Topology) {
    let tiers: Vec<String> = s
        .tiers
        .iter()
        .map(|t| format!("{} ×{}", t.name, t.core_count))
        .collect();
    let source = match s.topology_source {
        TopologySource::DeviceTree => "device tree",
        TopologySource::Assumed => "ASSUMED ordering",
    };
    let _ = writeln!(
        out,
        "Metron · {} · {} · topology: {source}",
        s.chip,
        tiers.join(" · ")
    );
    if let Some(note) = &topo.note {
        let _ = writeln!(out, "  note: {note}");
    }
    let _ = writeln!(
        out,
        "CPU {:5.1}%  (user {:.1}%, sys {:.1}%)  ·  {} processes  ·  {} threads  ·  {} restricted  ·  interval {:.0} ms",
        s.cpu_total_pct,
        s.cpu_user_pct,
        s.cpu_system_pct,
        s.process_count,
        s.thread_count,
        s.restricted_count,
        s.interval_ms,
    );
    let _ = writeln!(out);
}

fn cores(out: &mut String, s: &Snapshot) {
    for tier in &s.tiers {
        let clusters: Vec<String> = tier.cluster_ids.iter().map(u32::to_string).collect();
        let _ = writeln!(
            out,
            "{} — {} cores, cluster{} {} — avg {:.0}%",
            tier.name,
            tier.core_count,
            if clusters.len() == 1 { "" } else { "s" },
            clusters.join(", "),
            tier.load_pct
        );
        let mut last_cluster = None;
        for core in s.cores.iter().filter(|c| c.tier == tier.index) {
            if last_cluster.is_some_and(|c| c != core.cluster_id) {
                let _ = writeln!(out);
            }
            last_cluster = Some(core.cluster_id);
            let _ = writeln!(
                out,
                "  cpu{:<3} c{:<2} {} {:5.1}%",
                core.logical_id,
                core.cluster_id,
                bar(core.total_pct, BAR_WIDTH),
                core.total_pct
            );
        }
        let _ = writeln!(out);
    }
}

fn processes(out: &mut String, s: &Snapshot, count: usize) {
    let mut rows: Vec<&ProcessRow> = s.processes.iter().collect();
    rows.sort_by(|a, b| {
        let key = |p: &ProcessRow| (p.cpu_pct.unwrap_or(-1.0), p.cpu_time_ns.unwrap_or(0));
        let (ka, kb) = (key(a), key(b));
        kb.0.total_cmp(&ka.0).then(kb.1.cmp(&ka.1))
    });

    let _ = writeln!(
        out,
        "{:>6} {:<NAME_WIDTH$} {:<16} {:>4} {:>6} {:>11} {:>9} {:>7} {:>7}  R",
        "PID", "NAME", "USER", "THR", "CPU%", "CPU TIME", "FOOTPRNT", "WAKE/s", "POWER"
    );
    for p in rows.into_iter().take(count) {
        let _ = writeln!(
            out,
            "{:>6} {:<NAME_WIDTH$} {:<16} {:>4} {:>6} {:>11} {:>9} {:>7} {:>7}  {}",
            p.pid,
            truncate(&p.name, NAME_WIDTH),
            truncate(p.user.as_deref().unwrap_or(DASH), 16),
            opt(p.threads, |t| t.to_string()),
            opt(p.cpu_pct, |v| format!("{v:.1}")),
            opt(p.cpu_time_ns, cpu_time),
            opt(p.footprint_bytes, bytes),
            opt(p.wakeups_per_s, |v| format!("{v:.0}")),
            opt(p.power_w, |w| format!("{:.0}mW", w * 1000.0)),
            if p.restricted { "*" } else { "" },
        );
    }
    let _ = writeln!(
        out,
        "\n* restricted: some fields unreadable without root (shown as {DASH})"
    );
}

fn opt<T>(v: Option<T>, f: impl FnOnce(T) -> String) -> String {
    v.map_or_else(|| DASH.to_owned(), f)
}

pub fn bar(pct: f64, width: usize) -> String {
    let filled = ((pct.clamp(0.0, 100.0) / 100.0) * width as f64).round() as usize;
    format!("[{}{}]", "█".repeat(filled), "░".repeat(width - filled))
}

pub fn truncate(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        s.to_owned()
    } else {
        let mut t: String = s.chars().take(width - 1).collect();
        t.push('…');
        t
    }
}

/// Activity Monitor style: `H:MM:SS.ss` (hours omitted when zero).
pub fn cpu_time(ns: u64) -> String {
    let cs = ns / 10_000_000;
    let (h, rem) = (cs / 360_000, cs % 360_000);
    let (m, rem) = (rem / 6_000, rem % 6_000);
    let (sec, cs) = (rem / 100, rem % 100);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}.{cs:02}")
    } else {
        format!("{m}:{sec:02}.{cs:02}")
    }
}

/// Binary units, labelled the way Activity Monitor labels them (KB/MB/GB).
pub fn bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_fills_proportionally() {
        assert_eq!(bar(0.0, 4), "[░░░░]");
        assert_eq!(bar(50.0, 4), "[██░░]");
        assert_eq!(bar(100.0, 4), "[████]");
        assert_eq!(bar(140.0, 4), "[████]");
    }

    #[test]
    fn cpu_time_formats_like_activity_monitor() {
        assert_eq!(cpu_time(1_230_000_000), "0:01.23");
        assert_eq!(cpu_time(61_500_000_000), "1:01.50");
        assert_eq!(cpu_time(3_725_000_000_000), "1:02:05.00");
    }

    #[test]
    fn bytes_use_binary_units() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(truncate("short", 8), "short");
        assert_eq!(truncate("much too long", 8), "much to…");
    }
}
