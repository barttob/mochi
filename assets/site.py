# /// script
# dependencies = ["pillow", "fonttools", "brotli"]
# ///
"""Makes the website's pictures and fonts in site/ from docs/screenshots and assets: `uv run assets/site.py`."""

import shutil
from pathlib import Path

from fontTools.ttLib import TTFont
from PIL import Image

ROOT = Path(__file__).parent.parent
SITE = ROOT / "site"
SMALL = 1100


def pictures():
    out = SITE / "pictures"
    out.mkdir(parents=True, exist_ok=True)
    for source in sorted((ROOT / "docs" / "screenshots").glob("*.png")):
        image = Image.open(source).convert("RGBA")
        image.save(out / f"{source.stem}.webp", quality=86, method=6)
        small = image.resize((SMALL, round(image.height * SMALL / image.width)), Image.LANCZOS)
        small.save(out / f"{source.stem}-small.webp", quality=84, method=6)
    # What chat programs and social sites show for a link: the middle of the desktop, without its round corners.
    desktop = Image.open(ROOT / "docs" / "screenshots" / "desktop.png").convert("RGB")
    width = round(1000 * 1200 / 630)
    left = (desktop.width - width) // 2
    desktop.crop((left, 0, left + width, 1000)).resize((1200, 630), Image.LANCZOS).save(out / "card.jpg", quality=88)


def fonts():
    out = SITE / "fonts"
    out.mkdir(parents=True, exist_ok=True)
    for source in (ROOT / "assets" / "fonts").iterdir():
        if source.suffix == ".ttf":
            font = TTFont(source)
            font.flavor = "woff2"
            font.save(out / f"{source.stem}.woff2")
        else:
            shutil.copyfile(source, out / source.name)


if __name__ == "__main__":
    pictures()
    fonts()
    shutil.copyfile(ROOT / "assets" / "brand" / "mochi.svg", SITE / "mochi.svg")
