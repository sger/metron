//! Histories, rows that just started or ended, events, marks and the pace.

mod common;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{app, event, names, row, snapshot, started};
use metron_model::EventKind;
use metron_sampler::ProcessRow;
use metron_view::events::{EventLog, GraphMarkers, MarkerKind, MenuBarActivity, RecordingSpan};
use metron_view::history::{
    ProcessHistory, ProcessKey, ProcessPoint, SystemHistory, cpu_top, graph_top, sparkline,
};
use metron_view::linger::RowLinger;
use metron_view::list::app_row_id;
use metron_view::pace::{Audience, SamplingPace, TickSchedule};

fn key(pid: i32, start_time_ms: impl Into<Option<u64>>) -> ProcessKey {
    ProcessKey {
        pid,
        start_time_ms: start_time_ms.into(),
    }
}

fn cpu(points: &[ProcessPoint]) -> Vec<f64> {
    points.iter().map(|p| p.cpu_pct).collect()
}

fn seconds(points: &[ProcessPoint]) -> Vec<u64> {
    points.iter().map(|p| p.time_ms / 1000).collect()
}

mod system {
    use super::*;

    #[test]
    fn records_figures_and_pinned_sums() {
        let mut h = SystemHistory::default();
        let rows = vec![
            row(1, "cargo", 50.0),
            row(2, "cargo", 30.0),
            row(3, "rustc", 90.0),
            row(4, "cargo", None), // restricted: adds nothing
            row(5, "rootd", None), // only restricted: no value, not 0
        ];
        let mut first = snapshot(10, rows);
        first.cpu_total_pct = 42.0;
        h.append(&first, &names(&["cargo", "absent", "rootd"]));
        let mut second = snapshot(11, Vec::new());
        (second.power, second.memory) = (None, None);
        h.append(&second, &names(&["cargo"]));

        assert_eq!(h.tier_names(), ["Super", "Performance"]);
        assert_eq!(h.points().len(), 2);
        let p = &h.points()[0];
        assert_eq!((p.time_ms, p.cpu_pct), (10_000, 42.0));
        assert_eq!(p.tier_load_pct, [20.0, 5.0]);
        assert_eq!((p.memory_pressure_pct, p.chip_w), (Some(40.0), Some(3.0)));
        // No "absent" or "rootd": a gap.
        assert_eq!(p.pinned_cpu_pct.len(), 1);
        assert_eq!(p.pinned_cpu_pct["cargo"], 80.0);
        let q = &h.points()[1];
        assert!(q.chip_w.is_none() && q.memory_pressure_pct.is_none());
        assert!(q.pinned_cpu_pct.is_empty());
    }

    #[test]
    fn holds_five_minutes() {
        let mut h = SystemHistory::default();
        for s in 0..310 {
            h.append(&snapshot(s, Vec::new()), &HashSet::new());
        }
        assert_eq!(h.points().len(), 300);
        assert_eq!(h.points()[0].time_ms, 10_000);
    }

    /// At a tick every two seconds, as with only the menu-bar item.
    #[test]
    fn holds_five_minutes_of_slow_ticks() {
        let mut h = SystemHistory::default();
        for s in 0..400 {
            h.append(&snapshot(s * 2, Vec::new()), &HashSet::new());
        }
        assert_eq!(h.points().len(), 151);
        assert_eq!(h.points()[0].time_ms, 498_000);
        // After a pause nothing old is left.
        h.append(&snapshot(5000, Vec::new()), &HashSet::new());
        assert_eq!(h.points().len(), 1);
    }

    #[test]
    fn keeps_who_was_busy() {
        let mut h = SystemHistory::default();
        for (second, name) in [(10, "a"), (11, "b"), (40, "c")] {
            h.append(&snapshot(second, vec![row(1, name, 9.0)]), &HashSet::new());
        }
        let name = |ms| Some(h.point_near(ms)?.busiest[0].name.as_str());
        assert_eq!(name(10_400), Some("a"));
        assert_eq!(name(10_600), Some("b"));
        assert_eq!(name(43_000), Some("c"));
        assert_eq!(name(25_000), None); // nothing sampled around then
        assert!(SystemHistory::default().point_near(0).is_none());
    }
}

mod process {
    use super::*;

    #[test]
    fn prunes_exits_and_resets_reused_pids() {
        let mut h = ProcessHistory::default();
        let tick = |s, a, b| {
            let rows = vec![
                started(100, row(7, "a", a)),
                started(100, row(8, "b", b)),
                row(9, "", None),
            ];
            snapshot(s, rows)
        };
        h.append(&tick(1, 10.0, 5.0));
        h.append(&tick(2, 20.0, 6.0));
        assert_eq!(cpu(&h.points(&[key(7, 100)])), [10.0, 20.0]);
        assert_eq!(seconds(&h.points(&[key(7, 100)])), [1, 2]);
        assert!(h.points(&[key(9, None)]).is_empty()); // restricted
        assert_eq!(h.len(), 2);

        // pid 8 exits; pid 7 is reused by a new process.
        h.append(&snapshot(3, vec![started(2500, row(7, "a2", 1.0))]));
        assert_eq!(h.len(), 1);
        assert!(h.points(&[key(7, 100)]).is_empty());
        assert_eq!(cpu(&h.points(&[key(7, 2500)])), [1.0]);
    }

    /// The line of a closed row: a process that started later adds to the
    /// newest points only, and one without figures adds nothing.
    #[test]
    fn several_add_up() {
        let mut h = ProcessHistory::default();
        let (old, young) = (started(0, row(1, "", 10.0)), started(2000, row(2, "", 5.0)));
        h.append(&snapshot(1, vec![old.clone()]));
        h.append(&snapshot(2, vec![old.clone()]));
        h.append(&snapshot(3, vec![old, young]));
        let keys = [key(2, 2000), key(1, 0), key(3, None)];
        assert_eq!(cpu(&h.points(&keys)), [10.0, 10.0, 15.0]);
        assert_eq!(seconds(&h.points(&keys)), [1, 2, 3]);
        assert_eq!(cpu(&h.points(&keys[..1])), [5.0]);
        assert!(h.points(&keys[2..]).is_empty() && h.points(&[]).is_empty());
    }

    /// Points come every three seconds while the window is hidden.
    #[test]
    fn sixty_seconds_are_counted_by_the_clock() {
        let mut h = ProcessHistory::default();
        for s in (0..=120).step_by(3) {
            let rows = vec![started(0, row(1, "", 1.0)), started(0, row(2, "", 2.0))];
            h.append(&snapshot(s, rows));
        }
        let keys = [key(1, 0), key(2, 0)];
        for points in [h.points(&keys[..1]), h.points(&keys)] {
            let times = seconds(&points);
            assert_eq!((times[0], times[20], times.len()), (60, 120, 21));
        }
        assert!(cpu(&h.points(&keys)).iter().all(|&v| v == 3.0));
    }

    #[test]
    fn holds_sixty_seconds() {
        let mut h = ProcessHistory::default();
        for s in 0..100 {
            h.append(&snapshot(s, vec![started(0, row(1, "", s as f64))]));
        }
        let points = h.points(&[key(1, 0)]);
        assert_eq!((points.len(), points[0].cpu_pct), (60, 40.0));
    }

    #[test]
    fn apps_have_a_history() {
        let part = |r| ProcessRow {
            app_id: Some(50),
            ..r
        };
        let rows = vec![part(row(10, "", 5.0)), part(row(11, "", 40.0))];
        let mut h = ProcessHistory::default();
        let mut s = snapshot(1, rows.clone());
        s.apps = vec![app(50, "Orbit")];
        h.append(&s);
        h.append(&snapshot(2, rows[..1].to_vec()));
        let points = h.points(&[key(app_row_id(50), None)]);
        assert_eq!(cpu(&points), [45.0, 5.0]);
    }
}

mod lines {
    use super::*;

    #[test]
    fn map_time_and_value_into_the_box() {
        let values = [(30, 5.0), (40, 0.0), (70, 50.0), (100, 200.0)];
        let points = sparkline(values, 100, 60, 100.0, (60.0, 10.0));
        // The value from 70 ms ago is out; one above the top is clamped.
        assert_eq!(points, [(0.0, 0.0), (30.0, 5.0), (60.0, 10.0)]);
    }

    #[test]
    fn an_empty_box_or_scale_draws_nothing() {
        assert!(sparkline([(1, 1.0)], 1, 60, 0.0, (9.0, 9.0)).is_empty());
        assert!(sparkline([(1, 1.0)], 1, 60, 1.0, (0.0, 0.0)).is_empty());
    }

    #[test]
    fn the_scale_is_the_peak_with_a_floor() {
        let points = |values: &[f64]| -> Vec<ProcessPoint> {
            let point = |&cpu_pct| ProcessPoint {
                time_ms: 0,
                cpu_pct,
            };
            values.iter().map(point).collect()
        };
        assert_eq!(cpu_top(&[]), 10.0);
        assert_eq!(cpu_top(&points(&[1.0, 3.0])), 10.0);
        assert_eq!(cpu_top(&points(&[1.0, 240.0])), 240.0);
        assert_eq!((graph_top(0.1, 5.0), graph_top(100.0, 5.0)), (5.0, 105.0));
    }
}

mod linger {
    use super::*;

    fn ingest(l: &mut RowLinger, second: u64, rows: &[ProcessRow]) {
        l.ingest(&Arc::new(snapshot(second, rows.to_vec())));
    }

    fn exited(l: &RowLinger) -> Vec<i32> {
        l.exited().iter().map(|r| r.pid).collect()
    }

    #[test]
    fn first_snapshot_is_the_baseline() {
        let mut l = RowLinger::default();
        ingest(&mut l, 1, &[row(1, "", 0.0), row(2, "", 0.0)]);
        assert!(l.fresh().is_empty() && l.exited().is_empty());
    }

    #[test]
    fn new_rows_stay_fresh_for_two_seconds() {
        let mut l = RowLinger::default();
        let both = [row(1, "", 0.0), started(2000, row(2, "", 0.0))];
        ingest(&mut l, 1, &both[..1]);
        for second in [2, 3] {
            ingest(&mut l, second, &both);
            assert_eq!(*l.fresh(), HashSet::from([2]));
        }
        ingest(&mut l, 4, &both);
        assert!(l.fresh().is_empty());
    }

    #[test]
    fn exited_rows_stay_for_three_seconds_with_their_last_values() {
        let mut l = RowLinger::default();
        let rows = [row(1, "", 0.0), row(2, "gone", 42.0)];
        ingest(&mut l, 1, &rows);
        for second in 2..=4 {
            ingest(&mut l, second, &rows[..1]);
            assert_eq!(exited(&l), [2]);
            assert_eq!(l.exited()[0].cpu_pct, Some(42.0));
        }
        ingest(&mut l, 5, &rows[..1]);
        assert!(l.exited().is_empty());
    }

    #[test]
    fn a_reused_pid_is_new_and_replaces_the_old_row() {
        let mut l = RowLinger::default();
        ingest(&mut l, 1, &[started(100, row(7, "old", 0.0))]);
        ingest(&mut l, 2, &[started(1500, row(7, "new", 0.0))]);
        assert_eq!(*l.fresh(), HashSet::from([7]));
        assert!(l.exited().is_empty());
    }

    #[test]
    fn a_process_that_exits_while_fresh_is_only_exited() {
        let mut l = RowLinger::default();
        let both = [row(1, "", 0.0), started(1500, row(2, "", 0.0))];
        ingest(&mut l, 1, &both[..1]);
        ingest(&mut l, 2, &both);
        ingest(&mut l, 3, &both[..1]);
        assert!(l.fresh().is_empty());
        assert_eq!(exited(&l), [2]);
    }

    #[test]
    fn restricted_rows_without_a_start_time_linger_too() {
        let mut l = RowLinger::default();
        let rows = [row(1, "", 0.0), row(2, "", None)];
        ingest(&mut l, 1, &rows);
        ingest(&mut l, 2, &rows[..1]);
        assert_eq!(exited(&l), [2]);
    }

    #[test]
    fn at_most_twenty_stay_longest_running_first() {
        let mut l = RowLinger::default();
        // pid 100 started last, pid 129 first; one without a start time.
        let mut many: Vec<ProcessRow> = (0..30)
            .map(|n| started(10_000 - n as u64, row(100 + n, "", 0.0)))
            .collect();
        many.push(row(50, "", 0.0));
        ingest(&mut l, 20, &many);
        ingest(&mut l, 21, &[]);
        assert_eq!(exited(&l), (110..=129).rev().collect::<Vec<i32>>());
    }
}

mod events {
    use super::*;

    const T0: u64 = 1_000_000_000;
    const WINDOW: (u64, u64) = (T0, T0 + 300_000);

    /// `at` in ms after the window's start.
    fn mark(at: i64, kind: EventKind, name: &str) -> metron_model::Event {
        event(T0.saturating_add_signed(at), kind, name)
    }

    fn labels(m: &GraphMarkers) -> Vec<&str> {
        m.markers.iter().map(|m| m.label.as_str()).collect()
    }

    #[test]
    fn the_log_keeps_the_newest_with_increasing_ids() {
        let mut log = EventLog::default();
        for _ in 0..EventLog::CAPACITY + 5 {
            log.append([event(0, EventKind::Thermal, "Thermal")]);
        }
        assert_eq!(log.entries().len(), EventLog::CAPACITY);
        assert_eq!(log.entries()[0].id, 5);
        let last = log.entries().back().unwrap();
        assert_eq!(last.id, EventLog::CAPACITY as u64 + 4);
    }

    #[test]
    fn only_spikes_and_alerts_inside_the_window() {
        let events = [
            mark(-5000, EventKind::Spike, "old"),
            mark(10_000, EventKind::Started, "x"),
            mark(20_000, EventKind::Spike, "cargo"),
            mark(30_000, EventKind::Alert, "rustc"),
            mark(40_000, EventKind::Thermal, "t"),
            mark(301_000, EventKind::Spike, "future"),
        ];
        let m = GraphMarkers::new(WINDOW, events.iter(), &[], 1000);
        assert_eq!(labels(&m), ["cargo", "rustc"]);
        let kinds: Vec<MarkerKind> = m.markers.iter().map(|m| m.kind).collect();
        assert_eq!(kinds, [MarkerKind::Spike, MarkerKind::Alert]);
        let times: Vec<u64> = m.markers.iter().map(|m| m.time_ms - T0).collect();
        assert_eq!(times, [20_000, 30_000]);
    }

    #[test]
    fn same_second_events_share_a_marker() {
        let events = [
            mark(50_100, EventKind::Spike, "a"),
            mark(50_200, EventKind::Spike, "b"),
            mark(50_300, EventKind::Spike, "a"),
            mark(50_400, EventKind::Spike, "c"),
            mark(50_500, EventKind::Spike, "d"),
            mark(50_600, EventKind::Alert, "a"),
            mark(51_000, EventKind::Spike, "e"),
        ];
        let m = GraphMarkers::new(WINDOW, events.iter(), &[], 1000);
        assert_eq!(labels(&m), ["a, b +2", "a", "e"]);
        assert_eq!(m.markers[0].names, ["a", "b", "c", "d"]);
        assert_eq!(m.markers[0].detail.lines().count(), 5);
        assert!(m.markers[0].detail.starts_with("a: 90% CPU"));
    }

    #[test]
    fn recordings_are_clipped_and_open_ones_run_to_now() {
        let span = |start: i64, end: Option<i64>| RecordingSpan {
            start_ms: T0.saturating_add_signed(start * 1000),
            end_ms: end.map(|e| T0.saturating_add_signed(e * 1000)),
        };
        let recordings = [
            span(-100, Some(-10)),
            span(-50, Some(60)),
            span(100, Some(120)),
            span(250, None),
        ];
        let m = GraphMarkers::new(WINDOW, [].iter(), &recordings, 1000);
        let at = |s: u64| T0 + s * 1000;
        assert_eq!(
            m.spans,
            [(at(0), at(60)), (at(100), at(120)), (at(250), at(300))]
        );
    }

    #[test]
    fn reads_the_event_log() {
        let mut log = EventLog::default();
        log.append([
            mark(5000, EventKind::Spike, "x"),
            mark(6000, EventKind::Spike, "y"),
        ]);
        let events = log.entries().iter().map(|e| &e.event);
        assert_eq!(
            labels(&GraphMarkers::new(WINDOW, events, &[], 1000)),
            ["x", "y"]
        );
    }

    #[test]
    fn wide_groups_share_a_marker_at_its_newest_event() {
        let start = 1_768_471_200_000;
        let at = |second: u64, kind, name| event(start + second * 1000, kind, name);
        let events = [
            at(0, EventKind::Spike, "a"),
            at(50, EventKind::Spike, "b"),
            at(55, EventKind::Alert, "c"),
            at(61, EventKind::Spike, "d"),
        ];
        let m = GraphMarkers::new((start, start + 600_000), events.iter(), &[], 60_000);
        assert_eq!(labels(&m), ["a, b", "c", "d"]);
        // Its time is an event's own, so a click finds that record.
        assert_eq!(m.markers[0].time_ms, start + 50_000);
    }

    #[test]
    fn the_menu_bar_keeps_the_last_five_spikes_and_alerts() {
        let mut activity = MenuBarActivity::default();
        assert!(!activity.note(&[
            mark(0, EventKind::Started, ""),
            mark(0, EventKind::Exited, "")
        ]));
        assert!(activity.recent().is_empty() && activity.attention(T0).is_none());
        assert!(activity.note(&[
            mark(1000, EventKind::Spike, "1"),
            mark(1000, EventKind::Started, ""),
            mark(2000, EventKind::Alert, "2"),
        ]));
        let more = [3, 4, 5, 6].map(|n| mark(n * 1000, EventKind::Spike, &n.to_string()));
        activity.note(&more);
        let names: Vec<&str> = activity.recent().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["6", "5", "4", "3", "2"]);
    }

    #[test]
    fn attention_fades_after_five_minutes() {
        let mut activity = MenuBarActivity::default();
        activity.note(&[mark(0, EventKind::Spike, "a")]);
        assert_eq!(activity.attention(T0 + 299_000), Some(MarkerKind::Spike));
        assert_eq!(activity.attention(T0 + 300_000), None);
    }

    #[test]
    fn an_alert_outranks_a_later_spike() {
        let mut activity = MenuBarActivity::default();
        activity.note(&[mark(0, EventKind::Alert, "a")]);
        activity.note(&[mark(200_000, EventKind::Spike, "a")]);
        assert_eq!(activity.attention(T0 + 250_000), Some(MarkerKind::Alert));
        // The alert has faded, the spike hasn't.
        assert_eq!(activity.attention(T0 + 400_000), Some(MarkerKind::Spike));
    }

    #[test]
    fn looking_clears_the_colour_but_not_the_list() {
        let mut activity = MenuBarActivity::default();
        activity.note(&[mark(0, EventKind::Alert, "a")]);
        activity.mark_seen();
        assert!(activity.attention(T0).is_none() && activity.recent().len() == 1);
        activity.note(&[mark(1000, EventKind::Spike, "a")]);
        assert_eq!(activity.attention(T0), Some(MarkerKind::Spike));
    }
}

mod pace {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn follows_who_is_looking() {
        let nobody = Audience::default();
        let background = |s| Some(SamplingPace::Background(Duration::from_secs(s)));
        let all = Audience {
            visible: true,
            hidden: true,
            panel: true,
            menu_bar: true,
            recording: true,
        };
        assert_eq!(SamplingPace::new(all), Some(SamplingPace::Live));
        for (audience, expected) in [
            (
                Audience {
                    hidden: true,
                    ..nobody
                },
                background(3),
            ),
            (
                Audience {
                    menu_bar: true,
                    ..nobody
                },
                background(3),
            ),
            (
                Audience {
                    panel: true,
                    menu_bar: true,
                    ..nobody
                },
                background(1),
            ),
            (
                Audience {
                    hidden: true,
                    recording: true,
                    ..nobody
                },
                background(1),
            ),
            (
                Audience {
                    recording: true,
                    ..nobody
                },
                background(1),
            ),
            (nobody, None),
        ] {
            assert_eq!(SamplingPace::new(audience), expected, "{audience:?}");
        }
    }

    #[test]
    fn samples_stay_on_the_grid() {
        let start = Instant::now();
        let mut schedule = TickSchedule::new(start);
        assert_eq!(schedule.due(SECOND), start + SECOND);
        schedule.ticked(start + Duration::from_millis(1200), SECOND); // a little late
        assert_eq!(schedule.due(SECOND), start + 2 * SECOND);
        // The window was covered: counted from the last sample.
        assert_eq!(schedule.due(3 * SECOND), start + 4 * SECOND);
    }

    #[test]
    fn a_new_viewer_does_not_wait() {
        let start = Instant::now();
        let mut schedule = TickSchedule::new(start);
        schedule.hurry();
        assert_eq!(schedule.due(SECOND), start + SECOND / 2); // just sampled
        // Shown 2.4 s after the last sample.
        let shown = start + Duration::from_millis(2400);
        schedule.ticked(shown, SECOND);
        assert_eq!(schedule.due(SECOND), shown + SECOND);
    }

    #[test]
    fn a_night_asleep_is_not_made_up_for() {
        let start = Instant::now();
        let mut schedule = TickSchedule::new(start);
        let morning = start + 8 * 3600 * SECOND;
        schedule.ticked(morning, SECOND);
        assert_eq!(schedule.due(SECOND), morning + SECOND);
    }
}
