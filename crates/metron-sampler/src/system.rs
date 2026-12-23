//! Network, drives and battery: pure functions from raw counters to finished
//! figures.

use serde::{Deserialize, Serialize};

use crate::raw::{RawBattery, RawDrive, RawInterface, RawSystem};
use crate::snapshot::MemoryInfo;

/// Traffic of the whole Mac, bytes per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkInfo {
    /// Wi-Fi, Ethernet and tethering. Traffic within the Mac isn't in it.
    pub in_per_s: f64,
    pub out_per_s: f64,
    /// Through VPN tunnels. It also travels over one of the above, so it is
    /// already part of those figures.
    pub vpn_in_per_s: f64,
    pub vpn_out_per_s: f64,
}

/// All physical drives together, bytes per second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskInfo {
    pub read_per_s: f64,
    pub written_per_s: f64,
    pub drives: Vec<DriveInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriveInfo {
    pub name: String,
    pub internal: bool,
    /// `None` when the drive doesn't report it, as most external ones.
    pub health: Option<DriveHealth>,
}

/// What an NVMe drive says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriveHealth {
    /// The drive itself reports a problem.
    pub warning: bool,
    pub temp_c: Option<f64>,
    /// Share of its rated life used. It can go beyond 100.
    pub used_pct: u8,
    /// Spare capacity left.
    pub spare_pct: u8,
    /// Over the drive's whole life.
    pub written_bytes: u64,
    pub media_errors: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Charging,
    Discharging,
    /// Plugged in and neither charging nor in use, full or not.
    Idle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub charge_pct: f64,
    pub state: BatteryState,
    /// It can be plugged in and still discharge, when the charger is too
    /// weak.
    pub plugged_in: bool,
    /// Watts into the battery; negative while it is being used up.
    pub power_w: Option<f64>,
    /// Until full or empty. `None` while macOS is still working it out.
    pub minutes_left: Option<u32>,
    pub cycles: Option<u32>,
    pub temp_c: Option<f64>,
    /// Of its original capacity, as System Settings shows it.
    pub max_capacity_pct: Option<f64>,
}

fn per_s(now: u64, before: u64, interval_ns: u64) -> f64 {
    now.saturating_sub(before) as f64 * 1e9 / interval_ns.max(1) as f64
}

/// `None` when either reading is missing. An interface that has just
/// appeared adds nothing yet.
pub(crate) fn memory(cur: &RawSystem) -> Option<MemoryInfo> {
    cur.memory.as_ref().map(|m| MemoryInfo {
        ram_total: m.ram_total,
        ram_used: m.ram_used,
        swap_total: m.swap_total,
        swap_used: m.swap_used,
        // As Activity Monitor draws it.
        pressure_pct: m.free_level.and_then(|level| 100_u8.checked_sub(level)),
    })
}

pub(crate) fn network(prev: &RawSystem, cur: &RawSystem, interval_ns: u64) -> Option<NetworkInfo> {
    let (prev, cur) = (prev.interfaces.as_ref()?, cur.interfaces.as_ref()?);
    let mut info = NetworkInfo::default();
    for now in cur {
        let Some(before) = prev.iter().find(|i| i.name == now.name) else {
            continue;
        };
        let (received, sent) = match kind(now) {
            Kind::Outside => (&mut info.in_per_s, &mut info.out_per_s),
            Kind::Vpn => (&mut info.vpn_in_per_s, &mut info.vpn_out_per_s),
            Kind::Other => continue,
        };
        *received += per_s(now.received, before.received, interval_ns);
        *sent += per_s(now.sent, before.sent, interval_ns);
    }
    Some(info)
}

enum Kind {
    Outside,
    Vpn,
    /// Loopback, AirDrop's own link, and bridges, whose traffic also goes
    /// through one of their members.
    Other,
}

fn kind(interface: &RawInterface) -> Kind {
    match interface
        .name
        .trim_end_matches(|c: char| c.is_ascii_digit())
    {
        "en" | "pdp_ip" => Kind::Outside,
        "utun" | "ipsec" | "ppp" => Kind::Vpn,
        _ => Kind::Other,
    }
}

pub(crate) fn disk(prev: &RawSystem, cur: &RawSystem, interval_ns: u64) -> Option<DiskInfo> {
    let (prev, cur) = (prev.drives.as_ref()?, cur.drives.as_ref()?);
    let mut info = DiskInfo::default();
    for now in cur {
        if let Some(before) = prev.iter().find(|d| d.id == now.id) {
            info.read_per_s += per_s(now.read, before.read, interval_ns);
            info.written_per_s += per_s(now.written, before.written, interval_ns);
        }
        info.drives.push(DriveInfo {
            name: now.name.clone(),
            internal: now.internal,
            health: health(now),
        });
    }
    // The startup drive is an internal one.
    info.drives.sort_by_key(|d| !d.internal);
    Some(info)
}

/// The NVMe health log page (NVM Express 1.0c, 5.10.1.2), little-endian.
fn health(drive: &RawDrive) -> Option<DriveHealth> {
    let page = drive.smart.as_deref().filter(|p| p.len() >= 512)?;
    // 128-bit counters; the upper half is out of any real drive's reach.
    let count = |at: usize| {
        let bytes = page[at..at + 8].try_into().expect("8 bytes");
        u64::from_le_bytes(bytes)
    };
    let kelvin = u16::from_le_bytes([page[1], page[2]]);
    Some(DriveHealth {
        warning: page[0] != 0,
        temp_c: (kelvin > 0).then(|| f64::from(kelvin) - 273.0),
        used_pct: page[5],
        spare_pct: page[3],
        // A unit is a thousand blocks of 512 bytes.
        written_bytes: count(48).saturating_mul(512_000),
        media_errors: count(160),
    })
}

/// `None` on a Mac without a battery.
pub(crate) fn battery(raw: &RawSystem) -> Option<BatteryInfo> {
    let b: &RawBattery = raw.battery.as_ref().filter(|b| b.installed)?;
    let positive = |v: Option<i64>| v.and_then(|v| u32::try_from(v).ok()).filter(|&v| v > 0);
    let power_w = b
        .milliamps
        .zip(b.millivolts)
        .map(|(ma, mv)| ma as f64 * mv as f64 / 1e6);
    Some(BatteryInfo {
        charge_pct: (b.charge? as f64).clamp(0.0, 100.0),
        state: if b.charging {
            BatteryState::Charging
        } else if !b.plugged_in || b.milliamps.is_some_and(|ma| ma < 0) {
            BatteryState::Discharging
        } else {
            BatteryState::Idle
        },
        plugged_in: b.plugged_in,
        power_w,
        minutes_left: positive(b.minutes_left).filter(|&m| m < 0xFFFF && !b.fully_charged),
        cycles: b.cycles.and_then(|v| u32::try_from(v).ok()),
        temp_c: b.centi_celsius.filter(|&t| t > 0).map(|t| t as f64 / 100.0),
        max_capacity_pct: positive(b.max_capacity).map(f64::from),
    })
}
