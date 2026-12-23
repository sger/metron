//! One record of the history in words: the computer's figures, and the
//! processes that were busy then. A sample, or a whole minute where the
//! samples are already deleted.

use metron_model::Event;
use metron_model::event::duration;
use metron_model::history::{Mean, Minute, Moment, Sample, TOP_PROCESSES, TierLoad, Totals};
use metron_sampler::QosClass;

use crate::format::{self, bytes, percent, watts, whole_percent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MomentFigure {
    pub name: String,
    pub value: String,
    /// Which tier it is about.
    pub tier: Option<usize>,
}

/// A process at that moment; in a minute, all of one name together.
#[derive(Debug, Clone, PartialEq)]
pub struct MomentProcess {
    pub pid: Option<i32>,
    pub name: String,
    pub cpu_pct: f64,
    /// The part of it on the fastest tier.
    pub top_tier_cpu_pct: Option<f64>,
    pub memory_mib: Option<u64>,
    pub qos: Option<QosClass>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MomentColumn {
    Name,
    Pid,
    Cpu,
    TopTier,
    Memory,
    Qos,
}

impl MomentColumn {
    /// From left to right.
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Pid,
        Self::Cpu,
        Self::TopTier,
        Self::Memory,
        Self::Qos,
    ];

    /// Between two tiers it is clear which one the fastest is.
    pub fn title(self, tiers: &[String]) -> String {
        match (self, tiers) {
            (Self::Name, _) => "Process".to_owned(),
            (Self::Pid, _) => "PID".to_owned(),
            (Self::Cpu, _) => "CPU %".to_owned(),
            (Self::TopTier, [fastest, _]) => format!("On {fastest}"),
            (Self::TopTier, _) => "Fastest tier".to_owned(),
            (Self::Memory, _) => "Memory".to_owned(),
            (Self::Qos, _) => "QoS".to_owned(),
        }
    }

    pub fn is_numeric(self) -> bool {
        !matches!(self, Self::Name | Self::Qos)
    }

    /// Empty for what the record doesn't say.
    pub fn cell(self, p: &MomentProcess) -> String {
        let text = match self {
            Self::Name => Some(p.name.clone()),
            Self::Pid => p.pid.map(|pid| pid.to_string()),
            Self::Cpu => Some(percent(p.cpu_pct)),
            Self::TopTier => p.top_tier_cpu_pct.map(percent),
            Self::Memory => p.memory_mib.map(|mib| bytes(mib << 20)),
            Self::Qos => p.qos.map(|q| format::qos(q).to_owned()),
        };
        text.unwrap_or_default()
    }
}

/// What a sample and a minute have in common.
struct Figures {
    cpu_pct: f64,
    tiers: Vec<TierLoad>,
    chip_w: Option<f64>,
    cpu_w: Option<f64>,
    is_estimate: bool,
    system_w: Option<f64>,
    gpu_pct: Option<f64>,
    cpu_c: Option<f64>,
    gpu_c: Option<f64>,
    fan_rpm: Option<u32>,
    used_mib: Option<u64>,
    swap_mib: Option<u64>,
    pressure_pct: Option<f64>,
    /// Bytes per second, received and sent, read and written.
    network: Option<(f64, f64)>,
    disk: Option<(f64, f64)>,
    /// The charge, and the watts into it.
    battery: Option<(f64, Option<f64>)>,
    thermal: Option<&'static str>,
}

impl From<&Sample> for Figures {
    fn from(s: &Sample) -> Self {
        Self {
            cpu_pct: s.cpu_pct,
            tiers: s.tiers.clone(),
            chip_w: s.watts.map(|w| w.chip),
            cpu_w: s.watts.and_then(|w| w.cpu),
            is_estimate: s.watts.is_some_and(|w| w.cpu_estimated),
            system_w: s.watts.and_then(|w| w.system),
            gpu_pct: s.gpu_pct,
            cpu_c: s.cpu_c,
            gpu_c: s.gpu_c,
            fan_rpm: s.fans_rpm.iter().max().copied(),
            used_mib: s.memory.map(|m| m.used_mib),
            swap_mib: s.memory.map(|m| m.swap_mib),
            network: s.traffic.map(|t| (t.received as f64, t.sent as f64)),
            disk: s.disk.map(|d| (d.read as f64, d.written as f64)),
            battery: s.battery.map(|b| (b.charge_pct, b.power_w)),
            pressure_pct: s.memory.and_then(|m| m.pressure_pct).map(f64::from),
            thermal: s.thermal.map(|t| t.name()),
        }
    }
}

impl From<&Minute> for Figures {
    fn from(m: &Minute) -> Self {
        let avg = |mean: Option<Mean>| mean.map(|m| m.avg);
        let tiers = m.tiers.iter().map(|t| TierLoad {
            load_pct: t.load_pct.avg,
            freq_mhz: None,
            capacity_pct: avg(t.capacity_pct),
        });
        Self {
            cpu_pct: m.cpu_pct.avg,
            tiers: tiers.collect(),
            chip_w: avg(m.chip_w),
            cpu_w: avg(m.cpu_w),
            system_w: avg(m.system_w),
            gpu_pct: avg(m.gpu_pct),
            is_estimate: false,
            cpu_c: avg(m.cpu_c),
            gpu_c: avg(m.gpu_c),
            fan_rpm: {
                let fans = m.fans_rpm.iter().map(|fan| fan.avg.round() as u32);
                fans.max()
            },
            used_mib: avg(m.memory_used_mib).map(|mib| mib as u64),
            swap_mib: avg(m.swap_mib).map(|mib| mib as u64),
            pressure_pct: avg(m.pressure_pct),
            network: avg(m.net_in).zip(avg(m.net_out)),
            disk: avg(m.disk_r).zip(avg(m.disk_w)),
            battery: avg(m.battery_pct).map(|charge| (charge, avg(m.battery_w))),
            thermal: m.thermal.map(|t| t.name()),
        }
    }
}

/// "46%, charging with 38 W".
fn battery_text((charge, watts_in): (f64, Option<f64>)) -> String {
    let charge = whole_percent(charge);
    match watts_in {
        Some(w) if w >= 0.05 => format!("{charge}, charging with {}", watts(w)),
        Some(w) if w <= -0.05 => format!("{charge}, giving {}", watts(-w)),
        _ => charge,
    }
}

/// "31% · 3.9 GHz · 26% of capacity".
fn tier_text(tier: &TierLoad) -> String {
    let parts = [
        Some(whole_percent(tier.load_pct)),
        tier.freq_mhz.map(format::ghz),
        tier.capacity_pct
            .map(|c| format!("{} of capacity", whole_percent(c))),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Every figure the record has, from the top down.
pub fn figures(moment: &Moment, tiers: &[String]) -> Vec<MomentFigure> {
    let f = match moment {
        Moment::Sample(s) => Figures::from(s),
        Moment::Minute(m) => Figures::from(m),
    };
    let mut all = Vec::new();
    let mut add = |name: &str, value: Option<String>, tier| {
        all.extend(value.map(|value| MomentFigure {
            name: name.to_owned(),
            value,
            tier,
        }));
    };
    add("CPU", Some(whole_percent(f.cpu_pct)), None);
    for (i, tier) in f.tiers.iter().enumerate() {
        let name = tiers.get(i).cloned();
        let name = name.unwrap_or_else(|| format!("Tier {}", i + 1));
        add(&name, Some(tier_text(tier)), Some(i));
    }
    add("Chip power", f.chip_w.map(watts), None);
    let note = if f.is_estimate { " (estimated)" } else { "" };
    add("CPU power", f.cpu_w.map(|w| watts(w) + note), None);
    add("System power", f.system_w.map(watts), None);
    add("GPU", f.gpu_pct.map(whole_percent), None);
    add("CPU temperature", f.cpu_c.map(format::degrees), None);
    add("GPU temperature", f.gpu_c.map(format::degrees), None);
    add("Fan", f.fan_rpm.map(|rpm| format!("{rpm} rpm")), None);
    let used = f.used_mib.map(|mib| format::gigabytes(mib << 20));
    add("Memory used", used, None);
    let swap = f.swap_mib.filter(|mib| *mib > 0);
    let swap = swap.map(|mib| format::gigabytes(mib << 20));
    add("Swap", swap, None);
    add("Memory pressure", f.pressure_pct.map(whole_percent), None);
    let both = |(a, b): (f64, f64), [first, second]: [&str; 2]| {
        let (a, b) = (format::rate(a), format::rate(b));
        format!("{a} {first}, {b} {second}")
    };
    let network = f.network.map(|n| both(n, ["in", "out"]));
    add("Network", network, None);
    let disk = f.disk.map(|d| both(d, ["read", "written"]));
    add("Disk", disk, None);
    add("Battery", f.battery.map(battery_text), None);
    add("Thermal state", f.thermal.map(str::to_owned), None);
    all
}

/// The busiest first. Those without a CPU figure were only listed for their
/// GPU or network use.
pub fn processes(moment: &Moment) -> Vec<MomentProcess> {
    match moment {
        Moment::Sample(s) => {
            let listed = s.processes.iter().filter_map(|p| {
                Some(MomentProcess {
                    pid: Some(p.pid),
                    name: p.name.clone(),
                    cpu_pct: p.cpu_pct?,
                    top_tier_cpu_pct: p.top_tier_cpu_pct,
                    memory_mib: p.memory_mib,
                    qos: p.qos,
                })
            });
            // A CSV recording can have many more.
            listed.take(TOP_PROCESSES).collect()
        }
        Moment::Minute(m) => {
            let seconds = m.covered_ms.max(1) as f64 / 1000.;
            let busy = m.processes.iter().filter(|p| p.cpu_seconds > 0.);
            let mut all: Vec<MomentProcess> = busy
                .map(|p| MomentProcess {
                    pid: None,
                    name: p.name.clone(),
                    cpu_pct: p.cpu_seconds / seconds * 100.,
                    top_tier_cpu_pct: None,
                    memory_mib: p.memory_mib.map(|m| m.avg.round() as u64),
                    qos: None,
                })
                .collect();
            all.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
            all.truncate(TOP_PROCESSES);
            all
        }
    }
}

/// What happened then.
pub fn events(moment: &Moment) -> Vec<Event> {
    let (events, time) = match moment {
        Moment::Sample(s) => (&s.events, s.time_ms),
        Moment::Minute(m) => (&m.events, m.time_ms),
    };
    events.iter().map(|e| e.event(time)).collect()
}

/// "58 m 12 s recorded · busiest processes only". `None` where nothing was.
pub fn covered(totals: &Totals, is_recording: bool) -> Option<String> {
    if totals.covered_ms == 0 {
        return None;
    }
    let recorded = format!("{} recorded", duration(totals.covered_ms));
    Some(match (totals.partial, is_recording) {
        (false, _) => recorded,
        (true, false) => format!("{recorded} · partly from the busiest processes only"),
        (true, true) => format!("{recorded} · busiest processes only"),
    })
}
