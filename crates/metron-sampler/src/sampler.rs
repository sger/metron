use crate::history::CpuHistory;
use crate::power::{PowerAge, PowerSource};
use crate::raw::{PowerReading, RawSample};
use crate::snapshot::{Snapshot, build_snapshot};
use crate::topology::Topology;
use crate::usage::{Extras, Meter};
use crate::{Result, sys};

/// Pull-based sampler. Call [`Sampler::tick`] about once a second; each call
/// returns a finished [`Snapshot`] covering the time since the previous call
/// (or since the sampler was created, for the first tick).
///
/// `Sampler` is `Send`, so it can live on a background thread or actor.
pub struct Sampler {
    topology: Topology,
    collector: sys::Collector,
    prev: RawSample,
    power: Result<Box<dyn PowerSource>, String>,
    reads_power: bool,
    /// Power is on again and nothing has been read since.
    power_is_stale: bool,
    history: CpuHistory,
    power_age: PowerAge,
    gpu: Meter,
    network: Meter,
}

// The app drives the sampler from a background thread,
// which requires `Send`. Keep it that way.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Sampler>();
};

impl Sampler {
    /// Read the topology, start the IOReport (macmon) power source and take
    /// the baseline sample. While the power source can't start, the sampler
    /// works without it, reports power as unavailable and keeps trying.
    pub fn new() -> Result<Self> {
        Self::build(Ok(Box::new(sys::power_source())))
    }

    /// A sampler without frequency, residency, power, temperature or memory
    /// figures (no IOReport access at all).
    pub fn without_power() -> Result<Self> {
        Self::build(Err("disabled".into()))
    }

    /// A sampler with a custom power source (tests, or an alternative backend).
    pub fn with_power_source(source: Box<dyn PowerSource>) -> Result<Self> {
        Self::build(Ok(source))
    }

    fn build(power: Result<Box<dyn PowerSource>, String>) -> Result<Self> {
        // The power source's interval starts when it is created, so take our
        // baseline right after it.
        let mut collector = sys::Collector::new();
        let prev = collector.collect()?;
        let topology = Topology::from_input(&sys::read_topology_input()?, prev.cores.len())?;
        Ok(Self {
            topology,
            collector,
            prev,
            power,
            reads_power: true,
            power_is_stale: false,
            history: CpuHistory::default(),
            power_age: PowerAge::default(),
            gpu: Meter::default(),
            network: Meter::default(),
        })
    }

    pub fn topology(&self) -> &Topology {
        &self.topology
    }

    /// How often to read GPU and network per process; never by default. The
    /// first tick after turning one on covers the time since.
    pub fn set_extras(&mut self, extras: Extras) {
        let now = sys::now_ns();
        self.gpu
            .set(extras.process_gpu, now, || Box::new(sys::GpuClients));
        self.network.set(extras.process_network, now, || {
            Box::<sys::NetworkClients>::default()
        });
    }

    /// Whether to read frequency, residency, power, temperatures, fans and
    /// memory; on at first. They are half the cost of a tick. The first tick
    /// after turning them on still has none: its reading would cover all the
    /// time since they were turned off.
    pub fn set_power(&mut self, on: bool) {
        self.power_is_stale |= on && !self.reads_power;
        self.reads_power = on;
    }

    /// Take a new sample and build a snapshot against the previous one.
    pub fn tick(&mut self) -> Result<Snapshot> {
        let cur = self.collector.collect()?;
        // Read power immediately after the counters so both cover the same interval.
        let reading = match &mut self.power {
            Err(reason) => PowerReading::Unavailable(reason.clone()),
            Ok(_) if !self.reads_power => PowerReading::NotRead,
            Ok(source) => match source.read() {
                PowerReading::Available(_) if self.power_is_stale => {
                    self.power_is_stale = false;
                    PowerReading::NotRead
                }
                reading => reading,
            },
        };
        let mut snapshot = build_snapshot(&self.topology, &self.prev, &cur, &reading)?;
        self.history.apply(&cur, &mut snapshot);
        self.power_age.apply(&mut snapshot);
        let now = sys::now_ns();
        if let Some(usage) = self.gpu.tick(now) {
            usage.apply_gpu(&mut snapshot);
        }
        if let Some(usage) = self.network.tick(now) {
            usage.apply_network(&mut snapshot);
        }
        self.prev = cur;
        Ok(snapshot)
    }
}

/// Start the production power source (macmon on a worker thread). `Err` when
/// it isn't ready within 10 s.
pub fn start_power_source() -> std::result::Result<Box<dyn PowerSource>, String> {
    let source = sys::power_source();
    match source.problem() {
        Some(reason) => Err(reason),
        None => Ok(Box::new(source)),
    }
}
