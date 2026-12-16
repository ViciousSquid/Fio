"""Make Fio's cardboard box textures: brush textures with their material maps.

    python3 fio-rs/tools/make_cardboard_textures.py

A cardboard box in Fio is a brush. Writes four textures into assets/textures/,
each with its normal map, its material map and a material sidecar:

    Cardboard.png        plain board (a box's bottom, or anything cardboard)
    Cardboard_Side.png   a long side: the "this way up" arrows and a barcode
    Cardboard_End.png    an end: the packing tape running down the middle
    Cardboard_Top.png    the top: two flaps meeting at a seam, taped along it

    <name>_n.webp        normal map (OpenGL, +Y up), height in alpha
    <name>_m.webp        R occlusion, G roughness, B metalness (no emission)
    <name>.mat.json      the parameters (no "generated" block: these maps are
                         made here, so tools/make_material_maps.py leaves them)

Each texture is meant to be fitted to its face (a face's default UV mode).
The renderers run v up a wall, so the arrows point up on any box size. On the
top face u runs along x, so the tape on the top runs along x and meets the
tape coming up the x-facing ends: give a box its long side along x, or turn
the top face's texture a quarter.

Everything is drawn procedurally from fixed seeds, so a run always makes the
same pictures. No lettering: on two of a box's four walls the texture is seen
mirrored, and the arrows and the barcode read the same either way.
"""
import json
import os

import numpy as np
from PIL import Image, ImageDraw

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(REPO, 'assets', 'textures')
SIZE = 512
TAPE = 104                   # tape width in pixels (about a fifth of a face)

BOARD = np.array([178.0, 136.0, 88.0])
TAPE_RGB = np.array([196.0, 140.0, 62.0])
INK = np.array([40.0, 31.0, 25.0])


def smooth_noise(rng, h, w, cell):
    """Value noise: a random grid of *cell* pixels, smoothly enlarged."""
    gh, gw = h // cell + 2, w // cell + 2
    grid = rng.random((gh, gw))
    ys, xs = np.arange(h) / cell, np.arange(w) / cell
    y0, x0 = ys.astype(int), xs.astype(int)
    fy, fx = (ys - y0)[:, None], (xs - x0)[None, :]
    fy, fx = fy * fy * (3 - 2 * fy), fx * fx * (3 - 2 * fx)
    a, b = grid[y0][:, x0], grid[y0][:, x0 + 1]
    c, d = grid[y0 + 1][:, x0], grid[y0 + 1][:, x0 + 1]
    return (a * (1 - fx) + b * fx) * (1 - fy) + (c * (1 - fx) + d * fx) * fy


def blur(a, r):
    """Box blur of radius *r* along both axes, edges clamped."""
    if r <= 0:
        return a
    k = 2 * r + 1
    p = np.pad(a, ((r, r), (0, 0)), mode='edge')
    c = np.vstack([np.zeros((1, p.shape[1])), np.cumsum(p, axis=0)])
    a = (c[k:] - c[:-k]) / k
    p = np.pad(a, ((0, 0), (r, r)), mode='edge')
    c = np.hstack([np.zeros((p.shape[0], 1)), np.cumsum(p, axis=1)])
    return (c[:, k:] - c[:, :-k]) / k


class Board:
    """One texture being painted: colour, height, roughness and occlusion."""

    def __init__(self, seed):
        self.rng = rng = np.random.default_rng(seed)
        n = SIZE
        mottle = ((smooth_noise(rng, n, n, 128) - 0.5) * 0.10
                  + (smooth_noise(rng, n, n, 32) - 0.5) * 0.08)
        streak = np.repeat(blur(rng.random((n, n // 4 + 1)) - 0.5, 1), 4, axis=1)[:, :n] * 0.06
        speck = (rng.random((n, n)) > 0.9985) * -0.22
        shade = 1.0 + mottle + streak + speck
        self.color = BOARD[None, None, :] * shade[:, :, None]
        self.height = 0.5 + mottle * 0.5 + streak * 0.25
        self.rough = 0.86 + (smooth_noise(rng, n, n, 64) - 0.5) * 0.06
        self.ao = np.ones((n, n))
        self.yy, self.xx = np.mgrid[0:n, 0:n].astype(float)

    def flutes(self, vertical=True, period=7.0, depth=0.035):
        """The corrugation showing faintly through the liner."""
        t = self.xx if vertical else self.yy
        wave = np.sin(t / period * 2 * np.pi)
        self.height += wave * depth
        self.color *= (1.0 + wave * 0.016)[:, :, None]

    def crushed_edges(self, width=14):
        """Darker, worn, slightly rounded edges: where the face meets the next."""
        n = SIZE - 1
        d = np.minimum(np.minimum(self.xx, n - self.xx), np.minimum(self.yy, n - self.yy))
        t = np.clip(d / width, 0, 1)
        wear = smooth_noise(self.rng, SIZE, SIZE, 6) * 0.5 + 0.5
        k = (1 - t) ** 2 * wear
        self.color *= (1 - 0.30 * k)[:, :, None]
        self.height -= 0.18 * (1 - t) ** 3
        self.ao *= 1 - 0.22 * (1 - t) ** 2
        self.rough += 0.05 * k

    def dents(self, count):
        """A few soft knocks from handling."""
        for _ in range(count):
            cx, cy = self.rng.uniform(60, SIZE - 60, 2)
            r = self.rng.uniform(12, 28)
            d = np.hypot(self.xx - cx, self.yy - cy) / r
            bump = np.clip(1 - d * d, 0, 1) ** 2
            self.height -= bump * 0.12
            self.color *= (1 - bump * 0.06)[:, :, None]
            self.ao *= 1 - bump * 0.10

    def tape(self, horizontal):
        """Packing tape across the middle: glossy, translucent, crinkled, its
        edges catching the light."""
        across = (self.yy if horizontal else self.xx) - SIZE / 2
        along = self.xx if horizontal else self.yy
        inside = np.abs(across) <= TAPE / 2
        edge = np.clip(1 - np.abs(np.abs(across) - TAPE / 2) / 2.5, 0, 1)
        crease = np.zeros((SIZE, SIZE))
        for _ in range(int(self.rng.integers(10, 16))):
            a = self.rng.uniform(0, SIZE)
            slope = self.rng.uniform(-0.7, 0.7)
            dist = np.abs(along - (a + across * slope))
            crease += (np.clip(1 - dist / self.rng.uniform(1.0, 3.0), 0, 1)
                       * self.rng.uniform(0.15, 0.6))
        crease = np.clip(crease, 0, 1) * inside
        sheen = (smooth_noise(self.rng, SIZE, SIZE, 24) - 0.5) * 0.10
        tinted = self.color * 0.30 + TAPE_RGB[None, None, :] * 0.74 * (1 + sheen * 2)[:, :, None]
        tinted *= (1 + crease * 0.08)[:, :, None]
        self.color = np.where(inside[:, :, None], tinted, self.color)
        self.color *= (1 - edge * 0.18)[:, :, None]
        self.height += inside * 0.06 + crease * 0.05 + edge * 0.04
        self.rough = np.where(inside, 0.30 + crease * 0.25 + sheen, self.rough)

    def seam(self):
        """The two flaps meeting across the middle, one a touch lighter."""
        y = self.yy - SIZE / 2
        gap = np.clip(1 - np.abs(y) / 2.2, 0, 1)
        self.color *= np.where(y < 0, 1.03, 0.97)[:, :, None]
        self.color *= (1 - 0.55 * gap)[:, :, None]
        self.height -= 0.25 * gap
        self.ao *= 1 - 0.45 * gap

    def ink(self, mask, alpha=0.85):
        """Print *mask* (0..1) in worn ink."""
        worn = np.clip(smooth_noise(self.rng, SIZE, SIZE, 3) * 1.4, 0, 1)
        a = mask * alpha * (0.55 + 0.45 * worn)
        self.color = self.color * (1 - a[:, :, None]) + INK[None, None, :] * a[:, :, None]
        self.rough -= a * 0.06

    def write(self, name, params):
        diffuse = np.clip(self.color, 0, 255).astype(np.uint8)
        Image.fromarray(diffuse, 'RGB').save(os.path.join(OUT, name + '.png'), optimize=True)
        hgt = blur(self.height, 1)
        gy, gx = np.gradient(hgt)                        # rows run down the image
        k = 6.0
        nx, ny, nz = -gx * k, gy * k, np.ones_like(hgt)  # OpenGL: +Y up the image
        norm = np.sqrt(nx * nx + ny * ny + nz * nz)
        nmap = np.stack([(nx / norm + 1) * 127.5, (ny / norm + 1) * 127.5,
                         (nz / norm + 1) * 127.5, np.clip(hgt, 0, 1) * 255], axis=-1)
        Image.fromarray(np.clip(nmap, 0, 255).astype(np.uint8), 'RGBA').save(
            os.path.join(OUT, name + '_n.webp'), lossless=True)
        mmap = np.stack([np.clip(self.ao, 0, 1) * 255, np.clip(self.rough, 0.05, 1) * 255,
                         np.zeros_like(self.ao)], axis=-1)
        Image.fromarray(np.clip(mmap, 0, 255).astype(np.uint8), 'RGB').save(
            os.path.join(OUT, name + '_m.webp'), lossless=True)
        with open(os.path.join(OUT, name + '.mat.json'), 'w') as f:
            json.dump(params, f, indent=2, sort_keys=True)
            f.write('\n')


def arrows_mask(cx, cy, s):
    """ISO 780 "this way up": two arrows standing on a bar, *s* pixels tall."""
    img = Image.new('L', (SIZE, SIZE), 0)
    d = ImageDraw.Draw(img)
    shaft, head_w, head_h = s * 0.11, s * 0.34, s * 0.30
    for ox in (-s * 0.22, s * 0.22):
        x, top = cx + ox, cy - s * 0.5
        d.polygon([(x, top), (x - head_w / 2, top + head_h), (x + head_w / 2, top + head_h)],
                  fill=255)
        d.rectangle([x - shaft / 2, top + head_h - 1, x + shaft / 2, cy + s * 0.32], fill=255)
    d.rectangle([cx - s * 0.42, cy + s * 0.40, cx + s * 0.42, cy + s * 0.5], fill=255)
    return np.asarray(img, dtype=float) / 255.0


def barcode_mask(rng, x, y, w, h):
    img = Image.new('L', (SIZE, SIZE), 0)
    d = ImageDraw.Draw(img)
    px = x
    while px < x + w:
        bar = int(rng.choice([2, 2, 3, 4, 6]))
        if rng.random() < 0.55:
            d.rectangle([px, y, px + bar - 1, y + h], fill=255)
        px += bar
    return np.asarray(img, dtype=float) / 255.0


PARAMS = {'ao_strength': 1.0, 'detail': 0.5, 'emission': 1.0, 'emission_mask': None,
          'emission_threshold': None, 'height_strength': 0.4, 'invert': False,
          'metal': 0.0, 'parallax': 0.6, 'roughness_base': 0.85, 'roughness_range': 0.15}


def main():
    os.makedirs(OUT, exist_ok=True)

    plain = Board(1)
    plain.flutes()
    plain.dents(2)
    plain.crushed_edges()
    plain.write('Cardboard', PARAMS)

    side = Board(2)
    side.flutes()
    side.dents(2)
    side.ink(arrows_mask(SIZE - 112, 120, 150))
    side.ink(barcode_mask(side.rng, 44, SIZE - 110, 150, 52), alpha=0.8)
    side.crushed_edges()
    side.write('Cardboard_Side', PARAMS)

    end = Board(3)
    end.flutes()
    end.dents(1)
    end.tape(horizontal=False)
    end.crushed_edges()
    end.write('Cardboard_End', PARAMS)

    top = Board(4)
    top.flutes(vertical=False, period=9.0, depth=0.02)
    top.seam()
    top.tape(horizontal=True)
    top.crushed_edges()
    top.write('Cardboard_Top', PARAMS)

    print('wrote Cardboard, Cardboard_Side, Cardboard_End, Cardboard_Top '
          '(+ _n.webp, _m.webp, .mat.json) in', OUT)


if __name__ == '__main__':
    main()
