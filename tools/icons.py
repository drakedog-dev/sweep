"""Turns Lucide icons (ISC licence, https://lucide.dev) into one Rust file with their outlines.

    python tools/icons.py FOLDER_WITH_LUCIDE_SVG_FILES

Every shape becomes path commands on a 24 x 24 field, so the window draws them sharp at any size and in any colour."""
import re
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "app" / "src" / "icons.rs"
NAMES = """layout-grid trash-2 hard-drive database folder-x box circle-arrow-up download blocks power timer eye-off radar cog
sliders-horizontal history settings refresh-cw check-check archive archive-restore cpu copy
search chevron-left list-checks rotate-ccw eraser undo-2 monitor memory-stick circle-check triangle-alert sun-moon languages
folder file layout-panel-left""".split()


def number(x: float) -> str:
    return f"{x:.3f}".rstrip("0").rstrip(".")


def outline(tag: str, a: dict[str, str]) -> str:
    f = {k: float(v) for k, v in a.items() if re.fullmatch(r"-?[\d.]+", v)}
    n = number
    if tag == "path":
        # A small m at the start means the same as a large one, but only while the shape stands alone
        x, y, rest = re.match(r"[Mm]\s*(-?[\d.]+)[\s,]*(-?[\d.]+)(.*)", a["d"], re.S).groups()
        line = "l" if a["d"][0] == "m" else "L"
        return f"M{x} {y}" + (line if re.match(r"[\s,]*[-\d.]", rest) else "") + rest.strip()
    if tag == "line":
        return f"M{n(f['x1'])} {n(f['y1'])}L{n(f['x2'])} {n(f['y2'])}"
    if tag in ("polyline", "polygon"):
        p = re.findall(r"-?[\d.]+", a["points"])
        return "M" + "L".join(f"{x} {y}" for x, y in zip(p[::2], p[1::2], strict=True)) + ("Z" if tag == "polygon" else "")
    if tag in ("circle", "ellipse"):
        x, y, rx, ry = f["cx"], f["cy"], f.get("r", f.get("rx")), f.get("r", f.get("ry"))
        half = f"a{n(rx)} {n(ry)} 0 1 0 "
        return f"M{n(x - rx)} {n(y)}{half}{n(2 * rx)} 0{half}{n(-2 * rx)} 0Z"
    if tag == "rect":
        x, y, w, h, r = f.get("x", 0), f.get("y", 0), f["width"], f["height"], f.get("rx", f.get("ry", 0))
        arc = lambda dx, dy: f"a{n(r)} {n(r)} 0 0 1 {n(dx)} {n(dy)}" if r else ""  # noqa: E731
        return (f"M{n(x + r)} {n(y)}h{n(w - 2 * r)}{arc(r, r)}v{n(h - 2 * r)}{arc(-r, r)}"
                f"h{n(2 * r - w)}{arc(-r, -r)}v{n(2 * r - h)}{arc(r, -r)}Z")
    raise SystemExit(f"unknown shape: {tag}")


def main() -> None:
    folder = Path(sys.argv[1])
    lines = ["//! Outlines of the Lucide icons (ISC licence) on a 24 x 24 field. Made by `tools/icons.py`.", ""]
    for name in NAMES:
        svg = re.sub(r"<!--.*?-->", "", (folder / f"{name}.svg").read_text(encoding="utf-8"), flags=re.S)
        shapes = re.findall(r"<(path|line|polyline|polygon|circle|ellipse|rect)\b([^>]*?)/?>", svg)
        d = " ".join(outline(t, dict(re.findall(r'([\w-]+)="([^"]*)"', a))) for t, a in shapes)
        const = re.sub(r"\W", "_", name).upper()
        lines += [f"pub const {const}: &str =", f'    "{d}";']
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{len(NAMES)} icons, {OUT.stat().st_size} bytes")


main()
