# Roadmap

Metron is a free, open-source inspector for processes and CPU cores. It shows both what each process did over time and how the load spreads over the CPU's core tiers, with their frequency, residency and power. Several Mac apps now show core tiers, and several list every process. In December 2026 we found none that also keeps a history of each process next to the core tiers. That history is what Metron is about.

This roadmap takes Metron from a Mac app to macOS, Windows and Linux, with one interface for all three. It is written in Rust with [GPUI Kit](https://github.com/longbridge/gpui-kit) and came to the Mac first.

**What never changes**

- **Never changes a process by itself.** In the app you can quit, force quit, pause or slow down your own processes. That happens only when you choose it, and Quit asks first. When you quit Metron, it resumes what it paused. The command line tool, the background recorder and alerts can't change anything. Metron never sets nice values or core affinity.
- **No sudo, kernel extension or driver.** Everything is read from user space.
- **No telemetry and no outbound network.** The only network feature is an optional endpoint that other computers can't reach.
- **Tier names come from the operating system.** Metron never hardcodes "P" or "E".
- **Builds are unsigned.** The Mac app isn't notarized and Windows builds aren't code-signed. Both READMEs explain how to approve the app on first launch, or how to build it from source.

## At a glance

| Milestone | Platform | Theme |
| --- | --- | --- |
| M1–M6 | macOS | Sampler, CLI, app, process grid, inspector, release 0.1.0 *(done)* |
| M7 | macOS | Trust and honest numbers *(done, 0.2.0)* |
| M8 | macOS | What happened while you weren't looking *(done, 0.2.0)* |
| M9 | Both | Developer integrations *(JSON and Prometheus done on the Mac, 0.2.0)* |
| M10 | macOS | A task manager for the Mac *(done, 0.3.0)* |
| U1 | macOS | One interface: the Mac app in GPUI *(done, 0.3.0)* |
| M11 | macOS | Longer history, clearer answers *(next, 0.4.0)* |
| W1 | Windows | Cross-platform sampler and CLI |
| W2 | Windows | The app on Windows |
| L1 | Linux | Sampler, CLI and the app on Linux |
| W3 | Windows | Windows depth |
| Later | Both | Deep trace (opt-in) |

## M7: Trust and honest numbers (macOS)

- **CPU % that accounts for frequency.** Each tier and cluster gets a "capacity used" figure: active residency × frequency ÷ the tier's top frequency. It sits next to the tick-based load. Every CPU % column says which figure it shows, for example "% of one core" or "% of tier capacity".
- **"Why Metron's CPU % differs from Activity Monitor":** a short explainer in the docs.
- **Honest power.** On macOS 27, CPU watts are estimates on some chips. Metron labels them that way and says when a reading is stuck.
- **Trust statement.** The README and the About panel list what Metron does not do. The overhead per tick is published, and Metron's own CPU and memory use appear in the status bar.
- **Process Explorer touches:**
  - new processes are highlighted briefly;
  - exited processes stay greyed out for a few seconds before they disappear;
  - a CPU sparkline column;
  - a tier summary in the status bar.
- **Faster ticks.** A cheaper Rust-to-Swift conversion of each snapshot.
- **Easier install:** a step-by-step "Open Anyway" guide.
- **Also in 0.2.0:**
  - network, disk, drive health and battery, plus GPU and network use per process;
  - processes grouped by app, a search by figures, and Quit with a confirmation;
  - a window that says what Metron can read on your Mac.

## W1: Cross-platform sampler and CLI (Windows)

- `metron-sampler` gains a Windows backend next to the macOS one. All of it runs in user mode, with no admin rights and no driver:
  - **Processes:** the system process list, which reports CPU times, threads, memory, I/O and start time for every process, protected ones included.
  - **Topology:** core tiers from the OS's efficiency classes, and clusters from shared L3 caches (CCDs on AMD, modules on Intel).
  - **Frequency:** effective frequency and a frequency-aware CPU %, the "CPU Utility" that Task Manager showed before Windows 11 24H2.
  - **Residency:** C-state time per core.
  - **GPU, network and disk:** totals, plus GPU time per process. Disk and network per process only where Windows gives them without admin rights.
  - **Battery and drive health,** where Windows reports them without admin rights.
  - **Power and temperature:** read where Windows exposes them safely, and reported as unavailable otherwise. Metron doesn't read ACPI thermal zones, because that is reported to slow down some laptops until they restart.
- **Tier names:** Windows doesn't name its core tiers, so Metron labels them by rank ("Tier 1 · fastest") and never guesses "P" or "E".
- **CLI:** `metron top` and `metron record` work on Windows, and the CSV format stays the same.
- **Install:** `cargo install` from the repository, winget and Scoop.
- **CI:** builds and tests on Windows.

## M8: What happened while you weren't looking (macOS)

- **Background recorder:** an opt-in agent that records a compact history while the window is closed. It runs as a per-user LaunchAgent, without root. Files rotate by age and size; by default it keeps 7 days, up to 500 MB.
- **Timeline window:** pick a range (an hour, a day, a week) and see the graph with its spikes and alerts. Click any moment to see the top processes, tier load and power at that second, or draw single processes as lines. Questions such as "what used the CPU between 02:00 and 04:00?" become one click.
- **Menu-bar extra:** tier load and power at a glance, with the latest events and alerts.
- **Shared model crate:** event detection, alerts, insights and history move into a shared Rust crate, `metron-model`, used by the app and the recorder on every system.

## W2: The app on Windows

The interface from U1, with what Windows needs of its own: a tray icon, Windows notifications, app icons, and Quit and End Process. It has the Mac app's features:

- a history graph, with tiles for each tier and cluster;
- tiles for GPU, memory, network, disk and battery, with details on a click;
- a process list as a tree, by app or flat, with icons, pinning and the same search;
- Quit and End Process, always with a confirmation;
- the inspector;
- the event log and recording;
- Insights and alerts, with alerts shown as Windows notifications.

It ships as a zip and through winget.

## M9: Developer integrations (both)

- `metron top --json` and `--ndjson`, with a versioned schema.
- `metron serve`: an opt-in Prometheus/OpenMetrics endpoint, bound to localhost only.
- `metron replay`: plays a recording or the recorder's history back.
- `metron-sampler` and `metron-model` documented as libraries for process sampling and core-tier topology.

## M10: A task manager for the Mac (macOS)

- **Pause and Background Mode** for your own processes, only on a click. Metron resumes what it paused when it quits.
- **Signature and open files** in the inspector.
- **Totals above the columns,** and cells shaded by how much a process uses.
- **An overview strip** in the Timeline.

## U1: One interface (macOS)

The Mac app is rewritten in Rust with GPUI Kit, so that macOS, Windows and Linux share one interface. The sampler, the CLI, the recorder and every file format stayed as they were.

- **Why:** with its window open it uses 2–3% of one core on an M5 Pro, about half as much as the SwiftUI app, and about 150 MB of memory, which doesn't grow.
- **Shared logic:** search, sorting, the process tree, totals and the Timeline's ranges are in a crate of their own, `metron-view`, with their tests.
- **Everything came along:** the main window, Timeline, Insights, settings, alerts, menu-bar item and background recorder. Everything that can be clicked has a name for VoiceOver.
- **The SwiftUI app is gone.** 0.3.0 takes over its settings once.

## M11: Longer history, clearer answers (macOS)

Version 0.4.0, in eight steps:

1. **Lower CPU use** *(done)*. A sample costs less and is taken faster: temperatures and fans are read every 10 seconds, and nothing is read that Metron doesn't show. Memory no longer depends on the power reading.
2. **30 days of history and "What happened".** Finished files are compressed. The Timeline lists long stretches of high CPU, GPU, heat or memory, with the program behind each.
3. **More graphs in the Timeline:** temperature, memory, disk, fans or battery, each in a graph of its own. Gaps say why they are there: the Mac was asleep, off, or Metron wasn't recording.
4. **"Unusual for this program".** Each program is compared with its own last days ("usually 4%, now 60%"), and two time ranges can be compared side by side.
5. **Select several processes** and quit, pause or copy them together. Rows keep their places while the pointer is over the list.
6. **"What keeps the Mac awake" and "Which app uses this file?"** Both cover what macOS shows without root, and nothing is stored.
7. **Hints for leaks and leftovers:** memory, open files or child processes that keep growing, and helpers whose app is gone.
8. **Access for AI tools.** `metron mcp` answers questions from the history. It is read-only and off until you turn it on, and it never gives out command lines, paths, user names or open files.

## L1: Linux

- A Linux backend for `metron-sampler`, in user mode without root, and `metron top` and `metron record` on Linux.
- The same app, on Wayland and X11.

## W3: Windows depth

- Effective clock and C-state residency per tier and cluster.
- Performance-limit reasons, which explain why a core runs below its top frequency.
- The background recorder on Windows, as a per-user task at logon, with the Timeline, its lines for single processes, and a tray icon.

## Later: Deep trace (optional, both)

Per-thread attribution to core tiers, answering "how much of this process ran on the fastest cores?". It would use kdebug scheduler events through a root helper on macOS and ETW context switches on Windows. It is strictly opt-in, separate from the default app, and still read-only.

## Contributing hardware data

The Windows tier logic will be tested with recorded fixtures, so it can be checked on CPUs the maintainers don't have. If you have an Intel hybrid (12th gen or later, or Core Ultra), Snapdragon X or Zen 4c/5c machine, a fixture from `metron record-fixture` helps. Instructions will come with W1.
