#!/usr/bin/env python3
"""Draws the PHPR application icon (the same artwork as
crates/phpr-ui/assets/icons/io.github.pfitzer.PHPR.svg) and writes packaging/windows/phpr.ico.

Needs Pillow. Run it again only when the SVG changes; the .ico is committed.
"""
from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 1024  # drawn large, then scaled down for smooth edges
SCALE = SIZE / 128


def p(x, y):
    return (x * SCALE, y * SCALE)


def bezier(a, b, c, d, steps=48):
    points = []
    for i in range(steps + 1):
        t = i / steps
        u = 1 - t
        points.append(
            tuple(u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k] for k in (0, 1))
        )
    return points


def stroke(draw, points, width):
    """A polyline with round caps and joins: discs stamped along it."""
    radius = width * SCALE / 2
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        steps = max(1, int(max(abs(x1 - x0), abs(y1 - y0)) / 2))
        for i in range(steps + 1):
            x, y = x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps
            draw.ellipse((x - radius, y - radius, x + radius, y + radius), fill="white")


def background():
    start, end = (0x5B, 0x6E, 0xE1), (0x2B, 0xA3, 0x9A)
    image = Image.new("RGBA", (SIZE, SIZE))
    pixels = image.load()
    for y in range(SIZE):
        for x in range(SIZE):
            t = (x + y) / (2 * (SIZE - 1))
            pixels[x, y] = tuple(round(s + (e - s) * t) for s, e in zip(start, end)) + (255,)
    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).rounded_rectangle((8 * SCALE, 8 * SCALE, 120 * SCALE, 120 * SCALE), radius=26 * SCALE, fill=255)
    image.putalpha(mask)
    return image


def main():
    image = background()
    draw = ImageDraw.Draw(image)
    stroke(draw, [p(54, 40), p(30, 64), p(54, 88)], 11)
    curve = []
    for a, b, c, d in [
        ((70, 47), (70, 37), (77, 32), (86, 32)),
        ((86, 32), (95, 32), (102, 38), (102, 47)),
        ((102, 47), (102, 56), (95, 59), (90, 62)),
        ((90, 62), (87, 64), (86, 67), (86, 72)),
    ]:
        curve += [p(*q) for q in bezier(a, b, c, d)]
    stroke(draw, curve, 11)
    x, y = p(86, 89)
    r = 6.5 * SCALE
    draw.ellipse((x - r, y - r, x + r, y + r), fill="white")
    out = Path(__file__).resolve().parent.parent / "packaging" / "windows" / "phpr.ico"
    out.parent.mkdir(parents=True, exist_ok=True)
    image.save(out, format="ICO", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
    print(f"wrote {out}")


main()
