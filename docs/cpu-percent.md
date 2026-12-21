# Why Metron's CPU % differs from Activity Monitor's

Both count the same thing: how much CPU time a process used, where 100 % is one core kept busy the whole time. A process that keeps two cores busy shows 200 % in both. When the numbers differ, it is almost always for one of these reasons.

## They average over different stretches

A CPU % is always an average over some time. Metron's **CPU %** covers the last second. Activity Monitor updates every 5 seconds unless you choose another rate in View › Update Frequency. A process that is busy for one second out of five shows 100 % and then 0 % in Metron, and a steady 20 % in Activity Monitor.

`ps` averages over a much longer time, up to a minute, so it is slow to notice a change. Here is a process that was busy a third of the time, measured on a Mac mini M5 Pro:

| | Shown |
|---|---|
| Metron, over one second | 32 % |
| `ps`, 6 seconds after it started | 11 % |
| `ps`, 22 seconds after it started | 22 % |

Metron's **CPU avg** column is the average over the last 60 seconds. Use it to compare processes that come and go, and **CPU, 60 s** to see how they got there.

**To compare the two apps directly,** set Activity Monitor to "Very often (1 sec)" and look at a process with a steady load.

## Busy doesn't say how fast

A core can be busy and slow at once. macOS runs cores at a low frequency when there is little to do, and the tiers have different top speeds. CPU % ignores that: 100 % of a core at 1 GHz and 100 % of a core at 4 GHz look the same, although the second can do about four times the work.

Metron shows two more figures for this, and Activity Monitor has neither:

- **Of capacity,** per tier and cluster: the load times the frequency, divided by the top frequency. A cluster that is 30 % busy at 2.9 GHz, with a top speed of 4.4 GHz, uses 20 % of its capacity. So there is more room left than the load suggests.
- **How much ran on the fastest tier,** per process. The column is named after the tier, for example **Super %**. Two processes at 80 % aren't equal when one of them ran on the fastest cores and the other on the slower ones.

## Some processes show —

Without root, macOS doesn't let an app read the CPU time of processes that belong to root or to another user. Activity Monitor can show them because it gets them from a system service that is reserved for Apple's own tools. Metron shows a dash rather than ask for your password, and never a 0.

## The processes don't add up to the total

The total CPU load comes from counters macOS keeps for each core, so it includes everything. The processes can add up to less because:

- processes of root and other users show a dash;
- a process that started and ended between two samples is gone before Metron can read it. During a build with hundreds of short compiler runs, that can be more than half of the load;
- some work belongs to the kernel itself.

The two also use different scales. The total goes from 0 to 100 % for the whole Mac, while a process goes up to 100 % *per core*. On a Mac with 15 cores, a process at 150 % is a tenth of the total.
