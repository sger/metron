# Changelog

## 0.4.0 — unreleased

Longer history and clearer answers: the Timeline shows 30 days, lists what happened in them, and draws memory, disk, heat and battery too.

### New

- The Timeline shows up to 30 days.
- New graphs in the Timeline: memory and swap, disk, temperatures with fans, and the battery. Memory and disk can also be drawn for single programs.
- Grey areas in the Timeline say why there are no records: the Mac was asleep, it was off, or Metron wasn't recording. This works for pauses from 0.4.0 on.
- The totals in the Timeline and in Insights show the memory and disk use of each program. A selected moment also shows swap, network, disk, battery and the GPU's temperature.
- "What happened" in the Timeline lists long stretches of high CPU, high GPU, heat and low memory, and programs that kept a core busy, each with the program behind it. Click one to see it in the graph.
- The recorder keeps 30 days of minute summaries (before: 7), in much less space: finished files are compressed to about a seventh. The 2-second records stay 7 days, and the limit is still 500 MB. An existing history is compressed bit by bit, one file a minute.
- Every minute also records the memory, disk use and number of processes of each program, fans, the GPU's temperature, swap and the battery's power, and after a pause the reason for it.
- Finished days get a summary by the hour ([docs/json.md](docs/json.md)).

**Going back to 0.3.1:** it can't read compressed files. They stay on the disk and are there again with 0.4.0.

### Changed

- The Timeline needs less memory for a week, although every minute holds more.
- A sample needs less CPU and is taken faster. Temperatures and fans are read every 10 seconds and repeated in between, because each of the many sensors has to be waited for. Everything else is as fresh as before.
- Metron starts a little faster (about 0.3 seconds).
- Memory is read without IOReport. It stays when power figures are missing, with `--no-power`, and when Metron is only in the menu bar.

## 0.3.1 — 2026-12-23

Repairs the background recorder. If you use it, please update.

### Fixed

- The background recorder could go without power, temperatures, frequencies and memory until the next login, and didn't say so. This happened when the Mac was very busy while it started, for example right after logging in. The recorder, the app and the command line tool now keep trying until they get these figures. What wasn't recorded can't be recovered.
- A reading that arrived too late could be counted for the wrong second.

### New

- Settings › Recording and `metron agent status` say when the recorder has no power, temperatures, frequencies and memory, and why.

**After updating,** open Settings › Recording once. If it says that the recorder is still running an older version, choose Fix.

## 0.3.0 — 2026-12-23

A task manager for the Mac: pause a process, keep it off the fastest cores, and see who signed it and which files it has open. The app is rewritten and needs about half the CPU.

### New

- The app is now written in Rust with GPUI, like everything else in Metron. It looks and works as before, and the same interface can come to Windows and Linux. At its first start it takes over your settings from 0.2.0: pins, columns, tiles, sorting, alerts and the menu-bar item. Your recorded history stays where it is.
- Light or dark, independent of macOS (Settings › General).
- Pause and Resume for your own processes, from a right-click, the inspector or the Process menu. An app is paused together with its helpers. The list and the status bar show what is paused, Resume All continues it, and Metron resumes what it paused when you quit it. macOS's own services can't be paused.
- Background Mode for your own processes: macOS then keeps a process, and everything it started, off the fastest cores and slows its disk and network use. The same menu item turns it off again.
- Signature in the inspector: whether a program comes from Apple, the App Store or a developer with a Developer ID, and whether it uses the hardened runtime and a sandbox. Check All Files compares the whole program with its signature. Nothing goes over the network.
- Open files in the inspector, for your own processes: which files and folders a process has open, with a search. Useful when a drive won't eject. Metron reads the list only when you click Show, and never keeps it.
- Totals above the column names: what the whole Mac uses, or what a search found.
- Busy cells are shaded, always on the same scale. View › Shade Busy Cells turns it off.
- A strip under the Timeline's graphs shows the last seven days, with a window over the part you see. Drag the window or its edges, or click beside it.

### Changed

- Metron can now change more than Quit did, but still only what you click and only your own processes. The command line tool, the background recorder and alerts can't change anything. Quit and Force Quit ask first. Pause and Background Mode don't, because the same menu item undoes them.
- The process list has taller rows and no stripes. The number of processes in a group is a badge, zeros and missing figures are grey, and names, totals and figures end at the same edge.
- The Demoted column is now called Background. In JSON and CSV the field is still `demoted`.
- On a Mac mini M5 Pro the app uses 2–3% of one core with its window open (0.2.0: 5–7%) and about 150 MB of memory (240 MB). With only the menu-bar item it is about 0.5% and 35 MB.
- With only the menu-bar item, Metron samples every 3 seconds instead of every 2.
- VoiceOver reads the process list, the Timeline and the menu-bar panel with names for everything you can click.
- Building the app no longer needs Xcode.

### Fixed

- The window could hang at 100% CPU and take more and more memory.
- `demoted` was always "no", in the app, JSON and CSV. It now shows which processes macOS runs in the background.

## 0.2.0 — 2026-12-21

What happened while you weren't looking: Metron can now record in the background and show you any moment of the last week.

### New

- Background recording, off by default: `metron agent install`, or Settings › Recording in the app. It keeps the last 7 days (up to 500 MB) of load, power, temperatures, the busiest processes, spikes and alerts on your Mac, and a summary per minute. The app now contains the `metron` command.
- Timeline window (⇧⌘T): the recorded hour, 24 hours or 7 days as a graph, with the time the Mac slept shaded. Click a moment to see what ran then, or drag across a stretch for its totals per process name. It also opens the CSV files Metron writes.
- Lines for single processes in the Timeline: click up to five names in its table to see their CPU, GPU or network use over the hour, day or week. "Show in Timeline" is in the process list, the inspector, Insights and the event log. ⌘-scroll or pinch to zoom.
- A click on an alert's notification, or on a spike or an alert anywhere, opens the Timeline at that moment with the processes behind it drawn.
- Menu-bar item, off by default (Settings › General): the CPU load, with an icon that turns orange after a spike and red after an alert, and a panel with the tiers, power and the last spikes and alerts. Metron then keeps running without a Dock icon when its windows are closed, and alert notifications still arrive.
- `metron top --ndjson`: one JSON object per line for scripts. It and `--json` now carry a `schema` version and the Metron version, and [docs/json.md](docs/json.md) describes every field and the history files.
- `metron serve`: metrics for a Prometheus on the same Mac. It only listens on loopback addresses and samples only when asked.
- Capacity: the share of each tier's and cluster's top speed in use, not just how busy it is.
- For your own processes: how much of their CPU ran on the fastest tier, and their QoS class.
- CPU power says whether it is measured or estimated. Fan speed.
- New processes are highlighted green and exited ones red for a moment (View menu), and a column draws each process's last 60 seconds of CPU.
- The status bar shows Metron's own CPU and memory use, and the About panel says what Metron never does.
- Network and disk traffic, drive health, battery, and GPU and network use per process, in `metron top --json`, `metron serve`, CSV recordings and the background history. Also which app a process belongs to, the script an interpreter runs, and Neural Engine memory. The battery figures haven't been tested on a real battery yet.
- The process list can group processes by app, with totals per app. A closed row of the tree adds up everything below it, marked Σ. Processes of an interpreter show their script, for example `python3 · train.py`.
- New columns: GPU %, network and Neural Engine memory. Right-click the header to choose a set: Essential, CPU, Memory & Disk or Everything.
- Search by app, script, path and user, and by figures such as `cpu:>50` or `mem:>1g`. The status bar adds up what was found. ⌘F works.
- Hold Order (Space): the rows stay where they are while their numbers keep changing.
- Tiles for network, disk with drive health, and battery. Click any tile for its last five minutes and the five processes behind it; View › Tiles hides the ones you don't need.
- Hover the graph anywhere to see that second's figures and who was busy. While the background recorder runs, a click opens the moment in the Timeline.
- The status bar names the busiest process, and the menu-bar panel lists the five busiest apps and each tier's frequency.
- The inspector shows GPU, network, Neural Engine memory, the app a process belongs to and, when you ask, its command line.
- VoiceOver reads the figures of the tiles and the graph, not only their names.
- Quit and Force Quit for your own processes, always with a confirmation. Force Quit on an app also ends its helpers. It is the only thing Metron changes, and only the app can do it.
- The first launch offers background recording and the menu-bar item. Both stay off unless you turn them on. An empty Timeline has the switch for recording too.
- Help › What Metron Can Read Here: every source, whether it works on this Mac and why not, with a Copy button for bug reports.
- [Why Metron's CPU % differs from Activity Monitor's](docs/cpu-percent.md).

### Changed

- Reading a snapshot in the app is about nine times faster.
- The process list costs much less on a busy Mac: with the same data, a tick takes 51 % fewer instructions when showing active processes and 87 % fewer when showing all of them. Rows are put in order every two seconds; their numbers still change every second.
- "Active" now means at least 0.1 % of a core over the last 60 seconds, or 1 % right now. Idle helpers that wake up for a moment no longer flick in and out of the list.
- Alerts list processes with equal CPU by name, and an alert's hold time restarts when the clock is set back.
- A new installation starts with fewer columns. Columns you already chose stay.
- Each process is read with fewer system calls, which pays for the new figures.

### Fixed

- The window no longer cuts off its left and right edges when it is narrower than the graph and tiles together, for example at first launch or with the inspector open. The tiles and the status bar scroll sideways instead.
- The Name column no longer shrinks until it is unreadable when the window gets smaller. Columns keep the widths you choose, a wide window stretches them all alike, and a narrow one scrolls sideways.
- Sorting all processes by CPU no longer rebuilds the whole list every second.
- PIDs no longer have a thousands separator in the inspector.
- No "0 more processes exited" line in the event log.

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
