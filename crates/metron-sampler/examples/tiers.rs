//! Which core belongs to which tier, how busy the tiers are, and which
//! process uses the most CPU.
//!
//! `cargo run -p metron-sampler --example tiers`

use std::thread::sleep;
use std::time::Duration;

use metron_sampler::Sampler;

fn main() -> metron_sampler::Result<()> {
    let mut sampler = Sampler::new()?;
    for cpu in &sampler.topology().cpus {
        let tier = &sampler.topology().tiers[cpu.tier].name;
        println!("cpu{}: {tier}, cluster {}", cpu.logical_id, cpu.cluster_id);
    }

    // A snapshot covers the time since the previous one.
    sleep(Duration::from_secs(1));
    let snapshot = sampler.tick()?;
    for tier in &snapshot.tiers {
        let capacity = tier
            .capacity_pct
            .map_or("unknown".to_owned(), |pct| format!("{pct:.0}%"));
        println!(
            "{}: {:.0}% busy, {capacity} of its top speed",
            tier.name, tier.load_pct
        );
    }
    let cpu = |p: &&metron_sampler::ProcessRow| p.cpu_pct.unwrap_or(0.0);
    if let Some(top) = snapshot
        .processes
        .iter()
        .max_by(|a, b| cpu(a).total_cmp(&cpu(b)))
    {
        println!("busiest: {} at {:.0}% of a core", top.name, cpu(&top));
    }
    Ok(())
}
