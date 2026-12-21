//! Process events, found by comparing consecutive snapshots.

use std::collections::{HashMap, HashSet};

use metron_sampler::Snapshot;
use serde::{Deserialize, Serialize};

use crate::{Key, key};

/// A spike is CPU % at or above this…
pub const SPIKE_PCT: f64 = 80.0;
/// …while the 60 s average is below this. The process can spike again once
/// its CPU % falls back below it.
pub const QUIET_PCT: f64 = 20.0;
/// More starts (or exits) than this in one tick become one summary line.
pub const FLOOD_LIMIT: usize = 20;
/// Exits of processes that ran at least this long are always listed one by
/// one, so a build's churn doesn't hide them.
pub const LONG_LIVED_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Started,
    Exited,
    Spike,
    Alert,
    /// The system's thermal state changed.
    Thermal,
    /// Another app came to the front.
    Frontmost,
    /// A recording started, stopped or failed.
    Recording,
    /// The user quit a process from the app, after a confirmation.
    Quit,
    /// The user paused or resumed a process from the app, or turned its
    /// Background Mode on or off.
    Action,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Wall clock, Unix ms: the time of the snapshot that showed it.
    pub time_ms: u64,
    pub kind: EventKind,
    /// The process, when the event is about exactly one.
    pub pid: Option<i32>,
    pub name: String,
    pub detail: String,
}

/// What a process's exit line needs, once its row is gone.
#[derive(Debug)]
struct Known {
    name: String,
    user: Option<String>,
}

/// Finds starts, exits and CPU spikes between consecutive snapshots.
#[derive(Debug, Default)]
pub struct EventDetector {
    previous: Option<HashMap<Key, Known>>,
    /// Processes that spiked and haven't calmed down yet.
    fired: HashSet<Key>,
}

/// A start or exit, before it becomes one line or part of a summary.
struct Change<'a> {
    key: Key,
    name: &'a str,
    detail: String,
}

impl EventDetector {
    /// The events since the previous snapshot. The first snapshot only sets
    /// the baseline.
    pub fn ingest(&mut self, s: &Snapshot) -> Vec<Event> {
        let mut events = Vec::new();
        let time = s.taken_at_ms;

        let baseline = self.previous.is_none();
        let mut gone = self.previous.take().unwrap_or_default();
        let mut current = HashMap::with_capacity(s.processes.len());
        let mut started = Vec::new();
        for row in &s.processes {
            let key = key(row);
            // Known rows move over; whatever is left in `gone` has exited.
            let known = match gone.remove(&key) {
                Some(mut known) => {
                    // `exec` changes the name, `setuid` the user.
                    if known.name != row.name {
                        known.name.clone_from(&row.name);
                    }
                    if known.user != row.user {
                        known.user.clone_from(&row.user);
                    }
                    known
                }
                None => {
                    started.push(row);
                    Known {
                        name: row.name.clone(),
                        user: row.user.clone(),
                    }
                }
            };
            current.insert(key, known);
        }

        if !baseline {
            let mut exited: Vec<_> = gone.iter().collect();
            exited.sort_unstable_by_key(|&(key, _)| *key);
            let exited = exited
                .into_iter()
                .map(|(&key, known)| Change {
                    key,
                    name: &known.name,
                    detail: join([
                        key.1
                            .map(|start| format!("ran {}", duration(time.saturating_sub(start)))),
                        known.user.clone(),
                    ]),
                })
                .collect();
            lifecycle(EventKind::Exited, exited, time, &mut events);

            if !started.is_empty() {
                let names: HashMap<i32, &str> = s
                    .processes
                    .iter()
                    .map(|p| (p.pid, p.name.as_str()))
                    .collect();
                let started = started
                    .into_iter()
                    .map(|row| Change {
                        key: key(row),
                        name: &row.name,
                        detail: join([
                            row.ppid
                                .filter(|&parent| parent != row.pid)
                                .and_then(|parent| {
                                    Some(format!("parent {} ({parent})", names.get(&parent)?))
                                }),
                            row.user.clone(),
                        ]),
                    })
                    .collect();
                lifecycle(EventKind::Started, started, time, &mut events);
            }
        }

        self.fired.retain(|key| current.contains_key(key));
        for row in &s.processes {
            let Some(cpu) = row.cpu_pct else { continue }; // restricted
            let average = row.cpu_avg_pct.unwrap_or(cpu);
            if cpu < QUIET_PCT {
                self.fired.remove(&key(row));
            } else if cpu >= SPIKE_PCT && average < QUIET_PCT && self.fired.insert(key(row)) {
                events.push(Event {
                    time_ms: time,
                    kind: EventKind::Spike,
                    pid: Some(row.pid),
                    name: row.name.clone(),
                    detail: format!("{cpu:.0}% CPU, 60 s average {average:.1}%"),
                });
            }
        }

        self.previous = Some(current);
        events
    }
}

/// One line per process, or one summary line when there are too many.
fn lifecycle(kind: EventKind, all: Vec<Change>, time: u64, events: &mut Vec<Event>) {
    let mut listed = all;
    if listed.len() > FLOOD_LIMIT {
        // Long-running processes that exited stay listed.
        let long_lived = |c: &Change| {
            kind == EventKind::Exited
                && c.key
                    .1
                    .is_some_and(|start| time.saturating_sub(start) >= LONG_LIVED_MS)
        };
        let churn = listed.iter().filter(|c| !long_lived(c)).count();
        let kept = listed.len() - churn;
        if churn > 0 {
            let names = top_names(listed.iter().filter(|c| !long_lived(c)).map(|c| c.name));
            let verb = if kind == EventKind::Started {
                "started"
            } else {
                "exited"
            };
            let more = if kept == 0 { "" } else { " more" };
            events.push(Event {
                time_ms: time,
                kind,
                pid: None,
                name: format!("{churn}{more} processes {verb}"),
                detail: names,
            });
            listed.retain(long_lived);
        }
    }
    events.extend(listed.into_iter().map(|c| Event {
        time_ms: time,
        kind,
        pid: Some(c.key.0),
        name: c.name.to_owned(),
        detail: c.detail,
    }));
}

fn join(parts: [Option<String>; 2]) -> String {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    parts.join(" · ")
}

/// "clang ×120, ld ×8, swift-frontend ×3, …": the five most common names.
fn top_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let mut top: Vec<(&str, usize)> = counts.into_iter().collect();
    top.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut parts: Vec<String> = top
        .iter()
        .take(5)
        .map(|&(name, n)| {
            if n > 1 {
                format!("{name} ×{n}")
            } else {
                name.to_owned()
            }
        })
        .collect();
    if top.len() > 5 {
        parts.push("…".to_owned());
    }
    parts.join(", ")
}

/// "45 s", "3 m 12 s", "2 h 5 m", "3 d 4 h".
pub fn duration(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} m {} s", s / 60, s % 60),
        3600..86_400 => format!("{} h {} m", s / 3600, s % 3600 / 60),
        _ => format!("{} d {} h", s / 86_400, s % 86_400 / 3600),
    }
}
