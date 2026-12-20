# Changelog

## Unreleased

### App

- New layout: one five-minute graph (CPU, tier load, memory pressure, pinned names) with the current values in its legend, and compact tiles to its right for each cluster, the GPU, memory and power. ⌥⌘G hides the band.
- The graph marks CPU spikes and alerts (hover a mark for the names) and shades recordings.
- The grid spreads extra width across all columns, shows each process's app icon, and has a Status column (Stopped and Zombie only). The row menu adds Show in Inspector, Reveal in Finder and Copy Name / PID / Path.
- The inspector opens when you select a process (⌘I or a double-click reopens it) and shows the executable path, the status and how long the process has run.
- The status bar adds the load average, RAM in use and uptime.
- Insights window (⇧⌘I): CPU time, peak CPU, spikes, starts and exits per process name since launch or the last reset.
- Alerts (Settings): when processes matching a name (`*` wildcards) use more CPU than a threshold for a hold time, log an event, mark the graph and, optionally, post a notification. Alerts only watch; nothing acts on a process.

### `metron` command line

- `metron top` shows the load average and uptime; `--json` adds `load_avg`, `boot_time_ms` and each process's `path` and `status`.

### Libraries

- `metron-sampler`: `Snapshot.load_avg` and `boot_time_ms`, `ProcessRow.path` (cached per process, readable for other users' processes too) and `ProcessRow.status` (`ProcessStatus`). Fixtures recorded before these fields still load. The CSV formats are unchanged.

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
