# Changelog

## 0.1.0 — 2026-12-20

The first release: a read-only process and core inspector for Apple Silicon Macs. No root needed.

### App (macOS 15 or later)

- One five-minute graph: total CPU, each tier's load, memory pressure and pinned processes, with the current values in its legend. It marks CPU spikes and alerts (hover a mark for the names) and shades recordings. ⌥⌘G hides it.
- Tiles beside the graph: one per cluster, grouped by tier (Super / Performance on M5 Pro and Max, Performance / Efficiency on earlier chips), with per-core bars, frequency and load; then GPU, memory and power.
- Process grid: a tree or flat list of every process, sortable by any column, with a filter and an All/Active toggle. It shows app icons. Columns: CPU %, 60 s average CPU, CPU time, memory, threads, disk I/O, wakeups, energy, nice, status (Stopped and Zombie) and the Darwin background ("demoted") flag. The row menu pins, reveals in Finder and copies the name, PID or path.
- Inspector: opens when you select a process. Shows its CPU next to each tier's load over 60 s, its path, status and run time, every counter Metron reads, and its parent chain.
- Event log: process starts and exits, CPU spikes, alerts, thermal state changes and switches of the frontmost app.
- Insights window (⇧⌘I): CPU time, peak CPU, spikes, starts and exits per process name since launch or the last reset.
- Alerts (Settings): when processes matching a name (`*` wildcards) use more CPU than a threshold for a hold time, Metron logs an event, marks the graph and can post a notification. Alerts only watch; nothing acts on a process.
- Pinning: keep processes with a given name at the top of the grid and on the graph.
- Recording: write every tick to CSV in `~/Documents/Metron`.
- Status bar: CPU, load average, power, temperature, RAM and memory pressure, thermal state, process and thread counts, uptime.

The crates aren't on crates.io: install the CLI from the repository with `cargo install --git https://github.com/sger/metron metron-cli`.

Metron is open source and the app isn't notarized, so macOS asks you to approve it once on first launch, or you can build it from source (see the README).

### `metron` command line

- `metron top`: live view of tiers, per-core load, load average, uptime, power and the busiest processes. `--once` prints a single frame and `--json` prints snapshots as JSON, including each process's path and status.
- `metron record`: write one CSV row per second for a fixed time, until Ctrl-C, or while a command runs (`metron record build.csv -- cargo build`).

### Libraries

- `metron-sampler`: the sampling library behind both. Each snapshot has core topology, per-core load, cluster frequency/residency/power, load average, boot time and the process table (with paths, cached per process, and status).
