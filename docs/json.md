# Metron's JSON

Metron writes JSON in two places: `metron top --json` and `--ndjson` print the current figures, and the background recorder keeps history files. Both carry a schema version.

**What the version promises:** within one schema version, fields are only added. Nothing is removed, renamed or given another meaning without a new number. Ignore fields you don't know. The output and the history files are numbered separately.

## `metron top --ndjson`

One JSON object per line and per tick. With `--once` it prints one line and exits. `--json` prints the same, but indented when used with `--once`.

```sh
# The five busiest processes right now
metron top --once --ndjson | jq -r '
  .processes | map(select(.cpu_pct != null)) | sort_by(-.cpu_pct) | .[:5][]
  | "\(.cpu_pct | round)%\t\(.name)"'

# Load per tier, every 5 seconds
metron top --ndjson --interval-ms 5000 | jq --unbuffered -c '[.tiers[] | {(.name): .load_pct}] | add'
```

`--unbuffered` matters when jq writes to another program: without it, jq holds its output back.

`null` means the value couldn't be read or doesn't apply. It never means 0. Every process is listed whatever `-n` says, including its path and its owner's account name, so look through the output before you share it.

Units are in the names: `_pct` is percent, `_mhz` megahertz, `_w` watts, `_c` degrees Celsius, `_ms` milliseconds, `_ns` nanoseconds. Times of day are Unix milliseconds. Memory and disk figures are bytes. Percentages go from 0 to 100, except a process's CPU: there 100 is one core, so two busy cores are 200.

### Top level

| Field | Meaning |
|---|---|
| `schema` | Version of this output: 1. |
| `metron` | The Metron version that wrote it. |
| `taken_at_ms` | When the figures were taken. |
| `interval_ms` | How long before that they start: rates and loads are averages over this time. |
| `chip` | For example `Apple M5 Pro`. |
| `topology_source` | `device_tree` when macOS says which core belongs to which tier, `assumed` when Metron had to go by their order. |
| `tiers`, `clusters`, `cores` | See below. |
| `cpu_total_pct`, `cpu_user_pct`, `cpu_system_pct` | Load over all cores. |
| `power_status` | Its `state` is `available`, or `unavailable` with a `reason`. Unavailable means no frequency, active time, power, temperature, fan or memory figures; the rest is unaffected. |
| `power_note` | Why frequencies couldn't be matched to cores, if they couldn't. |
| `power`, `gpu`, `temps`, `fans`, `memory` | See below. |
| `processes` | See below. Ordered by PID. |
| `process_count` | Number of processes. |
| `restricted_count` | How many of them belong to root or another user, so most of their figures can't be read. |
| `thread_count` | Threads of the processes that can be read. |
| `load_avg` | The 1, 5 and 15 minute load averages. |
| `boot_time_ms` | When the Mac started. |

### `tiers`, `clusters` and `cores`

`tiers` starts with the fastest. Their names come from macOS and differ between chips, so don't rely on them.

| Field | In | Meaning |
|---|---|---|
| `index`, `name`, `core_count`, `cluster_ids` | tiers | Which tier it is, and what belongs to it. |
| `cluster_id`, `logical_ids` | clusters | The cluster's number and its cores. |
| `logical_id`, `cluster_id` | cores | The logical CPU number and its cluster. |
| `tier` | clusters, cores | Index into `tiers`. |
| `load_pct` | tiers, clusters | Average load. |
| `user_pct`, `system_pct`, `total_pct` | cores | Load of the core. |
| `freq_mhz` | all | Average frequency while active; `null` when idle. |
| `active_pct` | all | Share of the time the hardware was active. |
| `max_freq_mhz` | tiers | The tier's top frequency. |
| `capacity_pct` | tiers, clusters | Share of the top speed in use: load × frequency ÷ top frequency. |

### `power`, `gpu`, `temps`, `fans` and `memory`

| Field | Meaning |
|---|---|
| `power`: `cpu_w`, `gpu_w`, `ane_w`, `ram_w` | Watts per part. `ane_w` is the Neural Engine. |
| `power`: `chip_w` | The whole chip, with those four. |
| `power`: `system_w` | The whole Mac, where it reports that. |
| `power`: `cpu_source` | `measured`, `estimated` or `unknown`. |
| `power`: `cpu_age_ms` | How long the CPU figure hasn't changed; 0 when fresh. A large value means its counter is stuck. |
| `gpu`: `freq_mhz`, `active_pct` | Like a core's. |
| `temps`: `cpu_c`, `gpu_c` | Average over the sensors. |
| `fans`: `name`, `rpm`, `max_rpm` | One entry per fan. |
| `memory`: `ram_total`, `ram_used`, `swap_total`, `swap_used` | Bytes. |
| `memory`: `pressure_pct` | Memory pressure. |

### `processes`

| Field | Meaning |
|---|---|
| `pid`, `ppid` | The process and its parent. |
| `start_time_ms` | When it started. Use it together with `pid`, because macOS reuses PIDs. |
| `name`, `path` | Its name and the path of its program. |
| `uid`, `user` | Its owner. |
| `status` | `idle`, `running`, `sleeping`, `stopped` or `zombie`. Nearly every process says `running`, even while it waits. |
| `threads` | Number of threads. |
| `cpu_pct` | CPU over the interval; 100 is one core. |
| `cpu_avg_pct` | CPU over the last 60 seconds, or since it started. The first lines have less to average. |
| `top_tier_cpu_pct` | The part of `cpu_pct` spent on the fastest tier. Only on chips with two tiers. |
| `cpu_time_ns`, `top_tier_time_ns` | CPU time since it started. |
| `qos` | The quality-of-service class most of its CPU time went to: `user_interactive`, `user_initiated`, `default`, `utility`, `background`, `maintenance`, or `unspecified` when it never asked for one. |
| `qos_times` | CPU time since it started for each class, in nanoseconds: `user_interactive`, `user_initiated`, `default`, `utility`, `background`, `maintenance`, `unspecified`. |
| `footprint_bytes` | Memory, as Activity Monitor shows it. |
| `disk_read`, `disk_written` | Bytes since it started. |
| `disk_read_per_s`, `disk_written_per_s` | Bytes per second over the interval. |
| `wakeups`, `wakeups_per_s` | How often it woke the CPU, since it started and per second. |
| `energy_nj`, `power_w` | Energy since it started, in nanojoules, and average watts over the interval. |
| `nice` | Its nice value. |
| `demoted` | macOS runs it as a background process. |
| `restricted` | Some of its figures couldn't be read, usually because it belongs to root or another user. |
| `failed` | Which reads failed: `source` is `bsd_info`, `task_info`, `rusage` or `darwin_bg`, and `errno` the system's error number. |

## History files

`metron agent` writes them to `~/Library/Application Support/Metron/history`. Each line is one JSON object, and file names and rotation are in UTC.

| File | One line per | Kept |
|---|---|---|
| `samples-<date>T<hour>.ndjson` | 2 seconds | up to 7 days, deleted first when space runs out |
| `minutes-<date>.ndjson` | minute | up to 7 days |

**The first line is a header:** `schema` (1), `metron` (the version), `chip`, and `tiers`, the tier names in the order used below. After a restart, another header can follow further down. A crash can leave one damaged line, so skip lines that don't parse. The recorder may be writing the last file while you read it.

Names are short because there are 43,200 samples a day. A value that wasn't available is left out.

```sh
# Every CPU spike in the history
cd ~/Library/Application\ Support/Metron/history
jq -r '.t as $t | .events[]? | select(.kind == "spike")
  | "\((.t // $t) / 1000 | todate)\t\(.name)\t\(.detail)"' minutes-*.ndjson
```

### A sample

| Field | Meaning |
|---|---|
| `t`, `dt` | When it was taken, and how many milliseconds before that it covers. |
| `cpu`, `user` | Total load and its user part, %. |
| `tiers` | Per tier: `load` %, `mhz`, and `cap`, the share of its top speed in use, %. |
| `clusters` | Load of each cluster, %. |
| `w` | Watts: `cpu`, `gpu`, `ane`, `ram`, `chip`, `sys`. `est` is true when `cpu` is an estimate. |
| `gpu` | GPU active, %. |
| `cpu_c`, `gpu_c`, `rpm` | Temperatures and the speed of each fan. |
| `mem` | `used` and `swap` in MiB, `press` in %. |
| `thermal` | `nominal`, `fair`, `serious` or `critical`. |
| `procs` | Up to 10 processes using at least 0.5 % CPU, busiest first: `pid`, `start`, `name`, `cpu` %, `top` (the part on the fastest tier), `mem` in MiB, `qos`. |
| `events` | See below. |

### A minute

`t` is the start of the minute, and `dt` how much of it was recorded. `cpu`, `cpu_w`, `chip_w`, `sys_w`, `gpu`, `cpu_c`, `mem`, `press`, and each tier's `load` and `cap` are averages with a peak: `{"avg": 13.8, "max": 16.9}`. `thermal` is the worst state seen.

`procs` lists every process name Metron could read that did something: `s` is its CPU time in seconds, `peak` its highest CPU %, and `starts`, `exits` and `spikes` are counts, left out when 0.

When the recorder stops in the middle of a minute, that minute's line is missing or covers only part of it. Metron's Timeline then works the minute out from its samples, whose `procs` only have the busiest processes.

### Events

| Field | Meaning |
|---|---|
| `t` | Only there when it differs from the line's own `t`. |
| `kind` | `started`, `exited`, `spike`, `alert` or `thermal`. Minutes only have the last three. |
| `pid`, `name` | The process. A summary such as "34 processes exited" has no `pid`. |
| `detail` | A sentence for people, which may change at any time. It can contain the owner's account name. |
