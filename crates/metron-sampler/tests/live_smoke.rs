//! Calls the real macOS APIs once. No sleeps and no timing assertions: this
//! only checks that each source returns sane, non-empty data on this machine.

use metron_sampler::{Extras, Sampler, SourceStatus, TopologySource};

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
    assert!(row.path.as_deref().is_some_and(|p| p.starts_with('/')));
    assert!(row.status.is_some());
    assert!(snap.load_avg.is_some());
    assert!(snap.boot_time_ms.is_some_and(|b| b < snap.taken_at_ms));

    // launchd always exists and must at least be named, restricted or not.
    let launchd = snap
        .processes
        .iter()
        .find(|p| p.pid == 1)
        .expect("pid 1 listed");
    assert_eq!(launchd.name, "launchd");
    assert_eq!(launchd.path.as_deref(), Some("/sbin/launchd"));

    // Every cluster in the topology appears once.
    let mut clusters: Vec<u32> = topo.cpus.iter().map(|c| c.cluster_id).collect();
    clusters.sort_unstable();
    clusters.dedup();
    assert_eq!(snap.clusters.len(), clusters.len());

    // IOReport may legitimately be unavailable; if it is, nothing else breaks.
    match &snap.power_status {
        SourceStatus::Available => {
            let p = snap.power.as_ref().expect("power present when available");
            assert!(p.cpu_w.is_none_or(|w| w >= 0.0) && p.chip_w >= 0.0);
            assert!(snap.memory.as_ref().is_some_and(|m| m.ram_total > 0));
        }
        SourceStatus::Unavailable { reason } => {
            eprintln!("note: power unavailable: {reason}");
            assert!(snap.power.is_none());
        }
    }
}

#[test]
fn sampler_without_power_still_samples() {
    let mut sampler = Sampler::without_power().expect("sampler starts");
    let snap = sampler.tick().expect("tick succeeds");
    assert!(snap.power.is_none());
    assert!(!snap.cores.is_empty());
}

/// The undocumented sources may break with any macOS update. Then they say so.
#[test]
fn network_drives_and_usage_per_process() {
    let mut sampler = Sampler::without_power().expect("sampler starts");
    sampler.set_extras(Extras::ALL);
    let first = sampler.tick().expect("tick succeeds");
    assert!(first.network.is_some());
    assert!(!first.disk.expect("drives").drives.is_empty());
    let snap = sampler.tick().expect("tick succeeds");
    for (what, reading) in [("GPU", snap.process_gpu), ("network", snap.process_network)] {
        match reading.expect("asked for").status {
            SourceStatus::Available => {}
            SourceStatus::Unavailable { reason } => {
                eprintln!("note: {what} per process unavailable: {reason}");
            }
        }
    }
    let gpu = snap.processes.iter().filter_map(|p| p.gpu_pct);
    assert!(gpu.sum::<f64>() < 200.0);
}

#[test]
fn command_line_of_our_own_process_only() {
    let me = std::process::id() as i32;
    let snap = Sampler::without_power().unwrap().tick().unwrap();
    let start = |pid| {
        let row = snap.processes.iter().find(|p| p.pid == pid).unwrap();
        row.start_time_ms
    };
    let started = start(me).expect("own start time");
    let args = metron_sampler::command_line(me, started).expect("own command line");
    assert_eq!(args, std::env::args().collect::<Vec<_>>());
    // Somebody else had this PID before, or it is root's.
    assert_eq!(metron_sampler::command_line(me, started - 1), None);
    assert_eq!(metron_sampler::command_line(1, 0), None);
}

#[test]
fn open_files_of_our_own_process_only() {
    use metron_sampler::{OpenFileKind, open_files};

    let folder = std::env::temp_dir().join(format!("metron-open-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    // macOS answers with real paths, without the link from /var.
    let folder = folder.canonicalize().unwrap();
    let written = std::fs::File::create(folder.join("written")).unwrap();
    let read = std::fs::File::open(folder.join("written")).unwrap();
    let deleted = std::fs::File::create(folder.join("deleted")).unwrap();
    std::fs::remove_file(folder.join("deleted")).unwrap();
    let opened = std::fs::File::open(&folder).unwrap();
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();

    let me = std::process::id() as i32;
    let snap = Sampler::without_power().unwrap().tick().unwrap();
    let row = snap.processes.iter().find(|p| p.pid == me).unwrap();
    let started = row.start_time_ms.unwrap();
    let open = open_files(me, started).expect("own files");
    let find = |path: &std::path::Path| {
        let file = open.files.iter().find(|f| f.path == path.to_str().unwrap());
        file.map(|f| (f.kind, f.writable, f.deleted))
    };
    assert_eq!(
        find(&folder.join("written")),
        Some((OpenFileKind::File, true, false))
    );
    assert_eq!(find(&folder), Some((OpenFileKind::Folder, false, false)));
    assert_eq!(
        find(&folder.join("deleted")),
        Some((OpenFileKind::File, true, true))
    );
    let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(find(&cwd).unwrap().0, OpenFileKind::WorkingFolder);
    assert!(open.sockets >= 1);
    drop((written, read, deleted, opened, socket));
    std::fs::remove_dir_all(&folder).unwrap();

    assert_eq!(open_files(me, started - 1), None);
    assert_eq!(open_files(1, 0), None);
}

/// A program that asked for the background, as `taskpolicy -b` starts it.
#[test]
fn background_processes_are_marked() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let script = "echo ready; read _";
    let mut children = [
        Command::new("/usr/sbin/taskpolicy")
            .args(["-b", "/bin/sh", "-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("taskpolicy starts"),
        Command::new("/bin/sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("sh starts"),
    ];
    for child in &mut children {
        let mut line = String::new();
        BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line, "ready\n");
    }
    let snap = Sampler::without_power().unwrap().tick().unwrap();
    let demoted = children.each_ref().map(|child| {
        let row = snap.processes.iter().find(|p| p.pid == child.id() as i32);
        row.expect("child listed").demoted
    });
    for mut child in children {
        drop(child.stdin.take()); // `read` ends, and the shell with it
        child.wait().unwrap();
    }
    assert_eq!(demoted, [Some(true), Some(false)]);
}
