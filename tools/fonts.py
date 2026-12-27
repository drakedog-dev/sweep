"""Makes the three cuts and the display cut of Inter that Sweep carries in itself.

    python tools/fonts.py InterVariable.woff2          (https://rsms.me/inter/, SIL Open Font License 1.1)

Slint cannot ask a font for its features, so they are built in: the plain a, figures of equal width in the text cuts,
and letters set a hair closer together. Only Latin, Cyrillic, Greek and common signs are kept."""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._g_l_y_f import Glyph
from fontTools.varLib.instancer import instantiateVariableFont

OUT = Path(__file__).resolve().parent.parent / "app" / "fonts"
CUTS = [  # family, name of the weight, its number for Slint, weight and optical size inside Inter, equal figures, tighter by
    ("Sweep Text", "Regular", 400, 440, 14, True, 0.010),
    ("Sweep Text", "Medium", 500, 530, 14, True, 0.011),
    ("Sweep Text", "SemiBold", 600, 620, 16, True, 0.014),
    ("Sweep Display", "Medium", 500, 550, 32, False, 0.036),
]
RANGES = [(0x20, 0x7E), (0xA0, 0x24F), (0x2BB, 0x2DD), (0x300, 0x30C), (0x370, 0x3FF), (0x400, 0x52F), (0x1E80, 0x1E9E),
          (0x2010, 0x2044), (0x2070, 0x209F), (0x20A0, 0x20BF), (0x2100, 0x214D), (0x2190, 0x2199), (0x2200, 0x2265), (0xFB00, 0xFB06)]


def swapped(font: TTFont, tag: str) -> dict[str, str]:
    """Which glyph a feature puts in place of which."""
    gsub, out = font["GSUB"].table, {}
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag == tag:
            for n in record.Feature.LookupListIndex:
                for table in gsub.LookupList.Lookup[n].SubTable:
                    table = getattr(table, "ExtSubTable", table)
                    if hasattr(table, "mapping"):
                        out.update(table.mapping)
    return out


for family, style, weight, wght, opsz, equal, tight in CUTS:
    font = TTFont(sys.argv[1])
    other = swapped(font, "cv11")
    if equal:
        # Only the figures: Inter also has a space, a comma and a hyphen as wide as a figure, and words fall apart with them
        figures = {font.getBestCmap()[code] for code in range(0x30, 0x3A)}
        other |= {name: wide for name, wide in swapped(font, "tnum").items() if name in figures}
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap = {code: other.get(name, name) for code, name in table.cmap.items()}
    font = instantiateVariableFont(font, {"wght": wght, "opsz": opsz})
    options = subset.Options(layout_features=["kern", "mark", "mkmk", "ccmp", "locl", "case"], name_IDs=[0, 1, 2, 3, 4, 5, 6, 13, 14, 16, 17], hinting=False)
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=[c for a, b in RANGES for c in range(a, b + 1)])
    cutter.subset(font)
    closer = round(tight * font["head"].unitsPerEm)
    font["hmtx"].metrics = {g: (max(0, w - closer) if w else 0, side) for g, (w, side) in font["hmtx"].metrics.items()}
    # Signs that only say where a line may break: a glyph without anything in it
    font.setGlyphOrder([*font.getGlyphOrder(), "nothing"])
    font["glyf"].glyphs["nothing"] = Glyph()
    font["glyf"].glyphOrder = font.getGlyphOrder()
    font["hmtx"].metrics["nothing"] = (0, 0)
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap |= {0x200B: "nothing", 0x2060: "nothing"}
    names = font["name"]
    names.names = [n for n in names.names if n.nameID in (0, 5, 13, 14)]
    plain = family.replace(" ", "")
    for number, text in {1: f"{family} {style}" if style not in ("Regular",) else family, 2: "Regular", 3: f"{plain}-{style}; made from Inter",
                         4: f"{family} {style}", 6: f"{plain}-{style}", 16: family, 17: style}.items():
        names.setName(text, number, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    font["OS/2"].fsSelection = font["OS/2"].fsSelection & ~0x21 | 0x40
    font["head"].macStyle = 0
    if "STAT" in font:
        del font["STAT"]
    font.flavor = None  # Out of the packing for the web: Windows and Slint read plain TrueType only
    file = OUT / f"{plain}-{style}.ttf"
    font.save(file)
    print(file.name, file.stat().st_size // 1024, "KB")
