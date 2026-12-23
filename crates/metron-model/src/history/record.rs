//! The records themselves. Field names are short because there are 43,200
//! samples a day; a value that wasn't available is left out.

use std::collections::{BTreeMap, HashMap};

use metron_sampler::{CpuPowerSource, ProcessRow, QosClass, Snapshot, ThermalState, UsageReading};
use serde::{Deserialize, Serialize};

use super::{Away, MINUTE_MS};
use crate::{AlertRule, Event, EventKind, InsightRow, Monitor};

/// Version of the format. Within one version fields are only added.
pub const SCHEMA: u32 = 1;
/// A sample lists at most this many processes…
pub const TOP_PROCESSES: usize = 10;
/// …and only those using at least this much CPU.
pub const MIN_CPU_PCT: f64 = 0.5;
/// …plus the ones that used the GPU and the network most, if they aren't
/// among those already…
pub const TOP_OTHERS: usize = 3;
/// …with at least this much.
pub(super) const MIN_GPU_PCT: f64 = 0.5;
pub(super) const MIN_BYTES_PER_S: f64 = 1000.0;
/// A minute lists the names that used at least this much CPU time, started,
/// exited or spiked.
const MIN_CPU_SECONDS: f64 = 0.01;
/// …or read and wrote this much. Nearly everything writes a few blocks now
/// and then…
const MIN_DISK_KIB: u64 = 256;
/// …and those that held this much memory without doing anything.
const MIN_MEMORY_MIB: f64 = 100.0;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * 1024;

/// Drives work in blocks of 4 KiB, so this loses nothing.
fn kib(bytes: u64) -> u64 {
    (bytes + KIB / 2) / KIB
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub(super) fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The first line of a file: what the numbers below it belong to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub schema: u32,
    /// The Metron version that wrote it.
    pub metron: String,
    pub chip: String,
    /// Tier names, in the order of `tiers` in each record.
    pub tiers: Vec<String>,
    /// How many cores the load is a share of. Not in files before 0.4.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cores: Option<u32>,
    /// Only in files of hours: the version of the rules that made them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<u32>,
}

impl Header {
    pub fn new(version: &str, chip: &str, tiers: Vec<String>) -> Self {
        Self {
            schema: SCHEMA,
            metron: version.to_owned(),
            chip: chip.to_owned(),
            tiers,
            cores: None,
            rules: None,
        }
    }

    pub fn with_cores(self, cores: u32) -> Self {
        Self {
            cores: Some(cores),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TierLoad {
    #[serde(rename = "load")]
    pub load_pct: f64,
    #[serde(rename = "mhz", default, skip_serializing_if = "Option::is_none")]
    pub freq_mhz: Option<u32>,
    #[serde(rename = "cap", default, skip_serializing_if = "Option::is_none")]
    pub capacity_pct: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Watts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
    /// The CPU figure is an estimate, not an energy counter.
    #[serde(rename = "est", default, skip_serializing_if = "std::ops::Not::not")]
    pub cpu_estimated: bool,
    pub gpu: f64,
    pub ane: f64,
    pub ram: f64,
    pub chip: f64,
    #[serde(rename = "sys", default, skip_serializing_if = "Option::is_none")]
    pub system: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    #[serde(rename = "used")]
    pub used_mib: u64,
    #[serde(rename = "swap")]
    pub swap_mib: u64,
    #[serde(rename = "press", default, skip_serializing_if = "Option::is_none")]
    pub pressure_pct: Option<u8>,
}

/// Bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traffic {
    #[serde(rename = "in")]
    pub received: u64,
    #[serde(rename = "out")]
    pub sent: u64,
}

/// Bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskTraffic {
    #[serde(rename = "r")]
    pub read: u64,
    #[serde(rename = "w")]
    pub written: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    #[serde(rename = "pct")]
    pub charge_pct: f64,
    /// Into the battery; negative while it is being used up.
    #[serde(rename = "w", default, skip_serializing_if = "Option::is_none")]
    pub power_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleProcess {
    pub pid: i32,
    #[serde(rename = "start", default, skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<u64>,
    pub name: String,
    /// `None` for another user's process, such as the window server.
    #[serde(rename = "cpu", default, skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<f64>,
    /// The part of `cpu_pct` that ran on the fastest tier.
    #[serde(rename = "top", default, skip_serializing_if = "Option::is_none")]
    pub top_tier_cpu_pct: Option<f64>,
    #[serde(rename = "mem", default, skip_serializing_if = "Option::is_none")]
    pub memory_mib: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qos: Option<QosClass>,
    /// Only in samples with a [`Sample::gpu_span_ms`].
    #[serde(rename = "gpu", default, skip_serializing_if = "Option::is_none")]
    pub gpu_pct: Option<f64>,
    /// Only in samples with a [`Sample::net_span_ms`].
    #[serde(rename = "net", default, skip_serializing_if = "Option::is_none")]
    pub traffic: Option<Traffic>,
}

/// An [`Event`] without its time when that is the sample's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    #[serde(rename = "t", default, skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<u64>,
    pub kind: EventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

impl StoredEvent {
    fn new(event: Event, record_ms: u64) -> Self {
        Self {
            time_ms: (event.time_ms != record_ms).then_some(event.time_ms),
            kind: event.kind,
            pid: event.pid,
            name: event.name,
            detail: event.detail,
        }
    }

    /// The event, given the time of the record it is stored in.
    pub fn event(&self, record_ms: u64) -> Event {
        Event {
            time_ms: self.time_ms.unwrap_or(record_ms),
            kind: self.kind,
            pid: self.pid,
            name: self.name.clone(),
            detail: self.detail.clone(),
        }
    }
}

/// One tick of the recorder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Wall clock, Unix ms: the end of the interval the figures cover.
    #[serde(rename = "t")]
    pub time_ms: u64,
    #[serde(rename = "dt")]
    pub interval_ms: u64,
    /// Why there are no records before this one, when there aren't.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<Away>,
    #[serde(rename = "cpu")]
    pub cpu_pct: f64,
    #[serde(rename = "user")]
    pub cpu_user_pct: f64,
    pub tiers: Vec<TierLoad>,
    /// Load of each cluster, %.
    pub clusters: Vec<f64>,
    #[serde(rename = "w", default, skip_serializing_if = "Option::is_none")]
    pub watts: Option<Watts>,
    #[serde(rename = "gpu", default, skip_serializing_if = "Option::is_none")]
    pub gpu_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_c: Option<f64>,
    #[serde(rename = "rpm", default, skip_serializing_if = "Vec::is_empty")]
    pub fans_rpm: Vec<u32>,
    #[serde(rename = "mem", default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal: Option<ThermalState>,
    #[serde(rename = "net", default, skip_serializing_if = "Option::is_none")]
    pub traffic: Option<Traffic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskTraffic>,
    #[serde(rename = "bat", default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<Battery>,
    /// The time before `time_ms` that the processes' GPU figures cover. They
    /// are read less often, so most samples have none.
    #[serde(rename = "gdt", default, skip_serializing_if = "Option::is_none")]
    pub gpu_span_ms: Option<u64>,
    /// The same for their network figures.
    #[serde(rename = "ndt", default, skip_serializing_if = "Option::is_none")]
    pub net_span_ms: Option<u64>,
    /// The busiest processes by CPU, busiest first, then the ones that are
    /// only listed for their GPU or network use.
    #[serde(rename = "procs", default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<SampleProcess>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<StoredEvent>,
}

impl Sample {
    pub fn new(s: &Snapshot, thermal: Option<ThermalState>, events: Vec<Event>) -> Self {
        let span = |r: &Option<UsageReading>| Some(r.as_ref()?.interval_ms?.round() as u64);
        Self {
            time_ms: s.taken_at_ms,
            interval_ms: s.interval_ms.round() as u64,
            away: Vec::new(),
            cpu_pct: round1(s.cpu_total_pct),
            cpu_user_pct: round1(s.cpu_user_pct),
            tiers: s
                .tiers
                .iter()
                .map(|t| TierLoad {
                    load_pct: round1(t.load_pct),
                    freq_mhz: t.freq_mhz,
                    capacity_pct: t.capacity_pct.map(round1),
                })
                .collect(),
            clusters: s.clusters.iter().map(|c| round1(c.load_pct)).collect(),
            watts: s.power.as_ref().map(|p| Watts {
                cpu: p.cpu_w.map(round2),
                cpu_estimated: p.cpu_source == CpuPowerSource::Estimated,
                gpu: round2(p.gpu_w),
                ane: round2(p.ane_w),
                ram: round2(p.ram_w),
                chip: round2(p.chip_w),
                system: p.system_w.map(round2),
            }),
            gpu_pct: s.gpu.as_ref().map(|g| round1(g.active_pct)),
            cpu_c: s.temps.as_ref().and_then(|t| t.cpu_c).map(round1),
            gpu_c: s.temps.as_ref().and_then(|t| t.gpu_c).map(round1),
            fans_rpm: s.fans.iter().map(|f| f.rpm).collect(),
            memory: s.memory.as_ref().map(|m| Memory {
                used_mib: m.ram_used / MIB,
                swap_mib: m.swap_used / MIB,
                pressure_pct: m.pressure_pct,
            }),
            thermal,
            traffic: s.network.map(|n| Traffic {
                received: n.in_per_s.round() as u64,
                sent: n.out_per_s.round() as u64,
            }),
            disk: s.disk.as_ref().map(|d| DiskTraffic {
                read: d.read_per_s.round() as u64,
                written: d.written_per_s.round() as u64,
            }),
            battery: s.battery.as_ref().map(|b| Battery {
                charge_pct: b.charge_pct,
                power_w: b.power_w.map(round2),
            }),
            gpu_span_ms: span(&s.process_gpu),
            net_span_ms: span(&s.process_network),
            processes: listed(s)
                .into_iter()
                .map(|p| SampleProcess {
                    pid: p.pid,
                    start_time_ms: p.start_time_ms,
                    name: p.name.clone(),
                    cpu_pct: p.cpu_pct.map(round1),
                    top_tier_cpu_pct: p.top_tier_cpu_pct.map(round1),
                    memory_mib: p.footprint_bytes.map(|b| b / MIB),
                    qos: p.qos,
                    gpu_pct: p.gpu_pct.map(round1),
                    traffic: traffic(p),
                })
                .collect(),
            events: events
                .into_iter()
                .map(|e| StoredEvent::new(e, s.taken_at_ms))
                .collect(),
        }
    }
}

fn traffic(p: &ProcessRow) -> Option<Traffic> {
    Some(Traffic {
        received: p.net_in_per_s?.round() as u64,
        sent: p.net_out_per_s?.round() as u64,
    })
}

/// The processes a sample keeps.
fn listed(s: &Snapshot) -> Vec<&ProcessRow> {
    let top = |figure: fn(&ProcessRow) -> Option<f64>, min: f64, count: usize| {
        let mut busy: Vec<_> = s
            .processes
            .iter()
            .filter_map(|p| Some((figure(p).filter(|&v| v >= min)?, p)))
            .collect();
        busy.sort_by(|(a, p), (b, q)| b.total_cmp(a).then(p.pid.cmp(&q.pid)));
        busy.truncate(count);
        busy.into_iter().map(|(_, p)| p)
    };
    let mut listed: Vec<_> = top(|p| p.cpu_pct, MIN_CPU_PCT, TOP_PROCESSES).collect();
    let network = |p: &ProcessRow| Some(p.net_in_per_s? + p.net_out_per_s?);
    let others = top(|p| p.gpu_pct, MIN_GPU_PCT, TOP_OTHERS).chain(top(
        network,
        MIN_BYTES_PER_S,
        TOP_OTHERS,
    ));
    for p in others {
        if !listed.iter().any(|q| q.pid == p.pid) {
            listed.push(p);
        }
    }
    listed
}

/// Average over the minute, weighted by each sample's length, and the peak.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mean {
    pub avg: f64,
    pub max: f64,
}

impl Mean {
    /// One value on its own.
    pub fn of(value: f64) -> Self {
        Self {
            avg: value,
            max: value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MinuteTier {
    #[serde(rename = "load")]
    pub load_pct: Mean,
    #[serde(rename = "cap", default, skip_serializing_if = "Option::is_none")]
    pub capacity_pct: Option<Mean>,
}

/// Every process of one name together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MinuteProcess {
    pub name: String,
    #[serde(rename = "s")]
    pub cpu_seconds: f64,
    #[serde(rename = "peak")]
    pub peak_cpu_pct: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub starts: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub exits: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub spikes: u32,
    #[serde(rename = "gpu_s", default, skip_serializing_if = "is_default")]
    pub gpu_seconds: f64,
    #[serde(rename = "in", default, skip_serializing_if = "is_default")]
    pub received_bytes: u64,
    #[serde(rename = "out", default, skip_serializing_if = "is_default")]
    pub sent_bytes: u64,
    /// From and to the drives.
    #[serde(rename = "rd", default, skip_serializing_if = "is_default")]
    pub read_kib: u64,
    #[serde(rename = "wr", default, skip_serializing_if = "is_default")]
    pub written_kib: u64,
    /// While any of them ran.
    #[serde(rename = "mem", default, skip_serializing_if = "Option::is_none")]
    pub memory_mib: Option<Mean>,
    /// The most of them that ran at once, when it was more than one.
    #[serde(rename = "n", default, skip_serializing_if = "is_default")]
    pub most_processes: u32,
    /// Only in hours: the start of the minute with the peak.
    #[serde(rename = "peak_t", default, skip_serializing_if = "Option::is_none")]
    pub peak_time_ms: Option<u64>,
    /// Only in hours, which don't list spikes one by one.
    #[serde(rename = "spike_t", default, skip_serializing_if = "Option::is_none")]
    pub last_spike_ms: Option<u64>,
}

/// A [`MinuteProcess`] that borrows its name, wherever it is kept.
#[derive(Debug, Clone, Copy)]
pub(super) struct Part<'a> {
    pub name: &'a str,
    pub cpu_seconds: f64,
    pub peak_cpu_pct: f64,
    pub starts: u32,
    pub exits: u32,
    pub spikes: u32,
    pub gpu_seconds: f64,
    pub received_bytes: u64,
    pub sent_bytes: u64,
    pub read_kib: u64,
    pub written_kib: u64,
    pub memory_mib: Option<Mean>,
    pub most_processes: u32,
    pub peak_time_ms: Option<u64>,
    pub last_spike_ms: Option<u64>,
}

impl MinuteProcess {
    pub(super) fn part(&self) -> Part<'_> {
        Part {
            name: &self.name,
            cpu_seconds: self.cpu_seconds,
            peak_cpu_pct: self.peak_cpu_pct,
            starts: self.starts,
            exits: self.exits,
            spikes: self.spikes,
            gpu_seconds: self.gpu_seconds,
            received_bytes: self.received_bytes,
            sent_bytes: self.sent_bytes,
            read_kib: self.read_kib,
            written_kib: self.written_kib,
            memory_mib: self.memory_mib,
            most_processes: self.most_processes,
            peak_time_ms: self.peak_time_ms,
            last_spike_ms: self.last_spike_ms,
        }
    }
}

impl From<Part<'_>> for MinuteProcess {
    fn from(p: Part<'_>) -> Self {
        Self {
            name: p.name.to_owned(),
            cpu_seconds: p.cpu_seconds,
            peak_cpu_pct: p.peak_cpu_pct,
            starts: p.starts,
            exits: p.exits,
            spikes: p.spikes,
            gpu_seconds: p.gpu_seconds,
            received_bytes: p.received_bytes,
            sent_bytes: p.sent_bytes,
            read_kib: p.read_kib,
            written_kib: p.written_kib,
            memory_mib: p.memory_mib,
            most_processes: p.most_processes,
            peak_time_ms: p.peak_time_ms,
            last_spike_ms: p.last_spike_ms,
        }
    }
}

pub(super) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// One wall-clock minute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Minute {
    /// Start of the minute, Unix ms.
    #[serde(rename = "t")]
    pub time_ms: u64,
    /// How much of it was recorded, in ms.
    #[serde(rename = "dt")]
    pub covered_ms: u64,
    /// Put together from samples, because the recorder stopped before it
    /// wrote this minute: `processes` only knows each sample's busiest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rebuilt: bool,
    /// Why there are no records before it, or before a part of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<Away>,
    #[serde(rename = "cpu")]
    pub cpu_pct: Mean,
    pub tiers: Vec<MinuteTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_w: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chip_w: Option<Mean>,
    #[serde(rename = "sys_w", default, skip_serializing_if = "Option::is_none")]
    pub system_w: Option<Mean>,
    #[serde(rename = "gpu", default, skip_serializing_if = "Option::is_none")]
    pub gpu_pct: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_c: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_c: Option<Mean>,
    /// The speed of each fan.
    #[serde(rename = "rpm", default, skip_serializing_if = "Vec::is_empty")]
    pub fans_rpm: Vec<Mean>,
    #[serde(rename = "mem", default, skip_serializing_if = "Option::is_none")]
    pub memory_used_mib: Option<Mean>,
    #[serde(rename = "swap", default, skip_serializing_if = "Option::is_none")]
    pub swap_mib: Option<Mean>,
    #[serde(rename = "press", default, skip_serializing_if = "Option::is_none")]
    pub pressure_pct: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_in: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_out: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_r: Option<Mean>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_w: Option<Mean>,
    /// Charge, %.
    #[serde(rename = "bat", default, skip_serializing_if = "Option::is_none")]
    pub battery_pct: Option<Mean>,
    /// Watts into the battery; negative while it is being used up.
    #[serde(rename = "bat_w", default, skip_serializing_if = "Option::is_none")]
    pub battery_w: Option<Mean>,
    /// The worst state seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal: Option<ThermalState>,
    /// By name.
    #[serde(rename = "procs", default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<MinuteProcess>,
    /// Spikes, alerts and thermal changes; starts and exits are only counted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<StoredEvent>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct MeanBuilder {
    sum: f64,
    weight: f64,
    max: Option<f64>,
}

impl MeanBuilder {
    fn add(&mut self, value: Option<f64>, weight: f64) {
        self.add_mean(value.map(Mean::of), weight);
    }

    pub(super) fn add_mean(&mut self, mean: Option<Mean>, weight: f64) {
        if let Some(m) = mean {
            self.sum += m.avg * weight;
            self.weight += weight;
            self.max = Some(self.max.map_or(m.max, |max| max.max(m.max)));
        }
    }

    pub(super) fn finish(self) -> Option<Mean> {
        Some(Mean {
            avg: round2(self.sum / self.weight),
            max: self.max?,
        })
    }
}

/// Adds up the samples of one minute, or the minutes of one hour.
#[derive(Debug, Default)]
pub(super) struct MinuteBuilder {
    time_ms: u64,
    covered_ms: u64,
    away: Vec<Away>,
    cpu: MeanBuilder,
    tiers: Vec<(MeanBuilder, MeanBuilder)>,
    cpu_w: MeanBuilder,
    chip_w: MeanBuilder,
    system_w: MeanBuilder,
    gpu: MeanBuilder,
    cpu_c: MeanBuilder,
    gpu_c: MeanBuilder,
    fans: Vec<MeanBuilder>,
    memory: MeanBuilder,
    swap: MeanBuilder,
    pressure: MeanBuilder,
    net_in: MeanBuilder,
    net_out: MeanBuilder,
    disk_r: MeanBuilder,
    disk_w: MeanBuilder,
    battery: MeanBuilder,
    battery_w: MeanBuilder,
    thermal: Option<ThermalState>,
    events: Vec<StoredEvent>,
}

/// The minute `time_ms` falls in.
pub(super) fn minute_of(time_ms: u64) -> u64 {
    time_ms - time_ms % MINUTE_MS
}

impl MinuteBuilder {
    pub(super) fn new(time_ms: u64) -> Self {
        Self {
            time_ms: minute_of(time_ms),
            ..Self::default()
        }
    }

    pub(super) fn add(&mut self, s: &Sample) {
        // A weight of 0 would lose the sample (and divide by zero).
        let w = s.interval_ms.max(1) as f64;
        self.covered_ms += s.interval_ms;
        self.away.extend(&s.away);
        self.cpu.add(Some(s.cpu_pct), w);
        if self.tiers.len() < s.tiers.len() {
            self.tiers.resize_with(s.tiers.len(), Default::default);
        }
        for ((load, capacity), t) in self.tiers.iter_mut().zip(&s.tiers) {
            load.add(Some(t.load_pct), w);
            capacity.add(t.capacity_pct, w);
        }
        self.cpu_w.add(s.watts.and_then(|p| p.cpu), w);
        self.chip_w.add(s.watts.map(|p| p.chip), w);
        self.system_w.add(s.watts.and_then(|p| p.system), w);
        self.gpu.add(s.gpu_pct, w);
        self.cpu_c.add(s.cpu_c, w);
        self.gpu_c.add(s.gpu_c, w);
        let fans = s.fans_rpm.iter().map(|&rpm| Mean::of(f64::from(rpm)));
        self.add_fans(fans, w);
        self.memory.add(s.memory.map(|m| m.used_mib as f64), w);
        self.swap.add(s.memory.map(|m| m.swap_mib as f64), w);
        let pressure = s.memory.and_then(|m| m.pressure_pct);
        self.pressure.add(pressure.map(f64::from), w);
        self.net_in.add(s.traffic.map(|t| t.received as f64), w);
        self.net_out.add(s.traffic.map(|t| t.sent as f64), w);
        self.disk_r.add(s.disk.map(|d| d.read as f64), w);
        self.disk_w.add(s.disk.map(|d| d.written as f64), w);
        self.battery.add(s.battery.map(|b| b.charge_pct), w);
        self.battery_w.add(s.battery.and_then(|b| b.power_w), w);
        self.thermal = self.thermal.max(s.thermal);
        self.events.extend(
            s.events
                .iter()
                .filter(|e| {
                    matches!(
                        e.kind,
                        EventKind::Spike | EventKind::Alert | EventKind::Thermal
                    )
                })
                .map(|e| StoredEvent::new(e.event(s.time_ms), self.time_ms)),
        );
    }

    /// Everything but the processes and events.
    pub(super) fn add_minute(&mut self, m: &Minute) {
        let w = m.covered_ms.max(1) as f64;
        self.covered_ms += m.covered_ms;
        self.away.extend(&m.away);
        self.cpu.add_mean(Some(m.cpu_pct), w);
        if self.tiers.len() < m.tiers.len() {
            self.tiers.resize_with(m.tiers.len(), Default::default);
        }
        for ((load, capacity), t) in self.tiers.iter_mut().zip(&m.tiers) {
            load.add_mean(Some(t.load_pct), w);
            capacity.add_mean(t.capacity_pct, w);
        }
        self.add_fans(m.fans_rpm.iter().copied(), w);
        for (builder, mean) in [
            (&mut self.cpu_w, m.cpu_w),
            (&mut self.chip_w, m.chip_w),
            (&mut self.system_w, m.system_w),
            (&mut self.gpu, m.gpu_pct),
            (&mut self.cpu_c, m.cpu_c),
            (&mut self.gpu_c, m.gpu_c),
            (&mut self.memory, m.memory_used_mib),
            (&mut self.swap, m.swap_mib),
            (&mut self.pressure, m.pressure_pct),
            (&mut self.net_in, m.net_in),
            (&mut self.net_out, m.net_out),
            (&mut self.disk_r, m.disk_r),
            (&mut self.disk_w, m.disk_w),
            (&mut self.battery, m.battery_pct),
            (&mut self.battery_w, m.battery_w),
        ] {
            builder.add_mean(mean, w);
        }
        self.thermal = self.thermal.max(m.thermal);
    }

    fn add_fans(&mut self, fans: impl ExactSizeIterator<Item = Mean>, weight: f64) {
        if self.fans.len() < fans.len() {
            self.fans.resize_with(fans.len(), Default::default);
        }
        for (builder, mean) in self.fans.iter_mut().zip(fans) {
            builder.add_mean(Some(mean), weight);
        }
    }

    pub(super) fn finish(self, processes: Vec<MinuteProcess>) -> Minute {
        let none = Mean { avg: 0.0, max: 0.0 };
        Minute {
            time_ms: self.time_ms,
            covered_ms: self.covered_ms,
            rebuilt: false,
            away: self.away,
            cpu_pct: self.cpu.finish().unwrap_or(none),
            tiers: self
                .tiers
                .into_iter()
                .map(|(load, capacity)| MinuteTier {
                    load_pct: load.finish().unwrap_or(none),
                    capacity_pct: capacity.finish(),
                })
                .collect(),
            cpu_w: self.cpu_w.finish(),
            chip_w: self.chip_w.finish(),
            system_w: self.system_w.finish(),
            gpu_pct: self.gpu.finish(),
            cpu_c: self.cpu_c.finish(),
            gpu_c: self.gpu_c.finish(),
            fans_rpm: self
                .fans
                .into_iter()
                .map(|f| f.finish().unwrap_or(none))
                .collect(),
            memory_used_mib: self.memory.finish(),
            swap_mib: self.swap.finish(),
            pressure_pct: self.pressure.finish(),
            net_in: self.net_in.finish(),
            net_out: self.net_out.finish(),
            disk_r: self.disk_r.finish(),
            disk_w: self.disk_w.finish(),
            battery_pct: self.battery.finish(),
            battery_w: self.battery_w.finish(),
            thermal: self.thermal,
            processes,
            events: self.events,
        }
    }
}

/// A minute from its samples alone.
pub(super) fn rebuild(samples: &[Sample]) -> Option<Minute> {
    let mut builder = MinuteBuilder::new(samples.first()?.time_ms);
    let mut names: BTreeMap<&str, MinuteProcess> = BTreeMap::new();
    for s in samples {
        builder.add(s);
        let mut tick: BTreeMap<&str, f64> = BTreeMap::new();
        for p in &s.processes {
            if let Some(cpu) = p.cpu_pct {
                *tick.entry(&p.name).or_default() += cpu;
            }
            let row = names.entry(&p.name).or_default();
            if let (Some(gpu), Some(ms)) = (p.gpu_pct, s.gpu_span_ms) {
                row.gpu_seconds += gpu / 100.0 * (ms as f64 / 1000.0);
            }
            if let (Some(t), Some(ms)) = (p.traffic, s.net_span_ms) {
                row.received_bytes += t.received * ms / 1000;
                row.sent_bytes += t.sent * ms / 1000;
            }
        }
        for (name, cpu) in tick {
            let row = names.entry(name).or_default();
            row.cpu_seconds += cpu / 100.0 * (s.interval_ms as f64 / 1000.0);
            row.peak_cpu_pct = row.peak_cpu_pct.max(cpu);
        }
        // A flood summary has no pid and no process name.
        for e in s.events.iter().filter(|e| e.pid.is_some()) {
            let row = names.entry(&e.name).or_default();
            match e.kind {
                EventKind::Started => row.starts += 1,
                EventKind::Exited => row.exits += 1,
                EventKind::Spike => row.spikes += 1,
                _ => {}
            }
        }
    }
    let processes = names
        .into_iter()
        .map(|(name, row)| MinuteProcess {
            name: name.to_owned(),
            cpu_seconds: round2(row.cpu_seconds),
            peak_cpu_pct: round1(row.peak_cpu_pct),
            gpu_seconds: round2(row.gpu_seconds),
            ..row
        })
        .filter(worth_keeping)
        .collect();
    Some(Minute {
        rebuilt: true,
        ..builder.finish(processes)
    })
}

fn worth_keeping(p: &MinuteProcess) -> bool {
    p.cpu_seconds.max(p.gpu_seconds) >= MIN_CPU_SECONDS
        || p.starts + p.exits + p.spikes > 0
        || p.received_bytes + p.sent_bytes > 0
        || p.read_kib + p.written_kib >= MIN_DISK_KIB
        || p.memory_mib.is_some_and(|m| m.avg >= MIN_MEMORY_MIB)
}

impl From<InsightRow> for MinuteProcess {
    fn from(row: InsightRow) -> Self {
        Self {
            name: row.name,
            cpu_seconds: round2(row.cpu_seconds),
            peak_cpu_pct: round1(row.peak_cpu_pct),
            starts: row.starts,
            exits: row.exits,
            spikes: row.spikes,
            gpu_seconds: round2(row.gpu_seconds),
            received_bytes: row.received_bytes,
            sent_bytes: row.sent_bytes,
            read_kib: kib(row.read_bytes),
            written_kib: kib(row.written_bytes),
            memory_mib: row.memory_bytes.map(|m| Mean {
                avg: (m.avg / MIB as f64).round(),
                max: (m.max / MIB as f64).round(),
            }),
            most_processes: if row.most_processes > 1 {
                row.most_processes
            } else {
                0
            },
            peak_time_ms: None,
            last_spike_ms: None,
        }
    }
}

/// What the processes of each name used over many minutes.
#[derive(Debug, Default)]
pub(super) struct Names(HashMap<String, Total>);

#[derive(Debug, Default)]
struct Total {
    sum: MinuteProcess,
    memory: MeanBuilder,
}

impl Names {
    /// `m` is what `parts` belong to; its own processes aren't looked at.
    pub(super) fn add<'a>(&mut self, m: &Minute, parts: impl Iterator<Item = Part<'a>>) {
        for p in parts {
            let total = self.total(p.name);
            let sum = &mut total.sum;
            sum.cpu_seconds += p.cpu_seconds;
            if p.peak_cpu_pct > sum.peak_cpu_pct {
                sum.peak_cpu_pct = p.peak_cpu_pct;
                sum.peak_time_ms = p.peak_time_ms.or(Some(m.time_ms));
            }
            sum.starts += p.starts;
            sum.exits += p.exits;
            sum.spikes += p.spikes;
            sum.gpu_seconds += p.gpu_seconds;
            sum.received_bytes += p.received_bytes;
            sum.sent_bytes += p.sent_bytes;
            sum.read_kib += p.read_kib;
            sum.written_kib += p.written_kib;
            sum.most_processes = sum.most_processes.max(p.most_processes);
            sum.last_spike_ms = sum.last_spike_ms.max(p.last_spike_ms);
            total
                .memory
                .add_mean(p.memory_mib, m.covered_ms.max(1) as f64);
        }
        for e in m.events.iter().filter(|e| e.kind == EventKind::Spike) {
            // One that isn't listed used nothing, which can't be a spike.
            if let Some(total) = self.0.get_mut(&e.name) {
                let time = Some(e.time_ms.unwrap_or(m.time_ms));
                total.sum.last_spike_ms = total.sum.last_spike_ms.max(time);
            }
        }
    }

    fn total(&mut self, name: &str) -> &mut Total {
        if !self.0.contains_key(name) {
            self.0.insert(name.to_owned(), Total::default());
        }
        self.0.get_mut(name).expect("inserted above")
    }

    /// By name.
    pub(super) fn finish(self) -> Vec<MinuteProcess> {
        let mut rows: Vec<_> = self
            .0
            .into_iter()
            .map(|(name, total)| MinuteProcess {
                name,
                cpu_seconds: round2(total.sum.cpu_seconds),
                gpu_seconds: round2(total.sum.gpu_seconds),
                memory_mib: total.memory.finish(),
                ..total.sum
            })
            .collect();
        rows.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rows
    }
}

impl From<MinuteProcess> for InsightRow {
    fn from(p: MinuteProcess) -> Self {
        Self {
            name: p.name,
            cpu_seconds: p.cpu_seconds,
            peak_cpu_pct: p.peak_cpu_pct,
            peak_time_ms: p.peak_time_ms,
            spikes: p.spikes,
            last_spike_ms: p.last_spike_ms,
            starts: p.starts,
            exits: p.exits,
            gpu_seconds: p.gpu_seconds,
            received_bytes: p.received_bytes,
            sent_bytes: p.sent_bytes,
            read_bytes: p.read_kib * KIB,
            written_bytes: p.written_kib * KIB,
            memory_bytes: p.memory_mib.map(|m| Mean {
                avg: m.avg * MIB as f64,
                max: m.max * MIB as f64,
            }),
            most_processes: p.most_processes,
        }
    }
}

/// What one tick adds to the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Records {
    pub sample: Sample,
    /// The minute before, when this tick is the first of a new one.
    pub minute: Option<Minute>,
}

/// Turns snapshots into records: runs the [`Monitor`], adds thermal events
/// and adds up minutes.
#[derive(Debug, Default)]
pub struct Recorder {
    monitor: Monitor,
    minute: Option<MinuteBuilder>,
    thermal: Option<ThermalState>,
    away: Vec<Away>,
}

impl Recorder {
    /// Why nothing was recorded before the next snapshot.
    pub fn was_away(&mut self, away: impl IntoIterator<Item = Away>) {
        self.away.extend(away);
    }

    pub fn set_rules(&mut self, rules: Vec<AlertRule>) {
        self.monitor.set_rules(rules);
    }

    pub fn ingest(&mut self, s: &Snapshot, thermal: Option<ThermalState>) -> Records {
        // Close the last minute before this tick's CPU time is added.
        let time = s.taken_at_ms;
        let done = self.minute.take_if(|m| m.time_ms != minute_of(time));
        let minute = done.map(|m| {
            let rows = self.monitor.take_insights().into_iter();
            m.finish(
                rows.map(MinuteProcess::from)
                    .filter(worth_keeping)
                    .collect(),
            )
        });

        let tick = self.monitor.ingest(s);
        let mut events = tick.events;
        events.extend(tick.alerts.into_iter().map(|a| a.event));
        if let (Some(was), Some(now)) = (self.thermal, thermal)
            && was != now
        {
            events.push(Event {
                time_ms: time,
                kind: EventKind::Thermal,
                pid: None,
                name: format!("Thermal state {}", now.name()),
                detail: format!("was {}", was.name()),
            });
        }
        self.thermal = thermal.or(self.thermal);

        let mut sample = Sample::new(s, thermal, events);
        sample.away = std::mem::take(&mut self.away);
        self.minute
            .get_or_insert_with(|| MinuteBuilder::new(time))
            .add(&sample);
        Records { sample, minute }
    }
}
