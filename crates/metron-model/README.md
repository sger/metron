# metron-model

What happened between two `metron-sampler` snapshots: processes that started, exited or spiked, CPU alerts that fired, and running totals per process name.

It is plain computation: no clock, no I/O, no `unsafe`. Feed `Monitor::ingest` one snapshot per tick and it returns that tick's events and alerts. The Metron app and its background recorder share it.

Part of [Metron](https://github.com/sger/metron). MIT licensed.
