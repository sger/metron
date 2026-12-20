//! Raw samples in, finished numbers out. Pure functions only: no clocks, no
//! syscalls, so tests can feed recorded fixtures synchronously.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::raw::{RawCoreTicks, RawProcess, RawSample};
use crate::topology::{Topology, TopologySource};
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
    /// Indexed by logical CPU id.
    pub cores: Vec<CoreSample>,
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
    /// `getpriority(PRIO_DARWIN_PROCESS)`: demoted flag.
    DarwinBg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedField {
    pub source: FieldSource,
    pub errno: i32,
}

/// One process. `None` means the value couldn't be read (see `failed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessRow {
    pub pid: i32,
    pub ppid: Option<i32>,
    pub name: String,
    pub uid: Option<u32>,
    pub user: Option<String>,
    pub threads: Option<u32>,
    /// Percent of one core (Activity Monitor convention: 2 busy cores = 200 %).
    pub cpu_pct: Option<f64>,
    /// Cumulative user + system CPU time.
    pub cpu_time_ns: Option<u64>,
    pub footprint_bytes: Option<u64>,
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
pub fn build_snapshot(topology: &Topology, prev: &RawSample, cur: &RawSample) -> Result<Snapshot> {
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

    let cores: Vec<CoreSample> = topology
        .cpus
        .iter()
        .zip(prev.cores.iter().zip(&cur.cores))
        .map(|(cpu, (p, c))| {
            let (user_pct, system_pct) = core_load(p, c);
            CoreSample {
                logical_id: cpu.logical_id,
                tier: cpu.tier,
                cluster_id: cpu.cluster_id,
                user_pct,
                system_pct,
                total_pct: user_pct + system_pct,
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
        .map(|t| TierInfo {
            index: t.index,
            name: t.name.clone(),
            core_count: t.core_count,
            cluster_ids: t.cluster_ids.clone(),
            load_pct: mean(
                &|c| c.total_pct,
                &mut cores.iter().filter(|c| c.tier == t.index),
            ),
        })
        .collect();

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
            process_row(p, before, born_in_interval, dt_ns)
        })
        .collect();
    processes.sort_by_key(|p| p.pid);

    Ok(Snapshot {
        taken_at_ms: cur.taken_at_ms,
        interval_ms: dt_ns as f64 / 1e6,
        chip: topology.chip.clone(),
        topology_source: topology.source,
        cpu_user_pct: mean(&|c| c.user_pct, &mut cores.iter()),
        cpu_system_pct: mean(&|c| c.system_pct, &mut cores.iter()),
        cpu_total_pct: mean(&|c| c.total_pct, &mut cores.iter()),
        process_count: processes.len(),
        thread_count: processes
            .iter()
            .filter_map(|p| p.threads)
            .map(u64::from)
            .sum(),
        restricted_count: processes.iter().filter(|p| p.restricted).count(),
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

fn start_time_us(p: &RawProcess) -> Option<u64> {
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
    let wakeups = ru.map(|r| r.pkg_idle_wakeups + r.interrupt_wakeups);
    let prev_wakeups = prev_ru.map(|r| r.pkg_idle_wakeups + r.interrupt_wakeups);
    let energy = ru.and_then(|r| r.energy_nj);

    ProcessRow {
        pid: p.pid,
        ppid: bsd.map(|b| b.ppid),
        name: bsd.map_or_else(|| format!("<pid {}>", p.pid), |b| b.name.clone()),
        uid: bsd.map(|b| b.uid),
        user: p.user.clone(),
        threads: task.map(|t| t.threads),
        cpu_pct: rate(cpu_time, prev.and_then(cpu_time_ns), 100.0),
        cpu_time_ns: cpu_time,
        footprint_bytes: ru.map(|r| r.phys_footprint),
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
