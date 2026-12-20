//! Calls the real macOS APIs once. No sleeps and no timing assertions: this
//! only checks that each source returns sane, non-empty data on this machine.

use metron_sampler::{Sampler, TopologySource};

#[test]
fn real_sampler_returns_data() {
    let mut sampler = Sampler::new().expect("sampler starts");
    let topo = sampler.topology().clone();
    assert!(!topo.tiers.is_empty());
    assert!(topo.tiers.iter().all(|t| !t.name.is_empty()));
    assert_eq!(
        topo.tiers
            .iter()
            .map(|t| t.core_count as usize)
            .sum::<usize>(),
        topo.cpus.len()
    );
    if topo.source == TopologySource::Assumed {
        eprintln!(
            "note: topology fell back to assumed ordering: {:?}",
            topo.note
        );
    }

    let snap = sampler.tick().expect("tick succeeds");
    assert_eq!(snap.cores.len(), topo.cpus.len());
    assert!(snap.process_count > 0);

    // Our own process is always fully readable.
    let me = std::process::id() as i32;
    let row = snap
        .processes
        .iter()
        .find(|p| p.pid == me)
        .expect("own pid listed");
    assert!(!row.restricted, "own process restricted: {:?}", row.failed);
    assert_eq!(row.uid, Some(metron_sampler::current_uid()));
    assert!(row.threads.unwrap() >= 1);
    assert!(row.footprint_bytes.unwrap() > 0);

    // launchd always exists and must at least be named, restricted or not.
    let launchd = snap
        .processes
        .iter()
        .find(|p| p.pid == 1)
        .expect("pid 1 listed");
    assert_eq!(launchd.name, "launchd");
}
