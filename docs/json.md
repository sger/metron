# Metron's JSON

Metron writes JSON in two places:

- [`metron top --json` and `--ndjson`](#metron-top---ndjson) print the current figures.
- [The history files](#history-files) are written by the background recorder.

**Both have a schema version, and they are numbered separately.** Within a version, fields are only ever added. Nothing is removed, renamed or given a new meaning without a new version number. Ignore any fields you don't know.

## `metron top --ndjson`

Prints one JSON object per line for every sample. With `--once`, it prints a single line and exits. `--json` prints the same, but `--json --once` is indented so that it is easier to read.

```sh
# The five busiest processes right now
metron top --once --ndjson | jq -r '
  .processes | map(select(.cpu_pct != null)) | sort_by(-.cpu_pct) | .[:5][]
  | "\(.cpu_pct | round)%\t\(.name)"'

# Load per tier, every 5 seconds
metron top --ndjson --interval-ms 5000 | jq --unbuffered -c '[.tiers[] | {(.name): .load_pct}] | add'
```

Use `--unbuffered` when jq writes to another program. Otherwise jq holds its output back.

**Before you share the output, look through it.** It lists every process, whatever `-n` says, with its path and the account name of its owner.

**`null`** means that a value couldn't be read or doesn't apply. It never means 0.

**Units** are part of the names:

| Ending | Unit |
|---|---|
| `_pct` | Percent, from 0 to 100. For the CPU use of a process, 100 is one core, so two busy cores are 200. |
| `_mhz`, `_w`, `_c` | Megahertz, watts, degrees Celsius |
| `_ms`, `_ns` | Milliseconds, nanoseconds. Times of day are Unix milliseconds. |

Memory and disk figures are in bytes.

### Top level

| Field | Meaning |
|---|---|
| `schema` | Version of this output: 1. |
| `metron` | The Metron version that wrote it. |
| `taken_at_ms` | When the figures were taken. |
| `interval_ms` | The time the figures cover. Rates and loads are averages over it. |
| `chip` | For example `Apple M5 Pro`. |
| `topology_source` | `device_tree` when macOS says which core belongs to which tier, `assumed` when Metron had to go by their order. |
| `tiers`, `clusters`, `cores` | See below. |
| `cpu_total_pct`, `cpu_user_pct`, `cpu_system_pct` | Load over all cores. |
| `power_status` | Its `state` is `available`, or `unavailable` with a `reason`. If it is unavailable, frequency, active time, power, temperatures and fans are missing. Everything else still works. |
| `power_note` | If frequencies couldn't be matched to cores, the reason. |
| `power`, `gpu`, `temps`, `fans`, `memory` | See below. |
| `network`, `disk`, `battery` | See below. `battery` is `null` on a Mac without one. |
| `process_gpu`, `process_network` | Whether GPU and network use per process could be read. `state` and `reason` are as in `power_status`, and `interval_ms` is the time the figures cover. It is `null` in the first line, because there is nothing to compare with yet. |
| `apps` | See below. |
| `processes` | See below. Ordered by PID. |
| `process_count` | Number of processes. |
| `restricted_count` | How many of them belong to root or another user, so most of their figures can't be read. |
| `thread_count` | Threads of the processes that can be read. |
| `load_avg` | The 1, 5 and 15 minute load averages. |
| `boot_time_ms` | When the Mac started. |

### `tiers`, `clusters` and `cores`

`tiers` starts with the fastest tier. The names come from macOS and differ between chips, so don't rely on them in scripts.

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
| `power`: `chip_w` | The whole chip, including those four. |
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

An app together with everything that runs for it, grouped as macOS does it: its helpers and whatever was started inside it. For example, a command you start in a terminal belongs to the terminal.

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
| `cpu_avg_pct` | CPU over the last 60 seconds, or since it started. The first lines cover less time. |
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

The [background recorder](recording.md) writes them to `~/Library/Application Support/Metron/history`. Each line is one JSON object. The dates and hours in the file names are in UTC.

| File | One line per | Kept |
|---|---|---|
| `samples-<date>T<hour>.ndjson` | 2 seconds | up to 7 days, deleted first when space runs out |
| `minutes-<date>.ndjson` | minute | up to 30 days |
| `hours-<date>.ndjson.gz` | hour of a finished day | up to 30 days |

**Compression:** finished files are compressed within minutes and then end in `.ndjson.gz`. They are ordinary gzip files. If the clock was set back, there can be both a compressed and an uncompressed file for the same hour or day. Ignore files that end in `.gz.tmp`, because they aren't finished yet.

**Header:** the first line of every file describes it. After a restart, another header can follow further down.

| Field | Meaning |
|---|---|
| `schema`, `metron` | Schema version (1) and the Metron version that wrote it. |
| `chip` | The name of the chip. |
| `tiers` | The names of the tiers, in the order used in the lines below. |
| `cores` | The number of cores the load is a share of. Since 0.4.0. |
| `rules` | Only in files of hours: the version of the rules that found the [stretches](#a-stretch). |

**When you read the files:**

- Skip lines that aren't valid JSON. A crash can leave one damaged line.
- The recorder may be writing to the newest file while you read it.
- A missing field means that the value wasn't available, or 0 where the tables say so.

Field names are short because a day has 43,200 samples.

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
| `away` | Only in the first record after a pause: why there are no records before it. See [Pauses](#pauses). |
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
| `procs` | Up to 10 processes using at least 0.5% CPU, busiest first: `pid`, `start`, `name`, `cpu` %, `top` (the part on the fastest tier), `mem` in MiB, `qos`. With `gdt` or `ndt` also `gpu` % and `net` (`in` and `out`, bytes per second), and after them up to three more processes each that used the GPU or the network most. Those of other users have no `cpu`. |
| `events` | See below. |

### A minute

Fields marked "average" have an average and a peak: `{"avg": 13.8, "max": 16.9}`.

| Field | Meaning |
|---|---|
| `t`, `dt` | Start of the minute, and how many milliseconds of it were recorded. |
| `away` | The same as in its samples. See [Pauses](#pauses). |
| `cpu`, `gpu` | Load, %. Average. |
| `tiers` | Per tier: `load` and `cap`, as in a sample. Average. |
| `cpu_w`, `chip_w`, `sys_w` | Watts. Average. |
| `cpu_c`, `gpu_c`, `rpm` | Temperatures, and the speed of each fan. Average. |
| `mem`, `swap`, `press` | Memory and swap in MiB, and memory pressure in %. Average. |
| `net_in`, `net_out`, `disk_r`, `disk_w` | Bytes per second. Average. |
| `bat`, `bat_w` | Battery charge in %, and watts into it (negative while it is being used up). Average. |
| `thermal` | The worst thermal state of the minute. |
| `procs` | The programs, see below. |
| `events` | See [Events](#events). |

`procs` lists every process name that Metron could read and that did something. Names that did nothing are listed too if they held at least 100 MiB of memory. A name that only read or wrote is listed from 256 KiB. Figures that are 0 are left out.

| Field in `procs` | Meaning |
|---|---|
| `s`, `peak` | CPU time in seconds, and the highest CPU %. |
| `starts`, `exits`, `spikes` | How often each happened. |
| `gpu_s` | GPU time in seconds. |
| `in`, `out` | Bytes received and sent. |
| `rd`, `wr` | KiB read from and written to the drives. |
| `mem` | Memory of all its processes together, in MiB, while any of them ran. Average. |
| `n` | The highest number of its processes at one time, if more than one. |

If the recorder stops in the middle of a minute, the line for that minute is missing or covers only part of it. Metron's Timeline then works out the minute from its samples, which list only the busiest processes.

### An hour

Each finished day also gets a summary by the hour, so that long ranges can be read quickly. It is made from the minutes. If you delete it, the recorder makes it again.

| Field | Meaning |
|---|---|
| `t` | Start of the hour. |
| `rec` | When it was recorded, in minutes from the start of the hour: `[[0,12],[42,60]]`. |
| `sum` | All of its minutes put together, with the fields of a minute. In `procs`, `peak_t` is the minute of the peak and `spike_t` the time of the last spike. Spikes are counted but not listed. |
| `rebuilt` | How many milliseconds come from minutes that were worked out from samples. |
| `found` | The [stretches](#a-stretch) that began in this hour. |

### A stretch

A long period of high load, heat or memory use.

| Field | Meaning |
|---|---|
| `kind` | `cpu`, `program` (one program kept a core busy), `gpu`, `heat` or `memory`. |
| `from`, `to` | When it began and ended. |
| `dt` | How many milliseconds it was over the limit, without short pauses. |
| `v` | The figure in % or °C, as average and peak. |
| `macos` | True if macOS itself reported the heat. |
| `all`, `known` | Seconds of CPU or GPU time used by everything together, and the part that belongs to programs Metron can read. |
| `procs` | The five programs behind it. `v` is seconds of CPU or GPU time, or MiB for `memory`. `grew` is how many MiB more the program held at the end. |

A stretch that touches midnight can be shorter than usual, because the rest is in the file of the other day.

### Pauses

After a pause of more than 10 seconds, `away` says why there are no records, as a list with one entry for each part of the pause.

| Field | Meaning |
|---|---|
| `why` | `asleep`, `off` (from the shutdown until the recorder ran again) or `stopped` (the Mac was on, but Metron wasn't recording). |
| `from`, `to` | When it began and ended. |

A pause without `away` has no known reason: it is from before 0.4.0, or somebody set the clock.

### Events

| Field | Meaning |
|---|---|
| `t` | When it happened, if that differs from the `t` of the line. |
| `kind` | `started`, `exited`, `spike`, `alert` or `thermal`. Minutes have only the last three, and hours only the last two. |
| `pid`, `name` | The process. A summary such as "34 processes exited" has no `pid`. |
| `detail` | A sentence for people, which may change at any time. It can contain the owner's account name. |
