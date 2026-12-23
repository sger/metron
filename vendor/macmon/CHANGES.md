# Changes to macmon

[macmon](https://github.com/vladkens/macmon) 0.12.3 by vladkens, MIT license. This is its library without the app, taken from the package on crates.io (commit `7d98c91`).

Changed for Metron:

- `Sampler::get_metrics_of(Parts)` reads only the parts that are asked for. `get_metrics_now` still reads everything. On an M5 Pro the 76 temperature sensors take 12 ms, most of it waiting for the SMC, and Metron needs them less often than power.
- `Sampler::allow_fallback` ends `with_clpc`, so that finding out whether the CPU watts are measured doesn't take a second sampler.
- `Cargo.toml` has no app, binary or examples. The `diagnostics` module and `IOReport::with_clpc_reports`, which only the app used, are gone.

Its tests: `cargo test --manifest-path vendor/macmon/Cargo.toml`.
