//! Compares everything this crate makes of a set of invented processes with
//! the saved results in `fixtures/expected.json`.
//!
//! The app before 0.3.0 wrote that file. After an intended change it is
//! changed by hand.

use std::collections::{BTreeSet, HashSet};
use std::fmt::Debug;
use std::sync::{Arc, LazyLock};

use metron_model::history::Figure;
use metron_sampler::{
    BatteryInfo, BatteryState, CpuPowerSource, DriveHealth, DriveInfo, PowerInfo, ProcessRow,
    Snapshot, SourceStatus, Tier, Topology, TopologySource, UsageReading,
};
use metron_view::busiest::{BusyName, busiest_apps, busiest_names, top_processes};
use metron_view::columns::{Column, Preset, shade};
use metron_view::drawn::{figure_text, figure_top};
use metron_view::list::{
    Arrangement, Layout, ProcessTotals, Query, Scope, arrange, column_totals, is_active,
};
use metron_view::sources::{Machine, SourceReport};
use metron_view::tiles::{Tile, battery_summary, drive_summary};
use metron_view::{Filter, format};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

struct Recorded {
    results: Value,
    snapshot: Arc<Snapshot>,
    exited: Vec<Arc<ProcessRow>>,
}

static RECORDED: LazyLock<Recorded> = LazyLock::new(|| {
    let results: Value =
        serde_json::from_str(include_str!("fixtures/expected.json")).expect("valid JSON");
    let mut machine = results["machine"][0].clone();
    machine["processes"] = results["rows"].clone();
    let exited: Vec<ProcessRow> = read(&results["exited"]);
    Recorded {
        snapshot: Arc::new(read(&machine)),
        exited: exited.into_iter().map(Arc::new).collect(),
        results,
    }
});

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("the recorded type")
}

fn section(name: &str) -> &'static [Value] {
    let entries = RECORDED.results[name].as_array().expect("a list");
    assert!(!entries.is_empty(), "{name} is empty");
    entries
}

#[track_caller]
fn expect<T: PartialEq + Debug + DeserializeOwned>(ours: T, expected: &Value, what: &str) {
    assert_eq!(ours, read::<T>(expected), "{what}");
}

fn query(entry: &Value) -> Query {
    Query {
        scope: read::<Scope>(&entry["scope"]),
        layout: read(&entry["layout"]),
        filter: read(&entry["filter"]),
        sort: read(&entry["sort"]),
        ascending: read(&entry["ascending"]),
        pinned: read(&entry["pinned"]),
    }
}

fn arranged(query: &Query, collapsed: &HashSet<i32>) -> Arrangement {
    arrange(&RECORDED.snapshot, &RECORDED.exited, query, collapsed)
}

/// `1(4 7(10)) 13`.
fn forest(a: &Arrangement) -> String {
    fn rows(a: &Arrangement, pids: &[i32]) -> String {
        let row = |&pid: &i32| match a.children(pid) {
            [] => pid.to_string(),
            children => format!("{pid}({})", rows(a, children)),
        };
        pids.iter().map(row).collect::<Vec<_>>().join(" ")
    }
    rows(a, a.roots())
}

fn sorted(pids: impl IntoIterator<Item = i32>) -> BTreeSet<i32> {
    pids.into_iter().collect()
}

fn cells(row: &ProcessRow) -> String {
    Column::ALL.map(|c| format::cell(c, row)).join("|")
}

#[test]
fn lists() {
    for entry in section("lists") {
        let query = query(entry);
        let collapsed: HashSet<i32> = read(&entry["collapsed"]);
        let a = arranged(&query, &collapsed);
        let what = format!("{query:?}, closed: {collapsed:?}");

        let filter = Filter::new(&query.filter);
        let needs = [filter.needs_gpu(), filter.needs_network()];
        expect(needs, &entry["needs"], &what);
        expect(forest(&a), &entry["forest"], &what);
        let context = sorted(a.shape.context.iter().copied());
        expect(context, &entry["context"], &what);
        expect(sorted(a.exited().iter().copied()), &entry["exited"], &what);
        expect(a.matched_count(), &entry["found"], &what);
        let matched = a.matched().map(|m: &ProcessTotals| {
            json!([m.count, m.cpu_pct, m.footprint_bytes, m.gpu_pct, m.power_w])
        });
        assert_eq!(json!(matched), entry["matched"], "{what}");

        // Pids of apps are only known from the snapshot.
        let apps = RECORDED.snapshot.apps.iter();
        let whole_apps = apps
            .map(|app| metron_view::list::app_row_id(app.id))
            .filter(|&id| a.group(id).is_some_and(|g| g.is_whole));
        expect(sorted(whole_apps), &entry["whole"], &what);
        titles(&a, &entry["titles"], &what);
    }
}

fn titles(a: &Arrangement, expected: &Value, what: &str) {
    for row in expected.as_array().into_iter().flatten() {
        let pid: i32 = read(&row[0]);
        let (title, shown) = (a.title(pid), a.shown(pid).expect("a row"));
        let ours = json!([
            pid,
            title.name,
            title.badge,
            title.detail,
            title.is_paused,
            title.spoken,
            a.totals_note(pid),
            shown.restricted,
            a.processes(pid).len(),
            cells(shown),
            a.history_names(pid),
        ]);
        assert_eq!(&ours, row, "{what}");
    }
}

#[test]
fn the_next_tick() {
    let mut next = Snapshot::clone(&RECORDED.snapshot);
    next.processes.retain(|r| r.pid % 7 != 3);
    for row in &mut next.processes {
        row.cpu_pct = row.threads.map(f64::from);
    }
    let next = Arc::new(next);
    for entry in section("later") {
        let query = Query {
            layout: read::<Layout>(&entry["layout"]),
            ..Query::default()
        };
        let none = HashSet::new();
        let old = arranged(&query, &none);
        let new = arrange(&next, &[], &query, &none);
        let kept = new.clone().keeping_order(&old);
        expect(forest(&kept), &entry["kept"], "kept");
        expect(
            sorted(kept.exited().iter().copied()),
            &entry["exited"],
            "exited",
        );
        expect(forest(&new.holding_order(&old)), &entry["held"], "held");
    }
}

#[test]
fn cells_and_their_tooltips() {
    let running = RECORDED.snapshot.processes.iter();
    let rows: Vec<&ProcessRow> = running
        .chain(RECORDED.exited.iter().map(Arc::as_ref))
        .collect();
    assert_eq!(rows.len(), section("cells").len());
    for (row, expected) in rows.into_iter().zip(section("cells")) {
        let shades = Column::ALL.map(|c| shade(c, row).to_string()).concat();
        let tooltips = Column::ALL.iter().filter_map(|&c| format::tooltip(c, row));
        let share = format::top_tier_share(row).map(|s| format::percent(s * 100.0));
        let ours = json!([
            cells(row),
            shades,
            tooltips.collect::<Vec<_>>(),
            format::status(row.status),
            is_active(row),
            share,
        ]);
        assert_eq!(&ours, expected, "{row:?}");
    }
}

#[test]
fn columns_and_presets() {
    assert_eq!(section("columns").len(), Column::ALL.len());
    for (column, expected) in Column::ALL.into_iter().zip(section("columns")) {
        let ours = json!([
            column,
            column.title(None),
            column.title(Some("Super")),
            column.help(None),
            column.help(Some("Super")),
            column.is_sortable(),
            column.default_ascending(),
            column.is_numeric(),
        ]);
        assert_eq!(&ours, expected);
    }
    for (preset, expected) in Preset::ALL.into_iter().zip(section("presets")) {
        let mut ours = vec![json!(preset.title())];
        ours.extend(preset.columns().iter().map(|c| json!(c)));
        assert_eq!(&json!(ours), expected);
    }
}

#[test]
fn totals_above_the_columns() {
    let s = &RECORDED.snapshot;
    let mut ours = vec![
        column_totals(s, s.processes.len(), None),
        column_totals(s, 7, None),
    ];
    for filter in ["orbit", "cpu:>50", "nothing at all"] {
        let query = Query {
            filter: filter.to_owned(),
            ..Query::default()
        };
        let a = arranged(&query, &HashSet::new());
        ours.push(column_totals(s, a.matched_count(), a.matched()));
    }
    assert_eq!(ours.len(), section("totals").len());
    for (ours, expected) in ours.iter().zip(section("totals")) {
        let ours: Vec<Value> = ours
            .iter()
            .map(|(column, total)| json!([column, total.text, total.note]))
            .collect();
        assert_eq!(&json!(ours), expected);
    }
}

#[test]
fn tiles_and_who_is_busiest() {
    let s = &RECORDED.snapshot;
    let tiles = [
        Tile::Cluster(0),
        Tile::Cluster(1),
        Tile::Cluster(2),
        Tile::Gpu,
        Tile::Memory,
        Tile::Network,
        Tile::Disk,
        Tile::Battery,
        Tile::Power,
    ];
    assert_eq!(tiles.len(), section("tiles").len());
    for (tile, expected) in tiles.into_iter().zip(section("tiles")) {
        let top = top_processes(&s.processes, 12, |r| tile.share(r, s));
        let ours: Vec<String> = top
            .iter()
            .map(|(row, share)| format!("{} {}", row.pid, tile.share_text(*share)))
            .collect();
        expect(ours, expected, &format!("{tile:?}"));
    }

    let names: Vec<String> = busiest_names(&s.processes, 12)
        .iter()
        .map(|n| format!("{}|{}|{}|{}", n.name, n.count, n.pid, n.load()))
        .collect();
    expect(names, &section("busiest")[0], "names");
    let apps: Vec<String> = busiest_apps(s, 12)
        .iter()
        .map(|a| {
            let (path, cpu) = (a.path.as_deref().unwrap_or(""), format::percent(a.cpu_pct));
            format!("{}|{path}|{}|{}|{}|{cpu}", a.name, a.count, a.pid, a.row_id)
        })
        .collect();
    expect(apps, &section("busiest")[1], "apps");
}

#[test]
fn what_works() {
    let tier = |index: usize, name: &str, core_count, cluster_ids: &[u32]| Tier {
        index,
        name: name.to_owned(),
        core_count,
        l2_cache_bytes: 0,
        cluster_type: None,
        cluster_ids: cluster_ids.to_vec(),
    };
    let topology = Topology {
        chip: "Test".to_owned(),
        tiers: vec![
            tier(0, "Super", 5, &[2]),
            tier(1, "Performance", 10, &[0, 1]),
        ],
        cpus: Vec::new(),
        source: TopologySource::Assumed,
        note: None,
    };
    let unavailable = |reason: &str| SourceStatus::Unavailable {
        reason: reason.to_owned(),
    };
    let machine = Snapshot::clone(&RECORDED.snapshot);
    let refused = Snapshot {
        power_status: unavailable("IOReport said no"),
        process_gpu: Some(UsageReading {
            status: unavailable("no such service"),
            interval_ms: None,
        }),
        disk: None,
        network: None,
        process_network: None,
        ..machine.clone()
    };
    let off = Snapshot {
        power_status: SourceStatus::NotRead,
        ..machine.clone()
    };
    let mut partly = Snapshot {
        fans: Vec::new(),
        battery: None,
        ..machine.clone()
    };
    partly.power.as_mut().unwrap().cpu_w = None;
    partly.temps.as_mut().unwrap().gpu_c = None;
    partly.memory.as_mut().unwrap().pressure_pct = None;
    partly.tiers.truncate(1);

    let machine_text = Machine {
        version: "1.2",
        model: "Mac1,1",
        chip: "Chip",
        system: "macOS 27.0",
    };
    let snapshots = [machine, refused, off, partly];
    assert_eq!(snapshots.len(), section("sources").len());
    for (s, expected) in snapshots.iter().zip(section("sources")) {
        let ours = SourceReport::new(s, &topology).text(machine_text);
        expect(ours, expected, "sources");
    }
}

#[test]
fn formats() {
    for probe in section("formats") {
        let name: String = read(&probe["name"]);
        let format: fn(f64) -> String = match name.as_str() {
            "percent" => format::percent,
            "power" => format::power,
            "bytes_per_s" => format::bytes_per_s,
            "rate" => format::rate,
            "bytes" => |v| format::bytes(v as u64),
            "cpu_time" => |v| format::cpu_time(v as u64),
            "uptime" => |v| format::uptime(v as u64),
            "duration" => |v| metron_model::event::duration(v as u64),
            "load" => |v| {
                let name = BusyName {
                    name: String::new(),
                    count: 1,
                    cpu_pct: v,
                    pid: 1,
                };
                name.load()
            },
            "cpu_figure" => |v| figure_text(Figure::Cpu, v),
            "network_figure" => |v| figure_text(Figure::Network, v),
            "cpu_top" => |v| figure_top(Figure::Cpu, v).to_string(),
            "network_top" => |v| figure_top(Figure::Network, v).to_string(),
            "load_average" => |v| format::load_average([v, 0.005, 0.015]),
            "cpu_watts" => |v| {
                format::cpu_watts(&PowerInfo {
                    cpu_w: Some(v),
                    cpu_source: CpuPowerSource::Estimated,
                    cpu_age_ms: 0,
                    gpu_w: 0.0,
                    ane_w: 0.0,
                    ram_w: 0.0,
                    chip_w: 0.0,
                    system_w: None,
                })
            },
            "drive" => |v| {
                drive_summary(&DriveInfo {
                    name: String::new(),
                    internal: true,
                    health: Some(DriveHealth {
                        warning: false,
                        temp_c: None,
                        used_pct: 1,
                        spare_pct: 100,
                        written_bytes: (v * 1000.0) as u64,
                        media_errors: 0,
                    }),
                })
            },
            "battery" => |v| {
                battery_summary(&BatteryInfo {
                    charge_pct: 5.0,
                    state: BatteryState::Discharging,
                    plugged_in: true,
                    power_w: Some(-v),
                    minutes_left: None,
                    cycles: None,
                    temp_c: None,
                    max_capacity_pct: None,
                })
            },
            other => panic!("no such format: {other}"),
        };
        let values: Vec<f64> = read(&probe["in"]);
        let texts: Vec<String> = read(&probe["out"]);
        assert_eq!(values.len(), texts.len());
        for (value, text) in values.into_iter().zip(texts) {
            // Only the way a big number is written differs: "1e+16".
            if name.ends_with("_top") {
                assert_eq!(
                    format(value).parse::<f64>(),
                    text.parse(),
                    "{name} of {value}"
                );
                continue;
            }
            assert_eq!(format(value), text, "{name} of {value}");
        }
    }
}
