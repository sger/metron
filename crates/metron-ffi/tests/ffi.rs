//! The FFI records carry every field across, and the exported object works.

use metron_ffi::{Sampler, Snapshot, SourceStatus, TopologySource};
use metron_sampler as ms;
use metron_sampler::raw::{PowerReading, RawSample, RawTopologyInput};

#[derive(serde::Deserialize)]
struct Fixture {
    topology_input: RawTopologyInput,
    prev: RawSample,
    cur: RawSample,
    power: PowerReading,
}

fn fixture_snapshot() -> ms::Snapshot {
    let f: Fixture = serde_json::from_str(include_str!(
        "../../metron-sampler/tests/fixtures/m5pro_power.json"
    ))
    .unwrap();
    let topo = ms::Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    ms::build_snapshot(&topo, &f.prev, &f.cur, &f.power).unwrap()
}

#[test]
fn snapshot_converts_field_for_field() {
    let s = fixture_snapshot();
    let f: Snapshot = s.clone().into();

    assert_eq!(f.taken_at_ms, s.taken_at_ms);
    assert_eq!(f.chip, "Apple M5 Pro");
    assert_eq!(f.topology_source, TopologySource::DeviceTree);
    assert_eq!(f.power_status, SourceStatus::Available);
    assert_eq!(f.tiers.len(), 2);
    assert_eq!(f.tiers[0].name, "Super");
    assert_eq!(f.tiers[0].freq_mhz, s.tiers[0].freq_mhz);
    assert_eq!(f.clusters.len(), 3);
    assert_eq!(f.clusters[2].logical_ids, [10, 11, 12, 13, 14]);
    assert_eq!(f.clusters[0].freq_mhz, None);
    assert_eq!(f.cores.len(), 15);
    for (a, b) in f.cores.iter().zip(&s.cores) {
        assert_eq!(a.logical_id, b.logical_id);
        assert_eq!(a.tier as usize, b.tier);
        assert_eq!(a.total_pct, b.total_pct);
        assert_eq!(a.freq_mhz, b.freq_mhz);
        assert_eq!(a.active_pct, b.active_pct);
    }
    assert_eq!(
        f.power.as_ref().unwrap().chip_w,
        s.power.as_ref().unwrap().chip_w
    );
    assert_eq!(f.memory.as_ref().unwrap().pressure_pct, Some(48));
    assert_eq!(f.processes.len(), s.processes.len());
    for (a, b) in f.processes.iter().zip(&s.processes) {
        assert_eq!(a.pid, b.pid);
        assert_eq!(a.cpu_pct, b.cpu_pct);
        assert_eq!(a.cpu_avg_pct, b.cpu_avg_pct);
    }
    let launchd = f.processes.iter().find(|p| p.pid == 1).unwrap();
    assert!(launchd.restricted);
    assert_eq!(launchd.failed.len(), 4);
    assert_eq!(f.process_count as usize, s.process_count);
}

#[test]
fn unavailable_status_crosses_with_its_reason() {
    let s = ms::Snapshot {
        power_status: ms::SourceStatus::Unavailable {
            reason: "IOReport gone".into(),
        },
        ..fixture_snapshot()
    };
    let f: Snapshot = s.into();
    assert_eq!(
        f.power_status,
        SourceStatus::Unavailable {
            reason: "IOReport gone".into()
        }
    );
}

#[test]
fn exported_sampler_ticks() {
    let sampler = Sampler::new(false).expect("sampler starts");
    let topo = sampler.topology();
    let snap = sampler.tick().expect("tick");
    assert_eq!(snap.cores.len(), topo.cpus.len());
    assert!(snap.process_count > 0);
    assert!(matches!(
        snap.power_status,
        SourceStatus::Unavailable { .. }
    ));
}
