# metron-cli

`metron`, a read-only `top` for Apple Silicon. It shows the core tiers (Super / Performance on M5, Performance / Efficiency on earlier chips), one load bar per core grouped by tier and cluster, and the busiest processes. No root needed.

```sh
brew install sger/metron/metron-cli    # or: cargo install --git https://github.com/sger/metron metron-cli
metron top            # refresh every second
metron top --once     # one frame after a 1 s warm-up
metron top --ndjson   # JSON for scripts, one object per line
metron record build.csv --procs procs.csv -- cargo build --release
metron agent install  # record in the background from now on; `uninstall` stops it
metron serve          # metrics for a Prometheus on this Mac
```

`metron top` also shows MHz and active residency per tier, cluster and core, along with power, temperatures and memory. `metron record` writes one CSV row per second while a command runs, for `--duration`, or until Ctrl-C. `metron agent` keeps a 7-day history on your Mac, off until you install it.

Without root, processes owned by other users are marked restricted (`*`) and their CPU and memory columns show `—`.

Part of [Metron](https://github.com/sger/metron). Licensed under the MIT License.
