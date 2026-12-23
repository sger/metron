//! Reads the CSV files of `metron record` and the app's Record button back
//! into samples. Columns are found by name, so files from any version work
//! and columns that a version didn't have yet are simply missing.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use metron_sampler::QosClass;

use super::record::{Battery, DiskTraffic, Memory, SampleProcess, TierLoad, Traffic, Watts};
use super::{Header, SCHEMA, Sample};

const MIB: f64 = 1024.0 * 1024.0;

/// A recording in memory.
#[derive(Debug)]
pub(super) struct Recording {
    pub(super) header: Header,
    pub(super) samples: Vec<Sample>,
}

/// Reads `path` and, when it is there, the process file next to it:
/// `build.csv` and `build-procs.csv`.
pub(super) fn read(path: &Path) -> io::Result<Recording> {
    let mut recording = parse_system(&text(path)?)?;
    if let Some(procs) = procs_path(path)
        && procs.exists()
    {
        add_processes(&mut recording.samples, &text(&procs)?)?;
    }
    Ok(recording)
}

fn text(path: &Path) -> io::Result<String> {
    // A cut-off or damaged file may not be UTF-8 to the end.
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

fn procs_path(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    Some(path.with_file_name(format!("{stem}-procs.csv")))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Column positions by name.
struct Columns<'a>(HashMap<&'a str, usize>);

impl<'a> Columns<'a> {
    fn new(header: &'a [String]) -> Self {
        Self(header.iter().map(String::as_str).zip(0..).collect())
    }

    fn text<'r>(&self, row: &'r [String], name: &str) -> Option<&'r str> {
        let cell = row.get(*self.0.get(name)?)?.as_str();
        (!cell.is_empty()).then_some(cell)
    }

    fn num(&self, row: &[String], name: &str) -> Option<f64> {
        let value: f64 = self.text(row, name)?.parse().ok()?;
        value.is_finite().then_some(value)
    }
}

fn parse_system(text: &str) -> io::Result<Recording> {
    let mut rows = Rows(text);
    let header = rows.next().unwrap_or_default();
    let columns = Columns::new(&header);
    if !["t_ms", "interval_ms", "cpu_pct"]
        .iter()
        .all(|name| columns.0.contains_key(name))
    {
        return Err(invalid("not a recording made by Metron"));
    }
    // "super_load_pct" is a tier, "c0_load_pct" a cluster.
    let loads = header.iter().filter_map(|h| h.strip_suffix("_load_pct"));
    let (clusters, tiers): (Vec<&str>, Vec<&str>) = loads.partition(|name| is_cluster(name));

    let mut samples = Vec::new();
    for row in rows {
        let num = |name: &str| columns.num(&row, name);
        // The last line may be cut short.
        if row.len() != header.len() {
            continue;
        }
        let (Some(time), Some(interval), Some(cpu_pct)) =
            (num("t_ms"), num("interval_ms"), num("cpu_pct"))
        else {
            continue;
        };
        samples.push(Sample {
            time_ms: time as u64,
            interval_ms: interval.round() as u64,
            away: Vec::new(),
            cpu_pct,
            cpu_user_pct: num("cpu_user_pct").unwrap_or(0.0),
            tiers: tiers
                .iter()
                .map(|t| TierLoad {
                    load_pct: num(&format!("{t}_load_pct")).unwrap_or(0.0),
                    freq_mhz: num(&format!("{t}_mhz")).map(|v| v as u32),
                    capacity_pct: num(&format!("{t}_capacity_pct")),
                })
                .collect(),
            clusters: clusters
                .iter()
                .map(|c| num(&format!("{c}_load_pct")).unwrap_or(0.0))
                .collect(),
            watts: num("chip_w").map(|chip| Watts {
                cpu: num("cpu_w"),
                cpu_estimated: columns.text(&row, "cpu_w_source") == Some("estimated"),
                gpu: num("gpu_w").unwrap_or(0.0),
                ane: num("ane_w").unwrap_or(0.0),
                ram: num("ram_w").unwrap_or(0.0),
                chip,
                system: num("system_w"),
            }),
            gpu_pct: num("gpu_active_pct"),
            cpu_c: num("cpu_temp_c"),
            gpu_c: num("gpu_temp_c"),
            fans_rpm: num("fan_rpm").map(|v| v as u32).into_iter().collect(),
            memory: num("ram_used").map(|used| Memory {
                used_mib: (used / MIB) as u64,
                swap_mib: num("swap_used").map_or(0, |v| (v / MIB) as u64),
                pressure_pct: num("mem_pressure_pct").map(|v| v as u8),
            }),
            thermal: None,
            traffic: num("net_in_per_s")
                .zip(num("net_out_per_s"))
                .map(|(received, sent)| Traffic {
                    received: received as u64,
                    sent: sent as u64,
                }),
            disk: num("disk_read_per_s")
                .zip(num("disk_written_per_s"))
                .map(|(read, written)| DiskTraffic {
                    read: read as u64,
                    written: written as u64,
                }),
            battery: num("battery_pct").map(|charge_pct| Battery {
                charge_pct,
                power_w: num("battery_w"),
            }),
            gpu_span_ms: None, // from the process file
            net_span_ms: None,
            processes: Vec::new(),
            events: Vec::new(),
        });
    }
    samples.sort_by_key(|s| s.time_ms);
    Ok(Recording {
        header: Header {
            schema: SCHEMA,
            metron: String::new(),
            chip: String::new(),
            tiers: tiers.into_iter().map(tier_name).collect(),
            cores: None,
            rules: None,
        },
        samples,
    })
}

fn is_cluster(name: &str) -> bool {
    name.strip_prefix('c')
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// Column names are lower case: "efficiency_2" was "Efficiency 2".
fn tier_name(column: &str) -> String {
    let mut chars = column.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    let rest = chars.map(|c| if c == '_' { ' ' } else { c });
    first.into_iter().chain(rest).collect()
}

/// Rows are grouped by tick, busiest first.
fn add_processes(samples: &mut [Sample], text: &str) -> io::Result<()> {
    let mut rows = Rows(text);
    let header = rows.next().unwrap_or_default();
    let columns = Columns::new(&header);
    if !["t_ms", "pid", "name", "cpu_pct"]
        .iter()
        .all(|name| columns.0.contains_key(name))
    {
        return Err(invalid("not a process recording made by Metron"));
    }
    let mut by_time: BTreeMap<u64, Vec<SampleProcess>> = BTreeMap::new();
    for row in rows.filter(|row| row.len() == header.len()) {
        let num = |name: &str| columns.num(&row, name);
        let (Some(time), Some(pid), Some(cpu_pct), Some(name)) = (
            num("t_ms"),
            num("pid"),
            num("cpu_pct"),
            columns.text(&row, "name"),
        ) else {
            continue;
        };
        by_time.entry(time as u64).or_default().push(SampleProcess {
            pid: pid as i32,
            start_time_ms: None,
            name: name.to_owned(),
            cpu_pct: Some(cpu_pct),
            top_tier_cpu_pct: num("top_tier_cpu_pct"),
            memory_mib: num("footprint_bytes").map(|b| (b / MIB) as u64),
            qos: columns.text(&row, "qos").and_then(qos),
            gpu_pct: num("gpu_pct"),
            traffic: num("net_in_per_s")
                .zip(num("net_out_per_s"))
                .map(|(received, sent)| Traffic {
                    received: received as u64,
                    sent: sent as u64,
                }),
        });
    }
    for s in samples {
        s.processes = by_time.remove(&s.time_ms).unwrap_or_default();
        // A recording reads these on every tick, unlike the recorder.
        let read = |found: bool| found.then_some(s.interval_ms);
        s.gpu_span_ms = read(s.processes.iter().any(|p| p.gpu_pct.is_some()));
        s.net_span_ms = read(s.processes.iter().any(|p| p.traffic.is_some()));
    }
    Ok(())
}

fn qos(name: &str) -> Option<QosClass> {
    [
        QosClass::UserInteractive,
        QosClass::UserInitiated,
        QosClass::Default,
        QosClass::Utility,
        QosClass::Background,
        QosClass::Maintenance,
        QosClass::Unspecified,
    ]
    .into_iter()
    .find(|q| q.name() == name)
}

/// Splits CSV text into rows (RFC 4180: a quoted cell may hold commas,
/// doubled quotes and line breaks).
struct Rows<'a>(&'a str);

impl Iterator for Rows<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        if self.0.is_empty() {
            return None;
        }
        let mut row = vec![String::new()];
        let mut quoted = false;
        let mut chars = self.0.char_indices().peekable();
        let mut end = self.0.len();
        while let Some((i, c)) = chars.next() {
            let cell = row.last_mut().expect("starts with one cell");
            match c {
                '"' if quoted && chars.peek().is_some_and(|&(_, next)| next == '"') => {
                    cell.push('"');
                    chars.next();
                }
                '"' => quoted = !quoted,
                ',' if !quoted => row.push(String::new()),
                '\n' if !quoted => {
                    end = i + 1;
                    break;
                }
                '\r' if !quoted => {}
                c => cell.push(c),
            }
        }
        self.0 = &self.0[end..];
        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_with_quotes_commas_and_line_breaks() {
        let rows: Vec<_> = Rows("a,\"b, \"\"c\"\"\nd\",\r\n,x").collect();
        assert_eq!(rows, [vec!["a", "b, \"c\"\nd", ""], vec!["", "x"]]);
    }

    #[test]
    fn tiers_and_clusters_are_told_apart() {
        assert!(is_cluster("c0") && is_cluster("c12"));
        assert!(!is_cluster("c") && !is_cluster("core") && !is_cluster("super"));
        assert_eq!(tier_name("efficiency_2"), "Efficiency 2");
    }
}
