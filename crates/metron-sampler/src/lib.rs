//! Read-only sampler for Apple Silicon Macs.
//!
//! `metron-sampler` reads core topology, per-core load and the process table
//! without root, and turns them into an immutable [`Snapshot`] once per tick.
//!
//! Layout:
//! - [`raw`]: plain data read straight from the OS (counters, not rates).
//! - `sys` (private): the only place with `unsafe` and macOS FFI.
//! - [`topology`], [`power`], [`system`], [`apps`] and [`snapshot`]: pure functions from raw data
//!   to finished numbers.
//! - [`usage`]: GPU and network per process, read only when asked for.
//! - [`history`]: the rolling 60 s CPU average.
//! - [`record`]: CSV session recording.
//! - [`Sampler`]: keeps the previous raw sample and computes deltas.
//!
//! Metron never changes anything: no priority, QoS or affinity calls.

#![deny(unsafe_code)]

pub mod apps;
mod boots;
mod error;
mod files;
pub mod history;
mod kept;
pub mod power;
pub mod raw;
pub mod record;
mod restart;
mod sampler;
mod script;
pub mod snapshot;
#[allow(unsafe_code)]
mod sys;
pub mod system;
pub mod topology;
pub mod usage;

pub use apps::AppInfo;
pub use error::{Error, Result};
pub use files::{OpenFile, OpenFileKind, OpenFiles};
pub use history::CpuHistory;
pub use power::PowerSource;
pub use raw::{Boot, CpuPowerSource, FanInfo, QosTimes, ThermalState};
pub use sampler::{Sampler, start_power_source};
pub use snapshot::{
    ClusterSample, CoreSample, FailedField, FieldSource, GpuInfo, MemoryInfo, PowerInfo,
    ProcessRow, ProcessStatus, QosClass, Snapshot, SourceStatus, Temps, TierInfo, build_snapshot,
};
pub use system::{BatteryInfo, BatteryState, DiskInfo, DriveHealth, DriveInfo, NetworkInfo};
pub use topology::{CpuInfo, Tier, Topology, TopologySource};
pub use usage::{Extras, UsageReading, UsageSource};

/// Read the inputs topology is built from: chip name, perf levels and,
/// when reachable, the IODeviceTree `cpus` nodes.
pub fn read_topology_input() -> Result<raw::RawTopologyInput> {
    sys::read_topology_input()
}

/// The uid Metron runs as; processes of other uids are usually `restricted`.
pub fn current_uid() -> u32 {
    sys::current_uid()
}

/// How hard macOS is throttling for heat right now; the same four states as
/// `ProcessInfo.thermalState`, for programs without Foundation.
pub fn thermal_state() -> Option<ThermalState> {
    sys::thermal_state()
}

/// How long the Mac has slept since it was started, all together. What this
/// grew by between two samples is a time nobody could record.
pub fn asleep_ms() -> u64 {
    sys::asleep_ms()
}

/// When the Mac was started and shut down before, oldest first, as far back
/// as macOS still knows. It reads a list, so ask once.
pub fn boots() -> Vec<Boot> {
    sys::boots()
}

/// The command line of one of the user's own processes, or `None` for anyone
/// else's and when the PID now belongs to another process.
///
/// Arguments can hold passwords, so this is not part of a [`Snapshot`]: it is
/// for showing one process the user asked about, and the caller must not store
/// it.
pub fn command_line(pid: i32, start_time_ms: u64) -> Option<Vec<String>> {
    sys::command_line(pid, start_time_ms)
}

/// What one of the user's own processes has open right now, or `None` as for
/// [`command_line`]. Like that it is only for showing: paths are private.
pub fn open_files(pid: i32, start_time_ms: u64) -> Option<OpenFiles> {
    sys::open_files(pid, start_time_ms)
}

/// Take one raw sample of per-core ticks and the process table.
///
/// Sampling is a separate, stateful step so that fixtures for tests can be
/// recorded from a real machine (`metron record-fixture`).
pub fn collect_raw_sample() -> Result<raw::RawSample> {
    sys::Collector::new().collect()
}
