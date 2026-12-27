"""Runs the scans of Sweep 1.x (Python) and of the Rust core on the same Windows PC and compares what they found.

    python rust/tools/compare.py rust/target/release/sweep-cli.exe

Files come and go while this runs, so an item counts as a difference only if it still fits after a second look."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "app"))
from sweep import cleaner, extras  # noqa: E402
from sweep import platform as P  # noqa: E402

CLI, DATA = sys.argv[1], tempfile.mkdtemp(prefix="sweep-compare-")
bad = 0


def rust(*args: str):
    r = subprocess.run([CLI, "--data", DATA, *args], capture_output=True, encoding="utf-8")
    if r.returncode:
        raise SystemExit(f"{args}: {r.stderr}")
    return json.loads(r.stdout)


def low(paths) -> set[str]:
    return {str(p).lower() for p in paths}


def report(what: str, py: set[str], rs: set[str], extra: str = ""):
    global bad
    only_py, only_rs = sorted(x for x in py - rs if os.path.lexists(x) or "\\" not in x or x.startswith("hk")), sorted(rs - py)
    same = not only_py and not only_rs
    bad += not same
    print(f"{'OK  ' if same else 'DIFF'} {what}: {len(py)} and {len(rs)} items {extra}")
    for name, items in (("only 1.x ", only_py), ("only Rust", only_rs)):
        for x in items[:8]:
            print(f"       {name} {x}")


print("== junk")
t = time.time()
py = {c.id: (cleaner.scan(c), low(cleaner._items(c))) for c in cleaner.CATEGORIES}
py_secs = time.time() - t
rs = rust("junk")
rows = {r["id"]: r for r in rs["rows"]}
print(f"     1.x {py_secs:.2f} s, Rust {rs['seconds']:.2f} s")
assert list(py) == list(rows), "the same categories in the same order"
for cid, (size, items) in py.items():
    r = rows[cid]
    report(f"junk {cid}", items, low(r["items"]), f"({size / 2**20:.1f} and {r['bytes'] / 2**20:.1f} MB)")
    if abs(size - r["bytes"]) > max(2**20, size * 0.02):
        print(f"DIFF   sizes of {cid} differ")
        bad += 1

print("== registry")
t = time.time()
found = {}
for c in extras.REG_CATEGORIES:
    keys = ",".join(f"'{k}'" for k in c.keys)
    got = P.ps_json(extras._REG_PS + f"Find @({keys}) '{c.mode}'", 60) or []
    got = got if isinstance(got, list) else [got]
    got = [x for g in got for x in (g if isinstance(g, list) else [g])]
    found[c.id] = {f"{g['Key']}|{g['Value'] or ''}".lower() for g in got}
py_secs = time.time() - t
rs = rust("registry")
print(f"     1.x {py_secs:.2f} s, Rust {rs['seconds']:.2f} s")
for r in rs["rows"]:
    if r["id"] == "mru":      # 1.x counts whole lists, the Rust core counts the entries in them
        mine = {f["backup"].lower() + "|" for f in r["found"]}
    else:
        mine = {f"{f['key']}|{f['value'] or ''}".lower() for f in r["found"]}
    report(f"registry {r['id']}", found[r["id"]], mine)

print("== drives")
vols, rvols = {v["letter"] for v in extras.volumes()}, {v["letter"] for v in rust("volumes")}
print(f"     1.x {sorted(vols)}, Rust {sorted(rvols)}")
t = time.time()
py_c = extras.drive_junk("C")
py_secs = time.time() - t
rs = rust("drive", "C")
print(f"     C: 1.x {py_secs:.1f} s, Rust {rs['seconds']:.1f} s")
for k in ("tmp", "logs", "thumbs", "oldwin"):
    report(f"drive C {k}", low(py_c[k]["paths"]), low(rs["piles"][k]["paths"]),
           f"({py_c[k]['size'] / 2**20:.1f} and {rs['piles'][k]['bytes'] / 2**20:.1f} MB)")

print("differences:", bad)
sys.exit(1 if bad else 0)
