//! File names: which hour or day a file covers, in UTC.

use super::{DAY_MS, HOUR_MS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Kind {
    Samples,
    Minutes,
}

impl Kind {
    /// How much time one file covers.
    pub(super) fn span_ms(self) -> u64 {
        match self {
            Self::Samples => HOUR_MS,
            Self::Minutes => DAY_MS,
        }
    }

    /// The name of the file that holds `time_ms`.
    pub(super) fn file_name(self, time_ms: u64) -> String {
        let (y, m, d) = civil(time_ms / DAY_MS);
        match self {
            Self::Samples => {
                let hour = time_ms % DAY_MS / HOUR_MS;
                format!("samples-{y:04}-{m:02}-{d:02}T{hour:02}.ndjson")
            }
            Self::Minutes => format!("minutes-{y:04}-{m:02}-{d:02}.ndjson"),
        }
    }
}

/// What a file is and when it starts; `None` for any name Metron doesn't
/// write itself.
pub(super) fn parse(name: &str) -> Option<(Kind, u64)> {
    let stem = name.strip_suffix(".ndjson")?;
    let (kind, date, hour) = if let Some(rest) = stem.strip_prefix("samples-") {
        let (date, hour) = rest.split_once('T')?;
        (Kind::Samples, date, hour.parse::<u64>().ok()?)
    } else {
        (Kind::Minutes, stem.strip_prefix("minutes-")?, 0)
    };
    let mut parts = date.splitn(3, '-').map(str::parse::<u64>);
    let (y, m, d) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) || hour > 23
    {
        return None;
    }
    let start = days(y, m, d) * DAY_MS + hour * HOUR_MS;
    // Only the exact spelling: no "+5", "1-1" or 31 February.
    (kind.file_name(start) == name).then_some((kind, start))
}

/// Year, month and day of a day number since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`, for days after 1970).
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, doy - (153 * mp + 2) / 5 + 1)
}

/// The inverse of [`civil`].
fn days(year: u64, month: u64, day: u64) -> u64 {
    let y = year - u64::from(month <= 2);
    let yoe = y % 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (y / 400) * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_only_metrons_own_are_accepted() {
        // 2026-12-21 10:53:03 UTC.
        let t = 1_797_850_383_000;
        assert_eq!(Kind::Samples.file_name(t), "samples-2026-12-21T10.ndjson");
        assert_eq!(Kind::Minutes.file_name(t), "minutes-2026-12-21.ndjson");
        for kind in [Kind::Samples, Kind::Minutes] {
            assert_eq!(
                parse(&kind.file_name(t)),
                Some((kind, t - t % kind.span_ms()))
            );
        }
        for name in [
            "samples-2026-12-21T24.ndjson",
            "samples-2026-12-21T1.ndjson",
            "samples-2026-12-21.ndjson",
            "minutes-2026-02-31.ndjson",
            "minutes-2026-12-21.ndjson.bak",
            "minutes-2026-+2-21.ndjson",
            "minutes-1969-12-31.ndjson",
            "notes.ndjson",
            "agent.lock",
        ] {
            assert_eq!(parse(name), None, "{name}");
        }
    }

    #[test]
    fn every_day_for_two_centuries_round_trips() {
        let mut previous = (0, 0, 0);
        for day in 0..73_000 {
            let date = civil(day);
            assert!(date > previous);
            assert_eq!(days(date.0, date.1, date.2), day);
            previous = date;
        }
        assert_eq!(civil(11_016), (2000, 2, 29));
    }
}
