#!/usr/bin/env python3
"""Make the conference room's textures (assets/textures):

* ``conference_floor.png`` -- polished black marble tiles, 2 x 2 to the
  image (60 cm tiles at 66.7 units a repeat): near-black stone, clouded,
  with pale veins that wander from tile to tile as cut stone does, and
  fine dark joints. Its sidecar makes it glossy in HD_High (reflections).
* ``acoustic_black.png`` -- a matte black acoustic ceiling: felted fibre,
  dead flat.
* ``led_smoke.gif`` -- the LED wall's picture: smoke rising through black,
  drifting from blue to violet, a 4.2 s loop. Smoke made from noise periodic in space and
  time (built in the frequency domain): it rises a whole picture height a
  loop and changes as it goes, and the last frame runs into the first.
  Its sidecar makes it glow in HD_High (engine.material_maps: a GIF gets
  maps only when it has a sidecar).

Every still image tiles both ways.

    python3 tools/make_conference_textures.py
"""
import os

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TEXTURES = os.path.join(ROOT, 'assets', 'textures')


def band_noise(rng, shape, low, high, power=1.0):
    """Noise periodic over *shape* with frequencies *low*..*high* (cycles
    per extent, as a radius over all axes), weighted 1/f**power; unit spread."""
    grids = np.meshgrid(*[np.fft.fftfreq(n) * n for n in shape], indexing='ij')
    f = np.sqrt(sum(g * g for g in grids))
    band = (f >= low) & (f <= high)
    weight = np.where(band, 1.0 / np.maximum(f, 1.0) ** power, 0.0)
    spectrum = (rng.normal(size=shape) + 1j * rng.normal(size=shape)) * weight
    out = np.real(np.fft.ifftn(spectrum))
    return out / (out.std() + 1e-12)


def to_srgb8(linear):
    return (np.clip(linear, 0.0, 1.0) ** (1.0 / 2.2) * 255.0 + 0.5).astype(np.uint8)


# --- the floor ----------------------------------------------------------------

def _sample(field, y, x):
    """*field* (rows x cols, periodic) at fractional rows *y*, columns *x*,
    bilinear, wrapping."""
    h, w = field.shape
    y0, x0 = np.floor(y).astype(int), np.floor(x).astype(int)
    fy, fx = y - y0, x - x0
    y0, x0 = y0 % h, x0 % w
    y1, x1 = (y0 + 1) % h, (x0 + 1) % w
    top = field[y0, x0] * (1 - fx) + field[y0, x1] * fx
    bottom = field[y1, x0] * (1 - fx) + field[y1, x1] * fx
    return top * (1 - fy) + bottom * fy


def _marble_tile(rng, n):
    """One tile of Nero Marquina: black stone and long pale veins that run
    across it at a slant, wander, branch and fade."""
    v, u = np.mgrid[0:n, 0:n] / float(n)
    cloud = band_noise(rng, (n, n), 1, 8, 1.3)
    grain = band_noise(rng, (n, n), 50, 200, 0.0)
    stone = 0.0075 * (1.0 + 0.3 * cloud + 0.1 * grain)
    theta = rng.uniform(0.35, 0.95) * (1 if rng.random() < 0.5 else -1)
    along = u * np.cos(theta) + v * np.sin(theta)
    veins = np.zeros((n, n))
    for k, (count, width, amp) in enumerate(((1.6, 0.010, 1.0), (3.5, 0.005, 0.55),
                                             (7.0, 0.0025, 0.3))):
        # Warped, but never so steeply that a vein folds back into a loop.
        warp = band_noise(rng, (n, n), 1, 3, 1.4)
        wobble = band_noise(rng, (n, n), 4, 10, 1.0)
        field = (along * count + 0.09 * count * warp + 0.006 * count * wobble
                 + rng.random())
        off = np.abs(field - np.round(field))
        w = width * (0.5 + np.clip(0.7 + 0.5 * band_noise(rng, (n, n), 1, 5, 1.0), 0.0, 1.5))
        line = np.exp(-(off / w) ** 2)
        fade = np.clip(0.55 + 0.65 * band_noise(rng, (n, n), 1, 4, 1.0), 0.0, 1.0)
        veins = np.maximum(veins, amp * line * fade)
    # A haze of pale stone about the main veins.
    halo = np.clip(veins, 0.0, 1.0)
    for _ in range(3):
        halo = 0.25 * (np.roll(halo, 2, 0) + np.roll(halo, -2, 0)
                       + np.roll(halo, 2, 1) + np.roll(halo, -2, 1))
    return stone + 0.30 * veins ** 1.3 + 0.035 * halo


def conference_floor(size=1024, seed=31):
    rng = np.random.default_rng(seed)
    tiles = 2
    tile = size // tiles
    joint = 3
    stone = np.zeros((size, size))
    for ty in range(tiles):
        for tx in range(tiles):
            stone[ty * tile:(ty + 1) * tile, tx * tile:(tx + 1) * tile] = _marble_tile(rng, tile)
    rgb = np.stack([stone * 0.98, stone, stone * 1.03], axis=-1)
    # Joints: a thin dark line round each tile (at the image's edges and
    # middle, so the joint is whole where the image repeats).
    y, x = np.mgrid[0:size, 0:size]
    edge = np.minimum(np.minimum(x % tile, tile - 1 - x % tile),
                      np.minimum(y % tile, tile - 1 - y % tile))
    joint_mask = np.clip((joint - edge) / 1.5, 0.0, 1.0)[..., None]
    rgb = rgb * (1.0 - joint_mask) + 0.003 * joint_mask
    return Image.fromarray(to_srgb8(rgb))


# --- the ceiling --------------------------------------------------------------

def acoustic_black(size=512, seed=37):
    rng = np.random.default_rng(seed)
    fibre = band_noise(rng, (size, size), 80, 250, 0.0)
    felt = band_noise(rng, (size, size), 8, 40, 1.0)
    value = 0.012 * (1.0 + 0.25 * fibre + 0.15 * felt)
    rgb = np.stack([value, value, value * 1.04], axis=-1)
    return Image.fromarray(to_srgb8(rgb))


def anodised_black(size=256, seed=43):
    """Black anodised aluminium, the windows' and partitions' frames: a
    fine brushed grain along U, a faint cloud."""
    rng = np.random.default_rng(seed)
    grain = band_noise(rng, (size, size), 1, 6, 0.0)          # rows: long streaks
    grain = grain + 0.6 * band_noise(rng, (size, size), 40, 120, 0.0) * 0.3
    cloud = band_noise(rng, (size, size), 2, 8, 1.0)
    streak = np.repeat(band_noise(rng, (size, 1), 30, 120, 0.0), size, axis=1)
    value = 0.022 * (1.0 + 0.10 * streak + 0.04 * grain + 0.06 * cloud)
    rgb = np.stack([value, value * 1.01, value * 1.04], axis=-1)
    return Image.fromarray(to_srgb8(rgb))


# --- the LED wall's smoke -----------------------------------------------------

SMOKE_W, SMOKE_H, SMOKE_FRAMES = 400, 150, 60
SMOKE_FRAME_MS = 70


def _smoke_layer(rng, rise):
    """Smoke density, frames x rows x columns, 0..1, rising *rise* rows a
    frame: soft cloud-like noise over many octaves, looked up where a slow
    second noise pushes it, so it curls; periodic in time, so the loop
    closes."""
    t, h, w = SMOKE_FRAMES, SMOKE_H, SMOKE_W
    base = band_noise(rng, (t, h, w), 1.0, 24, 1.8)
    qx, qy = (band_noise(rng, (t, h, w), 1, 4, 1.4) for _ in range(2))
    y, x = np.mgrid[0:h, 0:w].astype(np.float64)
    out = np.zeros((t, h, w))
    for k in range(t):
        yy = y + k * rise
        f = _sample(base[k], yy + 9.0 * _sample(qy[k], yy, x), x + 14.0 * _sample(qx[k], yy, x))
        density = np.clip((f + 0.2) / 2.6, 0.0, 1.0)
        out[k] = density ** 2.4
    return out


def led_smoke(seed=41):
    rng = np.random.default_rng(seed)
    smoke = _smoke_layer(rng, -3)
    # Its colour: blue to violet, drifting slowly across the wall.
    hue = band_noise(rng, (SMOKE_FRAMES, SMOKE_H, SMOKE_W), 1, 3, 1.0)
    hue = np.clip(0.5 + 0.45 * hue, 0.0, 1.0)
    blue, violet = np.array([0.10, 0.32, 1.00]), np.array([0.55, 0.14, 0.95])
    rows = np.linspace(0.0, 1.0, SMOKE_H)[:, None]
    cols = np.linspace(-1.0, 1.0, SMOKE_W)[None, :]
    lift = (0.45 + 0.55 * rows) * (1.0 - 0.3 * cols ** 2)    # denser low down
    frames = []
    for k in range(SMOKE_FRAMES):
        d = smoke[k] * lift
        tint = blue * (1.0 - hue[k][..., None]) + violet * hue[k][..., None]
        rgb = d[..., None] * tint + (d ** 3)[..., None] * np.array([0.9, 0.9, 1.0])
        rgb = rgb / (1.0 + 0.4 * rgb)                # a soft shoulder
        frames.append(to_srgb8(rgb * 1.4))
    # One palette for every frame, so nothing flickers between them.
    sample = np.concatenate([frames[k] for k in range(0, SMOKE_FRAMES, 6)], axis=0)
    palette = Image.fromarray(sample).quantize(colors=255, method=Image.Quantize.MEDIANCUT)
    images = [Image.fromarray(f).quantize(palette=palette, dither=Image.Dither.FLOYDSTEINBERG)
              for f in frames]
    return images


def main():
    conference_floor().save(os.path.join(TEXTURES, 'conference_floor.png'))
    acoustic_black().save(os.path.join(TEXTURES, 'acoustic_black.png'))
    anodised_black().save(os.path.join(TEXTURES, 'anodised_black.png'))
    frames = led_smoke()
    frames[0].save(os.path.join(TEXTURES, 'led_smoke.gif'), save_all=True,
                   append_images=frames[1:], duration=SMOKE_FRAME_MS, loop=0,
                   optimize=False, disposal=1)
    for name in ('conference_floor.png', 'acoustic_black.png', 'anodised_black.png',
                 'led_smoke.gif'):
        path = os.path.join(TEXTURES, name)
        print('%s (%d KB)' % (path, os.path.getsize(path) // 1024))


if __name__ == '__main__':
    main()
