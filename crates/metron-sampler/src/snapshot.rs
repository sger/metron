//! Raw samples in, finished numbers out. Pure functions only: no clocks, no
//! syscalls, so tests can feed recorded fixtures synchronously.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::apps::{self, AppInfo};
use crate::power::{CoreActivity, active_weighted_mhz, capacity_pct, map_cores, mean_active_pct};
use crate::raw::{
    CpuPowerSource, FanInfo, PowerReading, QosTimes, RawCoreTicks, RawProcess, RawRusage, RawSample,
};
use crate::system::{self, BatteryInfo, DiskInfo, NetworkInfo};
use crate::topology::{Topology, TopologySource};
use crate::usage::UsageReading;
use crate::{Error, Result};

/// One tick's worth of finished numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Wall clock of the newer sample, ms since the Unix epoch.
    pub taken_at_ms: u64,
    /// Time between the two samples this snapshot was built from.
    pub interval_ms: f64,
    pub chip: String,
    pub topology_source: TopologySource,
    pub tiers: Vec<TierInfo>,
    /// Ordered by cluster id.
    pub clusters: Vec<ClusterSample>,
    /// Indexed by logical CPU id.
    pub cores: Vec<CoreSample>,
    /// Whether frequency, residency, power, temperature and memory figures
    /// (IOReport/SMC via macmon) are available this tick.
    pub power_status: SourceStatus,
    /// Why per-core frequency/residency could not be matched, if so.
    pub power_note: Option<String>,
    pub power: Option<PowerInfo>,
    pub gpu: Option<GpuInfo>,
    pub temps: Option<Temps>,
    /// Empty on fanless Macs and when power is unavailable.
    #[serde(default)]
    pub fans: Vec<FanInfo>,
    pub memory: Option<MemoryInfo>,
    #[serde(default)]
    pub network: Option<NetworkInfo>,
    #[serde(default)]
    pub disk: Option<DiskInfo>,
    /// `None` on a Mac without a battery.
    #[serde(default)]
    pub battery: Option<BatteryInfo>,
    /// Whether this tick has a new `gpu_pct` for the processes; `None` when
    /// it wasn't read. See [`Extras`](crate::Extras).
    #[serde(default)]
    pub process_gpu: Option<UsageReading>,
    /// The same for `net_in_per_s` and `net_out_per_s`.
    #[serde(default)]
    pub process_network: Option<UsageReading>,
    /// The apps the processes belong to.
    #[serde(default)]
    pub apps: Vec<AppInfo>,
    /// Ordered by pid.
    pub processes: Vec<ProcessRow>,
    /// Average over all cores, 0–100.
    pub cpu_user_pct: f64,
    pub cpu_system_pct: f64,
    pub cpu_total_pct: f64,
    pub process_count: usize,
    /// Sum over processes whose thread count could be read.
    pub thread_count: u64,
    pub restricted_count: usize,
    /// 1, 5 and 15 minute load averages, when readable.
    #[serde(default)]
    pub load_avg: Option<[f64; 3]>,
    /// When the machine booted, Unix ms.
    #[serde(default)]
    pub boot_time_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierInfo {
    /// perflevel index; 0 is the fastest tier.
    pub index: usize,
    /// From `hw.perflevelN.name`.
    pub name: String,
    pub core_count: u32,
    pub cluster_ids: Vec<u32>,
    /// Average load over the tier's cores, 0–100.
    pub load_pct: f64,
    /// Average frequency while active; `None` if idle or unavailable.
    pub freq_mhz: Option<u32>,
    /// Mean active residency over the tier's cores, 0–100.
    pub active_pct: Option<f64>,
    /// The tier's top frequency.
    #[serde(default)]
    pub max_freq_mhz: Option<u32>,
    /// Share of the tier's capacity in use, 0–100: load × frequency ÷
    /// top frequency.
    #[serde(default)]
    pub capacity_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterSample {
    pub cluster_id: u32,
    /// Index into [`Snapshot::tiers`].
    pub tier: usize,
    pub logical_ids: Vec<u32>,
    /// Average load over the cluster's cores, 0–100.
    pub load_pct: f64,
    /// Average frequency while active; `None` if idle or unavailable.
    pub freq_mhz: Option<u32>,
    /// Mean active residency, 0–100.
    pub active_pct: Option<f64>,
    /// Share of the cluster's capacity in use, 0–100.
    #[serde(default)]
    pub capacity_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoreSample {
    pub logical_id: u32,
    /// Index into [`Snapshot::tiers`].
    pub tier: usize,
    pub cluster_id: u32,
    /// User + nice ticks, 0–100.
    pub user_pct: f64,
    pub system_pct: f64,
    pub total_pct: f64,
    /// Average frequency while active; `None` if idle or unavailable.
    pub freq_mhz: Option<u32>,
    /// Active residency, 0–100 (hardware view; compare with `total_pct`).
    pub active_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SourceStatus {
    Available,
    Unavailable {
        reason: String,
    },
    /// Turned off with [`Sampler::set_power`](crate::Sampler::set_power).
    NotRead,
}

/// Power over the interval, watts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerInfo {
    /// `None` when the counter reads zero while cores are busy: it is
    /// missing or frozen, not idle.
    pub cpu_w: Option<f64>,
    #[serde(default)]
    pub cpu_source: CpuPowerSource,
    /// Time since the CPU figure last changed; 0 when fresh. Filled in by the
    /// [`Sampler`](crate::Sampler).
    #[serde(default)]
    pub cpu_age_ms: u64,
    pub gpu_w: f64,
    pub ane_w: f64,
    pub ram_w: f64,
    /// Whole SoC: CPU + GPU + ANE + DRAM + other rails.
    pub chip_w: f64,
    /// Whole machine from the SMC, when reported.
    pub system_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuInfo {
    /// Average frequency while active; `None` if idle.
    pub freq_mhz: Option<u32>,
    pub active_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Temps {
    pub cpu_c: Option<f64>,
    pub gpu_c: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub ram_total: u64,
    pub ram_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub pressure_pct: Option<u8>,
}

/// Which read failed for a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldSource {
    /// `proc_pidinfo(PROC_PIDTBSDINFO)`: ppid, name, user, nice.
    BsdInfo,
    /// `proc_pidinfo(PROC_PIDTASKINFO)`: threads (and CPU time fallback).
    TaskInfo,
    /// `proc_pid_rusage`: CPU time, footprint, disk, wakeups, energy.
    Rusage,
    /// `pbi_flags` of `PROC_PIDTBSDINFO`: demoted flag.
    DarwinBg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedField {
    pub source: FieldSource,
    pub errno: i32,
}

/// A process's BSD state (`p_stat`). macOS reports a multi-threaded process
/// as `Running` whether or not a thread is on a core, so only `Stopped` and
/// `Zombie` say much on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessStatus {
    /// Being created (`SIDL`).
    Idle,
    Running,
    Sleeping,
    /// Stopped by a signal or a debugger (`SSTOP`).
    Stopped,
    /// Exited, waiting for its parent to reap it (`SZOMB`).
    Zombie,
}

impl ProcessStatus {
    /// From the raw `p_stat` value; `None` for values macOS doesn't define.
    pub fn from_raw(stat: u32) -> Option<Self> {
        match stat {
            1 => Some(Self::Idle),
            2 => Some(Self::Running),
            3 => Some(Self::Sleeping),
            4 => Some(Self::Stopped),
            5 => Some(Self::Zombie),
            _ => None,
        }
    }
}

/// Quality-of-service class: how urgent macOS considers a thread's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QosClass {
    UserInteractive,
    UserInitiated,
    Default,
    Utility,
    Background,
    Maintenance,
    /// The threads never asked for a QoS.
    Unspecified,
}

impl QosClass {
    /// `user_interactive`, …, as in the JSON output.
    pub fn name(self) -> &'static str {
        match self {
            Self::UserInteractive => "user_interactive",
            Self::UserInitiated => "user_initiated",
            Self::Default => "default",
            Self::Utility => "utility",
            Self::Background => "background",
            Self::Maintenance => "maintenance",
            Self::Unspecified => "unspecified",
        }
    }
}

impl QosTimes {
    /// Every class with its time, most urgent first.
    pub fn by_class(&self) -> [(QosClass, u64); 7] {
        [
            (QosClass::UserInteractive, self.user_interactive),
            (QosClass::UserInitiated, self.user_initiated),
            (QosClass::Default, self.default),
            (QosClass::Utility, self.utility),
            (QosClass::Background, self.background),
            (QosClass::Maintenance, self.maintenance),
            (QosClass::Unspecified, self.unspecified),
        ]
    }

    /// The class with the most time (the more urgent one on a tie), or
    /// `None` when there is none.
    pub fn dominant(&self) -> Option<QosClass> {
        self.by_class()
            .into_iter()
            .rev()
            .max_by_key(|&(_, ns)| ns)
            .filter(|&(_, ns)| ns > 0)
            .map(|(class, _)| class)
    }

    fn since(&self, before: &Self) -> Self {
        Self {
            user_interactive: self
                .user_interactive
                .saturating_sub(before.user_interactive),
            user_initiated: self.user_initiated.saturating_sub(before.user_initiated),
            default: self.default.saturating_sub(before.default),
            utility: self.utility.saturating_sub(before.utility),
            background: self.background.saturating_sub(before.background),
            maintenance: self.maintenance.saturating_sub(before.maintenance),
            unspecified: self.unspecified.saturating_sub(before.unspecified),
        }
    }
}

/// CPU load at which a zero CPU power reading can't be real.
const BUSY_PCT: f64 = 2.0;

/// One process. `None` means the value couldn't be read (see `failed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessRow {
    pub pid: i32,
    pub ppid: Option<i32>,
    pub name: String,
    pub uid: Option<u32>,
    pub user: Option<String>,
    /// Wall-clock start time, Unix ms. Together with `pid` it identifies a
    /// process across ticks (pids get reused).
    #[serde(default)]
    pub start_time_ms: Option<u64>,
    /// Executable path; also known for restricted rows.
    #[serde(default)]
    pub path: Option<String>,
    /// The [`AppInfo`] it belongs to, if any.
    #[serde(default)]
    pub app_id: Option<u64>,
    /// The file name of the script an interpreter runs.
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub status: Option<ProcessStatus>,
    pub threads: Option<u32>,
    /// Percent of one core (Activity Monitor convention: 2 busy cores = 200 %).
    pub cpu_pct: Option<f64>,
    /// Average CPU % over the last 60 s, or over the process's life if it is
    /// younger. [`build_snapshot`] alone sees one interval, so it sets this to
    /// `cpu_pct`; the [`Sampler`](crate::Sampler) fills in the rolling value.
    #[serde(default)]
    pub cpu_avg_pct: Option<f64>,
    /// The part of `cpu_pct` that ran on the fastest tier's cores; the rest
    /// ran on the other tier. Only known on chips with exactly two tiers.
    #[serde(default)]
    pub top_tier_cpu_pct: Option<f64>,
    /// Cumulative user + system CPU time.
    pub cpu_time_ns: Option<u64>,
    /// Cumulative time on the fastest tier.
    #[serde(default)]
    pub top_tier_time_ns: Option<u64>,
    /// The QoS class that used the most CPU this tick, or over the process's
    /// life if it was idle.
    #[serde(default)]
    pub qos: Option<QosClass>,
    /// Cumulative CPU time per QoS class.
    #[serde(default)]
    pub qos_times: Option<QosTimes>,
    pub footprint_bytes: Option<u64>,
    /// Memory held for the Neural Engine.
    #[serde(default)]
    pub neural_bytes: Option<u64>,
    /// Share of the time the GPU worked for this process, 0–100. `None` when
    /// it wasn't read this tick.
    #[serde(default)]
    pub gpu_pct: Option<f64>,
    /// Network bytes per second, without traffic within the Mac.
    #[serde(default)]
    pub net_in_per_s: Option<f64>,
    #[serde(default)]
    pub net_out_per_s: Option<f64>,
    /// Cumulative bytes.
    pub disk_read: Option<u64>,
    pub disk_written: Option<u64>,
    pub disk_read_per_s: Option<f64>,
    pub disk_written_per_s: Option<f64>,
    /// Cumulative package-idle + interrupt wakeups.
    pub wakeups: Option<u64>,
    pub wakeups_per_s: Option<f64>,
    /// Cumulative energy, nanojoules.
    pub energy_nj: Option<u64>,
    /// Average power over the interval, watts.
    pub power_w: Option<f64>,
    pub nice: Option<i32>,
    /// Darwin background ("demoted") flag.
    pub demoted: Option<bool>,
    /// True when any read for this process failed.
    pub restricted: bool,
    pub failed: Vec<FailedField>,
}

/// Build a snapshot from two consecutive raw samples.
///
/// Rates use the time between the samples. A process missing from `prev`
/// whose start time falls inside the interval counts all of its CPU time,
/// disk, wakeups and energy toward this tick, so short-lived processes still
/// show up. A process missing from `prev` with an unknown start time gets 0
/// rates. Processes in `prev` but not `cur` have exited and are dropped.
///
/// `power` is the frequency/residency/power reading for the same interval;
/// without one those fields are `None` and nothing else changes.
pub fn build_snapshot(
    topology: &Topology,
    prev: &RawSample,
    cur: &RawSample,
    power: &PowerReading,
) -> Result<Snapshot> {
    if prev.cores.len() != cur.cores.len() {
        return Err(Error::CoreCountChanged {
            prev: prev.cores.len(),
            cur: cur.cores.len(),
        });
    }
    if cur.cores.len() != topology.cpus.len() {
        return Err(Error::Topology(format!(
            "topology has {} CPUs but the sample has {}",
            topology.cpus.len(),
            cur.cores.len()
        )));
    }

    let dt_ns = cur.monotonic_ns.saturating_sub(prev.monotonic_ns);
    let core_map = map_cores(topology, power);
    let activity = |ids: &mut dyn Iterator<Item = usize>| -> Vec<CoreActivity> {
        ids.filter_map(|i| core_map.cores.get(i).copied().flatten())
            .collect()
    };
    let capacity = |members: &mut dyn Iterator<Item = &CoreSample>| {
        capacity_pct(members.filter_map(|c| {
            let act = core_map.cores.get(c.logical_id as usize)?.as_ref()?;
            Some((c.total_pct, act))
        }))
    };

    let cores: Vec<CoreSample> = topology
        .cpus
        .iter()
        .zip(prev.cores.iter().zip(&cur.cores))
        .map(|(cpu, (p, c))| {
            let (user_pct, system_pct) = core_load(p, c);
            let act = core_map.cores[cpu.logical_id as usize];
            CoreSample {
                logical_id: cpu.logical_id,
                tier: cpu.tier,
                cluster_id: cpu.cluster_id,
                user_pct,
                system_pct,
                total_pct: user_pct + system_pct,
                freq_mhz: act.and_then(|a| active_weighted_mhz([&a])),
                active_pct: act.map(|a| a.active_ratio * 100.0),
            }
        })
        .collect();

    let mean = |f: &dyn Fn(&CoreSample) -> f64, it: &mut dyn Iterator<Item = &CoreSample>| {
        let (sum, n) = it.fold((0.0, 0usize), |(s, n), c| (s + f(c), n + 1));
        if n == 0 { 0.0 } else { sum / n as f64 }
    };

    let tiers = topology
        .tiers
        .iter()
        .map(|t| {
            let act = activity(
                &mut cores
                    .iter()
                    .filter(|c| c.tier == t.index)
                    .map(|c| c.logical_id as usize),
            );
            TierInfo {
                index: t.index,
                name: t.name.clone(),
                core_count: t.core_count,
                cluster_ids: t.cluster_ids.clone(),
                load_pct: mean(
                    &|c| c.total_pct,
                    &mut cores.iter().filter(|c| c.tier == t.index),
                ),
                freq_mhz: active_weighted_mhz(&act),
                active_pct: mean_active_pct(&act),
                max_freq_mhz: core_map.tier_max_mhz.get(t.index).copied().flatten(),
                capacity_pct: capacity(&mut cores.iter().filter(|c| c.tier == t.index)),
            }
        })
        .collect();

    let mut cluster_ids: Vec<(u32, usize)> = cores.iter().map(|c| (c.cluster_id, c.tier)).collect();
    cluster_ids.sort_unstable();
    cluster_ids.dedup();
    let clusters = cluster_ids
        .into_iter()
        .map(|(cluster_id, tier)| {
            let members: Vec<&CoreSample> = cores
                .iter()
                .filter(|c| c.cluster_id == cluster_id && c.tier == tier)
                .collect();
            let act = activity(&mut members.iter().map(|c| c.logical_id as usize));
            ClusterSample {
                cluster_id,
                tier,
                logical_ids: members.iter().map(|c| c.logical_id).collect(),
                load_pct: mean(&|c| c.total_pct, &mut members.iter().copied()),
                freq_mhz: active_weighted_mhz(&act),
                active_pct: mean_active_pct(&act),
                capacity_pct: capacity(&mut members.iter().copied()),
            }
        })
        .collect();

    let cpu_total_pct = mean(&|c| c.total_pct, &mut cores.iter());
    let sample = match power {
        PowerReading::Available(s) => Some(s),
        PowerReading::Unavailable(_) | PowerReading::NotRead => None,
    };

    let prev_by_pid: HashMap<i32, &RawProcess> =
        prev.processes.iter().map(|p| (p.pid, p)).collect();
    let mut processes: Vec<ProcessRow> = cur
        .processes
        .iter()
        .map(|p| {
            let before = prev_by_pid
                .get(&p.pid)
                .copied()
                .filter(|b| same_process(b, p));
            let born_in_interval =
                before.is_none() && start_time_us(p).is_some_and(|s| s >= prev.taken_at_ms * 1000);
            process_row(p, before, born_in_interval, dt_ns, topology.tiers.len())
        })
        .collect();
    processes.sort_by_key(|p| p.pid);
    let (apps, app_of) = apps::group(&cur.processes);
    for p in &mut processes {
        p.app_id = app_of.get(&p.pid).copied();
    }

    Ok(Snapshot {
        taken_at_ms: cur.taken_at_ms,
        interval_ms: dt_ns as f64 / 1e6,
        chip: topology.chip.clone(),
        topology_source: topology.source,
        power_status: match power {
            PowerReading::Available(_) => SourceStatus::Available,
            PowerReading::Unavailable(reason) => SourceStatus::Unavailable {
                reason: reason.clone(),
            },
            PowerReading::NotRead => SourceStatus::NotRead,
        },
        power_note: core_map.note.clone(),
        power: sample.map(|s| PowerInfo {
            cpu_w: (s.cpu_w > 0.0 || cpu_total_pct < BUSY_PCT).then_some(s.cpu_w),
            cpu_source: s.cpu_source,
            cpu_age_ms: 0,
            gpu_w: s.gpu_w,
            ane_w: s.ane_w,
            ram_w: s.ram_w,
            chip_w: s.chip_w,
            system_w: s.system_w,
        }),
        gpu: sample.map(|s| GpuInfo {
            freq_mhz: (s.gpu_active_ratio > 0.0 && s.gpu_freq_mhz > 0).then_some(s.gpu_freq_mhz),
            active_pct: s.gpu_active_ratio * 100.0,
        }),
        temps: sample.map(|s| Temps {
            cpu_c: s.cpu_temp_c,
            gpu_c: s.gpu_temp_c,
        }),
        fans: sample.map(|s| s.fans.clone()).unwrap_or_default(),
        memory: sample.map(|s| MemoryInfo {
            ram_total: s.ram_total,
            ram_used: s.ram_used,
            swap_total: s.swap_total,
            swap_used: s.swap_used,
            pressure_pct: s.mem_pressure_pct,
        }),
        network: system::network(&prev.system, &cur.system, dt_ns),
        disk: system::disk(&prev.system, &cur.system, dt_ns),
        battery: system::battery(&cur.system),
        process_gpu: None,
        process_network: None,
        apps,
        clusters,
        cpu_user_pct: mean(&|c| c.user_pct, &mut cores.iter()),
        cpu_system_pct: mean(&|c| c.system_pct, &mut cores.iter()),
        cpu_total_pct,
        process_count: processes.len(),
        thread_count: processes
            .iter()
            .filter_map(|p| p.threads)
            .map(u64::from)
            .sum(),
        restricted_count: processes.iter().filter(|p| p.restricted).count(),
        load_avg: cur.load_avg,
        boot_time_ms: cur.boot_time_ms,
        tiers,
        cores,
        processes,
    })
}

/// (user + nice %, system %) for one core between two tick readings.
/// Tick counters are u32 and wrap, so differences use wrapping arithmetic.
fn core_load(prev: &RawCoreTicks, cur: &RawCoreTicks) -> (f64, f64) {
    let user = u64::from(cur.user.wrapping_sub(prev.user));
    let system = u64::from(cur.system.wrapping_sub(prev.system));
    let idle = u64::from(cur.idle.wrapping_sub(prev.idle));
    let nice = u64::from(cur.nice.wrapping_sub(prev.nice));
    let total = user + system + idle + nice;
    if total == 0 {
        return (0.0, 0.0);
    }
    let pct = |x: u64| x as f64 * 100.0 / total as f64;
    (pct(user + nice), pct(system))
}

pub(crate) fn start_time_us(p: &RawProcess) -> Option<u64> {
    p.bsd.as_ref().ok().and_then(|b| b.start_time_us)
}

/// Same pid and, when both are known, the same start time.
fn same_process(a: &RawProcess, b: &RawProcess) -> bool {
    match (start_time_us(a), start_time_us(b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

fn cpu_time_ns(p: &RawProcess) -> Option<u64> {
    match (&p.rusage, &p.task) {
        (Ok(r), _) => Some(r.user_ns + r.system_ns),
        (Err(_), Ok(t)) => Some(t.user_ns + t.system_ns),
        _ => None,
    }
}

fn process_row(
    p: &RawProcess,
    prev: Option<&RawProcess>,
    born_in_interval: bool,
    dt_ns: u64,
    tier_count: usize,
) -> ProcessRow {
    let mut failed = Vec::new();
    let mut note = |source, r: Option<i32>| {
        if let Some(errno) = r {
            failed.push(FailedField { source, errno });
        }
    };
    note(FieldSource::BsdInfo, p.bsd.as_ref().err().copied());
    note(FieldSource::TaskInfo, p.task.as_ref().err().copied());
    note(FieldSource::Rusage, p.rusage.as_ref().err().copied());
    note(FieldSource::DarwinBg, p.darwin_bg.as_ref().err().copied());

    // The short-info fallback still gives name, owner, parent and nice.
    let bsd = p.bsd.as_ref().ok().or(p.bsd_fallback.as_ref());
    let task = p.task.as_ref().ok();
    let ru = p.rusage.as_ref().ok();
    let prev_ru = prev.and_then(|q| q.rusage.as_ref().ok());

    // Per-second rate of a cumulative counter. A process born during the
    // interval started from zero; one merely unseen before has no baseline.
    let rate = |cur: Option<u64>, before: Option<u64>, per: f64| -> Option<f64> {
        let cur = cur?;
        if dt_ns == 0 {
            return Some(0.0);
        }
        match (prev, before) {
            (None, _) if born_in_interval => Some(cur as f64 * per / dt_ns as f64),
            (None, _) => Some(0.0),
            (Some(_), Some(b)) => Some(cur.saturating_sub(b) as f64 * per / dt_ns as f64),
            (Some(_), None) => None,
        }
    };

    let cpu_time = cpu_time_ns(p);
    let cpu_pct = rate(cpu_time, prev.and_then(cpu_time_ns), 100.0);
    let wakeups = ru.map(|r| r.pkg_idle_wakeups + r.interrupt_wakeups);
    let prev_wakeups = prev_ru.map(|r| r.pkg_idle_wakeups + r.interrupt_wakeups);
    let energy = ru.and_then(|r| r.energy_nj);

    // `ri_*_ptime` counts time on "P" cores. With two tiers that is the
    // fastest one (checked on M5 Pro); with three, which one is unverified.
    let on_top_tier = |r: &RawRusage| r.top_tier_ns.filter(|_| tier_count == 2);
    let top_tier_time = ru.and_then(on_top_tier);
    let top_tier_cpu_pct = rate(top_tier_time, prev_ru.and_then(on_top_tier), 100.0)
        .map(|v| cpu_pct.map_or(v, |cpu| v.min(cpu)));

    let qos_times = ru.and_then(|r| r.qos);
    let qos = qos_times.and_then(|now| {
        prev_ru
            .and_then(|r| r.qos)
            .and_then(|before| now.since(&before).dominant())
            .or_else(|| now.dominant())
    });

    ProcessRow {
        pid: p.pid,
        ppid: bsd.map(|b| b.ppid),
        name: bsd.map_or_else(|| format!("<pid {}>", p.pid), |b| b.name.clone()),
        uid: bsd.map(|b| b.uid),
        user: p.user.clone(),
        start_time_ms: start_time_us(p).map(|us| us / 1000),
        path: p.path.clone(),
        app_id: None, // needs all processes
        script: p.origin.script.clone(),
        status: bsd.and_then(|b| b.status).and_then(ProcessStatus::from_raw),
        threads: task.map(|t| t.threads),
        cpu_pct,
        cpu_avg_pct: cpu_pct,
        top_tier_cpu_pct,
        cpu_time_ns: cpu_time,
        top_tier_time_ns: top_tier_time,
        qos,
        qos_times,
        footprint_bytes: ru.map(|r| r.phys_footprint),
        neural_bytes: ru.and_then(|r| r.neural_footprint),
        gpu_pct: None, // these two come from a Meter
        net_in_per_s: None,
        net_out_per_s: None,
        disk_read: ru.map(|r| r.disk_read),
        disk_written: ru.map(|r| r.disk_written),
        disk_read_per_s: rate(ru.map(|r| r.disk_read), prev_ru.map(|r| r.disk_read), 1e9),
        disk_written_per_s: rate(
            ru.map(|r| r.disk_written),
            prev_ru.map(|r| r.disk_written),
            1e9,
        ),
        wakeups,
        wakeups_per_s: rate(wakeups, prev_wakeups, 1e9),
        energy_nj: energy,
        // nJ / ns = W.
        power_w: rate(energy, prev_ru.and_then(|r| r.energy_nj), 1.0),
        nice: bsd.map(|b| b.nice),
        demoted: p.darwin_bg.as_ref().ok().copied(),
        restricted: !failed.is_empty(),
        failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_load_handles_u32_wraparound() {
        let prev = RawCoreTicks {
            user: u32::MAX - 9,
            system: 0,
            idle: 100,
            nice: 0,
        };
        let cur = RawCoreTicks {
            user: 10, // +20 across the wrap
            system: 20,
            idle: 160,
            nice: 0,
        };
        let (user, system) = core_load(&prev, &cur);
        assert_eq!(user, 20.0);
        assert_eq!(system, 20.0);
    }

    #[test]
    fn core_load_zero_interval() {
        let t = RawCoreTicks::default();
        assert_eq!(core_load(&t, &t), (0.0, 0.0));
    }
}
