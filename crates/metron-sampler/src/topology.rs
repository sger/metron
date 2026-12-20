//! Which logical CPU belongs to which tier and cluster. Pure functions only.
//!
//! Tier names always come from `hw.perflevelN.name` (e.g. "Super" and
//! "Performance" on M5 Pro, "Performance" and "Efficiency" on M1–M4).
//!
//! Mapping strategy:
//! 1. **Device tree** (preferred). Group the IODeviceTree `cpus` nodes by
//!    `cluster-type` and match each group to the perf level with the same core
//!    count. When counts are ambiguous (e.g. 4 P + 4 E on M1), rank the
//!    cluster types `P` > `M` > `E` and pair them with perflevel 0, 1, 2.
//!    On M5 Pro this gives Super = `P` = logical 10–14 and
//!    Performance = `M` = logical 0–9.
//! 2. **Assumed** (fallback). Without a usable device tree, assume logical
//!    CPUs are numbered from the slowest tier to the fastest (highest
//!    perflevel index first), as on M1 Pro/Max and M5 Pro, and split each
//!    tier into clusters of `cpusperl2`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::raw::{RawCpuNode, RawPerfLevel, RawTopologyInput};
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopologySource {
    /// Read from IODeviceTree `cpus` cluster membership.
    DeviceTree,
    /// Derived from perflevel counts and an ordering assumption.
    Assumed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier {
    /// The perflevel index; 0 is the fastest tier.
    pub index: usize,
    pub name: String,
    pub core_count: u32,
    pub l2_cache_bytes: u64,
    /// Device-tree `cluster-type` letter, when known.
    pub cluster_type: Option<String>,
    pub cluster_ids: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuInfo {
    pub logical_id: u32,
    /// Index into [`Topology::tiers`].
    pub tier: usize,
    pub cluster_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    pub chip: String,
    /// Ordered fastest first (perflevel 0 first).
    pub tiers: Vec<Tier>,
    /// Indexed by logical CPU id.
    pub cpus: Vec<CpuInfo>,
    pub source: TopologySource,
    /// Why the fallback was used, or how an ambiguity was resolved.
    pub note: Option<String>,
}

impl Topology {
    /// Build the topology for a machine with `ncpu` logical CPUs (the length
    /// of the per-core tick array).
    pub fn from_input(input: &RawTopologyInput, ncpu: usize) -> Result<Self> {
        let levels = &input.perf_levels;
        if levels.is_empty() {
            return Err(Error::Topology("hw.nperflevels is 0".into()));
        }
        let (assignment, source, note) = match input.cpu_nodes.as_deref() {
            Some(nodes) => match from_device_tree(levels, nodes, ncpu) {
                Ok((a, note)) => (a, TopologySource::DeviceTree, note),
                Err(why) => (
                    assumed(levels, ncpu)?,
                    TopologySource::Assumed,
                    Some(format!(
                        "device tree unusable ({why}); assumed slowest-tier-first ordering"
                    )),
                ),
            },
            None => (
                assumed(levels, ncpu)?,
                TopologySource::Assumed,
                Some("device tree unreachable; assumed slowest-tier-first ordering".into()),
            ),
        };

        let cpus: Vec<CpuInfo> = assignment
            .iter()
            .enumerate()
            .map(|(i, a)| CpuInfo {
                logical_id: i as u32,
                tier: a.tier,
                cluster_id: a.cluster_id,
            })
            .collect();

        let tiers = levels
            .iter()
            .enumerate()
            .map(|(index, l)| {
                let mut cluster_ids: Vec<u32> = cpus
                    .iter()
                    .filter(|c| c.tier == index)
                    .map(|c| c.cluster_id)
                    .collect();
                cluster_ids.sort_unstable();
                cluster_ids.dedup();
                Tier {
                    index,
                    name: l.name.clone(),
                    core_count: l.logical_cpu,
                    l2_cache_bytes: l.l2_cache_bytes,
                    cluster_type: assignment
                        .iter()
                        .find(|a| a.tier == index)
                        .and_then(|a| a.cluster_type.clone()),
                    cluster_ids,
                }
            })
            .collect();

        Ok(Self {
            chip: input.chip.clone(),
            tiers,
            cpus,
            source,
            note,
        })
    }

    /// The tier a logical CPU belongs to.
    pub fn tier_of(&self, logical_id: usize) -> Option<&Tier> {
        self.cpus
            .get(logical_id)
            .and_then(|c| self.tiers.get(c.tier))
    }
}

#[derive(Debug, Clone)]
struct Assignment {
    tier: usize,
    cluster_id: u32,
    cluster_type: Option<String>,
}

fn type_rank(t: &str) -> u8 {
    match t {
        "P" => 0,
        "M" => 1,
        "E" => 2,
        _ => 3,
    }
}

/// Map device-tree nodes to perf levels. `Err` explains why it can't.
fn from_device_tree(
    levels: &[RawPerfLevel],
    nodes: &[RawCpuNode],
    ncpu: usize,
) -> Result<(Vec<Assignment>, Option<String>), String> {
    if nodes.len() != ncpu {
        return Err(format!("{} cpu nodes but {ncpu} logical CPUs", nodes.len()));
    }
    let mut seen = vec![false; ncpu];
    for n in nodes {
        match seen.get_mut(n.logical_id as usize) {
            Some(s) if !*s => *s = true,
            _ => return Err(format!("bad or duplicate logical-cpu-id {}", n.logical_id)),
        }
    }

    let mut groups: BTreeMap<&str, u32> = BTreeMap::new();
    for n in nodes {
        *groups.entry(n.cluster_type.as_str()).or_default() += 1;
    }
    if groups.len() != levels.len() {
        return Err(format!(
            "{} cluster types but {} perf levels",
            groups.len(),
            levels.len()
        ));
    }

    // Prefer matching by core count when every count is unique.
    let mut type_to_level: BTreeMap<&str, usize> = BTreeMap::new();
    let mut note = None;
    let counts_unique = {
        let mut c: Vec<u32> = levels.iter().map(|l| l.logical_cpu).collect();
        c.sort_unstable();
        c.windows(2).all(|w| w[0] != w[1])
    };
    if counts_unique {
        for (&t, &count) in &groups {
            let level = levels
                .iter()
                .position(|l| l.logical_cpu == count)
                .ok_or_else(|| format!("no perf level has {count} cores (cluster-type {t})"))?;
            type_to_level.insert(t, level);
        }
    } else {
        let mut types: Vec<&str> = groups.keys().copied().collect();
        types.sort_by_key(|t| (type_rank(t), *t));
        for (level, t) in types.iter().enumerate() {
            if groups[t] != levels[level].logical_cpu {
                return Err(format!(
                    "cluster-type {t} has {} cores but perflevel{level} has {}",
                    groups[t], levels[level].logical_cpu
                ));
            }
            type_to_level.insert(t, level);
        }
        note = Some("tier core counts are equal; matched cluster types by rank P > M > E".into());
    }

    let mut out = vec![
        Assignment {
            tier: 0,
            cluster_id: 0,
            cluster_type: None,
        };
        ncpu
    ];
    for n in nodes {
        out[n.logical_id as usize] = Assignment {
            tier: type_to_level[n.cluster_type.as_str()],
            cluster_id: n.cluster_id,
            cluster_type: Some(n.cluster_type.clone()),
        };
    }
    Ok((out, note))
}

/// Fallback: logical CPUs numbered slowest tier first.
fn assumed(levels: &[RawPerfLevel], ncpu: usize) -> Result<Vec<Assignment>> {
    let total: usize = levels.iter().map(|l| l.logical_cpu as usize).sum();
    if total != ncpu {
        return Err(Error::Topology(format!(
            "perf levels list {total} CPUs but the kernel reports {ncpu}"
        )));
    }
    let mut out = Vec::with_capacity(ncpu);
    let mut cluster_id = 0u32;
    for (tier, level) in levels.iter().enumerate().rev() {
        let per_cluster = if level.cpus_per_l2 == 0 {
            level.logical_cpu
        } else {
            level.cpus_per_l2
        };
        for i in 0..level.logical_cpu {
            if i > 0 && i % per_cluster == 0 {
                cluster_id += 1;
            }
            out.push(Assignment {
                tier,
                cluster_id,
                cluster_type: None,
            });
        }
        cluster_id += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(name: &str, n: u32, per_l2: u32) -> RawPerfLevel {
        RawPerfLevel {
            name: name.into(),
            physical_cpu: n,
            logical_cpu: n,
            l2_cache_bytes: 0,
            cpus_per_l2: per_l2,
        }
    }

    fn node(id: u32, cluster: u32, t: &str) -> RawCpuNode {
        RawCpuNode {
            logical_id: id,
            cluster_id: cluster,
            cluster_type: t.into(),
        }
    }

    /// As read from the Mac mini M5 Pro.
    fn m5_pro(with_tree: bool) -> RawTopologyInput {
        let mut nodes = Vec::new();
        for id in 0..15 {
            let (cluster, t) = match id {
                0..=4 => (0, "M"),
                5..=9 => (1, "M"),
                _ => (2, "P"),
            };
            nodes.push(node(id, cluster, t));
        }
        RawTopologyInput {
            chip: "Apple M5 Pro".into(),
            perf_levels: vec![level("Super", 5, 5), level("Performance", 10, 5)],
            cpu_nodes: with_tree.then_some(nodes),
        }
    }

    fn tier_names(t: &Topology) -> Vec<&str> {
        t.cpus
            .iter()
            .map(|c| t.tiers[c.tier].name.as_str())
            .collect()
    }

    #[test]
    fn m5_pro_device_tree_puts_super_on_10_to_14() {
        let t = Topology::from_input(&m5_pro(true), 15).unwrap();
        assert_eq!(t.source, TopologySource::DeviceTree);
        assert_eq!(t.note, None);
        let names = tier_names(&t);
        assert!(names[..10].iter().all(|&n| n == "Performance"));
        assert!(names[10..].iter().all(|&n| n == "Super"));
        assert_eq!(t.tiers[0].name, "Super");
        assert_eq!(t.tiers[0].cluster_ids, vec![2]);
        assert_eq!(t.tiers[0].cluster_type.as_deref(), Some("P"));
        assert_eq!(t.tiers[1].cluster_ids, vec![0, 1]);
        assert_eq!(t.cpus[7].cluster_id, 1);
    }

    #[test]
    fn m5_pro_fallback_agrees_with_device_tree() {
        let tree = Topology::from_input(&m5_pro(true), 15).unwrap();
        let assumed = Topology::from_input(&m5_pro(false), 15).unwrap();
        assert_eq!(assumed.source, TopologySource::Assumed);
        assert!(assumed.note.is_some());
        assert_eq!(tier_names(&assumed), tier_names(&tree));
        assert_eq!(assumed.tiers[1].cluster_ids, vec![0, 1]);
        assert_eq!(assumed.tiers[0].cluster_ids, vec![2]);
    }

    #[test]
    fn m1_equal_counts_resolved_by_rank() {
        // M1: E cores 0–3 (cluster 0), P cores 4–7 (cluster 1); perflevel0 = Performance.
        let mut nodes: Vec<_> = (0..4).map(|i| node(i, 0, "E")).collect();
        nodes.extend((4..8).map(|i| node(i, 1, "P")));
        let input = RawTopologyInput {
            chip: "Apple M1".into(),
            perf_levels: vec![level("Performance", 4, 4), level("Efficiency", 4, 4)],
            cpu_nodes: Some(nodes),
        };
        let t = Topology::from_input(&input, 8).unwrap();
        assert_eq!(t.source, TopologySource::DeviceTree);
        assert!(t.note.as_deref().unwrap().contains("rank"));
        assert_eq!(t.tier_of(0).unwrap().name, "Efficiency");
        assert_eq!(t.tier_of(7).unwrap().name, "Performance");
    }

    #[test]
    fn m1_pro_unequal_counts() {
        // M1 Pro: 2 E (0–1), 8 P in two clusters (2–5, 6–9).
        let mut nodes = vec![node(0, 0, "E"), node(1, 0, "E")];
        nodes.extend((2..6).map(|i| node(i, 1, "P")));
        nodes.extend((6..10).map(|i| node(i, 2, "P")));
        let input = RawTopologyInput {
            chip: "Apple M1 Pro".into(),
            perf_levels: vec![level("Performance", 8, 4), level("Efficiency", 2, 2)],
            cpu_nodes: Some(nodes),
        };
        let t = Topology::from_input(&input, 10).unwrap();
        assert_eq!(t.tier_of(1).unwrap().name, "Efficiency");
        assert_eq!(t.tier_of(2).unwrap().name, "Performance");
        assert_eq!(t.tiers[0].cluster_ids, vec![1, 2]);
    }

    #[test]
    fn bad_device_tree_falls_back() {
        let mut input = m5_pro(true);
        input.cpu_nodes.as_mut().unwrap().pop();
        let t = Topology::from_input(&input, 15).unwrap();
        assert_eq!(t.source, TopologySource::Assumed);
        assert!(t.note.as_deref().unwrap().contains("14 cpu nodes"));
    }

    #[test]
    fn cpu_count_mismatch_is_an_error() {
        assert!(Topology::from_input(&m5_pro(false), 16).is_err());
    }
}
