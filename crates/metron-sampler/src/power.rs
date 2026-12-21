//! Cluster frequency, residency and power. Pure mapping from a macmon
//! reading onto Metron's topology; the reading itself comes from a
//! [`PowerSource`] (macmon on a worker thread in production, fixtures in tests).

use crate::raw::{PowerReading, RawPowerCore};
use crate::snapshot::Snapshot;
use crate::topology::Topology;

/// Anything that can produce one [`PowerReading`] per tick, covering the time
/// since its previous read.
pub trait PowerSource: Send {
    fn read(&mut self) -> PowerReading;
}

/// Per-logical-CPU frequency and residency, or why it isn't available.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoreMap {
    /// Indexed by logical CPU id. `None` when the tiers could not be matched.
    pub cores: Vec<Option<CoreActivity>>,
    pub note: Option<String>,
    /// Top frequency per topology tier, when known.
    pub tier_max_mhz: Vec<Option<u32>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoreActivity {
    pub freq_mhz: u32,
    pub active_ratio: f64,
    /// The core's top frequency.
    pub max_mhz: Option<u32>,
}

/// Match macmon's per-core data to logical CPUs.
///
/// macmon orders tiers slowest first; [`Topology`] orders them fastest first.
/// Within a tier, macmon cores (sorted by die, then core index) are matched
/// to the tier's logical CPUs in ascending order. If tier counts, core counts
/// or tier labels disagree, nothing is matched and `note` says why.
pub fn map_cores(topology: &Topology, reading: &PowerReading) -> CoreMap {
    let n = topology.cpus.len();
    let PowerReading::Available(sample) = reading else {
        return CoreMap {
            cores: vec![None; n],
            note: None,
            tier_max_mhz: vec![None; topology.tiers.len()],
        };
    };
    let unmatched = |why: String| CoreMap {
        cores: vec![None; n],
        note: Some(why),
        tier_max_mhz: vec![None; topology.tiers.len()],
    };

    if sample.tiers.len() != topology.tiers.len() {
        return unmatched(format!(
            "macmon reports {} CPU tiers, topology has {}",
            sample.tiers.len(),
            topology.tiers.len()
        ));
    }

    let mut cores = vec![None; n];
    let mut tier_max_mhz = Vec::with_capacity(topology.tiers.len());
    for (tier, power_tier) in topology.tiers.iter().zip(sample.tiers.iter().rev()) {
        let label_ok = power_tier.label == "_"
            || tier
                .name
                .chars()
                .next()
                .is_some_and(|c| c.to_string() == power_tier.label);
        if !label_ok {
            return unmatched(format!(
                "macmon tier '{}' does not match tier '{}'",
                power_tier.label, tier.name
            ));
        }
        let mut logical: Vec<usize> = topology
            .cpus
            .iter()
            .filter(|c| c.tier == tier.index)
            .map(|c| c.logical_id as usize)
            .collect();
        logical.sort_unstable();
        if logical.len() != power_tier.cores.len() {
            return unmatched(format!(
                "macmon tier '{}' has {} cores, tier '{}' has {}",
                power_tier.label,
                power_tier.cores.len(),
                tier.name,
                logical.len()
            ));
        }
        let mut ordered: Vec<&RawPowerCore> = power_tier.cores.iter().collect();
        ordered.sort_by_key(|c| (c.die_id, c.core_id));
        for (id, core) in logical.into_iter().zip(ordered) {
            cores[id] = Some(CoreActivity {
                freq_mhz: core.freq_mhz,
                active_ratio: core.active_ratio,
                max_mhz: power_tier.max_freq_mhz,
            });
        }
        tier_max_mhz.push(power_tier.max_freq_mhz);
    }
    CoreMap {
        cores,
        note: None,
        tier_max_mhz,
    }
}

/// Frequency averaged over active time: Σ(f·a) / Σa. `None` when every core
/// in the group was idle for the whole interval.
pub fn active_weighted_mhz<'a>(cores: impl IntoIterator<Item = &'a CoreActivity>) -> Option<u32> {
    let (weighted, active) = cores.into_iter().fold((0.0, 0.0), |(w, a), c| {
        (
            w + f64::from(c.freq_mhz) * c.active_ratio,
            a + c.active_ratio,
        )
    });
    (active > 0.0).then(|| (weighted / active).round() as u32)
}

/// Mean active residency in percent.
pub fn mean_active_pct<'a>(cores: impl IntoIterator<Item = &'a CoreActivity>) -> Option<f64> {
    let (sum, n) = cores
        .into_iter()
        .fold((0.0, 0usize), |(s, n), c| (s + c.active_ratio, n + 1));
    (n > 0).then(|| sum * 100.0 / n as f64)
}

/// Share of the cores' full capacity in use, in percent: load × frequency ÷
/// top frequency, averaged over the cores. A core that is busy all the time
/// at half its top frequency uses 50 %. `None` when a top frequency is
/// unknown.
///
/// Each item is a core's tick load (0–100) and its activity. The load comes
/// from scheduler ticks rather than `active_ratio` because macOS 27 now and
/// then reports an idle cluster as 100 % active.
pub fn capacity_pct<'a>(cores: impl IntoIterator<Item = (f64, &'a CoreActivity)>) -> Option<f64> {
    let mut sum = 0.0;
    let mut n = 0usize;
    for (load_pct, core) in cores {
        let max = core.max_mhz.filter(|&m| m > 0)?;
        sum += load_pct * f64::from(core.freq_mhz) / f64::from(max);
        n += 1;
    }
    (n > 0).then(|| (sum / n as f64).clamp(0.0, 100.0))
}

/// How long the CPU power figure has been stuck. macOS 27 can freeze energy
/// counters, which then repeat a value or read zero; a live one changes every
/// tick. The [`Sampler`](crate::Sampler) feeds it one snapshot per tick.
#[derive(Debug, Default)]
pub struct PowerAge {
    last_w: Option<f64>,
    age_ms: f64,
}

impl PowerAge {
    /// Set `power.cpu_age_ms`: 0 for a fresh figure, otherwise the time since
    /// it last changed.
    pub fn apply(&mut self, snapshot: &mut Snapshot) {
        let Some(power) = &mut snapshot.power else {
            // No reading at all: start over when power comes back.
            *self = Self::default();
            return;
        };
        if power.cpu_w.is_some() && power.cpu_w != self.last_w {
            self.last_w = power.cpu_w;
            self.age_ms = 0.0;
        } else {
            self.age_ms += snapshot.interval_ms;
        }
        power.cpu_age_ms = self.age_ms.round() as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::{RawCpuNode, RawPerfLevel, RawPowerSample, RawPowerTier, RawTopologyInput};

    fn m5_pro() -> Topology {
        let nodes = (0..15)
            .map(|id| RawCpuNode {
                logical_id: id,
                cluster_id: id / 5,
                cluster_type: if id >= 10 { "P" } else { "M" }.into(),
            })
            .collect();
        let level = |name: &str, n| RawPerfLevel {
            name: name.into(),
            physical_cpu: n,
            logical_cpu: n,
            l2_cache_bytes: 0,
            cpus_per_l2: 5,
        };
        let input = RawTopologyInput {
            chip: "Apple M5 Pro".into(),
            perf_levels: vec![level("Super", 5), level("Performance", 10)],
            cpu_nodes: Some(nodes),
        };
        Topology::from_input(&input, 15).unwrap()
    }

    fn core(core_id: u32, freq_mhz: u32, active_ratio: f64) -> RawPowerCore {
        RawPowerCore {
            die_id: 0,
            core_id,
            freq_mhz,
            active_ratio,
        }
    }

    /// As macmon reported it on the M5 Pro: P (Performance) first, then S.
    fn reading() -> PowerReading {
        let perf = [0, 1, 2, 3, 4, 10, 11, 12, 13, 14]
            .iter()
            .map(|&id| core(id, 1000 + id, id as f64 / 100.0))
            .collect();
        let sup = (0..5).map(|id| core(id, 4000 + id, 0.5)).collect();
        PowerReading::Available(RawPowerSample {
            tiers: vec![
                RawPowerTier {
                    label: "P".into(),
                    cores: perf,
                    max_freq_mhz: Some(4380),
                },
                RawPowerTier {
                    label: "S".into(),
                    cores: sup,
                    max_freq_mhz: Some(4608),
                },
            ],
            cpu_w: 1.0,
            cpu_source: Default::default(),
            gpu_w: 0.0,
            ane_w: 0.0,
            ram_w: 0.0,
            chip_w: 1.0,
            system_w: None,
            gpu_freq_mhz: 0,
            gpu_active_ratio: 0.0,
            cpu_temp_c: None,
            gpu_temp_c: None,
            ram_total: 0,
            ram_used: 0,
            swap_total: 0,
            swap_used: 0,
            mem_pressure_pct: None,
            fans: vec![],
        })
    }

    #[test]
    fn maps_m5_pro_tiers_reversed_and_cores_in_order() {
        let map = map_cores(&m5_pro(), &reading());
        assert_eq!(map.note, None);
        // Performance = logical 0–9 ← macmon P cores 0–4, 10–14.
        assert_eq!(map.cores[0].unwrap().freq_mhz, 1000);
        assert_eq!(map.cores[4].unwrap().freq_mhz, 1004);
        assert_eq!(map.cores[5].unwrap().freq_mhz, 1010);
        assert_eq!(map.cores[9].unwrap().freq_mhz, 1014);
        // Super = logical 10–14 ← macmon S cores 0–4.
        assert_eq!(map.cores[10].unwrap().freq_mhz, 4000);
        assert_eq!(map.cores[14].unwrap().freq_mhz, 4004);
        // Top frequencies follow the topology's order, fastest tier first.
        assert_eq!(map.tier_max_mhz, [Some(4608), Some(4380)]);
        assert_eq!(map.cores[14].unwrap().max_mhz, Some(4608));
        assert_eq!(map.cores[0].unwrap().max_mhz, Some(4380));
    }

    #[test]
    fn label_mismatch_maps_nothing() {
        let PowerReading::Available(mut s) = reading() else {
            unreachable!()
        };
        s.tiers.reverse();
        let map = map_cores(&m5_pro(), &PowerReading::Available(s));
        assert!(map.cores.iter().all(Option::is_none));
        assert!(map.note.unwrap().contains("does not match"));
    }

    #[test]
    fn core_count_mismatch_maps_nothing() {
        let PowerReading::Available(mut s) = reading() else {
            unreachable!()
        };
        s.tiers[0].cores.pop();
        let map = map_cores(&m5_pro(), &PowerReading::Available(s));
        assert!(map.cores.iter().all(Option::is_none));
        assert!(map.note.unwrap().contains("9 cores"));
    }

    #[test]
    fn unavailable_maps_nothing_without_a_note() {
        let map = map_cores(&m5_pro(), &PowerReading::Unavailable("x".into()));
        assert_eq!(map.cores.len(), 15);
        assert!(map.cores.iter().all(Option::is_none));
        assert_eq!(map.note, None);
    }

    #[test]
    fn frequency_is_weighted_by_active_time() {
        let a = CoreActivity {
            freq_mhz: 1000,
            active_ratio: 0.3,
            max_mhz: None,
        };
        let b = CoreActivity {
            freq_mhz: 4000,
            active_ratio: 0.1,
            max_mhz: None,
        };
        let idle = CoreActivity {
            freq_mhz: 0,
            active_ratio: 0.0,
            max_mhz: None,
        };
        // (1000·0.3 + 4000·0.1) / 0.4 = 1750; the idle core doesn't drag it to 0.
        assert_eq!(active_weighted_mhz([&a, &b, &idle]), Some(1750));
        assert_eq!(active_weighted_mhz([&idle]), None);
        let pct = mean_active_pct([&a, &b, &idle]).unwrap();
        assert!((pct - 40.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn capacity_counts_frequency() {
        let at = |freq_mhz, max_mhz| CoreActivity {
            freq_mhz,
            active_ratio: 1.0,
            max_mhz,
        };
        let half = at(2000, Some(4000));
        let full = at(4000, Some(4000));
        // Busy all the time at half speed is half the core.
        assert_eq!(capacity_pct([(100.0, &half)]), Some(50.0));
        assert_eq!(capacity_pct([(100.0, &half), (50.0, &full)]), Some(50.0));
        // No load uses nothing, even when IOReport claims full residency.
        assert_eq!(capacity_pct([(0.0, &full)]), Some(0.0));
        assert_eq!(capacity_pct([(100.0, &at(2000, None))]), None);
        assert_eq!(capacity_pct([]), None);
    }
}
