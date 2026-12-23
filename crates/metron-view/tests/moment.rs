//! One record of the history in words, and the lines through it.

use metron_model::Event;
use metron_model::event::EventKind;
use metron_model::history::{Figure, LinePoint, Mean, Minute, Moment, Sample, Totals};
use metron_view::drawn::{figure_label, value_at};
use metron_view::events::process_names;
use metron_view::moment::{MomentColumn, covered, events, figures, processes};
use serde_json::json;

fn tiers() -> Vec<String> {
    vec!["Super".into(), "Performance".into()]
}

fn sample() -> Moment {
    let sample: Sample = serde_json::from_value(json!({
        "t": 5000, "dt": 2000, "cpu": 14.2, "user": 10,
        "tiers": [{"load": 31.4, "mhz": 3900, "cap": 26}, {"load": 6}],
        "clusters": [],
        "w": {"cpu": 9.5, "est": true, "gpu": 0, "ane": 0, "ram": 0, "chip": 10.2},
        "rpm": [1200, 1350], "mem": {"used": 19_660, "swap": 0, "press": 34},
        "thermal": "nominal",
        "procs": [
            {"pid": 940, "name": "syncd", "cpu": 164, "top": 114.8, "mem": 22, "qos": "background"},
            {"pid": 160, "name": "WindowServer", "gpu": 12},
        ],
        "events": [{"kind": "spike", "pid": 940, "name": "syncd", "detail": "164% CPU"}],
    }))
    .unwrap();
    Moment::Sample(sample)
}

fn minute() -> Moment {
    let minute: Minute = serde_json::from_value(json!({
        "t": 60_000, "dt": 30_000, "cpu": {"avg": 40, "max": 80},
        "tiers": [{"load": {"avg": 70, "max": 90}}, {"load": {"avg": 20, "max": 30}}],
        "procs": [
            {"name": "idle", "s": 0, "peak": 0},
            {"name": "Quill", "s": 3, "peak": 20},
            {"name": "compiler", "s": 60, "peak": 300, "mem": {"avg": 340, "max": 400}},
        ],
    }))
    .unwrap();
    Moment::Minute(minute)
}

/// Swap, disk, network and the battery, from a sample and from a minute.
#[test]
fn a_moment_says_what_the_graphs_show() {
    let mean = |v: f64| json!({"avg": v, "max": v * 2.0});
    let sample: Sample = serde_json::from_value(json!({
        "t": 5000, "dt": 2000, "cpu": 14, "user": 10, "tiers": [], "clusters": [],
        "gpu_c": 41, "rpm": [1200], "mem": {"used": 19_660, "swap": 512},
        "net": {"in": 24_576, "out": 0}, "disk": {"r": 4096, "w": 1_048_576},
        "bat": {"pct": 46, "w": 38},
    }))
    .unwrap();
    let minute: Minute = serde_json::from_value(json!({
        "t": 60_000, "dt": 60_000, "cpu": mean(14.0), "tiers": [],
        "gpu_c": mean(41.0), "rpm": [mean(900.0), mean(1200.0)],
        "mem": mean(19_660.0), "swap": mean(512.0),
        "net_in": mean(24_576.0), "net_out": mean(0.0),
        "disk_r": mean(4096.0), "disk_w": mean(1_048_576.0),
        "bat": mean(46.0), "bat_w": {"avg": -12, "max": -3},
    }))
    .unwrap();
    for (moment, battery) in [
        (Moment::Sample(sample), "46%, charging with 38 W"),
        (Moment::Minute(minute), "46%, giving 12 W"),
    ] {
        let all = figures(&moment, &[]);
        let texts: Vec<_> = all.iter().map(|f| (&f.name[..], &f.value[..])).collect();
        let expected = [
            ("CPU", "14%"),
            ("GPU temperature", "41 °C"),
            ("Fan", "1200 rpm"),
            ("Memory used", "19.2 GB"),
            ("Swap", "0.5 GB"),
            ("Network", "24 KB/s in, 0 KB/s out"),
            ("Disk", "4 KB/s read, 1.0 MB/s written"),
            ("Battery", battery),
        ];
        assert_eq!(texts, expected);
    }
}

#[test]
fn a_sample_says_every_figure_it_has() {
    let all = figures(&sample(), &tiers());
    let texts: Vec<_> = all
        .iter()
        .map(|f| (f.name.as_str(), &f.value[..]))
        .collect();
    let expected = [
        ("CPU", "14%"),
        ("Super", "31% · 3.9 GHz · 26% of capacity"),
        ("Performance", "6%"),
        ("Chip power", "10 W"),
        ("CPU power", "9.5 W (estimated)"),
        ("Fan", "1350 rpm"),
        ("Memory used", "19.2 GB"),
        ("Memory pressure", "34%"),
        ("Thermal state", "Nominal"),
    ];
    assert_eq!(texts, expected);
    let tiers: Vec<_> = all.iter().filter_map(|f| f.tier).collect();
    assert_eq!(tiers, [0, 1]);
    let unknown = &figures(&sample(), &[])[1].name;
    assert_eq!(unknown, "Tier 1");
}

#[test]
fn a_samples_processes_are_about_cpu() {
    let all = processes(&sample());
    assert_eq!(all.len(), 1, "the other is only listed for its GPU use");
    let cells = MomentColumn::ALL.map(|c| c.cell(&all[0]));
    let expected = ["syncd", "940", "164.0", "114.8", "22.0 MB", "Background"];
    assert_eq!(cells, expected);
    let event = &events(&sample())[0];
    assert_eq!((event.time_ms, &event.name[..]), (5000, "syncd"));
    assert_eq!(MomentColumn::TopTier.title(&tiers()), "On Super");
    assert_eq!(MomentColumn::TopTier.title(&tiers()[..1]), "Fastest tier");
}

/// Only half of it was recorded, so a second counts twice.
#[test]
fn a_minute_is_an_average_of_what_was_recorded() {
    let all = processes(&minute());
    let shares: Vec<_> = all.iter().map(|p| (&p.name[..], p.cpu_pct)).collect();
    assert_eq!(shares, [("compiler", 200.), ("Quill", 10.)]);
    let cells = MomentColumn::ALL.map(|c| c.cell(&all[0]));
    assert_eq!(cells, ["compiler", "", "200.0", "", "340.0 MB", ""]);
    let first = &figures(&minute(), &tiers())[..2];
    assert_eq!((&first[0].value[..], &first[1].value[..]), ("40%", "70%"));
}

#[test]
fn totals_say_how_much_they_know() {
    let totals = |covered_ms, partial| Totals {
        covered_ms,
        partial,
        ..Totals::default()
    };
    let note = |ms, partial, is_recording| covered(&totals(ms, partial), is_recording);
    let whole = note(3_298_000, false, false);
    assert_eq!(whole.as_deref(), Some("54 m 58 s recorded"));
    let partly = note(60_000, true, false).unwrap();
    assert!(partly.ends_with("recorded · partly from the busiest processes only"));
    let recording = note(60_000, true, true).unwrap();
    assert!(recording.ends_with("recorded · busiest processes only"));
    assert_eq!(note(0, true, false), None);
}

#[test]
fn a_line_has_a_figure_only_near_its_points() {
    let point = |time_ms: u64, avg| LinePoint {
        time_ms,
        segment: 0,
        value: Mean { avg, max: 99. },
    };
    let points = [point(1000, 1.), point(3000, 3.), point(20_000, 20.)];
    let at = |time| value_at(&points, time, 1500);
    assert_eq!(at(0), Some(1.));
    assert_eq!(at(1900), Some(1.));
    assert_eq!(at(2100), Some(3.));
    assert_eq!(at(10_000), None, "a gap");
    assert_eq!(at(21_500), Some(20.));
    assert_eq!(at(21_501), None);
    assert_eq!(value_at(&[], 0, u64::MAX), None);
    assert_eq!(figure_label(Figure::Network, 2_097_152.), "2.0 MB");
    assert_eq!(figure_label(Figure::Cpu, 5.), "5%");
}

#[test]
fn only_events_about_a_process_draw_one() {
    let names = |kind, pid| {
        process_names(&Event {
            time_ms: 0,
            kind,
            pid,
            name: "cargo*".into(),
            detail: String::new(),
        })
    };
    assert_eq!(names(EventKind::Alert, None), ["cargo*"]);
    assert_eq!(names(EventKind::Started, Some(7)), ["cargo*"]);
    assert!(names(EventKind::Started, None).is_empty(), "a summary");
    assert!(names(EventKind::Frontmost, Some(7)).is_empty());
}
