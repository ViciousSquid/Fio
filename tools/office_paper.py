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
