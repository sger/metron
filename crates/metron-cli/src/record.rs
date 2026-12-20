//! `metron record`: write snapshots to CSV until stopped, for a fixed
//! duration, or for exactly as long as a wrapped command runs.

use std::fs::File;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::Args;
use metron_sampler::Sampler;
use metron_sampler::record::{ProcessCsv, SystemCsv};
use metron_sampler::{Snapshot, SourceStatus};

/// A final tick shorter than this is skipped: its rates would be noise.
const MIN_FINAL_TICK: Duration = Duration::from_millis(100);
/// How often to check whether the wrapped command has exited.
const POLL: Duration = Duration::from_millis(50);

#[derive(Args)]
pub struct RecordArgs {
    /// System CSV to write (one row per tick).
    out: PathBuf,
    /// Also write busy processes to this CSV (one row per process per tick).
    #[arg(long)]
    procs: Option<PathBuf>,
    /// Minimum CPU % for a process to be written to --procs.
    #[arg(long, default_value_t = 0.5)]
    procs_min_cpu: f64,
    /// Sampling interval in milliseconds.
    #[arg(long, default_value_t = 1000)]
    interval_ms: u64,
    /// Stop after this many seconds.
    #[arg(long)]
    duration: Option<f64>,
    /// Don't read frequency, residency, power, temperature or memory (IOReport).
    #[arg(long)]
    no_power: bool,
    /// Command to run; recording stops when it exits and its exit code is returned.
    #[arg(last = true)]
    command: Vec<String>,
}

#[derive(Default)]
struct Stats {
    rows: usize,
    proc_rows: usize,
    seconds: f64,
    cpu_pct_s: f64,
    cpu_peak: f64,
    energy_j: f64,
    chip_peak: f64,
    power_s: f64,
    temp_max: Option<f64>,
}

impl Stats {
    fn add(&mut self, s: &Snapshot) {
        let dt = s.interval_ms / 1000.0;
        self.rows += 1;
        self.seconds += dt;
        self.cpu_pct_s += s.cpu_total_pct * dt;
        self.cpu_peak = self.cpu_peak.max(s.cpu_total_pct);
        if let Some(p) = &s.power {
            self.energy_j += p.chip_w * dt;
            self.power_s += dt;
            self.chip_peak = self.chip_peak.max(p.chip_w);
        }
        if let Some(t) = s.temps.as_ref().and_then(|t| t.cpu_c) {
            self.temp_max = Some(self.temp_max.map_or(t, |m: f64| m.max(t)));
        }
    }
}

/// Run a recording session. Returns the process exit code: the wrapped
/// command's, or 0.
pub fn run(args: &RecordArgs) -> Result<i32> {
    let interval = Duration::from_millis(args.interval_ms.max(100));
    // Create the files first so a bad path fails before anything starts.
    let out =
        File::create(&args.out).with_context(|| format!("creating {}", args.out.display()))?;
    let procs_out = args
        .procs
        .as_ref()
        .map(|p| File::create(p).with_context(|| format!("creating {}", p.display())))
        .transpose()?;

    let mut sampler = if args.no_power {
        Sampler::without_power()
    } else {
        Sampler::new()
    }
    .context("starting sampler")?;
    let start_ms = now_ms();
    let started = Instant::now();
    let deadline = args
        .duration
        .map(|s| started + Duration::from_secs_f64(s.max(0.0)));

    let mut child = match args.command.split_first() {
        Some((program, rest)) => Some(
            Command::new(program)
                .args(rest)
                .spawn()
                .with_context(|| format!("starting {program}"))?,
        ),
        None => None,
    };
    let live_status = child.is_none() && io::stderr().is_terminal();
    if child.is_none() {
        let until = match args.duration {
            Some(s) => format!("for {s} s"),
            None => "until Ctrl-C".into(),
        };
        eprintln!("metron: recording to {} {until}", args.out.display());
    }

    let mut out = Some(BufWriter::new(out));
    let mut system: Option<SystemCsv<BufWriter<File>>> = None;
    let mut procs = procs_out
        .map(|f| ProcessCsv::new(BufWriter::new(f), start_ms, args.procs_min_cpu))
        .transpose()?;
    let mut stats = Stats::default();
    let mut exit: Option<ExitStatus> = None;
    let mut last_tick = Instant::now();
    // Ticks sit on a fixed grid so rows stay 1 s apart instead of drifting by
    // the time each sample takes.
    let mut next_tick = last_tick + interval;

    loop {
        let finished = wait_for_tick(next_tick, deadline, &mut child, &mut exit)?;
        if finished && last_tick.elapsed() < MIN_FINAL_TICK && stats.rows > 0 {
            break;
        }
        let snap = sampler.tick().context("sampling")?;
        last_tick = Instant::now();
        next_tick += interval;
        if next_tick <= last_tick {
            // Fell behind (machine asleep or overloaded): restart the grid.
            next_tick = last_tick + interval;
        }

        let csv = match &mut system {
            Some(csv) => csv,
            None => system.insert(SystemCsv::new(
                out.take().expect("output used once"),
                &snap,
                start_ms,
            )?),
        };
        csv.write(&snap)?;
        if let Some(p) = &mut procs {
            stats.proc_rows += p.write(&snap)?;
        }
        if stats.rows == 0
            && let SourceStatus::Unavailable { reason } = &snap.power_status
            && !args.no_power
        {
            eprintln!("metron: power/frequency unavailable ({reason}); recording load only");
        }
        stats.add(&snap);
        if live_status {
            eprint!("\r{}", status_line(&snap, &stats));
            let _ = io::stderr().flush();
        }
        if finished {
            break;
        }
    }
    if live_status {
        eprintln!();
    }

    summary(args, &stats, exit);
    Ok(exit.map_or(0, exit_code))
}

/// Sleep until `tick_at`, waking early if the command exits or the deadline
/// passes. Returns true when recording should end after this tick.
fn wait_for_tick(
    tick_at: Instant,
    deadline: Option<Instant>,
    child: &mut Option<Child>,
    exit: &mut Option<ExitStatus>,
) -> Result<bool> {
    loop {
        if let Some(c) = child
            && let Some(status) = c.try_wait()?
        {
            *exit = Some(status);
            *child = None;
            return Ok(true);
        }
        let now = Instant::now();
        if deadline.is_some_and(|d| now >= d) {
            return Ok(true);
        }
        if now >= tick_at {
            return Ok(false);
        }
        let mut until = tick_at;
        if let Some(d) = deadline {
            until = until.min(d);
        }
        let step = until.saturating_duration_since(now);
        thread::sleep(if child.is_some() {
            step.min(POLL)
        } else {
            step
        });
    }
}

fn status_line(s: &Snapshot, stats: &Stats) -> String {
    let mut line = format!(
        "rec {:6.1} s · {} rows · CPU {:5.1}%",
        stats.seconds, stats.rows, s.cpu_total_pct
    );
    if let Some(p) = &s.power {
        line.push_str(&format!(" · chip {:5.1} W", p.chip_w));
    }
    for t in &s.tiers {
        if let Some(mhz) = t.freq_mhz {
            line.push_str(&format!(" · {} {mhz} MHz", t.name));
        }
    }
    line.push_str("   ");
    line
}

fn summary(args: &RecordArgs, stats: &Stats, exit: Option<ExitStatus>) {
    let mut files = args.out.display().to_string();
    if let Some(p) = &args.procs {
        files.push_str(&format!(
            " and {} ({} process rows)",
            p.display(),
            stats.proc_rows
        ));
    }
    eprintln!(
        "metron: {} rows over {:.1} s written to {files}",
        stats.rows, stats.seconds
    );
    if stats.seconds > 0.0 {
        let mut line = format!(
            "metron: CPU avg {:.1}% (peak {:.1}%)",
            stats.cpu_pct_s / stats.seconds,
            stats.cpu_peak
        );
        if stats.power_s > 0.0 {
            line.push_str(&format!(
                " · chip avg {:.1} W (peak {:.1} W) · energy {:.1} J",
                stats.energy_j / stats.power_s,
                stats.chip_peak,
                stats.energy_j
            ));
        }
        if let Some(t) = stats.temp_max {
            line.push_str(&format!(" · CPU temp max {t:.0} °C"));
        }
        eprintln!("{line}");
    }
    if let Some(status) = exit {
        eprintln!("metron: command exited with {status}");
    }
}

/// The exit code to pass on: the command's code, or 128 + signal.
fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
