//! Times the Timeline's questions on a real or made-up history:
//! `cargo run --release -p metron-model --example time-timeline -- <folder>`

use std::path::Path;
use std::time::Instant;

use metron_model::history::{Figure, Timeline};

fn time<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = f();
    println!("{what:32} {:7.1} ms", start.elapsed().as_secs_f64() * 1e3);
    result
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("a history folder");
    let open = || Timeline::open(Path::new(&dir));
    let t = open();
    let Some((_, end)) = time("extent", || t.extent())? else {
        println!("empty");
        return Ok(());
    };
    const HOUR: u64 = 3_600_000;
    for (name, hours) in [
        ("1 hour", 1),
        ("24 hours", 24),
        ("7 days", 168),
        ("30 days", 720),
    ] {
        let t = open();
        let from = end.saturating_sub(hours * HOUR);
        let view = time(&format!("{name}: first view"), || t.view(from, end, 600))?;
        time(&format!("{name}: again"), || t.view(from, end, 600))?;
        let totals = time(&format!("{name}: totals"), || t.totals(from, end))?;
        let busiest = |n| {
            let mut rows = totals.rows.clone();
            rows.sort_by(|a, b| b.cpu_seconds.total_cmp(&a.cpu_seconds));
            rows.into_iter().take(n).map(|r| r.name).collect::<Vec<_>>()
        };
        for n in [1, 5] {
            let names = busiest(n);
            time(&format!("{name}: {n} process lines"), || {
                t.process_lines(&names, Figure::Cpu, from, end, 600)
            })?;
        }
        time(&format!("{name}: a moment"), || {
            t.moment(from + hours * HOUR / 2)
        })?;
        let stretches = time(&format!("{name}: what happened"), || t.stretches(from, end))?;
        println!(
            "    {} stretches, {} points, {} gaps, {} events, {} names",
            stretches.len(),
            view.points.len(),
            view.gaps.len(),
            view.events.len(),
            totals.rows.len()
        );
    }
    Ok(())
}
