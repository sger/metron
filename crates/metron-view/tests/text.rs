//! Search, cell texts, names in order, columns and their totals.

mod common;

use std::cmp::Ordering;
use std::collections::BTreeMap;

use common::{power, row, snapshot};
use metron_sampler::{
    CpuPowerSource, DiskInfo, FailedField, FieldSource, GpuInfo, MemoryInfo, NetworkInfo,
    ProcessRow, ProcessStatus, QosClass, Snapshot,
};
use metron_view::Filter;
use metron_view::columns::{Column, ColumnWidths, STRONGEST_SHADE, shade};
use metron_view::format;
use metron_view::list::{ProcessTotals, column_totals};
use metron_view::text::natural_cmp;

#[test]
fn names_compare_without_case_and_by_number() {
    for (a, b) in [
        ("a", "B"),
        ("item9", "item10"),
        ("item9", "item09x"),
        ("a_b", "aB"),
        ("a-b", "a_b"),
        ("z", "é"),
        ("e", "é"),
        ("a1", "aa"),
        ("0", "00a"),
        ("x12345678901234567890123", "x12345678901234567890124"),
        ("", "a"),
        ("0.9.1", "0.10.0"),
        ("0.10", "0.10.0"),
    ] {
        assert_eq!(natural_cmp(a, b), Ordering::Less, "{a} {b}");
        assert_eq!(natural_cmp(b, a), Ordering::Greater, "{b} {a}");
    }
    for (a, b) in [("A", "a"), ("item09", "item9"), ("É", "é"), ("00", "0")] {
        assert_eq!(natural_cmp(a, b), Ordering::Equal, "{a} {b}");
    }
}

mod filter {
    use super::*;

    fn renderer() -> ProcessRow {
        ProcessRow {
            user: Some("alex".into()),
            path: Some("/Applications/Orbit.app/x".into()),
            app_id: Some(1),
            footprint_bytes: Some(1500 << 20),
            gpu_pct: Some(3.0),
            ..row(2140, "Orbit Helper (Renderer)", 46.0)
        }
    }

    fn matches(filter: &str) -> bool {
        Filter::new(filter).matches(&renderer(), Some("Orbit"))
    }

    #[test]
    fn matches_name_user_or_pid_prefix() {
        let safari = ProcessRow {
            user: Some("alice".into()),
            ..row(4321, "Safari", 0.0)
        };
        let matches = |filter| Filter::new(filter).matches(&safari, None);
        assert!(["", "  ", "safa", "ALI", "43"].into_iter().all(matches));
        assert!(!matches("21")); // a pid matches by prefix only
        assert!(!matches("chrome"));
    }

    #[test]
    fn words_match_anywhere_and_all_of_them() {
        assert!(matches("orbit") && matches("RENDER") && matches("alex"));
        assert!(matches("applications") && matches("214") && !matches("140"));
        assert!(matches("renderer orbit") && !matches("renderer safari"));
        assert!(matches("\"orbit helper\"") && !matches("\"helper orbit\""));
    }

    #[test]
    fn app_and_script() {
        let python = ProcessRow {
            script: Some("train.py".into()),
            ..row(7, "python3", 0.0)
        };
        let matches_python = |filter, app| Filter::new(filter).matches(&python, app);
        assert!(matches_python("train", Some("iTerm")));
        assert!(matches_python("app:iterm", Some("iTerm")));
        assert!(!matches_python("app:python", Some("iTerm")));
        assert!(matches_python("app:python", None)); // on its own
        assert!(!matches_python("name:orbit", Some("Orbit")));
        assert!(matches("app:\"orbit\" user:alex path:/app name:render"));
    }

    #[test]
    fn figures() {
        assert!(matches("cpu:>45") && matches("cpu:>=46%") && matches("cpu:46"));
        assert!(!matches("cpu:>46"));
        assert!(matches("mem:>1g") && matches("mem:<1,5g") && !matches("mem:>1.5gb"));
        assert!(matches("mem:>1000")); // megabytes
        assert!(matches("gpu:>0") && !matches("gpu:=2"));
        // Not known is neither above nor below.
        assert!(!matches("disk:>0") && !matches("net:<1k"));
    }

    #[test]
    fn leaving_out() {
        assert!(!matches("!renderer") && matches("!safari") && matches("orbit !cpu:>90"));
        assert!(!matches("orbit !app:orbit"));
    }

    /// Half-typed conditions must not empty the list.
    #[test]
    fn unfinished() {
        for text in [
            "", "  ", "!", "cpu:", "cpu:>", "mem:>x", "mem:>1q", "app:", "\"\"",
        ] {
            assert!(Filter::new(text).is_empty() && matches(text), "{text:?}");
        }
    }

    #[test]
    fn a_colon_on_its_own_is_text() {
        let sync = row(1, "std::sync worker", 0.0);
        assert!(Filter::new("std::sync").matches(&sync, None));
    }

    #[test]
    fn letters_beyond_ascii_ignore_case() {
        let cafe = row(1, "Café Größe", 0.0);
        for (word, expected) in [("CAFÉ", true), ("größe", true), ("cafe", false)] {
            assert_eq!(Filter::new(word).matches(&cafe, None), expected, "{word}");
        }
        assert!(!Filter::new("é").matches(&row(1, "plain", 0.0), None));
    }

    #[test]
    fn what_has_to_be_read() {
        let gpu = Filter::new("gpu:>0");
        assert!(gpu.needs_gpu() && !gpu.needs_network());
        assert!(Filter::new("!net:>1k").needs_network() && !Filter::new("gpu").needs_gpu());
    }
}

mod cells {
    use super::*;

    #[test]
    fn cpu_time_matches_the_cli() {
        assert_eq!(format::cpu_time(1_230_000_000), "0:01.23");
        assert_eq!(format::cpu_time(61_500_000_000), "1:01.50");
        assert_eq!(format::cpu_time(3_725_000_000_000), "1:02:05.00");
    }

    #[test]
    fn files_are_as_large_as_in_finder() {
        let sizes = [
            (1, "1 kB"),
            (820_000, "820 kB"),
            (999_600, "1 MB"),
            (48_300_000, "48.3 MB"),
            (999_960_000, "1 GB"),
            (1_250_000_000, "1.25 GB"),
        ];
        for (bytes, text) in sizes {
            assert_eq!(format::file_size(bytes), text);
        }
    }

    #[test]
    fn bytes_use_binary_units() {
        assert_eq!(format::bytes(512), "512 B");
        assert_eq!(format::bytes(1536), "1.5 KB");
        assert_eq!(format::bytes(310 * 1024 * 1024 + 400 * 1024), "310.4 MB");
        assert_eq!(format::bytes(5000 << 40), "5000.0 TB");
        assert_eq!(format::bytes_per_s(0.2), "0");
        assert_eq!(format::bytes_per_s(2048.0), "2.0 KB/s");
    }

    #[test]
    fn power_switches_to_watts() {
        assert_eq!(format::power(0.047), "47 mW");
        assert_eq!(format::power(1.234), "1.23 W");
    }

    #[test]
    fn the_list_shows_only_stopped_and_zombie() {
        let with = |status| ProcessRow {
            status,
            ..row(1, "", 0.0)
        };
        let text = |status| format::cell(Column::Status, &with(status));
        assert_eq!(text(Some(ProcessStatus::Running)), "");
        assert_eq!(text(Some(ProcessStatus::Sleeping)), "");
        assert_eq!(text(None), "");
        assert_eq!(text(Some(ProcessStatus::Stopped)), "Paused");
        assert_eq!(text(Some(ProcessStatus::Zombie)), "Zombie");
        let tooltip = |status| format::tooltip(Column::Status, &with(status));
        assert!(tooltip(Some(ProcessStatus::Running)).is_none());
        assert!(tooltip(Some(ProcessStatus::Zombie)).is_some());
        assert_eq!(format::status(Some(ProcessStatus::Idle)), "Starting");
        assert_eq!(format::status(None), "—");
    }

    #[test]
    fn load_and_uptime_match_the_cli() {
        assert_eq!(format::load_average([3.214, 2.9, 2.55]), "3.21 2.90 2.55");
        const MINUTE: u64 = 60_000;
        assert_eq!(format::uptime(0), "0 m");
        assert_eq!(format::uptime(4 * MINUTE + 59_000), "4 m");
        assert_eq!(format::uptime((3 * 60 + 12) * MINUTE), "3 h 12 m");
        assert_eq!(format::uptime(((5 * 24 + 1) * 60 + 30) * MINUTE), "5 d 1 h");
    }

    #[test]
    fn restricted_rows_show_dashes_and_explain_why() {
        let mut r = row(1, "launchd", None);
        r.failed = vec![FailedField {
            source: FieldSource::Rusage,
            errno: 1,
        }];
        assert_eq!(format::cell(Column::Cpu, &r), "—");
        assert_eq!(format::cell(Column::CpuTime, &r), "—");
        let why = format::tooltip(Column::Name, &r).unwrap();
        assert!(why.contains("resource usage (errno 1)"), "{why}");
    }

    #[test]
    fn tier_and_qos() {
        let top = ProcessRow {
            top_tier_cpu_pct: Some(12.34),
            qos: Some(QosClass::UserInteractive),
            ..row(1, "", 0.0)
        };
        let plain = row(1, "", 0.0);
        assert_eq!(format::cell(Column::TopTier, &top), "12.3");
        assert_eq!(format::cell(Column::TopTier, &plain), "—");
        assert_eq!(format::cell(Column::Qos, &top), "Interactive");
        assert_eq!(format::cell(Column::Qos, &plain), "—");
    }

    #[test]
    fn top_tier_share_of_lifetime() {
        let mut r = row(1, "", 0.0);
        assert_eq!(format::top_tier_share(&r), None);
        (r.cpu_time_ns, r.top_tier_time_ns) = (Some(200), Some(50));
        assert_eq!(format::top_tier_share(&r), Some(0.25));
        r.cpu_time_ns = Some(0);
        assert_eq!(format::top_tier_share(&r), None);
    }

    #[test]
    fn cpu_power() {
        let mut p = power(6.72);
        p.cpu_age_ms = 2000;
        assert_eq!(format::cpu_watts(&p), "6.7 W");
        assert_eq!(format::cpu_power_note(&p), None);

        let mut p = power(12.3);
        p.cpu_source = CpuPowerSource::Estimated;
        assert_eq!(format::cpu_watts(&p), "≈12 W");
        assert!(format::cpu_power_note(&p).unwrap().contains("estimate"));

        let mut p = power(3.0);
        p.cpu_age_ms = 12_000;
        assert!(format::cpu_power_note(&p).unwrap().contains("12 s old"));

        assert_eq!(format::cpu_watts(&power(None)), "—");
        let note = format::cpu_power_note(&power(None)).unwrap();
        assert!(note.contains("frozen"));
    }

    #[test]
    fn short_rates() {
        let bytes = [0.0, 300.0, 40_000.0, 1_022_976.0, 1_500_000.0, 12e6, 3e9];
        let expected = [
            "0 KB/s", "0 KB/s", "39 KB/s", "999 KB/s", "1.4 MB/s", "11 MB/s", "2.8 GB/s",
        ];
        assert_eq!(bytes.map(format::rate), expected);
    }

    #[test]
    fn frequencies() {
        assert_eq!(format::frequency(None, Some(3.0)), "idle");
        assert_eq!(format::frequency(Some(2700), Some(41.6)), "2.7 GHz · 42%");
        assert_eq!(format::frequency(Some(2700), None), "2.7 GHz");
        assert_eq!(format::mhz(Some(4608)), "4608 MHz");
        assert_eq!(format::gigabytes(21_260_088_115), "19.8 GB");
    }

    #[test]
    fn command_lines_can_be_pasted_back() {
        let line = format::command_line(&["python3", "train.py", "--rate=0.1"]);
        assert_eq!(line, "python3 train.py --rate=0.1");
        let line = format::command_line(&["sh", "-c", "echo $HOME", "", "it's"]);
        assert_eq!(line, r"sh -c 'echo $HOME' '' 'it'\''s'");
        assert_eq!(format::command_line::<&str>(&[]), "");
    }
}

mod columns {
    use super::*;

    #[test]
    fn they_name_the_tier() {
        assert_eq!(Column::TopTier.title(Some("Super")), "Super %");
        assert_eq!(Column::TopTier.title(None), "Fast tier");
        assert_eq!(Column::Cpu.title(Some("Super")), "CPU %");
        let help = Column::TopTier.help(Some("Super")).unwrap();
        assert!(help.contains("Super cores"));
    }

    #[test]
    fn only_the_line_is_not_sortable() {
        let fixed: Vec<Column> = Column::ALL
            .into_iter()
            .filter(|c| !c.is_sortable())
            .collect();
        assert_eq!(fixed, [Column::History]);
    }

    /// The names in the settings of the Swift app.
    #[test]
    fn saved_names() {
        let saved = serde_json::to_string(&Column::ALL).unwrap();
        assert_eq!(
            saved,
            r#"["name","pid","user","status","threads","cpu","cpuAvg","history","topTier","gpu","cpuTime","footprint","neural","diskIO","network","wakeups","energy","qos","nice","demoted"]"#
        );
        let read: Vec<Column> = serde_json::from_str(&saved).unwrap();
        assert_eq!(read, Column::ALL);
        assert!(Column::ALL.is_sorted());
    }

    const SHOWN: [Column; 3] = [Column::Name, Column::Pid, Column::Cpu];

    fn widths(chosen: &[(Column, f64)]) -> ColumnWidths {
        let defaults = BTreeMap::from([
            (Column::Name, 240.0),
            (Column::Pid, 60.0),
            (Column::Cpu, 60.0),
        ]);
        ColumnWidths::new(defaults, chosen.iter().copied().collect())
    }

    fn shown(w: &ColumnWidths, available: f64) -> [f64; 3] {
        let stretch = w.stretch(&SHOWN, 5.0, available);
        SHOWN.map(|c| w.width(c, stretch))
    }

    #[test]
    fn a_wider_window_stretches_every_column_alike() {
        assert_eq!(shown(&widths(&[]), 375.0), [240.0, 60.0, 60.0]);
        assert_eq!(shown(&widths(&[]), 555.0), [360.0, 90.0, 90.0]);
        // The rest stays empty.
        assert_eq!(shown(&widths(&[]), 5000.0), [384.0, 96.0, 96.0]);
    }

    /// Name shrank for good each time the window did.
    #[test]
    fn a_narrow_window_takes_nothing_from_the_columns() {
        assert_eq!(shown(&widths(&[]), 100.0), [240.0, 60.0, 60.0]);
        assert_eq!(shown(&widths(&[]), 0.0), [240.0, 60.0, 60.0]);
    }

    /// It is saved without the stretch, so it doesn't grow at every launch.
    #[test]
    fn a_chosen_width_keeps_its_share_at_any_window_size() {
        let mut w = widths(&[]);
        let stretch = w.stretch(&SHOWN, 5.0, 555.0);
        w.choose(300.0, Column::Name, stretch);
        assert!((w.chosen()[&Column::Name] - 200.0).abs() < 0.001);
        assert_eq!(w.chosen().len(), 1);
        assert_eq!(shown(&w, 375.0)[0], 225.0); // 360 / 320
    }

    #[test]
    fn saved_nonsense_doesnt_hide_a_column() {
        let w = widths(&[(Column::Name, 2.0), (Column::Cpu, f64::NAN)]);
        assert_eq!(w.width(Column::Name, 1.0), 120.0);
        assert_eq!(w.width(Column::Cpu, 1.0), 36.0);
    }

    #[test]
    fn shades_have_a_fixed_scale() {
        let cpu = |v: f64| shade(Column::Cpu, &row(1, "", v));
        let loads = [0.0, 4.9, 5.0, 25.0, 50.0, 99.9, 100.0, 400.0, 1500.0];
        assert_eq!(loads.map(cpu), [0, 0, 1, 2, 3, 3, 4, 5, 5]);
        assert_eq!(shade(Column::Cpu, &row(1, "", None)), 0);
        assert_eq!(cpu(f64::NAN), 0);
        let memory = |bytes| {
            let r = ProcessRow {
                footprint_bytes: Some(bytes),
                ..row(1, "", 0.0)
            };
            shade(Column::Footprint, &r)
        };
        assert_eq!(memory(512 << 20), 1);
        assert_eq!(memory(64 << 30), STRONGEST_SHADE);
        let busy = ProcessRow {
            gpu_pct: Some(60.0),
            net_in_per_s: Some(900_000.0),
            disk_written_per_s: Some(20e6),
            power_w: Some(0.04),
            threads: Some(900),
            ..row(500, "", 0.0)
        };
        assert_eq!(shade(Column::Gpu, &busy), 4);
        assert_eq!(shade(Column::Network, &busy), 1);
        assert_eq!(shade(Column::DiskIo, &busy), 3);
        assert_eq!(shade(Column::Energy, &busy), 0);
        // Text and counts have no scale.
        assert_eq!(shade(Column::Pid, &busy) + shade(Column::Threads, &busy), 0);
    }
}

mod totals {
    use super::*;

    fn mac() -> Snapshot {
        let mut s = snapshot(1, vec![row(1, "", 50.0), row(2, "", 0.0)]);
        s.cpu_total_pct = 40.0;
        (s.tiers[0].load_pct, s.tiers[1].load_pct) = (50.0, 30.0);
        s.power.as_mut().unwrap().chip_w = 0.4;
        s.gpu = Some(GpuInfo {
            freq_mhz: None,
            active_pct: 12.4,
        });
        s.memory = Some(MemoryInfo {
            ram_total: 48 << 30,
            ram_used: 24 << 30,
            swap_total: 0,
            swap_used: 0,
            pressure_pct: None,
        });
        s.network = Some(NetworkInfo {
            in_per_s: 2048.0,
            out_per_s: 1024.0,
            vpn_in_per_s: 1024.0,
            vpn_out_per_s: 0.0,
        });
        s.disk = Some(DiskInfo {
            read_per_s: 0.0,
            written_per_s: 1_048_576.0,
            drives: Vec::new(),
        });
        s
    }

    fn texts(s: &Snapshot, listed: usize, found: Option<&ProcessTotals>) -> Vec<(Column, String)> {
        let totals = column_totals(s, listed, found);
        totals.into_iter().map(|(c, t)| (c, t.text)).collect()
    }

    fn expected(texts: &[(Column, &str)]) -> Vec<(Column, String)> {
        texts.iter().map(|&(c, t)| (c, t.to_owned())).collect()
    }

    #[test]
    fn the_whole_mac_in_the_columns_units() {
        let s = mac();
        assert_eq!(
            texts(&s, 2, None),
            expected(&[
                (Column::Name, "2 processes"),
                (Column::Cpu, "400%"), // of one core, like the rows: 40 % of ten cores
                (Column::TopTier, "250%"),
                (Column::Gpu, "12%"),
                (Column::Footprint, "24.0 GB"),
                (Column::DiskIo, "1.0 MB/s"),
                (Column::Network, "3.0 KB/s"),
                (Column::Energy, "400 mW"),
            ])
        );
        let totals = column_totals(&s, 2, None);
        let note = |column| totals[&column].note.as_str();
        assert!(note(Column::Cpu).starts_with("This Mac: 4.0 of 10 cores busy."));
        assert!(note(Column::TopTier).starts_with("This Mac: 2.5 of 5 Super cores busy."));
        assert!(note(Column::Footprint).contains("of 48.0 GB"));
    }

    #[test]
    fn the_count_says_what_is_listed() {
        let s = snapshot(1, (1..=30).map(|pid| row(pid, "", 0.0)).collect());
        let name = |listed| column_totals(&s, listed, None)[&Column::Name].text.clone();
        assert_eq!(name(30), "30 processes");
        assert_eq!(name(4), "4 of 30 processes");
    }

    #[test]
    fn what_is_missing_is_left_out() {
        let mut bare = snapshot(1, Vec::new());
        bare.tiers.truncate(1);
        (bare.power, bare.memory) = (None, None);
        let columns: Vec<Column> = column_totals(&bare, 0, None).into_keys().collect();
        assert_eq!(columns, [Column::Name, Column::Cpu]); // one tier alone says nothing new
    }

    #[test]
    fn a_search_shows_what_was_found() {
        let part = |cpu, gpu_pct| ProcessRow {
            footprint_bytes: Some(1 << 30),
            gpu_pct,
            ..row(1, "", cpu)
        };
        let mut found = ProcessTotals::default();
        found.add(&part(120.0, Some(3.0)));
        found.add(&part(30.4, None));
        // Not the Mac's figure where the processes have none.
        assert_eq!(
            texts(&mac(), 2, Some(&found)),
            expected(&[
                (Column::Name, "2 found"),
                (Column::Cpu, "150%"),
                (Column::Gpu, "3%"),
                (Column::Footprint, "2.0 GB"),
            ])
        );
        let totals = column_totals(&mac(), 2, Some(&found));
        assert_eq!(
            totals[&Column::Cpu].note,
            "The 2 processes found, added up."
        );
        assert!(totals[&Column::Footprint].note.contains("more than once"));
        let none = ProcessTotals::default();
        assert_eq!(
            texts(&mac(), 0, Some(&none)),
            expected(&[(Column::Name, "0 found")])
        );
    }
}
