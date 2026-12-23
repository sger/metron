//! Finished files are compressed and a finished day gets its hours, without
//! any answer changing on the way. Times come from the made-up snapshots.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::history::{DAY, Dir, HOUR, TEN, busy, header, ms, record, writer};
use metron_model::history::{
    Away, AwayKind, Figure, Recorder, Timeline, away_before, delete_history,
};
use metron_sampler::ThermalState;

const MIN: u64 = 60;
const MINUTES: &str = "minutes-2026-12-21.ndjson";
const SAMPLES: &str = "samples-2026-12-21T10.ndjson";

/// The first tick of so many minutes: each lets the recorder tidy up once.
fn pass(dir: &Dir, from: u64, minutes: u64) {
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    for i in 0..=minutes {
        writer.write(&recorder.ingest(&busy(from + i * MIN, 1.0), None));
    }
    assert_eq!(writer.error(), None);
}

fn gzip(option: &str, path: &Path) {
    let done = Command::new("/usr/bin/gzip").arg(option).arg(path).status();
    assert!(done.unwrap().success(), "{}", path.display());
}

/// Everything as 0.3.1 leaves it. That `gzip` can do this is a test too.
fn unpack(dir: &Dir) {
    for name in dir.names() {
        let path = dir.0.join(&name);
        if name.starts_with("hours-") {
            fs::remove_file(path).unwrap();
        } else if name.ends_with(".gz") {
            gzip("-d", &path);
        }
    }
}

/// Two days with a night asleep, a restart, a spike and some heat.
fn two_days(dir: &Dir) {
    for (from, to) in [
        (TEN, TEN + 3 * HOUR),
        (TEN + 3 * HOUR + 7, TEN + 5 * HOUR),
        (TEN + 21 * HOUR, TEN + 23 * HOUR + 20),
    ] {
        let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
        if let Some(last_ms) = dir.reader().info().unwrap().last_ms {
            recorder.was_away(away_before(last_ms, ms(from - 2), &[]));
        }
        for t in (from..to).step_by(2) {
            let mut s = busy(t, 20.0 + (t / 600 % 7) as f64 * 10.0);
            if t % 5000 < 2 {
                s.processes[0].cpu_pct = Some(150.0);
                s.processes[0].cpu_avg_pct = Some(2.0);
            }
            s.processes[0].footprint_bytes = Some((200 + t / 60 % 50) << 20);
            s.processes[0].disk_written_per_s = Some((t % 700) as f64 * 4096.0);
            let is_hot = (TEN + HOUR..TEN + HOUR + 300).contains(&t);
            let thermal = if is_hot {
                ThermalState::Fair
            } else {
                ThermalState::Nominal
            };
            writer.write(&recorder.ingest(&s, Some(thermal)));
        }
        assert_eq!(writer.error(), None);
    }
}

/// What the Timeline says about every length of time, as text.
fn answers(dir: &Dir) -> Vec<String> {
    let timeline = Timeline::open(&dir.0);
    let names = ["cargo".to_owned()];
    let mut all = vec![format!("{:?}", timeline.extent().unwrap())];
    let end = ms(TEN + 24 * HOUR);
    for hours in [1, 3, 24, 48, 24 * 9, 24 * 30] {
        let from = end - ms(hours * HOUR);
        all.push(format!("{:?}", timeline.view(from, end, 600).unwrap()));
        all.push(format!("{:?}", timeline.totals(from, end).unwrap()));
        let lines = timeline.process_lines(&names, Figure::Cpu, from, end, 600);
        all.push(format!("{:?}", lines.unwrap()));
        all.push(format!("{:?}", timeline.stretches(from, end).unwrap()));
    }
    let mut time = Some(0);
    let mut steps = 0;
    while let Some(now) = time {
        time = timeline.step(now, true).unwrap();
        steps += 1;
        // Not all of them: one here and there.
        if let Some(now) = time.filter(|_| steps % 97 == 0) {
            all.push(format!("{:?}", timeline.moment(now).unwrap()));
            all.push(format!("{:?}", timeline.step(now, false).unwrap()));
        }
    }
    assert!(steps > 12_000);
    all
}

#[test]
fn an_old_history_says_the_same_once_it_is_compressed() {
    let dir = Dir::new();
    two_days(&dir);
    unpack(&dir);
    let bytes = |dir: &Dir| dir.reader().info().unwrap().bytes;
    let (before, size) = (answers(&dir), bytes(&dir));

    // Far enough away that none of the answers has anything new.
    pass(&dir, TEN + 6 * DAY, 20);
    let new = "2026-12-27";
    let names = dir.names();
    let old = || names.iter().filter(|n| !n.contains(new));
    assert!(old().all(|n| n.ends_with(".ndjson.gz")), "{names:?}");
    let hours = old().filter(|n| n.starts_with("hours-"));
    assert_eq!(hours.count(), 2);
    assert!(bytes(&dir) * 5 < size);

    // Those of the new day would change where the history ends.
    for name in names.iter().filter(|n| n.contains(new)) {
        fs::remove_file(dir.0.join(name)).unwrap();
    }
    let after = answers(&dir);
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before, after);
    }
}

#[test]
fn one_file_a_minute() {
    let dir = Dir::new();
    for hour in 0..3 {
        let from = TEN + hour * HOUR;
        record(
            &mut Recorder::default(),
            &mut writer(&dir.0),
            from,
            from + 4,
        );
    }
    let packed = || dir.names().iter().filter(|n| n.ends_with(".gz")).count();
    let later = TEN + 5 * HOUR;
    let (mut recorder, mut writer) = (Recorder::default(), writer(&dir.0));
    let mut counts = Vec::new();
    for i in 0..5 {
        writer.write(&recorder.ingest(&busy(later + i * MIN, 1.0), None));
        counts.push(packed());
    }
    assert_eq!(counts, [0, 1, 2, 3, 3]);
}

/// Two records of an hour that is over, as one file.
fn finished() -> (Dir, PathBuf) {
    let dir = Dir::new();
    record(&mut Recorder::default(), &mut writer(&dir.0), TEN, TEN + 4);
    let path = dir.0.join(SAMPLES);
    (dir, path)
}

fn times(dir: &Dir) -> Vec<u64> {
    let read = dir.reader().samples(0, ms(TEN + HOUR)).unwrap();
    assert_eq!((read.damaged, read.header), (0, Some(header())));
    read.records.iter().map(|s| s.time_ms).collect()
}

fn names_of_that_hour(dir: &Dir) -> Vec<String> {
    let names = dir.names().into_iter();
    names.filter(|n| n.starts_with(SAMPLES)).collect()
}

#[test]
fn a_crash_at_any_point_loses_and_doubles_nothing() {
    let both = [ms(TEN), ms(TEN + 2)];
    let packed = [format!("{SAMPLES}.gz")];

    // While it wrote the draft.
    let (dir, _) = finished();
    fs::write(dir.0.join(format!("{SAMPLES}.gz.tmp")), "half").unwrap();
    assert_eq!(times(&dir), both);
    pass(&dir, TEN + 2 * HOUR, 1);
    assert_eq!(times(&dir), both);
    assert_eq!(names_of_that_hour(&dir), packed);

    // Between renaming the draft and deleting the original.
    let (dir, path) = finished();
    let original = fs::read(&path).unwrap();
    pass(&dir, TEN + 2 * HOUR, 1);
    let size = || fs::metadata(dir.0.join(&packed[0])).unwrap().len();
    let before = size();
    fs::write(&path, original).unwrap();
    assert_eq!(times(&dir), both);
    pass(&dir, TEN + 3 * HOUR, 1);
    assert_eq!(times(&dir), both);
    assert_eq!(names_of_that_hour(&dir), packed);
    assert_eq!(size(), before);
}

#[test]
fn records_from_before_a_clock_change_join_the_compressed_ones() {
    let (dir, _) = finished();
    pass(&dir, TEN + 2 * HOUR, 1);
    record(
        &mut Recorder::default(),
        &mut writer(&dir.0),
        TEN + 10,
        TEN + 14,
    );
    let all = [TEN, TEN + 2, TEN + 10, TEN + 12].map(ms);
    assert_eq!(names_of_that_hour(&dir).len(), 2);
    assert_eq!(times(&dir), all);
    pass(&dir, TEN + 3 * HOUR, 1);
    assert_eq!(names_of_that_hour(&dir), [format!("{SAMPLES}.gz")]);
    assert_eq!(times(&dir), all);
    // Other programs read both parts as well.
    gzip("-d", &dir.0.join(format!("{SAMPLES}.gz")));
    assert_eq!(times(&dir), all);
}

#[test]
fn new_minutes_of_an_old_day_reach_its_hours() {
    let dir = Dir::new();
    pass(&dir, TEN, 10);
    pass(&dir, TEN + 2 * DAY, 4);
    let covered = || {
        let from = ms(TEN) - ms(20 * DAY);
        let timeline = Timeline::open(&dir.0);
        timeline.totals(from, ms(TEN + DAY)).unwrap().covered_ms
    };
    assert!(dir.names().contains(&"hours-2026-12-21.ndjson.gz".into()));
    let before = covered();
    pass(&dir, TEN + HOUR, 10);
    pass(&dir, TEN + 2 * DAY + HOUR, 5);
    assert!(dir.names().contains(&format!("{MINUTES}.gz")));
    assert!(!dir.names().contains(&MINUTES.into()));
    assert!(dir.names().contains(&"hours-2026-12-21.ndjson.gz".into()));
    assert_eq!(covered(), 2 * before);
}

#[test]
fn a_damaged_file_costs_only_what_is_behind_the_damage() {
    let dir = Dir::new();
    record(
        &mut Recorder::default(),
        &mut writer(&dir.0),
        TEN,
        TEN + 3000,
    );
    pass(&dir, TEN + 2 * HOUR, 1);
    let path = dir.0.join(format!("{SAMPLES}.gz"));
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    let read = dir.reader().samples(0, ms(TEN + HOUR)).unwrap();
    assert_eq!(read.damaged, 1);
    assert!((100..1400).contains(&read.records.len()));
    // Nor does it keep the recorder from anything else.
    pass(&dir, TEN + 26 * HOUR, 6);
    assert!(dir.names().contains(&"hours-2026-12-21.ndjson.gz".into()));
}

#[test]
fn hours_made_by_other_rules_are_made_again() {
    let dir = Dir::new();
    pass(&dir, TEN, 10);
    pass(&dir, TEN + DAY, 4);
    let path = dir.0.join("hours-2026-12-21.ndjson.gz");
    let good = fs::read(&path).unwrap();
    let plain = path.with_extension("");
    gzip("-d", &path);
    let text = fs::read_to_string(&plain).unwrap();
    assert!(text.contains("\"rules\":"));
    let from = ms(TEN) - ms(20 * DAY);
    let totals = |dir: &Dir| {
        Timeline::open(&dir.0)
            .totals(from, ms(TEN + 12 * HOUR))
            .unwrap()
    };
    let right = totals(&dir);
    // Old rules, and totals that are easy to tell from the right ones.
    let old = text.replace("\"rules\":", "\"rules\":9");
    fs::write(&plain, old.replace("cargo", "wrong")).unwrap();
    gzip("-f", &plain);
    assert_eq!(totals(&dir), right);
    pass(&dir, TEN + DAY + HOUR, 5);
    assert_eq!(fs::read(&path).unwrap(), good);
}

#[test]
fn deleting_the_history_takes_every_kind_of_file() {
    let dir = Dir::new();
    pass(&dir, TEN, 10);
    pass(&dir, TEN + DAY, 4);
    fs::write(dir.0.join(format!("{MINUTES}.gz.tmp")), "half").unwrap();
    let names = dir.names();
    for kind in ["hours-", "minutes-", "samples-"] {
        assert!(names.iter().any(|n| n.starts_with(kind)), "{names:?}");
    }
    delete_history(&dir.0).unwrap();
    assert!(!dir.0.exists());
}

/// The reasons for the times without records, as minutes and hours have them.
#[test]
fn reasons_stay_with_the_record_after_them() {
    let dir = Dir::new();
    two_days(&dir);
    let night = Away {
        kind: AwayKind::Stopped,
        from_ms: ms(TEN + 5 * HOUR - 1),
        to_ms: ms(TEN + 21 * HOUR - 2),
    };
    let of = |hour: u64| {
        let at = ms(TEN + hour * HOUR);
        let samples = dir.reader().samples(at, at + 1).unwrap().records;
        let minutes = dir.reader().minutes(at, at + 1).unwrap().records;
        (samples[0].away.clone(), minutes[0].away.clone())
    };
    assert_eq!(of(21), (vec![night], vec![night]));
    assert_eq!(of(22), (vec![], vec![]));

    // After the day is over, its hours have them too.
    pass(&dir, TEN + 40 * HOUR, 60);
    let hours = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().path());
    let hours = hours.filter(|p| p.to_string_lossy().contains("hours-2026-12-22"));
    let text = |path: PathBuf| Command::new("/usr/bin/gzcat").arg(path).output().unwrap();
    let text: Vec<u8> = hours.flat_map(|p| text(p).stdout).collect();
    let text = String::from_utf8(text).unwrap();
    let written = format!(
        r#""away":[{{"why":"stopped","from":{},"to":{}}}]"#,
        night.from_ms, night.to_ms
    );
    assert_eq!(text.matches(r#""away""#).count(), 1, "{text}");
    assert!(text.contains(&written), "{text}");
}
