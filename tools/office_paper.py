#!/usr/bin/env python3
"""Paperwork and wall things for the 1970s office: the pictures that make a
room look worked in. Used by tools/make_70s_textures.py (surfaces) and
tools/make_70s_models.py (the clock's face, the whiteboard's notes).

Every picture is drawn here, deterministic from its seed; there is no real
company, person or product in any of them. Handwriting is drawn as pen
strokes that read as writing from arm's length, not as text.
"""
from __future__ import annotations

import math
import os

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONTS = os.path.join(HERE, 'fonts')
#: A typewriter face if the system has one; URW Gothic otherwise.
TYPEWRITER = ('/usr/share/fonts/truetype/freefont/FreeMono.ttf',
              '/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf',
              '/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf')

BROWN, ORANGE, MUSTARD = (120, 68, 34), (214, 104, 38), (222, 168, 48)
CREAM, AVOCADO, RUST = (238, 228, 204), (132, 146, 62), (170, 70, 36)
BIRO_BLUE, BIRO_BLACK, RED_PEN = (32, 52, 128), (30, 28, 30), (176, 36, 30)


def gothic(size, demi=False):
    name = 'URWGothic-Demi.otf' if demi else 'URWGothic-Book.otf'
    return ImageFont.truetype(os.path.join(FONTS, name), size)


def typewriter(size):
    for path in TYPEWRITER:
        if os.path.isfile(path):
            return ImageFont.truetype(path, size)
    return gothic(size)


# --- handwriting -----------------------------------------------------------

def scribble_word(draw, x, y, length, height, rng, colour, width=2):
    """One handwritten word from *x* along the baseline *y*: a run of
    joined loops, the odd tall letter, a slight slope. Returns its end x."""
    n = max(4, int(length / (height * 0.42)))
    pts = []
    slope = rng.uniform(-0.04, 0.02)
    for k in range(n * 6 + 1):
        t = k / 6.0
        px = x + t * height * 0.42
        tall = 1.0
        if rng.random() < 0.06:
            tall = rng.choice([1.9, -1.4])
        amp = height * 0.5 * (0.6 + 0.4 * rng.random()) * (tall if k % 6 in (2, 3) else 1.0)
        py = y - amp * (0.5 + 0.5 * math.sin(t * math.pi * 2.0 + rng.uniform(-0.3, 0.3))) - slope * (px - x)
        pts.append((px, py))
    draw.line(pts, fill=colour, width=width, joint='curve')
    return pts[-1][0]


def scribble_line(draw, x0, y, x1, height, rng, colour, width=2, gap=None):
    """A handwritten line of words from *x0* towards *x1*."""
    x = x0
    gap = gap or height * 0.7
    while x < x1 - height * 2:
        length = rng.uniform(height * 1.4, height * 5.0)
        length = min(length, x1 - x)
        x = scribble_word(draw, x, y + rng.uniform(-1, 1), length, height, rng, colour, width) + gap


def underline(draw, x0, x1, y, rng, colour, width=2):
    pts = [(x, y + rng.uniform(-1.2, 1.2)) for x in np.linspace(x0, x1, 8)]
    draw.line(pts, fill=colour, width=width, joint='curve')


def _paper_grain(im, rng, amount=6.0):
    a = np.asarray(im, dtype=np.float64)
    n = rng.normal(0.0, amount, a.shape[:2])[..., None]
    return Image.fromarray(np.clip(a + n, 0, 255).astype(np.uint8))


# --- paper -------------------------------------------------------------------

def legal_pad(width=256, height=384, seed=5, written=True):
    """A yellow ruled pad: blue lines, the red double margin, the glued
    binding at the top; a page of notes in biro and a doodle."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (246, 232, 150))
    d = ImageDraw.Draw(im)
    top = int(height * 0.09)
    d.rectangle((0, 0, width, top), fill=(120, 96, 70))
    step = height / 30.0
    for k in range(4, 31):
        d.line((0, k * step, width, k * step), fill=(150, 170, 200), width=1)
    mx = int(width * 0.16)
    d.line((mx, top, mx, height), fill=(210, 110, 110), width=1)
    d.line((mx + 3, top, mx + 3, height), fill=(210, 110, 110), width=1)
    if written:
        lines = rng.integers(8, 18)
        for k in range(5, 5 + lines):
            y = k * step - 2
            x0 = mx + 6 + (12 if rng.random() < 0.3 else 0)
            scribble_line(d, x0, y, width - rng.uniform(8, 60), step * 0.55, rng, BIRO_BLUE, 1)
        # A boxed doodle in the corner, a ticked list.
        cx, cy = width - 40, height - 40
        for r in range(4):
            d.rectangle((cx - 14 - r * 3, cy - 14 - r * 3, cx + 14 + r * 3, cy + 14 + r * 3),
                        outline=BIRO_BLUE, width=1)
    return _paper_grain(im, rng, 3.0)


def typed_memo(width=256, height=330, seed=11, title='MEMORANDUM'):
    """A typed office memo: TO / FROM / DATE / RE, a rule, paragraphs of
    type with a signature scrawl and a coffee ring."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 241, 232))
    d = ImageDraw.Draw(im)
    f = typewriter(max(8, width // 26))
    fb = gothic(max(10, width // 16), demi=True)
    d.text((width * 0.08, height * 0.05), title, fill=(40, 38, 40), font=fb)
    y = height * 0.16
    for label in ('TO:', 'FROM:', 'DATE:', 'RE:'):
        d.text((width * 0.08, y), label, fill=(46, 44, 46), font=f)
        scribble_line(d, width * 0.3, y + f.size * 0.9, width * 0.85, f.size * 0.7, rng, (60, 58, 60), 1)
        y += f.size * 1.5
    d.line((width * 0.08, y + 2, width * 0.92, y + 2), fill=(60, 60, 60), width=1)
    y += f.size
    chars = 'abcdefghijklmnopqrstuvwxyz        '
    while y < height * 0.82:
        line = ''.join(rng.choice(list(chars), int(width * 0.84 / (f.size * 0.6))))
        if rng.random() < 0.12:
            y += f.size * 0.8
            continue
        d.text((width * 0.08, y), line, fill=(56, 54, 58), font=f)
        y += f.size * 1.25
    scribble_word(d, width * 0.55, height * 0.92, width * 0.3, f.size * 1.4, rng, BIRO_BLUE, 2)
    return _paper_grain(im, rng, 3.0)


def calendar_sheet(width=256, height=330, month='OCTOBER', year='1978', first=0, days=31, seed=21):
    """A wall planner's month: a coloured photo block of an abstract, the
    month in Gothic, a grid of days, some ringed or crossed in biro."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (246, 244, 236))
    d = ImageDraw.Draw(im)
    ph = int(height * 0.38)
    for k, c in enumerate((ORANGE, MUSTARD, BROWN, RUST)):
        d.rectangle((0, k * ph // 4, width, (k + 1) * ph // 4), fill=c)
    d.ellipse((width * 0.55, ph * 0.15, width * 0.95, ph * 0.95), fill=CREAM)
    fm = gothic(max(10, width // 12), demi=True)
    d.text((width * 0.06, ph + 6), '%s %s' % (month, year), fill=(50, 40, 34), font=fm)
    gy = ph + fm.size * 1.8
    cw, rh = width / 7.0, (height - gy - 6) / 6.0
    fd = gothic(max(7, width // 22))
    for k in range(days):
        cell = first + k
        cx, cy = (cell % 7) * cw, gy + (cell // 7) * rh
        d.rectangle((cx, cy, cx + cw, cy + rh), outline=(170, 160, 150))
        d.text((cx + 2, cy + 1), str(k + 1), fill=(60, 50, 44), font=fd)
        if rng.random() < 0.1:
            d.ellipse((cx + 1, cy + 1, cx + cw - 2, cy + rh - 2), outline=RED_PEN, width=1)
        elif rng.random() < 0.25 and k < 18:
            d.line((cx + 3, cy + 3, cx + cw - 3, cy + rh - 3), fill=BIRO_BLUE, width=1)
    return _paper_grain(im, rng, 2.5)


def phone_list(width=200, height=280, seed=31):
    """A typed internal telephone list, hand-amended."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 238, 226))
    d = ImageDraw.Draw(im)
    fb = gothic(max(9, width // 14), demi=True)
    f = typewriter(max(7, width // 24))
    d.text((width * 0.08, height * 0.04), 'EXTENSIONS', fill=(40, 40, 40), font=fb)
    y = height * 0.15
    while y < height * 0.94:
        name = ''.join(rng.choice(list('ABCDEFGHIJKLMNOPRSTW'), rng.integers(4, 9)))
        d.text((width * 0.08, y), name, fill=(50, 50, 52), font=f)
        d.text((width * 0.72, y), str(rng.integers(200, 499)), fill=(50, 50, 52), font=f)
        if rng.random() < 0.15:
            d.line((width * 0.06, y + f.size * 0.6, width * 0.94, y + f.size * 0.6), fill=BIRO_BLUE, width=1)
        y += f.size * 1.35
    return _paper_grain(im, rng, 2.5)


# --- the wall ---------------------------------------------------------------

def corkboard(width=768, height=512, seed=41):
    """A cork noticeboard in use: memos, a month of the wall planner, the
    phone list, a yellow note, a postcard, a cartoon cut from a paper, all
    pinned at angles with coloured push pins, each casting a soft shadow;
    sun-faded rectangles where older papers were."""
    rng = np.random.default_rng(seed)
    base = np.array([168, 120, 74], dtype=np.float64)
    speck = rng.normal(0.0, 1.0, (height, width))
    blot = np.asarray(Image.fromarray(((rng.random((height // 8, width // 8)) * 255).astype(np.uint8)))
                      .resize((width, height), Image.BICUBIC), dtype=np.float64) / 255.0
    a = base[None, None, :] * (0.86 + 0.08 * speck[..., None] + 0.14 * (blot[..., None] - 0.5))
    # Dark granules.
    a[rng.random((height, width)) < 0.04] *= 0.6
    cork = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    # Faded patches where papers hung for months.
    for _ in range(4):
        x, y = rng.integers(0, width - 120), rng.integers(0, height - 120)
        patch = Image.new('L', (width, height), 0)
        ImageDraw.Draw(patch).rectangle((x, y, x + rng.integers(80, 160), y + rng.integers(90, 180)), fill=40)
        patch = patch.filter(ImageFilter.GaussianBlur(3))
        cork = Image.composite(Image.new('RGB', (width, height), (200, 160, 112)), cork, patch)
    papers = [typed_memo(150, 196, seed + 1), calendar_sheet(150, 196, seed=seed + 2),
              phone_list(118, 166, seed + 3), legal_pad(110, 140, seed + 4),
              typed_memo(140, 180, seed + 5, 'NOTICE'),
              _postcard(150, 100, seed + 6), _sticky(78, 78, seed + 7), _cartoon(120, 140, seed + 8)]
    slots = [(40, 30), (220, 20), (400, 40), (560, 26), (40, 270), (240, 300), (430, 280), (600, 300)]
    for paper, (x, y) in zip(papers, slots):
        x += int(rng.integers(-12, 12))
        y += int(rng.integers(-10, 10))
        angle = rng.uniform(-5, 5)
        rgba = paper.convert('RGBA').rotate(angle, expand=True, resample=Image.BICUBIC)
        shadow = Image.new('RGBA', rgba.size, (0, 0, 0, 0))
        shadow.putalpha(rgba.getchannel('A').point(lambda v: v * 0.45))
        shadow = shadow.filter(ImageFilter.GaussianBlur(4))
        cork.paste(shadow, (x + 5, y + 6), shadow)
        cork.paste(rgba, (x, y), rgba)
        d = ImageDraw.Draw(cork)
        for px, py in ((x + rgba.width // 2, y + 8),) + (((x + 10, y + 10),) if rng.random() < 0.4 else ()):
            colour = tuple(int(c) for c in rng.choice([(200, 40, 30), (30, 90, 170), (230, 190, 40),
                                                        (40, 140, 60), (240, 240, 236)]))
            d.ellipse((px - 3, py + 2, px + 9, py + 13), fill=(60, 40, 24))
            d.ellipse((px - 6, py - 6, px + 6, py + 6), fill=colour, outline=(40, 30, 20))
            d.ellipse((px - 3, py - 4, px, py - 1), fill=(255, 255, 255))
    # The frame's inner shadow.
    edge = np.zeros((height, width))
    yy, xx = np.mgrid[0:height, 0:width]
    edge = np.minimum(np.minimum(xx, width - 1 - xx), np.minimum(yy, height - 1 - yy))
    out = np.asarray(cork, dtype=np.float64) * (1.0 - 0.35 * np.exp(-edge / 6.0))[..., None]
    return Image.fromarray(np.clip(out, 0, 255).astype(np.uint8))


def _postcard(width, height, seed):
    """A seaside postcard: blue sky, sea, a beach, a white border."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (246, 244, 238))
    d = ImageDraw.Draw(im)
    b = 6
    h = height - 2 * b
    for k in range(h):
        t = k / h
        c = (int(70 + 120 * t), int(130 + 90 * t), int(200 + 30 * t)) if t < 0.5 else (
            (30, 90, 140) if t < 0.72 else (226, 202, 150))
        d.line((b, b + k, width - b, b + k), fill=c)
    d.ellipse((width * 0.7, b + 6, width * 0.7 + 16, b + 22), fill=(255, 236, 160))
    return _paper_grain(im, rng, 4.0)


def _sticky(width, height, seed):
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (250, 226, 90))
    d = ImageDraw.Draw(im)
    for k in range(3):
        scribble_line(d, 6, 22 + k * 18, width - 6, 10, rng, BIRO_BLACK, 2)
    return _paper_grain(im, rng, 3.0)


def _cartoon(width, height, seed):
    """A newspaper cartoon: three panels of grey newsprint scribble."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (226, 222, 208))
    d = ImageDraw.Draw(im)
    ph = (height - 16) / 3.0
    for k in range(3):
        y = 4 + k * (ph + 4)
        d.rectangle((4, y, width - 4, y + ph), outline=(40, 40, 40), width=2)
        for _ in range(6):
            x0, y0 = rng.uniform(10, width - 30), rng.uniform(y + 6, y + ph - 16)
            d.ellipse((x0, y0, x0 + rng.uniform(8, 22), y0 + rng.uniform(8, 18)), outline=(40, 40, 40))
    return _paper_grain(im, rng, 5.0)


def print_circles(width=384, height=512, seed=51):
    """A framed 1970s screen print: overlapping circles in orange, mustard
    and brown on cream, slightly off register, a pencilled edition number
    and signature in the margin."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 232, 214))
    over = Image.new('RGBA', (width, height), (0, 0, 0, 0))
    d = ImageDraw.Draw(over)
    m = int(width * 0.12)
    cx, cy = width / 2, height * 0.44
    for k, (c, r, dx, dy) in enumerate(((BROWN, 0.36, -0.06, 0.05), (ORANGE, 0.30, 0.06, -0.04),
                                        (MUSTARD, 0.22, 0.0, 0.10), (RUST, 0.12, -0.08, -0.12))):
        R = r * width
        x, y = cx + dx * width, cy + dy * width
        d.ellipse((x - R, y - R, x + R, y + R), fill=c + (215,))
    im.paste(over, (0, 0), over)
    d = ImageDraw.Draw(im)
    d.rectangle((m, m, width - m, height - int(m * 1.6)), outline=(200, 190, 170), width=1)
    f = gothic(max(9, width // 30))
    d.text((m, height - m * 1.3), '12/50', fill=(120, 116, 110), font=f)
    scribble_word(d, width - m - width * 0.22, height - m * 1.0, width * 0.2, f.size, rng, (120, 116, 110), 1)
    return _paper_grain(im, rng, 3.0)


def print_arcs(width=512, height=384, seed=61):
    """A landscape print of the decade's rainbow: concentric arcs of brown,
    rust, orange, mustard and cream rising from the bottom edge."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (232, 222, 200))
    d = ImageDraw.Draw(im)
    cx, cy = width * 0.5, height * 0.86
    for k, c in enumerate((BROWN, RUST, ORANGE, MUSTARD, CREAM, (232, 222, 200))):
        R = width * (0.44 - k * 0.07)
        d.ellipse((cx - R, cy - R, cx + R, cy + R), fill=c)
    d.rectangle((0, cy, width, height), fill=(232, 222, 200))
    d.line((width * 0.08, cy, width * 0.92, cy), fill=BROWN, width=3)
    return _paper_grain(im, rng, 3.0)


# --- the model's own pictures --------------------------------------------------

def whiteboard_notes(width=1024, height=683, seed=71):
    """The meeting's leftovers on the whiteboard: ghosts of older wipes, a
    heading underlined twice, a bulleted list, a hand-drawn bar chart with
    an arrow up, a boxed ACTION and a ringed date; blue, red, black and
    green markers, a gap wiped by a sleeve."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 245, 243))
    a = np.asarray(im, dtype=np.float64)
    # Ghosts: smeared grey of old writing, wiped in arcs.
    ghost = Image.new('L', (width, height), 0)
    g = ImageDraw.Draw(ghost)
    for _ in range(26):
        x, y = rng.uniform(0, width), rng.uniform(0, height)
        scribble_line(g, x, y, x + rng.uniform(80, 300), 22, rng, 60, 5)
    ghost = np.asarray(ghost.filter(ImageFilter.GaussianBlur(6)), dtype=np.float64) / 255.0
    a = a * (1.0 - 0.22 * ghost[..., None])
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    d = ImageDraw.Draw(im)
    blue, red, black, green = (36, 60, 150), (196, 40, 36), (36, 34, 36), (40, 120, 64)
    fh = gothic(64, demi=True)
    d.text((70, 40), 'Q4 PLAN', fill=blue, font=fh)
    underline(d, 66, 380, 118, rng, blue, 5)
    underline(d, 76, 360, 128, rng, blue, 4)
    y = 180
    for k in range(6):
        d.ellipse((76, y - 12, 88, y), fill=black)
        scribble_line(d, 104, y, 104 + rng.uniform(220, 400), 26, rng, black, 4)
        y += 58
    # The bar chart.
    bx, by = 600, 560
    d.line((bx, by, bx + 340, by), fill=red, width=5)
    d.line((bx, by, bx, by - 330), fill=red, width=5)
    for k, h in enumerate((90, 140, 120, 210, 270)):
        x = bx + 24 + k * 62
        d.rectangle((x, by - h, x + 38, by), outline=red, width=4)
        for s in range(int(h / 14)):
            d.line((x + 2, by - 4 - s * 14, x + 36, by - 14 - s * 14), fill=red, width=2)
    d.line((bx + 40, by - 150, bx + 330, by - 320), fill=green, width=6)
    d.polygon([(bx + 330, by - 320), (bx + 300, by - 316), (bx + 318, by - 292)], fill=green)
    # ACTION, boxed; a date ringed.
    fa = gothic(44, demi=True)
    d.text((620, 70), 'ACTION', fill=red, font=fa)
    d.rectangle((604, 60, 800, 124), outline=red, width=4)
    scribble_line(d, 620, 170, 960, 24, rng, black, 4)
    d.ellipse((840, 140, 980, 200), outline=blue, width=4)
    # A sleeve's wipe through the list.
    wipe = Image.new('L', (width, height), 0)
    ImageDraw.Draw(wipe).ellipse((240, 300, 520, 380), fill=200)
    wipe = wipe.filter(ImageFilter.GaussianBlur(14))
    im = Image.composite(Image.new('RGB', (width, height), (236, 237, 235)), im, wipe)
    return im


def clock_face(size=512, seed=81):
    """The wall clock's dial: white, Gothic numerals, minute ticks, a small
    maker's line with no name, faintly yellowed at the rim."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (size, size), (246, 245, 240))
    d = ImageDraw.Draw(im)
    c = size / 2.0
    f = gothic(int(size * 0.1), demi=True)
    for k in range(60):
        a = math.radians(k * 6.0)
        r0, r1 = (size * 0.44, size * 0.48)
        if k % 5:
            d.line((c + r0 * math.sin(a), c - r0 * math.cos(a), c + r1 * math.sin(a), c - r1 * math.cos(a)),
                   fill=(40, 40, 40), width=2)
    for h in range(1, 13):
        a = math.radians(h * 30.0)
        r = size * 0.34
        text = str(h)
        box = d.textbbox((0, 0), text, font=f)
        w, hh = box[2] - box[0], box[3] - box[1]
        d.text((c + r * math.sin(a) - w / 2 - box[0], c - r * math.cos(a) - hh / 2 - box[1]), text,
               fill=(30, 30, 30), font=f)
    fs = gothic(int(size * 0.035))
    t = 'QUARTZ'
    box = d.textbbox((0, 0), t, font=fs)
    d.text((c - (box[2] - box[0]) / 2, c + size * 0.15), t, fill=(90, 90, 90), font=fs)
    yy, xx = np.mgrid[0:size, 0:size]
    r = np.hypot(xx - c, yy - c) / c
    a = np.asarray(im, dtype=np.float64)
    a *= (1.0 - 0.10 * np.clip((r - 0.7) / 0.3, 0, 1) ** 2)[..., None] * np.array([1.0, 0.99, 0.95])
    return _paper_grain(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)), rng, 2.0)


# --- the ceiling ------------------------------------------------------------

def ceiling_diffuser(size=256):
    """A 2' x 2' square air diffuser: four stepped louvres round a centre
    plate in white enamel, the dark of the duct between them."""
    a = np.full((size, size, 3), 0.0)
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float64)
    c = (size - 1) / 2.0
    ring = np.maximum(np.abs(xx - c), np.abs(yy - c)) / c        # 0 middle .. 1 edge
    white = np.array([232, 232, 226], dtype=np.float64)
    shade = np.ones((size, size))
    edges = (0.24, 0.42, 0.60, 0.78, 0.94)
    for k, e in enumerate(edges):
        # Each louvre's slot: dark, shading into the duct.
        slot = np.clip(1.0 - np.abs(ring - (e + 0.035)) / 0.03, 0, 1)
        shade -= 0.82 * slot
        # Its lip catches light.
        shade += 0.10 * np.clip(1.0 - np.abs(ring - e) / 0.01, 0, 1)
    shade = np.clip(shade, 0.08, 1.05)
    # A smudge of grime blown out of each slot, worse on one side.
    smudge = np.exp(-((ring - 0.85) / 0.12) ** 2) * (0.85 + 0.15 * (xx / size))
    shade *= 1.0 - 0.10 * smudge
    a = white * shade[..., None]
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def return_grille(width=256, height=256):
    """An egg-crate return-air grille: a fine square lattice, dark behind."""
    yy, xx = np.mgrid[0:height, 0:width]
    p = 10
    bars = ((xx % p) < 2) | ((yy % p) < 2)
    a = np.where(bars[..., None], np.array([222, 222, 216]), np.array([26, 26, 28])).astype(np.float64)
    edge = np.minimum(np.minimum(xx, width - 1 - xx), np.minimum(yy, height - 1 - yy))
    a[edge < 8] = (230, 230, 224)
    return Image.fromarray(a.astype(np.uint8))


def wall_socket(size=128):
    """A twin switched socket on a cream plate: the switches down (on)."""
    im = Image.new('RGB', (size * 2, size), (232, 224, 204))
    d = ImageDraw.Draw(im)
    d.rectangle((2, 2, size * 2 - 3, size - 3), outline=(200, 190, 170), width=3)
    for k in range(2):
        x = size * k + size * 0.18
        for dx, dy, w, h in ((0.22, 0.2, 0.08, 0.2), (0.42, 0.2, 0.08, 0.2), (0.32, 0.52, 0.08, 0.18)):
            d.rectangle((x + dx * size, dy * size, x + (dx + w) * size, (dy + h) * size), fill=(40, 36, 32))
        d.rectangle((x + 0.6 * size, 0.3 * size, x + 0.74 * size, 0.6 * size), fill=(214, 204, 182),
                    outline=(160, 150, 130))
        d.rectangle((x + 0.6 * size, 0.46 * size, x + 0.74 * size, 0.6 * size), fill=(200, 60, 40))
    return im


# --- the building's signs, notices and pictures (tools/make_office_1970s.py) ---
#
# Period lettering throughout: URW Gothic for signs and print, the typewriter
# face only for typed sheets. The wording is of the late 1970s (dates in
# 1978-79, prices in new pence); no real firm, place, product or person.

def _centred(d, box, text, font, fill):
    x0, y0, x1, y1 = box
    bb = d.textbbox((0, 0), text, font=font)
    w, h = bb[2] - bb[0], bb[3] - bb[1]
    d.text(((x0 + x1 - w) / 2 - bb[0], (y0 + y1 - h) / 2 - bb[1]), text, fill=fill, font=font)


def _fit(d, text, width, height, demi=True, start=None):
    """The biggest Gothic that sets *text* within width x height."""
    size = int(start or height)
    while size > 6:
        f = gothic(size, demi)
        bb = d.textbbox((0, 0), text, font=f)
        if bb[2] - bb[0] <= width and bb[3] - bb[1] <= height:
            return f
        size -= 2
    return gothic(6, demi)


#: Room numbers on the door plates, a cell each in room_plates.png (eight
#: across, eight down); tools/make_office_1970s.py picks a cell by index.
ROOM_PLATES = ['%d' % n for n in range(401, 465)]
PLATE_GRID = (8, 8)


def room_plates(cell=(192, 96)):
    """Door plates: engraved laminate, cream figures cut through a dark
    brown face, a bevelled edge and two screw heads; one plate a cell."""
    cols, rows = PLATE_GRID
    cw, ch = cell
    im = Image.new('RGB', (cw * cols, ch * rows), (60, 38, 24))
    d = ImageDraw.Draw(im)
    f = gothic(int(ch * 0.58), demi=True)
    for k, number in enumerate(ROOM_PLATES[:cols * rows]):
        x0, y0 = (k % cols) * cw, (k // cols) * ch
        d.rectangle((x0, y0, x0 + cw - 1, y0 + ch - 1), fill=(84, 54, 32))
        d.rectangle((x0 + 4, y0 + 4, x0 + cw - 5, y0 + ch - 5), fill=(62, 39, 23), outline=(110, 76, 48), width=2)
        _centred(d, (x0 + 18, y0, x0 + cw - 18, y0 + ch), number, f, (236, 228, 208))
        for sx in (x0 + 12, x0 + cw - 12):
            d.ellipse((sx - 4, y0 + ch / 2 - 4, sx + 4, y0 + ch / 2 + 4), fill=(176, 150, 104))
            d.line((sx - 3, y0 + ch / 2, sx + 3, y0 + ch / 2), fill=(96, 72, 40), width=1)
    return im


#: The signs on the walls, a cell each in signs_70s.png (four across, eight
#: down, each 2:1): (words, ground colour, letter colour); | breaks a line.
SIGNS = [
    ('STAIRS', (24, 96, 60), (240, 240, 232)),
    ('GENTLEMEN', (64, 42, 28), (236, 228, 210)),
    ('LADIES', (64, 42, 28), (236, 228, 210)),
    ('CLEANER', (64, 42, 28), (236, 228, 210)),
    ('FIRE DOOR|KEEP SHUT', (22, 70, 150), (244, 244, 240)),
    ('NO SMOKING', (200, 36, 28), (248, 246, 240)),
    ('FIRE ALARM|BREAK GLASS', (196, 34, 28), (248, 246, 240)),
    ('MAIL ROOM', (64, 42, 28), (236, 228, 210)),
    ('REPROGRAPHICS', (64, 42, 28), (236, 228, 210)),
    ('RECORDS', (64, 42, 28), (236, 228, 210)),
    ('TYPING POOL', (64, 42, 28), (236, 228, 210)),
    ('DATA PREPARATION', (64, 42, 28), (236, 228, 210)),
    ('CONFERENCE A', (64, 42, 28), (236, 228, 210)),
    ('CONFERENCE B', (64, 42, 28), (236, 228, 210)),
    ('LIBRARY', (64, 42, 28), (236, 228, 210)),
    ('RECEPTION', (64, 42, 28), (236, 228, 210)),
    ('PRIVATE', (64, 42, 28), (236, 228, 210)),
    ('ACCOUNTS', (64, 42, 28), (236, 228, 210)),
    ('PERSONNEL', (64, 42, 28), (236, 228, 210)),
    ('PLANT ROOM|NO ADMITTANCE', (232, 190, 40), (30, 28, 26)),
    ('AUTHORISED|PERSONNEL ONLY', (232, 190, 40), (30, 28, 26)),
    ('PLEASE KEEP|THIS DOOR CLOSED', (236, 232, 220), (40, 38, 36)),
    ('STAFF ROOM', (64, 42, 28), (236, 228, 210)),
    ('DIRECTOR', (64, 42, 28), (236, 228, 210)),
    ('< RECORDS    TYPING >', (236, 228, 206), (70, 44, 28)),
    ('< CONFERENCE    LIFTS >', (236, 228, 206), (70, 44, 28)),
    ('< DATA PREP    OFFICES >', (236, 228, 206), (70, 44, 28)),
    ('FIRE EXIT|KEEP CLEAR', (24, 96, 60), (240, 240, 232)),
    ('SWITCH OFF|LIGHTS', (236, 232, 220), (180, 60, 30)),
    ('FIRE POINT', (196, 34, 28), (248, 246, 240)),
    ('ESTIMATING', (64, 42, 28), (236, 228, 210)),
    ('WAGES', (64, 42, 28), (236, 228, 210)),
]
SIGN_GRID = (4, 8)


def signs_70s(cell=(256, 128)):
    """The building's signs: Gothic capitals on enamelled or engraved
    plates, a thin border inset, the odd chip at a corner."""
    cols, rows = SIGN_GRID
    cw, ch = cell
    rng = np.random.default_rng(97)
    im = Image.new('RGB', (cw * cols, ch * rows), (200, 200, 200))
    d = ImageDraw.Draw(im)
    for k, (words, ground, ink) in enumerate(SIGNS[:cols * rows]):
        x0, y0 = (k % cols) * cw, (k // cols) * ch
        d.rectangle((x0, y0, x0 + cw - 1, y0 + ch - 1), fill=ground)
        d.rectangle((x0 + 7, y0 + 7, x0 + cw - 8, y0 + ch - 8), outline=ink, width=2)
        lines = words.split('|')
        lh = (ch - 30) / len(lines)
        for j, line in enumerate(lines):
            f = _fit(d, line, cw - 36, lh * 0.70, start=lh * 0.8)
            _centred(d, (x0 + 12, y0 + 15 + j * lh, x0 + cw - 12, y0 + 15 + (j + 1) * lh), line, f, ink)
        if rng.random() < 0.4:
            cx, cy = x0 + int(rng.choice([4, cw - 6])), y0 + int(rng.choice([4, ch - 6]))
            d.ellipse((cx - 3, cy - 3, cx + 3, cy + 3), fill=(40, 36, 34))
    return _paper_grain(im, rng, 2.0)


def exit_sign(width=256, height=128):
    """The illuminated box sign's face: white EXIT on green, and an arrow."""
    im = Image.new('RGB', (width, height), (22, 132, 70))
    d = ImageDraw.Draw(im)
    _centred(d, (0, 0, width * 0.76, height), 'EXIT', gothic(int(height * 0.56), demi=True), (246, 252, 244))
    ax, ay = width * 0.86, height / 2
    d.polygon([(ax + 18, ay), (ax - 6, ay - 22), (ax - 6, ay - 9), (ax - 22, ay - 9), (ax - 22, ay + 9),
               (ax - 6, ay + 9), (ax - 6, ay + 22)], fill=(246, 252, 244))
    return im


def floor_directory(width=512, height=768, seed=101):
    """The floor's directory: a black felt letter board, the departments
    and their rooms in white push-in Gothic letters, slightly uneven,
    under a brown heading bar."""
    rng = np.random.default_rng(seed)
    a = np.full((height, width, 3), 26.0) + rng.normal(0, 3.0, (height, width, 1))
    for y in range(0, height, 12):
        a[y:y + 2] *= 0.6
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, 96), fill=(64, 40, 24))
    _centred(d, (0, 4, width, 54), 'FOURTH FLOOR', gothic(40, demi=True), (232, 210, 160))
    _centred(d, (0, 54, width, 90), 'DIRECTORY', gothic(26), (220, 200, 156))
    rows = [('RECEPTION', 'LIFTS'), ('GENERAL OFFICE', 'EAST/WEST'), ('ACCOUNTS', '410-414'),
            ('PERSONNEL', '415-418'), ('DATA PREPARATION', '420'), ('TYPING POOL', '424'),
            ('RECORDS', '430'), ('CONFERENCE A', '402'), ('CONFERENCE B', '436'),
            ('CONFERENCE C', '446'), ('LIBRARY', '440'), ('DIRECTORS', '450-452'), ('WAGES', '405'),
            ('ESTIMATING', '407'), ('REPROGRAPHICS', '421'), ('MAIL ROOM', '422'), ('STAFF ROOM', '426')]
    f = gothic(22)
    y = 116
    for name, room in rows:
        jitter = rng.uniform(-1.4, 1.4)
        d.text((28, y + jitter), name, fill=(236, 236, 232), font=f)
        bb = d.textbbox((0, 0), room, font=f)
        d.text((width - 28 - (bb[2] - bb[0]), y - jitter), room, fill=(236, 236, 232), font=f)
        y += 36
    return im


def floor_plan(width=512, height=384, seed=102):
    """The fire plan by the lifts: the floor in brown line, the ways out
    as green lines to the boxed stairs, a red YOU ARE HERE, and the
    instructions in a printed panel."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 236, 222))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, 44), fill=(196, 34, 28))
    _centred(d, (0, 0, width, 44), 'IN CASE OF FIRE', gothic(28, demi=True), (250, 248, 240))
    ox, oy, w, h = 24, 64, width * 0.66, height - 90
    d.rectangle((ox, oy, ox + w, oy + h), outline=(90, 60, 40), width=3)
    for k in range(1, 4):
        d.line((ox, oy + h * k / 4, ox + w, oy + h * k / 4), fill=(140, 110, 80), width=2)
        d.line((ox + w * k / 4, oy, ox + w * k / 4, oy + h), fill=(140, 110, 80), width=1)
    for _ in range(18):
        x, y = rng.uniform(ox + 6, ox + w - 30), rng.uniform(oy + 6, oy + h - 20)
        d.rectangle((x, y, x + rng.uniform(14, 40), y + rng.uniform(10, 24)), outline=(160, 130, 100))
    for sx, sy in ((ox + 6, oy + 6), (ox + w - 36, oy + h - 30)):
        d.rectangle((sx, sy, sx + 30, sy + 24), fill=(40, 120, 70))
    for x0, y0, x1, y1 in ((ox + w / 2, oy + h / 2, ox + 24, oy + 20), (ox + w / 2, oy + h / 2, ox + w - 30, oy + h - 20)):
        d.line((x0, y0, x1, y1), fill=(40, 140, 70), width=4)
    d.ellipse((ox + w / 2 - 7, oy + h / 2 - 7, ox + w / 2 + 7, oy + h / 2 + 7), fill=(210, 30, 24))
    d.text((ox + w / 2 + 10, oy + h / 2 - 8), 'YOU ARE HERE', fill=(200, 30, 24), font=gothic(12, demi=True))
    f = gothic(13)
    y = 70
    for line in ('1. RAISE THE ALARM', '   AT THE NEAREST', '   CALL POINT', '2. LEAVE BY THE', '   NEAREST STAIRS',
                 '3. DO NOT USE', '   THE LIFTS', '4. ASSEMBLE IN THE', '   CAR PARK', '5. DO NOT RETURN',
                 '   FOR BELONGINGS'):
        d.text((width * 0.72, y), line, fill=(40, 36, 34), font=f)
        y += 22
    return _paper_grain(im, rng, 2.5)


def _typed_sheet(width, height, seed, title, rows, cols_x, header=None):
    """A typed table on a sheet: a Gothic heading, typed rows, ruled; '~'
    in a cell is a name written in biro."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (242, 238, 226))
    d = ImageDraw.Draw(im)
    _centred(d, (0, height * 0.02, width, height * 0.1), title, _fit(d, title, width * 0.86, height * 0.07),
             (36, 34, 36))
    f = typewriter(max(8, width // 30))
    y = height * 0.13
    if header:
        for x, text in zip(cols_x, header):
            d.text((width * x, y), text, fill=(40, 40, 44), font=f)
        y += f.size * 1.4
        d.line((width * 0.05, y - 3, width * 0.95, y - 3), fill=(60, 60, 60), width=1)
    for row in rows:
        if y > height * 0.92:
            break
        for x, text in zip(cols_x, row):
            if text == '~':
                scribble_word(d, width * x, y + f.size * 0.9, width * 0.18, f.size * 0.9, rng, BIRO_BLUE, 1)
            elif text:
                d.text((width * x, y), text, fill=(52, 50, 56), font=f)
        d.line((width * 0.05, y + f.size * 1.25, width * 0.95, y + f.size * 1.25), fill=(170, 166, 156), width=1)
        y += f.size * 1.45
    return im, d, rng


def rota(width=256, height=340, seed=111):
    """The tea and washing-up rota, typed, names written in, some crossed."""
    days = ('MON', 'TUE', 'WED', 'THU', 'FRI')
    weeks = ['5 MAR', '', '', '', '', '12 MAR', '', '', '', '', '19 MAR', '', '', '', '']
    rows = [(w, days[k % 5], '~', '~') for k, w in enumerate(weeks)]
    im, d, rng = _typed_sheet(width, height, seed, 'TEA ROTA 1979', rows, (0.06, 0.28, 0.45, 0.72),
                              ('WEEK', 'DAY', 'TEA', 'WASH UP'))
    for _ in range(3):
        y = rng.uniform(height * 0.2, height * 0.9)
        d.line((width * 0.44, y, width * 0.66, y + 2), fill=RED_PEN, width=2)
    return _paper_grain(im, rng, 3.0)


def holiday_sheet(width=256, height=340, seed=112):
    """The summer holiday list: typed weeks, names written in biro."""
    weeks = ['%d %s' % (d, m) for m, ds in (('JUN', (4, 11, 18, 25)), ('JUL', (2, 9, 16, 23, 30)),
                                            ('AUG', (6, 13, 20, 27)), ('SEP', (3, 10))) for d in ds]
    pick = np.random.default_rng(seed + 1)
    rows = [(w, '~' if pick.random() < 0.7 else '', '~' if pick.random() < 0.4 else '') for w in weeks]
    im, d, rng = _typed_sheet(width, height, seed, 'HOLIDAYS 1979', rows, (0.06, 0.32, 0.64),
                              ('W/C', 'NAME', 'NAME'))
    d.text((width * 0.06, height * 0.95), 'MAX. 2 PER SECTION AT ONE TIME', fill=(60, 58, 60),
           font=typewriter(max(7, width // 36)))
    return _paper_grain(im, rng, 3.0)


def price_list(width=256, height=340, seed=113):
    """The staff room's typed price list, in new pence."""
    rows = [('TEA', '6p'), ('COFFEE', '8p'), ('SOUP & ROLL', '18p'), ('SANDWICH (CHEESE)', '22p'),
            ('SANDWICH (HAM)', '26p'), ('PIE & CHIPS', '45p'), ('FISH & CHIPS', '52p'), ('SPONGE & CUSTARD', '14p'),
            ('BISCUITS (2)', '3p'), ('ORANGE SQUASH', '5p'), ('', ''), ('LUNCHEON VOUCHERS', 'TAKEN')]
    im, d, rng = _typed_sheet(width, height, seed, 'STAFF CANTEEN', rows, (0.08, 0.74))
    return _paper_grain(im, rng, 3.0)


def requisition_form(width=256, height=340, seed=114, tint=(246, 226, 226)):
    """A printed stationery requisition (the pink carbon copy): boxes in
    brown print, filled in by typewriter, signed."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), tint)
    d = ImageDraw.Draw(im)
    ink = (120, 70, 50)
    _centred(d, (0, 6, width, 30), 'STATIONERY REQUISITION', _fit(d, 'STATIONERY REQUISITION', width * 0.9, 20), ink)
    d.text((width * 0.66, 34), 'No. %05d' % rng.integers(10000, 99999), fill=(170, 40, 30), font=gothic(12))
    y = 56
    f = typewriter(max(8, width // 26))
    items = [('BALL PENS (BLUE)', '2 BOX', '0.84'), ('TYPEWRITER RIBBON', '6', '2.10'), ('CARBON PAPER', '1 BOX', '1.35'),
             ('PAPER CLIPS', '4 BOX', '0.48'), ('BANK PAPER', '2 REAM', '3.20'), ('ELASTIC BANDS', '1', '0.22'),
             ('CORRECTION FLUID', '3', '0.66'), ('', '', '')]
    d.rectangle((10, y, width - 10, height - 60), outline=ink, width=1)
    for x in (0.62, 0.8):
        d.line((width * x, y, width * x, height - 60), fill=ink, width=1)
    for k, (a, b, c) in enumerate(items):
        yy = y + 8 + k * 26
        d.line((10, yy + 18, width - 10, yy + 18), fill=(200, 160, 150), width=1)
        d.text((16, yy), a, fill=(50, 48, 54), font=f)
        d.text((width * 0.64, yy), b, fill=(50, 48, 54), font=f)
        d.text((width * 0.82, yy), c, fill=(50, 48, 54), font=f)
    d.text((16, height - 52), 'AUTHORISED:', fill=ink, font=gothic(11))
    scribble_word(d, 110, height - 36, 90, 14, rng, BIRO_BLUE, 2)
    return _paper_grain(im, rng, 3.0)


def wall_planner(width=768, height=384, seed=115):
    """A year planner for 1979: twelve rows of days, weekends shaded,
    coloured sticky dots and felt-pen bars for holidays and audits."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (246, 244, 234))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, 34), fill=ORANGE)
    _centred(d, (0, 0, width, 34), '1979', gothic(26, demi=True), (252, 248, 236))
    months = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC']
    first = [0, 3, 3, 6, 1, 4, 6, 2, 5, 0, 3, 5]          # 1 January 1979 was a Monday
    lengths = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    x0, y0 = 46, 40
    cw, rh = (width - x0 - 6) / 37.0, (height - y0 - 6) / 12.0
    f = gothic(11, demi=True)
    for m in range(12):
        y = y0 + m * rh
        d.text((6, y + rh * 0.25), months[m], fill=BROWN, font=f)
        for k in range(lengths[m]):
            c = first[m] + k
            x = x0 + c * cw
            weekend = c % 7 in (5, 6)
            d.rectangle((x, y, x + cw, y + rh), fill=(214, 206, 190) if weekend else (246, 244, 234),
                        outline=(190, 180, 166))
    colours = [(220, 40, 40), (40, 90, 200), (40, 160, 70), (240, 190, 30)]
    for _ in range(26):
        m, c = int(rng.integers(0, 12)), int(rng.integers(0, 33))
        x, y = x0 + c * cw + cw / 2, y0 + m * rh + rh / 2
        col = colours[int(rng.integers(0, 4))]
        if rng.random() < 0.5:
            d.ellipse((x - 5, y - 5, x + 5, y + 5), fill=col)
        else:
            d.rectangle((x - cw / 2, y - 3, x + cw * int(rng.integers(2, 8)), y + 3), fill=col)
    return _paper_grain(im, rng, 2.0)


def poster_travel(width=384, height=576, seed=116, title='THE LAKES', sub='BY RAIL', palette=None):
    """A travel poster in the decade's flat style: hills in bands, a sun,
    the title in Gothic. An invented place; no carrier named."""
    rng = np.random.default_rng(seed)
    pal = palette or [(250, 214, 120), (232, 150, 60), (190, 90, 50), (110, 70, 50), (70, 110, 120), (40, 70, 90)]
    im = Image.new('RGB', (width, height), pal[0])
    d = ImageDraw.Draw(im)
    d.ellipse((width * 0.55, height * 0.08, width * 0.85, height * 0.08 + width * 0.3), fill=(252, 240, 200))
    for k, c in enumerate(pal[1:]):
        base = height * (0.32 + k * 0.1)
        pts = [(0, height)] + [(x, base + 30 * math.sin(x / width * math.pi * (2 + k) + k) + rng.uniform(-4, 4))
                               for x in np.linspace(0, width, 24)] + [(width, height)]
        d.polygon(pts, fill=c)
    d.rectangle((0, height * 0.8, width, height), fill=(246, 238, 216))
    _centred(d, (0, height * 0.8, width, height * 0.92), title, _fit(d, title, width * 0.88, height * 0.09),
             (60, 40, 30))
    _centred(d, (0, height * 0.92, width, height * 0.99), sub, gothic(int(height * 0.035)), (120, 70, 40))
    return _paper_grain(im, rng, 3.0)


def poster_coast(width=384, height=576):
    return poster_travel(width, height, 131, 'THE NORTH COAST', 'HOLIDAYS 1979',
                         [(160, 210, 230), (250, 236, 200), (236, 200, 140), (60, 130, 170), (30, 90, 140),
                          (220, 190, 130)])


def poster_typography(width=384, height=576, seed=117, words=('QUIET', 'PLEASE'), colours=(ORANGE, BROWN)):
    """A Gothic word poster: big stacked letters in two colours on cream."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 230, 206))
    d = ImageDraw.Draw(im)
    n = len(words)
    for k, word in enumerate(words):
        box = (width * 0.06, height * (0.08 + 0.8 * k / n), width * 0.94, height * (0.08 + 0.8 * (k + 1) / n))
        f = _fit(d, word, box[2] - box[0], (box[3] - box[1]) * 0.8)
        _centred(d, box, word, f, colours[k % len(colours)])
    d.line((width * 0.06, height * 0.93, width * 0.94, height * 0.93), fill=colours[-1], width=3)
    return _paper_grain(im, rng, 3.0)


def poster_tidy(width=384, height=576):
    return poster_typography(width, height, 132, ('A TIDY', 'DESK IS', 'A TIDY', 'MIND'), (BROWN, ORANGE, RUST))


def poster_safety(width=384, height=576, seed=118):
    """A safety poster: BEND YOUR KNEES / NOT YOUR BACK, a stick figure
    lifting a box, black and red on yellow."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 206, 60))
    d = ImageDraw.Draw(im)
    _centred(d, (0, height * 0.03, width, height * 0.17), 'BEND YOUR KNEES',
             _fit(d, 'BEND YOUR KNEES', width * 0.9, height * 0.1), (30, 26, 24))
    cx, cy = width * 0.36, height * 0.5
    k = (20, 18, 16)
    d.ellipse((cx - 22, cy - 120, cx + 22, cy - 76), fill=k)
    d.line((cx, cy - 76, cx + 10, cy), fill=k, width=14)
    d.line((cx + 10, cy, cx + 60, cy + 30), fill=k, width=14)
    d.line((cx + 60, cy + 30, cx + 40, cy + 90), fill=k, width=14)
    d.line((cx + 4, cy - 50, cx + 70, cy - 10), fill=k, width=12)
    d.rectangle((cx + 66, cy - 36, cx + 150, cy + 40), fill=(150, 100, 50), outline=k, width=4)
    _centred(d, (0, height * 0.76, width, height * 0.88), 'NOT YOUR BACK',
             _fit(d, 'NOT YOUR BACK', width * 0.9, height * 0.09), (196, 30, 24))
    _centred(d, (0, height * 0.9, width, height * 0.97), 'SAFETY FIRST', gothic(int(height * 0.035), True), (30, 26, 24))
    return _paper_grain(im, rng, 3.0)


def poster_energy(width=384, height=576, seed=119):
    """The energy-saving notice of the oil-crisis years: SAVE ENERGY /
    SWITCH OFF, a light bulb."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (32, 30, 34))
    d = ImageDraw.Draw(im)
    _centred(d, (0, height * 0.05, width, height * 0.2), 'SAVE ENERGY',
             _fit(d, 'SAVE ENERGY', width * 0.9, height * 0.11), (250, 200, 50))
    cx, cy = width / 2, height * 0.47
    d.ellipse((cx - 80, cy - 100, cx + 80, cy + 60), fill=(250, 220, 90))
    d.rectangle((cx - 40, cy + 50, cx + 40, cy + 110), fill=(180, 180, 176))
    for k in range(4):
        d.line((cx - 40, cy + 62 + k * 12, cx + 40, cy + 62 + k * 12), fill=(110, 110, 106), width=3)
    _centred(d, (0, height * 0.72, width, height * 0.86), 'SWITCH OFF',
             _fit(d, 'SWITCH OFF', width * 0.9, height * 0.11), (250, 250, 244))
    _centred(d, (0, height * 0.86, width, height * 0.95), 'WHEN NOT IN USE', gothic(int(height * 0.04)), (250, 200, 50))
    return _paper_grain(im, rng, 2.5)


def painting_field(width=512, height=384, seed=120):
    """An oil sketch of a wheat field under a pale sky: broad dabs of ochre,
    straw and umber, a line of trees; an office's bought-in picture."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (214, 206, 180))
    d = ImageDraw.Draw(im)
    for _ in range(1400):
        y = rng.uniform(0, height)
        x = rng.uniform(0, width)
        if y < height * 0.42:
            c = (200 + rng.integers(-12, 20), 200 + rng.integers(-10, 20), 180 + rng.integers(-10, 30))
        elif y < height * 0.5:
            c = (90 + rng.integers(-20, 20), 96 + rng.integers(-20, 20), 50 + rng.integers(-10, 10))
        else:
            c = (196 + rng.integers(-40, 30), 150 + rng.integers(-40, 30), 70 + rng.integers(-30, 30))
        w, h = rng.uniform(6, 26), rng.uniform(3, 9)
        d.ellipse((x - w, y - h, x + w, y + h), fill=tuple(int(v) for v in c))
    im = im.filter(ImageFilter.GaussianBlur(1.2))
    return _paper_grain(im, rng, 4.0)


def painting_stripes(width=384, height=512, seed=121):
    """A hard-edge abstract: tall bands of brown, rust, orange, mustard and
    cream with a thin avocado line, and a cream ring across them."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), CREAM)
    d = ImageDraw.Draw(im)
    x = 0.0
    for c, w in zip([BROWN, RUST, ORANGE, MUSTARD, CREAM, AVOCADO, BROWN], [0.2, 0.12, 0.18, 0.14, 0.1, 0.04, 0.22]):
        d.rectangle((x, 0, x + w * width, height), fill=c)
        x += w * width
    d.ellipse((width * 0.2, height * 0.5, width * 0.8, height * 0.5 + width * 0.6), outline=CREAM, width=10)
    return _paper_grain(im, rng, 3.0)


def poster_conference(width=384, height=576, seed=122):
    """A notice of the staff conference in bold printed bands of red and
    blue, Gothic dates."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 236, 226))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, height * 0.36), fill=(200, 40, 34))
    d.rectangle((0, height * 0.36, width, height * 0.5), fill=(30, 70, 150))
    for text, y0, y1 in (('ANNUAL', 0.04, 0.2), ('STAFF', 0.19, 0.34), ('CONFERENCE', 0.37, 0.49)):
        _centred(d, (0, height * y0, width, height * y1), text, _fit(d, text, width * 0.86, height * (y1 - y0) * 0.8),
                 (250, 246, 236))
    f = gothic(int(height * 0.04))
    y = height * 0.56
    for line in ('THURSDAY 14 JUNE 1979', 'MAIN CANTEEN  2.30 P.M.', '', 'ALL SECTIONS', 'PLEASE ATTEND'):
        _centred(d, (0, y, width, y + height * 0.06), line, f, (40, 40, 44))
        y += height * 0.07
    return _paper_grain(im, rng, 3.0)


def cartoon_strip(width=256, height=320, seed=123):
    """A cartoon cut from the paper and taped up, yellowing."""
    im = _cartoon(width, height, seed).convert('RGB')
    a = np.asarray(im, dtype=np.float64) * np.array([1.0, 0.97, 0.86])
    d = ImageDraw.Draw(im)
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def calendar_1979(width=256, height=330, seed=124):
    """The wall calendar turned to March 1979 (the 1st a Thursday)."""
    return calendar_sheet(width, height, month='MARCH', year='1979', first=3, days=31, seed=seed)


def _pin_up(base, papers, slots, rng):
    for paper, (x, y) in zip(papers, slots):
        rgba = paper.convert('RGBA').rotate(rng.uniform(-4, 4), expand=True, resample=Image.BICUBIC)
        shadow = Image.new('RGBA', rgba.size, (0, 0, 0, 0))
        shadow.putalpha(rgba.getchannel('A').point(lambda v: v * 0.45))
        shadow = shadow.filter(ImageFilter.GaussianBlur(4))
        base.paste(shadow, (x + 5, y + 6), shadow)
        base.paste(rgba, (x, y), rgba)
        d = ImageDraw.Draw(base)
        px, py = x + rgba.width // 2, y + 8
        colour = tuple(int(c) for c in rng.choice([(200, 40, 30), (30, 90, 170), (230, 190, 40), (240, 240, 236)]))
        d.ellipse((px - 6, py - 6, px + 6, py + 6), fill=colour, outline=(40, 30, 20))
    return base


def corkboard_b(width=768, height=512, seed=141):
    """A second noticeboard: the tea rota, the holiday list, the canteen's
    prices, a requisition, a postcard and a sticky note."""
    rng = np.random.default_rng(seed + 7)
    base = Image.new('RGB', (width, height))
    base.paste(corkboard(width, height, seed).crop((0, 0, width, height)))
    papers = [rota(150, 200, seed + 1), holiday_sheet(150, 200, seed + 2), price_list(130, 172, seed + 3),
              requisition_form(130, 172, seed + 4), _postcard(140, 96, seed + 5), _sticky(70, 70, seed + 6)]
    return _pin_up(base, papers, [(30, 40), (220, 30), (410, 50), (590, 30), (300, 300), (520, 320)], rng)


def corkboard_c(width=768, height=512, seed=151):
    """A third: the conference notice, the safety poster small, memos and
    a cartoon, the fire plan."""
    rng = np.random.default_rng(seed + 7)
    base = corkboard(width, height, seed)
    papers = [poster_conference(140, 210), typed_memo(150, 196, seed + 2, 'NOTICE'), cartoon_strip(120, 150, seed + 3),
              floor_plan(200, 150, seed + 4), typed_memo(140, 180, seed + 5), _sticky(70, 70, seed + 6)]
    return _pin_up(base, papers, [(24, 30), (200, 40), (380, 30), (530, 60), (240, 290), (620, 330)], rng)


def blotter(width=384, height=256, seed=125):
    """A desk blotter: green leather corners and sides, a sheet of blotting
    paper covered in mirrored ink, cup rings and doodles."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (226, 220, 204))
    d = ImageDraw.Draw(im)
    for _ in range(14):
        x, y = rng.uniform(40, width - 120), rng.uniform(30, height - 30)
        scribble_line(d, x, y, x + rng.uniform(40, 140), 10, rng, (90, 100, 150), 1)
    for _ in range(4):
        x, y = rng.uniform(60, width - 60), rng.uniform(40, height - 40)
        r = rng.uniform(10, 26)
        d.ellipse((x - r, y - r, x + r, y + r), outline=(150, 110, 80), width=2)
    g = (40, 76, 52)
    d.rectangle((0, 0, 16, height), fill=g)
    d.rectangle((width - 16, 0, width, height), fill=g)
    return _paper_grain(im, rng, 3.0)


def access_hatch(size=256):
    """A ceiling access hatch: a white enamelled panel in its frame, a
    slotted catch, grubby finger marks round it."""
    rng = np.random.default_rng(126)
    im = Image.new('RGB', (size, size), (232, 230, 222))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, size - 1, size - 1), outline=(200, 198, 190), width=10)
    d.rectangle((12, 12, size - 13, size - 13), outline=(150, 148, 140), width=2)
    c = size / 2
    d.ellipse((c - 12, size * 0.8 - 12, c + 12, size * 0.8 + 12), fill=(190, 188, 180), outline=(120, 118, 110))
    d.line((c - 7, size * 0.8, c + 7, size * 0.8), fill=(60, 58, 56), width=3)
    a = np.asarray(im, dtype=np.float64)
    yy, xx = np.mgrid[0:size, 0:size]
    smudge = np.exp(-((xx - c) ** 2 + (yy - size * 0.8) ** 2) / (2 * 30.0 ** 2))
    a *= (1.0 - 0.14 * smudge)[..., None]
    return _paper_grain(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)), rng, 2.0)


def card_index(width=256, height=160, seed=127):
    """The tops of a tray of punched cards and buff index cards from above:
    tight ranks of edges with a few coloured guide cards."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (226, 214, 180))
    d = ImageDraw.Draw(im)
    for x in range(0, width, 2):
        c = (226, 214, 180) if rng.random() < 0.92 else tuple(int(v) for v in rng.choice(
            [(220, 120, 60), (80, 140, 200), (230, 200, 70), (120, 170, 90)]))
        d.line((x, 0, x, height), fill=tuple(int(v * rng.uniform(0.86, 1.0)) for v in c), width=2)
    return _paper_grain(im, rng, 4.0)


def ledger_page(width=256, height=340, seed=128):
    """An open accounts ledger's page: printed cash columns in red and blue
    rule, figures entered in ink by hand."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 234, 212))
    d = ImageDraw.Draw(im)
    for y in range(30, height, 12):
        d.line((0, y, width, y), fill=(150, 176, 210), width=1)
    for x in (0.12, 0.6, 0.66, 0.8, 0.86):
        d.line((width * x, 0, width * x, height), fill=(210, 110, 110), width=1)
    f = typewriter(9)
    for y in range(32, height - 12, 12):
        if rng.random() < 0.75:
            scribble_line(d, width * 0.14, y + 9, width * rng.uniform(0.3, 0.56), 7, rng, BIRO_BLACK, 1)
            d.text((width * 0.67, y), '%d' % rng.integers(1, 999), fill=BIRO_BLUE, font=f)
            d.text((width * 0.87, y), '%02d' % rng.integers(0, 99), fill=BIRO_BLUE, font=f)
    return _paper_grain(im, rng, 3.0)


def scope_sine(width=256, height=192, seed=161):
    """A cabinet's CRT trace: amber sine waves on a dark graticule, glowing."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (18, 12, 6))
    d = ImageDraw.Draw(im)
    for k in range(1, 8):
        d.line((width * k / 8, 0, width * k / 8, height), fill=(52, 34, 14), width=1)
    for k in range(1, 6):
        d.line((0, height * k / 6, width, height * k / 6), fill=(52, 34, 14), width=1)
    for amp, freq, ph, c in ((0.3, 2.0, 0.0, (255, 176, 60)), (0.18, 5.0, 1.0, (230, 140, 40)),
                             (0.1, 9.0, 2.0, (200, 110, 30))):
        pts = [(x, height / 2 + amp * height * math.sin(x / width * freq * 2 * math.pi + ph)) for x in range(0, width, 2)]
        d.line(pts, fill=c, width=3)
    im = im.filter(ImageFilter.GaussianBlur(0.8))
    return _paper_grain(im, rng, 3.0)


def scope_radar(size=256, seed=162):
    """A round scope: green rings and a sweep, a few blips."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (size, size), (6, 16, 8))
    d = ImageDraw.Draw(im)
    c = size / 2
    for r in (0.15, 0.3, 0.45):
        d.ellipse((c - r * size, c - r * size, c + r * size, c + r * size), outline=(40, 120, 60), width=2)
    d.line((c, 0, c, size), fill=(30, 90, 44), width=1)
    d.line((0, c, size, c), fill=(30, 90, 44), width=1)
    for k in range(40):
        a = math.radians(30 + k * 1.2)
        d.line((c, c, c + 0.46 * size * math.cos(a), c - 0.46 * size * math.sin(a)),
               fill=(int(40 + 160 * k / 40), int(120 + 120 * k / 40), 80), width=2)
    for _ in range(6):
        a, r = rng.uniform(0, 2 * math.pi), rng.uniform(0.1, 0.42) * size
        d.ellipse((c + r * math.cos(a) - 3, c + r * math.sin(a) - 3, c + r * math.cos(a) + 3, c + r * math.sin(a) + 3),
                  fill=(160, 255, 170))
    return im.filter(ImageFilter.GaussianBlur(0.7))


def cabinet_plate(width=256, height=48, text='UNIT 4  CHANNEL ALLOCATOR'):
    """A stencilled steel label plate for a cabinet's top."""
    im = Image.new('RGB', (width, height), (196, 190, 170))
    d = ImageDraw.Draw(im)
    d.rectangle((2, 2, width - 3, height - 3), outline=(60, 56, 50), width=2)
    _centred(d, (6, 4, width - 6, height - 4), text, _fit(d, text, width - 20, height - 14), (40, 36, 32))
    return im


ODD_NOTICES = [
    ('NOTICE', ['The lift will not stop at the', 'lower service level between', '11 p.m. and 5 a.m. Staff are', 'asked not to call it.']),
    ('LOST', ['One security pass, grey,', 'near the north stairs.', 'Finder please hand it to', 'Security. Do not use it.']),
    ('VOLUNTEERS', ['wanted for a short study', 'of sleep and memory.', 'Thursdays, 6 p.m. Tea and', 'biscuits. Apply Room 452.']),
    ('FOUND', ['A white long-haired cat in', 'the Board Room. Would the', 'owner please collect it', 'from Reception.']),
    ('REMINDER', ['The Director\'s aquarium is', 'NOT to be fed by staff.', 'Please keep fingers clear', 'of the glass.']),
    ('STORES', ['Boiler suits are now in', 'stock, sizes M and L.', 'Colour: orange only.', 'Sign for them at Stores.']),
    ('FIRE DRILL', ['Staff will be told on the', 'day which exit is theirs.', 'Do not use any other.', 'Thank you.']),
]


def odd_notice(width=180, height=220, seed=171, index=0):
    """A typed notice, plausible enough, a little odd on a second look."""
    rng = np.random.default_rng(seed + index)
    title, lines = ODD_NOTICES[index % len(ODD_NOTICES)]
    im = Image.new('RGB', (width, height), (244, 240, 228) if index % 3 else (246, 236, 200))
    d = ImageDraw.Draw(im)
    _centred(d, (0, height * 0.05, width, height * 0.2), title, _fit(d, title, width * 0.8, height * 0.12),
             (36, 34, 36))
    f = typewriter(max(8, width // 17))
    y = height * 0.28
    for line in lines:
        d.text((width * 0.07, y), line, fill=(46, 44, 50), font=f)
        y += f.size * 1.5
    scribble_word(d, width * 0.55, height * 0.86, width * 0.3, 10, rng, BIRO_BLUE, 1)
    return _paper_grain(im, rng, 4.0)


def corkboard_d(width=768, height=512, seed=181):
    """The staff noticeboard by the lifts: a lost pass, a found cat, a
    volunteers wanted, boiler suits in orange, the fire drill."""
    rng = np.random.default_rng(seed + 7)
    base = corkboard(width, height, seed)
    papers = [odd_notice(150, 186, seed, k) for k in range(7)] + [_sticky(70, 70, seed + 9)]
    slots = [(24, 24), (196, 40), (366, 20), (552, 36), (70, 280), (270, 300), (470, 290), (660, 360)]
    return _pin_up(base, papers, slots, rng)


def cctv_bank(width=768, height=384, seed=191):
    """Six security camera pictures, three by two, for the lobby's bank of
    monitors: grey, grainy, rolling bars -- corridors, a door, a stair, a
    car park ramp -- and a number in each corner."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (20, 22, 20))
    cw, ch = width // 3, height // 2
    for k in range(6):
        cell = Image.new('L', (cw, ch), 96)
        d = ImageDraw.Draw(cell)
        vx, vy = cw * rng.uniform(0.35, 0.65), ch * rng.uniform(0.38, 0.5)
        kind = k % 3
        for t in np.linspace(0, 1, 9):
            g = int(70 + 80 * t)
            x0, y0 = vx - (vx) * (1 - t) - 4, vy - vy * (1 - t)
            x1, y1 = vx + (cw - vx) * (1 - t) + 4, vy + (ch - vy) * (1 - t)
            d.rectangle((x0, y0, x1, y1), outline=g)
        d.polygon([(0, ch), (cw, ch), (vx + 10, vy + 8), (vx - 10, vy + 8)], fill=110)
        d.polygon([(0, 0), (cw, 0), (vx + 10, vy - 8), (vx - 10, vy - 8)], fill=150)
        if kind == 0:
            d.rectangle((vx - 10, vy - 8, vx + 10, vy + 8), fill=30)
        elif kind == 1:
            d.rectangle((cw * 0.08, ch * 0.3, cw * 0.2, ch * 0.92), fill=40)
        else:
            for j in range(8):
                y = ch * 0.62 + j * 6
                d.line((cw * 0.55, y, cw * 0.95, y - 10), fill=170)
        a = np.asarray(cell, dtype=np.float64)
        a += rng.normal(0, 14, a.shape)
        a *= (0.9 + 0.1 * np.sin(np.arange(ch) * 1.2))[:, None]
        band = int(rng.uniform(0, ch))
        a[band:band + 10] *= 1.25
        a = np.clip(a, 0, 255).astype(np.uint8)
        tile = Image.fromarray(a).convert('RGB')
        tile = Image.merge('RGB', [tile.getchannel(0), tile.getchannel(1).point(lambda v: min(255, v + 6)),
                                   tile.getchannel(2)])
        td = ImageDraw.Draw(tile)
        td.text((8, ch - 22), '%d' % (k + 1), fill=(230, 230, 230), font=gothic(16, True))
        im.paste(tile.filter(ImageFilter.GaussianBlur(0.9)), ((k % 3) * cw, (k // 3) * ch))
    return im


# --- campaign posters ---------------------------------------------------------
#
# Public-information posters of the mid-1970s kind: a white sheet, one bold
# icon in thick black outline on a rounded square of flat colour, a heavy
# rounded headline and a lighter line under it, a round stamp and the issuing
# body at the foot, the print credits small along the bottom edge. Our own
# campaigns and our own (fictional) issuing bodies.

INK = (28, 26, 26)
P_YELLOW, P_BLUE, P_ORANGE, P_RED = (246, 196, 0), (0, 104, 190), (238, 118, 26), (214, 40, 36)
P_GREEN, P_SKY, P_NAVY, P_CREAM = (0, 140, 84), (128, 196, 220), (26, 46, 96), (240, 232, 210)
P_PAPER, P_STEEL, P_WOOD = (250, 250, 246), (210, 210, 206), (166, 96, 44)
FUEL_BODY, FUEL_STAMP = 'Office of Fuel Economy', ('WASTE', 'NOT')
FIRM_BODY, FIRM_STAMP = 'Office Services Committee', ('ALL', 'PULL')
SECURE_BODY, SECURE_STAMP = 'Security Office', ('ON', 'GUARD')


def _outline(d, pts, k, width=5):
    d.line(list(pts) + [pts[0]], fill=INK, width=int(width * k), joint='curve')


def _icon_terminal(d, s):
    """A terminal: a cabinet, a green screen with lines, a keyboard."""
    k = s / 100.0
    d.rounded_rectangle((18 * k, 12 * k, 82 * k, 66 * k), 8 * k, fill=P_CREAM, outline=INK, width=int(5 * k))
    d.rounded_rectangle((26 * k, 19 * k, 74 * k, 54 * k), 5 * k, fill=(30, 120, 70), outline=INK, width=int(4 * k))
    for j in range(4):
        d.line((31 * k, (26 + j * 7) * k, (52 + (j % 2) * 14) * k, (26 + j * 7) * k), fill=(180, 250, 180),
               width=int(3 * k))
    key = [(12 * k, 90 * k), (88 * k, 90 * k), (80 * k, 74 * k), (20 * k, 74 * k)]
    d.polygon(key, fill=P_CREAM)
    _outline(d, key, k)
    for j in range(7):
        d.line(((26 + j * 8) * k, 81 * k, (30 + j * 8) * k, 81 * k), fill=INK, width=int(4 * k))
    d.ellipse((66 * k, 57 * k, 74 * k, 63 * k), fill=P_RED, outline=INK, width=int(2 * k))


def _icon_door(d, s):
    """A door left open, the warmth (red waves) going out of it."""
    k = s / 100.0
    d.rectangle((24 * k, 10 * k, 70 * k, 92 * k), fill=P_PAPER, outline=INK, width=int(5 * k))
    leaf = [(24 * k, 10 * k), (46 * k, 20 * k), (46 * k, 98 * k), (24 * k, 92 * k)]
    d.polygon(leaf, fill=P_WOOD)
    _outline(d, leaf, k)
    d.ellipse((38 * k, 54 * k, 44 * k, 60 * k), fill=P_YELLOW, outline=INK, width=int(2 * k))
    for j in range(3):
        y = (34 + j * 16) * k
        pts = [((54 + t * 4.2) * k, y + 4 * k * math.sin(t * 1.6)) for t in range(9)]
        d.line(pts, fill=INK, width=int(11 * k), joint='curve')
        d.line(pts, fill=P_RED, width=int(5 * k), joint='curve')


def _icon_paper(d, s):
    """A stack of three sheets and a big tick."""
    k = s / 100.0
    for dx, dy in ((10, 14), (5, 9), (0, 4)):
        d.rectangle(((18 + dx) * k, (10 + dy) * k, (62 + dx) * k, (74 + dy) * k), fill=P_PAPER, outline=INK,
                    width=int(5 * k))
    for j in range(6):
        d.line((24 * k, (24 + j * 8) * k, (54 - (j % 3) * 6) * k, (24 + j * 8) * k), fill=(150, 150, 150),
               width=int(3 * k))
    tick = [(50 * k, 70 * k), (62 * k, 84 * k), (90 * k, 48 * k)]
    d.line(tick, fill=INK, width=int(15 * k), joint='curve')
    d.line(tick, fill=P_YELLOW, width=int(7 * k), joint='curve')


def _icon_padlock(d, s):
    k = s / 100.0
    d.arc((28 * k, 8 * k, 72 * k, 60 * k), 180, 360, fill=INK, width=int(14 * k))
    for x in (35, 65):
        d.line((x * k, 32 * k, x * k, 48 * k), fill=INK, width=int(14 * k))
    d.arc((33 * k, 13 * k, 67 * k, 55 * k), 190, 350, fill=P_STEEL, width=int(4 * k))
    d.rounded_rectangle((18 * k, 44 * k, 82 * k, 92 * k), 6 * k, fill=P_YELLOW, outline=INK, width=int(5 * k))
    d.ellipse((43 * k, 56 * k, 57 * k, 70 * k), fill=INK)
    d.polygon([(46 * k, 66 * k), (54 * k, 66 * k), (56 * k, 82 * k), (44 * k, 82 * k)], fill=INK)


def _icon_no_smoking(d, s):
    """A cigarette, its smoke, a red ring and bar across."""
    k = s / 100.0
    d.ellipse((8 * k, 8 * k, 92 * k, 92 * k), fill=P_PAPER)
    d.rectangle((18 * k, 46 * k, 66 * k, 58 * k), fill=P_PAPER, outline=INK, width=int(4 * k))
    d.rectangle((66 * k, 46 * k, 82 * k, 58 * k), fill=(226, 160, 70), outline=INK, width=int(4 * k))
    d.rectangle((16 * k, 46 * k, 22 * k, 58 * k), fill=P_RED, outline=INK, width=int(2 * k))
    pts = [((19 - t * 0.6) * k, (42 - t * 4.5) * k + 3 * k * math.sin(t * 1.3)) for t in range(7)]
    d.line(pts, fill=(130, 130, 130), width=int(5 * k), joint='curve')
    d.line((22 * k, 22 * k, 78 * k, 78 * k), fill=P_RED, width=int(11 * k))
    d.ellipse((8 * k, 8 * k, 92 * k, 92 * k), outline=P_RED, width=int(11 * k))
    d.ellipse((4 * k, 4 * k, 96 * k, 96 * k), outline=INK, width=int(4 * k))


def _icon_spanner(d, s):
    """A spanner, open-jawed."""
    k = s / 100.0
    d.line((22 * k, 80 * k, 64 * k, 38 * k), fill=INK, width=int(22 * k))
    d.line((22 * k, 80 * k, 64 * k, 38 * k), fill=P_STEEL, width=int(12 * k))
    d.ellipse((52 * k, 12 * k, 90 * k, 50 * k), fill=P_STEEL, outline=INK, width=int(5 * k))
    jaw = [(68 * k, 8 * k), (94 * k, 34 * k), (82 * k, 40 * k), (62 * k, 22 * k)]
    d.polygon(jaw, fill=P_BLUE)
    d.ellipse((10 * k, 68 * k, 34 * k, 92 * k), fill=P_STEEL, outline=INK, width=int(5 * k))
    d.ellipse((17 * k, 75 * k, 27 * k, 85 * k), fill=P_BLUE, outline=INK, width=int(3 * k))


def _icon_tidy_desk(d, s):
    """A desk with one neat tray of papers and a pen square to it."""
    k = s / 100.0
    d.rectangle((8 * k, 52 * k, 92 * k, 61 * k), fill=P_WOOD, outline=INK, width=int(5 * k))
    for x in (14, 78):
        d.rectangle((x * k, 61 * k, (x + 8) * k, 94 * k), fill=P_WOOD, outline=INK, width=int(4 * k))
    d.rectangle((18 * k, 36 * k, 50 * k, 52 * k), fill=P_STEEL, outline=INK, width=int(4 * k))
    d.rectangle((22 * k, 28 * k, 46 * k, 40 * k), fill=P_PAPER, outline=INK, width=int(3 * k))
    d.line((58 * k, 46 * k, 86 * k, 46 * k), fill=INK, width=int(6 * k))
    d.ellipse((60 * k, 10 * k, 86 * k, 36 * k), fill=P_PAPER, outline=INK, width=int(4 * k))
    d.line((73 * k, 23 * k, 73 * k, 14 * k), fill=INK, width=int(3 * k))
    d.line((73 * k, 23 * k, 80 * k, 23 * k), fill=INK, width=int(3 * k))


def _icon_barrier(d, s):
    """A barrier arm down across a doorway, a big 4 beyond."""
    k = s / 100.0
    d.rectangle((26 * k, 8 * k, 74 * k, 94 * k), fill=(56, 56, 60), outline=INK, width=int(5 * k))
    d.text((50 * k, 38 * k), '4', font=gothic(int(48 * k), True), fill=P_YELLOW, anchor='mm')
    d.rounded_rectangle((6 * k, 60 * k, 94 * k, 74 * k), 4 * k, fill=P_PAPER, outline=INK, width=int(4 * k))
    for j in range(5):
        x = (14 + j * 17) * k
        d.polygon([(x, 63 * k), (x + 8 * k, 63 * k), (x + 4 * k, 71 * k), (x - 4 * k, 71 * k)], fill=P_RED)
    d.rectangle((4 * k, 58 * k, 12 * k, 98 * k), fill=INK)


def _icon_keyhole(d, s):
    """A brass escutcheon with its keyhole."""
    k = s / 100.0
    d.rounded_rectangle((26 * k, 6 * k, 74 * k, 96 * k), 12 * k, fill=(214, 176, 90), outline=INK, width=int(5 * k))
    d.ellipse((39 * k, 28 * k, 61 * k, 50 * k), fill=INK)
    d.polygon([(44 * k, 44 * k), (56 * k, 44 * k), (61 * k, 76 * k), (39 * k, 76 * k)], fill=INK)
    for y in (15, 87):
        d.ellipse((46 * k, (y - 4) * k, 54 * k, (y + 4) * k), fill=(150, 116, 50), outline=INK, width=int(2 * k))


def _icon_blinds(d, s):
    """A window with its blind half down and the sun beyond."""
    k = s / 100.0
    d.rectangle((12 * k, 22 * k, 80 * k, 92 * k), fill=P_SKY, outline=INK, width=int(5 * k))
    d.ellipse((56 * k, 6 * k, 94 * k, 44 * k), fill=P_YELLOW, outline=INK, width=int(5 * k))
    d.rectangle((12 * k, 22 * k, 80 * k, 92 * k), outline=INK, width=int(5 * k))
    for j in range(7):
        y = (26 + j * 5.5) * k
        d.rectangle((15 * k, y, 77 * k, y + 3.6 * k), fill=(236, 236, 230), outline=INK, width=max(1, int(1.2 * k)))
    d.line((46 * k, 22 * k, 46 * k, 92 * k), fill=INK, width=int(4 * k))


#: The posters: name -> (icon, ground (top, lower), headline lines, line
#: under it, issuing body, stamp words, code). Saved as ``<name>.png``.
CAMPAIGN = {
    'poster_switch_off': (_icon_terminal, (P_YELLOW, P_YELLOW), ('SWITCH', 'OFF'), 'unattended terminals',
                          FUEL_BODY, FUEL_STAMP, 'OFE 12'),
    'poster_shut_doors': (_icon_door, (P_ORANGE, P_YELLOW), ('SHUT', 'DOORS'), 'keep heat in',
                          FUEL_BODY, FUEL_STAMP, 'OFE 7'),
    'poster_save_paper': (_icon_paper, (P_GREEN, P_GREEN), ('SAVE', 'PAPER'), 'print only what you need',
                          FUEL_BODY, FUEL_STAMP, 'OFE 15'),
    'poster_close_blinds': (_icon_blinds, (P_BLUE, P_BLUE), ('DRAW', 'BLINDS'), 'keep the sun out',
                            FUEL_BODY, FUEL_STAMP, 'OFE 19'),
    'poster_lock_it_away': (_icon_padlock, (P_RED, P_RED), ('LOCK IT', 'AWAY'), 'think security',
                            SECURE_BODY, SECURE_STAMP, 'SO 3'),
    'poster_no_smoking': (_icon_no_smoking, (P_ORANGE, P_ORANGE), ('NO', 'SMOKING'), 'near the copier',
                          FIRM_BODY, FIRM_STAMP, 'OSC 21'),
    'poster_report_faults': (_icon_spanner, (P_BLUE, P_SKY), ('REPORT', 'FAULTS'), 'to the Systems Office',
                             FIRM_BODY, FIRM_STAMP, 'OSC 9'),
    'poster_tidy_desk': (_icon_tidy_desk, (P_YELLOW, P_ORANGE), ('TIDY', 'DESK'), 'tidy mind',
                         FIRM_BODY, FIRM_STAMP, 'OSC 4'),
    'poster_level_4': (_icon_barrier, (P_YELLOW, P_YELLOW), ('LEVEL 4', 'STAFF ONLY'), 'beyond this point',
                       SECURE_BODY, SECURE_STAMP, 'SO 11'),
    'poster_discretion': (_icon_keyhole, (P_NAVY, P_NAVY), ('DISCRETION',), "is everyone's job",
                          SECURE_BODY, SECURE_STAMP, 'SO 1'),
}


def _stamp(d, cx, cy, r, words, colour):
    d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=colour, width=max(2, int(r * 0.12)))
    size = int(r * 0.56)
    f = gothic(size, True)
    while max(d.textlength(w, font=f) for w in words) > r * 1.45 and size > 6:
        size -= 1
        f = gothic(size, True)
    d.text((cx, cy - r * 0.26), words[0], font=f, fill=colour, anchor='mm')
    d.text((cx, cy + r * 0.32), words[1], font=f, fill=colour, anchor='mm')


def campaign_poster(name, width=384, height=576, seed=None, age=0.3):
    """One of the CAMPAIGN posters, drawn at twice size and shrunk; *age*
    yellows it a little to one side and leaves the crease of a fold."""
    icon, ground, head, sub, body, stamp, code = CAMPAIGN[name]
    rng = np.random.default_rng(seed if seed is not None else sum(map(ord, name)))
    W, H = width * 2, height * 2
    im = Image.new('RGB', (W, H), (246, 245, 240))
    d = ImageDraw.Draw(im)
    s = int(W * 0.66)
    x0, y0 = (W - s) // 2, int(H * 0.07)
    ground_im = Image.new('RGB', (s, s), ground[0])
    if ground[1] != ground[0]:
        ImageDraw.Draw(ground_im).polygon([(0, s * 0.66), (s * 0.3, s * 0.5), (s * 0.7, s * 0.5), (s, s * 0.66),
                                           (s, s), (0, s)], fill=ground[1])
    mask = Image.new('L', (s, s), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, s - 1, s - 1), int(s * 0.14), fill=255)
    im.paste(ground_im, (x0, y0), mask)
    pad = int(s * 0.1)
    icon_im = Image.new('RGBA', (s - 2 * pad, s - 2 * pad), (0, 0, 0, 0))
    icon(ImageDraw.Draw(icon_im), s - 2 * pad)
    im.paste(icon_im, (x0 + pad, y0 + pad), icon_im)
    y = y0 + s + int(H * 0.035)
    for line in head:
        size = int(H * 0.095)
        f = gothic(size, True)
        while d.textlength(line, font=f) > W * 0.84 and size > 20:
            size -= 4
            f = gothic(size, True)
        d.text((W / 2, y + size * 0.5), line, font=f, fill=INK, anchor='mm', stroke_width=max(2, size // 20),
               stroke_fill=INK)
        y += int(size * 0.98)
    fs = gothic(int(H * 0.045), False)
    while d.textlength(sub, font=fs) > W * 0.86:
        fs = gothic(fs.size - 2, False)
    d.text((W / 2, y + fs.size * 0.55), sub, font=fs, fill=INK, anchor='mm', stroke_width=1, stroke_fill=INK)
    r = int(W * 0.058)
    cy = int(H * 0.855)
    _stamp(d, W / 2, cy, r, stamp, P_RED)
    fb = gothic(int(H * 0.022), True)
    d.text((W / 2, cy + r + fb.size * 0.9), body, font=fb, fill=INK, anchor='mm')
    ft = gothic(max(8, int(H * 0.0105)), False)
    d.text((W * 0.04, H * 0.975), '%s   Prepared by the %s 1978' % (code, body), font=ft, fill=INK, anchor='lm')
    d.text((W * 0.96, H * 0.975), 'Printed for the %s   P%d' % (body, 1000 + int(rng.integers(0, 9000))),
           font=ft, fill=INK, anchor='rm')
    im = im.resize((width, height), Image.LANCZOS)
    a = np.asarray(im, dtype=np.float64)
    yy, xx = np.mgrid[0:height, 0:width]
    tint = age * (0.5 + 0.5 * (xx / width) * rng.uniform(0.3, 1.0))
    a = a * (1 - 0.10 * tint[..., None]) + np.array([60.0, 40.0, 0.0]) * 0.10 * tint[..., None]
    if age > 0:
        c = int(height * rng.uniform(0.45, 0.55))
        a[c - 1:c + 1] *= 0.93
        a[c + 1:c + 3] *= 1.03
    out = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    return _paper_grain(out, rng, 3.0)


def poster_maker(name):
    """A maker for the texture builder: the named campaign poster."""
    return lambda: campaign_poster(name)


# --- blackboards, flip charts, the woodland photograph ----------------------

SLATE = (38, 46, 42)
CHALK = (228, 226, 214)


def _slate(width, height, rng, base=SLATE):
    """A worn slate: green-black, the haze of old wiping in broad arcs,
    duster smears, a few scratches."""
    a = np.empty((height, width, 3))
    a[...] = base
    a *= (1.0 + rng.normal(0.0, 0.035, (height, width)))[..., None]
    haze = Image.new('L', (width, height), 0)
    g = ImageDraw.Draw(haze)
    for _ in range(30):
        x, y = rng.uniform(-100, width), rng.uniform(0, height)
        scribble_line(g, x, y, x + rng.uniform(120, 420), rng.uniform(18, 34), rng, 90, 6)
    for _ in range(9):
        cx, cy, r = rng.uniform(0, width), rng.uniform(0, height), rng.uniform(80, 220)
        g.arc((cx - r, cy - r * 0.5, cx + r, cy + r * 0.5), rng.uniform(0, 180), rng.uniform(180, 360),
              fill=70, width=int(rng.uniform(26, 60)))
    haze = np.asarray(haze.filter(ImageFilter.GaussianBlur(9)), dtype=np.float64) / 255.0
    a = a + (np.array(CHALK) - a) * (0.16 * haze)[..., None]
    for _ in range(40):
        x, y = rng.uniform(0, width), rng.uniform(0, height)
        dx, dy = rng.uniform(-60, 60), rng.uniform(-8, 8)
        xs = np.linspace(x, x + dx, 30).astype(int).clip(0, width - 1)
        ys = np.linspace(y, y + dy, 30).astype(int).clip(0, height - 1)
        a[ys, xs] = a[ys, xs] * 0.8 + np.array(CHALK) * 0.2
    return a


def _chalk(im, rng):
    """Make what was drawn in CHALK on *im* dusty: broken strokes, grain."""
    a = np.asarray(im, dtype=np.float64)
    ink = np.clip((a.mean(axis=2) - 120.0) / 100.0, 0, 1)
    grain = rng.random(ink.shape)
    keep = np.where(grain < 0.22, 0.35, 1.0) * (0.75 + 0.25 * rng.random(ink.shape))
    blur = np.asarray(Image.fromarray((ink * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1.5)),
                      dtype=np.float64) / 255.0
    return keep, ink, blur


def _finish_chalk(base, drawn, rng):
    """Lay the chalk drawn white-on-black in *drawn* over the slate *base*."""
    d = np.asarray(drawn, dtype=np.float64) / 255.0
    lum = d.mean(axis=2)
    grain = np.where(rng.random(lum.shape) < 0.2, 0.4, 1.0) * (0.78 + 0.22 * rng.random(lum.shape))
    halo = np.asarray(drawn.convert('L').filter(ImageFilter.GaussianBlur(2.5)), dtype=np.float64) / 255.0
    alpha = np.clip(lum * grain * 0.92 + halo * 0.12, 0, 1)
    colour = np.where(lum[..., None] > 0.02, d * 255.0, np.array(CHALK))
    out = base + (colour - base) * alpha[..., None]
    return Image.fromarray(np.clip(out, 0, 255).astype(np.uint8))


def chalk_notes(width=1024, height=683, seed=91):
    """A meeting's blackboard: a heading underlined, a numbered list in
    a quick hand, a box-and-arrow sum of who sends what to whom, a column
    of figures added up, a ringed date and a few words in yellow chalk."""
    rng = np.random.default_rng(seed)
    base = _slate(width, height, rng)
    im = Image.new('RGB', (width, height), (0, 0, 0))
    d = ImageDraw.Draw(im)
    white, yellow = (236, 234, 222), (236, 214, 120)
    d.text((60, 36), 'RETURNS: FORM 7', fill=white, font=gothic(54, demi=True))
    underline(d, 56, 520, 104, rng, white, 5)
    y = 160
    for k in range(5):
        d.text((62, y - 30), '%d.' % (k + 1), fill=white, font=gothic(34))
        scribble_line(d, 112, y, 112 + rng.uniform(200, 360), 26, rng, white, 4)
        y += 56
    # Boxes and arrows.
    pts = ((600, 60), (820, 60), (710, 230))
    for k, (x, yy) in enumerate(pts):
        d.rectangle((x, yy, x + 150, yy + 80), outline=white, width=4)
        scribble_line(d, x + 16, yy + 50, x + 130, 20, rng, white, 3)
    d.line((750, 100, 820, 100), fill=white, width=4)
    d.line((675, 140, 760, 230), fill=white, width=4)
    d.line((895, 140, 820, 230), fill=white, width=4)
    for ax, ay, bx, by in ((812, 100, 820, 100), (752, 222, 760, 230), (828, 222, 820, 230)):
        d.polygon([(bx, by), (bx - 16, by - 8), (bx - 10, by + 10)], fill=white)
    # A column of figures, added.
    f = gothic(32)
    y = 380
    for k in range(5):
        d.text((640, y), '%d' % int(rng.uniform(100, 9999)), fill=white, font=f)
        y += 40
    d.line((620, y + 4, 760, y + 4), fill=white, width=4)
    d.text((640, y + 12), '%d' % int(rng.uniform(10000, 40000)), fill=yellow, font=gothic(36, demi=True))
    d.ellipse((840, 420, 990, 490), outline=yellow, width=4)
    d.text((862, 436), '14/3', fill=yellow, font=gothic(32))
    scribble_line(d, 60, 520, 470, 28, rng, yellow, 4)
    scribble_line(d, 60, 580, 380, 28, rng, white, 4)
    return _finish_chalk(base, im, rng)


def chalk_tally(width=2048, height=512, seed=93):
    """A long blackboard covered edge to edge in chalk tally marks, gate
    after gate of five, rows of them, some rows in yellow, a ringed group
    here and there and, at the end, one word underlined: the count of
    something nobody is told about."""
    rng = np.random.default_rng(seed)
    base = _slate(width, height, rng)
    im = Image.new('RGB', (width, height), (0, 0, 0))
    d = ImageDraw.Draw(im)
    white, yellow = (236, 234, 222), (236, 214, 120)
    y = 34
    row = 0
    while y < height - 50:
        x = 24 + rng.uniform(0, 14)
        hh = rng.uniform(46, 56)
        colour = yellow if row % 5 == 3 else white
        while x < width - 50:
            slope = rng.uniform(-3, 3)
            for k in range(4):
                xx = x + k * 9
                d.line((xx, y + rng.uniform(-2, 2), xx + slope, y + hh + rng.uniform(-2, 2)), fill=colour, width=3)
            d.line((x - 5, y + hh * 0.75, x + 34, y + hh * 0.2), fill=colour, width=3)
            if rng.random() < 0.02:
                d.ellipse((x - 10, y - 6, x + 44, y + hh + 6), outline=yellow, width=3)
            x += rng.uniform(48, 56)
        y += hh + rng.uniform(14, 20)
        row += 1
    return _finish_chalk(base, im, rng)


def flipchart_plans(width=512, height=704, seed=95):
    """The top sheet of a flip chart, worked over: a heading, arrows
    crossing and recrossing, a circled word, figures crossed out and
    written again, STAGE 1-2-3 boxes, exclamation marks, and a gummed gold
    star in the corner. Felt pen: black, red and blue."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 238, 228))
    d = ImageDraw.Draw(im)
    black, red, blue = (30, 30, 34), (190, 34, 30), (34, 58, 150)
    d.text((30, 20), 'PHASE II', fill=black, font=gothic(56, demi=True))
    underline(d, 28, 300, 86, rng, red, 5)
    for k in range(3):
        x, y = 34 + k * 156, 130
        d.rectangle((x, y, x + 128, y + 80), outline=blue, width=4)
        d.text((x + 14, y + 20), str(k + 1), fill=blue, font=gothic(40, demi=True))
        if k < 2:
            d.line((x + 128, y + 40, x + 156, y + 40), fill=blue, width=4)
    for _ in range(9):
        p0 = (rng.uniform(30, width - 30), rng.uniform(240, height - 120))
        p1 = (rng.uniform(30, width - 30), rng.uniform(240, height - 120))
        d.line((p0, p1), fill=red if rng.random() < 0.5 else black, width=4)
        d.polygon([p1, (p1[0] - 12, p1[1] - 8), (p1[0] - 6, p1[1] + 10)], fill=red)
    for k in range(6):
        y = 270 + k * 62
        scribble_line(d, 40, y, 40 + rng.uniform(150, 320), 24, rng, black, 3)
        if rng.random() < 0.4:
            d.line((36, y - 10, 300, y - 14), fill=red, width=4)
    d.ellipse((290, 420, 480, 500), outline=red, width=5)
    scribble_word(d, 312, 472, 140, 26, rng, red, 4)
    d.text((410, 560), '!!!', fill=red, font=gothic(60, demi=True))
    # The gold star.
    cx, cy, r = 430, 70, 38
    pts = []
    for k in range(10):
        a = math.radians(-90 + 36 * k)
        rr = r if k % 2 == 0 else r * 0.42
        pts.append((cx + rr * math.cos(a), cy + rr * math.sin(a)))
    d.polygon(pts, fill=(212, 168, 40), outline=(160, 120, 20))
    d.polygon([(x - 4, y - 4) for x, y in pts[::2]][:1] + pts[1:3], fill=(240, 206, 90))
    return _paper_grain(im, rng, 3.0)


def photo_woodland(width=512, height=384, seed=97):
    """A framed print of a woodland path in a white mount: a sunlit track
    between trunks, the canopy, light falling through; soft and faded, as
    a picture that has hung in a corridor for years. No people."""
    rng = np.random.default_rng(seed)
    w, h = width, height
    m = 44
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float64)
    a = np.empty((h, w, 3))
    # Canopy above, light through it towards the vanishing point.
    vx, vy = w * 0.52, h * 0.48
    dist = np.hypot((xx - vx) / w, (yy - vy) / h)
    canopy = np.array([70, 92, 52])
    glow = np.array([224, 222, 170])
    a[...] = canopy + (glow - canopy) * np.clip(1.0 - dist * 2.6, 0, 1)[..., None] ** 1.6
    # Ground: the path, mossy sides.
    ground = yy > vy
    t = np.clip((yy - vy) / (h - vy), 0, 1)
    half = 8 + t * w * 0.34
    path = np.abs(xx - vx - (t ** 2) * 30) < half
    a[ground & ~path] = (np.array([84, 102, 48]) * (0.8 + 0.3 * rng.random(((ground & ~path).sum(), 1)))) * 1.0
    a[ground & path] = np.array([178, 156, 112]) * (0.85 + 0.2 * rng.random(((ground & path).sum(), 1)))
    a += (rng.random((h, w, 1)) - 0.5) * 28
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    d = ImageDraw.Draw(im)
    for k in range(14):
        side = -1 if k % 2 else 1
        x = vx + side * rng.uniform(20, w * 0.5)
        tw = rng.uniform(6, 26) * (abs(x - vx) / (w * 0.5) + 0.3)
        d.rectangle((x - tw / 2, rng.uniform(0, vy * 0.6), x + tw / 2, vy + (abs(x - vx) / w) * h * 0.9),
                    fill=tuple(int(c) for c in rng.uniform([44, 40, 34], [74, 66, 54])))
    im = im.filter(ImageFilter.GaussianBlur(1.6))
    a = np.asarray(im, dtype=np.float64)
    a = a * 0.82 + np.array([238, 226, 196]) * 0.18          # faded
    a[:m] = a[-m:] = 244
    a[:, :m] = a[:, -m:] = 244
    a[m - 2:m] = a[h - m:h - m + 2] = 200
    a[:, m - 2:m] = a[:, w - m:w - m + 2] = 200
    a[:m, :] = a[:m, :] * 1.0
    return _paper_grain(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)), rng, 3.0)


def calendar_sheet(width=384, height=576, seed=99, month=3):
    """A wall calendar: a soft landscape picture above, the month's grid
    below in Gothic, a few days ringed in biro, one crossed off."""
    rng = np.random.default_rng(seed + month)
    im = Image.new('RGB', (width, height), (244, 240, 230))
    top = photo_woodland(width, int(height * 0.5), seed + month * 3).resize((width, int(height * 0.5)))
    top = top.crop((22, 22, width - 22, int(height * 0.5) - 22)).resize((width - 24, int(height * 0.5) - 20))
    im.paste(top, (12, 10))
    d = ImageDraw.Draw(im)
    names = ('JANUARY', 'FEBRUARY', 'MARCH', 'APRIL', 'MAY', 'JUNE', 'JULY', 'AUGUST', 'SEPTEMBER',
             'OCTOBER', 'NOVEMBER', 'DECEMBER')
    f = gothic(30, demi=True)
    t = names[month % 12]
    b = d.textbbox((0, 0), t, font=f)
    y0 = int(height * 0.5) + 6
    d.text(((width - (b[2] - b[0])) / 2, y0), t, fill=(150, 50, 30), font=f)
    fs = gothic(20)
    cw, ch = (width - 24) / 7.0, 38
    for k, day in enumerate('MTWTFSS'):
        d.text((14 + k * cw + cw * 0.35, y0 + 44), day, fill=(80, 80, 80), font=fs)
    start = int(rng.integers(0, 7))
    for n in range(1, 31):
        i = start + n - 1
        x, y = 14 + (i % 7) * cw, y0 + 72 + (i // 7) * ch
        d.text((x + 8, y), str(n), fill=(150, 40, 30) if i % 7 == 6 else (40, 40, 40), font=fs)
        if rng.random() < 0.1:
            d.ellipse((x + 2, y - 4, x + cw - 6, y + 28), outline=BIRO_BLUE, width=2)
        if n < 12:
            d.line((x + 4, y + 22, x + cw - 6, y + 2), fill=BIRO_BLACK, width=2)
    return _paper_grain(im, rng, 3.0)
