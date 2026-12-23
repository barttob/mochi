# /// script
# dependencies = ["fonttools", "skia-pathops", "resvg-py", "pillow"]
# ///
"""Makes Mochi's logo, icon and fonts: `uv run assets/make.py`. Downloads the two font families from Google Fonts.

The character is drawn here, by the numbers below; everything in `brand/` and `fonts/` (but the licences) and the
outlines of `Mark::Mochi` and `Mark::MochiGlow` in core/mochi-ui/src/mark.rs (printed) come out of it.
"""

import io
import struct
import urllib.request
from pathlib import Path

import resvg_py
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from pathops import LineCap, LineJoin, Path as Shape, PathVerb, op, PathOp
from PIL import Image

HERE = Path(__file__).parent
GOOGLE = "https://raw.githubusercontent.com/google/fonts/main/ofl/"

# Mochi's near-black, its default white text and the clear blue its controls take.
INK, FACE, GLOW = "#12131c", "#ffffff", "#82a5ff"

# The character, in a box 360 wide and 280 high: closed curves and lines as SVG paths, the glow as a circle.
WIDTH, HEIGHT = 360, 280
BODY = (
    "M 172 48 C 256 48 313 120 313 186 C 313 231 277 250 240 250.5 "
    "C 195 251.5 140 251.5 91 250.5 C 54 249 22 228 22 187 C 22 122 90 48 172 48 Z"
)
FACE_LINES = [
    "M 101 161.5 C 108 144.5 130 144.5 137 158.5",
    "M 163 167 C 165 179.5 188 179.5 190 167",
    "M 216 158.5 C 224 144.5 246 144.5 252 160",
]
# The same face for 24 pixels and less: fewer, thicker lines.
SMALL_FACE_LINES = ["M 92 172 C 98 142 130 142 136 172", "M 206 172 C 212 142 244 142 250 172"]
CIRCLE = (227, 133, 126)


def points(path):
    """Yields (verb, numbers) of an SVG path made of M, C and Z."""
    parts = path.split()
    while parts:
        verb = parts.pop(0)
        count = {"M": 2, "C": 6, "Z": 0}[verb]
        yield verb, [float(parts.pop(0)) for _ in range(count)]


def shape(path):
    out = Shape()
    for verb, n in points(path):
        if verb == "M":
            out.moveTo(*n)
        elif verb == "C":
            out.cubicTo(*n)
        else:
            out.close()
    return out


def stroked(path, width):
    out = shape(path)
    out.stroke(width, LineCap.ROUND_CAP, LineJoin.ROUND_JOIN, 4)
    out.convertConicsToQuads(0.05)
    return out


def circle(x, y, r):
    k = r * 0.5523
    return shape(
        f"M {x + r} {y} C {x + r} {y + k} {x + k} {y + r} {x} {y + r} C {x - k} {y + r} {x - r} {y + k} {x - r} {y} "
        f"C {x - r} {y - k} {x - k} {y - r} {x} {y - r} C {x + k} {y - r} {x + r} {y - k} {x + r} {y} Z"
    )


def steps(path, scale, dx, dy):
    """A shape in the steps `Mark` knows: absolute M, L, C and Z."""
    out, at = [], (0, 0)
    put = lambda p: f"{round(p[0] * scale + dx, 2):g} {round(p[1] * scale + dy, 2):g}"
    for verb, pts in path:
        if verb == PathVerb.MOVE:
            out.append("M " + put(pts[0]))
        elif verb == PathVerb.LINE:
            out.append("L " + put(pts[0]))
        elif verb == PathVerb.QUAD:
            (cx, cy), (x, y) = pts
            a = (at[0] + (cx - at[0]) * 2 / 3, at[1] + (cy - at[1]) * 2 / 3)
            b = (x + (cx - x) * 2 / 3, y + (cy - y) * 2 / 3)
            out.append(f"C {put(a)} {put(b)} {put((x, y))}")
        elif verb == PathVerb.CUBIC:
            out.append("C " + " ".join(map(put, pts)))
        else:
            out.append("Z")
            continue
        at = pts[-1]
    return " ".join(out)


def character(ink, face, small=False):
    line, thin = (34, 27) if small else (29, 14)
    x, y, r = CIRCLE
    lines = "".join(f'<path d="{d}"/>' for d in (SMALL_FACE_LINES if small else FACE_LINES))
    return (
        f'<circle cx="{x}" cy="{y}" r="{r}" fill="{GLOW}"/>'
        f'<path d="{BODY}" fill="{face}" stroke="{ink}" stroke-width="{line}" stroke-linejoin="round"/>'
        f'<g fill="none" stroke="{ink}" stroke-width="{thin}" stroke-linecap="round">{lines}</g>'
    )


def svg(box, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{box}" role="img" aria-label="Mochi">{body}</svg>\n'


def square(ink, face, small=False):
    return svg(f"0 {(HEIGHT - WIDTH) / 2:g} {WIDTH} {WIDTH}", character(ink, face, small))


def word(font, ink):
    """"Mochi" as outlines, the dot of its i in the glow's colour."""
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    scale, x, out = 0.196, 396.0, []
    baseline = 194
    for letter in "Mochı":
        pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
        glyphs[cmap[ord(letter)]].draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
        out.append(pen.getCommands())
        width = glyphs[cmap[ord(letter)]].width * scale
        middle, x = x + width / 2, x + width
    dot = f'<circle cx="{middle:.1f}" cy="{baseline - 0.655 * 196:.1f}" r="20" fill="{GLOW}"/>'
    return f'<path d="{" ".join(out)}" fill="{ink}"/>{dot}', x


def logo(font, ink, face):
    letters, right = word(font, ink)
    return svg(f"0 0 {right + 8:.0f} {HEIGHT}", character(ink, face) + letters)


def ico(sizes):
    """An icon with one picture per size, each drawn at that size: PNG for 256 pixels, plain bitmaps below."""
    pictures = []
    for size in sizes:
        drawn = resvg_py.svg_to_bytes(svg_string=square(INK, FACE, small=size <= 24), width=size, height=size)
        image = Image.open(io.BytesIO(bytes(drawn))).convert("RGBA")
        if size >= 256:
            packed = io.BytesIO()
            image.save(packed, "PNG", optimize=True)
            pictures.append((size, packed.getvalue()))
            continue
        flipped = image.transpose(Image.Transpose.FLIP_TOP_BOTTOM)
        mask = bytes(((size + 31) // 32) * 4 * size)
        header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
        pictures.append((size, header + flipped.tobytes("raw", "BGRA") + mask))
    out, offset = struct.pack("<HHH", 0, 1, len(pictures)), 6 + 16 * len(pictures)
    for size, data in pictures:
        out += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return out + b"".join(data for _, data in pictures)


def font(name, axes, family, style, weight):
    """One style of a variable font, named so that DirectWrite files it under `family`."""
    with urllib.request.urlopen(GOOGLE + name) as reply:
        source = TTFont(io.BytesIO(reply.read()))
    out = instantiateVariableFont(source, axes)
    # Both have only the few Greek letters used as symbols; without them Greek words come from one font.
    for table in out["cmap"].tables:
        table.cmap = {code: glyph for code, glyph in table.cmap.items() if not 0x370 <= code < 0x400}
    names = out["name"]
    for record in list(names.names):
        if record.nameID in (1, 2, 3, 4, 6, 16, 17, 21, 22, 25):
            names.removeNames(record.nameID, record.platformID, record.platEncID, record.langID)
    full, plain = f"{family} {style}", f"{family.replace(' ', '')}-{style}"
    for key, text in {1: full, 2: "Regular", 3: plain, 4: full, 6: plain, 16: family, 17: style}.items():
        names.setName(text, key, 3, 1, 0x409)
    out["OS/2"].usWeightClass = weight
    out["OS/2"].fsSelection = out["OS/2"].fsSelection & ~0x21 | 0x40
    out["head"].macStyle = 0
    if "STAT" in out:
        del out["STAT"]
    return out


def main():
    fredoka = "fredoka/Fredoka%5Bwdth,wght%5D.ttf"
    nunito = "nunitosans/NunitoSans%5BYTLC,opsz,wdth,wght%5D.ttf"
    plain = {"opsz": 12, "wdth": 100, "YTLC": 500}
    fonts, brand = HERE / "fonts", HERE / "brand"
    font(fredoka, {"wdth": 100, "wght": 500}, "Fredoka", "Medium", 500).save(fonts / "Fredoka-Medium.ttf")
    font(nunito, plain | {"wght": 400}, "Nunito Sans", "Regular", 400).save(fonts / "NunitoSans-Regular.ttf")
    font(nunito, plain | {"wght": 600}, "Nunito Sans", "SemiBold", 600).save(fonts / "NunitoSans-SemiBold.ttf")
    bold = font(fredoka, {"wdth": 100, "wght": 700}, "Fredoka", "Bold", 700)

    (brand / "mochi.svg").write_text(square(INK, FACE), newline="\n")
    (brand / "logo.svg").write_text(logo(bold, INK, FACE), newline="\n")
    # On dark pages the lines are white and the face is the dark of the page.
    (brand / "logo-dark.svg").write_text(logo(bold, FACE, INK), newline="\n")
    (brand / "mochi.ico").write_bytes(ico([16, 20, 24, 32, 40, 48, 64, 256]))
    # The identity package's picture, for Windows' lists of apps.
    drawn = resvg_py.svg_to_bytes(svg_string=square(INK, FACE), width=150, height=150)
    Image.open(io.BytesIO(bytes(drawn))).save(brand / "mochi.png", "PNG", optimize=True)

    # One colour each: the lines, and the glow where the body does not hide it. Thicker, as they show small.
    whole = stroked(BODY, 32)
    lines = [stroked(d, 22) for d in SMALL_FACE_LINES]
    ring = steps(whole, 24 / WIDTH, 0, 2.6667)
    face = " ".join(steps(line, 24 / WIDTH, 0, 2.6667) for line in lines)
    glow = op(circle(*CIRCLE), op(shape(BODY), whole, PathOp.UNION), PathOp.DIFFERENCE)
    print(f"MOCHI = {ring} {face}\n\nMOCHI_GLOW = {steps(glow, 24 / WIDTH, 0, 2.6667)}")


if __name__ == "__main__":
    main()
