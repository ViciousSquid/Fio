#!/usr/bin/env python3
"""Make ``assets/textures/dark_brick.png``: charred, near-black brick.

A square texture that tiles without stretching. 8 courses of 128 px, three
bricks to a course (341.3 px): 2.67 : 1, the proportion of a hand-made brick
with its mortar. Stretcher bond: alternate courses are offset by half a
brick, which also tiles. Laid at 64 world units a tile, a brick is about
21 x 8 units (38 x 14 cm against the 100-unit player): a big brick.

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
COURSES = 8
PER_COURSE = 3
COURSE = SIZE / COURSES          # 128 px
BRICK = SIZE / PER_COURSE        # 341.3 px
MORTAR = 16.0                    # joint width, px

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


def bond(rng):
    """The wall's plan: each course's top and height, and where its bricks'
    joints fall.

    Course heights vary a little. Each course has its own bricks: mostly
    full ones, with the odd short or long one among them, their lengths
    adding up to the tile's width so the course wraps. A course's joints are
    kept clear of the joints of the courses above and below it, so no joint
    runs straight up the wall."""
    heights = rng.uniform(0.88, 1.12, COURSES)
    heights = heights / heights.sum() * SIZE
    tops = np.concatenate([[0.0], np.cumsum(heights)[:-1]])
    courses = []
    for c in range(COURSES):
        for _attempt in range(400):
            n = PER_COURSE + (1 if rng.uniform() < 0.3 else 0)
            lengths = rng.uniform(0.78, 1.22, n)
            odd = rng.integers(n)
            lengths[odd] *= rng.choice([0.5, 0.62, 1.35])     # the odd brick
            lengths = lengths / lengths.sum() * SIZE
            if lengths.min() < 0.38 * BRICK:
                continue
            joints = np.mod(rng.uniform(0, SIZE) + np.concatenate([[0.0], np.cumsum(lengths)[:-1]]), SIZE)
            neighbours = [courses[c - 1][1]] if c else []
            if c == COURSES - 1:
                neighbours.append(courses[0][1])
            clear = True
            for other in neighbours:
                gap = np.abs(joints[:, None] - other[None, :])
                gap = np.minimum(gap, SIZE - gap)
                if gap.min() < 0.22 * BRICK:
                    clear = False
            if clear:
                break
        order = np.argsort(joints)
        courses.append((lengths, joints[order]))
    return tops, heights, courses


def layout(rng, y, x):
    """Which brick each pixel belongs to, where it is in it, that brick's
    length and height, and how far the pixel is inside its outline.

    The joint lines wander (a domain warp). Each brick sits a little high or
    low and a little tilted, and proud or shy on each side, so the mortar
    lines break up and no two outlines match."""
    tops, heights, courses = bond(rng)
    wx = x + 2.7 * noise(rng, 27) + 0.5 * noise(rng, 7.5)
    wy = y + 2.1 * noise(rng, 27) + 0.4 * noise(rng, 7.5)
    wy = np.mod(wy, SIZE)
    course = np.clip(np.searchsorted(tops, wy, side='right') - 1, 0, COURSES - 1)
    ident = np.zeros(wy.shape, dtype=int)
    lx = np.zeros(wy.shape)
    length = np.zeros(wy.shape)
    first = 0
    for c, (_lengths, joints) in enumerate(courses):
        rows = course == c
        rel = np.mod(wx[rows] - joints[0], SIZE)
        starts = joints - joints[0]
        ends = np.concatenate([starts[1:], [SIZE]])
        k = np.clip(np.searchsorted(starts, rel, side='right') - 1, 0, len(starts) - 1)
        ident[rows] = first + k
        lx[rows] = rel - starts[k]
        length[rows] = (ends - starts)[k]
        first += len(starts)
    count = first
    ly = wy - tops[course]
    tall = heights[course]
    # Each brick: a little high or low, a little tilted, its own sides.
    lift = rng.uniform(-3.5, 3.5, count)[ident]
    slope = rng.uniform(-0.012, 0.012, count)[ident]
    ly = ly - lift - slope * (lx - length / 2.0)
    sides = rng.uniform(-2.0, 5.0, (count, 4))     # left, right, top, bottom
    s = sides[ident]
    edge = np.minimum(np.minimum(lx - s[..., 0], length - lx - s[..., 1]),
                      np.minimum(ly - s[..., 2], tall - ly - s[..., 3]))
    return ident, count, lx, ly, length, tall, edge - MORTAR / 2.0


def brick(seed=23):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float64) + 0.5
    ident, count, lx, ly, length, tall, inset = layout(rng, y, x)

    # Chipped arrises: bites out of the edge, bigger at corners.
    corner = np.minimum(np.minimum(lx, length - lx), 60.0) / 60.0
    bite = (np.clip(fbm(rng, 18, 3) - 0.7, 0.0, None) * 10.0
            + (1.0 - corner) * np.clip(noise(rng, 12), 0.0, None) * 6.0)
    inset = inset - bite
    face = smoothstep(-0.8, 0.8, inset)

    # Relief. A slab with rounded shoulders ...
    shoulder = np.sin(np.clip(inset, 0.0, 24.0) / 24.0 * np.pi / 2.0)
    # ... its own tilt and bulge ...
    u = (lx / length - 0.5) * 2.0
    v = (np.clip(ly / tall, 0.0, 1.0) - 0.5) * 2.0
    tilt = rng.normal(0.0, 1.0, (count, 3))[ident]
    bulge = 0.28 * tilt[..., 0] * u + 0.2 * tilt[..., 1] * v \
        - 0.3 * (0.6 + 0.4 * tilt[..., 2]) * (u * u * 0.6 + v * v)
    # ... lumps, a sandy grain, pits and hairline cracks.
    lumps = fbm(rng, 33, 4)
    grain = noise(rng, 0.9)
    pit_field = noise(rng, 3.3)
    pits = smoothstep(1.4, 2.6, pit_field) + 0.7 * smoothstep(2.0, 3.0, noise(rng, 7.5))
    crack_field = np.abs(fbm(rng, 45, 4, 0.5))
    cracks = (1.0 - smoothstep(0.0, 0.045, crack_field)) * smoothstep(0.2, 1.4, noise(rng, 90))
    h_brick = (1.0 + 0.55 * bulge + 0.16 * lumps + 0.018 * grain
               - 0.22 * np.clip(pits, 0, 1) - 0.25 * cracks)
    h_brick = h_brick * shoulder
    h_mortar = -0.35 + 0.05 * noise(rng, 1.2) + 0.04 * noise(rng, 12)
    height = h_brick * face + h_mortar * (1.0 - face)
    height = height * 13.0                     # px of relief, for the light

    # Albedo: charcoal, brick by brick, with ashy bloom.
    b_tone = rng.normal(0.0, 1.0, count)[ident]
    b_cast = rng.normal(0.0, 1.0, count)[ident]
    b_wear = rng.uniform(0.0, 1.0, count)[ident]
    mottle = fbm(rng, 54, 5)
    soot = smoothstep(0.2, 1.3, fbm(rng, 39, 4))
    albedo = (0.024 + 0.007 * b_tone + 0.012 * mottle + 0.004 * grain) * (1.0 - 0.55 * soot)
    bloom = smoothstep(0.5, 1.7, fbm(rng, 27, 5) + 0.8 * (b_wear - 0.55))
    albedo = albedo + bloom * (0.045 + 0.022 * noise(rng, 3).clip(-1, 1))
    albedo = albedo * (1.0 - 0.6 * np.clip(pits, 0, 1)) * (1.0 - 0.7 * cracks)
    albedo = np.clip(albedo, 0.012, 0.4)
    cool = np.array([0.90, 0.97, 1.10])
    warm = np.array([1.06, 1.0, 0.94])
    mix = np.clip(0.62 + 0.3 * b_cast, 0.0, 1.0)[..., None]
    rgb = albedo[..., None] * (cool * mix + warm * (1.0 - mix))

    # Fired clay where the char broke: chips near the arris (mostly the
    # lower one, where knocks land), the deeper pits, the odd crack.
    clay = np.array([0.30, 0.105, 0.032])
    lower = smoothstep(0.35, 0.95, ly / tall)
    near_edge = 1.0 - smoothstep(0.5, 12.0, inset)
    chips = near_edge * smoothstep(0.0, 0.9, fbm(rng, 7.5, 3)) * (0.25 + 0.75 * lower)
    rust = np.clip(chips * face
                   + 0.8 * smoothstep(2.1, 3.0, pit_field) * face
                   + 0.5 * cracks * smoothstep(0.6, 1.4, noise(rng, 30)), 0.0, 1.0)
    rust = rust * (0.55 + 0.45 * smoothstep(0.1, 0.8, b_wear))
    shade = (0.55 + 0.45 * noise(rng, 1.5).clip(-1, 1) * 0.5 + 0.25)
    rgb = rgb * (1.0 - rust[..., None]) + (clay * shade[..., None]) * rust[..., None]

    # Mortar: near black, gritty, a fleck of clay.
    m = 0.0055 + 0.002 * noise(rng, 1.0) + 0.003 * noise(rng, 15)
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
    cavity = np.clip((lowpass(height, 9.0) - height) / 6.0, 0.0, 1.0)
    deep = np.clip((lowpass(height, 27.0) - height) / 9.0, 0.0, 1.0)
    occlusion = (1.0 - 0.55 * cavity) * (1.0 - 0.5 * deep)
    # Cast shadow: a point is shadowed when the relief toward the light
    # rises above the ray to it.
    lit = np.ones_like(height)
    rise = key[2] / np.hypot(key[0], key[1])
    for step in range(1, 17):
        dx = int(round(key[0] * step / np.hypot(key[0], key[1]) * 2.2))
        dy = int(round(key[1] * step / np.hypot(key[0], key[1]) * 2.2))
        ahead = np.roll(height, (-dy, -dx), axis=(0, 1))
        over = ahead - (height + rise * step * 2.2)
        lit = np.minimum(lit, 1.0 - smoothstep(0.0, 2.0, over))
    light = (0.14 + 1.35 * lambert * (0.25 + 0.75 * lit)) * occlusion
    rgb = rgb * light[..., None]
    gloss = sheen * face * (0.05 + 0.04 * (1.0 - bloom)) * (1.0 - 0.5 * soot) * occlusion
    rgb = rgb + gloss[..., None] * np.array([0.75, 0.85, 1.0])
    return np.clip(rgb, 0.0, 1.0)


def main():
    rgb = brick()
    srgb = np.round(rgb ** (1 / 2.2) * 255.0).astype(np.uint8)
    Image.fromarray(srgb).save(OUT, optimize=True)
    print('wrote', os.path.relpath(OUT, ROOT))


if __name__ == '__main__':
    main()
