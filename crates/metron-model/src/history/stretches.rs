//! Long stretches of high CPU, GPU, heat or memory, and the programs behind
//! them, found in the minutes.

use std::collections::HashMap;

use metron_sampler::ThermalState;
use serde::{Deserialize, Serialize};

use super::record::{MeanBuilder, round2};
use super::{DAY_MS, MINUTE_MS, Mean, Minute};

/// Written into the files of hours. Raise it with any change to the rules
/// below or to what an hour holds, and the recorder makes them again.
pub(super) const RULES: u32 = 1;

/// The whole Mac, %.
const CPU_PCT: f64 = 60.0;
/// One program, % of one core.
const PROGRAM_PCT: f64 = 90.0;
const GPU_PCT: f64 = 70.0;
const HOT_C: f64 = 90.0;
const PRESSURE_PCT: f64 = 80.0;
/// A pause up to this long doesn't end a stretch.
const PAUSE_MS: u64 = 2 * MINUTE_MS;
/// No Mac with Apple silicon has fewer. Records from before 0.4.0 and
/// recordings don't say how many cores there were.
const LEAST_CORES: f64 = 6.0;
/// So many programs are kept for each.
const PROGRAMS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchKind {
    /// Much of the whole Mac's CPU.
    Cpu,
    /// One program kept a core busy.
    Program,
    Gpu,
    /// macOS reported heat, or the CPU was hot.
    Heat,
    /// Little memory was left.
    Memory,
}

impl StretchKind {
    /// How long it must last to be worth telling. macOS reports heat only
    /// when it matters.
    fn least_ms(self, is_reported: bool) -> u64 {
        MINUTE_MS
            * match self {
                Self::Heat if is_reported => 1,
                Self::Cpu | Self::Gpu | Self::Heat | Self::Memory => 5,
                Self::Program => 30,
            }
    }
}

/// A program's part in a stretch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Behind {
    pub name: String,
    /// Seconds of CPU or GPU time, for heat both together. For memory its
    /// average in MiB.
    #[serde(rename = "v")]
    pub amount: f64,
    /// For memory: how many MiB more it held at the end than at the start.
    #[serde(rename = "grew", default, skip_serializing_if = "Option::is_none")]
    pub grown_mib: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stretch {
    pub kind: StretchKind,
    /// Whole minutes, Unix ms.
    #[serde(rename = "from")]
    pub from_ms: u64,
    #[serde(rename = "to")]
    pub to_ms: u64,
    /// How long it was over the limit; the rest is short pauses. The figures
    /// below don't count those.
    #[serde(rename = "dt")]
    pub covered_ms: u64,
    /// %, or °C for heat. A program's is % of one core.
    #[serde(rename = "v", default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Mean>,
    /// macOS itself reported the heat.
    #[serde(rename = "macos", default, skip_serializing_if = "std::ops::Not::not")]
    pub is_reported: bool,
    /// Seconds of CPU or GPU time that everything together used.
    #[serde(rename = "all", default, skip_serializing_if = "Option::is_none")]
    pub total_s: Option<f64>,
    /// The part of it that macOS attributes to programs.
    #[serde(rename = "known", default)]
    pub known_s: f64,
    /// The biggest first.
    #[serde(rename = "procs", default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<Behind>,
}

impl Stretch {
    /// The program behind it. `None` when the ones Metron can read explain
    /// less than half of it, so that no small one gets the blame.
    pub fn cause(&self) -> Option<&Behind> {
        let at_least = || {
            let load = self.value.filter(|_| self.kind == StretchKind::Cpu)?.avg / 100.0;
            Some(load * LEAST_CORES * self.covered_ms as f64 / 1000.0)
        };
        let total = self.total_s.or_else(at_least);
        let is_unknown = total.is_some_and(|total| self.known_s * 2.0 < total);
        self.programs.first().filter(|_| !is_unknown)
    }

    fn is_long(&self) -> bool {
        self.to_ms - self.from_ms >= self.kind.least_ms(self.is_reported)
    }

    /// Whether the day before or after may have the rest of it.
    fn is_at_edge(&self) -> bool {
        self.from_ms % DAY_MS <= PAUSE_MS
            || self.to_ms.next_multiple_of(DAY_MS) - self.to_ms <= PAUSE_MS
    }

    fn append(&mut self, next: Self) {
        let (a, b) = (self.covered_ms as f64, next.covered_ms as f64);
        let mut value = MeanBuilder::default();
        value.add_mean(self.value, a);
        value.add_mean(next.value, b);
        self.value = value.finish();
        self.to_ms = self.to_ms.max(next.to_ms);
        self.covered_ms += next.covered_ms;
        self.is_reported |= next.is_reported;
        self.total_s = self.total_s.zip(next.total_s).map(|(a, b)| a + b);
        self.known_s += next.known_s;
        let is_average = self.kind == StretchKind::Memory;
        if is_average {
            for p in &mut self.programs {
                p.amount *= a / (a + b);
            }
        }
        for mut p in next.programs {
            if is_average {
                p.amount *= b / (a + b);
            }
            match self.programs.iter_mut().find(|q| q.name == p.name) {
                Some(q) => {
                    q.amount += p.amount;
                    q.grown_mib = q.grown_mib.zip(p.grown_mib).map(|(a, b)| a + b);
                }
                None => self.programs.push(p),
            }
        }
        sort(&mut self.programs);
    }
}

fn sort(programs: &mut Vec<Behind>) {
    programs.sort_by(|a, b| b.amount.total_cmp(&a.amount).then(a.name.cmp(&b.name)));
    programs.truncate(PROGRAMS);
}

/// One name's part so far.
#[derive(Default)]
struct Part {
    amount: f64,
    first: f64,
    last: f64,
}

/// A stretch that may go on.
struct Open {
    from_ms: u64,
    to_ms: u64,
    covered_ms: u64,
    value: MeanBuilder,
    is_reported: bool,
    total_s: Option<f64>,
    known_s: f64,
    parts: HashMap<String, Part>,
}

/// What one minute adds.
struct Over {
    value: Option<Mean>,
    is_reported: bool,
    total_s: Option<f64>,
}

impl Open {
    fn new(m: &Minute) -> Self {
        Self {
            from_ms: m.time_ms,
            to_ms: m.time_ms,
            covered_ms: 0,
            value: MeanBuilder::default(),
            is_reported: false,
            total_s: Some(0.0),
            known_s: 0.0,
            parts: HashMap::new(),
        }
    }

    fn add(&mut self, m: &Minute, over: &Over) {
        self.to_ms = m.time_ms + MINUTE_MS;
        self.covered_ms += m.covered_ms;
        self.value.add_mean(over.value, m.covered_ms.max(1) as f64);
        self.is_reported |= over.is_reported;
        self.total_s = self.total_s.zip(over.total_s).map(|(a, b)| a + b);
    }

    fn add_part(&mut self, name: &str, amount: f64) {
        self.known_s += amount;
        if !self.parts.contains_key(name) {
            let part = Part {
                first: amount,
                ..Part::default()
            };
            self.parts.insert(name.to_owned(), part);
        }
        let part = self.parts.get_mut(name).expect("inserted above");
        part.amount += amount;
        part.last = amount;
    }

    /// `minutes` is how many it had: memory is an average of them.
    fn close(self, kind: StretchKind) -> Stretch {
        let minutes = (self.covered_ms as f64 / MINUTE_MS as f64).max(1.0);
        let is_memory = kind == StretchKind::Memory;
        let mut programs: Vec<_> = self
            .parts
            .into_iter()
            .map(|(name, part)| Behind {
                name,
                amount: round2(part.amount / if is_memory { minutes } else { 1.0 }),
                grown_mib: is_memory.then_some(part.last - part.first),
            })
            .collect();
        sort(&mut programs);
        Stretch {
            kind,
            from_ms: self.from_ms,
            to_ms: self.to_ms,
            covered_ms: self.covered_ms,
            value: self.value.finish(),
            is_reported: self.is_reported,
            total_s: self.total_s.filter(|_| !is_memory).map(round2),
            known_s: if is_memory { 0.0 } else { round2(self.known_s) },
            programs,
        }
    }
}

/// Goes through minutes in the order of time.
pub(super) struct Finder {
    cores: Option<u32>,
    whole: HashMap<StretchKind, Open>,
    programs: HashMap<String, Open>,
    found: Vec<Stretch>,
}

impl Finder {
    /// Without `cores` nobody can tell how much of the load is known.
    pub(super) fn new(cores: Option<u32>) -> Self {
        Self {
            cores,
            whole: HashMap::new(),
            programs: HashMap::new(),
            found: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, m: &Minute) {
        self.close_before(m.time_ms.saturating_sub(PAUSE_MS));
        let seconds = m.covered_ms as f64 / 1000.0;
        let least = |mean: Option<Mean>, limit: f64| mean.filter(|v| v.avg >= limit);

        if let Some(cpu) = least(Some(m.cpu_pct), CPU_PCT) {
            let total = self.cores.map(|n| cpu.avg / 100.0 * f64::from(n) * seconds);
            let open = self.over(StretchKind::Cpu, m, Some(cpu), false, total);
            for p in &m.processes {
                open.add_part(&p.name, p.cpu_seconds);
            }
        }
        if let Some(gpu) = least(m.gpu_pct, GPU_PCT) {
            let total = Some(gpu.avg / 100.0 * seconds);
            let open = self.over(StretchKind::Gpu, m, Some(gpu), false, total);
            for p in m.processes.iter().filter(|p| p.gpu_seconds > 0.0) {
                open.add_part(&p.name, p.gpu_seconds);
            }
        }
        let is_reported = m.thermal.is_some_and(|t| t > ThermalState::Nominal);
        if is_reported || least(m.cpu_c, HOT_C).is_some() {
            let open = self.over(StretchKind::Heat, m, m.cpu_c, is_reported, None);
            for p in &m.processes {
                open.add_part(&p.name, p.cpu_seconds + p.gpu_seconds);
            }
        }
        if let Some(pressure) = least(m.pressure_pct, PRESSURE_PCT) {
            let open = self.over(StretchKind::Memory, m, Some(pressure), false, None);
            for p in &m.processes {
                if let Some(memory) = p.memory_mib {
                    open.add_part(&p.name, memory.avg);
                }
            }
        }

        for p in &m.processes {
            let pct = p.cpu_seconds / seconds.max(0.001) * 100.0;
            if pct < PROGRAM_PCT {
                continue;
            }
            if !self.programs.contains_key(&p.name) {
                self.programs.insert(p.name.clone(), Open::new(m));
            }
            let open = self.programs.get_mut(&p.name).expect("inserted above");
            let value = Mean {
                avg: pct,
                max: p.peak_cpu_pct.max(pct),
            };
            let over = Over {
                value: Some(value),
                is_reported: false,
                total_s: None,
            };
            open.add(m, &over);
            open.add_part(&p.name, p.cpu_seconds);
        }
    }

    fn over(
        &mut self,
        kind: StretchKind,
        m: &Minute,
        value: Option<Mean>,
        is_reported: bool,
        total_s: Option<f64>,
    ) -> &mut Open {
        let open = self.whole.entry(kind).or_insert_with(|| Open::new(m));
        let over = Over {
            value,
            is_reported,
            total_s,
        };
        open.add(m, &over);
        open
    }

    /// Those that ended before `time_ms` won't go on.
    fn close_before(&mut self, time_ms: u64) {
        let whole = self.whole.extract_if(|_, open| open.to_ms < time_ms);
        let mut done: Vec<_> = whole.map(|(kind, open)| open.close(kind)).collect();
        let programs = self.programs.extract_if(|_, open| open.to_ms < time_ms);
        done.extend(programs.map(|(_, open)| open.close(StretchKind::Program)));
        // A short one at the edge of the day may go on in the next.
        done.retain(|s| s.is_long() || s.is_at_edge());
        self.found.extend(done);
    }

    /// By time. Some may be too short on their own; see [`join`].
    pub(super) fn finish(mut self) -> Vec<Stretch> {
        self.close_before(u64::MAX);
        self.found.sort_by(by_time);
        self.found
    }
}

fn by_time(a: &Stretch, b: &Stretch) -> std::cmp::Ordering {
    let name = |s: &Stretch| s.programs.first().map(|p| p.name.clone());
    (a.from_ms, a.kind)
        .cmp(&(b.from_ms, b.kind))
        .then_with(|| name(a).cmp(&name(b)))
}

/// Whether what came before the first of these days, whose start this is,
/// may belong to one of them.
pub(super) fn reaches_back(found: &[Stretch], day_ms: u64) -> bool {
    found.iter().any(|s| s.from_ms <= day_ms + PAUSE_MS)
}

/// Whether what comes after the last of them, which ends here, may.
pub(super) fn reaches_on(found: &[Stretch], end_ms: u64) -> bool {
    found.iter().any(|s| s.to_ms + PAUSE_MS >= end_ms)
}

/// Puts together what midnight cut in two, and leaves out what is too short
/// or already told by another. By time.
pub(super) fn join(found: Vec<Stretch>) -> Vec<Stretch> {
    let name = |s: &Stretch| match s.kind {
        StretchKind::Program => s.programs.first().map(|p| p.name.clone()),
        _ => None,
    };
    let mut found = found;
    found.sort_by_cached_key(|s| (s.kind, name(s), s.from_ms));
    let mut joined: Vec<Stretch> = Vec::new();
    for s in found {
        match joined.last_mut() {
            Some(last)
                if last.kind == s.kind
                    && name(last) == name(&s)
                    && s.from_ms <= last.to_ms + PAUSE_MS =>
            {
                last.append(s);
            }
            _ => joined.push(s),
        }
    }
    joined.retain(Stretch::is_long);
    let busy: Vec<_> = joined
        .iter()
        .filter(|s| s.kind == StretchKind::Cpu)
        .filter_map(|s| Some((s.from_ms, s.to_ms, s.cause()?.name.clone())))
        .collect();
    joined.retain(|s| {
        s.kind != StretchKind::Program
            || !busy.iter().any(|(from, to, cause)| {
                *from <= s.from_ms + PAUSE_MS
                    && s.to_ms <= *to + PAUSE_MS
                    && name(s).as_ref() == Some(cause)
            })
    });
    joined.sort_by(by_time);
    joined
}
