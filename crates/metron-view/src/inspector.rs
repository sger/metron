//! What the inspector says about the selected process or app.

use metron_sampler::{ProcessRow, QosTimes};

use crate::clock::Clock;
use crate::columns::Column;
use crate::format::{self, MISSING};
use crate::list::Arrangement;

/// "Started Jan 14, 2026 at 9:55:01 AM · running 1 d 0 h". `now_ms` only
/// while it runs.
pub fn started(row: &ProcessRow, now_ms: Option<u64>, clock: &Clock) -> Option<String> {
    let start = row.start_time_ms?;
    let (date, time) = (clock.date(start), clock.time_with_seconds(start));
    let running = now_ms.and_then(|now| now.checked_sub(start));
    let running = running.map(|ms| format!(" · running {}", format::uptime(ms)));
    Some(format!(
        "Started {date} at {time}{}",
        running.unwrap_or_default()
    ))
}

/// Every figure the sampler has, with its name. `app` is the one the process
/// belongs to, `top_tier` the fastest tier where macOS splits by it.
pub fn figures(
    row: &ProcessRow,
    app: Option<&str>,
    top_tier: Option<&str>,
) -> Vec<(String, String)> {
    let cell = |column| format::cell(column, row);
    let percent = |column| match cell(column) {
        text if text == MISSING => text,
        text => text + "%",
    };
    let mut all: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, value: String| all.push((name.to_owned(), value));
    add("CPU", percent(Column::Cpu));
    add("CPU avg (60 s)", percent(Column::CpuAvg));
    add("CPU time", cell(Column::CpuTime));
    if let Some(tier) = top_tier {
        add(&format!("On {tier}"), on_top_tier(row));
    }
    add("GPU", percent(Column::Gpu));
    add("Threads", cell(Column::Threads));
    add("Memory", cell(Column::Footprint));
    if let Some(bytes) = row.neural_bytes.filter(|b| *b > 0) {
        add("Neural Engine", format::bytes(bytes));
    }
    add("Network", network(row));
    add("Disk read", rate(row.disk_read_per_s, row.disk_read));
    add(
        "Disk written",
        rate(row.disk_written_per_s, row.disk_written),
    );
    add("Wakeups", wakeups(row));
    add("Energy", energy(row));
    // An app has no single value for these.
    if row.pid > 0 {
        add("QoS", cell(Column::Qos));
        add("Nice", cell(Column::Nice));
        let demoted = row.demoted.map(|is| if is { "Yes" } else { "No" });
        add("In background", demoted.unwrap_or(MISSING).to_owned());
    }
    if let Some(app) = app {
        add("App", app.to_owned());
    }
    if let Some(parent) = row.ppid {
        add("Parent PID", parent.to_string());
    }
    all
}

fn or_missing<T>(value: Option<T>, text: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| MISSING.to_owned(), text)
}

/// "1.3 MB/s · 1.8 GB total".
fn rate(per_s: Option<f64>, total: Option<u64>) -> String {
    or_missing(total, |total| {
        let now = or_missing(per_s, format::bytes_per_s);
        format!("{now} · {} total", format::bytes(total))
    })
}

/// "↓ 38.8 KB/s · ↑ 4.2 KB/s".
fn network(row: &ProcessRow) -> String {
    or_missing(row.net_in_per_s.zip(row.net_out_per_s), |(down, up)| {
        let (down, up) = (format::bytes_per_s(down), format::bytes_per_s(up));
        format!("↓ {down} · ↑ {up}")
    })
}

/// "12.3% now · 41% of its CPU time".
fn on_top_tier(row: &ProcessRow) -> String {
    or_missing(row.top_tier_cpu_pct, |now| {
        let share = format::top_tier_share(row);
        let share =
            share.map(|s| format!(" · {} of its CPU time", format::whole_percent(s * 100.)));
        format!("{}% now{}", format::percent(now), share.unwrap_or_default())
    })
}

fn wakeups(row: &ProcessRow) -> String {
    or_missing(row.wakeups, |total| {
        let now = or_missing(row.wakeups_per_s, |v| format!("{v:.0}/s"));
        format!("{now} · {total} total")
    })
}

fn energy(row: &ProcessRow) -> String {
    or_missing(row.energy_nj, |nj| {
        let now = or_missing(row.power_w, format::power);
        format!("{now} · {:.1} J total", nj as f64 / 1e9)
    })
}

/// How much of a process's CPU time went to one kind of work.
#[derive(Debug, Clone, PartialEq)]
pub struct QosShare {
    pub name: &'static str,
    /// 0 to 1.
    pub share: f64,
    /// "75%", or "<1%".
    pub percent: String,
    pub time: String,
}

/// The kinds it used at all, most urgent first.
pub fn qos_shares(times: &QosTimes) -> Vec<QosShare> {
    let all = times.by_class();
    let total: u64 = all.iter().map(|(_, ns)| ns).sum();
    all.into_iter()
        .filter(|(_, ns)| *ns > 0)
        .map(|(class, ns)| {
            let share = ns as f64 / total.max(1) as f64;
            let percent = if share < 0.01 {
                "<1%".to_owned()
            } else {
                format::whole_percent(share * 100.)
            };
            QosShare {
                name: format::qos(class),
                share,
                percent,
                time: format::cpu_time(ns),
            }
        })
        .collect()
}

/// Its parents up to the root, nearest first. Stops at a cycle.
pub fn ancestors<'a>(row: &ProcessRow, rows: &'a Arrangement) -> Vec<&'a ProcessRow> {
    let mut chain: Vec<&ProcessRow> = Vec::new();
    let mut next = row.ppid;
    while let Some(pid) = next {
        if pid == row.pid || chain.iter().any(|r| r.pid == pid) {
            break;
        }
        let Some(parent) = rows.row(pid) else { break };
        chain.push(parent);
        next = parent.ppid;
    }
    chain
}

/// An app's processes with the most CPU over the last minute, at most ten.
pub fn busiest_of_app(pid: i32, rows: &Arrangement) -> Vec<&ProcessRow> {
    let mut all = rows.app_processes(pid);
    all.retain(|r| !rows.is_exited(r.pid));
    let average = |r: &ProcessRow| r.cpu_avg_pct.unwrap_or(-1.);
    all.sort_by(|a, b| {
        average(b)
            .total_cmp(&average(a))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    all.truncate(10);
    all
}
