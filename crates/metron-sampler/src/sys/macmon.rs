//! Cluster frequency, residency and power from IOReport/SMC via `macmon`.
//!
//! `macmon::Sampler` holds raw CoreFoundation/IOKit pointers and is not
//! `Send`, so it lives on its own thread and answers one request per tick
//! over a channel. That keeps Metron's `Sampler` `Send` (UniFFI needs it) and
//! isolates the private API: if it fails or panics, readings become
//! `Unavailable` and everything else keeps working.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use crate::power::PowerSource;
use crate::raw::{PowerReading, RawPowerCore, RawPowerSample, RawPowerTier};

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
                let mut sampler = match macmon::Sampler::new() {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready.send(Err(format!("macmon init failed: {e}")));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while requests.recv().is_ok() {
                    let reading = match sampler.get_metrics_now() {
                        Ok(m) => PowerReading::Available(convert(&m)),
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

fn convert(m: &macmon::Metrics) -> RawPowerSample {
    let positive = |w: f32| (w > 0.0).then_some(f64::from(w));
    RawPowerSample {
        tiers: m
            .cpu_tiers
            .iter()
            .map(|t| RawPowerTier {
                label: t.label.clone(),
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
    }
}
