# Metron

A read-only process and core inspector for Apple Silicon Macs, laid out like Process Lasso. Metron shows what the scheduler is doing without changing anything. It needs no root.

*Metron* is Greek for "measure".

> **Status:** early development. Milestone 1 (Rust sampler + `metron` CLI) is done. The macOS app arrives in milestone 3.

## What it shows

- **Core tiers**, named as macOS reports them: Super / Performance on M5 Pro and Max, Performance / Efficiency on M1–M4. Tier names come from `sysctl` and are never hardcoded.
- **Per-core load**, grouped by tier and cluster. Cluster membership comes from the IODeviceTree. On M5 Pro the Super cores are logical CPUs 10–14, not 0–4.
- **Processes:** CPU %, CPU time, memory footprint, threads, disk I/O, wakeups, energy (power), nice, and the Darwin background ("demoted") flag.

```text
Metron · Apple M5 Pro · Super ×5 · Performance ×10 · topology: device tree
CPU  16.5%  (user 12.1%, sys 4.4%)  ·  646 processes  ·  3455 threads  ·  195 restricted

Super — 5 cores, cluster 2 — avg 28%
  cpu10  c2  [█████████░░░░░░░░░░░░░░░░░░░░░]  29.7%
  ...
Performance — 10 cores, clusters 0, 1 — avg 11%
  cpu0   c0  [███████░░░░░░░░░░░░░░░░░░░░░░░]  23.0%
  ...

   PID NAME                     USER   THR   CPU%    CPU TIME  FOOTPRNT  WAKE/s   POWER  R
  1658 Code Helper              you     24   52.6    27:55.31  186.0 MB       2  1262mW
```

## Install

Requires macOS on Apple Silicon and Rust 1.85 or later.

```sh
git clone https://github.com/sger/metron.git
cd metron
cargo install --path crates/metron-cli
```

## Usage

```sh
metron top              # live view, refreshes every second
metron top --once       # one frame after a 1 s warm-up, then exit
metron top --json       # Snapshot as JSON, one line per tick
metron top -n 40        # show 40 processes (default 20)
```

### Without root

macOS refuses most per-process reads for processes owned by root or other users. Metron still shows their name, owner, parent and nice value, but marks them restricted (`*`). Their CPU and memory columns show `—`. Per-core and total CPU load always cover every process.

## How it works

Rust does the sampling. The planned Swift app will only display it.

| Crate | Role |
| --- | --- |
| `metron-sampler` | Topology, per-core load and the process table. All macOS FFI is isolated in `src/sys/`. Snapshots are built by pure functions and tested against recorded fixtures. |
| `metron-cli` | The `metron` binary. |
| `metron-ffi` | UniFFI bindings for the macOS app (from milestone 3). |

Metron only reads. It never changes priority, QoS or affinity, and macOS has no core-pinning API anyway.

## Roadmap

1. ~~Rust sampler + CLI~~
2. Cluster frequency, residency and power (IOReport via `macmon`); `metron record out.csv`
3. SwiftUI app shell with a live per-core grid
4. Process grid: sorting, filtering, All/Active toggle
5. Inspector, graphs, event log, recording
6. Signed, notarized DMG; `metron-sampler` and `metron-cli` on crates.io

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

[MIT](LICENSE)
