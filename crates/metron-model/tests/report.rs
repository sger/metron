//! The JSON that scripts read: what is in it, and that it is documented.

use std::collections::BTreeSet;

use metron_model::Report;
use metron_sampler::raw::{PowerReading, RawClient, RawSample, RawTopologyInput};
use metron_sampler::usage::{Usage, UsageTracker};
use metron_sampler::{Topology, build_snapshot};
use serde_json::Value;

const FIXTURE: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_extras.json");
const FIELDS: &str = include_str!("report-fields.txt");
const DOCS: &str = include_str!("../../../docs/json.md");

fn report() -> String {
    let v: Value = serde_json::from_str(FIXTURE).unwrap();
    let input: RawTopologyInput = serde_json::from_value(v["topology_input"].clone()).unwrap();
    let prev: RawSample = serde_json::from_value(v["prev"].clone()).unwrap();
    let cur: RawSample = serde_json::from_value(v["cur"].clone()).unwrap();
    let power: PowerReading = serde_json::from_value(v["power"].clone()).unwrap();
    let topology = Topology::from_input(&input, cur.cores.len()).unwrap();
    let mut snapshot = build_snapshot(&topology, &prev, &cur, &power).unwrap();
    let last = |key: &str| -> Usage {
        let mut tracker = UsageTracker::default();
        let readings = v[key].as_array().unwrap().iter().map(|r| {
            let clients: Vec<RawClient> = serde_json::from_value(r["clients"].clone()).unwrap();
            tracker.rates(r["taken_ns"].as_u64().unwrap(), Ok(clients))
        });
        readings.reduce(|_, now| now).unwrap()
    };
    last("gpu").apply_gpu(&mut snapshot);
    last("network").apply_network(&mut snapshot);
    serde_json::to_string(&Report::new("1.2.3", &snapshot)).unwrap()
}

/// `tiers[].name` and so on, for every field at any depth.
fn fields(value: &Value, path: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let path = match path {
                    "" => key.clone(),
                    _ => format!("{path}.{key}"),
                };
                fields(value, &path, found);
                found.insert(path);
            }
        }
        Value::Array(items) => {
            for item in items {
                fields(item, &format!("{path}[]"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn the_versions_come_first_and_it_is_one_line() {
    let json = report();
    assert!(json.starts_with(r#"{"schema":1,"metron":"1.2.3","taken_at_ms":"#));
    assert!(!json.contains('\n'));
}

/// Scripts rely on these. A new one may be added to the list; removing or
/// renaming one needs a new schema version.
#[test]
fn no_field_goes_missing_within_a_schema_version() {
    let mut found = BTreeSet::new();
    fields(&serde_json::from_str(&report()).unwrap(), "", &mut found);
    let found = found.into_iter().collect::<Vec<_>>().join("\n");
    assert_eq!(found, FIELDS.trim_end(), "\n--- now\n{found}");
}

#[test]
fn every_field_is_documented() {
    for path in FIELDS.lines() {
        let name = path.rsplit('.').next().unwrap();
        assert!(
            DOCS.contains(&format!("`{name}`")),
            "{path} isn't in docs/json.md"
        );
    }
}
