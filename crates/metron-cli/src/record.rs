//! `metron record`: write snapshots to CSV until stopped, for a fixed
//! duration, or for exactly as long as a wrapped command runs.

use std::io::{self, IsTerminal, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::Args;
use metron_sampler::record::{Session, Summary};
use metron_sampler::{Extras, Sampler, Snapshot, SourceStatus};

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

/// Run a recording session. Returns the process exit code: the wrapped
/// command's, or 0.
pub fn run(args: &RecordArgs) -> Result<i32> {
    let interval = Duration::from_millis(args.interval_ms.max(100));
    let mut sampler = if args.no_power {
        Sampler::without_power()
    } else {
        Sampler::new()
    }
    .context("starting sampler")?;
    if args.procs.is_some() {
        sampler.set_extras(Extras::ALL);
    }
    let start_ms = now_ms();
    // Create the files before anything runs, so a bad path fails first.
    let mut session = Session::create(
        &args.out,
        args.procs.as_deref(),
        args.procs_min_cpu,
        start_ms,
    )?;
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

    let mut exit: Option<ExitStatus> = None;
    let mut last_tick = Instant::now();
    // Ticks sit on a fixed grid so rows stay 1 s apart instead of drifting by
    // the time each sample takes.
    let mut next_tick = last_tick + interval;

    loop {
        let finished = wait_for_tick(next_tick, deadline, &mut child, &mut exit)?;
        if finished && last_tick.elapsed() < MIN_FINAL_TICK && session.summary().rows > 0 {
            break;
        }
        let snap = sampler.tick().context("sampling")?;
        last_tick = Instant::now();
        next_tick += interval;
        if next_tick <= last_tick {
            // Fell behind (machine asleep or overloaded): restart the grid.
            next_tick = last_tick + interval;
        }

        let first = session.summary().rows == 0;
        session.write(&snap).context("writing CSV")?;
        if first
            && let SourceStatus::Unavailable { reason } = &snap.power_status
            && !args.no_power
        {
            eprintln!("metron: power/frequency unavailable ({reason}); recording load only");
        }
        if live_status {
            eprint!("\r{}", status_line(&snap, &session.summary()));
            let _ = io::stderr().flush();
        }
        if finished {
            break;
        }
    }
    if live_status {
        eprintln!();
    }

    summary(args, &session.summary(), exit);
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

fn status_line(s: &Snapshot, stats: &Summary) -> String {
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

fn summary(args: &RecordArgs, stats: &Summary, exit: Option<ExitStatus>) {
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
    if let (Some(avg), Some(peak)) = (stats.cpu_avg_pct, stats.cpu_peak_pct) {
        let mut line = format!("metron: CPU avg {avg:.1}% (peak {peak:.1}%)");
        if let (Some(avg), Some(peak), Some(j)) =
            (stats.chip_avg_w, stats.chip_peak_w, stats.energy_j)
        {
            line.push_str(&format!(
                " · chip avg {avg:.1} W (peak {peak:.1} W) · energy {j:.1} J"
            ));
        }
        if let Some(t) = stats.cpu_temp_max_c {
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
