# Changelog

## 0.1.0 — 2026-12-20

The first release: a read-only process and core inspector for Apple Silicon Macs. No root needed.

### App (macOS 15 or later)

- Per-core grid grouped by tier (Super / Performance on M5, Performance / Efficiency on earlier chips) and cluster, with frequency, active residency and power.
- Process grid: a tree or flat list of every process, sortable by any column, with a filter and an All/Active toggle. Columns: CPU %, 60 s average CPU, CPU time, memory, threads, disk I/O, wakeups, energy, nice and the Darwin background ("demoted") flag.
- Graphs of the last five minutes: total CPU, each tier's load, memory pressure and chip power.
- Inspector for the selected process: its CPU next to each tier's load over 60 s, every counter Metron reads, and its parent chain.
- Event log: process starts and exits, CPU spikes, thermal state changes and switches of the frontmost app.
- Pinning: keep processes with a given name at the top of the grid and on the CPU graph.
- Recording: write every tick to CSV in `~/Documents/Metron`.

Metron is open source and the app isn't notarized, so macOS asks you to approve it once on first launch, or you can build it from source (see the README).

### `metron` command line (`cargo install metron-cli`)

- `metron top`: live view of tiers, per-core load, power and the busiest processes. `--once` prints a single frame and `--json` prints snapshots as JSON.
- `metron record`: write one CSV row per second for a fixed time, until Ctrl-C, or while a command runs (`metron record build.csv -- cargo build`).

### Libraries

- `metron-sampler`: the sampling library behind both, published on crates.io.
