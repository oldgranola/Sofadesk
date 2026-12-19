#!/usr/bin/env python3
"""Regenerates every SofaDesk icon file from assets/icon/sofadesk.svg.

Only needed after the SVG changes; the results are committed, so normal
builds need nothing extra. Needs: pip install cairosvg pillow
Usage (from the repository folder): python3 assets/icon/make-icons.py
"""
import io
from pathlib import Path

import cairosvg
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
ICON = ROOT / "assets" / "icon"
SVG = (ICON / "sofadesk.svg").read_text()


def png(svg: str, size: int) -> bytes:
    return cairosvg.svg2png(bytestring=svg.encode(), output_width=size, output_height=size)


# Linux (hicolor sizes) and the desktop window icon.
for size in (16, 24, 32, 48, 64, 128, 256, 512):
    (ICON / "png" / f"{size}.png").parent.mkdir(exist_ok=True)
    (ICON / "png" / f"{size}.png").write_bytes(png(SVG, size))

# Windows .ico with the sizes Explorer and the taskbar ask for.
big = Image.open(io.BytesIO(png(SVG, 256)))
big.save(ICON / "sofadesk.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])

RES = ROOT / "android" / "app" / "src" / "main" / "res"

# Android adaptive icon foreground: the art without the tile, shrunk into
# the middle 61% "safe zone" so a circle or squircle mask never cuts it.
art = SVG[SVG.index('<g id="art">'):SVG.rindex("</svg>")]
scale = 0.66
shift = 256 * (1 - scale)
fg = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">'
    f'<g transform="translate({shift:.1f} {shift + 8:.1f}) scale({scale})">{art}</g></svg>'
)
out = RES / "drawable-nodpi" / "ic_launcher_foreground.png"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_bytes(png(fg, 432))
print("Icons written.")
