# metron-sampler

Read-only sampler for Apple Silicon Macs. No root needed. It reads:

- core tiers and cluster membership (`hw.perflevelN.*`, IODeviceTree `cpus`)
- per-core load (`host_processor_info`)
- the process table (`libproc`: CPU time, footprint, disk I/O, wakeups, energy)
- frequency, active residency and power per core, cluster and tier, plus GPU, temperatures and memory (IOReport/SMC via `macmon`, optional: if it fails, the snapshot says so and everything else still works)

It also includes CSV writers for recording sessions (`record::SystemCsv`, `record::ProcessCsv`).

It turns them into an immutable `Snapshot` once per tick.

```rust
let mut sampler = metron_sampler::Sampler::new()?;
std::thread::sleep(std::time::Duration::from_secs(1));
let snapshot = sampler.tick()?;
for tier in &snapshot.tiers {
    println!("{}: {:.0}%", tier.name, tier.load_pct);
}
```

Metron only reads. It never changes priority, QoS or affinity. Without root, processes owned by other users are marked `restricted` and their CPU and memory fields are `None`.

macOS on Apple Silicon only. Part of [Metron](https://github.com/sger/metron).

Licensed under the MIT License.
