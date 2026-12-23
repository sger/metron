//! Why there is time without records: the Mac slept, it was off, or nothing
//! was recording. The recorder works it out right after such a time, as
//! nobody can tell later, and writes it into the first record that follows.

use metron_sampler::Boot;
use serde::{Deserialize, Serialize};

use super::{GAP_MS, MINUTE_MS};

/// After a start it takes this long at most until the user has logged in and
/// the recorder runs. More than that wasn't the start.
const START_MS: u64 = 5 * MINUTE_MS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AwayKind {
    Asleep,
    /// Shut down, with the time it took to start again.
    Off,
    /// The Mac was on, but the recorder didn't run.
    Stopped,
}

/// A time without records, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Away {
    #[serde(rename = "why")]
    pub kind: AwayKind,
    /// Unix ms, like [`Away::to_ms`].
    #[serde(rename = "from")]
    pub from_ms: u64,
    #[serde(rename = "to")]
    pub to_ms: u64,
}

/// Finds them while recording.
#[derive(Debug, Clone, Copy, Default)]
pub struct AwayFinder {
    /// The end of the last sample, and how long the Mac had slept by then.
    last: Option<(u64, u64)>,
}

impl AwayFinder {
    /// A sample from `start_ms` to `end_ms` was taken. `asleep_ms` is how long
    /// the Mac has slept since it was started. Returns the sleep before it.
    pub fn sample(&mut self, start_ms: u64, end_ms: u64, asleep_ms: u64) -> Option<Away> {
        let (last_ms, asleep_before) = self.last.replace((end_ms, asleep_ms))?;
        let slept = asleep_ms.saturating_sub(asleep_before);
        let gap = start_ms.saturating_sub(last_ms);
        if slept.min(gap) <= GAP_MS {
            return None;
        }
        // They only differ when somebody set the clock meanwhile.
        let from_ms = if gap.abs_diff(slept) <= GAP_MS {
            last_ms
        } else {
            start_ms.saturating_sub(slept).max(last_ms)
        };
        Some(Away {
            kind: AwayKind::Asleep,
            from_ms,
            to_ms: start_ms,
        })
    }
}

/// What happened from the last record of an earlier run until the first
/// sample of this one, `start_ms`. `boots` are the Mac's starts, oldest first.
pub fn away_before(last_ms: u64, start_ms: u64, boots: &[Boot]) -> Vec<Away> {
    let mut found: Vec<Away> = Vec::new();
    if start_ms <= last_ms + GAP_MS {
        return found;
    }
    let mut note = |kind, from_ms, to_ms| match found.last_mut() {
        Some(a) if a.kind == kind && a.to_ms == from_ms => a.to_ms = to_ms,
        _ => found.push(Away {
            kind,
            from_ms,
            to_ms,
        }),
    };
    // Up to here it is clear.
    let mut at = last_ms;
    let inside = |b: &&Boot| (last_ms + 1..=start_ms).contains(&b.started_ms);
    for boot in boots.iter().filter(inside) {
        // After a crash nobody knows since when. It was recording until then,
        // or, when it had been started meanwhile, it was on without recording.
        let crashed = if at == last_ms { at } else { boot.started_ms };
        let shut_down = boot.shut_down_ms.unwrap_or(crashed);
        let shut_down = shut_down.clamp(at, boot.started_ms);
        let is_short = if at == last_ms { GAP_MS } else { START_MS };
        if shut_down - at > is_short {
            note(AwayKind::Stopped, at, shut_down);
            at = shut_down;
        }
        if boot.started_ms > at {
            note(AwayKind::Off, at, boot.started_ms);
        }
        at = boot.started_ms;
    }
    if at > last_ms && start_ms - at <= START_MS {
        note(AwayKind::Off, at, start_ms);
    } else {
        note(AwayKind::Stopped, at, start_ms);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60 * MINUTE_MS;

    fn boot(shut_down_ms: Option<u64>, started_ms: u64) -> Boot {
        Boot {
            shut_down_ms,
            started_ms,
        }
    }

    /// Kind, from and to in minutes.
    fn before(last: u64, start: u64, boots: &[Boot]) -> Vec<(AwayKind, u64, u64)> {
        let found = away_before(last * MINUTE_MS, start * MINUTE_MS, boots);
        let minutes = |a: Away| (a.kind, a.from_ms / MINUTE_MS, a.to_ms / MINUTE_MS);
        found.into_iter().map(minutes).collect()
    }

    fn minutes(shut_down: Option<u64>, started: u64) -> Boot {
        boot(shut_down.map(|m| m * MINUTE_MS), started * MINUTE_MS)
    }

    use AwayKind::{Asleep, Off, Stopped};

    #[test]
    fn sleep_is_what_one_clock_missed() {
        let mut finder = AwayFinder::default();
        assert_eq!(finder.sample(8_000, 10_000, 5 * HOUR), None);
        assert_eq!(finder.sample(10_000, 12_000, 5 * HOUR), None);
        // It slept from 12 s for half an hour.
        let woke = 12_000 + HOUR / 2;
        let slept = finder.sample(woke, woke + 2_000, 5 * HOUR + HOUR / 2 - 800);
        let expected = Away {
            kind: Asleep,
            from_ms: 12_000,
            to_ms: woke,
        };
        assert_eq!(slept, Some(expected));
        // Ten seconds aren't a gap.
        let at = woke + 2_000;
        let slept = 5 * HOUR + HOUR / 2 + 8_200;
        assert_eq!(finder.sample(at + 9_000, at + 11_000, slept), None);
    }

    #[test]
    fn a_clock_that_is_set_is_no_sleep() {
        let mut finder = AwayFinder::default();
        finder.sample(8_000, 10_000, 0);
        assert_eq!(finder.sample(HOUR, HOUR + 2_000, 0), None);
        // Set back while it slept.
        assert_eq!(finder.sample(5_000, 7_000, HOUR), None);
        // Slept for an hour and the clock moved on by three: the hour before
        // it woke is certain, the rest isn't.
        let woke = 7_000 + 3 * HOUR;
        let found = finder.sample(woke, woke + 2_000, 2 * HOUR).unwrap();
        assert_eq!((found.from_ms, found.to_ms), (woke - HOUR, woke));
    }

    #[test]
    fn off_lasts_from_the_shutdown_until_the_recorder_runs() {
        let boots = [minutes(Some(100), 480)];
        assert_eq!(before(100, 482, &boots), [(Off, 100, 482)]);
        // The recorder was started hours later.
        let later = [(Off, 100, 480), (Stopped, 480, 900)];
        assert_eq!(before(100, 900, &boots), later);
        // It was turned off long before the Mac was.
        let earlier = [(Stopped, 40, 100), (Off, 100, 482)];
        assert_eq!(before(40, 482, &boots), earlier);
    }

    #[test]
    fn a_crash_leaves_no_time_so_it_was_off_since_the_last_record() {
        assert_eq!(before(100, 104, &[minutes(None, 102)]), [(Off, 100, 104)]);
        // It had been on without a recorder before it crashed.
        let boots = [minutes(Some(100), 480), minutes(None, 520)];
        let expected = [(Off, 100, 480), (Stopped, 480, 540)];
        assert_eq!(before(100, 540, &boots), expected);
    }

    #[test]
    fn several_starts_in_a_row_are_one_time() {
        let boots = [minutes(Some(100), 480), minutes(Some(483), 490)];
        assert_eq!(before(100, 491, &boots), [(Off, 100, 491)]);
        let boots = [minutes(Some(100), 480), minutes(Some(520), 530)];
        let expected = [(Off, 100, 480), (Stopped, 480, 520), (Off, 520, 531)];
        assert_eq!(before(100, 531, &boots), expected);
    }

    #[test]
    fn starts_at_other_times_say_nothing() {
        let boots = [minutes(Some(10), 20), minutes(Some(700), 710)];
        assert_eq!(before(100, 160, &boots), [(Stopped, 100, 160)]);
        assert_eq!(before(100, 160, &[]), [(Stopped, 100, 160)]);
        // No gap at all, or the clock was set back.
        assert_eq!(before(100, 100, &boots), []);
        assert_eq!(before(100, 50, &boots), []);
    }
}
