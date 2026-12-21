//! Plain-text frame for `metron top`. Pure: Snapshot in, String out.

use std::fmt::Write;

use metron_sampler::{
    ClusterSample, CpuPowerSource, PowerInfo, ProcessRow, QosClass, Snapshot, SourceStatus,
    Topology, TopologySource,
};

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
    let mut system = Vec::new();
    if let Some([one, five, fifteen]) = s.load_avg {
        system.push(format!("load {one:.2} {five:.2} {fifteen:.2}"));
    }
    if let Some(boot) = s.boot_time_ms {
        system.push(format!("up {}", uptime(s.taken_at_ms.saturating_sub(boot))));
    }
    if !system.is_empty() {
        let _ = writeln!(out, "{}", system.join("  ·  "));
    }
    power_lines(out, s);
    let _ = writeln!(out);
}

fn power_lines(out: &mut String, s: &Snapshot) {
    if let SourceStatus::Unavailable { reason } = &s.power_status {
        let _ = writeln!(out, "Power   unavailable ({reason})");
        return;
    }
    if let Some(p) = &s.power {
        let mut line = format!(
            "Power   CPU {} · GPU {:.2} W · ANE {:.2} W · DRAM {:.2} W · chip {:.2} W",
            cpu_watts(p),
            p.gpu_w,
            p.ane_w,
            p.ram_w,
            p.chip_w
        );
        if let Some(w) = p.system_w {
            let _ = write!(line, " · system {w:.1} W");
        }
        let _ = writeln!(out, "{line}");
    }
    let mut line = String::new();
    if let Some(g) = &s.gpu {
        let _ = write!(line, "GPU {} {:.0}%", mhz(g.freq_mhz), g.active_pct);
    }
    if let Some(t) = &s.temps {
        let _ = write!(
            line,
            "  ·  temp CPU {} GPU {}",
            opt(t.cpu_c, |c| format!("{c:.0}°C")),
            opt(t.gpu_c, |c| format!("{c:.0}°C"))
        );
    }
    if !s.fans.is_empty() {
        let rpm: Vec<String> = s.fans.iter().map(|f| f.rpm.to_string()).collect();
        let _ = write!(line, "  ·  fan {} rpm", rpm.join("/"));
    }
    if let Some(m) = &s.memory {
        let _ = write!(
            line,
            "  ·  RAM {} / {} · swap {} · pressure {}",
            bytes(m.ram_used),
            bytes(m.ram_total),
            bytes(m.swap_used),
            opt(m.pressure_pct, |p| format!("{p}%"))
        );
    }
    if !line.is_empty() {
        let _ = writeln!(out, "        {line}");
    }
    if let Some(note) = &s.power_note {
        let _ = writeln!(out, "  note: {note}");
    }
}

/// `1.36 W`, plus "estimated" and the reading's age when they matter.
fn cpu_watts(p: &PowerInfo) -> String {
    let mut s = opt(p.cpu_w, |w| format!("{w:.2} W"));
    let mut notes = Vec::new();
    if p.cpu_source == CpuPowerSource::Estimated {
        notes.push("estimated".to_owned());
    }
    // A live figure changes every tick; a stuck one is worth flagging.
    if p.cpu_age_ms >= 3_000 {
        notes.push(format!("{} s old", p.cpu_age_ms / 1000));
    }
    if !notes.is_empty() {
        let _ = write!(s, " ({})", notes.join(", "));
    }
    s
}

fn mhz(v: Option<u32>) -> String {
    opt(v, |m| format!("{m} MHz"))
}

fn activity(
    load_pct: f64,
    freq: Option<u32>,
    active: Option<f64>,
    capacity: Option<f64>,
) -> String {
    let mut s = format!("load {load_pct:.0}%");
    if let Some(a) = active {
        let _ = write!(s, " · active {a:.0}% · {}", mhz(freq));
    }
    if let Some(c) = capacity {
        let _ = write!(s, " · {c:.0}% of capacity");
    }
    s
}

fn cores(out: &mut String, s: &Snapshot) {
    for tier in &s.tiers {
        let clusters: Vec<&ClusterSample> =
            s.clusters.iter().filter(|c| c.tier == tier.index).collect();
        let _ = writeln!(
            out,
            "{} — {} cores — {}",
            tier.name,
            tier.core_count,
            activity(
                tier.load_pct,
                tier.freq_mhz,
                tier.active_pct,
                tier.capacity_pct
            )
        );
        for cluster in clusters {
            if tier.cluster_ids.len() > 1 {
                let _ = writeln!(
                    out,
                    "  cluster {} — {}",
                    cluster.cluster_id,
                    activity(
                        cluster.load_pct,
                        cluster.freq_mhz,
                        cluster.active_pct,
                        cluster.capacity_pct
                    )
                );
            }
            for core in s
                .cores
                .iter()
                .filter(|c| c.cluster_id == cluster.cluster_id && c.tier == tier.index)
            {
                let mut line = format!(
                    "  cpu{:<3} c{:<2} {} {:5.1}%",
                    core.logical_id,
                    core.cluster_id,
                    bar(core.total_pct, BAR_WIDTH),
                    core.total_pct
                );
                if core.active_pct.is_some() {
                    let _ = write!(line, "  {:>9}", mhz(core.freq_mhz));
                }
                let _ = writeln!(out, "{line}");
            }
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

    // "SUPER%", "PERFO%": the part of CPU % on the fastest tier.
    let top = s.tiers.first().map_or("TOP%".to_owned(), |t| {
        let name: String = t.name.chars().take(5).collect();
        format!("{}%", name.to_uppercase())
    });
    let _ = writeln!(
        out,
        "{:>6} {:<NAME_WIDTH$} {:<16} {:>4} {:>6} {:>6} {:>6} {:<7} {:>11} {:>9} {:>7} {:>7}  R",
        "PID",
        "NAME",
        "USER",
        "THR",
        "CPU%",
        "AVG%",
        top,
        "QOS",
        "CPU TIME",
        "FOOTPRNT",
        "WAKE/s",
        "POWER"
    );
    for p in rows.into_iter().take(count) {
        let _ = writeln!(
            out,
            "{:>6} {:<NAME_WIDTH$} {:<16} {:>4} {:>6} {:>6} {:>6} {:<7} {:>11} {:>9} {:>7} {:>7}  {}",
            p.pid,
            truncate(&p.name, NAME_WIDTH),
            truncate(p.user.as_deref().unwrap_or(DASH), 16),
            opt(p.threads, |t| t.to_string()),
            opt(p.cpu_pct, |v| format!("{v:.1}")),
            opt(p.cpu_avg_pct, |v| format!("{v:.1}")),
            opt(p.top_tier_cpu_pct, |v| format!("{v:.1}")),
            opt(p.qos, |q| qos(q).to_owned()),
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

fn qos(q: QosClass) -> &'static str {
    match q {
        QosClass::UserInteractive => "interac",
        QosClass::UserInitiated => "initiat",
        QosClass::Default => "default",
        QosClass::Utility => "utility",
        QosClass::Background => "backgr",
        QosClass::Maintenance => "mainten",
        QosClass::Unspecified => "unspec",
    }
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

/// Largest two units: `5 d 1 h`, `3 h 12 m`, `4 m`.
pub fn uptime(ms: u64) -> String {
    let m = ms / 60_000;
    let (d, h, m) = (m / 1440, m / 60 % 24, m % 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} m")
    } else {
        format!("{m} m")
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
    use std::path::Path;

    use metron_sampler::build_snapshot;
    use metron_sampler::raw::{PowerReading, RawSample, RawTopologyInput};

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
    fn uptime_shows_the_two_largest_units() {
        assert_eq!(uptime(0), "0 m");
        assert_eq!(uptime(4 * 60_000 + 59_000), "4 m");
        assert_eq!(uptime((3 * 60 + 12) * 60_000), "3 h 12 m");
        assert_eq!(uptime(((5 * 24 + 1) * 60 + 30) * 60_000), "5 d 1 h");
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

    /// A field of a fixture, as whatever type is expected.
    macro_rules! field {
        ($json:expr, $key:literal) => {
            serde_json::from_value($json[$key].clone()).unwrap()
        };
    }

    /// A recorded sample, with its own power reading or another one.
    fn recorded(json: &str, power: Option<PowerReading>) -> (Snapshot, Topology) {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        let input: RawTopologyInput = field!(v, "topology_input");
        let prev: RawSample = field!(v, "prev");
        let cur: RawSample = field!(v, "cur");
        let power = power.unwrap_or_else(|| field!(v, "power"));
        let topo = Topology::from_input(&input, cur.cores.len()).unwrap();
        let snapshot = build_snapshot(&topo, &prev, &cur, &power).unwrap();
        (snapshot, topo)
    }

    /// Compares a frame with `tests/snapshots/<name>.txt`.
    /// `UPDATE_SNAPSHOTS=1 cargo test` rewrites the files.
    fn expect_saved(name: &str, frame: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots")
            .join(name)
            .with_extension("txt");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, frame).unwrap();
            return;
        }
        let saved = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .replace("\r\n", "\n"); // git may check it out that way on Windows
        assert!(
            saved == frame,
            "`metron top` no longer matches {}. If that is intended, run \
             UPDATE_SNAPSHOTS=1 cargo test.\n--- saved\n{saved}\n--- now\n{frame}",
            path.display()
        );
    }

    const POWER: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_power.json");
    const QOS: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_qos.json");

    #[test]
    fn frame_with_power() {
        let (s, topo) = recorded(POWER, None);
        expect_saved("top-power", &frame(&s, &topo, 10));
    }

    #[test]
    fn frame_with_tier_split_and_qos() {
        let (s, topo) = recorded(QOS, None);
        expect_saved("top-qos", &frame(&s, &topo, 10));
    }

    #[test]
    fn frame_with_estimated_stuck_power() {
        let (mut s, topo) = recorded(QOS, None);
        let power = s.power.as_mut().unwrap();
        power.cpu_source = CpuPowerSource::Estimated;
        power.cpu_age_ms = 12_000;
        expect_saved("top-power-estimated-stuck", &frame(&s, &topo, 10));
    }

    #[test]
    fn frame_without_power() {
        let refused = PowerReading::Unavailable("IOReport refused".to_owned());
        let (s, topo) = recorded(QOS, Some(refused));
        expect_saved("top-power-unavailable", &frame(&s, &topo, 10));
    }
}
