#!/usr/bin/env bash
# What running copies of Metron cost, in % of one core and in millions of
# instructions per second, each while its window can be seen, while it is
# hidden, and with only the menu-bar item.
#
# Live figures depend on what else runs: every program that starts is work for
# Metron too. So two versions run at the same time, in both launch orders;
# compare the columns with each other, not with another day. For a change to the
# window itself, scripts/ui-cost.sh is steadier.
#
# Starts and ends its own copies, and puts the settings back. Needs about 40 s
# per state. Don't cover the windows meanwhile.
#
# Usage: scripts/live-cost.sh [-s "visible hidden menu"] <Metron.app> [<other Metron.app>]
#   Copies from before 0.3.0 don't know the "menu" state: they open a window.
set -euo pipefail

STATES="visible hidden menu"
if [[ "${1:-}" == "-s" ]]; then STATES="$2"; shift 2; fi
if [[ $# -lt 1 || $# -gt 2 ]]; then sed -n '2,/^set/p' "$0" | sed '$d; s/^# \{0,1\}//' >&2; exit 2; fi
if pgrep -xq Metron; then echo "Quit Metron first." >&2; exit 1; fi

DOMAIN=com.spirosgerokostas.metron
SETTINGS="$(mktemp -d)/settings.plist"
defaults export "$DOMAIN" "$SETTINGS"
trap 'defaults import "$DOMAIN" "$SETTINGS"; rm -r "$(dirname "$SETTINGS")"' EXIT

caffeinate -d python3 - "$STATES" "$@" <<'PY'
import ctypes, os, signal, subprocess, sys, time

lib = ctypes.CDLL("/usr/lib/libproc.dylib")
tick = 125 / 3 / 1e9  # seconds per Mach unit on Apple Silicon

def usage(pid):
    """Seconds of CPU and instructions so far (rusage_info_v6)."""
    words = (ctypes.c_uint64 * 64)()
    if lib.proc_pid_rusage(pid, 6, words): raise SystemExit("a copy ended by itself")
    return (words[2] + words[3]) * tick, words[31]

def running():
    return {int(p) for p in subprocess.run(["pgrep", "-x", "Metron"], capture_output=True, text=True).stdout.split()}

def newest_pid():
    return int(subprocess.check_output(["sh", "-c", "echo $$"]))

states, apps = sys.argv[1].split(), sys.argv[2:]
extra = {
    "visible": ([], ["-showMenuBarItem", "NO"]),
    "hidden": (["-j"], ["-showMenuBarItem", "NO"]),
    "menu": ([], ["-showMenuBarItem", "YES", "-menuBarOnly"]),
}
if set(states) - set(extra): raise SystemExit(f"unknown state in {states}")
for state in states:
    how, args = extra[state]
    total, starts, seconds = {a: [0.0, 0] for a in apps}, 0, 0.0
    for order in [apps, apps[::-1]][: len(apps)]:
        pids = {}
        try:
            for app in order:
                before = running()
                subprocess.check_call(["open", "-n", "-g", *how, app, "--args", "-welcomed", "YES", *args])
                deadline = time.time() + 10
                while not running() - before:
                    if time.time() > deadline: raise SystemExit(f"{app} didn't start")
                    time.sleep(0.1)
                pids[app] = (running() - before).pop()
            time.sleep(8)  # starting up isn't part of it
            before, pid, start = {a: usage(p) for a, p in pids.items()}, newest_pid(), time.time()
            time.sleep(12)
            for app, p in pids.items():
                after = usage(p)
                for i in range(2): total[app][i] += after[i] - before[app][i]
            starts += (newest_pid() - pid) % 99999
            seconds += time.time() - start
        finally:
            for p in pids.values(): os.kill(p, signal.SIGTERM)
            while running() & set(pids.values()): time.sleep(0.1)
    for app in apps:
        cpu, instructions = total[app]
        print(f"{state:8} {cpu * 100 / seconds:5.2f} % {instructions / 1e6 / seconds:5.0f} M/s  {app}", flush=True)
    print(f"         ({starts / seconds:.0f} programs started per second)", flush=True)
PY
