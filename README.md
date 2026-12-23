# Metron

[![Tests](https://github.com/sger/metron/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/sger/metron/actions/workflows/ci.yml)

**What was your Mac doing while you weren't looking?**

Metron shows what every process on your Apple Silicon Mac is doing and which cores it runs on. It can also record in the background, so you can find out in the morning why the fans were loud last night.

It's free, open source, and doesn't need root.

![The Timeline window: an hour of load per core tier, with three processes drawn as lines below it and the totals per process name](app/tests/pictures/timeline-lines.light.png)

*The Timeline. Click a moment to see what was running, or click a name to draw it.*

![The main window: a live graph, a tile per core cluster, and the process tree](app/tests/pictures/window.light.png)

*The main window, with live load and every process. The processes in these pictures are made up.*

## Features

- **See which cores do the work.** Load, speed and power for each core tier, such as Super and Performance on an M5 Pro.
- **Look back in time.** The Timeline shows the last hour, 24 hours, 7 days or 30 days. Select any stretch to see which programs used the CPU, GPU, memory, disk or network, or let "What happened" list the long busy ones.
- **Find the cause quickly.** Click a CPU spike or an alert to jump to that moment.
- **Inspect a process.** See its CPU, GPU, memory, disk and network use, who signed it, and which files it has open.
- **Take action.** Quit, pause or slow down your own processes.
- **Keep an eye on things.** Use the menu bar item, and set alerts such as "`cargo*` above 300% for 10 seconds".
- **Use it in scripts.** The `metron` command has a live view, CSV recordings, JSON and a Prometheus endpoint.

The [app guide](docs/app.md) explains everything in detail.

## Install

You need an Apple Silicon Mac with macOS 15 or later.

1. Download the latest `.dmg` from [Releases](https://github.com/sger/metron/releases) and drag Metron to Applications.
2. Open Metron. macOS blocks it the first time, because the app isn't notarized by Apple. Dismiss the warning.
3. Open **System Settings › Privacy & Security**, scroll down to "Metron was blocked", and choose **Open Anyway**.

You only have to approve it once, though macOS may ask again after an update. If you prefer, you can [build it yourself](docs/development.md).

### Command line only

With Rust 1.88 or later:

```sh
cargo install --git https://github.com/sger/metron metron-cli
```

## Command line

```sh
metron top                                 # live view in the terminal
metron top --ndjson                        # the same figures as JSON
metron record build.csv -- cargo build     # record while a command runs
metron agent install                       # record in the background
metron serve                               # Prometheus endpoint on this Mac
```

See the [command line guide](docs/cli.md) for all options, and [Metron's JSON](docs/json.md) for every field.

## What Metron never does

- **It never changes a process by itself.** Only you can quit, pause or slow down a process, and only in the app. Quit always asks first.
- **It never uses sudo**, a kernel extension or a helper running as root.
- **It never connects to the internet.** There is no telemetry. "Check for Updates" just opens the release page in your browser.
- **It never stores command lines or open files.** They can contain private data, so Metron reads them in full only when you click Show.
- **It never looks at your network traffic.** It counts bytes, and doesn't read addresses or host names.
- **It never records in the background unless you turn that on.** The history stays on your Mac.

[Privacy in detail](docs/app.md#privacy)

## What it costs

Metron should not be the reason your Mac is busy. These figures are from a Mac mini M5 Pro with 550 to 700 processes, as a percentage of one core:

| | CPU | Memory |
| --- | --- | --- |
| App with its window open | 2–3% | about 150 MB |
| App in the menu bar only | about 0.5% | about 35 MB |
| Background recorder | about 1% | 18 MB |

The status bar always shows what Metron itself is using.

## Learn more

| Page | What's in it |
| --- | --- |
| [App guide](docs/app.md) | Every part of the app, search, process actions and privacy |
| [Background recording](docs/recording.md) | What is recorded, where it is stored and for how long |
| [Command line guide](docs/cli.md) | `metron top`, `record` and `serve` |
| [Metron's JSON](docs/json.md) | Every field, and the format of the history files |
| [CPU % compared with Activity Monitor](docs/cpu-percent.md) | Why the two show different numbers |
| [Development](docs/development.md) | How Metron is built, tested and released |
| [Changelog](CHANGELOG.md) and [roadmap](docs/ROADMAP.md) | What's new and what's next, including Windows |

## Help improve Metron

Metron is developed on an M5 Pro, so reports from other chips and from MacBooks are especially useful. **Help › What Metron Can Read Here** lists what works on your Mac. Its Copy button gives you a text without process or user names, ready to paste into a [bug report](https://github.com/sger/metron/issues).

## License

[MIT](LICENSE). The app also contains open-source packages under their own licenses, listed in Help › Third-Party Licenses.

*Metron* is Greek for "measure".
