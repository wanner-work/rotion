"""Builds the Rotion app icon from app/icon/background.svg and app/icon/rotion-logo-3d.svg.

Run through scripts/icon, which provides cairosvg and Pillow. Writes:
  app/icon/background.png        tile with drop shadow, no logo (1024)
  app/icon/rotion-icon-preview.png  full icon (1024)
  app/icon/rotion.icns           macOS iconset 16-1024 incl. @2x (iconutil)
  app/icon/onboarding-icon.png   login screen icon (256)
  website/public/icon.png        website favicon / header (256)
"""

import io
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import cairosvg
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ICON = ROOT / "app" / "icon"
BACKGROUND = (ICON / "background.svg").read_bytes()
LOGO = (ICON / "rotion-logo-3d.svg").read_bytes()

# Big Sur icon template on a 1024 canvas: 824px tile at (100, 100), radius 185.
TILE, RADIUS, INSET = 824, 185, 100
# Neutral drop shadow: y offset, blur radius, opacity (1024 scale).
SHADOW_Y, SHADOW_BLUR, SHADOW_ALPHA = 12, 14, 0.30


def svg(data: bytes, size: int) -> Image.Image:
    png = cairosvg.svg2png(bytestring=data, output_width=size, output_height=size)
    return Image.open(io.BytesIO(png)).convert("RGBA")


def shadow(size: int) -> Image.Image:
    # Drawn at 4x and blurred there so small sizes stay smooth.
    k = 4
    big = size * k
    s = big / 1024
    mask = Image.new("L", (big, big), 0)
    from PIL import ImageDraw

    ImageDraw.Draw(mask).rounded_rectangle(
        [INSET * s, (INSET + SHADOW_Y) * s, (INSET + TILE) * s, (INSET + TILE + SHADOW_Y) * s],
        radius=RADIUS * s,
        fill=int(255 * SHADOW_ALPHA),
    )
    mask = mask.filter(ImageFilter.GaussianBlur(SHADOW_BLUR * s))
    mask = mask.resize((size, size), Image.LANCZOS)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.putalpha(mask)
    return out


def render(size: int, logo: bool = True) -> Image.Image:
    # Small sizes are rendered at 4x and downsampled for even antialiasing.
    k = 4 if size < 256 else 1
    canvas = shadow(size * k)
    canvas.alpha_composite(svg(BACKGROUND, size * k))
    if logo:
        canvas.alpha_composite(svg(LOGO, size * k))
    if k > 1:
        canvas = canvas.resize((size, size), Image.LANCZOS)
    return canvas


def main() -> None:
    render(1024, logo=False).save(ICON / "background.png", optimize=True)
    render(1024).save(ICON / "rotion-icon-preview.png", optimize=True)
    small = render(256)
    small.save(ICON / "onboarding-icon.png", optimize=True)
    small.save(ROOT / "website" / "public" / "icon.png", optimize=True)

    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "rotion.iconset"
        iconset.mkdir()
        for base in (16, 32, 128, 256, 512):
            render(base).save(iconset / f"icon_{base}x{base}.png")
            render(base * 2).save(iconset / f"icon_{base}x{base}@2x.png")
        subprocess.run(
            ["iconutil", "-c", "icns", str(iconset), "-o", str(ICON / "rotion.icns")], check=True
        )
    print("icon: wrote background.png, rotion-icon-preview.png, rotion.icns, onboarding-icon.png, website/public/icon.png")


if __name__ == "__main__":
    if not shutil.which("iconutil"):
        sys.exit("icon: iconutil not found (macOS only)")
    main()
