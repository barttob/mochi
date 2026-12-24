# /// script
# dependencies = ["pillow"]
# ///
"""Makes the README's pictures in docs/screenshots: `uv run assets/screenshots.py`.

Every panel is drawn by `mochi render` with its sample data at 150%; this only places them on a backdrop.
"""

import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).parent.parent
OUT = ROOT / "docs" / "screenshots"
SETS = [["blob"], ["pop"], ["flip"], ["box"], ["snap"], ["tune"], ["puff"], [], ["--open"]]

# The dusk behind the panels, top to bottom, and the pale light in it.
DUSK = [(0.0, (38, 52, 98)), (0.55, (112, 96, 142)), (1.0, (214, 134, 98))]
LIGHT = (130, 165, 255)
GAP, EDGE = 24, 48


def dusk(width, height):
    column = Image.new("RGB", (1, height))
    for y in range(height):
        at = y / max(height - 1, 1)
        (a, low), (b, high) = next(pair for pair in zip(DUSK, DUSK[1:]) if at <= pair[1][0])
        part = (at - a) / (b - a)
        column.putpixel((0, y), tuple(round(m + (n - m) * part) for m, n in zip(low, high)))
    out = column.resize((width, height))
    # Blurred small and enlarged: the light has no detail to lose.
    glow = Image.new("L", (width // 8, height // 8))
    r = glow.height * 0.45
    x, y = glow.width * 0.72, glow.height * 0.3
    ImageDraw.Draw(glow).ellipse((x - r, y - r, x + r, y + r), fill=70)
    glow = glow.filter(ImageFilter.GaussianBlur(r * 0.6)).resize((width, height), Image.BICUBIC)
    out.paste(Image.new("RGB", out.size, LIGHT), (0, 0), glow)
    return out.convert("RGBA")


def rounded(image, radius):
    """The picture with round corners, drawn four times larger to smooth them."""
    mask = Image.new("L", (image.width * 4, image.height * 4))
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, mask.width - 1, mask.height - 1), radius * 4, fill=255)
    out = image.copy()
    out.putalpha(ImageChops.multiply(image.getchannel("A"), mask.resize(image.size, Image.LANCZOS)))
    return out


def place(canvas, panel, x, y):
    """Puts a panel on the canvas over a soft shadow."""
    pad = 60
    alpha = Image.new("L", (panel.width + 2 * pad, panel.height + 2 * pad))
    alpha.paste(panel.getchannel("A"), (pad, pad))
    alpha = alpha.filter(ImageFilter.GaussianBlur(20)).point(lambda a: a * 2 // 5)
    shadow = Image.new("RGBA", alpha.size, (8, 9, 18, 0))
    shadow.putalpha(alpha)
    layer = Image.new("RGBA", canvas.size)
    layer.paste(shadow, (x - pad, y - pad + 12))
    canvas.alpha_composite(layer)
    canvas.alpha_composite(panel, (x, y))


def columns(name, stacks):
    """A picture of columns side by side, each centred on the tallest."""
    widths = [max(p.width for p in stack) for stack in stacks]
    heights = [sum(p.height for p in stack) + GAP * (len(stack) - 1) for stack in stacks]
    canvas = dusk(sum(widths) + GAP * (len(stacks) - 1) + 2 * EDGE, max(heights) + 2 * EDGE)
    x = EDGE
    for stack, width, height in zip(stacks, widths, heights):
        y = (canvas.height - height) // 2
        for panel in stack:
            place(canvas, panel, x + (width - panel.width) // 2, y)
            y += panel.height + GAP
        x += width + GAP
    save(canvas, name)


def save(canvas, name):
    rounded(canvas, 32).save(OUT / f"{name}.png", optimize=True)


def desktop(look):
    """The top of a desktop: the Bar, the Blob open in its middle, and panels at both sides."""
    canvas = dusk(2400, 1100)
    top, gap = 12, 9
    x = 18
    for bit in ["launcher", "window", "media"]:
        place(canvas, look(bit), x, top)
        x += look(bit).width + gap
    x = canvas.width - 18
    for bit in ["calendar", "status", "system"]:
        x -= look(bit).width
        place(canvas, look(bit), x, top)
        x -= gap
    blob = look("blob-home")
    place(canvas, blob, (canvas.width - blob.width) // 2, top)
    y = 96
    for bit in ["weather-open", "todo-open"]:
        place(canvas, look(bit), 180 + (576 - look(bit).width) // 2, y)
        y += look(bit).height + GAP
    place(canvas, look("status-open"), canvas.width - 180 - look("status-open").width, 96)
    save(canvas, "desktop")


def main():
    with tempfile.TemporaryDirectory() as folder:
        for args in SETS:
            command = ["cargo", "run", "-q", "--", "render", *args, "--scale", "150", "--out", folder]
            subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.DEVNULL)

        def look(name):
            return Image.open(Path(folder) / f"{name}@150.png").convert("RGBA")

        def scaled(name, width):
            image = look(name)
            return image.resize((width, round(image.height * width / image.width)), Image.LANCZOS)

        desktop(look)
        columns("blob", [
            [look("blob-live"), look("media-open"), look("clipboard-open")],
            [look("blob-rest"), look("blob-peek-ping"), look("calendar-open"), look("blob-peek")],
            [look("timers-open"), look("pocket-open")],
        ])
        columns("pop-and-box", [[look("pop-mixed"), look("pop-answer")], [look("box-pinned")]])
        columns("panel", [[look("status-open-sound")], [look("pings-open")], [look("tray-open")]])
        columns("bits", [[look("notes-open"), look("mod-open")], [look("capture-open")], [look("wallpapers-open")]])
        columns("windows", [[look("flip-list")], [rounded(scaled("zones-main", 1060), 24)]])
        columns("tune", [[rounded(look("tune-look"), 24)]])
        columns("puff", [
            [look("puff-volume"), look("puff-battery")],
            [look("puff-brightness"), look("puff-devices-3")],
            [look("puff-caps-lock"), look("puff-microphone")],
        ])


if __name__ == "__main__":
    main()
