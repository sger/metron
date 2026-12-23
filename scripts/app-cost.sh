#!/usr/bin/env python3
"""What Metron.app costs while it runs.

Usage: scripts/app-cost.sh [-s visible|hidden|icon|scroll] [-t seconds] [-w seconds] [-e yes] [-i yes] [-r yes] [-o insights|sources|timeline] [-l folder] [-d name,name] [-p days] <app> [<other app> ...]

Prints CPU (% of one core), how much of that the main thread needs, which does
the drawing, instructions, CPU energy, GPU time and memory.
Several copies, such as an older build, run at the same time, once in the given
order and once reversed. All show the same: 1280 x 772 points, the same
columns, active processes as a tree, sorted by CPU. `-w 310` lets the graph
fill first and then measures in one order only.

`-e yes` opens the events, `-i yes` the inspector, `-r yes` records, and
`-o insights` opens that window too. `-l <folder>` shows another history in the
Timeline, such as one from the example `fake-history` that goes on past now,
`-d <name,name>` opens it with the lines of these processes, and `-p 7` with so
many days (1, 7 or 30, from 0.4.0 on). `-s icon` has
only the icon in the menu bar, no window. `-s scroll` lists all processes and
keeps the list moving, a bit with every frame (from 0.4.0 on). Hidden, GPU must be 0.00. GPU 0.00 in
a visible window means that it was covered: leave the windows alone meanwhile.
GPU time leaves out what macOS's own window server does for the app.

Ends only what it started. The copies get settings of their own, so yours stay
as they are.
"""
import ctypes, json, os, re, shutil, signal, struct, subprocess, sys, tempfile, time

lib = ctypes.CDLL("/usr/lib/libproc.dylib")
TICK = 125 / 3 / 1e9  # seconds per Mach unit on Apple Silicon
SETTINGS = {"scope": "active", "layout": "tree", "sort": "cpu", "ascending": False, "showsGraph": True, "graphHeight": 190,
        "welcomed": True, "window": {"screen": None, "x": 0, "y": 0, "width": 1280, "height": 772}}


def gpu(pid):
    """Seconds of GPU time so far."""
    out = subprocess.run(["ioreg", "-rlw0", "-c", "AGXDeviceUserClient"], capture_output=True, text=True).stdout
    total = 0
    for client in out.split("+-o ")[1:]:
        if f'"pid {pid},' in client:
            total += sum(int(n) for n in re.findall(r'"accumulatedGPUTime"=(\d+)', client))
    return total / 1e9


def main_thread(pid):
    """Seconds of CPU time of the thread that draws: the oldest one."""
    ids = (ctypes.c_uint64 * 512)()
    count = lib.proc_pidinfo(pid, 28, ctypes.c_uint64(0), ids, ctypes.sizeof(ids)) // 8  # PROC_PIDLISTTHREADIDS
    info = ctypes.create_string_buffer(112)
    if count < 1 or lib.proc_pidinfo(pid, 15, ctypes.c_uint64(min(ids[:count])), info, 112) != 112:  # PROC_PIDTHREADID64INFO
        raise SystemExit(f"{pid} doesn't tell what its threads use")
    return sum(struct.unpack_from("<QQ", info.raw)) / 1e9


def usage(pid):
    w = (ctypes.c_uint64 * 64)()
    if lib.proc_pid_rusage(pid, 6, w):
        raise SystemExit(f"{pid} ended by itself")
    return [(w[2] + w[3]) * TICK, w[31], w[42] / 1e9, gpu(pid), main_thread(pid)], w[9] / 1e6


def hide(pid):
    """What Command-H does. `open -j` isn't enough: a window that opens later still shows."""
    ctypes.CDLL("/System/Library/Frameworks/AppKit.framework/AppKit")
    objc = ctypes.CDLL("/usr/lib/libobjc.dylib")
    objc.objc_getClass.restype = objc.sel_registerName.restype = ctypes.c_void_p
    name = lambda text: ctypes.c_void_p(objc.sel_registerName(text))
    send = lambda result, *kinds: ctypes.CFUNCTYPE(result, ctypes.c_void_p, ctypes.c_void_p, *kinds)(("objc_msgSend", objc))
    find = send(ctypes.c_void_p, ctypes.c_int)
    app = find(objc.objc_getClass(b"NSRunningApplication"), name(b"runningApplicationWithProcessIdentifier:"), pid)
    if app: send(ctypes.c_bool)(app, name(b"hide"))  # says no even when it works; the GPU time tells


def executable(app):
    folder = os.path.join(app, "Contents/MacOS")
    return os.path.join(folder, os.listdir(folder)[0])


def running(path):
    out = subprocess.run(["pgrep", "-f", path], capture_output=True, text=True).stdout
    return {int(p) for p in out.split()}


args, state, seconds, wait, opens, place, history, draws, days = sys.argv[1:], "visible", 12.0, 8.0, set(), None, None, None, None
while args and args[0].startswith("-"):
    if args[0] == "-s": state = args[1]
    elif args[0] == "-t": seconds = float(args[1])
    elif args[0] == "-w": wait = float(args[1])
    elif args[0] == "-o": place = args[1]
    elif args[0] == "-l": history = os.path.abspath(args[1])
    elif args[0] == "-d": draws = args[1]
    elif args[0] == "-p": days = args[1]
    elif args[0] in ("-e", "-i", "-r") and args[1] == "yes": opens.add(args[0])
    else: raise SystemExit(__doc__)
    args = args[2:]
if not args or state not in ("visible", "hidden", "icon", "scroll"): raise SystemExit(__doc__)
apps = [os.path.abspath(a) for a in args]
if subprocess.run(["pgrep", "-xq", "Metron"]).returncode == 0: raise SystemExit("Quit Metron first.")

folder = tempfile.mkdtemp()
settings = os.path.join(folder, "settings.json")
total, memory, wall, awake = {a: [0.0] * 5 for a in apps}, {a: 0.0 for a in apps}, 0.0, None
if "-e" in opens: SETTINGS["showsEvents"] = True
if state == "icon": SETTINGS["showsMenuBar"] = True
if state == "scroll": SETTINGS["scope"] = "all"
orders = [apps, apps[::-1]] if len(apps) > 1 and wait < 60 else [apps]
try:
    awake = subprocess.Popen(["caffeinate", "-d"])
    for order in orders:
        pids = {}
        try:
            for app in order:
                with open(settings, "w") as file: json.dump(SETTINGS, file)
                extra = ["-aside", "-settings", settings]
                if state == "icon": extra += ["-closed"]
                if state == "scroll": extra += ["-scroll"]
                if "-i" in opens: extra += ["-inspect"]
                if place: extra += ["-open", place]
                if history: extra += ["-history", history]
                if draws: extra += ["-draw", draws]
                if days: extra += ["-span", days]
                if "-r" in opens: extra += ["-record", folder]
                subprocess.check_call(["open", "-n", "-g", app, "--args"] + extra)
                end = time.time() + 10
                while not running(executable(app)):
                    if time.time() > end: raise SystemExit(f"{app} didn't start")
                    time.sleep(0.1)
                pids[app] = running(executable(app)).pop()
            if state == "hidden":
                time.sleep(3)
                for pid in pids.values(): hide(pid)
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
    if "-r" in opens: print("recorded:", *(f"{f} {sum(1 for _ in open(os.path.join(folder, f)))} lines" for f in os.listdir(folder) if f.endswith(".csv")))
    shutil.rmtree(folder)

print(f"{state}: CPU %   drawing %   M instr/s   CPU mW   GPU %   memory MB")
for app in apps:
    cpu, instructions, energy, gpu_time, drawing = total[app]
    print(f"{cpu * 100 / wall:14.2f} {drawing * 100 / wall:11.2f} {instructions / 1e6 / wall:11.0f} {energy * 1000 / wall:8.1f} "
          f"{gpu_time * 100 / wall:7.2f} {memory[app]:11.0f}   {os.path.relpath(app)}")
    if state in ("hidden", "icon") and gpu_time * 100 / wall >= 0.01: raise SystemExit("It wasn't hidden: these figures don't count.")
