//! `metron`: a read-only `top` for Apple Silicon.

mod agent;
mod launchd;
mod metrics;
mod probe;
mod record;
mod render;
mod serve;
#[cfg(test)]
mod testing;

use std::io::{self, Write};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use metron_model::Report;
use metron_sampler::{Extras, Sampler};

#[derive(Parser)]
#[command(
    name = "metron",
    version,
    about = "Read-only process and core inspector for Apple Silicon"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Live view: tiers, one bar per core, and the busiest processes.
    Top(TopArgs),
    /// Record snapshots to CSV until Ctrl-C, for --duration, or while a command runs.
    ///
    /// Example: metron record build.csv --procs build-procs.csv -- cargo build --release
    Record(record::RecordArgs),
    /// Record in the background, even while the Metron app is closed.
    ///
    /// Off until you run `metron agent install`. The history stays on this
    /// Mac, in ~/Library/Application Support/Metron/history.
    #[command(subcommand)]
    Agent(agent::AgentCommand),
    /// Serve metrics to Prometheus, on this Mac only.
    ///
    /// Runs until Ctrl-C and samples only when asked, at most once a second.
    /// Other programs and users on this Mac can read it while it runs.
    Serve(serve::ServeArgs),
    /// Report which per-process reads fail (EPERM etc.) and for whom.
    #[command(hide = true)]
    ProbePerms {
        /// Interval between the two samples, in milliseconds.
        #[arg(long, default_value_t = 1000)]
        interval_ms: u64,
    },
    /// Print two raw samples and the topology input as JSON (test fixtures).
    #[command(hide = true)]
    RecordFixture {
        /// Only keep these pids (comma-separated). Default: all.
        #[arg(long, value_delimiter = ',')]
        pids: Vec<i32>,
        #[arg(long, default_value_t = 1000)]
        interval_ms: u64,
    },
}

#[derive(Args)]
struct TopArgs {
    /// Print one frame after a 1 s warm-up sample, then exit.
    #[arg(long)]
    once: bool,
    /// Print JSON: one line per tick, or indented with --once.
    #[arg(long, conflicts_with = "ndjson")]
    json: bool,
    /// Print JSON, always one object per line (docs/json.md lists the fields).
    #[arg(long)]
    ndjson: bool,
    /// Number of processes to show. JSON always has all of them.
    #[arg(short = 'n', long, default_value_t = 20)]
    count: usize,
    /// Refresh interval in milliseconds.
    #[arg(long, default_value_t = 1000)]
    interval_ms: u64,
    /// Don't read frequency, residency, power, temperature or memory (IOReport).
    #[arg(long)]
    no_power: bool,
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Top(args) => top(&args),
        Command::Record(args) => {
            let code = record::run(&args)?;
            std::process::exit(code)
        }
        Command::Agent(command) => agent::run(&command),
        Command::Serve(args) => serve::run(&args),
        Command::ProbePerms { interval_ms } => probe::run(Duration::from_millis(interval_ms)),
        Command::RecordFixture { pids, interval_ms } => {
            record_fixture(&pids, Duration::from_millis(interval_ms))
        }
    }
}

fn top(args: &TopArgs) -> Result<()> {
    let interval = Duration::from_millis(args.interval_ms.max(100));
    let mut sampler = if args.no_power {
        Sampler::without_power()
    } else {
        Sampler::new()
    }
    .context("starting sampler")?;
    if args.json || args.ndjson {
        sampler.set_extras(Extras::ALL);
    }
    let stdout = io::stdout();

    loop {
        thread::sleep(interval);
        let snap = sampler.tick().context("sampling")?;
        let mut out = stdout.lock();
        let written = if args.json || args.ndjson {
            let report = Report::new(env!("CARGO_PKG_VERSION"), &snap);
            // serde_json errors wrap io errors; convert so BrokenPipe is seen below.
            if args.once && args.json {
                serde_json::to_writer_pretty(&mut out, &report)
            } else {
                serde_json::to_writer(&mut out, &report)
            }
            .map_err(io::Error::from)
            .and_then(|()| writeln!(out))
        } else {
            let frame = render::frame(&snap, sampler.topology(), args.count);
            if args.once {
                write!(out, "{frame}")
            } else {
                // Home + clear, then the frame.
                write!(out, "\x1b[H\x1b[2J{frame}")
            }
        };
        match written.and_then(|()| out.flush()) {
            Ok(()) => {}
            // `metron top | head` closes the pipe: exit quietly.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        if args.once {
            return Ok(());
        }
    }
}

fn record_fixture(pids: &[i32], interval: Duration) -> Result<()> {
    let topology_input = metron_sampler::read_topology_input()?;
    let mut power = metron_sampler::start_power_source();
    let mut prev = metron_sampler::collect_raw_sample()?;
    thread::sleep(interval);
    let mut cur = metron_sampler::collect_raw_sample()?;
    let power = match &mut power {
        Ok(source) => source.read(),
        Err(reason) => metron_sampler::raw::PowerReading::Unavailable(reason.clone()),
    };
    if !pids.is_empty() {
        prev.processes.retain(|p| pids.contains(&p.pid));
        cur.processes.retain(|p| pids.contains(&p.pid));
    }
    let fixture = serde_json::json!({
        "topology_input": topology_input,
        "prev": prev,
        "cur": cur,
        "power": power,
    });
    serde_json::to_writer_pretty(io::stdout().lock(), &fixture)?;
    println!();
    Ok(())
}
