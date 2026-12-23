//! Times of day and dates as text, in the user's time zone.

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ZonedDateTime};

pub use jiff::tz::TimeZone;

/// How the user reads a clock. The app fills it in from the system.
#[derive(Debug, Clone)]
pub struct Clock {
    pub time_zone: TimeZone,
    /// "2:05 PM" instead of "14:05".
    pub is_12_hour: bool,
    /// "Jan 14" instead of "14 Jan".
    pub month_first: bool,
}

/// UTC and 24 hours, until the app has asked the system.
impl Default for Clock {
    fn default() -> Self {
        Self {
            time_zone: TimeZone::UTC,
            is_12_hour: false,
            month_first: false,
        }
    }
}

impl Clock {
    fn at(&self, time_ms: u64) -> ZonedDateTime {
        i64::try_from(time_ms)
            .ok()
            .and_then(|ms| Timestamp::from_millisecond(ms).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .to_zoned_datetime(self.time_zone.clone())
    }

    fn time_of(&self, t: &ZonedDateTime, seconds: bool) -> String {
        // The narrow space macOS writes there.
        let (hour, half) = match (t.hour(), self.is_12_hour) {
            (h, false) => (h, ""),
            (h @ 0..12, true) => (h, "\u{202f}AM"),
            (h, true) => (h - 12, "\u{202f}PM"),
        };
        let hour = if self.is_12_hour && hour == 0 {
            12
        } else {
            hour
        };
        let minute = t.minute();
        if seconds {
            format!("{hour}:{minute:02}:{:02}{half}", t.second())
        } else {
            format!("{hour}:{minute:02}{half}")
        }
    }

    fn day_and_month(&self, date: Date) -> String {
        let (day, month) = (date.day(), month(date));
        if self.month_first {
            format!("{month} {day}")
        } else {
            format!("{day} {month}")
        }
    }

    fn day_of(&self, t: &ZonedDateTime, now_ms: u64) -> String {
        let (day, today) = (t.date(), self.at(now_ms).date());
        if day == today {
            "Today".to_owned()
        } else if today.yesterday().is_ok_and(|yesterday| day == yesterday) {
            "Yesterday".to_owned()
        } else {
            self.day_and_month(day)
        }
    }

    /// "10:05".
    pub fn time(&self, time_ms: u64) -> String {
        self.time_of(&self.at(time_ms), false)
    }

    /// "10:05:42".
    pub fn time_with_seconds(&self, time_ms: u64) -> String {
        self.time_of(&self.at(time_ms), true)
    }

    /// "2026-01-14-100542", for the names of files: they sort by time.
    pub fn file_stamp(&self, time_ms: u64) -> String {
        let t = self.at(time_ms);
        let (hour, minute, second) = (t.hour(), t.minute(), t.second());
        format!("{}-{hour:02}{minute:02}{second:02}", t.date())
    }

    /// "Today", "Yesterday" or "14 Jan".
    pub fn day(&self, time_ms: u64, now_ms: u64) -> String {
        self.day_of(&self.at(time_ms), now_ms)
    }

    /// "14 Jan 2026".
    pub fn date(&self, time_ms: u64) -> String {
        let date = self.at(time_ms).date();
        let comma = if self.month_first { "," } else { "" };
        format!("{}{comma} {}", self.day_and_month(date), date.year())
    }

    /// "14 Jan 2026 at 10:05".
    pub fn date_and_time(&self, time_ms: u64) -> String {
        format!("{} at {}", self.date(time_ms), self.time(time_ms))
    }

    /// "14 Jan, 10:05", for a list.
    pub fn day_and_time(&self, time_ms: u64) -> String {
        let t = self.at(time_ms);
        format!(
            "{}, {}",
            self.day_and_month(t.date()),
            self.time_of(&t, false)
        )
    }

    /// "Wed".
    pub fn weekday(&self, time_ms: u64) -> &'static str {
        weekday(self.at(time_ms).date())
    }

    /// "Wed 14", for the axis of a graph over several days.
    pub fn weekday_and_day(&self, time_ms: u64) -> String {
        let date = self.at(time_ms).date();
        format!("{} {}", weekday(date), date.day())
    }

    /// "Today 10:00", for a whole minute.
    pub fn minute(&self, time_ms: u64, now_ms: u64) -> String {
        let t = self.at(time_ms);
        format!("{} {}", self.day_of(&t, now_ms), self.time_of(&t, false))
    }

    /// "Today 10:00:42".
    pub fn moment(&self, time_ms: u64, now_ms: u64) -> String {
        let t = self.at(time_ms);
        format!("{} {}", self.day_of(&t, now_ms), self.time_of(&t, true))
    }

    /// "Today 10:00 – 11:00", "Yesterday 23:30 – Today 0:30", "14 Jan 10:00
    /// – 21 Jan 10:00".
    pub fn range(&self, from_ms: u64, to_ms: u64, now_ms: u64) -> String {
        let (from, to) = (self.at(from_ms), self.at(to_ms));
        let start = format!(
            "{} {}",
            self.day_of(&from, now_ms),
            self.time_of(&from, false)
        );
        let end = self.time_of(&to, false);
        if from.date() == to.date() {
            format!("{start} – {end}")
        } else {
            format!("{start} – {} {end}", self.day_of(&to, now_ms))
        }
    }

    /// The beginnings of the days after `from_ms` and before `to_ms`. That
    /// is midnight, or a little later where the clocks change at midnight.
    pub fn days(&self, from_ms: u64, to_ms: u64) -> Vec<u64> {
        let mut days = Vec::new();
        let mut date = self.at(from_ms).date();
        while let Ok(next) = date.tomorrow() {
            let start = next.to_zoned_datetime(self.time_zone.clone());
            let Some(ms) = start
                .ok()
                .and_then(|t| u64::try_from(t.timestamp().as_millisecond()).ok())
                .filter(|&ms| ms < to_ms)
            else {
                break;
            };
            days.push(ms);
            date = next;
        }
        days
    }

    /// Up to nine round times from `from_ms` to `to_ms` for the axis of a
    /// graph, each as it is written there. Over more than a day and a half
    /// they are days: "Wed 14".
    pub fn axis(&self, from_ms: u64, to_ms: u64) -> Vec<(u64, String)> {
        const HOUR: u64 = 3600;
        const STEPS: [u64; 12] = [
            10,
            30,
            60,
            120,
            300,
            900,
            1800,
            HOUR,
            2 * HOUR,
            3 * HOUR,
            6 * HOUR,
            12 * HOUR,
        ];
        const MOST: u64 = 8;
        let length = to_ms.saturating_sub(from_ms);
        if length > 36 * HOUR * 1000 {
            let days = self.days(from_ms.saturating_sub(1), to_ms + 1);
            let every = days.len().div_ceil(MOST as usize).max(1);
            let days = days.into_iter().step_by(every);
            return days.map(|ms| (ms, self.weekday_and_day(ms))).collect();
        }
        let fits = |step: &&u64| length <= **step * 1000 * MOST;
        let step = *STEPS.iter().find(fits).unwrap_or(&(12 * HOUR));
        let times: Vec<u64> = if step < HOUR {
            // Round in the user's time zone, which may be half an hour off.
            let offset = i64::from(self.at(from_ms).offset().seconds()) * 1000;
            let step = step * 1000;
            let local = from_ms.saturating_add_signed(offset);
            let first = local.div_ceil(step) * step;
            let first = first.saturating_add_signed(-offset);
            (first..=to_ms).step_by(step as usize).collect()
        } else {
            self.hours(from_ms, to_ms, step / HOUR)
        };
        let text = |ms| {
            if step < 60 {
                self.time_with_seconds(ms)
            } else {
                self.time(ms)
            }
        };
        times.into_iter().map(|ms| (ms, text(ms))).collect()
    }

    /// Every `step` hours of the day. An hour that the clocks skip counts
    /// once.
    fn hours(&self, from_ms: u64, to_ms: u64, step: u64) -> Vec<u64> {
        let mut times: Vec<u64> = Vec::new();
        let last = self.at(to_ms).date();
        let mut date = self.at(from_ms).date();
        loop {
            for hour in (0..24).step_by(step as usize) {
                let time = date.at(hour, 0, 0, 0);
                let time = time.to_zoned_datetime(self.time_zone.clone()).ok();
                let ms = time.and_then(|t| u64::try_from(t.timestamp().as_millisecond()).ok());
                let is_next = |ms: &u64| times.last().is_none_or(|last| ms > last);
                let ms = ms.filter(|ms| (from_ms..=to_ms).contains(ms));
                if let Some(ms) = ms.filter(is_next) {
                    times.push(ms);
                }
            }
            match date.tomorrow() {
                Ok(next) if next <= last => date = next,
                _ => return times,
            }
        }
    }
}

fn month(date: Date) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES[usize::from(date.month().unsigned_abs()) - 1]
}

fn weekday(date: Date) -> &'static str {
    match date.weekday() {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}
