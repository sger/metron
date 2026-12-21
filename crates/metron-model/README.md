# metron-model

What happened between two `metron-sampler` snapshots: processes that started, exited or spiked, CPU alerts that fired, and running totals per process name.

Feed `Monitor::ingest` one snapshot per tick and it returns that tick's events and alerts. The Metron app and its background recorder share it. It is plain computation: no clock and no `unsafe`.

The `history` module is the one part that touches files. It writes the background recorder's NDJSON history (`metron agent`), keeps it within its limits and reads it back.

Part of [Metron](https://github.com/sger/metron). MIT licensed.
