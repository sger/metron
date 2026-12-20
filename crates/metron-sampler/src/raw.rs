//! Raw data as read from the OS: cumulative counters, no rates.
//!
//! Everything here is plain data with serde derives so that real samples can
//! be recorded as JSON fixtures and fed back into the pure functions in tests.
//! Times are already converted from Mach absolute units to nanoseconds.

use serde::{Deserialize, Serialize};

/// One `hw.perflevelN.*` group. Index 0 is the fastest tier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawPerfLevel {
    pub name: String,
    pub physical_cpu: u32,
    pub logical_cpu: u32,
    pub l2_cache_bytes: u64,
    pub cpus_per_l2: u32,
}

/// One child of IODeviceTree `cpus`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCpuNode {
    pub logical_id: u32,
    pub cluster_id: u32,
    /// `cluster-type` as found in the device tree, e.g. `"P"`, `"M"`, `"E"`.
    pub cluster_type: String,
}

/// Everything topology is built from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTopologyInput {
    /// `machdep.cpu.brand_string`, e.g. "Apple M5 Pro".
    pub chip: String,
    pub perf_levels: Vec<RawPerfLevel>,
    /// `None` when the device tree could not be read.
    pub cpu_nodes: Option<Vec<RawCpuNode>>,
}

/// Cumulative scheduler ticks for one logical CPU
/// (`PROCESSOR_CPU_LOAD_INFO`). These wrap at `u32::MAX`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCoreTicks {
    pub user: u32,
    pub system: u32,
    pub idle: u32,
    pub nice: u32,
}

/// `PROC_PIDTBSDINFO` fields we use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawBsdInfo {
    pub ppid: i32,
    pub uid: u32,
    /// `pbi_name` if set, else `pbi_comm`.
    pub name: String,
    pub nice: i32,
    /// Process start time, microseconds since the Unix epoch. Used with the
    /// pid to tell a recycled pid from the same process. `None` when only the
    /// short BSD info was readable.
    pub start_time_us: Option<u64>,
    /// `pbi_status` / `pbsi_status`: the BSD `p_stat` value (`SIDL` 1,
    /// `SRUN` 2, `SSLEEP` 3, `SSTOP` 4, `SZOMB` 5).
    #[serde(default)]
    pub status: Option<u32>,
}

/// `PROC_PIDTASKINFO` fields we use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTaskInfo {
    pub threads: u32,
    pub user_ns: u64,
    pub system_ns: u64,
}

/// `proc_pid_rusage` fields we use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawRusage {
    /// Which `RUSAGE_INFO_V*` flavor succeeded.
    pub flavor: u32,
    pub user_ns: u64,
    pub system_ns: u64,
    pub phys_footprint: u64,
    pub disk_read: u64,
    pub disk_written: u64,
    pub pkg_idle_wakeups: u64,
    pub interrupt_wakeups: u64,
    /// Only in `RUSAGE_INFO_V6` and later.
    pub energy_nj: Option<u64>,
}

/// One process. Each source can fail on its own (usually `EPERM` for
/// processes owned by other users); the errno is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawProcess {
    pub pid: i32,
    /// `PROC_PIDTBSDINFO`.
    pub bsd: Result<RawBsdInfo, i32>,
    /// Filled from `PROC_PIDT_SHORTBSDINFO` + `getpriority` only when `bsd`
    /// failed, so the row still has a name, owner and parent.
    #[serde(default)]
    pub bsd_fallback: Option<RawBsdInfo>,
    pub task: Result<RawTaskInfo, i32>,
    pub rusage: Result<RawRusage, i32>,
    /// `getpriority(PRIO_DARWIN_PROCESS)`: is the process darwin-backgrounded.
    pub darwin_bg: Result<bool, i32>,
    /// Resolved from `bsd.uid`; `None` when the uid has no passwd entry.
    pub user: Option<String>,
    /// Executable path from `proc_pidpath`; readable for other users'
    /// processes too.
    #[serde(default)]
    pub path: Option<String>,
}

/// One full raw sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawSample {
    /// Wall clock, milliseconds since the Unix epoch.
    pub taken_at_ms: u64,
    /// `mach_absolute_time` in nanoseconds, used for deltas.
    pub monotonic_ns: u64,
    /// Indexed by logical CPU id.
    pub cores: Vec<RawCoreTicks>,
    pub processes: Vec<RawProcess>,
    /// 1, 5 and 15 minute load averages (`getloadavg`).
    #[serde(default)]
    pub load_avg: Option<[f64; 3]>,
    /// When the machine booted, Unix ms (`kern.boottime`).
    #[serde(default)]
    pub boot_time_ms: Option<u64>,
}

/// One core's frequency and residency over an interval, as macmon reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawPowerCore {
    /// macmon's die index and core index within the die (cluster-grouped:
    /// on M5 Pro the Performance tier reports 0–4 and 10–14).
    pub die_id: u32,
    pub core_id: u32,
    /// Average MHz while active; 0 when the core was idle all interval.
    pub freq_mhz: u32,
    /// Fraction of the interval in active states, 0–1.
    pub active_ratio: f64,
}

/// One macmon CPU tier. macmon orders tiers slowest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawPowerTier {
    /// `E`, `P`, `S`, or `_` when unknown.
    pub label: String,
    pub cores: Vec<RawPowerCore>,
}

/// Interval metrics from IOReport/SMC (via macmon). Unlike [`RawSample`]
/// these are already rates: macmon keeps its own baseline between reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawPowerSample {
    pub tiers: Vec<RawPowerTier>,
    pub cpu_w: f64,
    pub gpu_w: f64,
    pub ane_w: f64,
    pub ram_w: f64,
    /// CPU + GPU + ANE + DRAM + other SoC rails.
    pub chip_w: f64,
    /// Whole-system power from the SMC, when reported.
    pub system_w: Option<f64>,
    pub gpu_freq_mhz: u32,
    pub gpu_active_ratio: f64,
    pub cpu_temp_c: Option<f64>,
    pub gpu_temp_c: Option<f64>,
    pub ram_total: u64,
    pub ram_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub mem_pressure_pct: Option<u8>,
}

/// The result of one power read. The private IOReport API can break with a
/// macOS update; when it does, everything else keeps working.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerReading {
    Available(RawPowerSample),
    Unavailable(String),
}
