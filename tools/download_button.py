"""Draws the download button of README.md, white for the dark GitHub and black for the light one.

    python tools/download_button.py

The words are shapes of Sweep's own letters: GitHub shows a picture without any fonts."""
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
WORDS, SIZE, HEIGHT = "Download for Windows", 17, 50
font = TTFont(ROOT / "app/fonts/SweepText-SemiBold.ttf")
glyphs, cmap, k = font.getGlyphSet(), font.getBestCmap(), SIZE / font["head"].unitsPerEm
x, shapes = 54.0, []
for c in WORDS:
    pen = SVGPathPen(glyphs, lambda v: f"{v:.2f}".rstrip("0").rstrip("."))
    glyphs[cmap[ord(c)]].draw(TransformPen(pen, (k, 0, 0, -k, x, HEIGHT / 2 + SIZE * 0.36)))
    shapes.append(pen.getCommands())
    x += font["hmtx"][cmap[ord(c)]][0] * k
width = round(x + 26)
for name, back, ink in (("dark", "#f4f2ee", "#131315"), ("light", "#18181b", "#ffffff")):
    (ROOT / f"docs/download-{name}.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{HEIGHT}" viewBox="0 0 {width} {HEIGHT}" role="img" aria-label="{WORDS}">'
        f'<rect width="{width}" height="{HEIGHT}" rx="11" fill="{back}"/>'
        f'<path transform="translate(24 15) scale(.833)" fill="none" stroke="{ink}" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" '
        f'd="M12 15V3M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5"/>'
        f'<path fill="{ink}" d="{"".join(shapes)}"/></svg>\n', "utf-8")
print(width, HEIGHT)
