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
    /// User + system time on the fastest tier's cores (`ri_*_ptime`).
    /// Only in `RUSAGE_INFO_V6` and later.
    #[serde(default)]
    pub top_tier_ns: Option<u64>,
    /// CPU time split by the QoS the threads ran at.
    #[serde(default)]
    pub qos: Option<QosTimes>,
    /// Memory held for the Neural Engine. Only in `RUSAGE_INFO_V6` and later.
    #[serde(default)]
    pub neural_footprint: Option<u64>,
}

/// Cumulative CPU time per QoS class, nanoseconds (`ri_cpu_time_qos_*`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QosTimes {
    pub user_interactive: u64,
    pub user_initiated: u64,
    pub default: u64,
    pub utility: u64,
    pub background: u64,
    pub maintenance: u64,
    /// macOS calls this "legacy": threads that never asked for a QoS.
    pub unspecified: u64,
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
    /// `pbi_flags`: is the process darwin-backgrounded, by itself or from
    /// outside. Up to 0.2.0 this came from `getpriority`, which always said no.
    pub darwin_bg: Result<bool, i32>,
    /// Resolved from `bsd.uid`; `None` when the uid has no passwd entry.
    pub user: Option<String>,
    /// Executable path from `proc_pidpath`; readable for other users'
    /// processes too.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub origin: RawOrigin,
}

/// Where a process comes from; readable for other users' processes too,
/// except the script.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawOrigin {
    /// The resource coalition: an app and everything it started.
    pub coalition: Option<u64>,
    /// The process macOS holds responsible for this one, often itself.
    pub responsible_pid: Option<i32>,
    /// For an interpreter, the file name of the script it runs. The rest of
    /// the arguments is never kept: it can hold passwords.
    pub script: Option<String>,
}

/// One network interface's counters since it came up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawInterface {
    pub name: String,
    pub received: u64,
    pub sent: u64,
}

/// One physical drive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawDrive {
    /// Its I/O Registry id: the same until it is unplugged.
    pub id: u64,
    pub name: String,
    pub internal: bool,
    /// Bytes since it was connected.
    pub read: u64,
    pub written: u64,
    /// The NVMe health log page, when the drive has one.
    pub smart: Option<Vec<u8>>,
}

/// `AppleSmartBattery`, in its own units. Every Mac has the entry; without a
/// battery `installed` is false.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawBattery {
    pub installed: bool,
    /// Percent, as the menu bar shows it.
    pub charge: Option<i64>,
    pub charging: bool,
    pub plugged_in: bool,
    pub fully_charged: bool,
    /// Negative while it is being used up.
    pub milliamps: Option<i64>,
    pub millivolts: Option<i64>,
    /// 65535 while macOS is still working it out.
    pub minutes_left: Option<i64>,
    pub cycles: Option<i64>,
    /// Hundredths of a degree Celsius.
    pub centi_celsius: Option<i64>,
    /// Percent of the original capacity, as System Settings shows it.
    pub max_capacity: Option<i64>,
}

/// The parts of the Mac around the chip. Each can be missing on its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RawSystem {
    pub interfaces: Option<Vec<RawInterface>>,
    pub drives: Option<Vec<RawDrive>>,
    pub battery: Option<RawBattery>,
    #[serde(default)]
    pub memory: Option<RawMemory>,
}

/// Memory of the whole Mac, in bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawMemory {
    pub ram_total: u64,
    pub ram_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    /// `kern.memorystatus_level`: percent that macOS counts as available.
    pub free_level: Option<u8>,
}

/// Page counts of `host_statistics64`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawPages {
    pub page_bytes: u64,
    pub active: u64,
    pub inactive: u64,
    pub speculative: u64,
    pub wired: u64,
    pub compressor: u64,
    pub purgeable: u64,
    /// Files in memory, which macOS drops when it needs the room.
    pub external: u64,
}

impl RawPages {
    /// What Activity Monitor calls "Memory Used".
    pub fn used_bytes(&self) -> u64 {
        let held = self.active + self.inactive + self.speculative + self.wired + self.compressor;
        held.saturating_sub(self.purgeable + self.external) * self.page_bytes
    }
}

/// What one GPU client or one network connection used since it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawClient {
    /// Never used again for another client.
    pub id: u64,
    pub pid: i32,
    /// GPU: nanoseconds and nothing. Network: bytes received and sent.
    pub used: [u64; 2],
    /// When it was opened, on the clock of [`RawSample::monotonic_ns`].
    #[serde(default)]
    pub opened_ns: Option<u64>,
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
    #[serde(default)]
    pub system: RawSystem,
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
    /// The tier's highest supported frequency, from the chip's DVFS table.
    #[serde(default)]
    pub max_freq_mhz: Option<u32>,
}

/// One start of the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Boot {
    /// When it was shut down before that, Unix ms. `None` after a crash, or
    /// when macOS no longer knows.
    pub shut_down_ms: Option<u64>,
    /// Unix ms.
    pub started_ms: u64,
}

/// The system's thermal state, coolest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThermalState {
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl ThermalState {
    /// From macOS's `OSThermalPressureLevel`: nominal, moderate, heavy,
    /// trapping, sleeping.
    pub fn from_level(level: u64) -> Option<Self> {
        match level {
            0 => Some(Self::Nominal),
            1 => Some(Self::Fair),
            2 => Some(Self::Serious),
            3 | 4 => Some(Self::Critical),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Nominal => "Nominal",
            Self::Fair => "Fair",
            Self::Serious => "Serious",
            Self::Critical => "Critical",
        }
    }
}

/// Where the CPU power figure comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuPowerSource {
    /// An energy counter.
    Measured,
    /// macmon's estimate from per-cluster statistics: close under load, up
    /// to about 1.5 W high at light load. macOS 27 hides the energy counters
    /// of chips macmon has no mapping for.
    Estimated,
    #[default]
    Unknown,
}

/// One fan's speed from the SMC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanInfo {
    pub name: String,
    pub rpm: u32,
    pub max_rpm: Option<u32>,
}

/// Interval metrics from IOReport/SMC (via macmon). Unlike [`RawSample`]
/// these are already rates: macmon keeps its own baseline between reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawPowerSample {
    pub tiers: Vec<RawPowerTier>,
    pub cpu_w: f64,
    #[serde(default)]
    pub cpu_source: CpuPowerSource,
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
    #[serde(default)]
    pub fans: Vec<FanInfo>,
}

/// The result of one power read. The private IOReport API can break with a
/// macOS update; when it does, everything else keeps working.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerReading {
    Available(RawPowerSample),
    Unavailable(String),
    /// Nobody asked for it.
    NotRead,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_that_macos_can_drop_is_not_used() {
        let pages = RawPages {
            page_bytes: 16_384,
            active: 50,
            inactive: 40,
            speculative: 3,
            wired: 20,
            compressor: 7,
            purgeable: 5,
            external: 15,
        };
        assert_eq!(pages.used_bytes(), 100 * 16_384);
        // The counts aren't taken at the same instant.
        let odd = RawPages {
            external: 500,
            ..pages
        };
        assert_eq!(odd.used_bytes(), 0);
    }
}
