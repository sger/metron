use crate::raw::RawSample;
use crate::snapshot::{Snapshot, build_snapshot};
use crate::topology::Topology;
use crate::{Result, sys};

/// Pull-based sampler. Call [`Sampler::tick`] about once a second; each call
/// returns a finished [`Snapshot`] covering the time since the previous call
/// (or since [`Sampler::new`] for the first tick).
pub struct Sampler {
    topology: Topology,
    collector: sys::Collector,
    prev: RawSample,
}

impl Sampler {
    /// Read the topology and take the baseline sample.
    pub fn new() -> Result<Self> {
        let mut collector = sys::Collector::new();
        let prev = collector.collect()?;
        let topology = Topology::from_input(&sys::read_topology_input()?, prev.cores.len())?;
        Ok(Self {
            topology,
            collector,
            prev,
        })
    }

    pub fn topology(&self) -> &Topology {
        &self.topology
    }

    /// Take a new sample and build a snapshot against the previous one.
    pub fn tick(&mut self) -> Result<Snapshot> {
        let cur = self.collector.collect()?;
        let snapshot = build_snapshot(&self.topology, &self.prev, &cur)?;
        self.prev = cur;
        Ok(snapshot)
    }
}
