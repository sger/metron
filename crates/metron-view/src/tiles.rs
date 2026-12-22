//! The tiles next to the graph: which there are, whose figure they show, and
//! what their details say.

use std::collections::BTreeSet;

use metron_sampler::{
    BatteryInfo, BatteryState, ClusterSample, CoreSample, DriveInfo, FanInfo, ProcessRow, Snapshot,
    SourceStatus, TierInfo, UsageReading,
};
use serde::{Deserialize, Serialize};

use crate::format;
use crate::list::{disk_per_s, network_per_s};
use crate::sources::power_unavailable_reason;

/// The kinds of tiles the user can show or hide, from left to right. They
/// are saved under the names the Swift app used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TileKind {
    Cores,
    Gpu,
    Memory,
    Network,
    Disk,
    Battery,
    Power,
}

impl TileKind {
    pub const ALL: [Self; 7] = [
        Self::Cores,
        Self::Gpu,
        Self::Memory,
        Self::Network,
        Self::Disk,
        Self::Battery,
        Self::Power,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Cores => "Cores",
            Self::Gpu => "GPU",
            Self::Memory => "Memory",
            Self::Network => "Network",
            Self::Disk => "Disk",
            Self::Battery => "Battery",
            Self::Power => "Power",
        }
    }
}

/// One tile. There is one per cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tile {
    Cluster(u32),
    Gpu,
    Memory,
    Network,
    Disk,
    Battery,
    Power,
}

impl Tile {
    pub fn kind(self) -> TileKind {
        match self {
            Self::Cluster(_) => TileKind::Cores,
            Self::Gpu => TileKind::Gpu,
            Self::Memory => TileKind::Memory,
            Self::Network => TileKind::Network,
            Self::Disk => TileKind::Disk,
            Self::Battery => TileKind::Battery,
            Self::Power => TileKind::Power,
        }
    }

    /// The tiles there is something to show for, without the `hidden` ones:
    /// one per cluster, the fastest tier first, then the others.
    pub fn all(s: &Snapshot, hidden: &BTreeSet<TileKind>) -> Vec<Self> {
        let clusters = s.tiers.iter().flat_map(|tier| {
            let clusters = s.clusters.iter().filter(|c| c.tier == tier.index);
            clusters.map(|c| Self::Cluster(c.cluster_id))
        });
        let battery = s.battery.as_ref().map(|_| Self::Battery);
        clusters
            .chain([Self::Gpu, Self::Memory, Self::Network, Self::Disk])
            .chain(battery)
            .chain([Self::Power])
            .filter(|tile| !hidden.contains(&tile.kind()))
            .collect()
    }

    /// Its details list processes by GPU, which is only read on request.
    pub fn needs_gpu(self) -> bool {
        self == Self::Gpu
    }

    /// The same for the network.
    pub fn needs_network(self) -> bool {
        self == Self::Network
    }

    /// How much of the tile's figure is the process's.
    pub fn share(self, row: &ProcessRow, s: &Snapshot) -> Option<f64> {
        match self {
            Self::Cluster(id) => {
                // macOS splits a process's CPU time by tier, not by cluster,
                // and only on chips with two tiers.
                let Some(top) = row.top_tier_cpu_pct.filter(|_| s.tiers.len() == 2) else {
                    return row.cpu_pct;
                };
                let cluster = s.clusters.iter().find(|c| c.cluster_id == id);
                if cluster.is_some_and(|c| c.tier == 0) {
                    Some(top)
                } else {
                    row.cpu_pct.map(|cpu| (cpu - top).max(0.0))
                }
            }
            Self::Gpu => row.gpu_pct,
            Self::Memory => row.footprint_bytes.map(|b| b as f64),
            Self::Network => network_per_s(row),
            Self::Disk => disk_per_s(row),
            Self::Battery | Self::Power => row.power_w,
        }
    }

    /// A [`share`](Self::share) as text.
    pub fn share_text(self, share: f64) -> String {
        match self {
            Self::Cluster(_) | Self::Gpu => format::percent(share) + "%",
            Self::Memory => format::bytes(share as u64),
            Self::Network | Self::Disk => format::bytes_per_s(share),
            Self::Battery | Self::Power => format::power(share),
        }
    }

    pub fn title(self, s: &Snapshot) -> String {
        if let Self::Cluster(id) = self
            && let Some((_, tier)) = cluster(id, s)
        {
            return if tier.cluster_ids.len() > 1 {
                format!("{} {id}", tier.name)
            } else {
                tier.name.clone()
            };
        }
        self.kind().title().to_owned()
    }

    /// What a tile says when the pointer rests on it.
    pub fn help(self, s: &Snapshot) -> Option<String> {
        let unavailable = || power_unavailable_reason(s).map(str::to_owned);
        match self {
            Self::Cluster(id) => cluster_help(id, s),
            Self::Gpu => gpu_help(s).or_else(unavailable),
            Self::Memory => Some(memory_help(s)),
            Self::Network => Some(
                "Received and sent over Wi-Fi and Ethernet, without traffic within this Mac".into(),
            ),
            Self::Disk => {
                let drive = s.disk.as_ref().and_then(|d| d.drives.first());
                let drive = drive.map(|d| format!("\n{}: {}", d.name, drive_summary(d)));
                Some("Read and written on all drives".to_owned() + &drive.unwrap_or_default())
            }
            Self::Battery => s.battery.as_ref().map(battery_sentence),
            Self::Power => power_help(s).or_else(unavailable),
        }
    }

    /// What fills its graph at least, so that next to nothing looks like it.
    pub fn graph_least(self) -> f64 {
        match self {
            Self::Cluster(_) | Self::Gpu | Self::Memory | Self::Battery => 100.0,
            Self::Network => 100.0 * 1024.0,
            Self::Disk => 1024.0 * 1024.0,
            Self::Power => 5.0,
        }
    }

    /// A value of its graph as text.
    pub fn graph_text(self, value: f64) -> String {
        match self {
            Self::Cluster(_) | Self::Gpu | Self::Memory | Self::Battery => {
                format::whole_percent(value)
            }
            Self::Network | Self::Disk => format::rate(value),
            Self::Power => format::watts(value),
        }
    }
}

fn cluster(id: u32, s: &Snapshot) -> Option<(&ClusterSample, &TierInfo)> {
    let cluster = s.clusters.iter().find(|c| c.cluster_id == id)?;
    let tier = s.tiers.iter().find(|t| t.index == cluster.tier)?;
    Some((cluster, tier))
}

fn cluster_help(id: u32, s: &Snapshot) -> Option<String> {
    let (cluster, tier) = cluster(id, s)?;
    let load = format::whole_percent(cluster.load_pct);
    let mut text = format!("{}, cluster {id}: load {load}", tier.name);
    if let Some(active) = cluster.active_pct {
        let (active, clock) = (format::whole_percent(active), format::mhz(cluster.freq_mhz));
        text += &format!(", active {active}, {clock}");
    }
    if let Some(top) = tier.max_freq_mhz {
        text += &format!(" of {top} MHz");
    }
    if let Some(capacity) = cluster.capacity_pct {
        text += &format!(
            "\nCapacity used: {}. That is load × frequency ÷ top frequency, so a core busy at \
             half speed counts as half.",
            format::whole_percent(capacity)
        );
    }
    Some(text)
}

/// What the bar of a core says when the pointer rests on it.
pub fn core_help(core: &CoreSample) -> String {
    let load = format::whole_percent(core.total_pct);
    let mut text = format!("cpu{}: {load}", core.logical_id);
    if let Some(active) = core.active_pct {
        let (active, clock) = (format::whole_percent(active), format::mhz(core.freq_mhz));
        text += &format!(" · {clock} · active {active}");
    }
    text
}

fn gpu_help(s: &Snapshot) -> Option<String> {
    let gpu = s.gpu.as_ref()?;
    let active = format::whole_percent(gpu.active_pct);
    let mut parts = vec![format!("GPU active {active}"), format::mhz(gpu.freq_mhz)];
    parts.extend(s.power.as_ref().map(|p| format::watts(p.gpu_w)));
    let celsius = s.temps.as_ref().and_then(|t| t.gpu_c);
    parts.extend(celsius.map(format::degrees));
    Some(parts.join(" · "))
}

fn memory_help(s: &Snapshot) -> String {
    let Some(m) = &s.memory else {
        return "Memory figures come from IOReport, which is unavailable".to_owned();
    };
    let of = |used, total| {
        format!(
            "{} of {}",
            format::gigabytes(used),
            format::gigabytes(total)
        )
    };
    let (ram, swap) = (of(m.ram_used, m.ram_total), of(m.swap_used, m.swap_total));
    format!("RAM {ram} · swap {swap}")
}

fn power_help(s: &Snapshot) -> Option<String> {
    let p = s.power.as_ref()?;
    let mut parts = vec![format!("Chip {}", format::watts(p.chip_w))];
    parts.extend(
        p.system_w
            .map(|w| format!("whole system {}", format::watts(w))),
    );
    let celsius = s.temps.as_ref().and_then(|t| t.cpu_c);
    parts.extend(celsius.map(|c| format!("CPU {}", format::degrees(c))));
    parts.extend(
        s.fans
            .iter()
            .map(|fan| format!("{} {}", fan.name, fan_speed(fan))),
    );
    let note = format::cpu_power_note(p).map(|note| format!("\n{note}"));
    Some(parts.join(" · ") + &note.unwrap_or_default())
}

/// "1204 of 4900 rpm".
fn fan_speed(fan: &FanInfo) -> String {
    let top = fan.max_rpm.map_or(String::new(), |m| format!(" of {m}"));
    format!("{}{top} rpm", fan.rpm)
}

/// Whether one of the drives says it is failing.
pub fn drive_warns(s: &Snapshot) -> bool {
    let mut drives = s.disk.iter().flat_map(|d| &d.drives);
    drives.any(|d| d.health.is_some_and(|h| h.warning))
}

/// A drive's health in one sentence.
pub fn drive_summary(drive: &DriveInfo) -> String {
    let Some(h) = &drive.health else {
        return "Not reported by this drive".to_owned();
    };
    let state = if h.warning {
        "The drive reports a problem"
    } else {
        "Healthy"
    };
    format!(
        "{state} · {}% of rated life used · {} written",
        h.used_pct,
        drive_size(h.written_bytes)
    )
}

/// In decimal units, as drives are sold.
fn drive_size(bytes: u64) -> String {
    let tb = bytes as f64 / 1e12;
    if tb >= 1.0 {
        format!("{tb:.1}\u{A0}TB")
    } else {
        format!("{:.0}\u{A0}GB", bytes as f64 / 1e9)
    }
}

/// What the battery does, in one sentence.
pub fn battery_summary(b: &BatteryInfo) -> String {
    match (b.state, b.plugged_in) {
        (BatteryState::Charging, _) => "Charging".to_owned(),
        // The charger is too weak for what the Mac needs right now.
        (BatteryState::Discharging, true) => match battery_watts(b) {
            Some(watts) => format!("Plugged in, but using {watts} from the battery"),
            None => "Plugged in, but using the battery".to_owned(),
        },
        (BatteryState::Discharging, false) => "On battery".to_owned(),
        (BatteryState::Idle, _) if b.charge_pct >= 99.5 => "Full".to_owned(),
        (BatteryState::Idle, _) => "Plugged in, not charging".to_owned(),
    }
}

/// The same in a word or two, for the tile.
pub fn battery_short_summary(b: &BatteryInfo) -> &'static str {
    match b.state {
        BatteryState::Charging => "charging",
        BatteryState::Discharging if b.plugged_in => "weak charger",
        BatteryState::Discharging => "in use",
        BatteryState::Idle if b.charge_pct >= 99.5 => "full",
        BatteryState::Idle => "plugged in",
    }
}

/// The same, and how long it lasts.
fn battery_sentence(b: &BatteryInfo) -> String {
    let left = battery_time_left(b).map(|left| format!(" · {left}"));
    battery_summary(b) + &left.unwrap_or_default()
}

/// "35 m until full", "2 h 41 m left".
pub fn battery_time_left(b: &BatteryInfo) -> Option<String> {
    let time = format::uptime(u64::from(b.minutes_left?) * 60_000);
    match b.state {
        BatteryState::Charging => Some(time + " until full"),
        BatteryState::Discharging => Some(time + " left"),
        BatteryState::Idle => None,
    }
}

/// How fast it charges or empties.
pub fn battery_watts(b: &BatteryInfo) -> Option<String> {
    b.power_w.map(|w| format!("{:.1} W", w.abs()))
}

pub fn battery_is_low(b: &BatteryInfo) -> bool {
    b.charge_pct <= 10.0 && b.state != BatteryState::Charging
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub text: String,
    pub is_warning: bool,
}

/// A tile's figures in words, for its details and for screen readers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileSummary {
    pub value: String,
    pub sentences: Vec<Sentence>,
    /// Names with their values.
    pub figures: Vec<(String, String)>,
    /// What stands above its processes.
    pub list_title: String,
    /// Why there is no list yet, or never.
    pub waiting: Option<String>,
    pub note: Option<String>,
}

impl TileSummary {
    pub fn new(tile: Tile, s: &Snapshot) -> Self {
        let mut summary = Self {
            value: String::new(),
            sentences: Vec::new(),
            figures: Vec::new(),
            list_title: "Busiest processes".to_owned(),
            waiting: None,
            note: None,
        };
        match tile {
            Tile::Cluster(id) => summary.cores(id, s),
            Tile::Gpu => summary.gpu(s),
            Tile::Memory => summary.memory(s),
            Tile::Network => summary.network(s),
            Tile::Disk => summary.disk(s),
            Tile::Battery => summary.battery(s),
            Tile::Power => summary.power(s),
        }
        summary
    }

    /// Everything the tile shows, read aloud.
    pub fn spoken(&self) -> String {
        let sentences = self.sentences.iter().map(|s| s.text.clone());
        let figures = self.figures.iter().map(|(n, v)| format!("{n} {v}"));
        std::iter::once(self.value.clone())
            .chain(sentences)
            .chain(figures)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn add(&mut self, name: &str, value: impl Into<Option<String>>) {
        if let Some(value) = value.into() {
            self.figures.push((name.to_owned(), value));
        }
    }

    fn missing(&mut self) {
        self.value = format::MISSING.to_owned();
    }

    fn cores(&mut self, id: u32, s: &Snapshot) {
        let Some((cluster, tier)) = cluster(id, s) else {
            return;
        };
        self.value = format::whole_percent(cluster.load_pct);
        if cluster.active_pct.is_some() {
            let top = tier
                .max_freq_mhz
                .map_or(String::new(), |m| format!(" of {m}"));
            self.add("Frequency", format::mhz(cluster.freq_mhz) + &top);
        }
        self.add(
            "Capacity used",
            cluster.capacity_pct.map(format::whole_percent),
        );
        self.add("Cores", cluster.logical_ids.len().to_string());
        if s.tiers.len() != 2 {
            return;
        }
        self.list_title = format!("Busiest on {}", tier.name);
        if tier.cluster_ids.len() > 1 {
            self.note = Some(format!(
                "The graph and the processes are for all {} {} cores: macOS doesn't say which \
                 cluster a process ran on.",
                tier.core_count, tier.name
            ));
        }
    }

    fn gpu(&mut self, s: &Snapshot) {
        match &s.gpu {
            Some(gpu) => {
                self.value = format::whole_percent(gpu.active_pct);
                self.add("Frequency", format::mhz(gpu.freq_mhz));
            }
            None => self.missing(),
        }
        self.add("Power", s.power.as_ref().map(|p| format::watts(p.gpu_w)));
        let celsius = s.temps.as_ref().and_then(|t| t.gpu_c);
        self.add("Temperature", celsius.map(format::degrees));
        self.waiting = waiting(s.process_gpu.as_ref());
    }

    fn memory(&mut self, s: &Snapshot) {
        self.list_title = "Largest processes".to_owned();
        self.note = Some("Memory that processes share counts for each of them.".to_owned());
        let Some(m) = &s.memory else {
            return self.missing();
        };
        let of = |used, total| {
            let (used, total) = (format::gigabytes(used), format::gigabytes(total));
            format!("{used} of {total}")
        };
        self.value = format::gigabytes(m.ram_used);
        self.add("Pressure", m.pressure_pct.map(|p| format!("{p}%")));
        self.add("RAM", of(m.ram_used, m.ram_total));
        self.add("Swap", of(m.swap_used, m.swap_total));
    }

    fn network(&mut self, s: &Snapshot) {
        self.waiting = waiting(s.process_network.as_ref());
        self.note = Some(
            "Wi-Fi and Ethernet, without traffic within this Mac. macOS shows network use only \
             for your own processes, so they don't add up to the total."
                .to_owned(),
        );
        let Some(n) = &s.network else {
            return self.missing();
        };
        self.value = format::rate(n.in_per_s + n.out_per_s);
        self.add("Received", format::bytes_per_s(n.in_per_s));
        self.add("Sent", format::bytes_per_s(n.out_per_s));
        let vpn = n.vpn_in_per_s + n.vpn_out_per_s;
        if vpn >= 1.0 {
            self.add("Of it by VPN", format::bytes_per_s(vpn));
        }
    }

    fn disk(&mut self, s: &Snapshot) {
        let Some(d) = &s.disk else {
            return self.missing();
        };
        self.value = format::rate(d.read_per_s + d.written_per_s);
        for drive in &d.drives {
            // One drive needs no name.
            let name = if d.drives.len() > 1 {
                format!("{}: ", drive.name)
            } else {
                String::new()
            };
            self.sentences.push(Sentence {
                text: name + &drive_summary(drive),
                is_warning: drive.health.is_some_and(|h| h.warning),
            });
        }
        self.add("Read", format::bytes_per_s(d.read_per_s));
        self.add("Written", format::bytes_per_s(d.written_per_s));
        if let Some(h) = d.drives.first().and_then(|d| d.health) {
            self.add("Temperature", h.temp_c.map(format::degrees));
            self.add("Spare blocks", format!("{}%", h.spare_pct));
            self.add("Media errors", h.media_errors.to_string());
        }
    }

    fn battery(&mut self, s: &Snapshot) {
        let Some(b) = &s.battery else {
            return self.missing();
        };
        self.list_title = "Most energy".to_owned();
        self.value = format::whole_percent(b.charge_pct);
        self.sentences.push(Sentence {
            text: battery_sentence(b),
            is_warning: battery_is_low(b),
        });
        match b.state {
            BatteryState::Charging => self.add("Charging with", battery_watts(b)),
            BatteryState::Discharging => self.add("Using", battery_watts(b)),
            BatteryState::Idle => {}
        }
        self.add(
            "Maximum capacity",
            b.max_capacity_pct.map(format::whole_percent),
        );
        self.add("Cycles", b.cycles.map(|c| c.to_string()));
        self.add("Temperature", b.temp_c.map(format::degrees));
        self.note =
            Some("Processes use CPU energy only; the display and radios come on top.".to_owned());
    }

    fn power(&mut self, s: &Snapshot) {
        self.list_title = "Most energy".to_owned();
        let Some(p) = &s.power else {
            self.missing();
            if let Some(why) = power_unavailable_reason(s) {
                self.sentences.push(Sentence {
                    text: why.to_owned(),
                    is_warning: false,
                });
            }
            return;
        };
        self.value = format::watts(p.chip_w);
        self.add("CPU", format::cpu_watts(p));
        self.add("GPU", format::watts(p.gpu_w));
        self.add("Neural Engine", format::watts(p.ane_w));
        self.add("Memory", format::watts(p.ram_w));
        self.add("Whole system", p.system_w.map(format::watts));
        let celsius = s.temps.as_ref().and_then(|t| t.cpu_c);
        self.add("CPU temperature", celsius.map(format::degrees));
        for fan in &s.fans {
            self.add(&fan.name, fan_speed(fan));
        }
        self.note = format::cpu_power_note(p);
    }
}

/// GPU and network are only read since the details opened.
fn waiting(reading: Option<&UsageReading>) -> Option<String> {
    match reading {
        Some(UsageReading {
            status: SourceStatus::Unavailable { reason },
            ..
        }) => Some(format!("Unavailable: {reason}")),
        Some(UsageReading {
            interval_ms: Some(_),
            ..
        }) => None,
        _ => Some("Reading…".to_owned()),
    }
}
