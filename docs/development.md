# Development

## How Metron is built

Metron is written in Rust. The app draws its interface with [GPUI](https://github.com/zed-industries/gpui) and [GPUI Kit](https://github.com/longbridge/gpui-kit), which also run on Windows and Linux. The command line tool and the background recorder don't use them.

| Part | What it does |
| --- | --- |
| `crates/metron-sampler` | Reads the figures: core topology, load per core, processes, frequency and power. All of its calls into macOS are in `src/sys/`. Pure functions turn the raw data into snapshots and are tested with recorded data. |
| `crates/metron-model` | Compares snapshots: process starts and exits, CPU spikes, alerts and totals per program. It also reads and writes the history files. |
| `crates/metron-view` | Decides what the app shows, without drawing it: the process tree, search, sorting, totals, texts and the Timeline's ranges. |
| `crates/metron-cli` | The `metron` command, including the background recorder. The app contains a copy. |
| `app/` | The app. It is a separate workspace, so its packages never reach the crates above. All of its calls into macOS are in `app/src/sys/`. |

Frequency, power and temperatures come from [macmon](https://github.com/vladkens/macmon), with a few changes of our own in `vendor/macmon`. If they can't be read, Metron shows them as unavailable and everything else keeps working.

## Build and check

You need the Command Line Tools, but not Xcode. The crates need Rust 1.88 or later, and the app needs Rust 1.100 or later.

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

```sh
scripts/app-build.sh          # builds build/app/Metron.app
open build/app/Metron.app
cd app && cargo clippy --all-targets -- -D warnings
```

`open build/app/Metron.app --args -demo` shows made-up processes and doesn't save any settings.

## Test the app

`scripts/app-tests.sh` clicks, types and draws in memory. It doesn't open a window, and it leaves your pointer and keyboard alone.

- **Pictures:** the tests draw every screen from made-up data, in light and dark, and compare it with the saved picture in `app/tests/pictures`. If a picture differs, the new one is saved in `app/target/pictures`.
- **After an intended change:** run `scripts/app-tests.sh --record` and look at the changed pictures before you commit them. Add a word such as `timeline` to draw only the pictures with that word in their name.
- **After a macOS update:** the pictures may differ because fonts change. `app/tests/pictures/recorded-on.txt` says which version they are from.
- **Cost:** `scripts/app-cost.sh build/app/Metron.app` measures the running app, with separate settings. Add an older build to compare the two side by side.
- **`metron top`** has saved frames in `crates/metron-cli/tests/snapshots`, which `cargo test` checks. `UPDATE_SNAPSHOTS=1 cargo test` saves them again.

## Tests on GitHub

GitHub runs the checks above for every push to `main` and `feature/…`, and for every pull request: on macOS 27, on macOS 15 (the oldest version Metron supports) and with Rust 1.88 (the oldest version the crates support). The file is `.github/workflows/ci.yml`.

A pull request also gets a DMG, so you can try the change before merging: open the run on GitHub and download it under Artifacts. It carries the version of the last release and is never published.

GitHub is short of Macs at times. If a job is cancelled with "not acquired by Runner", none of our tests failed: start it again with `gh run rerun --failed`. The same goes for a release.

GitHub's Macs are virtual. They can't check power, temperatures or how much CPU Metron needs, and they skip the pictures unless they run the macOS version the pictures are from. Run `scripts/app-tests.sh` and `scripts/app-cost.sh` on a real Mac.

## Release

A pushed tag such as `v0.4.0` publishes that version at once.

1. **Merge everything into `main`,** with an entry `## <version> — unreleased` in `CHANGELOG.md`.
2. **Get a trial build:** on GitHub, choose Actions › Release › Run workflow. It runs the tests and builds the DMG without publishing anything. `gh run download` fetches it.
3. **Check the app from the DMG by hand,** using the list below.
4. **Run `scripts/release.sh <version>`.** It sets the version and the date, runs all tests with the pictures, shows the changes, and asks you to type the version. Then it commits and pushes `main` and the tag. With `--dry-run` it stops before that and puts the files back.

GitHub then checks the tag (`scripts/release-check.sh`), runs all tests, builds the DMG and publishes the release. If anything fails, nothing is published. The release also has a signed statement that says which commit the DMG was built from. To check it: `gh attestation verify Metron-<version>.dmg --repo sger/metron`.

`scripts/package-app.sh` builds the DMG, on GitHub as on your Mac. It signs the app ad hoc with the hardened runtime and adds the licenses of all packages (it stops at a license it doesn't know). Releases aren't notarized, and the crates aren't published to crates.io.

The app icon is in `app/Metron.iconset`, in every size macOS needs.

### What to check by hand

The tests can't cover these:

- **Timeline:** click a moment, step with ← and →, drag across a stretch and zoom into it. Click two names in the table, switch to Network, then zoom with ⌘-scroll and with a pinch. Drag the strip's window and both of its edges, click beside it, and move it with ← and →. Choose 30 days and What happened, click a row, and press Escape. The list should be back. Choose Memory, Disk and Heat with a name drawn. Point at a grey area and click it: it should say why nothing was recorded.
- **Alerts:** with the recorder on, set an alert that fires soon (`*` above 50% for 5 seconds, with a notification). Click the notification. The Timeline should open at that moment. Do it again with every window closed and only the menu bar item left.
- **Menu bar:** turn on the item in Settings › General and close every window. The Dock icon should disappear and the item should stay. Click the item and choose Open Metron. The window and the Dock icon should come back. Close the window again, wait two minutes, quit from the panel and start Metron. The window should open.
- **Closing the window:** turn the menu bar item off and close the window. Metron should quit.
- **List:** switch to Apps, open one, close a row in the tree and press Space to hold the order. Quit a harmless process (`sleep 600`) with a right-click. Pause another one, quit Metron, and check with `ps -o stat` that it is running again (no `T`).
- **Background Mode:** turn it on for a busy process of your own (`yes > /dev/null`) and watch the fastest tier in the inspector, then turn it off. The check mark in the menu should follow.
- **Columns:** hover over a column title for its tooltip, drag a column's edge, and move a column. Names, totals and figures should still line up.
- **Inspector:** look at the signature of an app you know, with Check All Files, and at the open files of an editor with a document open.
- **Tiles:** click each one, and a process in its details. Hover over the graph. With the recorder on, click the graph. The Timeline should open at that moment.
- **First launch:** start with `open -n Metron.app --args -settings /tmp/new.json`, once on a Mac where Metron has never run. Not Now should change nothing, and the sheet shouldn't come back.
- **Update from 0.2.0:** pins, columns, alerts and the menu bar item should be as before. The empty Timeline should also have the switch for the recorder. In System Settings › General › Login Items, look at the name the recorder has.
- **Help › What Metron Can Read Here:** nothing should say "Not available", and Copy should work.
- **About and licenses:** Metron › About Metron should show the version and what Metron never does. Help › Third-Party Licenses should open a text.
