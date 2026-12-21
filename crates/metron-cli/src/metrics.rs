//! A snapshot in Prometheus's text format.
//!
//! Prometheus's own conventions apply: base units (ratios from 0 to 1, hertz,
//! bytes, seconds) and one metric per thing measured. A figure that isn't
//! available is left out, never sent as 0.

use std::collections::BTreeMap;
use std::fmt::Write;

use metron_sampler::{
    CpuPowerSource, DriveHealth, ProcessRow, Snapshot, SourceStatus, ThermalState,
};

pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";
/// Every name that was ever busy becomes a series, so only list a few.
const TOP_NAMES: usize = 10;

type Labels<'a> = Vec<(&'static str, &'a str)>;

#[derive(Default)]
struct Page(String);

impl Page {
    /// One gauge with a line per value that is available.
    fn gauges<'a>(
        &mut self,
        name: &str,
        help: &str,
        values: impl IntoIterator<Item = (Labels<'a>, Option<f64>)>,
    ) {
        let out = &mut self.0;
        let mut described = false;
        for (labels, value) in values {
            let Some(value) = value else { continue };
            if !described {
                let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} gauge");
                described = true;
            }
            out.push_str(name);
            for (i, (key, text)) in labels.iter().enumerate() {
                let open = if i == 0 { '{' } else { ',' };
                let _ = write!(out, "{open}{key}=\"{}\"", escape(text));
            }
            if !labels.is_empty() {
                out.push('}');
            }
            let _ = writeln!(out, " {value}");
        }
    }

    fn gauge(&mut self, name: &str, help: &str, value: impl Into<Option<f64>>) {
        self.gauges(name, help, [(Vec::new(), value.into())]);
    }
}

fn escape(label: &str) -> String {
    label
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace('\n', r"\n")
}

/// Percent as a ratio. Six decimals hide the noise of the division.
fn ratio(pct: f64) -> f64 {
    (pct * 10_000.0).round() / 1_000_000.0
}

fn hertz(mhz: u32) -> f64 {
    f64::from(mhz) * 1e6
}

/// Every process of one name together.
#[derive(Default)]
struct Name {
    cpu_pct: f64,
    memory_bytes: Option<u64>,
}

/// The busiest names, busiest first.
fn busiest(s: &Snapshot) -> Vec<(&str, Name)> {
    let mut names: BTreeMap<&str, Name> = BTreeMap::new();
    for p in &s.processes {
        let Some(cpu) = p.cpu_pct else { continue };
        let name = names.entry(&p.name).or_default();
        name.cpu_pct += cpu;
        if let Some(bytes) = p.footprint_bytes {
            *name.memory_bytes.get_or_insert(0) += bytes;
        }
    }
    let mut busy: Vec<_> = names.into_iter().filter(|(_, n)| n.cpu_pct > 0.0).collect();
    // Stable, so equal names stay in alphabetical order.
    busy.sort_by(|(_, a), (_, b)| b.cpu_pct.total_cmp(&a.cpu_pct));
    busy.truncate(TOP_NAMES);
    busy
}

/// The names with the highest total of a figure, highest first.
fn top_names(s: &Snapshot, figure: fn(&ProcessRow) -> Option<f64>) -> Vec<(&str, f64)> {
    let mut names: BTreeMap<&str, f64> = BTreeMap::new();
    for p in &s.processes {
        if let Some(value) = figure(p).filter(|&v| v > 0.0) {
            *names.entry(&p.name).or_default() += value;
        }
    }
    let mut top: Vec<_> = names.into_iter().collect();
    top.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    top.truncate(TOP_NAMES);
    top
}

pub fn page(version: &str, s: &Snapshot, thermal: Option<ThermalState>) -> String {
    let mut page = Page::default();
    page.gauges(
        "metron_info",
        "Always 1; the labels say which Metron and which chip.",
        [(vec![("version", version), ("chip", &s.chip)], Some(1.0))],
    );
    page.gauge(
        "metron_sample_interval_seconds",
        "The time the figures cover: since the sample before this one.",
        s.interval_ms / 1000.0,
    );
    load(&mut page, s);
    power(&mut page, s);
    memory(&mut page, s);
    network_and_disk(&mut page, s);
    battery(&mut page, s);

    page.gauge(
        "metron_thermal_state",
        "0 nominal, 1 fair, 2 serious, 3 critical.",
        thermal.map(|t| match t {
            ThermalState::Nominal => 0.0,
            ThermalState::Fair => 1.0,
            ThermalState::Serious => 2.0,
            ThermalState::Critical => 3.0,
        }),
    );
    let load_avg = s.load_avg.unwrap_or_default();
    page.gauges(
        "metron_load_average",
        "The system's load average.",
        ["1", "5", "15"]
            .into_iter()
            .zip(load_avg)
            .map(|(m, load)| (vec![("minutes", m)], s.load_avg.map(|_| load))),
    );
    page.gauge(
        "metron_boot_time_seconds",
        "When this Mac started, in Unix time.",
        s.boot_time_ms.map(|ms| ms as f64 / 1000.0),
    );
    page.gauge(
        "metron_processes",
        "Processes running.",
        s.process_count as f64,
    );
    page.gauge(
        "metron_restricted_processes",
        "Processes of root and other users, whose CPU and memory can't be read.",
        s.restricted_count as f64,
    );
    page.gauge(
        "metron_threads",
        "Threads of the processes that can be read.",
        s.thread_count as f64,
    );

    let busy = busiest(s);
    page.gauges(
        "metron_process_cpu_cores",
        "Cores kept busy by all processes of this name (1 = one core). Only the 10 busiest names, \
         without processes that ended before this sample.",
        busy.iter()
            .map(|(name, n)| (vec![("name", *name)], Some(ratio(n.cpu_pct)))),
    );
    page.gauges(
        "metron_process_memory_bytes",
        "Memory footprint of all processes of this name. Only the 10 busiest names.",
        busy.iter()
            .map(|(name, n)| (vec![("name", *name)], n.memory_bytes.map(|b| b as f64))),
    );
    let top = |figure, value: fn(f64) -> f64| {
        top_names(s, figure)
            .into_iter()
            .map(move |(name, v)| (vec![("name", name)], Some(value(v))))
    };
    page.gauges(
        "metron_process_gpu_ratio",
        "Share of the time the GPU worked for processes of this name. Only the 10 highest.",
        top(|p| p.gpu_pct, ratio),
    );
    page.gauges(
        "metron_process_network_receive_bytes_per_second",
        "Received by processes of this name, over any interface. Only the 10 highest, and only \
         your own processes.",
        top(|p| p.net_in_per_s, f64::round),
    );
    page.gauges(
        "metron_process_network_transmit_bytes_per_second",
        "Sent by processes of this name, over any interface. Only the 10 highest, and only \
         your own processes.",
        top(|p| p.net_out_per_s, f64::round),
    );
    page.0
}

fn load(page: &mut Page, s: &Snapshot) {
    page.gauges(
        "metron_cpu_usage_ratio",
        "Load over all cores. Add the modes up for the total.",
        [("user", s.cpu_user_pct), ("system", s.cpu_system_pct)]
            .map(|(mode, pct)| (vec![("mode", mode)], Some(ratio(pct)))),
    );

    let tiers = |value: fn(&metron_sampler::TierInfo) -> Option<f64>| {
        s.tiers
            .iter()
            .map(move |t| (vec![("tier", t.name.as_str())], value(t)))
    };
    page.gauges(
        "metron_tier_cores",
        "Cores in the tier.",
        tiers(|t| Some(f64::from(t.core_count))),
    );
    page.gauges(
        "metron_tier_usage_ratio",
        "Load over the tier's cores.",
        tiers(|t| Some(ratio(t.load_pct))),
    );
    page.gauges(
        "metron_tier_capacity_ratio",
        "Share of the tier's top speed in use: load times frequency over top frequency.",
        tiers(|t| t.capacity_pct.map(ratio)),
    );
    page.gauges(
        "metron_tier_frequency_hertz",
        "Frequency while active; left out while idle.",
        tiers(|t| t.freq_mhz.map(hertz)),
    );
    page.gauges(
        "metron_tier_max_frequency_hertz",
        "The tier's top frequency.",
        tiers(|t| t.max_freq_mhz.map(hertz)),
    );

    let tier_name = |index: usize| s.tiers.get(index).map_or("", |t| t.name.as_str());
    let ids: Vec<String> = s
        .clusters
        .iter()
        .map(|c| c.cluster_id.to_string())
        .collect();
    let clusters = |value: fn(&metron_sampler::ClusterSample) -> Option<f64>| {
        s.clusters
            .iter()
            .zip(&ids)
            .map(move |(c, id)| (vec![("tier", tier_name(c.tier)), ("cluster", id)], value(c)))
    };
    page.gauges(
        "metron_cluster_usage_ratio",
        "Load over the cluster's cores.",
        clusters(|c| Some(ratio(c.load_pct))),
    );
    page.gauges(
        "metron_cluster_capacity_ratio",
        "Share of the cluster's top speed in use.",
        clusters(|c| c.capacity_pct.map(ratio)),
    );
    page.gauges(
        "metron_cluster_frequency_hertz",
        "Frequency while active; left out while idle.",
        clusters(|c| c.freq_mhz.map(hertz)),
    );

    let ids: Vec<_> = s
        .cores
        .iter()
        .map(|c| (c.cluster_id.to_string(), c.logical_id.to_string()))
        .collect();
    page.gauges(
        "metron_core_usage_ratio",
        "Load of one core, by its logical CPU number.",
        s.cores.iter().zip(&ids).map(|(c, (cluster, core))| {
            let labels = vec![
                ("tier", tier_name(c.tier)),
                ("cluster", cluster.as_str()),
                ("core", core.as_str()),
            ];
            (labels, Some(ratio(c.total_pct)))
        }),
    );

    let gpu = s.gpu.as_ref();
    page.gauge(
        "metron_gpu_usage_ratio",
        "Share of the time the GPU was active.",
        gpu.map(|g| ratio(g.active_pct)),
    );
    page.gauge(
        "metron_gpu_frequency_hertz",
        "GPU frequency while active; left out while idle.",
        gpu.and_then(|g| g.freq_mhz).map(hertz),
    );
}

fn power(page: &mut Page, s: &Snapshot) {
    page.gauge(
        "metron_power_available",
        "1 when frequency, power, temperatures and memory can be read, else 0.",
        f64::from(u8::from(s.power_status == SourceStatus::Available)),
    );
    let power = s.power.as_ref();
    // Metrics of their own rather than one with a label: chip contains the
    // CPU and system contains the chip, so adding them up means nothing.
    page.gauge(
        "metron_cpu_power_watts",
        "CPU power; left out while its counter is stuck at 0.",
        power.and_then(|p| p.cpu_w),
    );
    page.gauge(
        "metron_cpu_power_estimated",
        "1 when CPU power is an estimate, 0 when it is measured.",
        power.and_then(|p| match p.cpu_source {
            CpuPowerSource::Measured => Some(0.0),
            CpuPowerSource::Estimated => Some(1.0),
            CpuPowerSource::Unknown => None,
        }),
    );
    page.gauge(
        "metron_gpu_power_watts",
        "GPU power.",
        power.map(|p| p.gpu_w),
    );
    page.gauge(
        "metron_ane_power_watts",
        "Neural Engine power.",
        power.map(|p| p.ane_w),
    );
    page.gauge(
        "metron_ram_power_watts",
        "Memory power.",
        power.map(|p| p.ram_w),
    );
    page.gauge(
        "metron_chip_power_watts",
        "The whole chip: CPU, GPU, Neural Engine, memory and the rest.",
        power.map(|p| p.chip_w),
    );
    page.gauge(
        "metron_system_power_watts",
        "The whole Mac, where it reports that.",
        power.and_then(|p| p.system_w),
    );
    let temps = s.temps.as_ref();
    page.gauges(
        "metron_temperature_celsius",
        "Average over the sensors.",
        [
            (vec![("sensor", "cpu")], temps.and_then(|t| t.cpu_c)),
            (vec![("sensor", "gpu")], temps.and_then(|t| t.gpu_c)),
        ],
    );
    page.gauges(
        "metron_fan_speed_rpm",
        "Fan speed.",
        s.fans
            .iter()
            .map(|f| (vec![("fan", f.name.as_str())], Some(f64::from(f.rpm)))),
    );
}

fn memory(page: &mut Page, s: &Snapshot) {
    let memory = s.memory.as_ref();
    page.gauge(
        "metron_memory_total_bytes",
        "Memory in this Mac.",
        memory.map(|m| m.ram_total as f64),
    );
    page.gauge(
        "metron_memory_used_bytes",
        "Memory in use.",
        memory.map(|m| m.ram_used as f64),
    );
    page.gauge(
        "metron_swap_total_bytes",
        "Swap space set aside.",
        memory.map(|m| m.swap_total as f64),
    );
    page.gauge(
        "metron_swap_used_bytes",
        "Swap space in use.",
        memory.map(|m| m.swap_used as f64),
    );
    page.gauge(
        "metron_memory_pressure_ratio",
        "Memory pressure.",
        memory
            .and_then(|m| m.pressure_pct)
            .map(|p| ratio(f64::from(p))),
    );
}

fn network_and_disk(page: &mut Page, s: &Snapshot) {
    let mut rate = |name: &str, help: &str, value: Option<f64>| {
        page.gauge(name, help, value.map(f64::round));
    };
    let n = s.network;
    rate(
        "metron_network_receive_bytes_per_second",
        "Received over Wi-Fi, Ethernet and other real interfaces.",
        n.map(|n| n.in_per_s),
    );
    rate(
        "metron_network_transmit_bytes_per_second",
        "Sent over Wi-Fi, Ethernet and other real interfaces.",
        n.map(|n| n.out_per_s),
    );
    rate(
        "metron_vpn_receive_bytes_per_second",
        "Received through VPNs. Already part of the network figures.",
        n.map(|n| n.vpn_in_per_s),
    );
    rate(
        "metron_vpn_transmit_bytes_per_second",
        "Sent through VPNs. Already part of the network figures.",
        n.map(|n| n.vpn_out_per_s),
    );
    let d = s.disk.as_ref();
    rate(
        "metron_disk_read_bytes_per_second",
        "Read from all drives.",
        d.map(|d| d.read_per_s),
    );
    rate(
        "metron_disk_written_bytes_per_second",
        "Written to all drives.",
        d.map(|d| d.written_per_s),
    );

    // Two of the same model need two names: Prometheus refuses the whole page
    // when a series comes twice.
    let mut names: Vec<String> = Vec::new();
    for d in s.disk.iter().flat_map(|d| &d.drives) {
        let mut name = d.name.clone();
        let mut n = 1;
        while names.contains(&name) {
            n += 1;
            name = format!("{} ({n})", d.name);
        }
        names.push(name);
    }
    let drives = |value: fn(&DriveHealth) -> Option<f64>| {
        let drives = s.disk.iter().flat_map(|d| &d.drives);
        drives.zip(&names).map(move |(d, name)| {
            let value = d.health.as_ref().and_then(value);
            (vec![("drive", name.as_str())], value)
        })
    };
    page.gauges(
        "metron_drive_warning",
        "1 when the drive itself reports a critical problem, else 0.",
        drives(|h| Some(f64::from(u8::from(h.warning)))),
    );
    page.gauges(
        "metron_drive_life_used_ratio",
        "Share of the drive's rated life used up, by its own estimate. Can go above 1.",
        drives(|h| Some(ratio(f64::from(h.used_pct)))),
    );
    page.gauges(
        "metron_drive_written_bytes",
        "Written to the drive since it was made.",
        drives(|h| Some(h.written_bytes as f64)),
    );
    page.gauges(
        "metron_drive_temperature_celsius",
        "The drive's temperature.",
        drives(|h| h.temp_c),
    );
}

fn battery(page: &mut Page, s: &Snapshot) {
    let b = s.battery.as_ref();
    page.gauge(
        "metron_battery_charge_ratio",
        "How full the battery is.",
        b.map(|b| ratio(b.charge_pct)),
    );
    page.gauge(
        "metron_battery_power_watts",
        "Power into the battery; negative while it is being used up.",
        b.and_then(|b| b.power_w),
    );
    page.gauge(
        "metron_battery_plugged_in",
        "1 on a charger, 0 on battery.",
        b.map(|b| f64::from(u8::from(b.plugged_in))),
    );
}

#[cfg(test)]
mod tests {
    use metron_sampler::raw::PowerReading;

    use super::*;
    use crate::testing::{EXTRAS, QOS, expect_saved, recorded, with_usage};

    #[test]
    fn everything_available() {
        let (s, _) = recorded(QOS, None);
        let page = page("1.2.3", &s, Some(ThermalState::Fair));
        expect_saved("metrics", &page);
    }

    #[test]
    fn network_disk_battery_and_gpu_per_process() {
        let (s, _) = recorded(EXTRAS, None);
        let s = with_usage(s, EXTRAS);
        let page = page("1.2.3", &s, None);
        expect_saved("metrics-extras", &page);
        // What a script is called can say too much.
        assert!(s.processes.iter().any(|p| p.script.is_some()));
        assert!(!page.contains("train.py"));
    }

    #[test]
    fn no_series_comes_twice() {
        let (mut s, _) = recorded(EXTRAS, None);
        let drives = &mut s.disk.as_mut().unwrap().drives;
        drives.push(drives[0].clone());
        let page = page("1.2.3", &s, None);
        let mut series: Vec<_> = page
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.rsplit_once(' ').unwrap().0)
            .collect();
        let count = series.len();
        series.sort_unstable();
        series.dedup();
        assert_eq!(series.len(), count);
        assert!(page.contains(r#"{drive="APPLE SSD AP0512Z (2)"}"#));
    }

    /// Figures that are missing must not look like zeros.
    #[test]
    fn without_power_its_metrics_are_left_out() {
        let refused = PowerReading::Unavailable("IOReport refused".to_owned());
        let (s, _) = recorded(QOS, Some(refused));
        let page = page("1.2.3", &s, None);
        expect_saved("metrics-power-unavailable", &page);
        assert!(!page.contains("watts") && !page.contains("thermal"));
    }

    #[test]
    fn names_are_added_up_and_only_the_busiest_listed() {
        let (mut s, _) = recorded(QOS, None);
        let row = |name: &str, cpu: Option<f64>, memory: Option<u64>| {
            let mut row = s.processes[0].clone();
            name.clone_into(&mut row.name);
            row.cpu_pct = cpu;
            row.footprint_bytes = memory;
            row
        };
        let mut rows = vec![
            row("clang", Some(90.0), Some(100)),
            row("clang", Some(60.0), Some(20)),
            row("idle", Some(0.0), Some(5)),
            row("secret", None, None),
            row("no memory", Some(120.0), None),
        ];
        rows.extend((0..12).map(|i| row(&format!("p{i:02}"), Some(1.0), Some(1))));
        s.processes = rows;
        let page = page("1.2.3", &s, None);
        let cores: Vec<_> = page
            .lines()
            .filter(|l| l.starts_with("metron_process_cpu_cores"))
            .collect();
        assert_eq!(cores.len(), 10);
        assert_eq!(cores[0], r#"metron_process_cpu_cores{name="clang"} 1.5"#);
        assert_eq!(
            cores[1],
            r#"metron_process_cpu_cores{name="no memory"} 1.2"#
        );
        assert_eq!(cores[9], r#"metron_process_cpu_cores{name="p07"} 0.01"#);
        assert!(page.contains(r#"metron_process_memory_bytes{name="clang"} 120"#));
        assert!(!page.contains(r#"metron_process_memory_bytes{name="no memory"}"#));
        assert!(!page.contains("idle\"") && !page.contains("secret"));
    }

    #[test]
    fn a_name_cannot_break_out_of_its_label() {
        assert_eq!(escape("a\"} 1\nb\\"), r#"a\"} 1\nb\\"#);
    }
}
