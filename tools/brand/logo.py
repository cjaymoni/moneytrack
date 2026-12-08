"""Draws the moneytrack logo (the cedi sign whose stroke is the security thread).

Writes the mark, a small-size cut and the wordmark lockups as SVG into the
folder given as the only argument. The wordmark is outlined from the app's own
Hanken Grotesk at weight 700, so it needs fontTools:

    python3 -m venv .venv && .venv/bin/pip install fonttools
    .venv/bin/python tools/brand/logo.py design/brand

With --app-icons it writes only the app icons, from the small cut, and needs
nothing beyond Python: the square tiles iOS masks itself, as SVG, and Android's
adaptive icon layers as vector drawables. tools/brand/app-icons.sh runs it and
renders the iOS PNGs.

    python3 tools/brand/logo.py --app-icons design/brand android/app/src/main/res
"""
import math
import os
import sys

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


# The small cut, which launcher and home-screen sizes use: a heavier C, a wider thread and
# no hairline trace, which would vanish below about 64 px.
SMALL_CEDI = (150, 50)
SMALL_THREAD = (512, 76, [(140, 300), (390, 634), (724, 884)])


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


def cedi_path(gap_deg):
    """The path data of the open C of the cedi sign, centred on the 1024 tile."""
    cx = cy = 512
    radius = 250
    a, b = math.radians(-gap_deg), math.radians(gap_deg)
    sx, sy = cx + radius * math.cos(a), cy + radius * math.sin(a)
    ex, ey = cx + radius * math.cos(b), cy + radius * math.sin(b)
    return f"M{sx:.1f} {sy:.1f} A{radius} {radius} 0 1 0 {ex:.1f} {ey:.1f}"


def cedi(stroke, gap_deg):
    """The open C of the cedi sign, centred on the 1024 tile."""
    return (f'<path d="{cedi_path(gap_deg)}" fill="none" '
            f'stroke="{CREAM}" stroke-width="{stroke}" stroke-linecap="round"/>')


def mark_body(small=False):
    if small:
        return cedi(*SMALL_CEDI) + "\n" + thread(*SMALL_THREAD, trace=False)
    return cedi(128, 48) + "\n" + thread(512, 58, [(150, 300), (395, 629), (724, 874)])


def mark(scheme="light", small=False):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">\n'
            f'{defs(scheme)}\n<rect width="1024" height="1024" rx="230" fill="url(#field)"/>\n'
            f'{mark_body(small)}\n</svg>\n')


def app_icon(scheme="light"):
    """The small cut on a square, unrounded tile: iOS rounds an app icon's corners itself, and
    a tile that arrives rounded shows its own corners inside the system's."""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">\n'
            f'{defs(scheme)}\n<rect width="1024" height="1024" fill="url(#field)"/>\n'
            f'{mark_body(small=True)}\n</svg>\n')


# Android's adaptive icon is a 108 dp square of which the launcher shows the middle 72 dp,
# masked to its own shape. The 1024 tile is drawn onto those 72 dp, so the mark sits on the
# icon as it does on the iPhone's, well inside the 66 dp every mask keeps.
ANDROID_VIEWPORT = 1536
ANDROID_INSET = (ANDROID_VIEWPORT - 1024) // 2
ANDROID_HEADER = ('<?xml version="1.0" encoding="utf-8"?>\n'
                  '<!-- Written by tools/brand/app-icons.sh from tools/brand/logo.py; change those, not this. -->\n')


def vector(body, aapt=False):
    namespaces = 'xmlns:android="http://schemas.android.com/apk/res/android"'
    if aapt:
        namespaces += '\n    xmlns:aapt="http://schemas.android.com/aapt"'
    return (f'{ANDROID_HEADER}<vector {namespaces}\n'
            f'    android:width="108dp"\n    android:height="108dp"\n'
            f'    android:viewportWidth="{ANDROID_VIEWPORT}"\n    android:viewportHeight="{ANDROID_VIEWPORT}">\n'
            f'{body}</vector>\n')


def linear(attribute, start, end, stops):
    """A vector drawable's linear gradient for attribute, from start to end in viewport units."""
    items = "".join(f'                <item android:offset="{offset}" android:color="{color}" />\n'
                    for offset, color in stops)
    return (f'        <aapt:attr name="{attribute}">\n'
            f'            <gradient android:type="linear"\n'
            f'                android:startX="{start[0]:g}" android:startY="{start[1]:g}"\n'
            f'                android:endX="{end[0]:g}" android:endY="{end[1]:g}">\n'
            f'{items}            </gradient>\n        </aapt:attr>\n')


def rounded_rect(x, y, width, height, radius):
    """Path data for a rectangle with rounded corners: vector drawables have no rect."""
    return (f"M{x + radius:g},{y:g} h{width - 2 * radius:g} a{radius:g},{radius:g} 0 0 1 {radius:g},{radius:g} "
            f"v{height - 2 * radius:g} a{radius:g},{radius:g} 0 0 1 -{radius:g},{radius:g} "
            f"h-{width - 2 * radius:g} a{radius:g},{radius:g} 0 0 1 -{radius:g},-{radius:g} "
            f"v-{height - 2 * radius:g} a{radius:g},{radius:g} 0 0 1 {radius:g},-{radius:g} z")


def windows():
    """The thread's windows in the small cut, as (x, y, width, height, corner radius)."""
    x, width, spans = SMALL_THREAD
    return [(x - width / 2, top, width, bottom - top, round(width * 0.2)) for top, bottom in spans]


def android_background():
    top, bottom = FIELD["light"]
    # The field's gradient runs over the shown 72 dp, as it does over the iPhone's tile.
    start = (ANDROID_INSET, ANDROID_INSET)
    end = (ANDROID_INSET + 0.34 * 1024, ANDROID_INSET + 1024)
    body = (f'    <path android:pathData="M0,0 h{ANDROID_VIEWPORT} v{ANDROID_VIEWPORT} h-{ANDROID_VIEWPORT} z">\n'
            f'{linear("android:fillColor", start, end, [(0, top), (1, bottom)])}    </path>\n')
    return vector(body, aapt=True)


def android_foreground():
    stroke, gap = SMALL_CEDI
    parts = [f'        <path android:pathData="{cedi_path(gap)}"\n'
             f'            android:strokeColor="{CREAM}" android:strokeWidth="{stroke}"\n'
             f'            android:strokeLineCap="round" />\n']
    gold = [(0, "#B88A2A"), (0.45, "#E2BC5E"), (1, "#B88A2A")]
    for x, y, width, height, radius in windows():
        parts.append(f'        <path android:pathData="{rounded_rect(x, y, width, height, radius)}"\n'
                     f'            android:strokeColor="{INK}" android:strokeAlpha="0.3" android:strokeWidth="3">\n'
                     + linear("android:fillColor", (x, y), (x + width, y), gold).replace("\n        ", "\n            ")
                     .replace("        <aapt", "            <aapt", 1)
                     + '        </path>\n')
    body = (f'    <group android:translateX="{ANDROID_INSET}" android:translateY="{ANDROID_INSET}">\n'
            f'{"".join(parts)}    </group>\n')
    return vector(body, aapt=True)


def android_monochrome():
    """For Android 13's themed icons, which tint one shape. The C is drawn fainter than the
    thread so the windows still read where they cross it."""
    stroke, gap = SMALL_CEDI
    parts = [f'        <path android:pathData="{cedi_path(gap)}"\n'
             f'            android:strokeColor="#FFFFFF" android:strokeAlpha="0.6"\n'
             f'            android:strokeWidth="{stroke}" android:strokeLineCap="round" />\n']
    for x, y, width, height, radius in windows():
        parts.append(f'        <path android:pathData="{rounded_rect(x, y, width, height, radius)}"\n'
                     f'            android:fillColor="#FFFFFF" />\n')
    body = (f'    <group android:translateX="{ANDROID_INSET}" android:translateY="{ANDROID_INSET}">\n'
            f'{"".join(parts)}    </group>\n')
    return vector(body)


ADAPTIVE_ICON = (ANDROID_HEADER + '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
                 '    <background android:drawable="@drawable/ic_launcher_background" />\n'
                 '    <foreground android:drawable="@drawable/ic_launcher_foreground" />\n'
                 '    <monochrome android:drawable="@drawable/ic_launcher_monochrome" />\n'
                 '</adaptive-icon>\n')


def write(out_dir, files):
    for name, text in files.items():
        path = os.path.join(out_dir, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as handle:
            handle.write(text)
        print(path)


def app_icons(design_dir, res_dir):
    write(design_dir, {
        "moneytrack-app-icon.svg": app_icon(),
        "moneytrack-app-icon-dark.svg": app_icon("dark"),
    })
    write(res_dir, {
        "drawable/ic_launcher_background.xml": android_background(),
        "drawable/ic_launcher_foreground.xml": android_foreground(),
        "drawable/ic_launcher_monochrome.xml": android_monochrome(),
        # minSdk is 26, the first with adaptive icons, so no bitmap fallbacks are needed.
        "mipmap-anydpi/ic_launcher.xml": ADAPTIVE_ICON,
        "mipmap-anydpi/ic_launcher_round.xml": ADAPTIVE_ICON,
    })


def outline(font, text, size, tracking, x, baseline):
    """Each glyph of text as an SVG path, positioned at x on baseline, scaled to size px."""
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen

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
    # Only the lockups need fontTools; --app-icons runs without it.
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont

    os.makedirs(out_dir, exist_ok=True)
    font = instantiateVariableFont(TTFont(FONT), {"wght": 700})
    files = {
        "moneytrack-mark.svg": mark(),
        "moneytrack-mark-dark.svg": mark("dark"),
        "moneytrack-mark-small.svg": mark(small=True),
        "moneytrack-lockup.svg": lockup(font, "light"),
        "moneytrack-lockup-dark.svg": lockup(font, "dark"),
        "moneytrack-app-icon.svg": app_icon(),
        "moneytrack-app-icon-dark.svg": app_icon("dark"),
    }
    write(out_dir, files)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--app-icons":
        app_icons(sys.argv[2], sys.argv[3])
    elif len(sys.argv) == 2:
        main(sys.argv[1])
    else:
        sys.exit("usage: logo.py OUTPUT_DIR\n       logo.py --app-icons DESIGN_DIR ANDROID_RES_DIR")
