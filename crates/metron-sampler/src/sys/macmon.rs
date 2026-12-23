//! Cluster frequency, residency and power from IOReport/SMC via `macmon`.
//!
//! `macmon::Sampler` holds raw CoreFoundation/IOKit pointers and is not
//! `Send`, so it lives on its own thread and answers one request per tick
//! over a channel. That keeps Metron's `Sampler` `Send` (the app needs it) and
//! isolates the private API: if it fails or panics, readings become
//! `Unavailable` and everything else keeps working.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use super::sysctl;
use crate::power::PowerSource;
use crate::raw::{
    CpuPowerSource, FanInfo, PowerReading, RawPowerCore, RawPowerSample, RawPowerTier,
};

/// How long a tick waits for the worker. A read normally takes ~30 ms.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

pub(crate) struct MacmonWorker {
    request: Sender<()>,
    response: Receiver<PowerReading>,
}

impl MacmonWorker {
    /// Start the worker. Its interval starts now: the first `read` covers the
    /// time since `start` returned.
    pub(crate) fn start() -> Result<Self, String> {
        let (request, requests) = mpsc::channel::<()>();
        let (respond, response) = mpsc::channel::<PowerReading>();
        let (ready, init) = mpsc::channel::<Result<(), String>>();

        thread::Builder::new()
            .name("metron-macmon".into())
            .spawn(move || {
                let cpu_source = cpu_power_source();
                let mut sampler = match macmon::Sampler::new() {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready.send(Err(format!("macmon init failed: {e}")));
                        return;
                    }
                };
                let max_mhz: Vec<Option<u32>> = sampler
                    .get_soc_info()
                    .cpu_tiers
                    .iter()
                    .map(|t| t.freqs.iter().copied().max().filter(|&f| f > 0))
                    .collect();
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while requests.recv().is_ok() {
                    let reading = match sampler.get_metrics_now() {
                        Ok(m) => PowerReading::Available(convert(&m, &max_mhz, cpu_source)),
                        Err(e) => PowerReading::Unavailable(format!("macmon read failed: {e}")),
                    };
                    if respond.send(reading).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| format!("could not start macmon thread: {e}"))?;

        match init.recv_timeout(READ_TIMEOUT * 5) {
            Ok(Ok(())) => Ok(Self { request, response }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("macmon worker did not start".into()),
        }
    }
}

impl PowerSource for MacmonWorker {
    fn read(&mut self) -> PowerReading {
        if self.request.send(()).is_err() {
            return PowerReading::Unavailable("macmon worker stopped".into());
        }
        match self.response.recv_timeout(READ_TIMEOUT) {
            Ok(reading) => reading,
            Err(RecvTimeoutError::Timeout) => {
                // Drop the late answer on the next read rather than misattribute it.
                while self.response.try_recv().is_ok() {}
                PowerReading::Unavailable("macmon read timed out".into())
            }
            Err(RecvTimeoutError::Disconnected) => {
                PowerReading::Unavailable("macmon worker stopped".into())
            }
        }
    }
}

/// Whether macmon's CPU watts come from an energy counter on this Mac.
///
/// Up to macOS 26 they do. macOS 27 froze the public counters; macmon reads
/// hidden ones (AppleCLPC) on chips it has a mapping for and estimates on the
/// rest. It doesn't say which, so ask once for a counters-only reading: it
/// fails where macmon would fall back.
fn cpu_power_source() -> CpuPowerSource {
    let major = sysctl::string("kern.osproductversion")
        .ok()
        .and_then(|v| v.split('.').next()?.parse::<u32>().ok());
    match major {
        None => CpuPowerSource::Unknown,
        Some(..27) => CpuPowerSource::Measured,
        Some(_) => match macmon::Sampler::with_clpc().and_then(|mut s| s.get_metrics(20)) {
            Ok(_) => CpuPowerSource::Measured,
            Err(_) => CpuPowerSource::Estimated,
        },
    }
}

/// `max_mhz` is indexed like `m.cpu_tiers`.
fn convert(
    m: &macmon::Metrics,
    max_mhz: &[Option<u32>],
    cpu_source: CpuPowerSource,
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
        cpu_temp_c: m.temp.cpu_temp_avg.map(f64::from),
        gpu_temp_c: m.temp.gpu_temp_avg.map(f64::from),
        ram_total: m.memory.ram_total,
        ram_used: m.memory.ram_usage,
        swap_total: m.memory.swap_total,
        swap_used: m.memory.swap_usage,
        mem_pressure_pct: m.memory.pressure_percent,
        fans: m
            .fans
            .iter()
            .map(|f| FanInfo {
                name: f.name.clone(),
                rpm: f.rpm,
                max_rpm: f.max_rpm,
            })
            .collect(),
    }
}
