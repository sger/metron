//! Figures as text. The formats match `metron top`, so the app and the
//! command-line tool can be compared number for number.

use metron_sampler::{CpuPowerSource, FieldSource, PowerInfo, ProcessRow, ProcessStatus, QosClass};

use crate::columns::Column;
use crate::list::{disk_per_s, network_per_s};

/// Stands for a figure that couldn't be read.
pub const MISSING: &str = "—";

/// A power reading this old is stuck: a live one changes every tick.
const STALE_MS: u64 = 3000;

fn or_missing<T>(value: Option<T>, text: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| MISSING.to_owned(), text)
}

/// The text of one cell.
pub fn cell(column: Column, r: &ProcessRow) -> String {
    match column {
        Column::Name => r.name.clone(),
        Column::Pid => r.pid.to_string(),
        Column::User => match (&r.user, r.uid) {
            (Some(user), _) => user.clone(),
            (None, uid) => or_missing(uid, |uid| uid.to_string()),
        },
        Column::Status => notable_status(r.status).unwrap_or_default().to_owned(),
        Column::Threads => or_missing(r.threads, |v| v.to_string()),
        Column::Cpu => or_missing(r.cpu_pct, percent),
        Column::CpuAvg => or_missing(r.cpu_avg_pct, percent),
        Column::History => String::new(),
        Column::TopTier => or_missing(r.top_tier_cpu_pct, percent),
        Column::Gpu => or_missing(r.gpu_pct, percent),
        Column::CpuTime => or_missing(r.cpu_time_ns, cpu_time),
        Column::Footprint => or_missing(r.footprint_bytes, bytes),
        Column::Neural => or_missing(r.neural_bytes, |b| {
            if b == 0 { String::new() } else { bytes(b) }
        }),
        Column::DiskIo => or_missing(disk_per_s(r), bytes_per_s),
        Column::Network => or_missing(network_per_s(r), bytes_per_s),
        Column::Wakeups => or_missing(r.wakeups_per_s, |v| format!("{}", v.round() as i64)),
        Column::Energy => or_missing(r.power_w, power),
        Column::Qos => or_missing(r.qos, |q| qos(q).to_owned()),
        Column::Nice => or_missing(r.nice, |v| v.to_string()),
        Column::Demoted => or_missing(r.demoted, |d| if d { "Yes" } else { "" }.to_owned()),
    }
}

/// A figure that is zero as shown, or missing: the list greys it out, so the
/// others stand out.
pub fn is_nothing(text: &str) -> bool {
    ["0", "0.0", "0 mW", "0 B", "0:00.00", MISSING].contains(&text)
}

/// Hover text with detail the cell leaves out, if any.
pub fn tooltip(column: Column, r: &ProcessRow) -> Option<String> {
    match column {
        Column::Name if r.restricted => {
            let failed: Vec<String> = r
                .failed
                .iter()
                .map(|f| format!("{} (errno {})", source(f.source), f.errno))
                .collect();
            Some(format!(
                "Restricted: macOS refused {}. Reading these needs root.",
                failed.join(", ")
            ))
        }
        Column::DiskIo => {
            disk_per_s(r)?;
            Some(format!(
                "Read {} · Written {}",
                or_missing(r.disk_read_per_s, bytes_per_s),
                or_missing(r.disk_written_per_s, bytes_per_s)
            ))
        }
        Column::Network => {
            network_per_s(r)?;
            Some(format!(
                "Received {} · Sent {}",
                or_missing(r.net_in_per_s, bytes_per_s),
                or_missing(r.net_out_per_s, bytes_per_s)
            ))
        }
        Column::Energy => r
            .energy_nj
            .map(|nj| format!("{:.1} J since launch", nj as f64 / 1e9)),
        Column::Status => match r.status {
            Some(ProcessStatus::Stopped) => {
                Some("It stands still: paused here, or stopped by a signal or a debugger".into())
            }
            Some(ProcessStatus::Zombie) => {
                Some("Exited; waiting for its parent to collect its exit status".into())
            }
            _ => None,
        },
        _ => None,
    }
}

fn source(s: FieldSource) -> &'static str {
    match s {
        FieldSource::BsdInfo => "BSD info",
        FieldSource::TaskInfo => "task info",
        FieldSource::Rusage => "resource usage",
        FieldSource::DarwinBg => "background flag",
    }
}

/// Every state by name, for the inspector.
pub fn status(s: Option<ProcessStatus>) -> &'static str {
    match s {
        Some(ProcessStatus::Idle) => "Starting",
        Some(ProcessStatus::Running) => "Running",
        Some(ProcessStatus::Sleeping) => "Sleeping",
        Some(ProcessStatus::Stopped) => "Paused",
        Some(ProcessStatus::Zombie) => "Zombie",
        None => MISSING,
    }
}

/// The list shows only these: macOS calls nearly every process "running", so
/// the others say nothing.
pub fn notable_status(s: Option<ProcessStatus>) -> Option<&'static str> {
    match s {
        Some(ProcessStatus::Stopped) => Some("Paused"),
        Some(ProcessStatus::Zombie) => Some("Zombie"),
        _ => None,
    }
}

pub fn qos(q: QosClass) -> &'static str {
    match q {
        QosClass::UserInteractive => "Interactive",
        QosClass::UserInitiated => "Initiated",
        QosClass::Default => "Default",
        QosClass::Utility => "Utility",
        QosClass::Background => "Background",
        QosClass::Maintenance => "Maintenance",
        QosClass::Unspecified => "Unspecified",
    }
}

/// `3.21 2.90 2.55`, as `uptime` prints it.
pub fn load_average([one, five, fifteen]: [f64; 3]) -> String {
    format!("{one:.2} {five:.2} {fifteen:.2}")
}

/// The two largest units: `5 d 1 h`, `3 h 12 m`, `4 m`.
pub fn uptime(ms: u64) -> String {
    let m = ms / 60_000;
    let (d, h, min) = (m / 1440, m / 60 % 24, m % 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {min} m")
    } else {
        format!("{min} m")
    }
}

/// With one decimal and no sign, for the list: `12.3`.
pub fn percent(v: f64) -> String {
    format!("{v:.1}")
}

/// Whole, for the tiles and the graph: `12%`.
pub fn whole_percent(v: f64) -> String {
    format!("{}%", v.round() as i64)
}

/// `m:ss.cc`, or `h:mm:ss.cc` from one hour, as Activity Monitor shows it.
pub fn cpu_time(ns: u64) -> String {
    let cs = ns / 10_000_000;
    let (h, m, s, c) = (
        cs / 360_000,
        cs % 360_000 / 6_000,
        cs % 6_000 / 100,
        cs % 100,
    );
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m}:{s:02}.{c:02}")
    }
}

/// Binary units labelled KB/MB/GB, as Activity Monitor labels them.
pub fn bytes(b: u64) -> String {
    let mut v = b as f64;
    if v < 1024.0 {
        return format!("{b} B");
    }
    let mut unit = "";
    for next in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = next;
    }
    format!("{v:.1} {unit}")
}

/// How large a file is, as Finder writes it: `820 kB`, `48.3 MB`, `1.25 GB`.
pub fn file_size(b: u64) -> String {
    let b = b as f64;
    let (size, digits, unit) = match b {
        _ if b < 999_500. => return format!("{:.0} kB", (b / 1e3).ceil()),
        _ if b < 999.95e6 => (b / 1e6, 1, "MB"),
        _ => (b / 1e9, 2, "GB"),
    };
    let text = format!("{size:.digits$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

pub fn bytes_per_s(v: f64) -> String {
    if v < 0.5 {
        "0".to_owned()
    } else {
        bytes(v.round() as u64) + "/s"
    }
}

/// Short, for the tiles: `39 KB/s`, `1.4 MB/s`, `120 MB/s`.
pub fn rate(v: f64) -> String {
    let mut v = v / 1024.0;
    let mut unit = "KB";
    for next in ["MB", "GB"] {
        if v < 999.5 {
            break;
        }
        v /= 1024.0;
        unit = next;
    }
    if unit != "KB" && v < 9.95 {
        format!("{v:.1} {unit}/s")
    } else {
        format!("{v:.0} {unit}/s")
    }
}

/// Binary, with one decimal: `19.8 GB`.
pub fn gigabytes(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1_073_741_824.0)
}

/// Milliwatts below 1 W, watts above.
pub fn power(w: f64) -> String {
    if w < 1.0 {
        format!("{:.0} mW", w * 1000.0)
    } else {
        format!("{w:.2} W")
    }
}

/// For the tiles: `6.7 W`, `12 W`.
pub fn watts(w: f64) -> String {
    if w < 10.0 {
        format!("{w:.1} W")
    } else {
        format!("{w:.0} W")
    }
}

pub fn mhz(value: Option<u32>) -> String {
    value.map_or_else(|| "idle".to_owned(), |v| format!("{v} MHz"))
}

pub fn ghz(mhz: u32) -> String {
    format!("{:.1} GHz", f64::from(mhz) / 1000.0)
}

/// `2.7 GHz · 42%`, or `idle`.
pub fn frequency(mhz: Option<u32>, active_pct: Option<f64>) -> String {
    match (mhz, active_pct) {
        (None, _) => "idle".to_owned(),
        (Some(mhz), None) => ghz(mhz),
        (Some(mhz), Some(active)) => format!("{} · {}", ghz(mhz), whole_percent(active)),
    }
}

pub fn degrees(celsius: f64) -> String {
    format!("{celsius:.0} °C")
}

/// A command line as you would type it: arguments with spaces and other
/// special characters in quotes.
pub fn command_line<S: AsRef<str>>(arguments: &[S]) -> String {
    let quoted: Vec<String> = arguments
        .iter()
        .map(|argument| {
            let argument = argument.as_ref();
            let is_plain = |c: char| c.is_alphanumeric() || "@%+=:,./-_".contains(c);
            if !argument.is_empty() && argument.chars().all(is_plain) {
                argument.to_owned()
            } else {
                format!("'{}'", argument.replace('\'', r"'\''"))
            }
        })
        .collect();
    quoted.join(" ")
}

/// The share of the process's CPU time spent on the fastest tier, 0–1.
pub fn top_tier_share(r: &ProcessRow) -> Option<f64> {
    let (top, total) = (r.top_tier_time_ns?, r.cpu_time_ns?);
    (total > 0).then(|| (top as f64 / total as f64).min(1.0))
}

/// CPU watts for the tiles: "6.7 W", "≈6.7 W" when macOS doesn't expose the
/// counter and the figure is an estimate.
pub fn cpu_watts(p: &PowerInfo) -> String {
    or_missing(p.cpu_w, |w| {
        if p.cpu_source == CpuPowerSource::Estimated {
            format!("≈{}", watts(w))
        } else {
            watts(w)
        }
    })
}

/// Why the CPU watts need care, or `None` for a fresh measurement.
pub fn cpu_power_note(p: &PowerInfo) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if p.cpu_source == CpuPowerSource::Estimated {
        parts.push(
            "CPU power is an estimate on this Mac: macOS hides its energy counter. \
             It can read up to about 1.5 W high at light load."
                .into(),
        );
    }
    if p.cpu_w.is_none() {
        parts.push(
            "The CPU energy counter reads zero while cores are busy, so it is missing or frozen."
                .into(),
        );
    }
    if p.cpu_age_ms >= STALE_MS {
        parts.push(format!(
            "The last new CPU power reading is {} s old.",
            p.cpu_age_ms / 1000
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}
