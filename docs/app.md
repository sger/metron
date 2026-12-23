# App guide

- [Main window](#main-window)
- [Process list](#process-list) and [search](#search)
- [Inspector](#inspector)
- [Timeline](#timeline)
- [Events, Insights and alerts](#events-insights-and-alerts)
- [Menu bar](#menu-bar)
- [Pause and Background Mode](#pause-and-background-mode)
- [Quit and Force Quit](#quit-and-force-quit)
- [What Metron can and can't read](#what-metron-can-and-cant-read)
- [Privacy](#privacy)
- [Updates](#updates)

When you first open Metron, it offers to record in the background and to stay in the menu bar. Both are off until you turn them on, and you can change your mind in Settings.

## Main window

**The graph** shows the last five minutes: total CPU, the load of each core tier, memory pressure and pinned processes. It marks CPU spikes and alerts, and shades recordings.

- Move the pointer over it to see the figures for that second and the three busiest processes.
- While the background recorder is running, click the graph to open that moment in the Timeline.
- Press ⌥⌘G to hide it.

**The tiles** show each core cluster, GPU, memory, network, disk, power and, on a MacBook, the battery. Click a tile for its last five minutes and the five processes behind it. View › Tiles hides the ones you don't need.

**Core tiers** have the names macOS gives them: Super and Performance on M5 Pro and Max, Performance and Efficiency on M1 to M4. *Capacity* says how much of a tier's top speed is in use, not just how busy it is.

**Appearance** follows macOS, or you can choose light or dark in Settings › General. VoiceOver reads every figure, and everything you can click has a name.

## Process list

Show processes as a tree, grouped by app, or as a flat list. Click a column title to sort by it. The row above the column titles shows the total for the whole Mac, or for the processes your search found.

- **Shading:** the more a process uses, the stronger its cells are shaded. View › Shade Busy Cells turns this off.
- **Pinning:** right-click a process and pin it to keep it at the top and draw it in the graph.

### Search

Press ⌘F to search. If you type several words, all of them have to match. The status bar adds up what was found.

| Search | Finds |
| --- | --- |
| `safari` | The word in the name, app, script, path, owner or PID |
| `app:safari`, `name:`, `path:`, `user:` | The word in that place only |
| `cpu:>50`, `gpu:>0` | Percent of one core, percent of the GPU |
| `mem:>1g`, `disk:>10m`, `net:>100k` | Memory, and disk or network use per second. A number without a unit means MB. |
| `!helper` | Everything without the word. This works with the other searches too. |
| `"visual studio"` | Words with a space between them |

## Inspector

Select a process to open the inspector. It shows the process's CPU use next to the load of each tier, its path, status and running time, every counter Metron can read, and its parent processes.

- **Command line:** shown only when you click Show.
- **Signature:** who signed the program, such as Apple, the App Store or a Developer ID, and whether it uses the hardened runtime and a sandbox. "Check All Files" compares the whole program with its signature. Metron doesn't go online for this, so it can't tell whether an app is notarized or whether Apple has withdrawn its certificate.
- **Open files:** the files and folders that one of your own processes has open. This helps when a drive won't eject or a file is "in use".

## Timeline

Press ⇧⌘T to see what happened while you weren't looking. The Timeline shows the last hour, 24 hours, 7 days or 30 days of [background recording](recording.md). It can also open the CSV files Metron writes.

- **Click a moment** to see which processes were running.
- **Drag across a stretch** to see the totals for each program.
- **Choose what the graph shows** above it (see the table below).
- **Click up to five names** in the table to draw them as lines.
- **Zoom** with ⌘-scroll or a pinch.
- **Use the strip below the graphs** to move around. It shows the CPU load of up to 30 days, with a window over the part you see. Drag the window, drag its edges, or click somewhere else to jump there.

"Show in Timeline" in the process list, the inspector, Insights and the event log takes you there too. So does a click on a spike, an alert or a notification.

| Graph | Shows | Small graph below | Lines of programs |
|---|---|---|---|
| CPU | load of the Mac and of each tier, memory pressure | chip power | yes |
| GPU | how busy the GPU was | chip power | yes |
| Memory | used memory and swap | memory pressure | yes |
| Network | received and sent together | chip power | yes |
| Disk | read and written | chip power | yes, read and written together |
| Heat | temperature of the CPU and the GPU | the fastest fan, or chip power without fans | no |
| Battery | charge | watts: charging above the middle, using it up below | no |

Battery is only there if the history has one. The lines for Memory and Disk have one point per minute. macOS doesn't tell what its own programs and those of other users read and write.

**Grey areas** are times without records. Point at one or click it to see why: the Mac was asleep, it was off, or Metron wasn't recording. A sleeping Mac wakes up for a moment every now and then, so a night counts as one pause. Metron notes the reason since 0.4.0. Older pauses just say "No records".

**What a gap in a line means.** Views of up to 3 hours use records that list the ten busiest processes. If a process wasn't among them and may have used more than 1% of a core, its line has a gap instead of a 0. Longer views use the summary of each minute, which lists every process that used at least 0.01 seconds of CPU time. The same goes for any time more than 7 days ago, because the 2-second records are deleted after a week. Views of more than 8 days use a summary of each hour. They mark alerts and heat, but not every CPU spike.

### What happened

Choose **What happened** below the graphs for a list of the long stretches in the time you see, newest first. Each one has its length and the program behind it. Click one to select it in the graph, draw its program and see the totals. Press Escape to go back to the list.

| Kind | Listed when |
|---|---|
| High CPU | the whole Mac is at 60% or more for 5 minutes |
| Busy program | one program uses 90% of a core or more for 30 minutes |
| High GPU | the GPU is at 70% or more for 5 minutes |
| Heat | macOS reports heat for 1 minute, or the CPU is at 90 °C or more for 5 minutes |
| Low memory | memory pressure is at 80% or more for 5 minutes |

Pauses of up to 2 minutes don't split a stretch. "Mostly processes Metron can't read" means that the programs Metron can read explain less than half of the load, so it doesn't blame one of them.

## Events, Insights and alerts

- **The event log** lists process starts and exits, CPU spikes, alerts, thermal changes and switches of the frontmost app. A spike means that a process reached 80% CPU after a quiet minute. When a build starts dozens of processes per second, they are summarized in one line.
- **Insights** (⇧⌘I) shows the CPU time, highest CPU use, memory, disk use, spikes, starts and exits of each program since you opened Metron.
- **Alerts** (in Settings) watch for rules such as "processes named `cargo*` above 300% for 10 seconds". An alert adds an event, marks the graph and can send a notification. It never does anything to the process.
- **The Record button** writes CSV files to `~/Documents/Metron`, in the same format as [`metron record --procs`](cli.md#record-a-session).

## Menu bar

Turn on the menu bar item in Settings › General to see the CPU load at a glance. It turns orange after a spike and red after an alert. Click it for the load and frequency of each tier and the five busiest apps.

If only the menu bar item is showing, Metron takes a sample every 3 seconds and uses about 0.5% of one core.

## Pause and Background Mode

Right-click a process, or use the inspector or the Process menu. Both take effect immediately and without a question, because the same menu item undoes them. They work only for your own processes, and not for Metron itself.

**Pause** stops a process until you resume it.

- An app is paused together with its helpers. Programs you started from it keep running.
- The list says "Paused", and the status bar has a button to resume everything you paused.
- When you quit Metron, it resumes everything it paused. If Metron crashes, the process stays paused, and you can resume it from the list.
- A paused app doesn't react to clicks. Its network connections may break, and programs that talk to it may have to wait.
- If you pause a command in a terminal, it continues in the background when you resume it. Type `fg` to bring it back.
- Metron doesn't pause parts of macOS, such as the Finder or the Dock, because that could freeze your Mac.

**Background Mode** keeps a process off the fastest cores and slows down its disk and network use. It suits a long build or an export you aren't waiting for.

- It also covers everything the process has started or will start.
- It stays on until you turn it off or the process ends, even after you quit Metron.
- Some processes put themselves in the background. Only they can change that.

## Quit and Force Quit

Right-click a process, use the button in the inspector, or press ⌥⌘Q. Metron shows the name and PID and asks first. Both work only for your own processes, and not for Metron itself.

- **Quit** asks the process to end. Apps can still ask you to save.
- **Force Quit** ends it immediately, and unsaved changes are lost. For an app, it also ends the app's own helpers. Programs you started from the app aren't killed directly.
- If an app has quit but left helpers behind, you can quit them from the app's row in the Apps layout.

Just before it acts, Metron checks again that the PID still belongs to the same process.

## What Metron can and can't read

**Help › What Metron Can Read Here** lists every source, whether it works on your Mac and, if not, why.

- **Processes of other users and of root:** without root, macOS hides most of their figures. Metron still shows their name, owner, parent and path, but marks them as restricted (`*`) and shows `—` for CPU and memory. The CPU load of the cores and of the whole Mac always includes them. See [why Metron's CPU % differs from Activity Monitor's](cpu-percent.md).
- **GPU, network and power** come from macOS interfaces that Apple doesn't document. If an update breaks one, Metron tells you and everything else keeps working.
- **Network per process** is available only for your own processes, so they don't add up to the total. The total covers Wi-Fi and Ethernet. VPN traffic is listed separately, and traffic within the Mac is left out.
- **Drive health** is what the drive reports about itself. Most external drives don't report anything.
- **Battery** figures haven't been tested on a real battery yet, because Metron is developed on a Mac mini. Please report anything that looks wrong.

## Privacy

- **Command lines** can contain passwords. Metron reads the arguments only to tell five `python3` processes apart, and keeps just the script's file name. That name appears in the live figures and in JSON, but never in the history or the Prometheus endpoint. The inspector reads the full command line when you click Show, and forgets it when you select another process.
- **Open files** are read only when you click Show, and forgotten when you select another process. Metron never stores or exports the list, and it only counts sockets.
- **Network:** Metron counts bytes per process. It doesn't read addresses, ports or host names.
- **The history** stays on your Mac, in a folder only you can read. See [Background recording](recording.md).
- **The Prometheus endpoint** can't be reached from other computers. See the [command line guide](cli.md#prometheus).
- **The command line tool, the background recorder and alerts** can't change any process.

## Updates

**Metron › Check for Updates…** opens the release page. Your settings, alerts and history stay when you install a new version.

To check a download, compare the output of `shasum -a 256 Metron-<version>.dmg` with the `.sha256` file on the release page.

If macOS blocks the app, you can also approve it in Terminal:

```sh
xattr -dr com.apple.quarantine /Applications/Metron.app
```
