# metron-sampler

A Rust library for Apple Silicon Macs that answers two questions without root: which core belongs to which tier, and what every process is doing. It is the core of [Metron](https://github.com/sger/metron) and works on its own.

It isn't on crates.io. Add it from git:

```toml
[dependencies]
metron-sampler = { git = "https://github.com/sger/metron", tag = "v0.2.0" }
```

```rust
let mut sampler = metron_sampler::Sampler::new()?;
std::thread::sleep(std::time::Duration::from_secs(1));
let snapshot = sampler.tick()?;
for tier in &snapshot.tiers {
    println!("{}: {:.0}%", tier.name, tier.load_pct);
}
```

`cargo run -p metron-sampler --example tiers` shows a little more.

## What a snapshot has

- **Core tiers and clusters,** with the names macOS uses (`hw.perflevelN.name`) and each core's cluster from the device tree. On M5 Pro the fastest cores are logical CPUs 10–14, so code that assumes the first ones are fastest gets it wrong.
- **Load per core, cluster and tier,** and the share of each tier's top speed in use.
- **Memory:** used, swap and pressure.
- **Processes:** CPU now and over 60 seconds, the part that ran on the fastest tier, QoS class, memory footprint, disk I/O, wakeups, energy, parent, path and start time.
- **Frequency, active time and power,** plus GPU, temperatures and fans (read every 10 seconds). These come from IOReport and the SMC through [macmon](https://github.com/vladkens/macmon). They are optional: when they can't be read, the snapshot says why and the rest stays complete.

Without root, macOS refuses most figures of processes that belong to root or another user. Those rows are marked `restricted` and their figures are `None`, never 0.

## How it is built

- `Sampler::tick` is the only call you need. It returns an immutable `Snapshot` covering the time since the last call, and never calls back. `Sampler` is `Send`.
- Pure functions turn two raw samples into a snapshot (`build_snapshot`), so you can test against recorded ones. `metron record-fixture` records them.
- All `unsafe` code is in one private module, `sys`.
- `record::Session` writes snapshots to CSV.

It only reads. It never changes a process's priority, QoS or affinity.

macOS on Apple Silicon only; a Windows backend is on the [roadmap](https://github.com/sger/metron/blob/main/docs/ROADMAP.md). The API can still change between versions, so pin a tag. MIT licensed.
