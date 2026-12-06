"""Draws the moneytrack logo (the cedi sign whose stroke is the security thread).

Writes the mark, a small-size cut and the wordmark lockups as SVG into the
folder given as the only argument. The wordmark is outlined from the app's own
Hanken Grotesk at weight 700, so it needs fontTools:

    python3 -m venv .venv && .venv/bin/pip install fonttools
    .venv/bin/python tools/brand/logo.py design/brand
"""
import math
import os
import sys

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

FONT = os.path.join(os.path.dirname(__file__), "../../android/app/src/main/res/font/hanken_grotesk.ttf")
CREAM, INK = "#F2F6EE", "#0A1D16"
# DESIGN.md tokens: field-highlight → note, and their dark-scheme pair.
FIELD = {"light": ("#13604A", "#0E4A38"), "dark": ("#155642", "#0D3A2C")}
WORD = {"light": (INK, "#775310"), "dark": ("#E9F0EA", "#E3BF6A")}


def defs(scheme):
    top, bottom = FIELD[scheme]
    return f'''<defs>
<linearGradient id="field" x1="0" y1="0" x2="0.34" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>
<linearGradient id="gold" x1="0" x2="1"><stop offset="0" stop-color="#B88A2A"/><stop offset="0.45" stop-color="#E2BC5E"/><stop offset="1" stop-color="#B88A2A"/></linearGradient>
</defs>'''


def thread(x, width, windows, trace=True):
    """Gold windows where the thread surfaces; a faint trace where it runs under the paper."""
    parts = []
    if trace:
        parts.append(f'<line x1="{x}" y1="{windows[0][0]}" x2="{x}" y2="{windows[-1][1]}" '
                     'stroke="#E2BC5E" stroke-opacity="0.4" stroke-width="5" stroke-dasharray="10 12"/>')
    for top, bottom in windows:
        parts.append(f'<rect x="{x - width / 2}" y="{top}" width="{width}" height="{bottom - top}" '
                     f'rx="{width * 0.2:.0f}" fill="url(#gold)" stroke="{INK}" stroke-opacity="0.3" stroke-width="3"/>')
    return "\n".join(parts)


def cedi(stroke, gap_deg):
    """The open C of the cedi sign, centred on the 1024 tile."""
    cx = cy = 512
    radius = 250
    a, b = math.radians(-gap_deg), math.radians(gap_deg)
    sx, sy = cx + radius * math.cos(a), cy + radius * math.sin(a)
    ex, ey = cx + radius * math.cos(b), cy + radius * math.sin(b)
    return (f'<path d="M{sx:.1f} {sy:.1f} A{radius} {radius} 0 1 0 {ex:.1f} {ey:.1f}" fill="none" '
            f'stroke="{CREAM}" stroke-width="{stroke}" stroke-linecap="round"/>')


def mark_body(small=False):
    if small:  # Launcher and favicon sizes: heavier C, wider thread, no hairline trace.
        return cedi(150, 50) + "\n" + thread(512, 76, [(140, 300), (390, 634), (724, 884)], trace=False)
    return cedi(128, 48) + "\n" + thread(512, 58, [(150, 300), (395, 629), (724, 874)])


def mark(scheme="light", small=False):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">\n'
            f'{defs(scheme)}\n<rect width="1024" height="1024" rx="230" fill="url(#field)"/>\n'
            f'{mark_body(small)}\n</svg>\n')


def outline(font, text, size, tracking, x, baseline):
    """Each glyph of text as an SVG path, positioned at x on baseline, scaled to size px."""
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    scale = size / font["head"].unitsPerEm
    paths = []
    for char in text:
        name = cmap[ord(char)]
        pen = SVGPathPen(glyphs)
        glyphs[name].draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
        paths.append(pen.getCommands())
        x += glyphs[name].width * scale + tracking
    return " ".join(paths), x


def lockup(font, scheme):
    ink, gold = WORD[scheme]
    money, end = outline(font, "money", 128, -3, 330, 192)
    track, end = outline(font, "track", 128, -3, end, 192)
    width = math.ceil(end + 30)
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 300" width="{width}" height="300">\n'
            f'{defs(scheme)}\n<g transform="translate(20 20) scale({260 / 1024})">'
            f'<rect width="1024" height="1024" rx="230" fill="url(#field)"/>\n{mark_body()}</g>\n'
            f'<path d="{money}" fill="{ink}"/>\n<path d="{track}" fill="{gold}"/>\n</svg>\n')


def main(out_dir):
    os.makedirs(out_dir, exist_ok=True)
    font = instantiateVariableFont(TTFont(FONT), {"wght": 700})
    files = {
        "moneytrack-mark.svg": mark(),
        "moneytrack-mark-dark.svg": mark("dark"),
        "moneytrack-mark-small.svg": mark(small=True),
        "moneytrack-lockup.svg": lockup(font, "light"),
        "moneytrack-lockup-dark.svg": lockup(font, "dark"),
    }
    for name, svg in files.items():
        with open(os.path.join(out_dir, name), "w") as handle:
            handle.write(svg)
        print(name)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: logo.py OUTPUT_DIR")
    main(sys.argv[1])
