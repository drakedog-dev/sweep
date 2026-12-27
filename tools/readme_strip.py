"""Draws the badges and the four numbers of README.md, the numbers with light letters for the dark GitHub and dark ones for
the light. The badges are our own files, because those of other sites do not always load.

    python tools/readme_strip.py

The words are shapes of Sweep's own letters: GitHub shows a picture without any fonts. The numbers are measured by the
checks on GitHub's own Windows, see `tools/look.py`."""
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
FACTS = [("0.1 s", "to open the window"), ("8 MB", "the whole installer"), ("30 days", "to change your mind"), ("0", "telemetry, ads, accounts")]
WIDTH, HEIGHT, COLUMN = 960, 118, 240
FONTS = {name: TTFont(ROOT / f"app/fonts/{name}.ttf") for name in ("SweepDisplay-Medium", "SweepText-Regular", "SweepText-Medium")}
BADGES = [("windows", "Windows", "10 and 11"), ("rust", "written in", "Rust"), ("license", "license", "MIT")]


def widths_of(text: str, font: TTFont, size: float) -> list[float]:
    return [font["hmtx"][font.getBestCmap()[ord(c)]][0] * size / font["head"].unitsPerEm for c in text]


def line(text: str, font: str, size: float, middle: float, y: float) -> str:
    font = FONTS[font]
    glyphs, cmap, k = font.getGlyphSet(), font.getBestCmap(), size / font["head"].unitsPerEm
    widths = widths_of(text, font, size)
    x, shapes = middle - sum(widths) / 2, []
    for c, w in zip(text, widths):
        pen = SVGPathPen(glyphs, lambda v: f"{v:.2f}".rstrip("0").rstrip("."))
        glyphs[cmap[ord(c)]].draw(TransformPen(pen, (k, 0, 0, -k, x, y)))
        shapes.append(pen.getCommands())
        x += w
    return "".join(shapes)


for name, ink, pale, rule in (("dark", "#f4f2ee", "#9b9ba3", "#33333a"), ("light", "#18181b", "#66666e", "#dcdce0")):
    big = "".join(line(number, "SweepDisplay-Medium", 42, COLUMN * (n + 0.5), 58) for n, (number, _) in enumerate(FACTS))
    small = "".join(line(words, "SweepText-Regular", 14.5, COLUMN * (n + 0.5), 88) for n, (_, words) in enumerate(FACTS))
    rules = "".join(f"M{COLUMN * n} 26v66" for n in range(1, len(FACTS)))
    label = ". ".join(f"{number} {words}" for number, words in FACTS)
    (ROOT / f"docs/facts-{name}.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" role="img" aria-label="{label}">'
        f'<path fill="none" stroke="{rule}" d="{rules}"/><path fill="{ink}" d="{big}"/><path fill="{pale}" d="{small}"/></svg>\n', "utf-8")

for name, left, right in BADGES:
    a, b = (round(sum(widths_of(text, FONTS["SweepText-Medium"], 11.5)) + 13) for text in (left, right))
    words = line(left, "SweepText-Medium", 11.5, a / 2 + 0.5, 14.1) + line(right, "SweepText-Medium", 11.5, a + b / 2 - 0.5, 14.1)
    (ROOT / f"docs/badge-{name}.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{a + b}" height="20" viewBox="0 0 {a + b} 20" role="img" aria-label="{left} {right}">'
        f'<rect width="{a + b}" height="20" rx="3" fill="#6b6b72"/><path fill="#3a3a3f" d="M3 0H{a}V20H3a3 3 0 0 1-3-3V3a3 3 0 0 1 3-3"/>'
        f'<path fill="#fff" d="{words}"/></svg>\n', "utf-8")
