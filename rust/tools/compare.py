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
from sweep import boot, cleaner, extras, tweaks, uninstall, updates  # noqa: E402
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
    only_py, only_rs = sorted(x for x in py - rs if os.path.lexists(x) or x[1:3] != ":\\"), sorted(rs - py)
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

print("== programs")
t = time.time()
progs, apps = uninstall.list_programs(), updates.store_apps()
py_secs = time.time() - t
rs = rust("programs")
print(f"     1.x {py_secs:.1f} s, Rust {rs['seconds']:.2f} s")
line = "{} {} quiet={} msi={} at {} icon {}".format
# 2.0 finds pictures where Windows names none
no_icon = {(p["name"], p["version"]) for p in progs if not p["icon"]}
for p in rs["programs"]:
    if (p["name"], p["version"]) in no_icon:
        p["icon"] = ""
report("installed programs", {line(p["name"], p["version"], p["quiet"], p["msi"], p["location"], p["icon"]).lower() for p in progs},
       {line(p["name"], p["version"], p["quiet"], p["msi"], p["location"], p["icon"]).lower() for p in rs["programs"]})
report("Store apps", {a["name"].lower() for a in apps}, {a["name"].lower() for a in rs["store"]})
icons = {a["name"]: a["icon"].lower() for a in apps}
report("Store icons", {f"{n} {i}" for n, i in icons.items()}, {f"{a['name']} {(a['icon'] or '').lower()}" for a in rs["store"] if a["name"] in icons})



def timed(what: str, old, *command: str):
    """The same question to both; prints how long each took."""
    t = time.time()
    a = old()
    secs = time.time() - t
    b = rust(*command)
    print(f"== {what}\n     1.x {secs:.1f} s, Rust {b['seconds']:.2f} s")
    return a, b


a, b = timed("privacy", lambda: {p.id: tweaks.privacy_state(p) for p in tweaks.PRIVACY}, "privacy")
report("privacy", {f"{k} {v}" for k, v in a.items()}, {f"{r['id']} {r['off']}" for r in b["rows"]})
a, b = timed("services", lambda: {s.name: tweaks.service_state(s.name) for s in tweaks.SERVICES}, "services")
report("services", {f"{k} {v}" for k, v in a.items()}, {f"{r['name']} {r['on']}" for r in b["rows"]})
a, b = timed("startup", tweaks.startup_entries, "startup")
report("startup", {f"{e['source']}|{e['name']}|{e.get('display') or e['name']}|{e['enabled']}|{e['command'].strip().lower()}" for e in a},
       {f"{e['source']}|{e['name']}|{e['title']}|{e['enabled']}|{e['command'].lower()}" for e in b["rows"]})
a, b = timed("built-in apps", extras.installed_bloat, "apps")
report("built-in apps", {f"{x['id']} {sorted(x['defaultFor'])}" for x in a}, {f"{x['id']} {sorted(x['opens'])}" for x in b["rows"]})
a, b = timed("start of Windows", lambda: boot.analyse(boot.read_events()), "boot")
report("start of Windows", {f"{x['total']} {x['main']} {x['post']}" for x in a["boots"]} | {f"{c['name']} {c['kind']} {c['avg']} {c['count']}" for c in a["culprits"]},
       {f"{x['total']} {x['main']} {x['post']}" for x in b["report"]["boots"]} | {f"{c['name']} {c['kind']} {c['average']} {c['times']}" for c in b["report"]["culprits"]})
a, b = timed("system", extras.system_info, "system")
i, prof = b["info"], extras.pc_profile(a)
one_space = lambda s: " ".join(str(s).split())  # noqa: E731
report("system", {f"cpu {one_space(a['cpu'])}", f"cores {a['cores']} {a['threads']}", f"ram {a['ram_total']}", f"board {one_space(a['board'])}",
                  f"laptop {a['laptop']}", f"disks {len(a['disks'])}", f"modules {sorted(m['size'] for m in a['mods'])}", f"class {prof['class']}"},
       {f"cpu {i['processor']}", f"cores {i['cores']} {i['threads']}", f"ram {i['memory']['total']}", f"board {i['board']}",
        f"laptop {i['laptop']}", f"disks {len(i['disks'])}", f"modules {sorted(m['bytes'] for m in i['modules'])}", f"class {b['profile']['class']}"})
print("    ", a["os"], "|", i["windows"], i["build"], "|", a["disks"], "|", i["disks"], "|", a["gpu"], "|", i["graphics"])

NAMES = {"folder": "folder", "shortcut": "shortcut", "reg": "key", "run": "startup", "task": "task", "service": "service"}
some = progs[:: max(1, len(progs) // 25)]       # 1.x needs seconds for each
a, b = timed(f"leftovers of {len(some)} programs", lambda: {p["id"].replace("|", "\\"): uninstall.find_leftovers(p) for p in some}, "leftovers")
b = {r["key"].lower(): r for r in b["rows"]}
for key, items in a.items():
    r = b[key.lower()]
    # the Rust core does not list a shortcut separately when the folder it lies in goes as a whole
    whole = tuple(x["path"].lower() + "\\" for x in items if x["kind"] == "folder" and x["exact"])
    items = [x for x in items if x["kind"] != "shortcut" or not x["path"].lower().startswith(whole)]
    report(f"leftovers of {r['name']}", {f"{NAMES[x['kind']]} {x['exact']} {x['path']}".lower() for x in items},
           {f"{x['kind']} {x['exact']} {x['path']}".lower() for x in r["items"]})
gone = rust("gone")
print(f"     traces of programs that are gone ({gone['seconds']:.1f} s):", [(g["name"], [(x["kind"], x["path"]) for x in g["items"]][:4]) for g in gone["rows"]][:12])

print("== updates (winget)")
t = time.time()
res = updates.scan(programs=progs)
py_secs = time.time() - t
rs = rust("updates")
if "error" in rs or res.get("error"):
    print(f"DIFF no list: {res.get('error')}, {rs.get('error')}")
    bad += 1
else:
    print(f"     1.x {py_secs:.0f} s, Rust {rs['seconds']:.0f} s, winget {rs['winget']}")
    a = {r["id"]: r for r in res["items"]}
    b = {r["id"]: r for r in rs["updates"]}
    report("programs to update", set(a), set(b))
    fields = {
        "title": (lambda r: r["title"], lambda r: r["title"]),
        "versions": (lambda r: (r["version"], r["current"], r["available"]), lambda r: (r["version"], r["current"], r["available"])),
        "host": (lambda r: r["host"], lambda r: r["host"]),
        "checksum": (lambda r: r["sha256"], lambda r: r["package"]["sha256"]),
        "publisher": (lambda r: r["publisher"], lambda r: r["package"]["publisher"]),
        "notes": (lambda r: (r["notes"], r["notesUrl"]), lambda r: (r["package"]["notes"], r["package"]["notes_url"])),
        "Windows entry": (lambda r: (r.get("_arp") or {}).get("name"), lambda r: (r["program"] or {}).get("name")),
        "Store app": (lambda r: (r.get("_store") or {}).get("name"), lambda r: (r["store"] or {}).get("name")),
        "look-alike": (lambda r: r["why"] or None, lambda r: r["suspect"]),
        "Store only": (lambda r: r["storeOnly"], lambda r: r["store_only"]),
    }
    for name, (old, new) in fields.items():
        off = [(i, old(a[i]), new(b[i])) for i in a if i in b and old(a[i]) != new(b[i])]
        bad += bool(off)
        print(f"{'DIFF' if off else 'OK  '} {name}")
        for i, x, y in off[:6]:
            print(f"       {i}: {x!r} and {y!r}")
found_py = {(r["name"], r["id"], r["version"]) for r in updates.search("vlc")}
found_rs = {(r["name"], r["id"], r["version"]) for r in rust("search", "vlc")}
report("search vlc", {" | ".join(x) for x in found_py}, {" | ".join(x) for x in found_rs})

print("differences:", bad)
sys.exit(1 if bad else 0)
