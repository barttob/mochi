# /// script
# dependencies = ["pillow", "fonttools", "brotli"]
# ///
"""Makes the pictures, fonts and icon in site/ from a checkout of Mochi: `uv run make.py ../mochi`."""

import shutil
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from PIL import Image

SITE = Path(__file__).parent / "site"
SMALL = 1100
MOCHI = Path(sys.argv[1] if len(sys.argv) > 1 else "../mochi")


def pictures():
    out = SITE / "pictures"
    out.mkdir(parents=True, exist_ok=True)
    for source in sorted((MOCHI / "docs" / "screenshots").glob("*.png")):
        image = Image.open(source).convert("RGBA")
        image.save(out / f"{source.stem}.webp", quality=86, method=6)
        small = image.resize((SMALL, round(image.height * SMALL / image.width)), Image.LANCZOS)
        small.save(out / f"{source.stem}-small.webp", quality=84, method=6)
    # What chat programs and social sites show for a link: the middle of the desktop, without its round corners.
    desktop = Image.open(MOCHI / "docs" / "screenshots" / "desktop.png").convert("RGB")
    width = round(1000 * 1200 / 630)
    left = (desktop.width - width) // 2
    desktop.crop((left, 0, left + width, 1000)).resize((1200, 630), Image.LANCZOS).save(out / "card.jpg", quality=88)


def fonts():
    out = SITE / "fonts"
    out.mkdir(parents=True, exist_ok=True)
    for source in (MOCHI / "assets" / "fonts").iterdir():
        if source.suffix == ".ttf":
            font = TTFont(source)
            font.flavor = "woff2"
            font.save(out / f"{source.stem}.woff2")
        else:
            shutil.copyfile(source, out / source.name)


if __name__ == "__main__":
    if not (MOCHI / "docs" / "screenshots").is_dir():
        sys.exit(f"no checkout of Mochi at {MOCHI}")
    pictures()
    fonts()
    shutil.copyfile(MOCHI / "assets" / "brand" / "mochi.svg", SITE / "mochi.svg")
