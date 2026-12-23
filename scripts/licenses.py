#!/usr/bin/env python3
"""Writes the license notices of every package in Metron.app and in the
`metron` command it contains.

Usage: scripts/licenses.py <file>

Reads what Cargo has already downloaded. Stops at a license it doesn't know,
so that a new package gets a look before it ships.
"""
import json, os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = "aarch64-apple-darwin"
# Each allows shipping its package in an MIT-licensed program.
KNOWN = {"MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "ISC", "Zlib",
         "Unicode-3.0", "Unlicense", "CC0-1.0", "BSL-1.0", "MPL-2.0"}
FILES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")
OTHER_CHOICES = ("APACHE", "UNLICENSE", "ZLIB", "BSL", "BOOST", "BSD", "CC0")
MIT = """MIT License

Copyright (c) {who}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def packages(folder, name):
    """What ends up in the program: not what only builds or tests it."""
    out = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET],
                         cwd=folder, capture_output=True, text=True)
    if out.returncode: raise SystemExit(out.stderr)
    meta = json.loads(out.stdout)
    all = {p["id"]: p for p in meta["packages"]}
    needs = {n["id"]: n["deps"] for n in meta["resolve"]["nodes"]}
    seen, rest = set(), [i for i, p in all.items() if p["name"] == name and not p["source"]]
    while rest:
        id = rest.pop()
        if id in seen or any("proc-macro" in t["kind"] for t in all[id]["targets"]): continue
        seen.add(id)
        rest += [d["pkg"] for d in needs[id] if any(k["kind"] is None for k in d["dep_kinds"])]
    # Without a source it is Metron's own, or a copy in `vendor`.
    vendored = os.path.join(ROOT, "vendor") + os.sep
    others = (p for p in (all[i] for i in seen) if p["source"] or p["manifest_path"].startswith(vendored))
    return {(p["name"], p["version"]): p for p in others}


def terms(license):
    """Whether one of several can be chosen, and which there are."""
    parts = [p.strip(" ()") for p in re.split(r"\bOR\b|\bAND\b|/", license)]
    return not re.search(r"\bAND\b", license) and len(parts) > 1, parts


def texts(package):
    folder = os.path.dirname(package["manifest_path"])
    names = sorted(n for n in os.listdir(folder) if n.upper().startswith(FILES))
    names = [n for n in names if os.path.isfile(os.path.join(folder, n))]
    can_choose, _ = terms(package["license"])
    if can_choose and any("MIT" in n.upper() for n in names):
        names = [n for n in names if not any(o in n.upper() for o in OTHER_CHOICES)]
    return [open(os.path.join(folder, n), encoding="utf-8", errors="replace").read().strip() for n in names]


if len(sys.argv) != 2: raise SystemExit(__doc__)
found = packages(os.path.join(ROOT, "app"), "metron-app") | packages(ROOT, "metron-cli")
unknown = [f"{p['name']} {p['version']}: {p['license']}" for p in found.values()
           if not p["license"] or not set(terms(p["license"])[1]) <= KNOWN]
if unknown: raise SystemExit("error: look at these licenses first:\n" + "\n".join(sorted(unknown)))

apache = next(t for p in found.values() for t in texts(p) if "Apache License" in t[:200] and "APPENDIX" in t)
groups = {}
for key, package in sorted(found.items()):
    own = texts(package)
    if not own:
        # Packages that forgot the file: the license they name, in its usual words.
        parts = terms(package["license"])[1]
        who = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in package["authors"]) or f"the {package['name']} developers"
        if "MIT" in parts: own = [MIT.format(who=who)]
        elif "Apache-2.0" in parts: own = [apache]
        else: raise SystemExit(f"error: {package['name']} has no license text ({package['license']})")
    for text in own:
        # The same words with other line breaks are one text.
        groups.setdefault(" ".join(text.split()), (text, []))[1].append(package)

rule = "=" * 78
with open(sys.argv[1], "w", encoding="utf-8") as out:
    print("Metron contains these open-source packages. Each is followed by its license.\n"
          "Their source code is at the addresses given, and on https://crates.io.", file=out)
    for text, members in sorted(groups.values(), key=lambda g: g[1][0]["name"]):
        print(f"\n{rule}", file=out)
        for p in members:
            where = p["repository"] or f"https://crates.io/crates/{p['name']}"
            print(f"{p['name']} {p['version']} ({p['license']}) {where}", file=out)
        print(f"{rule}\n\n{text}", file=out)
print(f"{len(found)} packages, {len(groups)} license texts")
