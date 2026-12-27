"""Collects the licences of everything that is built into Sweep.exe: installer/THIRD-PARTY.txt.

    python tools/licences.py          (after every change of Cargo.lock)

The installer puts the file next to the program."""
import json
import re
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"

def cargo(*args: str) -> str:
    return subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout


meta = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))
# What the program is linked with, without tools that only run while it is built
tree = cargo("tree", "-p", "sweep-app", "--target", TARGET, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}")
linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
crates = sorted((p for p in meta["packages"] if p["source"] and (p["name"], "v" + p["version"]) in linked), key=lambda p: (p["name"], p["version"]))
texts: dict[str, list[str]] = defaultdict(list)
for p in crates:
    folder = Path(p["manifest_path"]).parent
    files = sorted(f for pattern in ("*", "LICENSES/*") for f in folder.glob(pattern)
                   if f.is_file() and re.match(r"(?i)(licen[sc]e|copying|notice|unlicense|.*royalty-free)", f.name) and "Software-3.0" not in f.name)
    for f in files:
        text = "\n".join(line.rstrip() for line in f.read_text("utf-8", "replace").strip().splitlines())
        texts[text].append(f"{p['name']} {p['version']}")

line = "=" * 100
out = ["Sweep is made with the work of many people. These are the parts built into Sweep.exe, and their licences.", "",
       "Slint is used under the Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0. Made with Slint, https://slint.dev", "",
       "Icons: Lucide, https://lucide.dev, ISC licence. Letters: Inter, https://rsms.me/inter, SIL Open Font License 1.1.", "", line, ""]
out += [f"{p['name']} {p['version']}   {p['license'] or 'see below'}" for p in crates]
extra = [("Lucide", (ROOT / "installer" / "LUCIDE.txt").read_text("utf-8")), ("Inter", (ROOT / "app" / "fonts" / "OFL.txt").read_text("utf-8"))]
for name, text in extra + [(", ".join(sorted(set(who))), text) for text, who in sorted(texts.items(), key=lambda t: t[1])]:
    out += ["", line, name, line, "", text.strip()]
(ROOT / "installer" / "THIRD-PARTY.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
print(len(crates), "crates,", len(texts), "texts,", (ROOT / "installer" / "THIRD-PARTY.txt").stat().st_size // 1024, "KB")
print(sorted({p["license"] or "?" for p in crates}))
print("without a text:", [p["name"] for p in crates if not any(f"{p['name']} {p['version']}" in w for w in texts.values())])
