//! Cluster frequency, residency and power from IOReport/SMC via `macmon`.
//!
//! `macmon::Sampler` holds raw CoreFoundation/IOKit pointers and is not
//! `Send`, so it lives on its own thread and answers one request per tick
//! over a channel. That keeps Metron's `Sampler` `Send` (the app needs it) and
//! isolates the private API: if it fails or panics, readings become
//! `Unavailable` and everything else keeps working.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use macmon::Parts;

use super::sysctl;
use crate::kept::Kept;
use crate::raw::{
    CpuPowerSource, FanInfo, PowerReading, RawPowerCore, RawPowerSample, RawPowerTier,
};
use crate::restart::{Restarting, Startup, Worker};

/// How long a tick waits for the worker. A read normally takes ~30 ms.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the first sample waits for the worker's start. That normally
/// takes under half a second, but 20 s and more while the Mac logs in.
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// There are dozens of temperature sensors, and each is a call that waits
/// for the SMC: 12 ms for the 76 of an M5 Pro. They change slowly.
const SENSORS_EVERY: Duration = Duration::from_secs(10);

/// macmon on a thread of its own, started again whenever it fails.
pub(crate) fn power_source() -> Restarting {
    let start = || MacmonWorker::start().map(|w| Box::new(w) as Box<dyn Worker>);
    Restarting::begin(Box::new(start), START_TIMEOUT, super::now_ns)
}

struct MacmonWorker {
    ready: Receiver<Result<(), String>>,
    request: Sender<()>,
    response: Receiver<PowerReading>,
    /// A read that took too long: its answer is still to come.
    is_behind: bool,
}

impl MacmonWorker {
    /// Its first reading covers the time since it said it is ready.
    fn start() -> Result<Self, String> {
        let (request, requests) = mpsc::channel::<()>();
        let (respond, response) = mpsc::channel::<PowerReading>();
        let (started, ready) = mpsc::channel::<Result<(), String>>();

        thread::Builder::new()
            .name("metron-macmon".into())
            .spawn(move || {
                let mut sampler = match macmon::Sampler::with_clpc() {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = started.send(Err(format!("macmon init failed: {e}")));
                        return;
                    }
                };
                let cpu_source = cpu_power_source(&mut sampler);
                sampler.allow_fallback();
                let mut sensors = Kept::new(SENSORS_EVERY);
                let max_mhz: Vec<Option<u32>> = sampler
                    .get_soc_info()
                    .cpu_tiers
                    .iter()
                    .map(|t| t.freqs.iter().copied().max().filter(|&f| f > 0))
                    .collect();
                if started.send(Ok(())).is_err() {
                    return;
                }
                while requests.recv().is_ok() {
                    let now_ns = super::now_ns();
                    let parts = Parts {
                        sensors: sensors.is_due(now_ns),
                        ..Parts::POWER
                    };
                    let reading = match sampler.get_metrics_of(parts) {
                        Ok(m) => {
                            if parts.sensors {
                                sensors.keep(Sensors::of(&m), now_ns);
                            }
                            let sensors = sensors.get().cloned().unwrap_or_default();
                            let sample = convert(&m, &max_mhz, cpu_source, sensors);
                            PowerReading::Available(sample)
                        }
                        Err(e) => PowerReading::Unavailable(format!("macmon read failed: {e}")),
                    };
                    if respond.send(reading).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| format!("could not start macmon thread: {e}"))?;

        Ok(Self {
            ready,
            request,
            response,
            is_behind: false,
        })
    }
}

impl Worker for MacmonWorker {
    fn startup(&mut self, wait: Duration) -> Startup {
        match self.ready.recv_timeout(wait) {
            Ok(Ok(())) => Startup::Ready,
            Ok(Err(reason)) => Startup::Failed(reason),
            Err(RecvTimeoutError::Timeout) => Startup::Pending,
            Err(RecvTimeoutError::Disconnected) => {
                Startup::Failed("macmon stopped while it started".into())
            }
        }
    }

    fn read(&mut self) -> Result<PowerReading, String> {
        let ended = || "macmon worker stopped".to_owned();
        if self.is_behind {
            // The late answer belongs to an earlier tick: drop it.
            match self.response.try_recv() {
                Ok(_) => self.is_behind = false,
                Err(TryRecvError::Empty) => {
                    return Ok(PowerReading::Unavailable("macmon read timed out".into()));
                }
                Err(TryRecvError::Disconnected) => return Err(ended()),
            }
        }
        self.request.send(()).map_err(|_| ended())?;
        match self.response.recv_timeout(READ_TIMEOUT) {
            Ok(reading) => Ok(reading),
            Err(RecvTimeoutError::Timeout) => {
                self.is_behind = true;
                Ok(PowerReading::Unavailable("macmon read timed out".into()))
            }
            Err(RecvTimeoutError::Disconnected) => Err(ended()),
        }
    }
}

/// Whether macmon's CPU watts come from an energy counter on this Mac.
///
/// Up to macOS 26 they do. macOS 27 froze the public counters; macmon reads
/// hidden ones (AppleCLPC) on chips it has a mapping for and estimates on the
/// rest. It doesn't say which, so ask once for a counters-only reading: it
/// fails where macmon would fall back. `sampler` has to be one that doesn't.
fn cpu_power_source(sampler: &mut macmon::Sampler) -> CpuPowerSource {
    let major = sysctl::string("kern.osproductversion")
        .ok()
        .and_then(|v| v.split('.').next()?.parse::<u32>().ok());
    match major {
        None => CpuPowerSource::Unknown,
        Some(..27) => CpuPowerSource::Measured,
        Some(_) => {
            // Something has to be counted first.
            thread::sleep(Duration::from_millis(20));
            match sampler.get_metrics_of(Parts::POWER) {
                Ok(_) => CpuPowerSource::Measured,
                Err(_) => CpuPowerSource::Estimated,
            }
        }
    }
}

/// What is read less often than the rest.
#[derive(Clone, Default)]
struct Sensors {
    cpu_c: Option<f64>,
    gpu_c: Option<f64>,
    fans: Vec<FanInfo>,
}

impl Sensors {
    fn of(m: &macmon::Metrics) -> Self {
        let fan = |f: &macmon::FanMetric| FanInfo {
            name: f.name.clone(),
            rpm: f.rpm,
            max_rpm: f.max_rpm,
        };
        Self {
            cpu_c: m.temp.cpu_temp_avg.map(f64::from),
            gpu_c: m.temp.gpu_temp_avg.map(f64::from),
            fans: m.fans.iter().map(fan).collect(),
        }
    }
}

/// `max_mhz` is indexed like `m.cpu_tiers`.
fn convert(
    m: &macmon::Metrics,
    max_mhz: &[Option<u32>],
    cpu_source: CpuPowerSource,
    sensors: Sensors,
) -> RawPowerSample {
    let positive = |w: f32| (w > 0.0).then_some(f64::from(w));
    RawPowerSample {
        tiers: m
            .cpu_tiers
            .iter()
            .enumerate()
            .map(|(i, t)| RawPowerTier {
                label: t.label.clone(),
                max_freq_mhz: max_mhz.get(i).copied().flatten(),
                cores: t
                    .cores
                    .iter()
                    .map(|c| RawPowerCore {
                        die_id: c.die_id as u32,
                        core_id: c.core_id as u32,
                        freq_mhz: c.freq_mhz,
                        active_ratio: f64::from(c.active_ratio),
                    })
                    .collect(),
            })
            .collect(),
        cpu_w: f64::from(m.cpu_power),
        cpu_source,
        gpu_w: f64::from(m.gpu_power),
        ane_w: f64::from(m.ane_power),
        ram_w: f64::from(m.ram_power),
        chip_w: f64::from(m.chip_power),
        system_w: positive(m.sys_power),
        gpu_freq_mhz: m.gpu_freq_mhz,
        gpu_active_ratio: f64::from(m.gpu_active_ratio),
        cpu_temp_c: sensors.cpu_c,
        gpu_temp_c: sensors.gpu_c,
        fans: sensors.fans,
    }
}
