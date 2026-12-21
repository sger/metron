//! What several test modules share: recorded samples and saved output.

use std::path::Path;

use metron_sampler::raw::{PowerReading, RawClient, RawSample, RawTopologyInput};
use metron_sampler::usage::{Usage, UsageTracker};
use metron_sampler::{Snapshot, Topology, build_snapshot};

/// A field of a fixture, as whatever type is expected.
macro_rules! field {
    ($json:expr, $key:literal) => {
        serde_json::from_value($json[$key].clone()).unwrap()
    };
}

/// A recorded sample, with its own power reading or another one.
pub fn recorded(json: &str, power: Option<PowerReading>) -> (Snapshot, Topology) {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    let input: RawTopologyInput = field!(v, "topology_input");
    let prev: RawSample = field!(v, "prev");
    let cur: RawSample = field!(v, "cur");
    let power = power.unwrap_or_else(|| field!(v, "power"));
    let topo = Topology::from_input(&input, cur.cores.len()).unwrap();
    let snapshot = build_snapshot(&topo, &prev, &cur, &power).unwrap();
    (snapshot, topo)
}

/// Adds a fixture's GPU and network figures per process.
pub fn with_usage(mut s: Snapshot, json: &str) -> Snapshot {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    let last = |key: &str| -> Usage {
        let mut tracker = UsageTracker::default();
        let readings = v[key].as_array().unwrap().iter().map(|r| {
            let clients: Vec<RawClient> = field!(r, "clients");
            tracker.rates(r["taken_ns"].as_u64().unwrap(), Ok(clients))
        });
        readings.reduce(|_, now| now).unwrap()
    };
    last("gpu").apply_gpu(&mut s);
    last("network").apply_network(&mut s);
    s
}

/// Compares some output with `tests/snapshots/<name>.txt`.
/// `UPDATE_SNAPSHOTS=1 cargo test` rewrites the files.
pub fn expect_saved(name: &str, now: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name)
        .with_extension("txt");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, now).unwrap();
        return;
    }
    let saved = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n"); // git may check it out that way on Windows
    assert!(
        saved == now,
        "the output no longer matches {}. If that is intended, run \
         UPDATE_SNAPSHOTS=1 cargo test.\n--- saved\n{saved}\n--- now\n{now}",
        path.display()
    );
}

pub const POWER: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_power.json");
pub const EXTRAS: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_extras.json");
pub const QOS: &str = include_str!("../../metron-sampler/tests/fixtures/m5pro_qos.json");
