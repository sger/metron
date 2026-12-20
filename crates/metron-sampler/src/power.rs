//! Cluster frequency, residency and power. Pure mapping from a macmon
//! reading onto Metron's topology; the reading itself comes from a
//! [`PowerSource`] (macmon on a worker thread in production, fixtures in tests).

use crate::raw::{PowerReading, RawPowerCore};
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoreActivity {
    pub freq_mhz: u32,
    pub active_ratio: f64,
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
        };
    };
    let unmatched = |why: String| CoreMap {
        cores: vec![None; n],
        note: Some(why),
    };

    if sample.tiers.len() != topology.tiers.len() {
        return unmatched(format!(
            "macmon reports {} CPU tiers, topology has {}",
            sample.tiers.len(),
            topology.tiers.len()
        ));
    }

    let mut cores = vec![None; n];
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
            });
        }
    }
    CoreMap { cores, note: None }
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
                },
                RawPowerTier {
                    label: "S".into(),
                    cores: sup,
                },
            ],
            cpu_w: 1.0,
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
        };
        let b = CoreActivity {
            freq_mhz: 4000,
            active_ratio: 0.1,
        };
        let idle = CoreActivity {
            freq_mhz: 0,
            active_ratio: 0.0,
        };
        // (1000·0.3 + 4000·0.1) / 0.4 = 1750; the idle core doesn't drag it to 0.
        assert_eq!(active_weighted_mhz([&a, &b, &idle]), Some(1750));
        assert_eq!(active_weighted_mhz([&idle]), None);
        let pct = mean_active_pct([&a, &b, &idle]).unwrap();
        assert!((pct - 40.0 / 3.0).abs() < 1e-9);
    }
}
