# Roadmap

Metron shows how the load spreads over the core tiers of your CPU, and keeps a history of what each process did. In December 2026 we found no other Mac app that does both.

Metron started on the Mac. The plan is to bring it to Windows and Linux, with the same interface on all three.

| | What | Status |
| --- | --- | --- |
| 0.1.0 – 0.3.0 | The Mac app, the command line tool and the background recorder | Done |
| **0.4.0** | [Longer history, clearer answers](#040-longer-history-clearer-answers) (Mac) | **In progress** |
| W1 | [The command line tool on Windows](#w1-the-command-line-tool-on-windows) | Next |
| W2 | [The app on Windows](#w2-the-app-on-windows) | Planned |
| L1 | [Linux](#l1-linux) | Planned |
| W3 | [More detail on Windows](#w3-more-detail-on-windows) | Planned |
| Later | [Ideas for later](#later) | Open |

## What will never change

- **Metron never changes a process by itself.** You can quit, pause or slow down your own processes in the app, and Quit asks first. The command line tool, the recorder and alerts can't change anything. Metron never sets nice values or core affinity.
- **No sudo, no kernel extension, no driver.**
- **No telemetry and no connections to the internet.** The Prometheus endpoint is optional, and other computers can't reach it.
- **Core tiers have the names the system gives them.** Metron never guesses.
- **Builds aren't signed by Apple or Microsoft.** The README explains how to approve the app, or how to build it yourself.

## 0.4.0: Longer history, clearer answers

For the Mac, in eight steps:

1. **Lower CPU use** *(done)*. Each sample costs less, and Metron reads nothing it doesn't show.
2. **30 days of history and "What happened"** *(done)*. The Timeline lists long stretches of high CPU, GPU, heat or memory use, with the program behind each one.
3. **More graphs in the Timeline** *(done)*: memory, disk, temperature with fans, and battery. Gaps say why they are there: the Mac was asleep, it was off, or Metron wasn't recording.
4. **"Unusual for this program".** Metron compares a program with its own last days, for example "usually 4%, now 60%". You can also compare two time ranges side by side.
5. **Selecting several processes** to quit, pause or copy them together. Rows keep their places while the pointer is over the list.
6. **"What keeps the Mac awake?" and "Which app uses this file?"**
7. **Hints about leaks and leftovers:** memory, open files or child processes that keep growing, and helpers whose app is gone.
8. **Access for AI tools.** `metron mcp` answers questions from the history. It is read-only and off until you turn it on. It never gives out command lines, paths, user names or open files.

## W1: The command line tool on Windows

`metron top` and `metron record` will work on Windows, without admin rights and without a driver.

- **Processes:** CPU time, threads, memory, disk use and start time of every process.
- **Cores:** tiers from the efficiency classes Windows reports, and clusters from shared L3 caches (CCDs on AMD, modules on Intel). Windows doesn't name its tiers, so Metron ranks them: "Tier 1 · fastest".
- **Frequency:** the effective frequency, a CPU % that takes it into account, and how long each core was idle.
- **GPU, network, disk, battery and drive health,** as far as Windows reports them without admin rights.
- **Power and temperature** only where they can be read safely. Metron won't read ACPI thermal zones, because that reportedly slows down some laptops until they restart.

CSV files will have the same format as on the Mac. You will be able to install it with `cargo install`, winget or Scoop.

## W2: The app on Windows

The same app as on the Mac: graph, tiles, process list, search, inspector, events, recording, Insights and alerts. It adds what Windows needs, such as a tray icon, Windows notifications, and Quit and End Process, both with a confirmation. It will be available as a zip file and through winget.

## L1: Linux

The command line tool and the app on Linux, without root, for Wayland and X11.

## W3: More detail on Windows

- Effective frequency and idle states for each tier and cluster.
- The reason why a core runs below its top frequency.
- The background recorder and the Timeline.

## Later

- **`metron replay`** plays back a recording or the history.
- **`metron-sampler` and `metron-model` as documented libraries** for other projects.
- **Deep trace:** how much each thread ran on which core tier. This needs a helper with root or admin rights, so it would be optional and separate from the app.

## What's done

The [changelog](../CHANGELOG.md) has the details.

- **0.1.0:** the sampler, the command line tool, and the app with its process list and inspector.
- **0.2.0:** capacity figures, network, disk and battery, GPU use per process, grouping by app, the background recorder, the Timeline, the menu bar item, JSON and Prometheus.
- **0.3.0:** Pause and Background Mode, signatures and open files, and a new app written in Rust with [GPUI Kit](https://github.com/longbridge/gpui-kit). It uses about half as much CPU as the old one.

## You can help

Do you have a Windows PC with an Intel hybrid CPU (12th generation or later, or Core Ultra), a Snapdragon X or a Zen 4c/5c? A recording from it would let us test Metron on hardware we don't own. Instructions will come with W1.
