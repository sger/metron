//! A made-up history on disk, in the background recorder's own format: a week
//! of minutes and one hour of samples, both up to 15 Jan 2026, 10:00 UTC. It
//! is that of the pictures.
//!
//! The computer sleeps from 02:00 to 06:00, builds at 09:35 every day, and
//! wasn't recorded from 09:12 to 09:18 today. Last night it woke up for a
//! minute at 03:30, and the night before it was off. syncd spikes at 09:28:30 and an
//! alert fires at 09:38. On the days before there are a long build that got
//! hot, a stuck syncd, a video that kept the GPU busy, and too little memory.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use serde_json::{Value, json};

use super::NOW_MS;
use crate::history::Source;

const NOW: i64 = NOW_MS / 1000;
const DAY: i64 = 86_400;
/// When syncd spikes, in seconds.
const SPIKE: i64 = NOW - 31 * 60 - 30;
const ALERT: i64 = NOW - 22 * 60;

const RECORDING: &str = "metron-2026-01-15-093000";

/// The end of the history, Unix ms.
fn now() -> u64 {
    NOW_MS as u64
}

/// For the Timeline. Its clock stands still at the end.
pub fn source() -> Source {
    Source {
        folder: folder().to_owned(),
        now: Rc::new(now),
        choose: |chosen| chosen(recording()),
    }
}

/// A CSV recording of the build, from 9:30 to 9:40.
pub fn recording() -> PathBuf {
    folder().join(format!("{RECORDING}.csv"))
}

/// Where it is. Written the first time that somebody asks.
fn folder() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| write(&files()).expect("the temporary folder can be written"))
}

/// The same content is written once, however many tests and apps want it.
fn write(files: &BTreeMap<String, String>) -> std::io::Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    files.hash(&mut hasher);
    let temporary = std::env::temp_dir();
    let folder = temporary.join(format!("metron-demo-{:x}", hasher.finish()));
    if folder.exists() {
        return Ok(folder);
    }
    let draft = temporary.join(format!("metron-demo-{}", std::process::id()));
    std::fs::create_dir_all(&draft)?;
    for (name, text) in files {
        std::fs::write(draft.join(name), text)?;
    }
    if std::fs::rename(&draft, &folder).is_err() {
        // Somebody else was faster.
        std::fs::remove_dir_all(&draft)?;
    }
    Ok(folder)
}

fn files() -> BTreeMap<String, String> {
    let header = json!({
        "schema": 1, "metron": "0.4.0", "chip": "Apple M5 Pro", "cores": 15,
        "tiers": ["Super", "Performance"],
    });
    let mut files = BTreeMap::new();
    let mut add = |name: String, line: Value| {
        let file = files.entry(name).or_insert_with(|| format!("{header}\n"));
        *file += &format!("{line}\n");
    };
    let minutes = (NOW - 7 * DAY..NOW).step_by(60);
    for t in minutes.filter(|t| is_recorded(&(t + 30))) {
        add(format!("minutes-{}.ndjson", day(t)), minute(t));
    }
    for t in (NOW - 3600 + 2..NOW).step_by(2).filter(is_recorded) {
        add(format!("samples-{}T09.ndjson", day(NOW)), sample(t));
    }
    let [system, processes] = csv();
    files.insert(format!("{RECORDING}.csv"), system);
    files.insert(format!("{RECORDING}-procs.csv"), processes);
    files
}

/// Ten minutes, one record each second.
fn csv() -> [String; 2] {
    let mut system = "t_ms,elapsed_s,interval_ms,cpu_pct,cpu_user_pct,cpu_sys_pct,\
                      super_load_pct,super_mhz,performance_load_pct,performance_mhz,cpu_w,gpu_w,\
                      ane_w,ram_w,chip_w,system_w,mem_pressure_pct\n"
        .to_owned();
    let mut listed = "t_ms,elapsed_s,pid,ppid,name,user,cpu_pct\n".to_owned();
    for second in 0..=600 {
        let t = NOW - 30 * 60 + second;
        let all = processes(t);
        let l = load(t, &all);
        let (chip, whole) = (round(l.watts + 0.7), round(l.watts + 6.));
        system += &format!(
            "{t}000,{second},1000,{0},{0},0,{1},3900,{2},2100,{3},0.4,0,0.3,{chip},{whole},{4}\n",
            l.cpu, l.top, l.rest, l.watts, l.pressure
        );
        for p in all {
            listed += &format!("{t}000,{second},{},1,{},alex,{}\n", p.pid, p.name, p.cpu);
        }
    }
    [system, listed]
}

/// "2026-01-15"; the history lies within one month.
fn day(t: i64) -> String {
    format!("2026-01-{:02}", 15 + t.div_euclid(DAY) - NOW / DAY)
}

struct Process {
    pid: i32,
    name: &'static str,
    cpu: f64,
    /// Of its time, on the fastest cores.
    share: f64,
    megabytes: i64,
    qos: &'static str,
    gpu: f64,
    /// Bytes per second.
    received: i64,
    sent: i64,
    read: i64,
    written: i64,
}

struct Load {
    cpu: f64,
    top: f64,
    rest: f64,
    watts: f64,
    pressure: f64,
    celsius: f64,
    gpu_celsius: f64,
    rpm: f64,
    /// MiB.
    memory: f64,
    swap: f64,
    /// Charge, and watts into the battery.
    battery: (f64, f64),
}

fn round(v: f64) -> f64 {
    (v * 10.).round() / 10.
}

fn is_recorded(t: &i64) -> bool {
    let hour = t % DAY / 3600;
    let away = NOW - t;
    let is_night = (2..6).contains(&hour) && !is_awake_at_night(*t);
    !is_night && !(42 * 60..48 * 60).contains(&away)
}

/// A minute last night.
fn is_awake_at_night(t: i64) -> bool {
    t / DAY == NOW / DAY && t % DAY / 60 == 210
}

/// Why nothing was recorded right before `t`, as the recorder notes it. Not
/// for the nights a week ago: that recorder was older.
fn away(t: i64, seconds: i64) -> Vec<Value> {
    let (today, minute) = (t - t % DAY, t % DAY / 60);
    let days = (NOW - t) / DAY;
    let is_first = t % 60 < seconds;
    let (why, from) = match minute {
        360 if days == 0 => ("asleep", 211),
        210 if days == 0 => ("asleep", 120),
        360 if days == 1 => ("off", 120),
        360 if days < 5 => ("asleep", 120),
        558 if days == 0 => ("stopped", 552),
        _ => return vec![],
    };
    if !is_first {
        return vec![];
    }
    let (from, to) = (today + from * 60, today + minute * 60);
    vec![json!({"why": why, "from": from * 1000, "to": to * 1000})]
}

fn is_building(t: i64) -> bool {
    (575..583).contains(&(t % DAY / 60))
}

/// Something that lasted: how many days ago, and between which minutes of the
/// day.
type Long = (i64, std::ops::Range<i64>);
const LONG_BUILD: Long = (1, 850..892);
const HOT: Long = (1, 858..892);
const STUCK: Long = (2, 500..650);
const VIDEO: Long = (3, 1230..1266);
const TIGHT: Long = (4, 960..985);

fn is_in((days, minutes): &Long, t: i64) -> bool {
    NOW / DAY - t / DAY == *days && minutes.contains(&(t % DAY / 60))
}

fn is_spiking(t: i64) -> bool {
    (0..6).contains(&(t - SPIKE))
}

fn processes(t: i64) -> Vec<Process> {
    let at = t as f64;
    let wave = 1. + 0.35 * (at / 97.).sin() + 0.2 * (at / 13.).sin();
    let is_day = (7..20).contains(&(t % DAY / 3600));
    let day = if is_day { 1. } else { 0.3 };
    let spikes = is_spiking(t);
    let is_syncing = (0..120).contains(&(t - SPIKE));
    let process = |pid, name, cpu, share, megabytes, qos| Process {
        pid,
        name,
        cpu: round(cpu),
        share,
        megabytes,
        qos,
        gpu: 0.,
        received: 0,
        sent: 0,
        read: 0,
        written: 0,
    };
    let helper = "Quill Helper (Renderer)";
    let syncd = if spikes {
        (164., 0.7)
    } else if is_in(&STUCK, t) {
        (98.6, 0.)
    } else {
        (1.2, 0.)
    };
    let video = if is_in(&VIDEO, t) { 78. } else { 0. };
    // It grows by the minute.
    let grown = if is_in(&TIGHT, t) {
        2400 + (t % DAY / 60 - TIGHT.1.start) * 230
    } else {
        0
    };
    let mut all = vec![
        Process {
            gpu: round(11. * wave * day + video),
            ..process(
                2140,
                helper,
                34. * wave * day,
                0.9,
                612 + grown,
                "user_interactive",
            )
        },
        Process {
            gpu: round(2. * day),
            received: 24_000,
            sent: 3000,
            written: (60_000. * wave * day) as i64,
            ..process(2101, "Quill", 12. * wave * day, 0.8, 215, "user_initiated")
        },
        Process {
            received: 40_000 + (9000. * wave) as i64,
            sent: 600,
            ..process(1830, "Tuner", 6.5 * day, 0.6, 148, "default")
        },
        Process {
            received: 12_000,
            sent: if is_syncing {
                2_400_000 + (500_000. * wave) as i64
            } else {
                900
            },
            read: if is_syncing { 3_100_000 } else { 9000 },
            ..process(940, "syncd", syncd.0, syncd.1, 22, "background")
        },
    ];
    if is_building(t) {
        all.extend((0..6).map(|i| {
            let cpu = 88. + 9. * ((t + i) as f64 / 5.).sin();
            Process {
                read: (900_000. * wave) as i64,
                written: (2_300_000. * wave) as i64,
                ..process(
                    3311 + i as i32,
                    "compiler",
                    cpu,
                    0.55,
                    340 + 21 * i,
                    "utility",
                )
            }
        }));
    }
    if is_in(&LONG_BUILD, t) {
        all.extend((0..14).map(|i| {
            let cpu = 86. + 9. * ((t + i) as f64 / 5.).sin();
            Process {
                read: 700_000,
                written: (1_400_000. * wave) as i64,
                ..process(3411 + i as i32, "compiler", cpu, 0.3, 280, "utility")
            }
        }));
    }
    all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    all
}

fn load(t: i64, all: &[Process]) -> Load {
    let top = all.iter().map(|p| p.cpu * p.share).sum::<f64>() / 5.;
    let rest = all.iter().map(|p| p.cpu * (1. - p.share)).sum::<f64>() / 10.;
    let cpu = (top * 5. + rest * 10.) / 15.;
    Load {
        cpu: round(cpu),
        top: round(top),
        rest: round(rest),
        watts: round(1.1 + cpu * 0.6),
        pressure: if is_in(&TIGHT, t) {
            87.
        } else if is_building(t) || is_in(&LONG_BUILD, t) {
            58.
        } else {
            34.
        },
        celsius: if is_in(&HOT, t) {
            93.
        } else {
            round(44. + cpu * 0.4)
        },
        gpu_celsius: round(41. + all.iter().map(|p| p.gpu).sum::<f64>() * 0.3),
        rpm: if is_in(&HOT, t) {
            4300.
        } else {
            (1200. + cpu * 12.).round()
        },
        memory: 17_800. + all.iter().map(|p| p.megabytes).sum::<i64>() as f64,
        swap: if is_in(&TIGHT, t) { 3400. } else { 512. },
        battery: battery(t, 1.1 + cpu * 0.6 + 6.),
    }
}

/// Used up in the morning and in the afternoon, and charged in between.
fn battery(t: i64, watts: f64) -> (f64, f64) {
    let hour = (t % DAY) as f64 / 3600.;
    let between = |(from, a): (f64, f64), (to, b): (f64, f64)| {
        round(a + (b - a) * ((hour - from) / (to - from)).clamp(0., 1.))
    };
    match hour {
        h if h < 7.5 => (100., 0.),
        h if h < 9.4 => (between((7.5, 100.), (9.4, 46.)), -round(watts)),
        h if h < 11. => (between((9.4, 46.), (11., 100.)), 38.),
        h if h < 14. => (100., 0.),
        h if h < 18. => (between((14., 100.), (18., 21.)), -round(watts)),
        h if h < 20.5 => (between((18., 21.), (20.5, 100.)), 34.),
        _ => (100., 0.),
    }
}

fn events(from: i64, to: i64) -> Vec<Value> {
    let all = [
        (SPIKE, "spike", Some(940), "syncd", "164% CPU, was 1%"),
        (ALERT, "alert", None, "compiler", "≥ 400% CPU for 30 s"),
    ];
    let found = all.into_iter().filter(|e| (from..=to).contains(&e.0));
    let event = |(t, kind, pid, name, detail): (i64, _, Option<i32>, _, _)| {
        let mut event = json!({"t": t * 1000, "kind": kind, "name": name, "detail": detail});
        if let Some(pid) = pid {
            event["pid"] = pid.into();
        }
        event
    };
    found.map(event).collect()
}

fn with_notes(mut record: Value, events: Vec<Value>, away: Vec<Value>) -> Value {
    if !events.is_empty() {
        record["events"] = events.into();
    }
    if !away.is_empty() {
        record["away"] = away.into();
    }
    record
}

fn sample(t: i64) -> Value {
    let all = processes(t);
    let l = load(t, &all);
    // GPU and network are read every ten seconds.
    let is_read = t % 10 == 0;
    let listed = all.iter().filter(|p| p.cpu >= 0.5).map(|p| {
        let mut row = json!({
            "pid": p.pid, "start": 1_768_400_000_000_i64, "name": p.name, "cpu": p.cpu,
            "top": round(p.cpu * p.share), "mem": p.megabytes, "qos": p.qos,
        });
        if is_read {
            row["gpu"] = p.gpu.into();
            row["net"] = json!({"in": p.received, "out": p.sent});
        }
        row
    });
    let received: i64 = all.iter().map(|p| p.received).sum();
    let sent: i64 = all.iter().map(|p| p.sent).sum();
    let read: i64 = all.iter().map(|p| p.read).sum();
    let written: i64 = all.iter().map(|p| p.written).sum();
    let mut record = json!({
        "t": t * 1000, "dt": 2000, "cpu": l.cpu, "user": l.cpu,
        "tiers": [
            {"load": l.top, "mhz": 3900, "cap": round(l.top * 0.85)},
            {"load": l.rest, "mhz": 2100, "cap": round(l.rest * 0.48)},
        ],
        "clusters": [],
        "w": {
            "cpu": l.watts, "gpu": 0.4, "ane": 0, "ram": 0.3,
            "chip": round(l.watts + 0.7), "sys": round(l.watts + 6.),
        },
        "gpu": round(all.iter().fold(3., |sum, p| sum + p.gpu)),
        "net": {"in": received, "out": sent},
        "disk": {"r": read, "w": written},
        "cpu_c": l.celsius, "gpu_c": l.gpu_celsius, "rpm": [l.rpm as i64],
        "mem": {"used": l.memory as i64, "swap": l.swap as i64, "press": l.pressure as i64},
        "bat": {"pct": l.battery.0, "w": l.battery.1},
        "thermal": "nominal",
        "procs": listed.collect::<Vec<_>>(),
    });
    if is_read {
        (record["gdt"], record["ndt"]) = (10_000.into(), 10_000.into());
    }
    // A sample covers the two seconds before it.
    with_notes(record, events(t - 1, t), away(t - 2, 2))
}

/// The average and the most.
fn mean(values: impl Iterator<Item = f64> + Clone) -> Value {
    let count = values.clone().count() as f64;
    let most = values.clone().fold(f64::MIN, f64::max);
    json!({"avg": round(values.sum::<f64>() / count), "max": most})
}

/// The minute that starts at `t`. A name's processes count together.
fn minute(t: i64) -> Value {
    #[derive(Default)]
    struct Total {
        seconds: f64,
        peak: f64,
        gpu: f64,
        received: i64,
        sent: i64,
        read: i64,
        written: i64,
        megabytes: i64,
    }
    let times = (t..t + 60).step_by(2).map(|t| {
        let all = processes(t);
        (load(t, &all), all)
    });
    let times: Vec<(Load, Vec<Process>)> = times.collect();
    let of = |value: fn(&Load) -> f64| mean(times.iter().map(move |(l, _)| value(l)));
    let sum = |value: fn(&Process) -> f64| {
        mean(
            times
                .iter()
                .map(move |(_, all)| all.iter().map(value).sum()),
        )
    };
    let mut names: BTreeMap<&str, Total> = BTreeMap::new();
    for (_, all) in &times {
        let mut now: BTreeMap<&str, f64> = BTreeMap::new();
        for p in all {
            *now.entry(p.name).or_default() += p.cpu;
            let total = names.entry(p.name).or_default();
            total.gpu += p.gpu / 50.;
            total.received += p.received * 2;
            total.sent += p.sent * 2;
            total.read += p.read * 2;
            total.written += p.written * 2;
            total.megabytes += p.megabytes;
        }
        for (name, cpu) in now {
            let total = names.entry(name).or_default();
            total.seconds += round(cpu) / 50.;
            total.peak = total.peak.max(round(cpu));
        }
    }
    let spikes = (t..t + 60).step_by(2).any(is_spiking);
    let listed = names.iter().map(|(name, total)| {
        let mut row = json!({
            "name": name, "s": round(total.seconds), "peak": total.peak,
            "gpu_s": round(total.gpu), "in": total.received, "out": total.sent,
            "rd": total.read / 1024, "wr": total.written / 1024,
            "mem": mean([(total.megabytes / times.len() as i64) as f64].into_iter()),
        });
        if spikes && *name == "syncd" {
            (row["spikes"], row["last_spike"]) = (1.into(), (SPIKE * 1000).into());
        }
        row
    });
    let record = json!({
        "t": t * 1000, "dt": 60_000, "cpu": of(|l| l.cpu),
        "tiers": [{"load": of(|l| l.top)}, {"load": of(|l| l.rest)}],
        "cpu_w": of(|l| l.watts), "chip_w": of(|l| l.watts + 0.7), "press": of(|l| l.pressure),
        "cpu_c": of(|l| l.celsius), "gpu_c": of(|l| l.gpu_celsius), "rpm": [of(|l| l.rpm)],
        "mem": of(|l| l.memory), "swap": of(|l| l.swap),
        "disk_r": sum(|p| p.read as f64), "disk_w": sum(|p| p.written as f64),
        "bat": of(|l| l.battery.0), "bat_w": of(|l| l.battery.1),
        "gpu": sum(|p| p.gpu), "net_in": sum(|p| p.received as f64),
        "net_out": sum(|p| p.sent as f64), "thermal": "nominal",
        "procs": listed.collect::<Vec<_>>(),
    });
    with_notes(record, events(t, t + 59), away(t, 60))
}
