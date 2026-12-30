"""Draws app.ico. Run it after changing the design: python3 assets/icon.py

Every size is drawn on its own, so the small ones stay sharp next to the clock.
"""

import struct
import sys
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SAMPLES = 8

VIOLET, BLUE = (124, 77, 255), (30, 150, 255)
AMBER, ORANGE = (255, 200, 70), (255, 140, 60)
WHITE = (255, 255, 255)


def mix(a, b, t):
    t = min(max(t, 0), 1)
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def rounded(x, y, left, top, right, bottom, radius):
    dx = max(left + radius - x, x - right + radius, 0)
    dy = max(top + radius - y, y - bottom + radius, 0)
    inside = left <= x <= right and top <= y <= bottom
    return inside and dx * dx + dy * dy <= radius * radius


def smile(x, y, cx, cy, radius, thick):
    if y < cy:
        # Round ends.
        return min((x - cx - radius) ** 2, (x - cx + radius) ** 2) + (y - cy) ** 2 <= (thick / 2) ** 2
    return abs(((x - cx) ** 2 + (y - cy) ** 2) ** 0.5 - radius) <= thick / 2


def color_at(x, y, px):
    """Colour at a point of a 16x16 canvas, or None. `px` is one real pixel."""
    small = px > 0.7
    front = (3, 4, 16, 13 if small else 13.4, 2.4)
    gap = 1 if small else 0.6
    eye = 0.85
    cx = 9.5
    if rounded(x, y, *front) and small:
        # A curve turns to mush at this size: the face is laid out on whole pixels.
        face = [(6, 6, 8, 8), (11, 6, 13, 8), (7, 10, 8, 11), (11, 10, 12, 11), (8, 11, 11, 12)]
        if any(l <= x <= r and t <= y <= b for l, t, r, b in face):
            return WHITE
        return mix(VIOLET, BLUE, (x - 3 + y - 4) / 22)
    if rounded(x, y, *front):
        for side in (-1, 1):
            ex = cx + side * 2.5
            if rounded(x, y, ex - eye, 6.4, ex + eye, 6.4 + eye * 2.3, eye * 0.9):
                return WHITE
        if smile(x, y, cx, 9.4, 1.75, 0.95):
            return WHITE
        return mix(VIOLET, BLUE, (x - 3 + y - 4) / 22)
    if 8 <= x <= 11 and front[3] <= y <= 15 or rounded(x, y, 6, 15 if small else 14.6, 13, 16, 0 if small else 0.7):
        return mix(VIOLET, BLUE, 0.65)
    left, top, right, bottom, radius = front
    if rounded(x, y, left - gap, top - gap, right + gap, bottom + gap, radius + gap):
        return None
    if rounded(x, y, 0, 1 if small else 0.6, 12.4, 10, 2.4):
        return mix(AMBER, ORANGE, (x + y) / 16)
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
