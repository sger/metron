//! UniFFI boundary between `metron-sampler` and the Swift app.
//!
//! The app pulls: it calls [`Sampler::tick`] about once a second from a
//! background actor and gets back one immutable [`Tick`]: the snapshot, plus
//! the events and alerts `metron-model` found in it. Nothing calls back
//! across the boundary. The types here are flat mirrors of those crates' own
//! types, so they stay free of UniFFI.

mod model;
mod timeline;

use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use metron_model::Monitor;
use metron_sampler as ms;
use metron_sampler::record::{Session, Summary};

pub use model::{AlertFiring, AlertRule, EventKind, InsightRow, Insights, MetronEvent, Tick};
pub use timeline::{
    Figure, HistoryMoment, HistoryPoint, HistoryTotals, HistoryView, LinePoint, Mean,
    MomentProcess, MomentTier, ProcessLine, TimeSpan, Timeline,
};

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum MetronError {
    /// Sampling failed for the whole tick (never for a single process).
    Sampling { message: String },
    /// A recording couldn't start.
    Recording { message: String },
    /// The history or a CSV file couldn't be read.
    History { message: String },
}

impl std::fmt::Display for MetronError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MetronError::Sampling { message }
            | MetronError::Recording { message }
            | MetronError::History { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for MetronError {}

impl From<ms::Error> for MetronError {
    fn from(e: ms::Error) -> Self {
        MetronError::Sampling {
            message: e.to_string(),
        }
    }
}

/// The sampler. Create one per app and call [`Sampler::tick`] about once a
/// second; each snapshot covers the time since the previous call.
///
/// It can also record: between [`Sampler::start_recording`] and
/// [`Sampler::stop_recording`], every tick is written to CSV (the same files
/// as `metron record`) before it is returned.
#[derive(uniffi::Object)]
pub struct Sampler {
    inner: Mutex<State>,
}

struct State {
    sampler: ms::Sampler,
    recording: Option<Recording>,
    /// QoS split per pid as of the last tick, for [`Sampler::qos_times`].
    /// Kept here instead of on every row: only the inspector reads it.
    qos_times: HashMap<i32, ms::QosTimes>,
    monitor: Monitor,
    /// What the app asked for; a process recording always gets everything.
    extras: Extras,
    /// The same for power; every recording gets it.
    power: bool,
}

impl State {
    fn apply_extras(&mut self) {
        let open = self.recording.as_ref().filter(|r| r.session.is_some());
        let recorded = open.is_some_and(|r| r.procs_path.is_some());
        self.sampler.set_power(self.power || open.is_some());
        let every = |on: bool| (on || recorded).then_some(Duration::ZERO);
        self.sampler.set_extras(ms::Extras {
            process_gpu: every(self.extras.process_gpu),
            process_network: every(self.extras.process_network),
        });
    }
}

/// What costs extra to read, so it is off until something shows it.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct Extras {
    /// [`ProcessRow::gpu_pct`].
    pub process_gpu: bool,
    /// [`ProcessRow::net_in_per_s`] and [`ProcessRow::net_out_per_s`].
    pub process_network: bool,
}

struct Recording {
    /// `None` once a write failed; `error` says why.
    session: Option<Session<BufWriter<File>>>,
    system_path: String,
    procs_path: Option<String>,
    started_at_ms: u64,
    /// Totals as of the last successful write (kept after a failure).
    summary: Summary,
    error: Option<String>,
}

impl Recording {
    fn status(&self) -> RecordingStatus {
        let s = &self.summary;
        RecordingStatus {
            system_path: self.system_path.clone(),
            procs_path: self.procs_path.clone(),
            started_at_ms: self.started_at_ms,
            active: self.session.is_some(),
            rows: s.rows as u64,
            proc_rows: s.proc_rows as u64,
            seconds: s.seconds,
            cpu_avg_pct: s.cpu_avg_pct,
            cpu_peak_pct: s.cpu_peak_pct,
            chip_avg_w: s.chip_avg_w,
            chip_peak_w: s.chip_peak_w,
            energy_j: s.energy_j,
            cpu_temp_max_c: s.cpu_temp_max_c,
            error: self.error.clone(),
        }
    }
}

/// A recording session's files and totals so far.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecordingStatus {
    pub system_path: String,
    pub procs_path: Option<String>,
    /// Wall clock, Unix ms.
    pub started_at_ms: u64,
    /// False once a write failed (see `error`); nothing more is written.
    pub active: bool,
    pub rows: u64,
    pub proc_rows: u64,
    pub seconds: f64,
    pub cpu_avg_pct: Option<f64>,
    pub cpu_peak_pct: Option<f64>,
    pub chip_avg_w: Option<f64>,
    pub chip_peak_w: Option<f64>,
    pub energy_j: Option<f64>,
    pub cpu_temp_max_c: Option<f64>,
    pub error: Option<String>,
}

/// The command line of one of the user's own processes, for the inspector
/// when the user asks. It can hold passwords: show it, never store it.
#[uniffi::export]
pub fn command_line(pid: i32, start_time_ms: u64) -> Option<Vec<String>> {
    ms::command_line(pid, start_time_ms)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum OpenFileKind {
    File,
    Folder,
    /// The folder the process works in, whether or not it is open.
    WorkingFolder,
    /// Such as `/dev/null` or a terminal.
    Device,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenFile {
    pub path: String,
    pub kind: OpenFileKind,
    /// Open for writing, not only for reading.
    pub writable: bool,
    /// It has no name any more, but takes up room until it is closed.
    pub deleted: bool,
}

/// Files and folders by path, each once; everything else is only counted.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenFiles {
    pub files: Vec<OpenFile>,
    pub sockets: u32,
    pub pipes: u32,
    pub others: u32,
}

/// What one of the user's own processes has open right now, for the
/// inspector when the user asks. Show it, never store it.
#[uniffi::export]
pub fn open_files(pid: i32, start_time_ms: u64) -> Option<OpenFiles> {
    let open = ms::open_files(pid, start_time_ms)?;
    let files = open.files.into_iter().map(|f| OpenFile {
        path: f.path,
        kind: match f.kind {
            ms::OpenFileKind::File => OpenFileKind::File,
            ms::OpenFileKind::Folder => OpenFileKind::Folder,
            ms::OpenFileKind::WorkingFolder => OpenFileKind::WorkingFolder,
            ms::OpenFileKind::Device => OpenFileKind::Device,
        },
        writable: f.writable,
        deleted: f.deleted,
    });
    Some(OpenFiles {
        files: files.collect(),
        sockets: open.sockets,
        pipes: open.pipes,
        others: open.others,
    })
}

#[uniffi::export]
impl Sampler {
    /// `power: false` skips IOReport (frequency, residency, power,
    /// temperatures, memory); everything else still works.
    #[uniffi::constructor]
    pub fn new(power: bool) -> Result<Arc<Self>, MetronError> {
        let sampler = if power {
            ms::Sampler::new()?
        } else {
            ms::Sampler::without_power()?
        };
        Ok(Arc::new(Self {
            inner: Mutex::new(State {
                sampler,
                recording: None,
                qos_times: HashMap::new(),
                monitor: Monitor::default(),
                extras: Extras::default(),
                power: true,
            }),
        }))
    }

    /// Take a sample and return the snapshot since the previous tick, with
    /// the process events and alerts it brought. While
    /// recording, the snapshot is written first; a write error stops the
    /// recording (see [`Sampler::recording_status`]) but not the tick.
    pub fn tick(&self) -> Result<Tick, MetronError> {
        let mut state = self.lock();
        let snapshot = state.sampler.tick()?;
        if let Some(rec) = &mut state.recording
            && let Some(session) = &mut rec.session
        {
            match session.write(&snapshot) {
                Ok(()) => rec.summary = session.summary(),
                Err(e) => {
                    rec.error = Some(e.to_string());
                    rec.session = None;
                    state.apply_extras();
                }
            }
        }
        state.qos_times.clear();
        state.qos_times.extend(
            snapshot
                .processes
                .iter()
                .filter_map(|p| Some((p.pid, p.qos_times?))),
        );
        let found = state.monitor.ingest(&snapshot);
        Ok(Tick {
            snapshot: snapshot.into(),
            events: found.events.into_iter().map(Into::into).collect(),
            alerts: found.alerts.into_iter().map(Into::into).collect(),
        })
    }

    /// What to read on top, on every tick from the next one on. Everything is
    /// off at first.
    pub fn set_extras(&self, extras: Extras) {
        let mut state = self.lock();
        state.extras = extras;
        state.apply_extras();
    }

    /// Whether to read frequency, residency, power, temperatures, fans and
    /// memory from the next tick on; on at first. After turning them on, the
    /// first tick still says `NotRead`.
    pub fn set_power(&self, on: bool) {
        let mut state = self.lock();
        state.power = on;
        state.apply_extras();
    }

    /// Replace the alert rules from the next tick on. A rule that stays
    /// keeps counting its hold time.
    pub fn set_alert_rules(&self, rules: Vec<AlertRule>) {
        let rules = rules.into_iter().map(Into::into).collect();
        self.lock().monitor.set_rules(rules);
    }

    /// Totals per process name as of the last tick, by name.
    pub fn insights(&self) -> Insights {
        self.lock().monitor.insights().into()
    }

    /// Start the totals again from the next tick.
    pub fn reset_insights(&self) {
        self.lock().monitor.reset_insights();
    }

    /// CPU time per QoS class for one process as of the last tick, most
    /// urgent class first. Empty when macOS doesn't report it.
    pub fn qos_times(&self, pid: i32) -> Vec<QosTime> {
        let state = self.lock();
        let Some(times) = state.qos_times.get(&pid) else {
            return Vec::new();
        };
        times
            .by_class()
            .into_iter()
            .map(|(qos, cpu_ns)| QosTime {
                qos: qos.into(),
                cpu_ns,
            })
            .collect()
    }

    pub fn topology(&self) -> Topology {
        self.lock().sampler.topology().into()
    }

    /// Create the CSV files and record every following tick into them, until
    /// [`Sampler::stop_recording`]. `procs_path` also writes processes at or
    /// above `procs_min_cpu` percent. Fails if a recording is already open or
    /// a file can't be created.
    pub fn start_recording(
        &self,
        system_path: String,
        procs_path: Option<String>,
        procs_min_cpu: f64,
    ) -> Result<(), MetronError> {
        let mut state = self.lock();
        if state.recording.is_some() {
            return Err(MetronError::Recording {
                message: "already recording".into(),
            });
        }
        let started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let session = Session::create(
            Path::new(&system_path),
            procs_path.as_deref().map(Path::new),
            procs_min_cpu,
            started_at_ms,
        )
        .map_err(|e| MetronError::Recording {
            message: e.to_string(),
        })?;
        state.recording = Some(Recording {
            session: Some(session),
            system_path,
            procs_path,
            started_at_ms,
            summary: Summary::default(),
            error: None,
        });
        state.apply_extras();
        Ok(())
    }

    /// Close the files and return the session's totals, or `None` when
    /// nothing was being recorded.
    pub fn stop_recording(&self) -> Option<RecordingStatus> {
        let mut state = self.lock();
        let rec = state.recording.take()?;
        state.apply_extras();
        let mut status = rec.status();
        status.active = false;
        Some(status)
    }

    /// The open recording, if any (including one stopped by a write error).
    pub fn recording_status(&self) -> Option<RecordingStatus> {
        self.lock().recording.as_ref().map(Recording::status)
    }
}

impl Sampler {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A panic mid-tick leaves no broken invariant: the next tick simply
        // diffs against the last good sample.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

// ---- Topology -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TopologySource {
    DeviceTree,
    Assumed,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Tier {
    pub index: u32,
    pub name: String,
    pub core_count: u32,
    pub l2_cache_bytes: u64,
    pub cluster_type: Option<String>,
    pub cluster_ids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CpuInfo {
    pub logical_id: u32,
    pub tier: u32,
    pub cluster_id: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Topology {
    pub chip: String,
    pub tiers: Vec<Tier>,
    pub cpus: Vec<CpuInfo>,
    pub source: TopologySource,
    pub note: Option<String>,
}

// ---- Snapshot -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SourceStatus {
    Available,
    Unavailable {
        reason: String,
    },
    /// Turned off, see [`Sampler::set_power`].
    NotRead,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TierInfo {
    pub index: u32,
    pub name: String,
    pub core_count: u32,
    pub cluster_ids: Vec<u32>,
    pub load_pct: f64,
    pub freq_mhz: Option<u32>,
    pub active_pct: Option<f64>,
    pub max_freq_mhz: Option<u32>,
    /// Load × frequency ÷ top frequency, 0–100.
    pub capacity_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ClusterSample {
    pub cluster_id: u32,
    pub tier: u32,
    pub logical_ids: Vec<u32>,
    pub load_pct: f64,
    pub freq_mhz: Option<u32>,
    pub active_pct: Option<f64>,
    pub capacity_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreSample {
    pub logical_id: u32,
    pub tier: u32,
    pub cluster_id: u32,
    pub user_pct: f64,
    pub system_pct: f64,
    pub total_pct: f64,
    pub freq_mhz: Option<u32>,
    pub active_pct: Option<f64>,
}

/// Where the CPU power figure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum CpuPowerSource {
    Measured,
    /// Up to about 1.5 W high at light load.
    Estimated,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FanInfo {
    pub name: String,
    pub rpm: u32,
    pub max_rpm: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PowerInfo {
    /// `None` when the counter reads zero while cores are busy.
    pub cpu_w: Option<f64>,
    pub cpu_source: CpuPowerSource,
    /// Time since the CPU figure last changed; 0 when fresh.
    pub cpu_age_ms: u64,
    pub gpu_w: f64,
    pub ane_w: f64,
    pub ram_w: f64,
    pub chip_w: f64,
    pub system_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GpuInfo {
    pub freq_mhz: Option<u32>,
    pub active_pct: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Temps {
    pub cpu_c: Option<f64>,
    pub gpu_c: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MemoryInfo {
    pub ram_total: u64,
    pub ram_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub pressure_pct: Option<u8>,
}

/// Traffic of the whole Mac, bytes per second.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NetworkInfo {
    /// Wi-Fi, Ethernet and tethering, without traffic within the Mac.
    pub in_per_s: f64,
    pub out_per_s: f64,
    /// Through VPN tunnels; already part of the figures above.
    pub vpn_in_per_s: f64,
    pub vpn_out_per_s: f64,
}

/// All physical drives together, bytes per second.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DiskInfo {
    pub read_per_s: f64,
    pub written_per_s: f64,
    /// Internal ones first.
    pub drives: Vec<DriveInfo>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DriveInfo {
    pub name: String,
    pub internal: bool,
    /// `None` when the drive doesn't report it, or not yet.
    pub health: Option<DriveHealth>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DriveHealth {
    /// The drive itself reports a problem.
    pub warning: bool,
    pub temp_c: Option<f64>,
    /// Share of its rated life used; it can go beyond 100.
    pub used_pct: u8,
    pub spare_pct: u8,
    pub written_bytes: u64,
    pub media_errors: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum BatteryState {
    Charging,
    Discharging,
    /// Plugged in and neither charging nor in use.
    Idle,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatteryInfo {
    pub charge_pct: f64,
    pub state: BatteryState,
    /// It can still discharge, when the charger is too weak.
    pub plugged_in: bool,
    /// Watts into the battery; negative while it is being used up.
    pub power_w: Option<f64>,
    /// Until full or empty.
    pub minutes_left: Option<u32>,
    pub cycles: Option<u32>,
    pub temp_c: Option<f64>,
    /// Of its original capacity, as System Settings shows it.
    pub max_capacity_pct: Option<f64>,
}

/// A reading of a source that isn't read on every tick.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageReading {
    pub status: SourceStatus,
    /// The time the figures cover; `None` when there are none yet.
    pub interval_ms: Option<f64>,
}

/// An app, or several processes that belong together without one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppInfo {
    pub id: u64,
    pub name: String,
    /// The `.app` bundle; `None` for a group without one.
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum FieldSource {
    BsdInfo,
    TaskInfo,
    Rusage,
    DarwinBg,
}

/// A process's BSD state. macOS reports a multi-threaded process as
/// `Running` whether or not it is on a core; only `Stopped` and `Zombie`
/// say much on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ProcessStatus {
    Idle,
    Running,
    Sleeping,
    Stopped,
    Zombie,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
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

/// A process's cumulative CPU time in one QoS class.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct QosTime {
    pub qos: QosClass,
    pub cpu_ns: u64,
}

/// 1, 5 and 15 minute load averages.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LoadAverage {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FailedField {
    pub source: FieldSource,
    pub errno: i32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProcessRow {
    pub pid: i32,
    pub ppid: Option<i32>,
    pub name: String,
    pub uid: Option<u32>,
    pub user: Option<String>,
    /// Wall-clock start time, Unix ms. With `pid`, identifies a process
    /// across ticks.
    pub start_time_ms: Option<u64>,
    /// Executable path; also known for restricted rows.
    pub path: Option<String>,
    /// The [`AppInfo`] it belongs to, if any.
    #[uniffi(default = None)]
    pub app_id: Option<u64>,
    /// The file name of the script an interpreter runs.
    #[uniffi(default = None)]
    pub script: Option<String>,
    pub status: Option<ProcessStatus>,
    pub threads: Option<u32>,
    pub cpu_pct: Option<f64>,
    /// Average CPU % over the last 60 s (or the process's life, if shorter).
    pub cpu_avg_pct: Option<f64>,
    /// The part of `cpu_pct` on the fastest tier; the rest ran on the other.
    /// Only known on chips with exactly two tiers.
    pub top_tier_cpu_pct: Option<f64>,
    pub cpu_time_ns: Option<u64>,
    pub top_tier_time_ns: Option<u64>,
    /// The class that used the most CPU this tick, or over the process's
    /// life if it was idle. See [`Sampler::qos_times`] for the split.
    pub qos: Option<QosClass>,
    pub footprint_bytes: Option<u64>,
    /// Memory held for the Neural Engine.
    #[uniffi(default = None)]
    pub neural_bytes: Option<u64>,
    /// Share of the time the GPU worked for it, 0–100. This and the network
    /// figures are `None` unless [`Sampler::set_extras`] turned them on.
    #[uniffi(default = None)]
    pub gpu_pct: Option<f64>,
    /// Bytes per second, without traffic within the Mac.
    #[uniffi(default = None)]
    pub net_in_per_s: Option<f64>,
    #[uniffi(default = None)]
    pub net_out_per_s: Option<f64>,
    pub disk_read: Option<u64>,
    pub disk_written: Option<u64>,
    pub disk_read_per_s: Option<f64>,
    pub disk_written_per_s: Option<f64>,
    pub wakeups: Option<u64>,
    pub wakeups_per_s: Option<f64>,
    pub energy_nj: Option<u64>,
    pub power_w: Option<f64>,
    pub nice: Option<i32>,
    pub demoted: Option<bool>,
    pub restricted: bool,
    pub failed: Vec<FailedField>,
}

/// One tick's finished numbers. Immutable on the Swift side.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Snapshot {
    pub taken_at_ms: u64,
    pub interval_ms: f64,
    pub chip: String,
    pub topology_source: TopologySource,
    pub tiers: Vec<TierInfo>,
    pub clusters: Vec<ClusterSample>,
    pub cores: Vec<CoreSample>,
    pub power_status: SourceStatus,
    pub power_note: Option<String>,
    pub power: Option<PowerInfo>,
    pub gpu: Option<GpuInfo>,
    pub temps: Option<Temps>,
    pub fans: Vec<FanInfo>,
    pub memory: Option<MemoryInfo>,
    #[uniffi(default = None)]
    pub network: Option<NetworkInfo>,
    #[uniffi(default = None)]
    pub disk: Option<DiskInfo>,
    /// `None` on a Mac without a battery.
    #[uniffi(default = None)]
    pub battery: Option<BatteryInfo>,
    /// Whether this tick has new GPU figures per process; `None` when they
    /// weren't read.
    #[uniffi(default = None)]
    pub process_gpu: Option<UsageReading>,
    #[uniffi(default = None)]
    pub process_network: Option<UsageReading>,
    /// The apps the processes belong to.
    #[uniffi(default = [])]
    pub apps: Vec<AppInfo>,
    pub processes: Vec<ProcessRow>,
    pub cpu_user_pct: f64,
    pub cpu_system_pct: f64,
    pub cpu_total_pct: f64,
    pub process_count: u32,
    pub thread_count: u64,
    pub restricted_count: u32,
    pub load_avg: Option<LoadAverage>,
    /// When the machine booted, Unix ms.
    pub boot_time_ms: Option<u64>,
}

// ---- Conversions ----------------------------------------------------------

fn u32_of(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl From<ms::TopologySource> for TopologySource {
    fn from(s: ms::TopologySource) -> Self {
        match s {
            ms::TopologySource::DeviceTree => Self::DeviceTree,
            ms::TopologySource::Assumed => Self::Assumed,
        }
    }
}

impl From<&ms::Topology> for Topology {
    fn from(t: &ms::Topology) -> Self {
        Self {
            chip: t.chip.clone(),
            tiers: t
                .tiers
                .iter()
                .map(|t| Tier {
                    index: u32_of(t.index),
                    name: t.name.clone(),
                    core_count: t.core_count,
                    l2_cache_bytes: t.l2_cache_bytes,
                    cluster_type: t.cluster_type.clone(),
                    cluster_ids: t.cluster_ids.clone(),
                })
                .collect(),
            cpus: t
                .cpus
                .iter()
                .map(|c| CpuInfo {
                    logical_id: c.logical_id,
                    tier: u32_of(c.tier),
                    cluster_id: c.cluster_id,
                })
                .collect(),
            source: t.source.into(),
            note: t.note.clone(),
        }
    }
}

impl From<ms::FieldSource> for FieldSource {
    fn from(s: ms::FieldSource) -> Self {
        match s {
            ms::FieldSource::BsdInfo => Self::BsdInfo,
            ms::FieldSource::TaskInfo => Self::TaskInfo,
            ms::FieldSource::Rusage => Self::Rusage,
            ms::FieldSource::DarwinBg => Self::DarwinBg,
        }
    }
}

impl From<ms::ProcessStatus> for ProcessStatus {
    fn from(s: ms::ProcessStatus) -> Self {
        match s {
            ms::ProcessStatus::Idle => Self::Idle,
            ms::ProcessStatus::Running => Self::Running,
            ms::ProcessStatus::Sleeping => Self::Sleeping,
            ms::ProcessStatus::Stopped => Self::Stopped,
            ms::ProcessStatus::Zombie => Self::Zombie,
        }
    }
}

impl From<ms::QosClass> for QosClass {
    fn from(q: ms::QosClass) -> Self {
        match q {
            ms::QosClass::UserInteractive => Self::UserInteractive,
            ms::QosClass::UserInitiated => Self::UserInitiated,
            ms::QosClass::Default => Self::Default,
            ms::QosClass::Utility => Self::Utility,
            ms::QosClass::Background => Self::Background,
            ms::QosClass::Maintenance => Self::Maintenance,
            ms::QosClass::Unspecified => Self::Unspecified,
        }
    }
}

impl From<ms::ProcessRow> for ProcessRow {
    fn from(p: ms::ProcessRow) -> Self {
        Self {
            pid: p.pid,
            ppid: p.ppid,
            name: p.name,
            uid: p.uid,
            user: p.user,
            start_time_ms: p.start_time_ms,
            path: p.path,
            app_id: p.app_id,
            script: p.script,
            status: p.status.map(Into::into),
            threads: p.threads,
            cpu_pct: p.cpu_pct,
            cpu_avg_pct: p.cpu_avg_pct,
            top_tier_cpu_pct: p.top_tier_cpu_pct,
            cpu_time_ns: p.cpu_time_ns,
            top_tier_time_ns: p.top_tier_time_ns,
            qos: p.qos.map(Into::into),
            footprint_bytes: p.footprint_bytes,
            neural_bytes: p.neural_bytes,
            gpu_pct: p.gpu_pct,
            net_in_per_s: p.net_in_per_s,
            net_out_per_s: p.net_out_per_s,
            disk_read: p.disk_read,
            disk_written: p.disk_written,
            disk_read_per_s: p.disk_read_per_s,
            disk_written_per_s: p.disk_written_per_s,
            wakeups: p.wakeups,
            wakeups_per_s: p.wakeups_per_s,
            energy_nj: p.energy_nj,
            power_w: p.power_w,
            nice: p.nice,
            demoted: p.demoted,
            restricted: p.restricted,
            failed: p
                .failed
                .into_iter()
                .map(|f| FailedField {
                    source: f.source.into(),
                    errno: f.errno,
                })
                .collect(),
        }
    }
}

impl From<ms::SourceStatus> for SourceStatus {
    fn from(s: ms::SourceStatus) -> Self {
        match s {
            ms::SourceStatus::Available => Self::Available,
            ms::SourceStatus::Unavailable { reason } => Self::Unavailable { reason },
            ms::SourceStatus::NotRead => Self::NotRead,
        }
    }
}

impl From<ms::UsageReading> for UsageReading {
    fn from(r: ms::UsageReading) -> Self {
        Self {
            status: r.status.into(),
            interval_ms: r.interval_ms,
        }
    }
}

impl From<ms::DiskInfo> for DiskInfo {
    fn from(d: ms::DiskInfo) -> Self {
        Self {
            read_per_s: d.read_per_s,
            written_per_s: d.written_per_s,
            drives: d
                .drives
                .into_iter()
                .map(|d| DriveInfo {
                    name: d.name,
                    internal: d.internal,
                    health: d.health.map(|h| DriveHealth {
                        warning: h.warning,
                        temp_c: h.temp_c,
                        used_pct: h.used_pct,
                        spare_pct: h.spare_pct,
                        written_bytes: h.written_bytes,
                        media_errors: h.media_errors,
                    }),
                })
                .collect(),
        }
    }
}

impl From<ms::BatteryInfo> for BatteryInfo {
    fn from(b: ms::BatteryInfo) -> Self {
        Self {
            charge_pct: b.charge_pct,
            state: match b.state {
                ms::BatteryState::Charging => BatteryState::Charging,
                ms::BatteryState::Discharging => BatteryState::Discharging,
                ms::BatteryState::Idle => BatteryState::Idle,
            },
            plugged_in: b.plugged_in,
            power_w: b.power_w,
            minutes_left: b.minutes_left,
            cycles: b.cycles,
            temp_c: b.temp_c,
            max_capacity_pct: b.max_capacity_pct,
        }
    }
}

impl From<ms::Snapshot> for Snapshot {
    fn from(s: ms::Snapshot) -> Self {
        Self {
            taken_at_ms: s.taken_at_ms,
            interval_ms: s.interval_ms,
            chip: s.chip,
            topology_source: s.topology_source.into(),
            tiers: s
                .tiers
                .into_iter()
                .map(|t| TierInfo {
                    index: u32_of(t.index),
                    name: t.name,
                    core_count: t.core_count,
                    cluster_ids: t.cluster_ids,
                    load_pct: t.load_pct,
                    freq_mhz: t.freq_mhz,
                    active_pct: t.active_pct,
                    max_freq_mhz: t.max_freq_mhz,
                    capacity_pct: t.capacity_pct,
                })
                .collect(),
            clusters: s
                .clusters
                .into_iter()
                .map(|c| ClusterSample {
                    cluster_id: c.cluster_id,
                    tier: u32_of(c.tier),
                    logical_ids: c.logical_ids,
                    load_pct: c.load_pct,
                    freq_mhz: c.freq_mhz,
                    active_pct: c.active_pct,
                    capacity_pct: c.capacity_pct,
                })
                .collect(),
            cores: s
                .cores
                .into_iter()
                .map(|c| CoreSample {
                    logical_id: c.logical_id,
                    tier: u32_of(c.tier),
                    cluster_id: c.cluster_id,
                    user_pct: c.user_pct,
                    system_pct: c.system_pct,
                    total_pct: c.total_pct,
                    freq_mhz: c.freq_mhz,
                    active_pct: c.active_pct,
                })
                .collect(),
            power_status: s.power_status.into(),
            power_note: s.power_note,
            power: s.power.map(|p| PowerInfo {
                cpu_w: p.cpu_w,
                cpu_source: match p.cpu_source {
                    ms::CpuPowerSource::Measured => CpuPowerSource::Measured,
                    ms::CpuPowerSource::Estimated => CpuPowerSource::Estimated,
                    ms::CpuPowerSource::Unknown => CpuPowerSource::Unknown,
                },
                cpu_age_ms: p.cpu_age_ms,
                gpu_w: p.gpu_w,
                ane_w: p.ane_w,
                ram_w: p.ram_w,
                chip_w: p.chip_w,
                system_w: p.system_w,
            }),
            gpu: s.gpu.map(|g| GpuInfo {
                freq_mhz: g.freq_mhz,
                active_pct: g.active_pct,
            }),
            temps: s.temps.map(|t| Temps {
                cpu_c: t.cpu_c,
                gpu_c: t.gpu_c,
            }),
            fans: s
                .fans
                .into_iter()
                .map(|f| FanInfo {
                    name: f.name,
                    rpm: f.rpm,
                    max_rpm: f.max_rpm,
                })
                .collect(),
            memory: s.memory.map(|m| MemoryInfo {
                ram_total: m.ram_total,
                ram_used: m.ram_used,
                swap_total: m.swap_total,
                swap_used: m.swap_used,
                pressure_pct: m.pressure_pct,
            }),
            network: s.network.map(|n| NetworkInfo {
                in_per_s: n.in_per_s,
                out_per_s: n.out_per_s,
                vpn_in_per_s: n.vpn_in_per_s,
                vpn_out_per_s: n.vpn_out_per_s,
            }),
            disk: s.disk.map(Into::into),
            battery: s.battery.map(Into::into),
            process_gpu: s.process_gpu.map(Into::into),
            process_network: s.process_network.map(Into::into),
            apps: s
                .apps
                .into_iter()
                .map(|a| AppInfo {
                    id: a.id,
                    name: a.name,
                    path: a.path,
                })
                .collect(),
            processes: s.processes.into_iter().map(Into::into).collect(),
            cpu_user_pct: s.cpu_user_pct,
            cpu_system_pct: s.cpu_system_pct,
            cpu_total_pct: s.cpu_total_pct,
            process_count: u32_of(s.process_count),
            thread_count: s.thread_count,
            restricted_count: u32_of(s.restricted_count),
            load_avg: s
                .load_avg
                .map(|[one, five, fifteen]| LoadAverage { one, five, fifteen }),
            boot_time_ms: s.boot_time_ms,
        }
    }
}
