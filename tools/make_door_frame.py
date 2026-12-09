#!/usr/bin/env python3
"""Make ``assets/textures/door_frame.png``: the painted steel of a door frame.

The grey of the frame painted round ``office_door.png`` (about 86 of 255),
in satin paint on steel: a fine orange-peel stipple, the faintest streaks
along the frame's length, a few pale nicks. Laid at 32 units a repeat. Square, 256 px, and it tiles: every
noise is periodic, made in the frequency domain.

    python3 tools/make_door_frame.py
"""
import os

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'assets', 'textures', 'door_frame.png')
SIZE = 256
GREY = 86.0 / 255.0


def periodic_noise(rng, size, low, high, stretch=(1.0, 1.0)):
    """Band-limited noise between frequencies *low* and *high* (cycles per
    image), scaled to unit spread; *stretch* (sy, sx) elongates it."""
    fy = np.fft.fftfreq(size)[:, None] * size * stretch[0]
    fx = np.fft.fftfreq(size)[None, :] * size * stretch[1]
    f = np.hypot(fx, fy)
    band = (f >= low) & (f <= high)
    spectrum = (rng.normal(size=(size, size)) + 1j * rng.normal(size=(size, size))) * band
    out = np.real(np.fft.ifft2(spectrum))
    return out / (out.std() + 1e-9)


def make(seed=7):
    rng = np.random.default_rng(seed)
    peel = periodic_noise(rng, SIZE, 24, 90)
    streak = periodic_noise(rng, SIZE, 1, 12, stretch=(0.15, 1.0))   # along v
    cloud = periodic_noise(rng, SIZE, 1, 4)
    value = GREY * (1.0 + 0.02 * peel + 0.008 * streak + 0.025 * cloud)
    nicks = periodic_noise(rng, SIZE, 40, 120) > 3.2
    value = np.where(nicks, value * 1.35, value)
    rgb = np.stack([value * 0.99, value, value * 1.03], axis=-1)
    return Image.fromarray((np.clip(rgb, 0.0, 1.0) * 255.0 + 0.5).astype(np.uint8))


if __name__ == '__main__':
    make().save(OUT)
    print(OUT)
