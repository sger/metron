# Metron

**What was your Mac doing while you weren't looking?** Metron is a process and core inspector for Apple Silicon. It shows what every process does and which core tier it runs on, and it can record that in the background, so you can look up last night's fan noise in the morning.

It needs no root. Metron changes only what you click, never by itself. Quit always asks first.

![The Timeline window: an hour of load per core tier, with three processes drawn as lines under it and the totals per process name](apple/MetronSnapshotTests/__Snapshots__/ScreenTests/timeline-lines.light.png)

*The Timeline, with made-up processes. Click a moment to see what ran then, or a name to draw it.*

![The main window: a live graph, a tile per core cluster, and the process tree](apple/MetronSnapshotTests/__Snapshots__/ScreenTests/window.light.png)

*The live window: load per tier and cluster, and every process.*

*Metron* is Greek for "measure". See [what's new](CHANGELOG.md) and the [roadmap](docs/ROADMAP.md), which includes Windows.

## Install

Requires an Apple Silicon Mac with macOS 15 or later.

### The app

Download `Metron-<version>.dmg` from [Releases](https://github.com/sger/metron/releases) and drag Metron to Applications.

**macOS will refuse to open it the first time.** Metron is open source and made for developers, so the app isn't notarized by Apple. Approve it once:

1. Open Metron, and dismiss the warning.
2. Open System Settings › Privacy & Security and scroll down to "Metron was blocked".
3. Choose **Open Anyway** and confirm.

Or do the same in Terminal: `xattr -dr com.apple.quarantine /Applications/Metron.app`. Or [build it yourself](#development).

To check a download, compare `shasum -a 256 Metron-<version>.dmg` with the `.sha256` file next to it on the release page. Updates are published there too; **Metron › Check for Updates…** opens that page. macOS may ask you to approve an update again.

At first launch Metron offers to record in the background and to stay in the menu bar. Both are off until you turn them on, and Settings has both.

### The command line tool

With Rust 1.88 or later:

```sh
cargo install --git https://github.com/sger/metron metron-cli
```

This builds it from source and installs `metron`. The crates aren't published on crates.io.

## What Metron never does

- **Never changes a process by itself.** In the app you can quit, force quit, pause or slow down your own processes. That happens only when you choose it, and Quit asks first. When you quit Metron, it resumes what it paused. The command line tool, the background recorder and alerts can't change anything.
- **No sudo, no kernel extension, no helper running as root.** What macOS doesn't show without root, Metron marks as [restricted](#without-root).
- **No telemetry and no outbound network connections.** "Check for Updates" only opens the release page in your browser.
- **Never keeps command lines.** Arguments can hold passwords. Metron reads them only to tell five `python3` apart, and keeps nothing but the script's file name, for the live figures and JSON. The history and the Prometheus endpoint don't have it. The inspector reads the full command line of the selected process when you click Show, and forgets it when you select another.
- **Never keeps what a process has open.** The inspector reads the list of open files only when you click Show, and forgets it when you select another process. Metron doesn't store or export it. Sockets are only counted.
- **Never looks at what goes over the network.** It counts bytes per process, and doesn't read addresses, ports or host names.
- **Nothing in the background unless you ask.** The [recorder](#recording-in-the-background), the menu-bar item and the [Prometheus endpoint](#prometheus) are all off until you turn them on. The history stays on your Mac, and the endpoint can't be reached from other computers.

## What it shows

- **Core tiers**, named as macOS reports them: Super / Performance on M5 Pro and Max, Performance / Efficiency on M1–M4. Tier names come from macOS and are never hardcoded.
- **Capacity:** how much of each tier's top speed is in use, not just how busy it is.
- **Per-core load**, grouped by tier and cluster. Cluster membership comes from the IODeviceTree. On M5 Pro the Super cores are logical CPUs 10–14, not 0–4.
- **Frequency and residency** per core, per cluster and per tier, from IOReport via [macmon](https://github.com/vladkens/macmon).
- **Power:** CPU, GPU, ANE, DRAM, whole chip and whole system. CPU power says whether it is measured or estimated. Also GPU frequency, temperatures, fans and memory pressure.
- **Processes:** CPU %, 60 s average CPU, the part that ran on the fastest tier, QoS class, CPU time, memory footprint, threads, disk I/O, wakeups, energy (power), nice, status, executable path and whether macOS runs it in the background (`demoted` in JSON and CSV). In the app they appear as a tree, grouped by app, or as a flat list, sortable by any column, with an All/Active toggle and a [search](#searching-the-list).
- **System:** load average and uptime.

The macOS app adds:

- **A graph** of the last five minutes: total CPU, each tier's load, memory pressure and pinned processes, with current values in its legend. CPU spikes and alerts are marked and recordings are shaded. Hover anywhere for that second's figures and its three busiest names; while the background recorder runs, a click opens the moment in the Timeline. ⌥⌘G hides it.
- **Tiles** beside it: one per cluster with per-core bars, then GPU, memory, network, disk with drive health, battery on a MacBook, and power. Click one for its last five minutes and the five processes behind it. View › Tiles hides the ones you don't need.
- **The process list** as a tree, by app or flat. Above the column names stands what the whole Mac uses, or what a search found. The more a process uses, the stronger its cells are shaded, always on the same scale; View › Shade Busy Cells turns that off.
- **An inspector** that opens when you select a process: its CPU % next to each tier's load over the last 60 s, its path, status and run time, every counter Metron reads for it, and its parent chain. It shows the command line only when you ask.
  - **Signature:** who signed the program, such as Apple, the App Store or a Developer ID, and whether it uses the hardened runtime and a sandbox. "Check All Files" compares the whole program with its signature. Metron asks nobody on the network, so it can't tell whether an app is notarized or whether Apple has withdrawn its certificate.
  - **Open files:** the files and folders one of your own processes has open, with a search. That helps when a drive won't eject or a file is "in use".
- **An event log:** process starts and exits, CPU spikes (≥ 80 % after a quiet minute), alerts, thermal state changes and switches of the frontmost app. When a build starts dozens of processes a second, they are summarised in one line.
- **Insights** (⇧⌘I): CPU time, peak CPU, spikes, starts and exits per process name since launch.
- **Timeline** (⇧⌘T): what happened while you weren't looking. It shows the last hour, 24 hours or 7 days of [background recording](#recording-in-the-background); click a moment for its processes, drag across a stretch for totals per process name.
  - **A strip under the graphs** shows the CPU load of everything recorded in the last 7 days, with a window over the part you see. Drag the window to move, drag its edges to see more or less, or click elsewhere to jump there. Its height is relative to the highest load in it.
  - **Lines for single processes:** click up to five names in the table to draw their CPU, GPU or network use over time. "Show in Timeline" in the process list, the inspector, Insights and the event log leads there too.
  - **Zoom** around the pointer with ⌘-scroll or a pinch.
  - **From an alert to its cause:** a click on a notification, a spike or an alert opens that moment with its processes drawn.
  - **What a gap means:** up to 3 hours, lines come from records that list the ten busiest processes. When a process wasn't among them and may have used more than 1% of a core, its line has a gap, not a 0. Longer views use the summary of every minute, which lists every process that used at least 0.01 s of CPU time.
- **Menu bar** (Settings › General, off by default): the CPU load at a glance, orange after a spike and red after an alert. Its panel has load and frequency per tier and the five busiest apps. With only the menu-bar item, Metron samples every 3 seconds and uses 1.5–2% of one core, against 5–7% with its window open.
- **Alerts** (Settings): "processes named `cargo*` above 300 % for 10 s" logs an event, marks the graph and can post a notification. Alerts only watch.
- **Pinning:** pin a process name (right-click a row) to keep it at the top of the grid and draw it on the graph.
- **Recording:** the Record button writes the same CSV files as `metron record --procs` to `~/Documents/Metron`.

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

## Usage

```sh
metron top              # live view, refreshes every second
metron top --once       # one frame after a 1 s warm-up, then exit
metron top --ndjson     # JSON for scripts: one object per line, with a schema version
metron top -n 40        # show 40 processes (default 20)
metron top --no-power   # skip IOReport (frequency, power, temperatures)
```

### Recording sessions

`metron record` writes one CSV row per second, for comparing workloads such as builds or local LLMs.

```sh
# Record exactly while a command runs; exits with the command's exit code.
metron record build.csv --procs build-procs.csv -- cargo build --release

# Record for 60 s, or until Ctrl-C.
metron record idle.csv --duration 60
metron record session.csv
```

- `build.csv` has one wide row per tick: total, tier, cluster and per-core load, MHz and active residency; CPU/GPU/ANE/DRAM/chip/system watts; GPU MHz; temperatures; memory; process counts; network and disk traffic; battery.
- `build-procs.csv` (with `--procs`) has one row per process per tick at or above `--procs-min-cpu` (default 0.5%), with its GPU and network use.

Every row is flushed as it is written, so stopping with Ctrl-C loses nothing.

### Recording in the background

`metron agent` keeps a history while nothing is open, so you can look up what happened later. It is off until you turn it on, in the app (Settings › Recording) or here:

```sh
metron agent install     # record now and after every login
metron agent status      # is it recording, and how much is there (--json for scripts)
metron agent uninstall   # stop; add --delete-history to delete the history too
```

- **What it records:** every 2 seconds, each tier's and cluster's load, power, temperatures, fans, memory, thermal state, network and disk traffic, battery and the 10 busiest processes, plus process starts, exits, CPU spikes and alerts. Every minute, a summary with the CPU time of each process name it can read. Every 10 seconds it also reads each process's GPU and network use.
- **Where:** `~/Library/Application Support/Metron/history`, readable only by you. Nothing leaves your Mac, and it stores process names and the account they belong to, but no paths or arguments.
- **How much:** the last 7 days, up to 500 MB. On a Mac mini M5 Pro it writes about 50 MB a day when lightly loaded and about 80 MB during builds. If the limit is reached early, the 2-second files go first and the minute summaries stay.
- **What it costs:** about 1.4% of one Performance core, 2.4 mW and 18 MB of memory, measured on the same Mac. It runs at background priority, so it stays off the Super cores.
- **Files:** `samples-<date>T<hour>.ndjson` and `minutes-<date>.ndjson`, in UTC, one JSON object per line. [docs/json.md](docs/json.md) describes them.
- **After an update,** macOS may not let the new copy run until you approve the app. The recorder doesn't restart itself, so open Metron once and check Settings › Recording.

Alerts you set up in the app are recorded too, but notifications need the app to be running: open, or in the menu bar.

### Prometheus

`metron serve` offers the current figures to a [Prometheus](https://prometheus.io) running on the same Mac. It runs until Ctrl-C.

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

- **What it has:** load, capacity and frequency per tier and cluster, load per core, GPU, power, temperatures, fans, memory, thermal state, network and disk traffic, drive health, battery, and CPU, memory, GPU and network of the 10 busiest process names.
- **Who can read it:** programs and users on this Mac, while it runs. It refuses to listen on any other address, and it only answers requests addressed to `localhost` or a loopback address, so a web page can't read it either.
- **What it costs:** nothing between scrapes. A scrape takes about 12 ms of CPU time on a Mac mini M5 Pro, and it samples at most once a second.
- **What the figures cover:** the time since the previous scrape, so a second reader shortens the first one's interval. `metron_sample_interval_seconds` says how long it was.
- **What it misses:** processes that start and end between two scrapes. Their work is in the load figures but has no name. For builds and other short-lived processes, use `metron record` or the background recorder.

### JSON for scripts

[docs/json.md](docs/json.md) describes every field of `metron top --json` and `--ndjson`, and the history files. Both have a schema version, and within a version fields are only added.

### Searching the list

⌘F goes to the search field. Every word has to match, and the status bar adds up what was found.

| Search | Finds |
| --- | --- |
| `safari` | the word in the name, app, script, path, owner or PID |
| `app:safari`, `name:`, `path:`, `user:` | the word in that place only |
| `cpu:>50`, `gpu:>0` | percent of a core, percent of the GPU |
| `mem:>1g`, `disk:>10m`, `net:>100k` | memory; disk and network per second. Without a unit, a number means MB. |
| `!helper` | everything without the word. Works with the others too. |
| `"visual studio"` | words with a space between them |

### Pausing a process and Background Mode

Right-click a row, or use the button in the inspector or the Process menu. Both work at once, without a question, because the same menu item undoes them. They only work for your own processes, and not for Metron itself.

- **Pause** stops a process until you resume it. An app is paused together with its helpers; programs you started from it go on. The list says "Paused", and the status bar has a button to resume everything you paused.
  - When you quit Metron, it resumes what it paused. If Metron crashes, the process stays paused. The list still says so, and you can resume it there.
  - Network connections of a paused process may break, and programs that talk to it may wait. An app you pause doesn't react to clicks.
  - A command you pause in a terminal goes on in the background when you resume it. Type `fg` to get it back.
  - Metron doesn't pause parts of macOS, such as the Finder or the Dock, because that could freeze your Mac.
- **Background Mode** keeps a process off the fastest cores and slows its disk and network use. That suits a long build or an export you aren't waiting for. It covers everything the process started, and what it starts later. It stays on until you turn it off or the process ends, also after you quit Metron. Some processes put themselves in the background. Only they can change that.

### Quitting a process

Right-click a row, or use the button in the inspector or ⌥⌘Q. Metron names the process and its PID and asks first.

- **Quit** asks the process to end. Apps can still ask you to save.
- **Force Quit** ends it at once, and unsaved changes are lost. For an app it also ends the app's own helpers, such as a crash reporter that would keep running. Programs you started from the app aren't killed directly.
- If an app has quit and left helpers behind, you can quit those from the app's row in the Apps layout.
- Both only work for your own processes, and not for Metron itself. Metron checks again just before that the PID still belongs to the same process.

### Network, disk, battery and GPU per process

`metron top --json`, `metron serve`, CSV recordings and the background recorder have all of these. The app reads GPU and network per process only while something shows them: a column, the search, the inspector or a tile's details.

- **GPU and network per process** come from macOS interfaces Apple doesn't document, like the power figures. If an update breaks one, Metron says so and everything else keeps working. Network use is only readable for your own processes.
- **Totals:** network counts Wi-Fi and Ethernet, with VPN traffic listed separately and traffic within the Mac left out. macOS shows network use only for your own processes, so they don't add up to the total.
- **Battery** figures haven't been tested on a real battery yet: Metron is developed on a Mac mini. Please report what looks wrong.
- **Drive health** is what the drive says about itself. Most external drives don't.

### Without root

macOS refuses most per-process reads for processes owned by root or other users. Metron still shows their name, owner, parent, nice value, path and status, but marks them restricted (`*`). Their CPU and memory columns show `—`. Per-core and total CPU load always cover every process.

[Why Metron's CPU % differs from Activity Monitor's](docs/cpu-percent.md) explains this and other differences.

### What works on your Mac

**Help › What Metron Can Read Here** lists every source, whether it works on your Mac, and why not. Its Copy button gives you a text for a [bug report](https://github.com/sger/metron/issues), without process or user names. That helps most on chips Metron hasn't been tried on: it is developed on an M5 Pro.

## How it works

Rust does the sampling. The SwiftUI app only displays it: once a second it pulls a finished `Snapshot` through [UniFFI](https://github.com/mozilla/uniffi-rs).

| Crate | Role |
| --- | --- |
| `metron-sampler` | Topology, per-core load, the process table, cluster frequency/residency/power (macmon, on its own thread, degrading to "unavailable"), and the CSV recorder. All macOS FFI is isolated in `src/sys/`. Snapshots are built by pure functions and tested against recorded fixtures. |
| `metron-cli` | The `metron` binary, including the background recorder. The app has a copy inside. |
| `metron-model` | What happened between two snapshots: process starts, exits and CPU spikes, alerts, and totals per process name. Also the history files. Shared by the app and the background recorder. |
| `metron-ffi` | UniFFI bindings for the macOS app: a `Sampler` object and flat snapshot records. |
| `apple/` | The macOS app (SwiftUI) and the `MetronKit` Swift package. See [apple/README.md](apple/README.md). |

## What it costs

Measured on a Mac mini M5 Pro with 550 to 700 processes. Percentages are of one core.

| | CPU | Memory | Power |
| --- | --- | --- | --- |
| App, window open | 5–7% | about 240 MB | 35 mW |
| App, only the menu-bar item | 1.5–2% | about 200 MB | |
| `metron top` | about 1% | 13 MB | 24 mW |
| `metron agent`, recording | 1.4% of a Performance core | 18 MB | 2.4 mW |
| `metron serve` | 12 ms per scrape, nothing in between | 19 MB | |

The status bar shows Metron's own CPU and memory use while it runs.

With many processes on a busy Mac, the app can still drop a frame when the grid updates.

## Roadmap

Next is Windows, then `metron replay` and more. See [docs/ROADMAP.md](docs/ROADMAP.md).

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

The macOS app needs Xcode and XcodeGen:

```sh
scripts/build-xcframework.sh
cd apple && xcodegen && open Metron.xcodeproj
```

### Snapshot tests

`scripts/snapshot-tests.sh` draws each of the app's screens off screen from made-up data, in light and dark, and compares it with the saved picture in `apple/MetronSnapshotTests/__Snapshots__`. When a screen differs, `build/snapshot-failures` holds the saved picture, the new one and the difference.

- **What the window costs:** `scripts/ui-cost.sh` counts the instructions one tick takes, with busy made-up data that is the same every time. Compare it with the commit before yours. It also counts one redraw of the Timeline. It shows a window for a few seconds.
- **After an intended change:** `scripts/snapshot-tests.sh --record`, then look at the changed pictures before you commit them.
- **After a macOS update:** fonts and controls change, so the tests are skipped until you record again. Do that from a clean checkout.
- **`TimelineTests.swift`** checks what the Timeline does rather than how it looks: moving, stepping, zooming, clicking and dragging. The clicks go to a window outside the screen, so your pointer stays yours.
- **`metron top`** has saved frames in `crates/metron-cli/tests/snapshots`, checked by `cargo test`. `UPDATE_SNAPSHOTS=1 cargo test` rewrites them.

The tests use [swift-snapshot-testing](https://github.com/pointfreeco/swift-snapshot-testing) in a project of their own (`apple/snapshot-tests.yml`), so building the app never downloads it.

### Releasing

1. Bump `version` in `Cargo.toml` and `MARKETING_VERSION` in `apple/project.yml` (the packaging script refuses mismatches), and add a `CHANGELOG.md` entry.
2. `scripts/package-app.sh` builds the Release app and signs it ad hoc with the hardened runtime. It writes `dist/Metron-<version>.dmg`, its `.sha256` and `dist/release-notes.md`. Releases aren't notarized.
3. Check by hand what the tests can't, in the app from the DMG:
   - Timeline: click a moment, step with ← and →, drag across a stretch and zoom into it. Click two names in the table, switch to Network, then zoom with ⌘-scroll and with a pinch. Drag the strip's window and both of its edges, click beside it, and move it with ← and →.
   - Alerts: with the recorder on, set one that fires soon (`*` above 50% for 5 s, with a notification). Click the notification: the Timeline opens at that moment. Do it again with every window closed and only the menu-bar item left.
   - Menu bar: turn the item on in Settings › General and close every window. The Dock icon goes, the item stays. Click it and choose Open Metron: the window and the Dock icon come back. Close it again, wait two minutes, quit from the panel and start Metron: the window opens.
   - Turn the item off and close the window: Metron quits.
   - List: switch to Apps, open one, close a row in the tree and press Space to hold the order. Quit a harmless process (`sleep 600`) with a right-click. Pause another one, quit Metron, and check with `ps -o stat` that it runs again (no `T`).
   - Background Mode: turn it on for a busy process of your own (`yes > /dev/null`) and watch the fastest tier in the inspector, then turn it off. The menu item's check mark follows.
   - Columns: hover a header for its tooltip, drag a column's edge, and move a column. Names, totals and figures still end at the same edge.
   - Inspector: the signature of an app you know, with Check All Files, and the open files of an editor with a document open.
   - Tiles: click each one, and a process in its details. Hover the graph; with the recorder on, click it: the Timeline opens at that moment.
   - First launch: `defaults delete com.spirosgerokostas.metron welcomed`, then open Metron. Not Now changes nothing and the sheet stays away. The empty Timeline has the switch for the recorder too. In System Settings › General › Login Items, see what name the recorder has.
   - Help › What Metron Can Read Here: nothing says "Not available", and Copy works.
   - Metron › About Metron: the version, and what Metron never does.
4. Publish: tag `v<version>` and attach the DMG and checksum to a GitHub release, with `release-notes.md` as its notes. The crates aren't published to crates.io.

`swift scripts/make-icon.swift` redraws the app icon into `apple/Metron/Assets.xcassets`.

## License

[MIT](LICENSE)
