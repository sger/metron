# Command line guide

The app contains the `metron` command. To install it on its own, you need Rust 1.88 or later:

```sh
cargo install --git https://github.com/sger/metron metron-cli
```

This builds `metron` from source. It isn't published on crates.io.

- [Live view](#live-view)
- [Record a session](#record-a-session)
- [Prometheus](#prometheus)
- [Background recording](recording.md)

## Live view

```sh
metron top              # refreshes every second
metron top --once       # one frame after a 1-second warm-up, then exit
metron top -n 40        # show 40 processes (default: 20)
metron top --no-power   # leave out frequency, power and temperatures
metron top --ndjson     # JSON for scripts, one object per line
```

```text
Metron · Apple M5 Pro · Super ×5 · Performance ×10 · topology: device tree
CPU  13.5%  (user 9.3%, sys 4.2%)  ·  658 processes  ·  3650 threads  ·  198 restricted  ·  interval 1012 ms
load 3.21 2.90 2.55  ·  up 5 d 1 h
Power   CPU 1.36 W · GPU 0.09 W · ANE 0.00 W · DRAM 0.24 W · chip 2.73 W · system 19.3 W
        GPU 338 MHz 12%  ·  temp CPU 62°C GPU 59°C  ·  RAM 19.8 GB / 24.0 GB · swap 1.1 GB · pressure 50%

Super — 5 cores — load 3% · active 4% · 2767 MHz
  cpu10  c2  [██░░░░░░░░░░░░░░░░░░░░░░░░░░░░]   7.0%   2616 MHz
  ...
Performance — 10 cores — load 19% · active 20% · 1811 MHz
  cluster 0 — load 37% · active 39% · 1811 MHz
  cpu0   c0  [█████████████░░░░░░░░░░░░░░░░░]  42.6%   1819 MHz
  ...
  cluster 1 — load 0% · active 0% · —
  cpu5   c1  [░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░]   0.0%          —
  ...

   PID NAME                     USER   THR   CPU%   AVG%    CPU TIME  FOOTPRNT  WAKE/s   POWER  R
  1638 Code Helper              you     20   12.7    9.4     8:20.90  419.0 MB     259    58mW
```

[Metron's JSON](json.md) describes every field of `--json` and `--ndjson`. The output has a schema version, and within a version, fields are only ever added.

## Record a session

`metron record` writes one CSV row per second. Use it to compare workloads, such as builds or local LLMs.

```sh
# Record while a command runs. Exits with the command's exit code.
metron record build.csv --procs build-procs.csv -- cargo build --release

# Record for 60 seconds, or until you press Ctrl-C.
metron record idle.csv --duration 60
metron record session.csv
```

- **`build.csv`** has one row per second for the whole Mac: load, frequency and active time per tier, cluster and core, power, temperatures, memory, network and disk traffic, battery and the number of processes.
- **`build-procs.csv`** (with `--procs`) has one row per second for each process that uses at least 0.5% CPU, including its GPU and network use. `--procs-min-cpu` changes that limit.

Each row is written immediately, so you lose nothing when you stop with Ctrl-C.

## Prometheus

`metron serve` offers the current figures to a [Prometheus](https://prometheus.io) running on the same Mac, until you press Ctrl-C.

```sh
metron serve                            # http://127.0.0.1:9470/metrics
metron serve --listen 127.0.0.1:9999    # another port
```

```yaml
scrape_configs:
  - job_name: metron
    static_configs:
      - targets: ["localhost:9470"]
```

- **What it offers:** load, capacity and frequency per tier and cluster, load per core, GPU, power, temperatures, fans, memory, thermal state, network and disk traffic, drive health, battery, and the CPU, memory, GPU and network use of the 10 busiest programs.
- **Who can read it:** programs and users on this Mac, while it is running. It listens only on loopback addresses and answers only requests addressed to them, so other computers and web pages can't read it.
- **What it costs:** about 9 ms of CPU time per scrape and 19 MB of memory, and nothing between scrapes. It takes at most one sample per second.
- **What the figures cover:** the time since the previous scrape, so a second reader shortens the interval of the first. `metron_sample_interval_seconds` gives its length.
- **What it misses:** processes that start and end between two scrapes. Their work is part of the total load but has no name. For builds and other short-lived processes, use `metron record` or the [background recorder](recording.md).
