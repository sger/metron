//! User-defined CPU alerts: "when processes named X use more than N % CPU
//! for S seconds".

use std::collections::{HashMap, HashSet};

use metron_sampler::Snapshot;
use serde::{Deserialize, Serialize};

use crate::event::{Event, EventKind};

/// Serialized with the names the app has saved its rules under since 0.1.0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertRule {
    /// Unique; the app uses a UUID.
    pub id: String,
    pub enabled: bool,
    /// A process name, matched without case; `*` matches any run of
    /// characters, so `cargo*` or `*Helper*` match several names.
    pub name_match: String,
    /// Percent of one core, summed over every matching process.
    pub threshold_pct: f64,
    /// How long the sum must stay at or above the threshold.
    pub hold_seconds: f64,
    /// Also post a system notification when the alert fires.
    pub notify: bool,
}

/// `*` in the pattern matches anything; case doesn't count.
pub(crate) fn name_matches(pattern: &str, name: &str) -> bool {
    glob(&lowercase(pattern), &lowercase(name))
}

impl AlertRule {
    /// Compares character by character, so "é" as one character doesn't
    /// match "e" plus an accent.
    pub fn matches(&self, name: &str) -> bool {
        name_matches(&self.name_match, name)
    }
}

fn lowercase(s: &str) -> Vec<char> {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// `*`-only glob, iterative with backtracking to the last star.
fn glob(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    // The last star, and where in the text to try again after it.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, t));
            p += 1;
        } else if pattern.get(p) == Some(&text[t]) {
            p += 1;
            t += 1;
        } else if let Some((s, resume)) = star {
            star = Some((s, resume + 1));
            p = s + 1;
            t = resume + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// One alert that fired this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertFiring {
    /// Its rule asks for a system notification.
    pub notify: bool,
    pub event: Event,
}

/// Tracks, per rule, how long its condition has held. A rule fires once when
/// the condition has held for `hold_seconds`, then re-arms only after the
/// condition clears.
#[derive(Debug, Default)]
pub struct AlertEvaluator {
    /// Rule id -> when its condition started holding, Unix ms.
    since: HashMap<String, u64>,
    fired: HashSet<String>,
}

impl AlertEvaluator {
    pub fn evaluate(&mut self, s: &Snapshot, rules: &[AlertRule]) -> Vec<AlertFiring> {
        // A rule that is off or gone forgets its state.
        let live: HashSet<&str> = rules
            .iter()
            .filter(|r| r.enabled)
            .map(|r| r.id.as_str())
            .collect();
        self.since.retain(|id, _| live.contains(id.as_str()));
        self.fired.retain(|id| live.contains(id.as_str()));
        if live.is_empty() {
            return Vec::new();
        }

        // Restricted rows have no CPU figure.
        let rows: Vec<(&str, Vec<char>, f64)> = s
            .processes
            .iter()
            .filter_map(|p| Some((p.name.as_str(), lowercase(&p.name), p.cpu_pct?)))
            .collect();
        let time = s.taken_at_ms;
        let mut firings = Vec::new();
        for rule in rules.iter().filter(|r| r.enabled) {
            let pattern = lowercase(&rule.name_match);
            let mut total = 0.0;
            let mut by_name: HashMap<&str, f64> = HashMap::new();
            for (name, text, cpu) in &rows {
                if glob(&pattern, text) {
                    total += cpu;
                    *by_name.entry(name).or_default() += cpu;
                }
            }
            if total < rule.threshold_pct {
                self.since.remove(&rule.id);
                self.fired.remove(&rule.id);
                continue;
            }
            let since = self.since.entry(rule.id.clone()).or_insert(time);
            // The clock went back: count from here, not from the future.
            *since = (*since).min(time);
            // Including this tick's own interval.
            let held = (time - *since) as f64 / 1000.0 + s.interval_ms / 1000.0;
            if held < rule.hold_seconds || !self.fired.insert(rule.id.clone()) {
                continue;
            }
            let mut top: Vec<(&str, f64)> = by_name.into_iter().collect();
            top.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
            let top: Vec<String> = top
                .iter()
                .take(3)
                .map(|(name, cpu)| format!("{name} {cpu:.0}%"))
                .collect();
            firings.push(AlertFiring {
                notify: rule.notify,
                event: Event {
                    time_ms: time,
                    kind: EventKind::Alert,
                    pid: None,
                    name: rule.name_match.clone(),
                    detail: format!(
                        "{total:.0}% CPU for {held:.0} s (threshold {:.0}%): {}",
                        rule.threshold_pct,
                        top.join(", ")
                    ),
                },
            });
        }
        firings
    }
}
