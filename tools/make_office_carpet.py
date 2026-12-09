#!/usr/bin/env python3
"""Make ``assets/textures/office_carpet.png``: a grey plaid office carpet.

A twill weave -- fine diagonal yarn streaks -- in mid grey, crossed by a
plaid of soft bands: a dark warp, a dark weft, and pale weft bands that
stop at the dark warp, with a pale step beneath each. The plaid repeats twice
each way, and the weave and band edges wrap, so the 512 px texture tiles.

    python3 tools/make_office_carpet.py
"""
import os
import sys

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'assets', 'textures', 'office_carpet.png')
SIZE = 512
PERIOD = 256          # one plaid repeat


def smear(noise, steps, dx, dy):
    """Average *noise* along a line, wrapping, so the result still tiles."""
    total = np.zeros_like(noise)
    for i in range(steps):
        total += np.roll(noise, (i * dy, i * dx), axis=(0, 1))
    return total / steps


def blur(a, radius):
    """A wrapping box blur."""
    out = a
    for axis in (0, 1):
        acc = np.zeros_like(out)
        for d in range(-radius, radius + 1):
            acc += np.roll(out, d, axis=axis)
        out = acc / (2 * radius + 1)
    return out


def band(coord, start, width, edge):
    """1 inside [start, start+width) of each plaid period, soft at the edges."""
    c = (coord - start) % PERIOD
    rise = np.clip(c / edge, 0, 1)
    fall = np.clip((width - c) / edge, 0, 1)
    return np.minimum(rise, fall)


def carpet(seed=7):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float64)

    # Twill: short yarn flecks running down to the right over a fine
    # speckle, the way a cut-pile carpet catches the light.
    yarn = smear(rng.standard_normal((SIZE, SIZE)), 4, 1, 1)
    yarn = yarn / yarn.std()
    rib = np.sin((x + y) * (2 * np.pi / 3.0))          # the weave's diagonal wale
    speck = rng.standard_normal((SIZE, SIZE))
    weave = 0.45 * yarn + 0.12 * rib + 0.55 * speck

    # Ragged band edges: the yarn wanders a pixel or two either side.
    wob = blur(rng.standard_normal((SIZE, SIZE)), 2) * 5.0
    xs, ys = x + wob, y + wob

    dark_warp = band(xs, 100, 56, 4)       # dark vertical
    dark_weft = band(ys, 150, 50, 4)       # dark horizontal
    pale_weft = band(ys, 30, 50, 4)        # pale horizontal ...
    pale_gap = 1 - band(xs, 96, 64, 4)     # ... that stops at the dark warp
    pale_warp = band(xs, 196, 46, 4) * band(ys, 80, 70, 4)   # pale step below it

    tone = 0.46
    tone = tone - 0.12 * dark_warp - 0.10 * dark_weft
    tone = tone + 0.17 * pale_weft * pale_gap + 0.12 * pale_warp
    # Darker bands have darker, denser yarn; pale bands look heathered.
    contrast = 0.10 + 0.03 * (dark_warp + dark_weft) - 0.02 * pale_weft
    value = np.clip(tone + contrast * weave, 0, 1)

    rgb = np.stack([value * 0.99, value * 1.0, value * 1.02], axis=-1)
    return (np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8)


def main():
    Image.fromarray(carpet()).save(OUT, optimize=True)
    print('wrote', os.path.relpath(OUT, ROOT))
    return 0


if __name__ == '__main__':
    sys.exit(main())
