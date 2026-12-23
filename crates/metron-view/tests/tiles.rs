//! Who is busiest, what the tiles say, what works, and the recorder.

mod common;

use common::{app, row, snapshot};
use std::collections::BTreeSet;

use metron_sampler::{
    BatteryInfo, BatteryState, ClusterSample, CoreSample, DiskInfo, DriveHealth, DriveInfo,
    FanInfo, GpuInfo, NetworkInfo, OpenFile, OpenFileKind, OpenFiles, ProcessRow, Snapshot,
    SourceStatus, Temps, Tier, Topology, TopologySource, UsageReading,
};
use metron_view::agent::{AgentProblem, AgentState, AgentStatus, AppLocation};
use metron_view::busiest::{BusyName, busiest_apps, busiest_names, top_processes};
use metron_view::files;
use metron_view::list::app_row_id;
use metron_view::sources::{Machine, SourceReport, SourceState, split_tier_name};
use metron_view::tiles::{
    Tile, TileKind, TileSummary, battery_is_low, battery_summary, battery_time_left, core_help,
    drive_summary,
};

mod busiest {
    use super::*;

    #[test]
    fn names_add_up() {
        let rows = [
            row(1, "rustc", 90.0),
            row(2, "rustc", 98.0),
            row(3, "ld", 120.0),
            row(4, "idle", 0.0),
            row(5, "root", None),
            row(6, "b", 5.0),
            row(7, "a", 5.0),
        ];
        let busiest = busiest_names(&rows, 3);
        let names: Vec<&str> = busiest.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["rustc", "ld", "a"]); // equal ones by name
        let rustc = BusyName {
            name: "rustc".into(),
            count: 2,
            cpu_pct: 188.0,
            pid: 2,
        };
        assert_eq!(busiest[0], rustc);
        assert_eq!(
            (busiest[0].load(), busiest[2].load()),
            ("1.9 cores".into(), "5%".into())
        );
        assert_eq!(busiest_names(&rows, 99).len(), 4);
        assert!(busiest_names(&[], 3).is_empty() && busiest_names(&rows, 0).is_empty());
    }

    #[test]
    fn apps_add_up() {
        let part = |r| ProcessRow {
            app_id: Some(7),
            ..r
        };
        let make = ProcessRow {
            path: Some("/usr/bin/make".into()),
            ..row(20, "make", 20.0)
        };
        let lost = ProcessRow {
            app_id: Some(99),
            ..row(21, "lost", 1.0)
        };
        let rows = vec![
            part(row(10, "Safari", 5.0)),
            part(row(11, "Helper", 30.0)),
            make,
            lost,
        ];
        let mut s = snapshot(1, rows);
        s.apps = vec![app(7, "Safari")];
        let apps = busiest_apps(&s, 5);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Safari", "make", "lost"]);
        assert_eq!((apps[0].cpu_pct, apps[0].count), (35.0, 2));
        assert_eq!((apps[0].pid, apps[0].row_id), (11, app_row_id(7)));
        assert_eq!(apps[1].row_id, 20);
        assert_eq!(apps[1].path.as_deref(), Some("/usr/bin/make"));
    }
}

mod tiles {
    use super::*;

    fn cluster(cluster_id: u32, tier: usize) -> ClusterSample {
        ClusterSample {
            cluster_id,
            tier,
            logical_ids: vec![0, 1, 2, 3, 4],
            load_pct: 41.6,
            freq_mhz: Some(2700),
            active_pct: Some(50.0),
            capacity_pct: Some(24.4),
        }
    }

    #[test]
    fn shares_per_tile() {
        let r = ProcessRow {
            top_tier_cpu_pct: Some(30.0),
            footprint_bytes: Some(2 << 30),
            gpu_pct: Some(12.0),
            net_in_per_s: Some(1000.0),
            net_out_per_s: Some(24.0),
            disk_read_per_s: Some(2048.0),
            disk_written_per_s: Some(0.0),
            power_w: Some(1.5),
            ..row(1, "", 50.0)
        };
        let mut s = snapshot(1, vec![r.clone(), row(2, "none", 0.0), row(3, "", None)]);
        s.clusters = vec![cluster(0, 1), cluster(2, 0)];
        let text = |tile: Tile, s: &Snapshot| tile.share_text(tile.share(&r, s).unwrap());
        assert_eq!(text(Tile::Cluster(2), &s), "30.0%");
        assert_eq!(text(Tile::Cluster(0), &s), "20.0%");
        assert_eq!(text(Tile::Gpu, &s), "12.0%");
        assert_eq!(text(Tile::Memory, &s), "2.0 GB");
        assert_eq!(text(Tile::Network, &s), "1.0 KB/s");
        assert_eq!(text(Tile::Disk, &s), "2.0 KB/s");
        assert_eq!(text(Tile::Power, &s), "1.50 W");
        s.tiers.pop(); // no split known
        assert_eq!(text(Tile::Cluster(2), &s), "50.0%");
        assert!(Tile::Gpu.needs_gpu() && !Tile::Gpu.needs_network());
        assert!(!Tile::Memory.needs_gpu() && !Tile::Memory.needs_network());
        let top = top_processes(&s.processes, 5, |r| r.cpu_pct);
        assert!(top.len() == 1 && top[0].0.pid == 1);
    }

    fn health() -> DriveHealth {
        DriveHealth {
            warning: false,
            temp_c: Some(52.0),
            used_pct: 0,
            spare_pct: 100,
            written_bytes: 18_240_000_000_000,
            media_errors: 0,
        }
    }

    fn drive(name: &str, health: Option<DriveHealth>) -> DriveInfo {
        DriveInfo {
            name: name.into(),
            internal: true,
            health,
        }
    }

    #[test]
    fn drive_health_in_one_sentence() {
        let text = |health| drive_summary(&drive("SSD", health));
        assert_eq!(
            text(Some(health())),
            "Healthy · 0% of rated life used · 18.2\u{A0}TB written"
        );
        let worn = DriveHealth {
            warning: true,
            used_pct: 104,
            written_bytes: 480_000_000_000,
            ..health()
        };
        assert_eq!(
            text(Some(worn)),
            "The drive reports a problem · 104% of rated life used · 480\u{A0}GB written"
        );
        assert_eq!(text(None), "Not reported by this drive");
    }

    fn battery(state: BatteryState, plugged_in: bool) -> BatteryInfo {
        BatteryInfo {
            charge_pct: 60.0,
            state,
            plugged_in,
            power_w: None,
            minutes_left: None,
            cycles: None,
            temp_c: None,
            max_capacity_pct: None,
        }
    }

    #[test]
    fn battery_in_one_sentence() {
        use BatteryState::{Charging, Discharging, Idle};
        let left = |state, minutes| {
            battery_time_left(&BatteryInfo {
                minutes_left: Some(minutes),
                ..battery(state, true)
            })
        };
        assert_eq!(left(Charging, 35).as_deref(), Some("35 m until full"));
        assert_eq!(left(Discharging, 161).as_deref(), Some("2 h 41 m left"));
        assert_eq!(left(Idle, 9), None);
        let weak = BatteryInfo {
            power_w: Some(-5.0),
            ..battery(Discharging, true)
        };
        assert_eq!(
            battery_summary(&weak),
            "Plugged in, but using 5.0 W from the battery"
        );
        let summary = |state, plugged| battery_summary(&battery(state, plugged));
        assert_eq!(
            summary(Discharging, true),
            "Plugged in, but using the battery"
        );
        assert_eq!(summary(Discharging, false), "On battery");
        assert_eq!(summary(Idle, true), "Plugged in, not charging");
        let at = |charge_pct, state| BatteryInfo {
            charge_pct,
            ..battery(state, true)
        };
        assert_eq!(battery_summary(&at(100.0, Idle)), "Full");
        assert!(battery_is_low(&at(9.0, Discharging)) && !battery_is_low(&at(9.0, Charging)));
    }

    #[test]
    fn details_of_a_cluster() {
        let mut s = snapshot(1, Vec::new());
        s.clusters = vec![cluster(1, 1), cluster(0, 0)];
        s.tiers[1].cluster_ids = vec![1, 2];
        s.tiers[1].max_freq_mhz = Some(4380);
        assert_eq!(Tile::Cluster(1).title(&s), "Performance 1");
        assert_eq!(Tile::Cluster(0).title(&s), "Super");
        assert_eq!(Tile::Cluster(9).title(&s), "Cores");
        let summary = TileSummary::new(Tile::Cluster(1), &s);
        assert_eq!(
            summary.spoken(),
            "42%, Frequency 2700 MHz of 4380, Capacity used 24%, Cores 5"
        );
        assert_eq!(summary.list_title, "Busiest on Performance");
        assert!(summary.note.unwrap().contains("all 5 Performance cores"));
        assert!(TileSummary::new(Tile::Cluster(0), &s).note.is_none());
        assert_eq!(TileSummary::new(Tile::Cluster(9), &s).spoken(), "");
    }

    #[test]
    fn details_of_everything_else() {
        let mut s = snapshot(1, Vec::new());
        s.gpu = Some(GpuInfo {
            freq_mhz: None,
            active_pct: 12.5,
        });
        s.temps = Some(Temps {
            cpu_c: Some(61.4),
            gpu_c: Some(55.0),
        });
        s.network = Some(NetworkInfo {
            in_per_s: 2048.0,
            out_per_s: 1024.0,
            vpn_in_per_s: 512.0,
            vpn_out_per_s: 0.0,
        });
        s.disk = Some(DiskInfo {
            read_per_s: 0.0,
            written_per_s: 1_048_576.0,
            drives: vec![drive("Inside", Some(health())), drive("Outside", None)],
        });
        s.battery = Some(BatteryInfo {
            minutes_left: Some(35),
            power_w: Some(20.0),
            ..battery(BatteryState::Charging, true)
        });
        s.fans = vec![FanInfo {
            name: "Fan 1".into(),
            rpm: 1200,
            max_rpm: Some(4900),
        }];
        let spoken = |tile| TileSummary::new(tile, &s).spoken();
        assert_eq!(
            spoken(Tile::Gpu),
            "13%, Frequency idle, Power 0.0 W, Temperature 55 °C"
        );
        assert_eq!(
            spoken(Tile::Memory),
            "0.0 GB, Pressure 40%, RAM 0.0 GB of 0.0 GB, Swap 0.0 GB of 0.0 GB"
        );
        assert_eq!(
            spoken(Tile::Network),
            "3 KB/s, Received 2.0 KB/s, Sent 1.0 KB/s, Of it by VPN 512 B/s"
        );
        assert_eq!(
            spoken(Tile::Disk),
            "1.0 MB/s, Inside: Healthy · 0% of rated life used · 18.2\u{A0}TB written, \
             Outside: Not reported by this drive, Read 0, Written 1.0 MB/s, Temperature 52 °C, \
             Spare blocks 100%, Media errors 0"
        );
        assert_eq!(
            spoken(Tile::Battery),
            "60%, Charging · 35 m until full, Charging with 20.0 W"
        );
        assert_eq!(
            spoken(Tile::Power),
            "3.0 W, CPU 0.0 W, GPU 0.0 W, Neural Engine 0.0 W, Memory 0.0 W, \
             CPU temperature 61 °C, Fan 1 1200 of 4900 rpm"
        );
    }

    #[test]
    fn which_there_are() {
        let mut s = snapshot(1, Vec::new());
        s.clusters = vec![cluster(0, 1), cluster(1, 1), cluster(2, 0)];
        let none = BTreeSet::new();
        let tiles = Tile::all(&s, &none);
        let clusters = tiles.iter().filter(|t| t.kind() == TileKind::Cores);
        let mut order = clusters.map(|&t| cluster_tier(t, &s)).collect::<Vec<_>>();
        assert!(order.is_sorted(), "the fastest first: {order:?}");
        order.dedup();
        assert_eq!(order.len(), s.tiers.len());
        assert!(tiles.contains(&Tile::Power) && !tiles.contains(&Tile::Battery));
        s.battery = Some(battery(BatteryState::Idle, true));
        assert!(Tile::all(&s, &none).contains(&Tile::Battery));
        let hidden = TileKind::ALL.into_iter().filter(|k| *k != TileKind::Disk);
        assert_eq!(Tile::all(&s, &hidden.collect()), [Tile::Disk]);
    }

    fn cluster_tier(tile: Tile, s: &Snapshot) -> usize {
        let Tile::Cluster(id) = tile else {
            panic!("{tile:?} is no cluster")
        };
        s.clusters.iter().find(|c| c.cluster_id == id).unwrap().tier
    }

    #[test]
    fn what_a_resting_pointer_reads() {
        let mut s = snapshot(1, Vec::new());
        s.clusters = vec![cluster(7, 0)];
        let (name, top) = (&s.tiers[0].name, s.tiers[0].max_freq_mhz);
        let top = top.map_or(String::new(), |m| format!(" of {m} MHz"));
        let expected = format!(
            "{name}, cluster 7: load 42%, active 50%, 2700 MHz{top}\nCapacity used: 24%. That is \
             load × frequency ÷ top frequency, so a core busy at half speed counts as half."
        );
        assert_eq!(Tile::Cluster(7).help(&s), Some(expected));
        s.fans = vec![FanInfo {
            name: "Fan 1".into(),
            rpm: 1200,
            max_rpm: Some(4900),
        }];
        let power = Tile::Power.help(&s).unwrap();
        assert!(power.starts_with("Chip ") && power.contains(" · Fan 1 1200 of 4900 rpm"));
        s.battery = Some(battery(BatteryState::Discharging, false));
        assert!(Tile::Battery.help(&s).unwrap().starts_with("On battery"));
        s.power = None;
        s.gpu = None;
        s.power_status = SourceStatus::Unavailable {
            reason: "IOReport said no".into(),
        };
        for tile in [Tile::Gpu, Tile::Power] {
            assert_eq!(tile.help(&s).as_deref(), Some("IOReport said no"));
        }
        let core = CoreSample {
            logical_id: 12,
            tier: 0,
            cluster_id: 7,
            user_pct: 40.0,
            system_pct: 1.6,
            total_pct: 41.6,
            freq_mhz: None,
            active_pct: Some(0.0),
        };
        assert_eq!(core_help(&core), "cpu12: 42% · idle · active 0%");
        let unknown = CoreSample {
            active_pct: None,
            ..core
        };
        assert_eq!(core_help(&unknown), "cpu12: 42%");
    }

    #[test]
    fn details_of_what_is_missing() {
        let mut s = snapshot(1, Vec::new());
        (s.power, s.memory) = (None, None);
        s.power_status = SourceStatus::Unavailable {
            reason: "IOReport said no".into(),
        };
        for tile in [
            Tile::Gpu,
            Tile::Memory,
            Tile::Network,
            Tile::Disk,
            Tile::Battery,
        ] {
            assert_eq!(TileSummary::new(tile, &s).spoken(), "—", "{tile:?}");
        }
        let power = TileSummary::new(Tile::Power, &s);
        assert_eq!(power.spoken(), "—, IOReport said no");
        let waiting = |s: &_| TileSummary::new(Tile::Gpu, s).waiting;
        assert_eq!(waiting(&s).as_deref(), Some("Reading…"));
        s.process_gpu = Some(UsageReading {
            status: SourceStatus::Available,
            interval_ms: Some(1000.0),
        });
        assert_eq!(waiting(&s), None);
        s.process_gpu = Some(UsageReading {
            status: SourceStatus::Unavailable {
                reason: "no".into(),
            },
            interval_ms: None,
        });
        assert_eq!(waiting(&s).as_deref(), Some("Unavailable: no"));
    }
}

mod sources {
    use super::*;

    fn topology() -> Topology {
        let tier = |index: usize, name: &str, cluster_ids: &[u32]| Tier {
            index,
            name: name.into(),
            core_count: 5,
            l2_cache_bytes: 0,
            cluster_type: None,
            cluster_ids: cluster_ids.to_vec(),
        };
        Topology {
            chip: "Test".into(),
            tiers: vec![tier(0, "Super", &[2]), tier(1, "Performance", &[0, 1])],
            cpus: Vec::new(),
            source: TopologySource::DeviceTree,
            note: None,
        }
    }

    #[test]
    fn a_report_without_names() {
        let secret = ProcessRow {
            user: Some("secret-user".into()),
            top_tier_cpu_pct: Some(1.0),
            ..row(1, "secret-process", 5.0)
        };
        let mut s = snapshot(1, vec![secret]);
        s.restricted_count = 1;
        s.disk = Some(DiskInfo {
            drives: vec![DriveInfo {
                name: "secret-drive".into(),
                internal: true,
                health: None,
            }],
            ..DiskInfo::default()
        });
        let report = SourceReport::new(&s, &topology());
        let text = report.text(Machine {
            version: "0.4.0",
            model: "Mac16,1",
            chip: "Test",
            system: "macOS 27.3",
        });
        assert!(!text.contains("secret"), "{text}");
        assert!(
            text.starts_with("Metron 0.4.0 on Mac16,1, Test, macOS 27.3\n\nProcesses: Works. ")
        );
        assert!(text.contains(
            "\nCore tiers: Works. Super: 5 cores, Performance: 5 cores in 2 clusters.\n"
        ));
        assert!(
            text.contains("\nPower: Partly. CPU power is measured. No figure for the whole Mac.\n")
        );
        assert!(text.contains("\nDrives: Partly. Traffic, but no drive health.\n"));
        assert!(text.contains("\nGPU per process: Reading…\n"));
        assert!(text.ends_with("\nBattery: Not on this Mac\n"));
        assert_eq!(split_tier_name(&topology()), Some("Super"));
    }

    #[test]
    fn without_ioreport_the_reason_is_there() {
        let mut s = snapshot(1, Vec::new());
        let line = |s: &_, name| {
            let lines = SourceReport::new(s, &topology()).lines;
            lines.into_iter().find(|l| l.name == name).unwrap()
        };
        s.power_status = SourceStatus::NotRead;
        assert_eq!(line(&s, "Power").state, SourceState::Waiting);
        s.power_status = SourceStatus::Unavailable {
            reason: "why".into(),
        };
        for name in [
            "Power",
            "Fans",
            "GPU load",
            "Temperatures",
            "Core frequency",
        ] {
            let line = line(&s, name);
            assert_eq!(
                (line.state, line.detail.as_str()),
                (SourceState::Fails, "why")
            );
        }
        assert_eq!(line(&s, "Processes").state, SourceState::Fails);
        // Metron reads it by itself.
        assert_eq!(line(&s, "Memory").state, SourceState::Works);
    }
}

mod recorder {
    use super::*;

    /// As printed by `metron agent status --json`.
    #[test]
    fn decodes_the_commands_output() {
        let status = AgentStatus::decode(
            r#"{
              "error": null, "first_record_ms": 1797843707000, "history": "/h", "history_bytes": 34601,
              "installed": true, "last_record_ms": 1797843756000, "pid": 45377,
              "program": "/Applications/Metron.app/Contents/Helpers/metron", "program_exists": true,
              "state": "recording", "version": "0.1.0"
            }"#,
        )
        .unwrap();
        assert!(status.state == AgentState::Recording && status.program_exists);
        assert_eq!(status.history_bytes, 34601);
        assert_eq!(status.first_record_ms, Some(1_797_843_707_000));
        assert_eq!(status.problem("0.1.0"), None);

        let off = AgentStatus::decode(
            r#"{"error": null, "first_record_ms": null, "history": "/h", "history_bytes": 0,
                "installed": false, "last_record_ms": null, "pid": null, "program": null,
                "program_exists": false, "state": "off", "version": null}"#,
        )
        .unwrap();
        assert!(off.state == AgentState::Off && !off.installed && off.version.is_none());
        assert_eq!(off.problem("0.1.0"), None);
    }

    #[test]
    fn problems() {
        let recording = |version: &str| AgentStatus {
            state: AgentState::Recording,
            installed: true,
            program: Some("/metron".into()),
            program_exists: true,
            version: Some(version.into()),
            error: None,
            power_error: None,
            history: "/h".into(),
            history_bytes: 0,
            first_record_ms: None,
            last_record_ms: None,
        };
        let problem = |status: AgentStatus| status.problem("0.10.0");
        assert_eq!(problem(recording("0.10.0")), None);
        assert_eq!(
            problem(recording("0.9.1")),
            Some(AgentProblem::Outdated("0.9.1".into()))
        );
        assert_eq!(problem(recording("0.11.0")), None); // a newer CLI is fine
        let gone = AgentStatus {
            program_exists: false,
            ..recording("0.10.0")
        };
        assert_eq!(problem(gone), Some(AgentProblem::ProgramMissing));
        let full = AgentStatus {
            error: Some("disk full".into()),
            ..recording("0.9.1")
        };
        assert_eq!(
            problem(full),
            Some(AgentProblem::Failing("disk full".into()))
        );
        let without_power = |version| AgentStatus {
            power_error: Some("timed out".into()),
            ..recording(version)
        };
        assert_eq!(
            problem(without_power("0.10.0")),
            Some(AgentProblem::WithoutPower("timed out".into()))
        );
        // The new version may well do better.
        assert_eq!(
            problem(without_power("0.9.1")),
            Some(AgentProblem::Outdated("0.9.1".into()))
        );
        let in_state = |state| AgentStatus {
            state,
            ..recording("0.10.0")
        };
        assert_eq!(
            problem(in_state(AgentState::Waiting)),
            Some(AgentProblem::WaitingForApproval)
        );
        assert_eq!(
            problem(in_state(AgentState::Stopped)),
            Some(AgentProblem::NotRunning)
        );
        // Started by hand in Terminal: nothing to repair.
        let by_hand = AgentStatus {
            installed: false,
            ..recording("0.10.0")
        };
        assert_eq!(problem(by_hand), None);
        assert!(!AgentProblem::Failing("disk full".into()).can_repair());
        assert!(AgentProblem::NotRunning.can_repair());
    }

    #[test]
    fn locations() {
        for (path, expected) in [
            ("/Applications/Metron.app", AppLocation::Permanent),
            ("/Users/dev/Applications/Metron.app", AppLocation::Permanent),
            ("/Volumes/Metron 0.2.0/Metron.app", AppLocation::Temporary),
            (
                "/private/var/folders/x/T/AppTranslocation/1/d/Metron.app",
                AppLocation::Temporary,
            ),
        ] {
            assert_eq!(AppLocation::of(path), expected, "{path}");
        }
    }
}

mod open_files {
    use super::*;

    fn file(path: &str, kind: OpenFileKind) -> OpenFile {
        OpenFile {
            path: path.into(),
            kind,
            writable: false,
            deleted: false,
        }
    }

    #[test]
    fn searching() {
        let open = OpenFiles {
            files: vec![
                file("/Users/dev/Notes/a.txt", OpenFileKind::File),
                file("/Users/dev/b.txt", OpenFileKind::File),
                file("/", OpenFileKind::WorkingFolder),
            ],
            ..OpenFiles::default()
        };
        let found = |search| -> Vec<&str> {
            let found = files::matching(&open, search);
            found.into_iter().map(files::name).collect()
        };
        assert_eq!(found("").len(), 3);
        assert_eq!(found("notes DEV"), ["a.txt"]);
        assert!(found("nothing").is_empty());
    }

    #[test]
    fn summary() {
        let open = OpenFiles {
            files: vec![
                file("/a", OpenFileKind::File),
                file("/b", OpenFileKind::File),
                file("/c", OpenFileKind::Folder),
                file("/d", OpenFileKind::WorkingFolder),
                file("/dev/null", OpenFileKind::Device),
            ],
            sockets: 1,
            pipes: 0,
            others: 4,
        };
        assert_eq!(
            files::summary(&open),
            "2 files · 2 folders · 1 device · 1 socket · 4 others"
        );
        assert_eq!(files::summary(&OpenFiles::default()), "Nothing is open");
    }

    #[test]
    fn rows() {
        let plain = file("/tmp/x", OpenFileKind::File);
        let written = OpenFile {
            writable: true,
            ..plain.clone()
        };
        let deleted = OpenFile {
            deleted: true,
            ..written.clone()
        };
        assert_eq!(files::note(&plain), None);
        assert_eq!(files::note(&written), Some("writes"));
        assert_eq!(files::note(&deleted), Some("deleted"));
        let folder = file("/tmp", OpenFileKind::WorkingFolder);
        assert_eq!(files::note(&folder), Some("working folder"));
        assert_eq!((files::folder(&plain), files::name(&plain)), ("/tmp", "x"));
        let root = file("/", OpenFileKind::Folder);
        assert_eq!((files::folder(&root), files::name(&root)), ("/", "/"));
    }
}
