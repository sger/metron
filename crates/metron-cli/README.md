# metron-cli

`metron`, a read-only `top` for Apple Silicon. It shows the core tiers (Super / Performance on M5, Performance / Efficiency on earlier chips), one load bar per core grouped by tier and cluster, and the busiest processes. No root needed.

```sh
cargo install metron-cli
metron top            # refresh every second
metron top --once     # one frame after a 1 s warm-up
metron top --json     # Snapshot as JSON (one line per tick)
```

Without root, processes owned by other users are marked restricted (`*`) and their CPU and memory columns show `—`.

Part of [Metron](https://github.com/sger/metron). Licensed under the MIT License.
