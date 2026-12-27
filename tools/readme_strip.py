"""Draws the four numbers under the title of README.md, light letters for the dark GitHub and dark ones for the light.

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
FONTS = {name: TTFont(ROOT / f"app/fonts/{name}.ttf") for name in ("SweepDisplay-Medium", "SweepText-Regular")}


def line(text: str, font: str, size: float, middle: float, y: float) -> str:
    font = FONTS[font]
    glyphs, cmap, k = font.getGlyphSet(), font.getBestCmap(), size / font["head"].unitsPerEm
    widths = [font["hmtx"][cmap[ord(c)]][0] * k for c in text]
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
