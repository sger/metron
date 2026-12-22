#!/usr/bin/env python3
"""What running apps cost, side by side.

Usage: cost.py [-s visible|hidden] [-t seconds] [-w seconds] [-p parts] <app> [<other app> ...]

Starts all of them together, once in the given order and once reversed, and
prints for each: CPU (% of one core), instructions, CPU energy, GPU time and
memory. All show the same: 1280 x 772 points, the same columns, active processes
as a tree, sorted by CPU. `-p l` is the process list alone. GPU 0.00 for the
prototype means its window was covered. `-w 310` lets the graphs fill first and
then measures in one order only. Ends only what it
started and puts Metron's settings back. Don't cover the windows meanwhile. GPU time leaves out what macOS's own window server does
for the app.
"""
import ctypes, os, re, signal, subprocess, sys, tempfile, time

lib = ctypes.CDLL("/usr/lib/libproc.dylib")
TICK = 125 / 3 / 1e9  # seconds per Mach unit on Apple Silicon
DOMAIN = "com.spirosgerokostas.metron"
METRON = ["-welcomed", "YES", "-showMenuBarItem", "NO", "-showInspector", "NO", "-showEvents", "NO",
          "-processScope", "active", "-processLayout", "tree", "-processSort", "cpu", "-processAscending", "NO",
          "-ApplePersistenceIgnoreState", "YES", "-pinnedNames", "()", "-hiddenTiles", "()"]
COLUMNS = ["NSTableView Columns v3 ProcessGrid.v3", "ProcessGrid.widths", "ProcessGrid.knownColumns"]


def gpu(pid):
    """Seconds of GPU time so far."""
    out = subprocess.run(["ioreg", "-rlw0", "-c", "AGXDeviceUserClient"], capture_output=True, text=True).stdout
    total = 0
    for client in out.split("+-o ")[1:]:
        if f'"pid {pid},' in client:
            total += sum(int(n) for n in re.findall(r'"accumulatedGPUTime"=(\d+)', client))
    return total / 1e9


def usage(pid):
    w = (ctypes.c_uint64 * 64)()
    if lib.proc_pid_rusage(pid, 6, w):
        raise SystemExit(f"{pid} ended by itself")
    return [(w[2] + w[3]) * TICK, w[31], w[42] / 1e9, gpu(pid)], w[9] / 1e6


def executable(app):
    folder = os.path.join(app, "Contents/MacOS")
    return os.path.join(folder, os.listdir(folder)[0])


def running(path):
    out = subprocess.run(["pgrep", "-f", path], capture_output=True, text=True).stdout
    return {int(p) for p in out.split()}


args, state, seconds, parts, wait = sys.argv[1:], "visible", 12.0, "blgts", 8.0
while args and args[0].startswith("-"):
    if args[0] == "-s": state = args[1]
    elif args[0] == "-t": seconds = float(args[1])
    elif args[0] == "-w": wait = float(args[1])
    elif args[0] == "-p": parts = args[1]
    else: raise SystemExit(__doc__)
    args = args[2:]
if not args or state not in ("visible", "hidden"): raise SystemExit(__doc__)
apps = [os.path.abspath(a) for a in args]
if subprocess.run(["pgrep", "-xq", "Metron"]).returncode == 0: raise SystemExit("Quit Metron first.")
if any(running(executable(a)) for a in apps): raise SystemExit("One of them runs already.")

saved = tempfile.mktemp(suffix=".plist")
subprocess.check_call(["defaults", "export", DOMAIN, saved])
total, memory, wall, awake = {a: [0.0] * 4 for a in apps}, {a: 0.0 for a in apps}, 0.0, None
orders = [apps, apps[::-1]] if len(apps) > 1 and wait < 60 else [apps]
try:
    awake = subprocess.Popen(["caffeinate", "-d"])
    for key in COLUMNS:  # the standard columns; the import below brings the user's back
        subprocess.run(["defaults", "delete", DOMAIN, key], stderr=subprocess.DEVNULL)
    # Side by side at the bottom of the screen, Metron on the left. A window in
    # a corner stays visible for macOS behind one that fills the screen,
    # because that one has round corners.
    subprocess.check_call(["defaults", "write", DOMAIN, "NSWindow Frame main", "0 0 1280 772 0 0 2560 1440 "])
    for order in orders:
        pids = {}
        try:
            for app in order:
                extra = ["-parts", parts, "-size", "1280x772", "-corner"]
                if app.endswith("/Metron.app"): extra = METRON + ["-showGraph", "YES" if "g" in parts else "NO"]
                subprocess.check_call(["open", "-n", "-g"] + (["-j"] if state == "hidden" else []) + [app, "--args"] + extra)
                end = time.time() + 10
                while not running(executable(app)):
                    if time.time() > end: raise SystemExit(f"{app} didn't start")
                    time.sleep(0.1)
                pids[app] = running(executable(app)).pop()
            time.sleep(wait)  # starting up isn't part of it
            before, start = {a: usage(p)[0] for a, p in pids.items()}, time.time()
            time.sleep(seconds)
            for app, pid in pids.items():
                after, size = usage(pid)
                total[app] = [t + x - y for t, x, y in zip(total[app], after, before[app])]
                memory[app] = max(memory[app], size)
            wall += time.time() - start
        finally:
            for app, pid in pids.items():
                if pid in running(executable(app)): os.kill(pid, signal.SIGTERM)
            time.sleep(1)
finally:
    if awake: awake.terminate()
    subprocess.check_call(["defaults", "import", DOMAIN, saved])
    os.remove(saved)

print(f"{state}, {parts}: CPU %   M instr/s   CPU mW   GPU %   memory MB")
for app in apps:
    cpu, instructions, energy, gpu_time = total[app]
    print(f"{cpu * 100 / wall:14.2f} {instructions / 1e6 / wall:11.0f} {energy * 1000 / wall:8.1f} "
          f"{gpu_time * 100 / wall:7.2f} {memory[app]:11.0f}   {os.path.basename(app)}")
