# Background recording

Metron can keep a history while no window is open, so you can look up later what happened. It is off until you turn it on, either in the app (Settings › Recording) or in Terminal:

```sh
metron agent install     # record now and after every login
metron agent status      # is it recording, and how much is there? (--json for scripts)
metron agent uninstall   # stop recording (add --delete-history to delete the history too)
```

Look at the history in the app's [Timeline](app.md#timeline).

## What it records

- **Every 2 seconds:** the load of each tier and cluster, power, temperatures, fans, memory, thermal state, network and disk traffic, battery, and the 10 busiest processes. It also records process starts and exits, CPU spikes and alerts.
- **Every 10 seconds:** the GPU and network use of each process.
- **Every minute:** a summary with the CPU time, memory and disk use of every program it can read.
- **After a pause:** whether the Mac was asleep, off, or Metron wasn't recording.

It stores process names and the account they belong to, but no paths or arguments.

Alerts you set up in the app are recorded too. For notifications, the app has to be running, either with a window or in the menu bar.

## Where it is stored, and for how long

The history is in `~/Library/Application Support/Metron/history`. Only you can read it, and nothing leaves your Mac.

| | Kept for |
| --- | --- |
| 2-second records | 7 days |
| Summaries of each minute and hour | 30 days |
| Everything together | 500 MB at most |

On a Mac mini M5 Pro, a day takes 50 to 80 MB, and about a seventh of that once it is compressed. If the history reaches the limit early, the oldest 2-second records are deleted first.

The files are named `samples-<date>T<hour>.ndjson`, `minutes-<date>.ndjson` and `hours-<date>.ndjson`, with times in UTC and one JSON object per line. Finished files are compressed and end in `.gz`. [Metron's JSON](json.md#history-files) describes their contents.

## What it costs

About 1% of one Performance core, 2.4 mW and 18 MB of memory, measured on a Mac mini M5 Pro. The recorder runs at background priority, so it stays off the Super cores.

## After an update

macOS may not let the new version run until you approve the app, and the recorder doesn't restart by itself. Open Metron once after an update and check Settings › Recording.
