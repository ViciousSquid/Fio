#!/usr/bin/env python3
"""Make ``assets/textures/raised_floor.png``: a 1960s computer room's raised
floor -- pale vinyl-faced panels, faintly mottled, with fine dark seams and a
light bevel on each panel's edge. Two panels each way, so the 512 px texture
tiles; laid at 64 units an image, a panel is 32 units (about 60 cm).

    python3 tools/make_raised_floor.py
"""
import os
import sys

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'assets', 'textures', 'raised_floor.png')
SIZE = 512
PANEL = 256


def blur(a, radius):
    """A wrapping box blur."""
    for axis in (0, 1):
        acc = np.zeros_like(a)
        for d in range(-radius, radius + 1):
            acc += np.roll(a, d, axis=axis)
        a = acc / (2 * radius + 1)
    return a


def floor(seed=11):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE]
    # Vinyl: soft mottling and a fine speckle.
    mottle = blur(rng.standard_normal((SIZE, SIZE)), 9)
    mottle /= mottle.std()
    speck = rng.standard_normal((SIZE, SIZE))
    value = 0.86 + 0.018 * mottle + 0.012 * speck
    # Each panel a shade apart, as laid panels are.
    shade = rng.normal(0.0, 0.012, (SIZE // PANEL, SIZE // PANEL))
    value += shade[y // PANEL, x // PANEL]
    # The bevel: a light top-left edge and a darker bottom-right one.
    px, py = x % PANEL, y % PANEL
    value += 0.035 * ((px < 5) | (py < 5))
    value -= 0.05 * ((px > PANEL - 6) | (py > PANEL - 6))
    # The seam, 2 px of dark gap.
    seam = (px < 2) | (py < 2)
    value = np.where(seam, 0.38, value)
    value = np.clip(value, 0, 1)
    rgb = np.stack([value * 1.0, value * 0.99, value * 0.955], axis=-1)
    return (np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8)


def main():
    Image.fromarray(floor()).save(OUT, optimize=True)
    print('wrote', os.path.relpath(OUT, ROOT))
    return 0


if __name__ == '__main__':
    sys.exit(main())
