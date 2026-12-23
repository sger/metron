//! What Metron can read on this computer, and why the rest isn't there.

use metron_sampler::{
    CpuPowerSource, Snapshot, SourceStatus, Topology, TopologySource, UsageReading,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceState {
    Works,
    /// Something of it is missing, or assumed.
    Partly,
    Fails,
    /// This Mac doesn't have it.
    Absent,
    Waiting,
}

impl SourceState {
    pub fn text(self) -> &'static str {
        match self {
            Self::Works => "Works",
            Self::Partly => "Partly",
            Self::Fails => "Not available",
            Self::Absent => "Not on this Mac",
            Self::Waiting => "Reading…",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    pub name: &'static str,
    pub state: SourceState,
    pub detail: String,
}

impl SourceLine {
    fn new(name: &'static str, state: SourceState, detail: impl Into<String>) -> Self {
        Self {
            name,
            state,
            detail: detail.into(),
        }
    }
}

/// One line per source. For the window in the Help menu, and to paste into a
/// bug report: it holds no process, drive or user names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceReport {
    pub lines: Vec<SourceLine>,
}

/// The computer and the program, for a bug report.
#[derive(Debug, Clone, Copy)]
pub struct Machine<'a> {
    /// Of Metron.
    pub version: &'a str,
    pub model: &'a str,
    pub chip: &'a str,
    /// "macOS 27.3".
    pub system: &'a str,
}

/// Why there is no power, frequency or temperature, if there is none.
pub fn power_unavailable_reason(s: &Snapshot) -> Option<&str> {
    match &s.power_status {
        SourceStatus::Unavailable { reason } => Some(reason),
        _ => None,
    }
}

/// The fastest tier's name, where the system tells which processes ran on
/// it: only with two tiers.
pub fn split_tier_name(topology: &Topology) -> Option<&str> {
    match topology.tiers.as_slice() {
        [fastest, _] => Some(&fastest.name),
        _ => None,
    }
}

impl SourceReport {
    pub fn new(s: &Snapshot, topology: &Topology) -> Self {
        Self {
            lines: vec![
                processes(s),
                fast_tier(s),
                tiers(topology),
                frequency(s),
                power(s),
                temperatures(s),
                fans(s),
                memory(s),
                needs_ioreport("GPU load", s, || works_if(s.gpu.is_some())),
                per_process(
                    "GPU per process",
                    s.process_gpu.as_ref(),
                    "Undocumented by Apple.",
                ),
                SourceLine::new("Network", works_if(s.network.is_some()).0, ""),
                per_process(
                    "Network per process",
                    s.process_network.as_ref(),
                    "Your own processes only. Undocumented by Apple.",
                ),
                drives(s),
                battery(s),
            ],
        }
    }

    /// Plain text for a bug report.
    pub fn text(&self, machine: Machine) -> String {
        let Machine {
            version,
            model,
            chip,
            system,
        } = machine;
        let mut text = format!("Metron {version} on {model}, {chip}, {system}\n\n");
        for line in &self.lines {
            text += &format!("{}: {}", line.name, line.state.text());
            if !line.detail.is_empty() {
                text += &format!(". {}", line.detail);
            }
            text.push('\n');
        }
        text
    }
}

type State = (SourceState, String);

fn state(state: SourceState, detail: &str) -> State {
    (state, detail.to_owned())
}

fn works_if(works: bool) -> State {
    let works = if works {
        SourceState::Works
    } else {
        SourceState::Fails
    };
    state(works, "")
}

fn processes(s: &Snapshot) -> SourceLine {
    let detail = if s.restricted_count == 0 {
        ""
    } else {
        "Some belong to root or other users. macOS shows only their name, owner and parent \
         without root."
    };
    SourceLine::new("Processes", works_if(!s.processes.is_empty()).0, detail)
}

fn fast_tier(s: &Snapshot) -> SourceLine {
    let name = "Time on the fastest cores";
    if s.tiers.len() != 2 {
        let why = "macOS counts this for chips with two core tiers.";
        return SourceLine::new(name, SourceState::Absent, why);
    }
    if s.processes.iter().any(|p| p.top_tier_cpu_pct.is_some()) {
        SourceLine::new(name, SourceState::Works, "Your own processes only.")
    } else {
        SourceLine::new(name, SourceState::Fails, "")
    }
}

fn tiers(t: &Topology) -> SourceLine {
    let tiers: Vec<String> = t
        .tiers
        .iter()
        .map(|tier| {
            let clusters = match tier.cluster_ids.len() {
                n if n > 1 => format!(" in {n} clusters"),
                _ => String::new(),
            };
            format!("{}: {} cores{clusters}", tier.name, tier.core_count)
        })
        .collect();
    let tiers = tiers.join(", ");
    if t.source != TopologySource::Assumed {
        return SourceLine::new("Core tiers", SourceState::Works, tiers + ".");
    }
    let why = t
        .note
        .as_deref()
        .unwrap_or("macOS didn’t say which core belongs to which cluster.");
    SourceLine::new(
        "Core tiers",
        SourceState::Partly,
        format!("{tiers}. Which core is in which is assumed: {why}"),
    )
}

/// IOReport answers for everything that goes through here, or for nothing.
fn needs_ioreport(name: &'static str, s: &Snapshot, line: impl FnOnce() -> State) -> SourceLine {
    let (state, detail) = match &s.power_status {
        SourceStatus::Unavailable { reason } => state(SourceState::Fails, reason),
        // It was off while only the menu-bar item was there.
        SourceStatus::NotRead => state(SourceState::Waiting, ""),
        SourceStatus::Available => line(),
    };
    SourceLine::new(name, state, detail)
}

fn frequency(s: &Snapshot) -> SourceLine {
    needs_ioreport("Core frequency", s, || {
        // An idle tier has none.
        if s.tiers.iter().any(|t| t.freq_mhz.is_some()) {
            state(SourceState::Works, "")
        } else {
            state(SourceState::Fails, "No core reports one.")
        }
    })
}

fn power(s: &Snapshot) -> SourceLine {
    needs_ioreport("Power", s, || {
        let Some(power) = &s.power else {
            return state(SourceState::Fails, "");
        };
        if power.cpu_w.is_none() {
            let why = "The CPU counter reads zero while cores are busy.";
            return state(SourceState::Partly, why);
        }
        let source = if power.cpu_source == CpuPowerSource::Measured {
            "CPU power is measured."
        } else {
            "CPU power is macOS’s estimate."
        };
        if power.system_w.is_none() {
            let detail = format!("{source} No figure for the whole Mac.");
            (SourceState::Partly, detail)
        } else {
            state(SourceState::Works, source)
        }
    })
}

fn temperatures(s: &Snapshot) -> SourceLine {
    needs_ioreport("Temperatures", s, || {
        let temps = s.temps.as_ref();
        let cpu = temps.is_some_and(|t| t.cpu_c.is_some());
        let gpu = temps.is_some_and(|t| t.gpu_c.is_some());
        match (cpu, gpu) {
            (true, true) => state(SourceState::Works, ""),
            (true, false) => state(SourceState::Partly, "CPU only."),
            (false, true) => state(SourceState::Partly, "GPU only."),
            (false, false) => state(SourceState::Fails, ""),
        }
    })
}

fn fans(s: &Snapshot) -> SourceLine {
    needs_ioreport("Fans", s, || match s.fans.len() {
        0 => state(SourceState::Absent, "macOS lists none."),
        1 => state(SourceState::Works, "1 fan."),
        n => (SourceState::Works, format!("{n} fans.")),
    })
}

fn memory(s: &Snapshot) -> SourceLine {
    let (state, detail) = match &s.memory {
        None => (SourceState::Fails, ""),
        Some(m) if m.pressure_pct.is_none() => (SourceState::Partly, "No memory pressure."),
        Some(_) => (SourceState::Works, ""),
    };
    SourceLine::new("Memory", state, detail)
}

fn per_process(name: &'static str, reading: Option<&UsageReading>, works: &str) -> SourceLine {
    match reading.map(|r| &r.status) {
        None | Some(SourceStatus::NotRead) => SourceLine::new(name, SourceState::Waiting, ""),
        Some(SourceStatus::Available) => SourceLine::new(name, SourceState::Works, works),
        Some(SourceStatus::Unavailable { reason }) => {
            SourceLine::new(name, SourceState::Fails, reason)
        }
    }
}

fn drives(s: &Snapshot) -> SourceLine {
    let name = "Drives";
    let Some(disk) = &s.disk else {
        return SourceLine::new(name, SourceState::Fails, "");
    };
    let all = disk.drives.len();
    let healthy = disk.drives.iter().filter(|d| d.health.is_some()).count();
    // The first answer about health takes a moment, and most external
    // drives never give one.
    if healthy == 0 {
        return SourceLine::new(name, SourceState::Partly, "Traffic, but no drive health.");
    }
    let detail = if healthy == all {
        "Traffic and health.".to_owned()
    } else {
        format!("Traffic, and health of {healthy} of {all} drives.")
    };
    SourceLine::new(name, SourceState::Works, detail)
}

fn battery(s: &Snapshot) -> SourceLine {
    let Some(b) = &s.battery else {
        return SourceLine::new("Battery", SourceState::Absent, "");
    };
    let missing: Vec<&str> = [
        (b.power_w.is_none(), "power"),
        (b.cycles.is_none(), "cycles"),
        (b.temp_c.is_none(), "temperature"),
        (b.max_capacity_pct.is_none(), "maximum capacity"),
    ]
    .into_iter()
    .filter_map(|(is_missing, name)| is_missing.then_some(name))
    .collect();
    let untested = "Not tested on a real battery yet: please report what looks wrong.";
    if missing.is_empty() {
        SourceLine::new("Battery", SourceState::Works, untested)
    } else {
        let detail = format!("Without {}. {untested}", missing.join(", "));
        SourceLine::new("Battery", SourceState::Partly, detail)
    }
}
