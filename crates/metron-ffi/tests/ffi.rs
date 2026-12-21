//! The FFI records carry every field across, and the exported object works.

use metron_ffi::{
    AlertRule, BatteryState, CpuPowerSource, EventKind, Extras, LoadAverage, MetronError,
    ProcessStatus, QosClass, Sampler, Snapshot, SourceStatus, Timeline, TopologySource,
};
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
        assert_eq!(a.start_time_ms, b.start_time_ms);
    }
    let launchd = f.processes.iter().find(|p| p.pid == 1).unwrap();
    assert!(launchd.restricted);
    assert_eq!(launchd.failed.len(), 4);
    assert_eq!(f.process_count as usize, s.process_count);
}

#[test]
fn path_status_load_and_boot_time_cross() {
    let mut s = fixture_snapshot();
    s.load_avg = Some([3.21, 2.9, 2.55]);
    s.boot_time_ms = Some(1_766_000_000_000);
    s.processes[0].path = Some("/usr/bin/yes".into());
    s.processes[0].status = Some(ms::ProcessStatus::Stopped);
    s.processes[1].status = Some(ms::ProcessStatus::Zombie);
    s.processes[1].path = None;
    let f: Snapshot = s.into();
    assert_eq!(
        f.load_avg,
        Some(LoadAverage {
            one: 3.21,
            five: 2.9,
            fifteen: 2.55
        })
    );
    assert_eq!(f.boot_time_ms, Some(1_766_000_000_000));
    assert_eq!(f.processes[0].path.as_deref(), Some("/usr/bin/yes"));
    assert_eq!(f.processes[0].status, Some(ProcessStatus::Stopped));
    assert_eq!(f.processes[1].status, Some(ProcessStatus::Zombie));
    assert_eq!(f.processes[1].path, None);
}

#[test]
fn tier_qos_capacity_and_fans_cross() {
    let mut s = fixture_snapshot();
    s.tiers[0].capacity_pct = Some(21.5);
    s.tiers[0].max_freq_mhz = Some(4608);
    s.clusters[2].capacity_pct = Some(21.5);
    s.processes[0].top_tier_cpu_pct = Some(12.5);
    s.processes[0].top_tier_time_ns = Some(77);
    s.processes[0].qos = Some(ms::QosClass::Utility);
    let power = s.power.as_mut().unwrap();
    power.cpu_w = None;
    power.cpu_source = ms::CpuPowerSource::Estimated;
    power.cpu_age_ms = 4_000;
    s.fans = vec![ms::FanInfo {
        name: "fan0".into(),
        rpm: 1000,
        max_rpm: Some(4900),
    }];
    let f: Snapshot = s.into();
    assert_eq!(f.tiers[0].capacity_pct, Some(21.5));
    assert_eq!(f.tiers[0].max_freq_mhz, Some(4608));
    assert_eq!(f.clusters[2].capacity_pct, Some(21.5));
    assert_eq!(f.processes[0].top_tier_cpu_pct, Some(12.5));
    assert_eq!(f.processes[0].top_tier_time_ns, Some(77));
    assert_eq!(f.processes[0].qos, Some(QosClass::Utility));
    let power = f.power.unwrap();
    assert_eq!(power.cpu_w, None);
    assert_eq!(power.cpu_source, CpuPowerSource::Estimated);
    assert_eq!(power.cpu_age_ms, 4_000);
    assert_eq!((f.fans[0].rpm, f.fans[0].max_rpm), (1000, Some(4900)));
}

#[test]
fn network_disk_battery_apps_and_gpu_cross() {
    let f: Fixture = serde_json::from_str(include_str!(
        "../../metron-sampler/tests/fixtures/m5pro_extras.json"
    ))
    .unwrap();
    let topo = ms::Topology::from_input(&f.topology_input, f.cur.cores.len()).unwrap();
    let mut s = ms::build_snapshot(&topo, &f.prev, &f.cur, &f.power).unwrap();
    let reading = ms::UsageReading {
        status: ms::SourceStatus::Available,
        interval_ms: Some(1000.0),
    };
    s.process_gpu = Some(reading.clone());
    s.process_network = Some(ms::UsageReading {
        status: ms::SourceStatus::Unavailable {
            reason: "gone".into(),
        },
        interval_ms: None,
    });
    let p = &mut s.processes[1];
    (p.gpu_pct, p.net_in_per_s, p.net_out_per_s) = (Some(1.0), Some(2.0), Some(3.0));

    let f: Snapshot = s.clone().into();
    let (n, m) = (f.network.unwrap(), s.network.unwrap());
    assert_eq!((n.in_per_s, n.out_per_s), (m.in_per_s, m.out_per_s));
    assert_eq!(
        (n.vpn_in_per_s, n.vpn_out_per_s),
        (m.vpn_in_per_s, m.vpn_out_per_s)
    );
    let (d, m) = (f.disk.unwrap(), s.disk.unwrap());
    assert_eq!(
        (d.read_per_s, d.written_per_s),
        (m.read_per_s, m.written_per_s)
    );
    assert_eq!(d.drives.len(), 2);
    assert!(d.drives[0].internal && d.drives[1].health.is_none());
    let (h, m) = (d.drives[0].health.as_ref().unwrap(), m.drives[0].health);
    let m = m.unwrap();
    assert_eq!((h.warning, h.temp_c), (m.warning, m.temp_c));
    assert_eq!((h.used_pct, h.spare_pct), (m.used_pct, m.spare_pct));
    assert_eq!(h.written_bytes, m.written_bytes);
    let b = f.battery.unwrap();
    assert_eq!((b.charge_pct, b.state), (71.0, BatteryState::Discharging));
    assert_eq!((b.minutes_left, b.cycles), (Some(312), Some(87)));
    assert_eq!((b.temp_c, b.max_capacity_pct), (Some(30.5), Some(96.0)));
    assert_eq!(f.process_gpu.unwrap().interval_ms, Some(1000.0));
    assert!(matches!(
        f.process_network.unwrap().status,
        SourceStatus::Unavailable { reason } if reason == "gone"
    ));
    assert_eq!((f.apps[0].id, f.apps[0].name.as_str()), (900, "yes"));
    let p = &f.processes[1];
    assert_eq!((p.app_id, p.neural_bytes), (Some(900), Some(20 << 20)));
    assert_eq!(p.script.as_deref(), Some("train.py"));
    assert_eq!(
        (p.gpu_pct, p.net_in_per_s, p.net_out_per_s),
        (Some(1.0), Some(2.0), Some(3.0))
    );
}

/// They cost something, so they are read only when asked for.
#[test]
fn gpu_and_network_per_process_are_off_at_first() {
    let sampler = Sampler::new(false).expect("sampler starts");
    let s = sampler.tick().expect("tick").snapshot;
    assert!(s.process_gpu.is_none() && s.process_network.is_none());
    sampler.set_extras(Extras {
        process_gpu: true,
        process_network: false,
    });
    let s = sampler.tick().expect("tick").snapshot;
    assert!(s.process_gpu.is_some() && s.process_network.is_none());
    sampler.set_extras(Extras::default());
    let s = sampler.tick().expect("tick").snapshot;
    assert!(s.process_gpu.is_none());
}

/// The menu-bar item alone doesn't show power, but a recording has it.
#[test]
fn power_can_be_turned_off_except_while_recording() {
    let sampler = Sampler::new(true).expect("sampler starts");
    let status = || sampler.tick().expect("tick").snapshot.power_status;
    if status() != SourceStatus::Available {
        eprintln!("note: no power on this machine");
        return;
    }
    sampler.set_power(false);
    assert_eq!(status(), SourceStatus::NotRead);
    let file = std::env::temp_dir().join(format!("metron-power-{}.csv", std::process::id()));
    let path = file.to_string_lossy().into_owned();
    sampler.start_recording(path, None, 0.0).expect("starts");
    assert_eq!(status(), SourceStatus::NotRead, "covers the time before");
    assert_eq!(status(), SourceStatus::Available);
    sampler.stop_recording();
    std::fs::remove_file(file).unwrap();
    assert_eq!(status(), SourceStatus::NotRead);
}

#[test]
fn qos_times_are_read_per_process() {
    let sampler = Sampler::new(false).expect("sampler starts");
    let me = std::process::id() as i32;
    assert!(sampler.qos_times(me).is_empty(), "no tick yet");
    sampler.tick().expect("tick");
    let times = sampler.qos_times(me);
    assert_eq!(times.len(), 7);
    assert!(times.iter().any(|t| t.cpu_ns > 0));
    // launchd belongs to root.
    assert!(sampler.qos_times(1).is_empty());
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
    let snap = sampler.tick().expect("tick").snapshot;
    assert_eq!(snap.cores.len(), topo.cpus.len());
    assert!(snap.process_count > 0);
    assert!(matches!(
        snap.power_status,
        SourceStatus::Unavailable { .. }
    ));
}

/// Rules, events, alerts and insights work through the exported object, and
/// every field crosses. What counts as an event is tested in `metron-model`.
#[test]
fn alerts_and_insights_cross() {
    let sampler = Sampler::new(false).expect("sampler starts");
    let rule = |name: &str, threshold_pct| AlertRule {
        id: name.into(),
        enabled: true,
        name_match: name.into(),
        threshold_pct,
        hold_seconds: 0.0,
        notify: true,
    };
    // Every process together is at 0 % or more; none reaches the second.
    sampler.set_alert_rules(vec![rule("*", 0.0), rule("nobody", 1.0)]);
    let tick = sampler.tick().expect("tick");
    assert!(tick.events.is_empty(), "the first tick is the baseline");
    assert_eq!(tick.alerts.len(), 1);
    let alert = &tick.alerts[0];
    assert!(alert.notify);
    assert_eq!(alert.event.kind, EventKind::Alert);
    assert_eq!(alert.event.name, "*");
    assert_eq!(alert.event.time_ms, tick.snapshot.taken_at_ms);
    assert!(sampler.tick().expect("tick").alerts.is_empty());

    let insights = sampler.insights();
    assert_eq!(insights.since_ms, Some(tick.snapshot.taken_at_ms));
    assert!(!insights.rows.is_empty());
    assert!(insights.rows.is_sorted_by_key(|r| r.name.clone()));
    sampler.reset_insights();
    let empty = sampler.insights();
    assert!(empty.since_ms.is_none() && empty.rows.is_empty());
}

/// A fresh, empty directory under the system temp dir.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("metron-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn exported_sampler_records_ticks_to_csv() {
    let dir = temp_dir("rec");
    let system = dir.join("s.csv");
    let procs = dir.join("p.csv");
    let sampler = Sampler::new(false).expect("sampler starts");
    assert_eq!(sampler.recording_status(), None);
    assert_eq!(sampler.stop_recording(), None);

    sampler
        .start_recording(
            system.display().to_string(),
            Some(procs.display().to_string()),
            0.0,
        )
        .expect("recording starts");
    // A second start is refused and leaves the first one running.
    assert!(matches!(
        sampler.start_recording(system.display().to_string(), None, 0.0),
        Err(MetronError::Recording { .. })
    ));
    for _ in 0..3 {
        sampler.tick().expect("tick");
    }
    let status = sampler.recording_status().expect("recording");
    assert!(status.active);
    assert_eq!(status.rows, 3);

    let done = sampler.stop_recording().expect("summary");
    assert!(!done.active);
    assert_eq!(done.rows, 3);
    assert!(done.proc_rows > 0);
    assert!(done.seconds > 0.0);
    assert!(done.cpu_avg_pct.is_some());
    assert_eq!(done.chip_avg_w, None); // power disabled
    assert_eq!(done.error, None);
    assert_eq!(sampler.recording_status(), None);

    // Ticks after stopping write nothing.
    sampler.tick().expect("tick");
    let sys = std::fs::read_to_string(&system).unwrap();
    let lines: Vec<&str> = sys.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("t_ms,elapsed_s,interval_ms,cpu_pct,"));
    let columns = lines[0].split(',').count();
    assert!(lines[1..].iter().all(|l| l.split(',').count() == columns));
    let procs = std::fs::read_to_string(&procs).unwrap();
    assert!(procs.starts_with("t_ms,elapsed_s,pid,ppid,name,user,cpu_pct,"));
    assert_eq!(procs.lines().count() as u64, done.proc_rows + 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recording_into_a_missing_folder_fails_to_start() {
    let sampler = Sampler::new(false).expect("sampler starts");
    let err = sampler
        .start_recording("/nonexistent/metron/x.csv".into(), None, 0.0)
        .unwrap_err();
    assert!(
        err.to_string().contains("/nonexistent/metron/x.csv"),
        "{err}"
    );
    assert_eq!(sampler.recording_status(), None);
}

/// What the app does with a recording: record, open, look.
#[test]
fn a_recording_opens_in_the_timeline() {
    let dir = std::env::temp_dir().join(format!("metron-ffi-timeline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (system, procs) = (dir.join("a.csv"), dir.join("a-procs.csv"));
    let s = fixture_snapshot();
    let mut session =
        ms::record::Session::create(&system, Some(&procs), 0.0, s.taken_at_ms).unwrap();
    session.write(&s).unwrap();
    drop(session);

    let timeline = Timeline::recording(system.to_str().unwrap().into()).unwrap();
    let extent = timeline.extent().unwrap().unwrap();
    assert_eq!(extent.to_ms, s.taken_at_ms);
    let view = timeline.view(extent.from_ms, extent.to_ms, 600).unwrap();
    assert_eq!(view.tiers, ["Super", "Performance"]);
    assert_eq!(view.points.len(), 1);
    let moment = timeline.moment(s.taken_at_ms).unwrap().unwrap();
    assert!(!moment.is_minute);
    assert_eq!(moment.tiers.len(), 2);
    assert!((moment.cpu_pct - s.cpu_total_pct).abs() < 0.01);
    assert!(!moment.processes.is_empty() && moment.processes.len() <= 10);
    assert!(timeline.totals(0, u64::MAX).unwrap().partial);
    std::fs::remove_dir_all(&dir).unwrap();

    // A missing folder is an empty history; a missing file is an error.
    let none = Timeline::history(dir.to_str().unwrap().into());
    assert_eq!(none.extent().unwrap(), None);
    assert!(matches!(
        Timeline::recording(system.to_str().unwrap().into()),
        Err(MetronError::History { .. })
    ));
}
