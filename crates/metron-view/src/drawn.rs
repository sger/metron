//! The processes the Timeline draws as lines, and the figures it draws.

use metron_model::history::{Figure, LinePoint};

use crate::format;

const KB: f64 = 1024.0;
const GB: f64 = 1_073_741_824.0;

/// More lines than this can't be told apart.
pub const MOST: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnName {
    pub name: String,
    /// Which of the [`MOST`] colours it has.
    pub slot: usize,
    /// Drawn for a spike or an alert, until the next one.
    is_passing: bool,
}

/// The process names drawn as lines. A name keeps its colour for as long as
/// it is drawn, whatever comes and goes around it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrawnNames {
    entries: Vec<DrawnName>,
}

impl DrawnNames {
    /// In the order they were added.
    pub fn entries(&self) -> &[DrawnName] {
        &self.entries
    }

    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn slot(&self, name: &str) -> Option<usize> {
        self.entries.iter().find(|e| e.name == name).map(|e| e.slot)
    }

    /// The user clicked a name: draw it, or stop drawing it.
    pub fn toggle(&mut self, name: &str) {
        if self.slot(name).is_none() {
            self.draw(&[name]);
        } else {
            self.remove(name);
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.entries.retain(|e| e.name != name);
    }

    /// Draws `names` too. The oldest ones make room.
    pub fn draw<S: AsRef<str>>(&mut self, names: &[S]) {
        self.add(names, false);
    }

    /// Draws the names behind a spike or an alert instead of the last one's.
    /// What the user chose stays.
    pub fn pass<S: AsRef<str>>(&mut self, names: &[S]) {
        self.entries
            .retain(|e| !e.is_passing || has(names, &e.name));
        self.add(names, true);
    }

    fn add<S: AsRef<str>>(&mut self, names: &[S], is_passing: bool) {
        for name in names.iter().take(MOST).map(AsRef::as_ref) {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.name == name) {
                entry.is_passing &= is_passing;
                continue;
            }
            if self.entries.len() == MOST {
                let oldest = self.entries.iter().position(|e| !has(names, &e.name));
                self.entries.remove(oldest.unwrap_or(0));
            }
            let slot = (0..MOST)
                .find(|slot| self.entries.iter().all(|e| e.slot != *slot))
                .unwrap_or(0);
            self.entries.push(DrawnName {
                name: name.to_owned(),
                slot,
                is_passing,
            });
        }
    }
}

fn has<S: AsRef<str>>(names: &[S], name: &str) -> bool {
    names.iter().any(|n| n.as_ref() == name)
}

/// The battery comes last: not every computer has one.
pub const FIGURES: [Figure; 7] = [
    Figure::Cpu,
    Figure::Gpu,
    Figure::Memory,
    Figure::Network,
    Figure::Disk,
    Figure::Heat,
    Figure::Battery,
];

pub fn figure_title(figure: Figure) -> &'static str {
    match figure {
        Figure::Cpu => "CPU",
        Figure::Gpu => "GPU",
        Figure::Memory => "Memory",
        Figure::Network => "Network",
        Figure::Disk => "Disk",
        Figure::Heat => "Heat",
        Figure::Battery => "Battery",
    }
}

/// The same inside a sentence: "no memory figures".
pub fn figure_word(figure: Figure) -> &'static str {
    match figure {
        Figure::Cpu => "CPU",
        Figure::Gpu => "GPU",
        Figure::Memory => "memory",
        Figure::Network => "network",
        Figure::Disk => "disk",
        Figure::Heat => "temperature",
        Figure::Battery => "battery",
    }
}

/// "240%", "1.4 MB/s".
pub fn figure_text(figure: Figure, value: f64) -> String {
    match figure {
        Figure::Cpu | Figure::Gpu if value < 9.95 => format!("{value:.1}%"),
        Figure::Cpu | Figure::Gpu | Figure::Battery => format::whole_percent(value),
        Figure::Network | Figure::Disk => format::rate(value),
        Figure::Memory => format::bytes(value.max(0.0) as u64),
        Figure::Heat => format::degrees(value),
    }
}

/// The top of a graph: a round figure at or above `peak` that doesn't jump
/// about, and isn't so low that next to nothing fills the graph.
pub fn figure_top(figure: Figure, peak: f64) -> f64 {
    match figure {
        Figure::Cpu => round_up(peak, 10.0),
        Figure::Gpu | Figure::Battery => 100.0,
        // Chips stay below it, but nobody promised that.
        Figure::Heat => round_up(peak, 100.0),
        Figure::Memory => round_up(peak / GB, 1.0) * GB,
        Figure::Network | Figure::Disk => {
            // 100 KB, …, 1 MB, 2 MB, …: round in the units it is shown in.
            let mut unit = KB;
            while peak > 500.0 * unit && unit < GB {
                unit *= 1024.0;
            }
            let least = if unit == KB { 100.0 } else { 1.0 };
            round_up(peak / unit, least) * unit
        }
    }
}

/// At the graph's edge, where "/s" has no room.
pub fn figure_label(figure: Figure, value: f64) -> String {
    let text = match figure {
        // The axis has round figures: "20 GB", not "20.0 GB".
        Figure::Memory => return figure_text(figure, value).replace(".0 ", " "),
        Figure::Cpu | Figure::Gpu => format::whole_percent(value),
        _ => figure_text(figure, value),
    };
    text.trim_end_matches("/s").to_owned()
}

/// What the lines mean, beside their names.
pub fn figure_note(figure: Figure) -> &'static str {
    match figure {
        Figure::Cpu => "100% is one core",
        Figure::Gpu => "Share of the GPU's time",
        Figure::Memory => "Known by the minute",
        Figure::Network => "Per second, received and sent together",
        Figure::Disk => "Per second, read and written together",
        Figure::Heat | Figure::Battery => "",
    }
}

/// A line's figure at `time_ms`: that of its closest point, if there is one
/// within `reach_ms`. Further away it has a gap there.
pub fn value_at(points: &[LinePoint], time_ms: u64, reach_ms: u64) -> Option<f64> {
    let next = points.partition_point(|p| p.time_ms < time_ms);
    let around = points[next.saturating_sub(1)..].iter().take(2);
    let away = |p: &&LinePoint| p.time_ms.abs_diff(time_ms);
    let near = around.min_by_key(away).filter(|p| away(p) <= reach_ms)?;
    Some(near.value.avg)
}

/// 1, 2, 5, 10, 20, 50, … times `least`, but not below `value`.
pub fn round_up(value: f64, least: f64) -> f64 {
    let mut top = least;
    let mut factors = [2.0, 2.5, 2.0].into_iter().cycle();
    while top < value {
        top *= factors.next().unwrap_or(2.0);
    }
    top
}
