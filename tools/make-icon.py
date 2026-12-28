"""Draws app/icons/icon.ico: three faders of a mixing desk, each size on its own pixel grid."""

import io
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw

BACK, TRACK, CAP, LAMP = "#10211D", "#3B6A5C", "#A9E0C8", "#FFB84D"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SCALE = 8


def draw(size: int) -> Image.Image:
    big = Image.new("RGBA", (size * SCALE, size * SCALE), (0, 0, 0, 0))
    pen = ImageDraw.Draw(big)

    def box(left: float, top: float, right: float, bottom: float, color: str, radius: float) -> None:
        # Whole pixels keep the small sizes sharp.
        edges = [round(edge) * SCALE for edge in (left, top, right, bottom)]
        pen.rounded_rectangle((edges[0], edges[1], edges[2] - 1, edges[3] - 1), radius * SCALE, color)

    box(0, 0, size, size, BACK, size * 0.22)
    track, cap = max(1, round(size * 0.07)), max(3, round(size * 0.21))
    if (cap - track) % 2:
        cap += 1
    height = max(2, round(size * 0.13))
    gap = max(1, round(size * 0.065))
    left = (size - 3 * cap - 2 * gap) // 2
    top, bottom = round(size * 0.17), size - round(size * 0.17)
    for i, (level, color) in enumerate([(0.30, CAP), (0.78, LAMP), (0.52, CAP)]):
        x = left + i * (cap + gap)
        middle = x + (cap - track) // 2
        box(middle, top, middle + track, bottom, TRACK, track / 2)
        y = round(top + (1 - level) * (bottom - top - height))
        box(x, y, x + cap, y + height, color, height * 0.3)
    return big.resize((size, size), Image.Resampling.BOX)


def main() -> None:
    images = [draw(size) for size in SIZES]
    files = []
    for image in images:
        file = io.BytesIO()
        image.save(file, "PNG", optimize=True)
        files.append(file.getvalue())
    # Written by hand, because Pillow would scale one picture down for all sizes.
    offset = 6 + 16 * len(files)
    head, body = struct.pack("<HHH", 0, 1, len(files)), b""
    for size, file in zip(SIZES, files):
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(file), offset + len(body))
        body += file
    icons = Path(__file__).parent.parent / "app" / "icons"
    (icons / "icon.ico").write_bytes(head + body)
    if len(sys.argv) > 1:
        sheet = Image.new("RGBA", (sum(SIZES) + 10 * len(SIZES), 270), "#808080")
        x = 5
        for image in images:
            sheet.alpha_composite(image, (x, 5))
            x += image.width + 10
        sheet.save(sys.argv[1])


main()
