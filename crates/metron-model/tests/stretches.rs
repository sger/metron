//! Long stretches of load, heat and little memory: when they count, who is
//! behind them, and that days don't cut them in two. One tick per minute.

mod common;

use common::history::{DAY, Dir, HOUR, TEN, header, ms, tick};
use common::{row, started};
use metron_model::history::{Limits, Recorder, Stretch, StretchKind, Timeline, Writer};
use metron_sampler::{GpuInfo, MemoryInfo, ProcessRow, Snapshot, Temps, ThermalState};

const MIN: u64 = 60;
const CORES: u32 = 10;

/// What a minute is like, beginning with a calm one.
struct State {
    s: Snapshot,
    thermal: ThermalState,
}

impl State {
    fn cpu(&mut self, total: f64, rows: &[(&str, f64)]) {
        self.s.cpu_total_pct = total;
        self.s.processes = rows.iter().zip(1..).map(|(r, i)| process(i, *r)).collect();
    }
}

fn process(pid: i32, (name, cpu): (&str, f64)) -> ProcessRow {
    started(pid, name, cpu, 5)
}

/// Records `minutes` minutes from `from` on; `change` gets how many have gone.
fn write(dir: &Dir, from: u64, minutes: u64, change: impl Fn(u64, &mut State)) {
    let mut recorder = Recorder::default();
    let header = header().with_cores(CORES);
    let mut writer = Writer::new(&dir.0, header, Limits::default());
    // The tick after the last one closes its minute.
    for i in 0..=minutes {
        let mut state = State {
            s: tick(from + i * MIN + 59, vec![process(1, ("idle", 1.0))]),
            thermal: ThermalState::Nominal,
        };
        state.s.interval_ms = 60_000.0;
        state.s.cpu_total_pct = 2.0;
        if i < minutes {
            change(i, &mut state);
        }
        writer.write(&recorder.ingest(&state.s, Some(state.thermal)));
    }
    assert_eq!(writer.error(), None);
}

fn found(minutes: u64, change: impl Fn(u64, &mut State)) -> Vec<Stretch> {
    let dir = Dir::new();
    write(&dir, TEN, minutes, change);
    let end = ms(TEN + minutes * MIN);
    Timeline::open(&dir.0).stretches(ms(TEN), end).unwrap()
}

/// Kind, and the minutes it began and ended after ten.
fn spans(found: &[Stretch]) -> Vec<(StretchKind, u64, u64)> {
    let minute = |time: u64| (time - ms(TEN)) / ms(MIN);
    let spans = found.iter();
    spans
        .map(|s| (s.kind, minute(s.from_ms), minute(s.to_ms)))
        .collect()
}

#[test]
fn a_calm_hour_has_nothing() {
    assert_eq!(found(60, |_, _| {}), []);
}

#[test]
fn high_cpu_counts_from_the_limit_and_from_five_minutes() {
    let build = |from: u64, to: u64, total: f64| {
        found(20, move |i, m| {
            if (from..to).contains(&i) {
                m.cpu(total, &[("rustc", 80.0), ("rustc", 60.0), ("ld", 20.0)]);
            }
        })
    };
    assert_eq!(spans(&build(3, 8, 60.0)), [(StretchKind::Cpu, 3, 8)]);
    assert_eq!(build(3, 8, 59.9), []);
    assert_eq!(build(3, 7, 90.0), []);
}

#[test]
fn a_short_pause_does_not_end_it() {
    let paused = |pause: u64| {
        found(20, move |i, m| {
            if !(6..6 + pause).contains(&i) && i < 14 {
                m.cpu(80.0, &[("rustc", 700.0)]);
            }
        })
    };
    let two = paused(2);
    assert_eq!(spans(&two), [(StretchKind::Cpu, 0, 14)]);
    // The pause isn't part of its figures.
    let s = &two[0];
    assert_eq!((s.covered_ms, s.value.unwrap().avg), (720_000, 80.0));
    assert_eq!(s.cause().unwrap().amount, 7.0 * 720.0);
    let three = [(StretchKind::Cpu, 0, 6), (StretchKind::Cpu, 9, 14)];
    assert_eq!(spans(&paused(3)), three);
}

#[test]
fn nobody_gets_the_blame_for_what_metron_cannot_read() {
    let load = |known: f64| {
        let found = found(10, move |_, m| {
            m.cpu(80.0, &[("small", known)]);
            m.s.processes.push(row(9, "kernel_task", None));
        });
        found[0].clone()
    };
    // Eight of ten cores are busy.
    assert_eq!(load(400.0).cause().unwrap().name, "small");
    assert_eq!(load(399.0).cause(), None);
}

#[test]
fn one_program_counts_after_half_an_hour() {
    let stuck = |minutes: u64, cpu: f64| {
        found(40, move |i, m| {
            if i < minutes {
                m.cpu(10.0, &[("stuck", cpu), ("other", 5.0)]);
            }
        })
    };
    let found = stuck(30, 90.0);
    assert_eq!(spans(&found), [(StretchKind::Program, 0, 30)]);
    assert_eq!(found[0].cause().unwrap().name, "stuck");
    assert_eq!(found[0].value.unwrap().avg, 90.0);
    assert_eq!(stuck(29, 90.0), []);
    assert_eq!(stuck(40, 89.0), []);
}

#[test]
fn a_program_behind_high_cpu_is_told_once() {
    let found = found(50, |_, m| {
        m.cpu(80.0, &[("rustc", 600.0), ("stuck", 100.0)]);
    });
    let names: Vec<_> = found
        .iter()
        .map(|s| (s.kind, s.cause().unwrap().name.as_str()))
        .collect();
    let expected = [(StretchKind::Cpu, "rustc"), (StretchKind::Program, "stuck")];
    assert_eq!(names, expected);
}

#[test]
fn high_gpu() {
    let render = |pct: f64| {
        found(6, move |_, m| {
            m.s.gpu = Some(GpuInfo {
                freq_mhz: None,
                active_pct: pct,
            });
            m.s.processes[0].gpu_pct = Some(pct - 10.0);
            m.s.process_gpu = common::read_over(60.0);
        })
    };
    let found = render(70.0);
    assert_eq!(spans(&found), [(StretchKind::Gpu, 0, 6)]);
    assert_eq!(found[0].cause().unwrap().amount, 0.6 * 360.0);
    assert_eq!(render(69.0), []);
}

#[test]
fn heat_counts_at_once_when_macos_reports_it() {
    let hot = |minutes: u64, celsius: f64, thermal: ThermalState| {
        let found = found(10, move |i, m| {
            let is_hot = (2..2 + minutes).contains(&i);
            m.s.temps = Some(Temps {
                cpu_c: Some(if is_hot { celsius } else { 50.0 }),
                gpu_c: None,
            });
            if is_hot {
                m.thermal = thermal;
            }
        });
        (spans(&found), found.first().is_some_and(|s| s.is_reported))
    };
    let heat = |to| vec![(StretchKind::Heat, 2, to)];
    assert_eq!(hot(1, 60.0, ThermalState::Fair), (heat(3), true));
    assert_eq!(hot(5, 90.0, ThermalState::Nominal), (heat(7), false));
    assert_eq!(hot(4, 95.0, ThermalState::Nominal), (vec![], false));
    assert_eq!(hot(5, 89.9, ThermalState::Nominal), (vec![], false));
}

#[test]
fn little_memory_names_who_holds_it_and_who_grew() {
    let press = |pct: u8| {
        found(6, move |i, m| {
            m.s.memory = Some(MemoryInfo {
                ram_total: 24 << 30,
                ram_used: 20 << 30,
                swap_total: 0,
                swap_used: 0,
                pressure_pct: Some(pct),
            });
            let holding = |pid, name, mib: u64| ProcessRow {
                footprint_bytes: Some(mib << 20),
                ..process(pid, (name, 0.0))
            };
            m.s.processes = vec![
                holding(1, "browser", 3000),
                holding(2, "leaky", 1000 + i * 1000),
                holding(3, "leaky", 1000),
                holding(4, "small", 5),
            ];
        })
    };
    let found = press(80);
    assert_eq!(spans(&found), [(StretchKind::Memory, 0, 6)]);
    let programs: Vec<_> = found[0]
        .programs
        .iter()
        .map(|p| (p.name.as_str(), p.amount, p.grown_mib))
        .collect();
    // Averages, the bigger one first.
    let expected = [
        ("leaky", 4500.0, Some(5000.0)),
        ("browser", 3000.0, Some(0.0)),
    ];
    assert_eq!(programs, expected);
    assert_eq!(press(79), []);
}

/// 23:57 to 00:04 UTC: too short on either side alone.
#[test]
fn midnight_does_not_cut_one_in_two() {
    let dir = Dir::new();
    let midnight = TEN + 14 * HOUR;
    let busy = |from: u64| {
        move |i: u64, m: &mut State| {
            if (midnight - 3 * MIN..midnight + 4 * MIN).contains(&(from + i * MIN)) {
                m.cpu(80.0, &[("rustc", 700.0)]);
            }
        }
    };
    let from = midnight - HOUR;
    write(&dir, from, 120, busy(from));
    let ask = |from: u64, to: u64| {
        let found = Timeline::open(&dir.0).stretches(ms(from), ms(to)).unwrap();
        let times = found.iter().map(|s| (s.from_ms, s.to_ms, s.covered_ms));
        times.collect::<Vec<_>>()
    };
    let whole = [(
        ms(midnight - 3 * MIN),
        ms(midnight + 4 * MIN),
        7 * MIN * 1000,
    )];
    assert_eq!(ask(from, from + 2 * HOUR), whole);
    // From either day alone, even if only a part of it can be seen.
    assert_eq!(ask(midnight, midnight + HOUR), whole);
    assert_eq!(ask(from, midnight), whole);
    assert_eq!(ask(from, midnight - 3 * MIN), []);
    assert_eq!(ask(midnight + 4 * MIN, midnight + HOUR), []);

    // The same from the hours, once both days have some.
    let later = midnight + 3 * DAY;
    write(&dir, later, 10, |_, _| {});
    let hours = dir.names();
    let hours = hours.iter().filter(|n| n.starts_with("hours-"));
    assert_eq!(hours.count(), 2);
    assert_eq!(ask(from, from + 2 * HOUR), whole);
}

#[test]
fn a_gap_ends_one() {
    let dir = Dir::new();
    let busy = |_: u64, m: &mut State| m.cpu(80.0, &[("rustc", 700.0)]);
    write(&dir, TEN, 6, busy);
    write(&dir, TEN + HOUR, 6, busy);
    let found = Timeline::open(&dir.0)
        .stretches(ms(TEN), ms(TEN + 2 * HOUR))
        .unwrap();
    let two = [(StretchKind::Cpu, 0, 6), (StretchKind::Cpu, 60, 66)];
    assert_eq!(spans(&found), two);
}
