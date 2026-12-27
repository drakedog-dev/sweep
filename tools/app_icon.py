"""Draws Sweep's icon at every size Windows asks for: app/sweep.ico, and docs/logo.png for the README.

    pip install cairocffi pillow
    python tools/app_icon.py

A white eraser on a black tile: it can be seen on a dark and on a light taskbar alike. Every size is drawn anew, small
ones with less air around the mark, so nothing is a blurred copy of a larger picture."""
import io
import re
from pathlib import Path

import cairocffi as cairo
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BODY = ("M8.8 11.6 L18.1 2.3 Q20.7 -.3 23.3 2.3 L29.7 8.7 Q32.3 11.3 29.7 13.9 L20.4 23.2 Z "
        "M6.5 13.9 L18.1 25.5 L14.5 29.1 Q13.6 30 12.4 30 L9.4 30 Q8 30 7 29 L1.7 23.7 Q-.7 21.3 1.7 18.7 Z")
CRUMBS = [(20.5, 25, 5, 1.15), (27.5, 20, 3.8, 0.85)]


def square(c: cairo.Context, x: float, y: float, w: float, r: float) -> None:
    c.new_sub_path()
    for cx, cy, a in ((x + w - r, y + r, -90), (x + w - r, y + w - r, 0), (x + r, y + w - r, 90), (x + r, y + r, 180)):
        c.arc(cx, cy, r, a * 3.14159265 / 180, (a + 90) * 3.14159265 / 180)
    c.close_path()


def body(c: cairo.Context) -> None:
    for word in re.findall(r"([MLQZ])([^MLQZ]*)", BODY):
        n = [float(v) for v in word[1].split()]
        if word[0] == "M":
            c.move_to(*n)
        elif word[0] == "L":
            c.line_to(*n)
        elif word[0] == "Q":
            x, y = c.get_current_point()
            c.curve_to(x + 2 / 3 * (n[0] - x), y + 2 / 3 * (n[1] - y), n[2] + 2 / 3 * (n[0] - n[2]), n[3] + 2 / 3 * (n[1] - n[3]), n[2], n[3])
        else:
            c.close_path()


def draw(size: int) -> Image.Image:
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    c = cairo.Context(surface)
    edge = 0 if size <= 24 else size / 32
    side = size - 2 * edge
    square(c, edge, edge, side, side * 0.225)
    light = cairo.LinearGradient(0, edge, 0, size - edge)
    light.add_color_stop_rgb(0, 0.165, 0.165, 0.175)
    light.add_color_stop_rgb(1, 0.055, 0.055, 0.062)
    c.set_source(light)
    c.fill_preserve()
    # A thin light edge keeps the tile apart from a black taskbar
    if size >= 32:
        c.save()
        c.clip()
        line = max(1.0, size / 96)
        square(c, edge, edge, side, side * 0.225)
        c.set_line_width(line * 2)
        c.set_source_rgba(1, 1, 1, 0.17)
        c.stroke()
        c.restore()
    c.new_path()
    mark = size * (0.70 if size <= 24 else 0.62 if size <= 48 else 0.56)
    c.translate((size - mark) / 2, (size - mark) / 2)
    c.scale(mark / 32, mark / 32)
    c.set_source_rgb(0.973, 0.965, 0.95)
    body(c)
    c.fill()
    for x, y, w, r in CRUMBS:
        square(c, x, y, w, r)
        c.fill()
    out = io.BytesIO()
    surface.write_to_png(out)
    return Image.open(out).convert("RGBA")


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pictures = [draw(s) for s in sizes]
pictures[-1].save(ROOT / "app" / "sweep.ico", sizes=[(s, s) for s in sizes], append_images=pictures[:-1])
(ROOT / "docs").mkdir(exist_ok=True)
draw(512).save(ROOT / "docs" / "logo.png")
print("app/sweep.ico, docs/logo.png")
