//! Times without records in words.

use metron_model::history::{Away, AwayKind, Gap};
use metron_view::Clock;
use metron_view::pauses::{Pause, pause_at, pauses, summary};

/// 15 Jan 2026 10:00 UTC.
const NOW: u64 = 1_768_471_200_000;
const MINUTE: u64 = 60_000;

/// So many minutes before now.
fn ago(minutes: u64) -> u64 {
    NOW - minutes * MINUTE
}

fn gap(kind: Option<AwayKind>, from: u64, to: u64) -> Gap {
    Gap {
        from_ms: ago(from),
        to_ms: ago(to),
        away: kind.map(|kind| Away {
            kind,
            from_ms: ago(from),
            to_ms: ago(to),
        }),
    }
}

fn says(p: &Pause) -> (&'static str, String, String) {
    (p.word(), p.when(&Clock::default(), NOW), p.how_long())
}

use AwayKind::{Asleep, Off, Stopped};

#[test]
fn a_night_is_one_pause_however_often_it_wakes() {
    // From 23:00 to 07:00, awake for a minute every quarter of an hour.
    let gaps: Vec<Gap> = (0..32)
        .map(|i| gap(Some(Asleep), 660 - i * 15, 646 - i * 15))
        .collect();
    let all = pauses(&gaps);
    assert_eq!(all.len(), 1);
    let (word, when, long) = says(&all[0]);
    assert_eq!(word, "Asleep");
    assert_eq!(when, "Yesterday 23:00 – Today 6:59");
    assert_eq!(long, "7 h 59 min, woke up briefly 31 times");
    assert_eq!(all[0].title(), "The Mac was asleep");
    // Also where it was awake for a moment.
    assert_eq!(pause_at(&all, ago(645)), Some(&all[0]));
    assert_eq!(pause_at(&all, ago(662)), None);
}

#[test]
fn used_in_between_there_are_two() {
    let all = pauses(&[gap(Some(Asleep), 100, 80), gap(Some(Asleep), 74, 60)]);
    assert_eq!(all.len(), 2);
    assert_eq!(says(&all[1]).2, "14 min");
}

#[test]
fn other_reasons_stay_apart() {
    let all = pauses(&[
        gap(Some(Off), 100, 80),
        gap(Some(Stopped), 80, 60),
        gap(Some(Asleep), 58, 57),
        gap(None, 56, 55),
    ]);
    let words: Vec<_> = all.iter().map(Pause::word).collect();
    assert_eq!(words, ["Off", "Not recording", "Asleep", "No records"]);
    assert_eq!(
        summary(&all),
        "asleep once, off once, not recording once, no records once"
    );
    assert_eq!(summary(&[]), "");
}

#[test]
fn it_tells_the_whole_time_although_only_a_part_is_in_view() {
    let mut half = gap(Some(Off), 120, 60);
    half.from_ms = ago(90);
    let all = pauses(&[half]);
    assert_eq!((all[0].from_ms, all[0].to_ms), (ago(90), ago(60)));
    assert_eq!(
        says(&all[0]),
        ("Off", "Today 8:00 – 9:00".into(), "1 h".into())
    );
}
