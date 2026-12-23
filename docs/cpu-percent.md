# Why Metron's CPU % differs from Activity Monitor's

Both apps measure the same thing: how much CPU time a process used. 100% means one core was busy the whole time, so a process that keeps two cores busy shows 200%.

If the numbers differ, it is usually for one of these reasons.

## They measure over different periods

CPU % is always an average over some time. Metron's **CPU %** covers the last second. Activity Monitor updates every 5 seconds, unless you change that in View › Update Frequency.

Take a process that is busy for one second out of every five. Metron shows 100% and then 0%, while Activity Monitor shows a steady 20%.

`ps` averages over up to a minute, so it reacts slowly. This process was busy a third of the time, measured on a Mac mini M5 Pro:

| | Shown |
| --- | --- |
| Metron, over one second | 32% |
| `ps`, 6 seconds after the start | 11% |
| `ps`, 22 seconds after the start | 22% |

Metron's **CPU avg** column shows the average over the last 60 seconds. Use it to compare processes that come and go.

**To compare the two apps directly,** set Activity Monitor to "Very often (1 sec)" and pick a process with a steady load.

## Busy doesn't mean fast

A core can be busy and slow at the same time. macOS lowers the frequency when there is little to do, and each core tier has its own top speed. CPU % ignores this: 100% of a core at 1 GHz looks the same as 100% at 4 GHz, although the second one does about four times the work.

Metron has two figures for this that Activity Monitor doesn't show:

- **Of capacity**, for each tier and cluster: how much of the top speed is in use. For example, a cluster that is 30% busy at 2.9 GHz, with a top speed of 4.4 GHz, uses 20% of its capacity. It has more room left than its load suggests.
- **Time on the fastest tier**, for each process. The column is named after the tier, for example **Super %**. It tells you whether a process at 80% ran on the fastest cores or on slower ones.

## Some processes show —

Without root, macOS doesn't let apps read the CPU time of processes that belong to root or to another user. Activity Monitor gets these figures from a system service that only Apple's own tools can use. Metron shows a dash instead of asking for your password, and never a misleading 0.

## The processes don't add up to the total

The total comes from counters that macOS keeps for each core, so it includes everything. The processes can add up to less, because:

- Processes of root and other users show a dash.
- A process that starts and ends between two samples is gone before Metron can read it. During a build with hundreds of short compiler runs, this can be more than half of the load.
- Some work is done by the kernel itself.

The scales are different too. The total goes up to 100% for the whole Mac, while a process can use up to 100% *per core*. On a Mac with 15 cores, a process at 150% is a tenth of the total.
