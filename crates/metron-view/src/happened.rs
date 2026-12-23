//! "What happened" in the Timeline: long stretches of high CPU, GPU, heat or
//! memory in words, with the program behind each.

use metron_model::history::{Figure, Stretch, StretchKind};

use crate::Clock;
use crate::format::{bytes, degrees, whole_percent};

/// What the list has, for whoever wonders why something isn't in it.
pub const RULES: &str = "At least 5 minutes of high CPU (60%), high GPU (70%), heat (90 °C, or \
                         macOS reports it) or low memory (80% pressure), and programs that kept \
                         a core busy for 30 minutes.";
pub const NOTHING: &str = "Nothing stood out in this time";

const UNREADABLE: &str = "Mostly processes Metron can't read";
const UNKNOWN: &str = "Not recorded";
/// A program that grew less than this didn't grow, MiB.
const LEAST_GROWTH: f64 = 100.0;
const HOT_C: f64 = 90.0;

/// One stretch, as the list writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happened {
    /// "Yesterday 14:10 – 14:52".
    pub when: String,
    /// "42 min".
    pub length: String,
    /// "High CPU".
    pub what: &'static str,
    /// "84% on average".
    pub how_much: String,
    /// "compiler, 1180%", or why nobody can be named.
    pub program: String,
}

impl Happened {
    pub fn new(s: &Stretch, clock: &Clock, now_ms: u64) -> Self {
        Self {
            when: clock.range(s.from_ms, s.to_ms, now_ms),
            length: length(s.to_ms.saturating_sub(s.from_ms)),
            what: title(s.kind),
            how_much: how_much(s),
            program: program(s),
        }
    }

    /// All of it, for screen readers.
    pub fn sentence(&self) -> String {
        let Self {
            when,
            length,
            what,
            how_much,
            program,
        } = self;
        format!("{what}, {when}, {length}, {how_much}, {program}")
    }
}

/// The figure that shows it best as a line.
pub fn figure(kind: StretchKind) -> Figure {
    match kind {
        StretchKind::Gpu => Figure::Gpu,
        StretchKind::Memory => Figure::Memory,
        StretchKind::Heat => Figure::Heat,
        StretchKind::Cpu | StretchKind::Program => Figure::Cpu,
    }
}

/// "3 long stretches, newest first".
pub fn count(all: usize) -> String {
    match all {
        1 => "1 long stretch".to_owned(),
        _ => format!("{all} long stretches, newest first"),
    }
}

fn title(kind: StretchKind) -> &'static str {
    match kind {
        StretchKind::Cpu => "High CPU",
        StretchKind::Program => "Busy program",
        StretchKind::Gpu => "High GPU",
        StretchKind::Heat => "Heat",
        StretchKind::Memory => "Low memory",
    }
}

/// Whole minutes: "42 min", "2 h", "2 h 30 min". Less than one in seconds.
pub(crate) fn length(ms: u64) -> String {
    if ms < 60_000 {
        return format!("{} s", ms / 1000);
    }
    let minutes = ms / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn how_much(s: &Stretch) -> String {
    match (s.kind, s.value) {
        // macOS can report heat long before the CPU is that hot.
        (StretchKind::Heat, Some(v)) if v.max >= HOT_C => format!("Up to {}", degrees(v.max)),
        (StretchKind::Heat, _) => "Reported by macOS".to_owned(),
        (_, None) => String::new(),
        (StretchKind::Cpu | StretchKind::Gpu, Some(v)) => {
            format!("{} on average", whole_percent(v.avg))
        }
        (StretchKind::Program, Some(v)) => format!("{} of a core", whole_percent(v.avg)),
        (StretchKind::Memory, Some(v)) => format!("{} pressure", whole_percent(v.avg)),
    }
}

fn program(s: &Stretch) -> String {
    let Some(cause) = s.cause() else {
        let is_silent = s.programs.is_empty() && s.total_s.is_none();
        return if is_silent { UNKNOWN } else { UNREADABLE }.to_owned();
    };
    let name = &cause.name;
    let mib = |mib: f64| bytes((mib.max(0.0) * 1_048_576.0) as u64);
    match s.kind {
        // What the figure says is the program's own already, and heat has
        // CPU and GPU time together.
        StretchKind::Program | StretchKind::Heat => name.clone(),
        StretchKind::Cpu | StretchKind::Gpu => {
            let seconds = (s.covered_ms as f64 / 1000.0).max(1.0);
            format!("{name}, {}", whole_percent(cause.amount / seconds * 100.0))
        }
        StretchKind::Memory => {
            let memory = format!("{name}, {}", mib(cause.amount));
            match cause.grown_mib {
                Some(grown) if grown >= LEAST_GROWTH => format!("{memory}, grew by {}", mib(grown)),
                _ => memory,
            }
        }
    }
}
