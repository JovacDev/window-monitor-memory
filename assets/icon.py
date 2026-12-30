"""Draws app.ico. Run it after changing the design: python3 assets/icon.py

Every size is drawn on its own, so the small ones stay sharp next to the clock.
"""

import struct
import sys
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SAMPLES = 8

LIGHT_BLUE, BLUE = (59, 155, 255), (21, 101, 216)
GRAY = (138, 151, 168)


def mix(a, b, t):
    t = min(max(t, 0), 1)
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def rounded(x, y, left, top, right, bottom, radius):
    dx = max(left + radius - x, x - right + radius, 0)
    dy = max(top + radius - y, y - bottom + radius, 0)
    inside = left <= x <= right and top <= y <= bottom
    return inside and dx * dx + dy * dy <= radius * radius


def color_at(x, y, px):
    """Colour at a point of a 16x16 canvas, or None. `px` is one real pixel."""
    # Small sizes use whole pixels, so that the edges stay sharp.
    small = px > 0.7
    left, top, right, bottom, radius = 3, 4, 16, 13, 1.6
    gap = 1 if small else 0.8
    if rounded(x, y, left, top, right, bottom, radius):
        return mix(LIGHT_BLUE, BLUE, (x - left + y - top) / 22)
    if 8 <= x <= 11 and bottom <= y <= 15 or rounded(x, y, 6, 15, 13, 16, 0 if small else 0.4):
        return mix(LIGHT_BLUE, BLUE, 0.7)
    if rounded(x, y, left - gap, top - gap, right + gap, bottom + gap, radius + gap):
        return None
    if rounded(x, y, 0, 1, 13, 10, 2):
        return GRAY
    return None


def draw(size):
    rows = []
    for py in range(size):
        row = []
        for px in range(size):
            hits = []
            for sy in range(SAMPLES):
                for sx in range(SAMPLES):
                    x = (px + (sx + 0.5) / SAMPLES) * 16 / size
                    y = (py + (sy + 0.5) / SAMPLES) * 16 / size
                    color = color_at(x, y, 16 / size)
                    if color:
                        hits.append(color)
            if hits:
                rgb = [round(sum(c[i] for c in hits) / len(hits)) for i in range(3)]
                row.append((*rgb, round(255 * len(hits) / SAMPLES**2)))
            else:
                row.append((0, 0, 0, 0))
        rows.append(row)
    return rows


def png(rows):
    size = len(rows)
    raw = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def bitmap(rows):
    size = len(rows)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = b"".join(bytes((b, g, r, a)) for row in reversed(rows) for r, g, b, a in row)
    mask = bytes((size + 31) // 32 * 4 * size)
    return header + pixels + mask


def main():
    here = Path(__file__).parent
    images = []
    for size in SIZES:
        rows = draw(size)
        images.append(png(rows) if size == 256 else bitmap(rows))
        if size == 256:
            (here / "icon.png").write_bytes(images[-1])
        if len(sys.argv) > 1:
            (Path(sys.argv[1]) / f"{size}.png").write_bytes(png(rows))
    offset = 6 + 16 * len(SIZES)
    directory = struct.pack("<HHH", 0, 1, len(SIZES))
    for size, image in zip(SIZES, images):
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
        offset += len(image)
    (here / "app.ico").write_bytes(directory + b"".join(images))


main()
