//! The Timeline's ranges, the names it draws, and dates as text.

use metron_model::history::Figure;
use metron_view::Clock;
use metron_view::clock::TimeZone;
use metron_view::drawn::{DrawnNames, figure_text, figure_top};
use metron_view::timeline::{Bounds, Grip, Span, TimelineRange};

/// 15 Jan 2026 10:00:20 UTC.
const NOW: u64 = 1_768_471_220_000;
const SECOND: u64 = 1000;
const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;

fn hour() -> TimelineRange {
    TimelineRange::ending_at(Span::Hour, NOW)
}

mod range {
    use super::*;

    /// A day of history.
    const BOUNDS: Bounds = Bounds {
        earliest_ms: NOW - DAY,
        limit_ms: NOW,
        is_now: true,
    };

    #[test]
    fn spans_end_now_and_follow() {
        for span in Span::ALL {
            let range = TimelineRange::ending_at(span, NOW);
            assert_eq!((range.to_ms(), range.length_ms()), (NOW, span.ms()));
            assert_eq!(range.span(), Some(span));
            assert!(range.follows());
        }
        assert_eq!(TimelineRange::new(NOW, NOW + 90 * SECOND).span(), None);
    }

    #[test]
    fn moving_stops_at_now() {
        let earlier = hour().moved(-1, NOW, true);
        assert_eq!(earlier.to_ms(), hour().from_ms());
        assert!(earlier.length_ms() == HOUR && !earlier.follows());
        // Time passes: one step forward isn't quite "now" any more.
        let later = NOW + 600 * SECOND;
        let back = earlier.moved(1, later, true);
        assert!(back.to_ms() == NOW && !back.follows());
        let end = back.moved(1, later, true);
        assert!(end.to_ms() == later && end.follows());
        assert_eq!(
            end.ending_now(later + 5 * SECOND).to_ms(),
            later + 5 * SECOND
        );
    }

    #[test]
    fn a_recording_has_an_end_instead_of_now() {
        let range = TimelineRange::new(NOW, NOW + 120 * SECOND);
        let moved = range.moved(3, NOW + 300 * SECOND, false);
        assert!(moved.to_ms() == NOW + 300 * SECOND && !moved.follows());
    }

    #[test]
    fn zooming_keeps_the_moment_under_the_pointer() {
        let half = hour().zoomed(0.5, 0.25, NOW, None);
        assert!(half.length_ms() == HOUR / 2 && !half.follows());
        let time = |r: TimelineRange| r.from_ms() + r.length_ms() / 4;
        assert_eq!(time(half), time(hour()));
        // Back out: the end is now again, so it follows.
        let back = half.zoomed(2.0, 0.25, NOW, None);
        assert!(back.span() == Some(Span::Hour) && back.follows());
        // At the right edge it never stops following.
        assert!(hour().zoomed(0.5, 1.0, NOW, None).follows());
    }

    #[test]
    fn dragging_the_window_stops_at_both_ends() {
        let far = 1_000_000_000;
        let drag = |range: TimelineRange, by| range.dragged(Grip::Window, by, BOUNDS);
        let earlier = drag(hour(), -2 * HOUR as i64);
        assert_eq!(earlier.to_ms(), NOW - 2 * HOUR);
        assert!(earlier.length_ms() == HOUR && !earlier.follows());
        let first = drag(hour(), -far);
        assert!(first.from_ms() == NOW - DAY && first.length_ms() == HOUR);
        let back = drag(earlier, far);
        assert!(back.to_ms() == NOW && back.follows() && back.length_ms() == HOUR);
        let ends = Bounds {
            is_now: false,
            ..BOUNDS
        };
        assert!(!earlier.dragged(Grip::Window, far, ends).follows());
        // More than there is: it stays at now.
        let week = TimelineRange::ending_at(Span::Week, NOW);
        assert_eq!(drag(week, -500 * SECOND as i64), week);
    }

    #[test]
    fn dragging_an_edge_keeps_the_other() {
        let part = TimelineRange::new(NOW - 2 * HOUR, NOW - HOUR);
        let (from, to) = (part.from_ms(), part.to_ms());
        let (far, some) = (1_000_000_000, 600 * SECOND);
        let drag = |grip, by| part.dragged(grip, by, BOUNDS);
        let ends = |r: TimelineRange| (r.from_ms(), r.to_ms());
        assert_eq!(ends(drag(Grip::Start, -(some as i64))), (from - some, to));
        assert_eq!(drag(Grip::Start, -far).from_ms(), NOW - DAY);
        assert_eq!(
            drag(Grip::Start, far).length_ms(),
            TimelineRange::SHORTEST_MS
        );
        assert_eq!(ends(drag(Grip::End, some as i64)), (from, to + some));
        assert!(drag(Grip::End, far).to_ms() == NOW && drag(Grip::End, far).follows());
        let least = (from, from + TimelineRange::SHORTEST_MS);
        assert_eq!(ends(drag(Grip::End, -far)), least);
        // The beginning of a range that follows now can move without letting
        // go of it.
        assert!(hour().dragged(Grip::Start, -60_000, BOUNDS).follows());
    }

    #[test]
    fn a_click_puts_its_time_in_the_middle() {
        let noon = NOW - 40_000 * SECOND;
        assert_eq!(hour().centered(noon, BOUNDS).from_ms(), noon - HOUR / 2);
        assert!(hour().centered(NOW, BOUNDS).follows());
        assert_eq!(hour().centered(NOW - DAY, BOUNDS).from_ms(), NOW - DAY);
    }

    #[test]
    fn zooming_has_limits() {
        assert_eq!(hour().zoomed(0.001, 0.5, NOW, None).length_ms(), 60_000);
        let widest = hour().zoomed(1000.0, 0.5, NOW, None);
        assert_eq!(widest.span(), Some(Span::Week));
        let week = TimelineRange::ending_at(Span::Week, NOW);
        assert_eq!(week.zoomed(2.0, 0.5, NOW, None), week);
        // A recording of ten minutes.
        let start = NOW - 600 * SECOND;
        let part = TimelineRange::new(start + 60 * SECOND, start + 180 * SECOND);
        let wide = part.zoomed(3.0, 1.0, NOW, Some(start));
        assert_eq!((wide.from_ms(), wide.length_ms()), (start, 360 * SECOND));
        assert!(!wide.follows());
        let whole = part.zoomed(100.0, 0.5, NOW, Some(start));
        assert_eq!((whole.from_ms(), whole.to_ms()), (start, NOW));
        assert!(!whole.follows());
    }

    #[test]
    fn too_short_a_range_is_widened() {
        assert_eq!(TimelineRange::new(NOW, NOW + 2000).length_ms(), 60_000);
    }

    #[test]
    fn selections_are_whole_minutes() {
        let minute = 1_768_470_600_000; // 9:50:00
        let at = |s| minute + s * SECOND;
        // 9:50:10 to 9:52:01, dragged backwards.
        assert_eq!(hour().selection(at(121), at(10)), (minute, at(180)));
        // A tiny drag is still one minute.
        assert_eq!(hour().selection(minute, minute), (minute, at(60)));
        // Past the end: the minute under way counts.
        let end = hour().selection(minute, NOW + 500 * SECOND).1;
        assert_eq!(end, 1_768_471_260_000);
    }
}

mod drawn {
    use super::*;

    fn slots(drawn: &DrawnNames) -> Vec<usize> {
        drawn.entries().iter().map(|e| e.slot).collect()
    }

    #[test]
    fn a_name_keeps_its_colour() {
        let mut drawn = DrawnNames::default();
        drawn.draw(&["a", "b", "c"]);
        assert_eq!(slots(&drawn), [0, 1, 2]);
        drawn.toggle("a");
        assert_eq!(drawn.names(), ["b", "c"]);
        assert!(drawn.slot("b") == Some(1) && drawn.slot("a").is_none());
        drawn.toggle("d"); // takes the free colour
        assert!(drawn.slot("d") == Some(0) && drawn.slot("c") == Some(2));
        drawn.draw(&["c"]);
        assert_eq!(drawn.names(), ["b", "c", "d"]);
    }

    #[test]
    fn the_oldest_makes_room() {
        let mut drawn = DrawnNames::default();
        drawn.draw(&["a", "b", "c", "d", "e"]);
        drawn.draw(&["a", "f"]);
        assert_eq!(drawn.names(), ["a", "c", "d", "e", "f"]);
        let mut slots = slots(&drawn);
        slots.sort_unstable();
        assert_eq!(slots, [0, 1, 2, 3, 4]);
        drawn.draw(&["1", "2", "3", "4", "5", "6"]);
        assert_eq!(drawn.names(), ["1", "2", "3", "4", "5"]);
    }

    /// One spike after the other is looked at; the chosen name stays.
    #[test]
    fn names_of_a_mark_give_way_to_the_next() {
        let mut drawn = DrawnNames::default();
        drawn.draw(&["mine"]);
        drawn.pass(&["cargo", "rustc"]);
        assert_eq!(drawn.names(), ["mine", "cargo", "rustc"]);
        drawn.pass(&["rustc", "mine"]);
        assert_eq!(drawn.names(), ["mine", "rustc"]);
        drawn.draw(&["rustc"]); // chosen now, so it stays too
        drawn.pass(&["syncd"]);
        assert_eq!(drawn.names(), ["mine", "rustc", "syncd"]);
    }

    #[test]
    fn graphs_end_at_round_figures() {
        let peaks = [0.0, 10.0, 11.0, 47.0, 164.0, 579.0, 1500.0];
        assert_eq!(
            peaks.map(|p| figure_top(Figure::Cpu, p)),
            [10.0, 10.0, 20.0, 50.0, 200.0, 1000.0, 2000.0]
        );
        assert_eq!(figure_top(Figure::Gpu, 3.0), 100.0);
        const KB: f64 = 1024.0;
        const MB: f64 = 1_048_576.0;
        let peaks = [0.0, 101.0 * KB, 500.0 * KB, 501.0 * KB, 1.4 * MB, 90.0 * MB];
        assert_eq!(
            peaks.map(|p| figure_top(Figure::Network, p)),
            [100.0 * KB, 200.0 * KB, 500.0 * KB, MB, 2.0 * MB, 100.0 * MB]
        );
        assert_eq!(figure_text(Figure::Cpu, 3.21), "3.2%");
        assert_eq!(figure_text(Figure::Cpu, 163.8), "164%");
    }
}

mod clock {
    use super::*;

    fn clock(zone: &str) -> Clock {
        Clock {
            time_zone: TimeZone::get(zone).expect("a known time zone"),
            is_12_hour: false,
            month_first: false,
        }
    }

    fn american(zone: &str) -> Clock {
        Clock {
            is_12_hour: true,
            month_first: true,
            ..clock(zone)
        }
    }

    #[test]
    fn ranges_name_the_day() {
        let utc = clock("UTC");
        let label = |hours_ago: u64, half_hours: u64| {
            let from = NOW - hours_ago * HOUR;
            utc.range(from, from + half_hours * HOUR / 2, NOW)
        };
        assert_eq!(label(1, 2), "Today 9:00 – 10:00");
        assert_eq!(label(11, 3), "Yesterday 23:00 – Today 0:30");
        assert_eq!(label(100, 2), "11 Jan 6:00 – 7:00");
        assert_eq!(label(8 * 24, 14 * 24), "7 Jan 10:00 – Yesterday 10:00");
        assert_eq!(utc.moment(NOW, NOW), "Today 10:00:20");
    }

    /// The same moment is another day elsewhere.
    #[test]
    fn days_are_the_users_own() {
        assert_eq!(clock("Pacific/Auckland").time(NOW), "23:00");
        let sydney_midnight = NOW - 20 * SECOND + 3 * HOUR; // 0:00 in Sydney
        let sydney = clock("Australia/Sydney");
        let before = sydney_midnight - SECOND;
        assert_eq!(sydney.day(before, sydney_midnight), "Yesterday");
        assert_eq!(clock("UTC").day(before, sydney_midnight), "Today");
    }

    #[test]
    fn twelve_hours() {
        let clock = american("UTC");
        let midnight = NOW - 20 * SECOND - 10 * HOUR;
        let times = [0, 1, 11, 12, 13, 23].map(|h| clock.time(midnight + h * HOUR));
        assert_eq!(
            times,
            [
                "12:00\u{202f}AM",
                "1:00\u{202f}AM",
                "11:00\u{202f}AM",
                "12:00\u{202f}PM",
                "1:00\u{202f}PM",
                "11:00\u{202f}PM"
            ]
        );
        assert_eq!(clock.time_with_seconds(NOW), "10:00:20\u{202f}AM");
        assert_eq!(clock.date(NOW), "Jan 15, 2026");
        assert_eq!(clock.day(NOW - 5 * DAY, NOW), "Jan 10");
    }

    #[test]
    fn dates() {
        let clock = clock("UTC");
        assert_eq!(clock.date(NOW), "15 Jan 2026");
        assert_eq!(clock.weekday(NOW), "Thu");
        assert_eq!(clock.weekday_and_day(NOW), "Thu 15");
        // Nonsense is a date too, not a crash.
        assert_eq!(clock.date(u64::MAX), "1 Jan 1970");
    }

    /// Berlin, 29 March 2026: 2:00 becomes 3:00. The day has 23 hours.
    #[test]
    fn clocks_go_forward() {
        let berlin = clock("Europe/Berlin");
        let one_am = 1_774_742_400_000;
        assert_eq!(berlin.moment(one_am, one_am), "Today 1:00:00");
        assert_eq!(berlin.time(one_am + HOUR), "3:00");
        assert_eq!(
            berlin.range(one_am, one_am + HOUR, one_am),
            "Today 1:00 – 3:00"
        );
        let days = berlin.days(one_am - 2 * HOUR, one_am + 2 * DAY);
        let midnight = one_am - HOUR;
        assert_eq!(days, [midnight, midnight + 23 * HOUR, midnight + 47 * HOUR]);
        // 23 hours after its midnight is the next day already.
        assert_eq!(berlin.day(midnight, midnight + 23 * HOUR), "Yesterday");
    }

    /// Berlin, 25 October 2026: 3:00 becomes 2:00. The day has 25 hours.
    #[test]
    fn clocks_go_back() {
        let berlin = clock("Europe/Berlin");
        let midnight = 1_792_879_200_000;
        assert_eq!(berlin.moment(midnight, midnight), "Today 0:00:00");
        assert_eq!(berlin.time(midnight + 2 * HOUR), "2:00");
        assert_eq!(berlin.time(midnight + 3 * HOUR), "2:00");
        assert_eq!(berlin.day(midnight, midnight + 24 * HOUR), "Today");
        let days = berlin.days(midnight - 1, midnight + 2 * DAY);
        assert_eq!(days, [midnight, midnight + 25 * HOUR]);
    }

    /// Where the clocks change at midnight, the day begins at 1:00.
    #[test]
    fn a_day_without_a_midnight() {
        let cairo = clock("Africa/Cairo");
        // Friday, 24 April 2026.
        let start = 1_776_981_600_000;
        assert_eq!(cairo.time(start), "1:00");
        assert_eq!(cairo.time(start - 1), "23:59");
        assert_eq!(cairo.days(start - HOUR, start + HOUR), [start]);
    }

    #[test]
    fn days_leave_out_both_ends() {
        let utc = clock("UTC");
        let midnight = NOW - 20 * SECOND - 10 * HOUR;
        assert!(utc.days(midnight, midnight + DAY).is_empty());
        assert_eq!(utc.days(midnight - 1, midnight + DAY + 1).len(), 2);
    }
}
