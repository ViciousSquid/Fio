#!/usr/bin/env python3
"""Draw the keyboard-key pictures the Play hint shows (engine/view_hud.py):
``assets/editor/keys/esc.png``, ``f1.png`` (F1: fullscreen), ``e.png`` (the
use key, for prompts such as "[E] Open") and ``f11.png`` (F11: the next
renderer, for the ``tip`` command), packed into
``assets/editor.fiopak`` (editor artwork: never listed in the asset browser).

Each is a black keycap seen from a little above and in front: a sculpted
top face, dished and lit from the upper left, inset on a taller skirt that
shows more at the front, a glossy highlight along the top edge, a soft
shadow under it, and its legend in white (URW Gothic, tools/fonts). The
picture is SIZE square with the key's body KEY_FRACTION of it, the rest the
shadow's room.

    python3 tools/make_key_images.py
"""
import os
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
FOLDER = ROOT / 'assets' / 'editor' / 'keys'
SIZE = 256
#: The key's body, as a fraction of the picture (view_hud scales by it).
KEY_FRACTION = 200.0 / 256.0
SS = 4                                  # supersampling
KEYS = {'esc': 'ESC', 'f1': 'F1', 'e': 'E', 'f11': 'F11'}


def _rounded(size, box, radius):
    """A soft-edged rounded rectangle mask (float 0..1) on a canvas."""
    im = Image.new('L', (size, size), 0)
    ImageDraw.Draw(im).rounded_rectangle(box, radius=radius, fill=255)
    return np.asarray(im, dtype=np.float64) / 255.0


def _over(dst, rgb, alpha):
    """Composite *rgb* (HxWx3 or 3) with *alpha* (HxW) over *dst* (RGBA)."""
    a = alpha[..., None]
    out_a = a + dst[..., 3:4] * (1 - a)
    out_rgb = (np.broadcast_to(rgb, dst[..., :3].shape) * a
               + dst[..., :3] * dst[..., 3:4] * (1 - a)) / np.maximum(out_a, 1e-6)
    return np.concatenate([out_rgb, out_a], -1)


def keycap(label):
    n = SIZE * SS
    y, x = np.mgrid[0:n, 0:n].astype(np.float64) / n
    canvas = np.zeros((n, n, 4))
    k0 = (1 - KEY_FRACTION) / 2 * n
    k1 = n - k0
    # The shadow on the desk, below and a touch right.
    shadow = _rounded(n, (k0 + 4 * SS, k0 + 14 * SS, k1 + 4 * SS, k1 + 12 * SS), 30 * SS)
    shadow = np.asarray(Image.fromarray((shadow * 255).astype(np.uint8)).filter(
        ImageFilter.GaussianBlur(9 * SS)), dtype=np.float64) / 255.0
    canvas = _over(canvas, np.zeros(3), shadow * 0.55)
    # The skirt: near black, lighter where it turns to the light (top, left).
    skirt = _rounded(n, (k0, k0, k1, k1), 28 * SS)
    t = (y * n - k0) / (k1 - k0)
    s = (x * n - k0) / (k1 - k0)
    shade = 0.075 - 0.055 * t + 0.02 * (1 - s)
    rgb = np.stack([shade, shade, shade * 1.06], -1)
    canvas = _over(canvas, rgb, skirt)
    # The rim where skirt meets the desk: a thin dark line.
    inner = _rounded(n, (k0 + 2 * SS, k0 + 2 * SS, k1 - 2 * SS, k1 - 2 * SS), 26 * SS)
    canvas = _over(canvas, np.array([0.01, 0.01, 0.012]), np.clip(skirt - inner, 0, 1) * 0.8)
    # The top face: inset more at the front (the skirt shows there), dished.
    f0x, f1x = k0 + 20 * SS, k1 - 20 * SS
    f0y, f1y = k0 + 12 * SS, k1 - 34 * SS
    face = _rounded(n, (f0x, f0y, f1x, f1y), 20 * SS)
    u = (x * n - f0x) / (f1x - f0x)
    v = (y * n - f0y) / (f1y - f0y)
    # A concave dish lit from the upper left: dark under the top-left lip,
    # light on the lower-right slope.
    dish = 0.5 - 0.5 * np.cos(np.clip(v, 0, 1) * np.pi)
    level = 0.15 + 0.07 * dish - 0.035 * np.clip(u, 0, 1) + 0.03 * (1 - np.clip(v, 0, 1))
    lip = np.exp(-np.clip(v, 0, 1) / 0.05) * 0.08 + np.exp(-np.clip(u, 0, 1) / 0.05) * 0.04
    level = level - lip
    canvas = _over(canvas, np.stack([level, level, level * 1.05], -1), face)
    # The face's edge catches the light along the top and left.
    face_in = _rounded(n, (f0x + 2.5 * SS, f0y + 2.5 * SS, f1x - 2.5 * SS, f1y - 1.5 * SS), 18 * SS)
    edge = np.clip(face - face_in, 0, 1)
    lit = np.clip(1.2 - v * 1.6, 0, 1) * np.clip(1.25 - u * 0.9, 0, 1)
    canvas = _over(canvas, np.array([0.55, 0.55, 0.58]), edge * lit * 0.85)
    # A soft gloss across the top face's upper part.
    gloss = face * np.clip(1 - v / 0.45, 0, 1) ** 2 * np.clip(1 - np.abs(u - 0.4) / 0.7, 0, 1)
    canvas = _over(canvas, np.array([1.0, 1.0, 1.0]), gloss * 0.10)
    # The legend, white, a hair raised from the dish.
    text = Image.new('L', (n, n), 0)
    d = ImageDraw.Draw(text)
    font = ImageFont.truetype(str(HERE / 'fonts' / 'URWGothic-Demi.otf'), 54 * SS)
    w = d.textlength(label, font=font)
    box = d.textbbox((0, 0), label, font=font)
    cx, cy = (f0x + f1x) / 2, (f0y + f1y) / 2
    d.text((cx - w / 2, cy - (box[1] + box[3]) / 2), label, font=font, fill=255)
    legend = np.asarray(text, dtype=np.float64) / 255.0
    canvas = _over(canvas, np.array([0.94, 0.94, 0.94]), legend)
    rgba = (np.clip(canvas, 0, 1) * 255 + 0.5).astype(np.uint8)
    # The colour is premultiplied-free; un-premultiplied edges stay clean.
    return Image.fromarray(rgba).resize((SIZE, SIZE), Image.LANCZOS)


def main():
    sys.path.insert(0, str(ROOT))
    from tools.pack_assets import pack_category
    FOLDER.mkdir(parents=True, exist_ok=True)
    made = []
    for name, label in KEYS.items():
        path = FOLDER / (name + '.png')
        keycap(label).save(path, optimize=True)
        made.append(path)
        print(path.relative_to(ROOT))
    # Into editor.fiopak (read in place); the loose files were only the
    # packer's input, so they do not linger as overrides.
    pack_category(ROOT, 'editor')
    for path in made:
        path.unlink()
    for folder in (FOLDER, FOLDER.parent):
        if folder.is_dir() and not any(folder.iterdir()):
            folder.rmdir()


if __name__ == '__main__':
    main()
