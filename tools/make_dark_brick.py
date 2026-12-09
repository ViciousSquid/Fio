#!/usr/bin/env python3
"""Make ``assets/textures/dark_brick.png``: charred, near-black brick.

A square texture that tiles without stretching. 12 courses of 85.3 px, five
bricks to a course (204.8 px): 2.4 : 1, the proportion of a hand-made brick
with its mortar. Stretcher bond: alternate courses are offset by half a
brick, which also tiles. Laid at 56 world units a tile, a brick is about
11 x 4.7 units (20 x 8.4 cm against the 100-unit player).

It is made the way the photograph it follows looks: from relief, lit.

* A height field. Each brick is a slab with rounded, chipped shoulders, an
  outline that wanders, its own tilt and bulge, lumps, pits and hairline
  cracks. The mortar is deep and gritty.
* An albedo. A charcoal near black that differs from brick to brick, ashy
  pale bloom on the faces, and the fired copper-orange clay showing where
  the char broke: in chips, pits and the lower arris.
* Light. A soft key from the upper left over the relief, with a cool satin
  sheen on the high faces and occlusion in the hollows, baked in, the way the
  photograph has it. HD's maps are made from this image as well.

Every noise is periodic, made in the frequency domain, and every derivative
and blur wraps, so the image tiles both ways.

    python3 tools/make_dark_brick.py
"""
import os

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'assets', 'textures', 'dark_brick.png')
SIZE = 1024
COURSES = 12
PER_COURSE = 5
COURSE = SIZE / COURSES          # 85.3 px
BRICK = SIZE / PER_COURSE        # 204.8 px
MORTAR = 11.0                    # joint width, px

_F = np.fft.fftfreq(SIZE)
_FY, _FX = np.meshgrid(_F, _F, indexing='ij')
_R2 = _FX * _FX + _FY * _FY


def lowpass(a, scale):
    """Gaussian blur of feature size *scale* px, wrapping."""
    kernel = np.exp(-_R2 * (np.pi * scale) ** 2 / 2.0)
    return np.real(np.fft.ifft2(np.fft.fft2(a) * kernel))


def noise(rng, scale):
    """Periodic smooth noise of feature size *scale* px: zero mean, unit
    deviation."""
    out = lowpass(rng.standard_normal((SIZE, SIZE)), scale)
    return (out - out.mean()) / (out.std() + 1e-12)


def fbm(rng, scale, octaves=5, gain=0.55):
    total = np.zeros((SIZE, SIZE))
    amp, norm = 1.0, 0.0
    for _ in range(octaves):
        total += amp * noise(rng, scale)
        norm += amp
        scale /= 2.0
        amp *= gain
    return total / norm


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def gradient(h):
    """Central differences, wrapping: (d/dx, d/dy)."""
    gx = (np.roll(h, -1, axis=1) - np.roll(h, 1, axis=1)) * 0.5
    gy = (np.roll(h, -1, axis=0) - np.roll(h, 1, axis=0)) * 0.5
    return gx, gy


def layout(rng, y, x):
    """Which brick each pixel belongs to and how far it is inside it.

    The joint lines wander (a domain warp), and each brick sits a little
    proud or shy on each side, so no two outlines match."""
    wx = x + 1.8 * noise(rng, 18.0) + 0.5 * noise(rng, 5.0)
    wy = y + 1.4 * noise(rng, 18.0) + 0.4 * noise(rng, 5.0)
    course = np.floor(wy / COURSE).astype(int) % COURSES
    shifted = wx + (course % 2) * (BRICK / 2.0)
    column = np.floor(shifted / BRICK).astype(int) % PER_COURSE
    lx = np.mod(shifted, BRICK)
    ly = np.mod(wy, COURSE)
    ident = course * PER_COURSE + column
    count = COURSES * PER_COURSE
    sides = rng.uniform(-2.0, 3.5, (count, 4))     # left, right, top, bottom
    s = sides[ident]
    edge = np.minimum(np.minimum(lx - s[..., 0], BRICK - lx - s[..., 1]),
                      np.minimum(ly - s[..., 2], COURSE - ly - s[..., 3]))
    return ident, lx, ly, edge - MORTAR / 2.0


def brick(seed=23):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float64) + 0.5
    count = COURSES * PER_COURSE
    ident, lx, ly, inset = layout(rng, y, x)

    # Chipped arrises: bites out of the edge, bigger at corners.
    corner = np.minimum(np.minimum(lx, BRICK - lx), 40.0) / 40.0
    bite = (np.clip(fbm(rng, 12.0, 3) - 0.7, 0.0, None) * 7.0
            + (1.0 - corner) * np.clip(noise(rng, 8.0), 0.0, None) * 4.0)
    inset = inset - bite
    face = smoothstep(-0.8, 0.8, inset)

    # Relief. A slab with rounded shoulders ...
    shoulder = np.sin(np.clip(inset, 0.0, 16.0) / 16.0 * np.pi / 2.0)
    # ... its own tilt and bulge ...
    u = (lx / BRICK - 0.5) * 2.0
    v = (ly / COURSE - 0.5) * 2.0
    tilt = rng.normal(0.0, 1.0, (count, 3))[ident]
    bulge = 0.28 * tilt[..., 0] * u + 0.2 * tilt[..., 1] * v \
        - 0.3 * (0.6 + 0.4 * tilt[..., 2]) * (u * u * 0.6 + v * v)
    # ... lumps, a sandy grain, pits and hairline cracks.
    lumps = fbm(rng, 22.0, 4)
    grain = noise(rng, 0.9)
    pit_field = noise(rng, 2.2)
    pits = smoothstep(1.4, 2.6, pit_field) + 0.7 * smoothstep(2.0, 3.0, noise(rng, 5.0))
    crack_field = np.abs(fbm(rng, 30.0, 4, 0.5))
    cracks = (1.0 - smoothstep(0.0, 0.045, crack_field)) * smoothstep(0.2, 1.4, noise(rng, 60.0))
    h_brick = (1.0 + 0.55 * bulge + 0.16 * lumps + 0.018 * grain
               - 0.22 * np.clip(pits, 0, 1) - 0.25 * cracks)
    h_brick = h_brick * shoulder
    h_mortar = -0.35 + 0.05 * noise(rng, 1.2) + 0.04 * noise(rng, 8.0)
    height = h_brick * face + h_mortar * (1.0 - face)
    height = height * 9.0                     # px of relief, for the light

    # Albedo: charcoal, brick by brick, with ashy bloom.
    b_tone = rng.normal(0.0, 1.0, count)[ident]
    b_cast = rng.normal(0.0, 1.0, count)[ident]
    b_wear = rng.uniform(0.0, 1.0, count)[ident]
    mottle = fbm(rng, 36.0, 5)
    soot = smoothstep(0.2, 1.3, fbm(rng, 26.0, 4))
    albedo = (0.042 + 0.012 * b_tone + 0.02 * mottle + 0.005 * grain) * (1.0 - 0.55 * soot)
    bloom = smoothstep(0.5, 1.7, fbm(rng, 18.0, 5) + 0.8 * (b_wear - 0.55))
    albedo = albedo + bloom * (0.085 + 0.04 * noise(rng, 2.0).clip(-1, 1))
    albedo = albedo * (1.0 - 0.6 * np.clip(pits, 0, 1)) * (1.0 - 0.7 * cracks)
    albedo = np.clip(albedo, 0.012, 0.4)
    cool = np.array([0.90, 0.97, 1.10])
    warm = np.array([1.06, 1.0, 0.94])
    mix = np.clip(0.62 + 0.3 * b_cast, 0.0, 1.0)[..., None]
    rgb = albedo[..., None] * (cool * mix + warm * (1.0 - mix))

    # Fired clay where the char broke: chips near the arris (mostly the
    # lower one, where knocks land), the deeper pits, the odd crack.
    clay = np.array([0.42, 0.15, 0.045])
    lower = smoothstep(0.35, 0.95, ly / COURSE)
    near_edge = 1.0 - smoothstep(0.5, 8.0, inset)
    chips = near_edge * smoothstep(0.0, 0.9, fbm(rng, 5.0, 3)) * (0.25 + 0.75 * lower)
    rust = np.clip(chips * face
                   + 0.8 * smoothstep(2.1, 3.0, pit_field) * face
                   + 0.5 * cracks * smoothstep(0.6, 1.4, noise(rng, 20.0)), 0.0, 1.0)
    rust = rust * (0.55 + 0.45 * smoothstep(0.1, 0.8, b_wear))
    shade = (0.55 + 0.45 * noise(rng, 1.5).clip(-1, 1) * 0.5 + 0.25)
    rgb = rgb * (1.0 - rust[..., None]) + (clay * shade[..., None]) * rust[..., None]

    # Mortar: near black, gritty, a fleck of clay.
    m = 0.011 + 0.004 * noise(rng, 1.0) + 0.003 * noise(rng, 10.0)
    mortar = m[..., None] * np.array([0.97, 0.97, 1.0])
    fleck = smoothstep(2.2, 3.0, noise(rng, 1.6))[..., None] * 0.6
    mortar = mortar * (1.0 - fleck) + clay * 0.5 * fleck
    rgb = rgb * face[..., None] + mortar * (1.0 - face[..., None])

    # Light: a soft key from the upper left over the relief.
    gx, gy = gradient(height)
    n = np.stack([-gx, -gy, np.ones_like(gx)], axis=-1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    key = np.array([-0.45, -0.55, 0.70])          # image y runs down
    key /= np.linalg.norm(key)
    lambert = np.clip((n * key).sum(-1), 0.0, 1.0)
    halfway = key + np.array([0.0, 0.0, 1.0])
    halfway /= np.linalg.norm(halfway)
    sheen = np.clip((n * halfway).sum(-1), 0.0, 1.0) ** 18
    # Occlusion: how far a point sits below its neighbourhood.
    cavity = np.clip((lowpass(height, 6.0) - height) / 4.0, 0.0, 1.0)
    deep = np.clip((lowpass(height, 18.0) - height) / 6.0, 0.0, 1.0)
    occlusion = (1.0 - 0.55 * cavity) * (1.0 - 0.5 * deep)
    # Cast shadow: a point is shadowed when the relief toward the light
    # rises above the ray to it.
    lit = np.ones_like(height)
    rise = key[2] / np.hypot(key[0], key[1])
    for step in range(1, 15):
        dx = int(round(key[0] * step / np.hypot(key[0], key[1]) * 1.5))
        dy = int(round(key[1] * step / np.hypot(key[0], key[1]) * 1.5))
        ahead = np.roll(height, (-dy, -dx), axis=(0, 1))
        over = ahead - (height + rise * step * 1.5)
        lit = np.minimum(lit, 1.0 - smoothstep(0.0, 2.0, over))
    light = (0.16 + 1.5 * lambert * (0.25 + 0.75 * lit)) * occlusion
    rgb = rgb * light[..., None]
    gloss = sheen * face * (0.08 + 0.06 * (1.0 - bloom)) * (1.0 - 0.5 * soot) * occlusion
    rgb = rgb + gloss[..., None] * np.array([0.75, 0.85, 1.0])
    return np.clip(rgb, 0.0, 1.0)


def main():
    rgb = brick()
    srgb = np.round(rgb ** (1 / 2.2) * 255.0).astype(np.uint8)
    Image.fromarray(srgb).save(OUT, optimize=True)
    print('wrote', os.path.relpath(OUT, ROOT))


if __name__ == '__main__':
    main()
