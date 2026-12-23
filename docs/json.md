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
| `power_status` | Its `state` is `available`, or `unavailable` with a `reason`. Unavailable means no frequency, active time, power, temperature or fan figures; the rest is unaffected. |
| `power_note` | Why frequencies couldn't be matched to cores, if they couldn't. |
| `power`, `gpu`, `temps`, `fans`, `memory` | See below. |
| `network`, `disk`, `battery` | See below. `battery` is `null` on a Mac without one. |
| `process_gpu`, `process_network` | Whether GPU and network use per process could be read: `state` and `reason` as in `power_status`, and `interval_ms`, the time those figures cover. In the first line `interval_ms` is `null`, because there is nothing to compare with yet. |
| `apps` | See below. |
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
| `temps`: `cpu_c`, `gpu_c` | Average over the sensors, read every 10 seconds and repeated in between. |
| `fans`: `name`, `rpm`, `max_rpm` | One entry per fan, read every 10 seconds like the temperatures. |
| `memory`: `ram_total`, `ram_used`, `swap_total`, `swap_used` | Bytes. |
| `memory`: `pressure_pct` | Memory pressure. |

### `network`, `disk` and `battery`

| Field | Meaning |
|---|---|
| `network`: `in_per_s`, `out_per_s` | Bytes per second over Wi-Fi, Ethernet and other real interfaces. Traffic inside the Mac isn't counted. |
| `network`: `vpn_in_per_s`, `vpn_out_per_s` | Bytes per second through VPNs. They travel over a real interface too, so don't add them. |
| `disk`: `read_per_s`, `written_per_s` | Bytes per second, all drives together. |
| `disk`: `drives` | Internal drives first: `name`, `internal`, and `health`, which is `null` when the drive doesn't report it, as most external ones don't. |
| `health`: `warning` | The drive itself reports a critical problem. |
| `health`: `used_pct` | How much of its rated life is used up, by the drive's own estimate. It can pass 100. |
| `health`: `spare_pct`, `media_errors` | Spare blocks left, and how often data couldn't be read back. |
| `health`: `written_bytes`, `temp_c` | Written since the drive was made, and its temperature. |
| `battery`: `charge_pct`, `state` | How full it is, and `charging`, `discharging` or `idle`. |
| `battery`: `plugged_in` | On a charger. The battery can still be discharging when the charger is too weak. |
| `battery`: `power_w` | Watts into the battery; negative while it is being used up. |
| `battery`: `minutes_left` | Until it is empty, or full while charging. `null` while macOS is still working it out. |
| `battery`: `cycles`, `temp_c`, `max_capacity_pct` | Charge cycles, temperature, and the maximum capacity as System Settings shows it. |

### `apps`

An app with everything that runs for it, as macOS groups it: helpers, and what was started inside it. A command started in a terminal belongs to the terminal.

| Field | Meaning |
|---|---|
| `id` | What a process's `app_id` refers to. Only valid until the app quits. |
| `name`, `path` | The app, or the process that started the group when there is no app. Then `path` is `null`. |

### `processes`

| Field | Meaning |
|---|---|
| `pid`, `ppid` | The process and its parent. |
| `start_time_ms` | When it started. Use it together with `pid`, because macOS reuses PIDs. |
| `name`, `path` | Its name and the path of its program. |
| `uid`, `user` | Its owner. |
| `app_id` | The `id` of its entry in `apps`, or `null` when it is on its own. |
| `script` | For Python, Node and other interpreters, the file name of the script they run. Never its other arguments. |
| `status` | `idle`, `running`, `sleeping`, `stopped` or `zombie`. Nearly every process says `running`, even while it waits. |
| `threads` | Number of threads. |
| `cpu_pct` | CPU over the interval; 100 is one core. |
| `cpu_avg_pct` | CPU over the last 60 seconds, or since it started. The first lines have less to average. |
| `top_tier_cpu_pct` | The part of `cpu_pct` spent on the fastest tier. Only on chips with two tiers. |
| `cpu_time_ns`, `top_tier_time_ns` | CPU time since it started. |
| `qos` | The quality-of-service class most of its CPU time went to: `user_interactive`, `user_initiated`, `default`, `utility`, `background`, `maintenance`, or `unspecified` when it never asked for one. |
| `qos_times` | CPU time since it started for each class, in nanoseconds: `user_interactive`, `user_initiated`, `default`, `utility`, `background`, `maintenance`, `unspecified`. |
| `footprint_bytes` | Memory, as Activity Monitor shows it. |
| `neural_bytes` | Memory it uses for the Neural Engine. |
| `gpu_pct` | Share of the time the GPU worked for it, 0 to 100. |
| `net_in_per_s`, `net_out_per_s` | Bytes per second over any interface, without traffic inside the Mac. Only your own processes. |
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
| `minutes-<date>.ndjson` | minute | up to 30 days |
| `hours-<date>.ndjson.gz` | hour of a finished day | up to 30 days |

**Finished files are compressed** within minutes and then end in `.ndjson.gz`. They are ordinary gzip files. If the clock was set back, the same hour or day can have both kinds for a while. Files with other endings (`.gz.tmp`) are not finished yet.

**The first line is a header:** `schema` (1), `metron` (the version), `chip`, `tiers`, the tier names in the order used below, and since 0.4.0 `cores`, the number of cores that the load is a share of. In files of hours, `rules` is the version of the rules that made them. After a restart, another header can follow further down. A crash can leave one damaged line, so skip lines that don't parse. The recorder may be writing the last file while you read it.

Names are short because there are 43,200 samples a day. A value that wasn't available is left out.

```sh
# Every CPU spike in the history
cd ~/Library/Application\ Support/Metron/history
gzcat -f minutes-* | jq -r '.t as $t | .events[]? | select(.kind == "spike")
  | "\((.t // $t) / 1000 | todate)\t\(.name)\t\(.detail)"'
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
| `net` | Bytes per second received (`in`) and sent (`out`). |
| `disk` | Bytes per second read (`r`) and written (`w`). |
| `bat` | Battery: charge `pct`, and `w`, watts into it (negative while it is being used up). |
| `gdt`, `ndt` | Only every 10 seconds, when GPU and network per process are read: how many milliseconds the `gpu` and `net` figures in `procs` cover. |
| `procs` | Up to 10 processes using at least 0.5 % CPU, busiest first: `pid`, `start`, `name`, `cpu` %, `top` (the part on the fastest tier), `mem` in MiB, `qos`. With `gdt` or `ndt` also `gpu` % and `net` (`in` and `out`, bytes per second), and after them up to three more processes each that used the GPU or the network most. Those of other users have no `cpu`. |
| `events` | See below. |

### A minute

`t` is the start of the minute, and `dt` how much of it was recorded. `cpu`, `cpu_w`, `chip_w`, `sys_w`, `gpu`, `cpu_c`, `gpu_c`, `rpm` (one for each fan), `mem`, `swap`, `press`, `net_in`, `net_out`, `disk_r`, `disk_w` (bytes per second), `bat` (charge, %), and each tier's `load` and `cap` are averages with a peak: `{"avg": 13.8, "max": 16.9}`. `thermal` is the worst state seen.

`procs` lists every process name Metron could read that did something: `s` is its CPU time in seconds, `peak` its highest CPU %, and `starts`, `exits` and `spikes` are counts, `gpu_s` is its GPU time in seconds, and `in` and `out` are the bytes it received and sent. `mem` is the memory of all its processes together in MiB, as average and peak while any of them ran, and `n` is the most of them that ran at once, when that was more than one. All of these are left out when 0. A name that did nothing is still listed if it held at least 100 MiB.

When the recorder stops in the middle of a minute, that minute's line is missing or covers only part of it. Metron's Timeline then works the minute out from its samples, whose `procs` only have the busiest processes.

### An hour

A graph of a month needs no minutes, so a finished day also gets its hours. They are made from the minutes, and can be deleted: the recorder makes them again.

| Field | Meaning |
|---|---|
| `t` | Start of the hour. |
| `rec` | When it was recorded, in minutes from the start of the hour: `[[0,12],[42,60]]`. |
| `sum` | All of its minutes as if they were one, with the fields of a minute. In `procs`, `peak_t` is the minute of the peak and `spike_t` the last spike. Spikes are only counted, not listed. |
| `rebuilt` | How many milliseconds of it come from minutes that were worked out from samples. |
| `found` | Long stretches of high load that began in this hour, see below. |

**A stretch** has a `kind`: `cpu`, `program` (one program kept a core busy), `gpu`, `heat` or `memory`. `from` and `to` are its ends and `dt` how long it was over the limit, without short pauses. `v` is the figure as average and peak, in % or °C, and `macos` is true when macOS itself reported the heat. `all` is how many seconds of CPU or GPU time everything together used, and `known` the part that macOS attributes to programs. `procs` are the five programs behind it: `v` is seconds of CPU or GPU time, for `memory` MiB, and `grew` how many MiB more it held at the end. One that touches midnight can be shorter than usual, because the other day has the rest.

### Events

| Field | Meaning |
|---|---|
| `t` | Only there when it differs from the line's own `t`. |
| `kind` | `started`, `exited`, `spike`, `alert` or `thermal`. Minutes only have the last three, hours the last two. |
| `pid`, `name` | The process. A summary such as "34 processes exited" has no `pid`. |
| `detail` | A sentence for people, which may change at any time. It can contain the owner's account name. |
