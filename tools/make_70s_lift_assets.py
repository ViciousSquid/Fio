#!/usr/bin/env python3
"""Make the 1970s lift's textures, GUI pictures and door surround into
``assets/models_1970s_lift.fiopak``.

The GUI pictures are rebuilt after the user's two photographs of a lift's
controls (the photographs are small and soft; these are drawn sharp at a
higher resolution, matching them): the car panel -- brushed stainless, a
black glass display window, a red lamp, a speaker grille, square engraved
stainless buttons -- and the landing call station, a brushed steel plate
with an up and a down button that glow amber when pressed. The display
windows are plain unlit black glass: the arrow and the floor numeral are
not in the pictures, they are live GUI elements (the red LED pictures
``led_*.png``) drawn over them (tools/office_1970s_lift.py).

Members (``assets/textures/1970s_lift/`` -- a brush or GUI names them
``1970s_lift/<file>`` -- and ``assets/models/1970s_lift/``):

* ``steel_brushed.png``, ``steel_panel.png``: brushed stainless, tiling;
  the panel version has a seam at each repeat (the car's wall panels).
  Cool grey, a strong dark grain, metallic. ``walnut_rich.png``: the stock
  walnut deepened for the car's trim. With HD material maps.
* The GUI pictures' steel is drawn as the car's or the landing's light
  leaves it (``shade``: a GUI is drawn unlit, at full brightness); the
  lamp, the LEDs and the lit rings stay at full light.
* ``car_panel_<labels>.png``: the car panel for buttons *labels*, and per
  button ``car_panel_<labels>_<label>.png`` (exactly the background under
  the button) and ``..._lit.png`` (the same with its amber ring lit).
* ``hall_call_<up|down|updown>.png`` and its buttons' ``_up`` / ``_down``
  (``_lit``) pictures.
* ``hall_indicator.png``: the floor indicator over a landing's doors.
* ``led_up.png``, ``led_down.png``, ``led_<0-9|b>.png``: the red LED arrow
  and seven-segment numerals, on transparency.
* ``Lift_Surround_70s.obj`` (+ ``lift_1970s.mtl``): the brushed-steel
  surround of a landing's doorway (64 x 120 opening, front +Z).

    python3 tools/make_70s_lift_assets.py [--keep-loose]
"""
import json
import os
import shutil
import subprocess
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_office_pack  # noqa: E402
import office_1970s_lift as lift  # noqa: E402

ROOT = os.path.dirname(HERE)
TEXTURES = os.path.join(ROOT, 'assets', 'textures')
FOLDER = os.path.join(TEXTURES, '1970s_lift')
MODELS = os.path.join(ROOT, 'assets', 'models', '1970s_lift')
PACK = os.path.join(ROOT, 'assets', 'models_1970s_lift.fiopak')
MEMBER_TEX = 'assets/textures/1970s_lift/'
MEMBER_MODEL = 'assets/models/1970s_lift/'
FONT = os.path.join(HERE, 'fonts', 'URWGothic-Book.otf')
#: The button sets made: the test map's two floors, the office's three.
LABEL_SETS = (('1', '2'), ('B', '1', '2'))
LED_CHARS = '0123456789b'
#: HD material parameters (roughness, range, height, detail, parallax, metal).
MATERIAL = {'steel_brushed': (0.26, 0.1, 0.03, 0.6, 0.0, 0.8),
            'steel_panel': (0.26, 0.1, 0.04, 0.6, 0.0, 0.8),
            'walnut_rich': (0.38, 0.16, 0.6, 0.7, 0.6, 0.0)}
#: A GUI is drawn unlit, at full brightness: its steel is drawn as the car's
#: and the landing's light leaves it (brighter at the top, under the light),
#: and only the LEDs, the lamp and the lit rings are drawn at full light.
PANEL_LIGHT = (0.6, 0.42)

LED_RED = (255, 62, 52)
AMBER = (255, 176, 72)
ENGRAVE = (96, 44, 40)


# --- brushed stainless -------------------------------------------------------------

def _filtered(rng, h, w, sy, sx):
    """Gaussian-filtered noise (circular, so it tiles), unit deviation."""
    n = rng.normal(size=(h, w))
    fy = np.fft.fftfreq(h)[:, None]
    fx = np.fft.fftfreq(w)[None, :]
    g = np.exp(-2.0 * np.pi ** 2 * (sy ** 2 * fy ** 2 + sx ** 2 * fx ** 2))
    out = np.real(np.fft.ifft2(np.fft.fft2(n) * g))
    out -= out.mean()
    # A filter wider than the image leaves next to nothing: keep it small.
    return out / max(out.std(), 0.25 * np.sqrt(np.mean(g ** 2)) + 1e-3)


def brushed(w, h, seed, base=(150, 148, 143), strength=1.0, light=0.0):
    """Vertical-grain brushed stainless, w x h, as a float RGB array."""
    rng = np.random.default_rng(seed)
    v = (5.5 * _filtered(rng, h, w, 90.0, 0.6) + 3.5 * _filtered(rng, h, w, 9.0, 0.5)
         + 2.0 * _filtered(rng, h, w, 2.0, 0.45) + 4.0 * _filtered(rng, h, w, 70.0, 50.0)) * strength
    if light:
        yy = np.linspace(1.0, -1.0, h)[:, None]
        xx = np.linspace(-1.0, 1.0, w)[None, :]
        v = v + light * (0.6 * yy - 0.25 * xx ** 2 * 2.0)
    rgb = np.stack([base[0] + v, base[1] + v * 0.99, base[2] + v * 0.97], axis=2)
    return rgb


def to_image(rgb):
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), 'RGB')


#: The car's stainless: cool grey, the brushed grain dark and strong.
COOL_STEEL = (132, 137, 142)


def steel_tile():
    return to_image(brushed(512, 512, 11, base=COOL_STEEL, strength=1.5))


def steel_panel_tile():
    rgb = brushed(512, 512, 12, base=COOL_STEEL, strength=1.5)
    # A V-groove seam at the repeat: dark line, a highlight beside it.
    for x, d in ((0, -46.0), (1, -30.0), (511, -20.0), (2, 12.0), (510, 8.0)):
        rgb[:, x, :] += d
    return to_image(rgb)


def walnut_rich():
    """The stock walnut (Walnut-512x512.png) deepened: darker, redder,
    the figure stronger -- a rich oiled walnut against the steel."""
    src = np.asarray(Image.open(os.path.join(TEXTURES, 'Walnut-512x512.png')).convert('RGB'), dtype=np.float64)
    lum = src.mean(axis=2, keepdims=True)
    mean = lum.mean()
    rgb = mean + (src - mean) * 1.35
    rgb = rgb * np.array([0.72, 0.56, 0.44]) + (lum - mean) * 0.25
    return to_image(rgb)


def shade(img, top=None, bottom=None):
    """*img* (RGBA) as the room's light leaves it: times *top* at the top
    to *bottom* at the bottom (PANEL_LIGHT)."""
    top = PANEL_LIGHT[0] if top is None else top
    bottom = PANEL_LIGHT[1] if bottom is None else bottom
    a = np.asarray(img, dtype=np.float64).copy()
    k = np.linspace(top, bottom, a.shape[0])[:, None, None]
    a[..., :3] *= k
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8), 'RGBA')


# --- drawing helpers ---------------------------------------------------------------

def _font(size):
    return ImageFont.truetype(FONT, int(size))


def _glow(size, draw_fn, radius, gain=1.0):
    """An RGBA layer: what *draw_fn* draws on a mask, glowing (*radius*)."""
    mask = Image.new('L', size, 0)
    draw_fn(ImageDraw.Draw(mask))
    halo = mask.filter(ImageFilter.GaussianBlur(radius))
    return mask, halo


def _layer(colour, alpha):
    img = Image.new('RGBA', alpha.size, tuple(colour) + (0,))
    img.putalpha(alpha)
    return img


def _scale_alpha(alpha, k):
    return alpha.point(lambda a: min(255, int(a * k)))


def _rrect(draw, box, r, **kw):
    draw.rounded_rectangle([int(round(v)) for v in box], radius=int(round(r)), **kw)


def bevel_square(img, box, r, depth=4, face_seed=0, label=None, label_colour=ENGRAVE, font_size=None,
                 symbol=None):
    """A square stainless push button in *box*: a shadow round it, a bright
    rim, a brushed face, an engraved label or a symbol."""
    x0, y0, x1, y1 = box
    w, h = img.size
    sh = Image.new('L', (w, h), 0)
    _rrect(ImageDraw.Draw(sh), (x0 - 2, y0 - 1, x1 + 3, y1 + 4), r + 2, fill=150)
    img.alpha_composite(_layer((20, 20, 18), sh.filter(ImageFilter.GaussianBlur(3))))
    d = ImageDraw.Draw(img)
    _rrect(d, (x0, y0, x1, y1), r, fill=(206, 206, 202, 255))           # the rim, lit
    _rrect(d, (x0 + 2, y0 + 2, x1, y1), r, fill=(120, 119, 114, 255))   # its shaded side
    _rrect(d, (x0 + 2, y0 + 2, x1 - 2, y1 - 2), r - 1, fill=(178, 177, 172, 255))
    fx0, fy0, fx1, fy1 = x0 + depth, y0 + depth, x1 - depth, y1 - depth
    face = to_image(brushed(int(fx1 - fx0), int(fy1 - fy0), 100 + face_seed, base=(160, 159, 154),
                            strength=0.6, light=4.0)).convert('RGBA')
    m = Image.new('L', face.size, 0)
    _rrect(ImageDraw.Draw(m), (0, 0, face.size[0] - 1, face.size[1] - 1), max(1, r - depth), fill=255)
    img.paste(face, (int(fx0), int(fy0)), m)
    d = ImageDraw.Draw(img)
    # A fine dark line round the face, and its top edge catching the light.
    _rrect(d, (fx0, fy0, fx1, fy1), max(1, r - depth), outline=(104, 103, 98, 255), width=1)
    d.line((fx0 + 3, fy0 + 1, fx1 - 3, fy0 + 1), fill=(222, 222, 218, 255), width=1)
    cx, cy = (x0 + x1) / 2.0, (y0 + y1) / 2.0
    if label is not None:
        f = _font(font_size or (y1 - y0) * 0.46)
        d.text((cx + 1, cy + 1), label, font=f, fill=(214, 212, 206, 255), anchor='mm')
        d.text((cx, cy), label, font=f, fill=tuple(label_colour) + (255,), anchor='mm')
    if symbol is not None:
        symbol(d, cx, cy, (x1 - x0), (205, 205, 200, 255), (110, 108, 104, 255))


def lit_ring(img, box, r, depth, label=None, font_size=None, symbol=None):
    """The amber light round a pressed button's face (and in its label)."""
    x0, y0, x1, y1 = box
    fx0, fy0, fx1, fy1 = x0 + depth, y0 + depth, x1 - depth, y1 - depth

    def ring(d):
        _rrect(d, (fx0, fy0, fx1, fy1), max(1, r - depth), outline=255, width=3)
    mask, halo = _glow(img.size, ring, 5)
    img.alpha_composite(_layer(AMBER, _scale_alpha(halo, 2.2)))
    img.alpha_composite(_layer((255, 214, 150), mask))
    d = ImageDraw.Draw(img)
    cx, cy = (x0 + x1) / 2.0, (y0 + y1) / 2.0
    if label is not None:
        f = _font(font_size or (y1 - y0) * 0.46)

        def text(dd):
            dd.text((cx, cy), label, font=f, fill=255, anchor='mm')
        m, h = _glow(img.size, text, 4)
        img.alpha_composite(_layer(AMBER, _scale_alpha(h, 1.6)))
        img.alpha_composite(_layer((255, 200, 120), m))
    if symbol is not None:
        def sym(dd):
            symbol(dd, cx, cy, (x1 - x0), 255, 255)
        m, h = _glow(img.size, sym, 4)
        img.alpha_composite(_layer(AMBER, _scale_alpha(h, 2.0)))
        img.alpha_composite(_layer((255, 214, 150), m))


def glass(img, box, seed=0):
    """Black glass, unlit: a faint gradient and reflection, a bright top
    bevel and a shadowed lower edge, as the photograph's display."""
    x0, y0, x1, y1 = [int(v) for v in box]
    w, h = x1 - x0, y1 - y0
    yy = np.linspace(0.0, 1.0, h)[:, None]
    xx = np.linspace(0.0, 1.0, w)[None, :]
    v = 44.0 - 14.0 * yy - 5.0 * xx + 4.0 * np.exp(-((xx - 0.25 * yy - 0.15) / 0.18) ** 2) * (1.0 - yy)
    rng = np.random.default_rng(seed)
    v = v + rng.normal(0.0, 0.8, size=(h, w))
    rgb = np.stack([v, v + 1.0, v + 3.0], axis=2)
    img.paste(to_image(rgb).convert('RGBA'), (x0, y0))
    d = ImageDraw.Draw(img)
    for k, c in enumerate(((226, 228, 228), (190, 192, 190), (140, 140, 138))):
        d.line((x0 - 2, y0 - 3 + k, x1 + 2, y0 - 3 + k), fill=c + (255,))
    for k, c in enumerate(((92, 92, 86), (118, 117, 110))):
        d.line((x0 - 2 - k, y0 - 2, x0 - 2 - k, y1 + 2), fill=c + (255,))
        d.line((x0 - 2, y1 + 1 + k, x1 + 2, y1 + 1 + k), fill=(200, 200, 196, 255) if k else (90, 90, 86, 255))
        d.line((x1 + 1 + k, y0 - 2, x1 + 1 + k, y1 + 2), fill=(176, 176, 170, 255))


def plate_edges(img, light=(210, 210, 206), dark=(88, 88, 84)):
    d = ImageDraw.Draw(img)
    w, h = img.size
    d.rectangle((0, 0, w - 1, h - 1), outline=dark + (255,), width=2)
    d.line((2, 2, w - 3, 2), fill=light + (255,))
    d.line((2, 2, 2, h - 3), fill=light + (255,))


# --- the car panel -------------------------------------------------------------------

def car_panel(labels):
    """``(background, {label: (cap, lit cap)})`` for buttons *labels*."""
    L = lift.car_panel_layout(labels)
    w, h = L['size']
    s = L['scale']
    img = to_image(brushed(w, h, 21, base=(152, 150, 144), light=6.0)).convert('RGBA')
    plate_edges(img)
    x, y, dw, dh = L['display']
    glass(img, (x, y, x + dw, y + dh), 3)
    # The red lamp: a square lens in a dark bezel.
    lx, ly, lw, lh = L['light']
    d = ImageDraw.Draw(img)
    d.rectangle((lx - 2, ly - 2, lx + lw + 2, ly + lh + 2), fill=(70, 66, 60, 255))
    d.rectangle((lx, ly, lx + lw, ly + lh), fill=(36, 30, 30, 255))
    lens = Image.new('RGBA', (lw - 8, lh - 8))
    a = np.zeros((lh - 8, lw - 8, 4))
    yy = np.linspace(-1, 1, lh - 8)[:, None]
    xx = np.linspace(-1, 1, lw - 8)[None, :]
    k = np.exp(-(xx ** 2 + yy ** 2) * 0.9)
    a[..., 0] = 150 + 80 * k
    a[..., 1] = 40 + 30 * k
    a[..., 2] = 40 + 28 * k
    a[..., 3] = 255
    lens = Image.fromarray(a.astype(np.uint8), 'RGBA')
    img.alpha_composite(lens, (lx + 4, ly + 4))
    d = ImageDraw.Draw(img)
    d.line((lx + 1, ly + 1, lx + lw - 1, ly + 1), fill=(214, 210, 204, 255), width=2)
    # The speaker grille: nine holes in a diamond.
    gx, gy, sp = L['grille']
    rad = 3.6 * s
    for row, cols in enumerate((1, 2, 3, 2, 1)):
        for c in range(cols):
            hx = gx + (c - (cols - 1) / 2.0) * 2.0 * sp
            hy = gy + (row - 2) * sp * 1.05
            d.ellipse((hx - rad, hy - rad, hx + rad, hy + rad), fill=(34, 33, 31, 255))
            d.arc((hx - rad, hy - rad, hx + rad, hy + rad), 200, 340, fill=(200, 200, 196, 255))
    # The buttons.
    for k, lab in enumerate(labels):
        bx, by, bw, bh = L['buttons'][lab]
        bevel_square(img, (bx, by, bx + bw, by + bh), 9.0 * s / 1.46, depth=7, face_seed=k, label=lab)
    img = shade(img)
    img.alpha_composite(lens, (lx + 4, ly + 4))          # the lamp is lit
    caps = {}
    for lab in labels:
        bx, by, bw, bh = L['buttons'][lab]
        rect = (bx, by, bx + bw, by + bh)
        cap = img.crop(rect).convert('RGB')
        lit = img.copy()
        lit_ring(lit, rect, 9.0 * s / 1.46, 7, label=lab)
        caps[lab] = (cap, lit.crop(rect).convert('RGB'))
    return img.convert('RGB'), caps


# --- the landing call station -------------------------------------------------------

def _arrow_symbol(up):
    def draw(d, cx, cy, size, fill, shade):
        # An outlined arrowhead, as on the photograph's buttons.
        hw, hh = size * 0.2, size * 0.24
        sgn = -1.0 if up else 1.0
        tip = (cx, cy + sgn * hh)
        pts = [tip, (cx + hw, cy - sgn * hh), (cx + hw * 0.35, cy - sgn * hh * 0.35),
               (cx, cy + sgn * hh * 0.05), (cx - hw * 0.35, cy - sgn * hh * 0.35), (cx - hw, cy - sgn * hh)]
        d.line(pts + [tip], fill=fill, width=max(2, int(size * 0.035)), joint='curve')
        # Raised dots beneath, for touch.
        for k in range(3):
            dx = (k - 1) * size * 0.07
            r = size * 0.018
            yy = cy + size * 0.33
            d.ellipse((cx + dx - r, yy - r, cx + dx + r, yy + r), fill=shade)
    return draw


def hall_station(kind):
    L = lift.hall_layout(kind)
    w, h = L['size']
    img = to_image(brushed(w, h, 31 + len(kind), base=(158, 156, 151), light=8.0)).convert('RGBA')
    plate_edges(img)
    caps = {}
    for key, (bx, by, bw, bh) in L['buttons'].items():
        bevel_square(img, (bx, by, bx + bw, by + bh), 5.0, depth=6, face_seed=len(key),
                     symbol=_arrow_symbol(key == 'up'))
    img = shade(img)
    for key, (bx, by, bw, bh) in L['buttons'].items():
        rect = (bx, by, bx + bw, by + bh)
        lit = img.copy()
        lit_ring(lit, rect, 5.0, 6, symbol=_arrow_symbol(key == 'up'))
        caps[key] = (img.crop(rect).convert('RGB'), lit.crop(rect).convert('RGB'))
    return img.convert('RGB'), caps


def hall_indicator():
    w, h = lift.IND_SIZE
    img = to_image(brushed(w, h, 41, base=(156, 154, 149), light=5.0)).convert('RGBA')
    plate_edges(img)
    x, y, gw, gh = lift.IND_LAYOUT['glass']
    glass(img, (x, y, x + gw, y + gh), 5)
    return shade(img).convert('RGB')


# --- the red LEDs -------------------------------------------------------------------

def _led_image(size, draw_fn, stroke_glow=9):
    mask, halo = _glow(size, draw_fn, stroke_glow)
    img = Image.new('RGBA', size, (0, 0, 0, 0))
    img.alpha_composite(_layer((210, 30, 26), _scale_alpha(halo, 1.1)))
    img.alpha_composite(_layer(LED_RED, mask))
    core = mask.filter(ImageFilter.MinFilter(5))
    img.alpha_composite(_layer((255, 150, 130), _scale_alpha(core, 0.55)))
    return img


def led_arrow(up):
    w, h = 240, 300

    def draw(d):
        t = 15
        top, bottom = 30, 270
        if not up:
            top, bottom = bottom, top
        cx = w / 2.0
        d.line((cx, bottom, cx, top), fill=255, width=t)
        sgn = 1 if up else -1
        for side in (-1, 1):
            d.line((cx, top - sgn * 4, cx + side * 82, top + sgn * 76), fill=255, width=t)
    return _led_image((w, h), draw)


SEGMENTS = {'0': 'abcdef', '1': 'bc', '2': 'abged', '3': 'abgcd', '4': 'fgbc', '5': 'afgcd',
            '6': 'afgedc', '7': 'abc', '8': 'abcdefg', '9': 'abcdfg', 'b': 'fgedc'}


def led_digit(ch):
    """A slanted seven-segment numeral, the photograph's red."""
    w, h = 240, 316
    slant = 0.13
    t = 15.0
    gx0, gx1, gy0, gy1 = 44.0, 186.0, 22.0, 294.0
    gm = (gy0 + gy1) / 2.0

    def P(x, y):
        return (x + (gy1 - y) * slant, y)

    segs = {
        'a': [(gx0 + 8, gy0), (gx1 - 8, gy0)],
        'g': [(gx0 + 8, gm), (gx1 - 8, gm)],
        'd': [(gx0 + 8, gy1), (gx1 - 8, gy1)],
        'f': [(gx0, gy0 + 9), (gx0, gm - 9)],
        'b': [(gx1, gy0 + 9), (gx1, gm - 9)],
        'e': [(gx0, gm + 9), (gx0, gy1 - 9)],
        'c': [(gx1, gm + 9), (gx1, gy1 - 9)],
    }

    def draw(d):
        for seg in SEGMENTS[ch]:
            (ax, ay), (bx, by) = segs[seg]
            pa, pb = P(ax, ay), P(bx, by)
            d.line((pa, pb), fill=255, width=int(t))
            r = t / 2.0 - 1
            for px, py in (pa, pb):
                d.ellipse((px - r, py - r, px + r, py + r), fill=255)
    return _led_image((w, h), draw)


# --- the door surround model ---------------------------------------------------------

MTL = 'lift_1970s.mtl'


def surround_obj():
    """A brushed-steel architrave round a 64 x 120 doorway, 7 wide, 1.2
    proud, a chamfered inner edge; front +Z, standing on y 0."""
    hw, top = lift.DOOR_W / 2.0, lift.DOOR_H
    wdt, dep = 7.0, 1.2
    boxes = [(-hw - wdt, -hw, 0.0, top + wdt, 0.0, dep), (hw, hw + wdt, 0.0, top + wdt, 0.0, dep),
             (-hw, hw, top, top + wdt, 0.0, dep)]
    v, vt, vn, faces = [], [], [], []
    normals = {'+x': (1, 0, 0), '-x': (-1, 0, 0), '+y': (0, 1, 0), '-y': (0, -1, 0), '+z': (0, 0, 1), '-z': (0, 0, -1)}
    names = list(normals)
    vn = [normals[k] for k in names]
    for (x0, x1, y0, y1, z0, z1) in boxes:
        quads = {
            '+z': [(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)],
            '-z': [(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)],
            '+x': [(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)],
            '-x': [(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)],
            '+y': [(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)],
            '-y': [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)],
        }
        for key, quad in quads.items():
            base = len(v) + 1
            n = names.index(key) + 1
            for (px, py, pz) in quad:
                v.append((px, py, pz))
                if key in ('+z', '-z'):
                    vt.append((px / 48.0, py / 48.0))
                elif key in ('+x', '-x'):
                    vt.append((pz / 48.0, py / 48.0))
                else:
                    vt.append((px / 48.0, pz / 48.0))
            faces.append([(base + i, base + i, n) for i in range(4)])
    lines = ['# A 1970s lift landing: the brushed-steel surround of its doorway.',
             '# Made by tools/make_70s_lift_assets.py (Fio units, Y up, front +Z).',
             '# fio:up=y', 'mtllib ' + MTL, 'o Lift_Surround_70s']
    lines += ['v %.3f %.3f %.3f' % p for p in v]
    lines += ['vt %.4f %.4f' % p for p in vt]
    lines += ['vn %d %d %d' % p for p in vn]
    lines += ['usemtl lift_steel', 's off']
    lines += ['f ' + ' '.join('%d/%d/%d' % c for c in f) for f in faces]
    return '\n'.join(lines) + '\n'


def mtl_text():
    return ('# The 1970s lift (tools/make_70s_lift_assets.py).\n\nnewmtl lift_steel\n'
            'Kd 1.0000 1.0000 1.0000\nKs 0.6000 0.6000 0.6000\nNs 300.0\nPr 0.300\nPm 0.900\n'
            'd 1.0\nmap_Kd 1970s_lift/steel_brushed.png\nillum 2\n')


# --- writing -------------------------------------------------------------------------

def made():
    """``{file name under 1970s_lift/: PIL image}``."""
    out = {'steel_brushed.png': steel_tile(), 'steel_panel.png': steel_panel_tile(),
           'walnut_rich.png': walnut_rich()}
    for labels in LABEL_SETS:
        bg, caps = car_panel(labels)
        out[os.path.basename(lift.car_picture(labels))] = bg
        for lab, (cap, lit) in caps.items():
            out[os.path.basename(lift.car_cap(labels, lab))] = cap
            out[os.path.basename(lift.car_cap(labels, lab, True))] = lit
    for kind in lift.HALL_KINDS:
        bg, caps = hall_station(kind)
        out[os.path.basename(lift.hall_picture(kind))] = bg
        for key, (cap, lit) in caps.items():
            out[os.path.basename(lift.hall_cap(kind, key))] = cap
            out[os.path.basename(lift.hall_cap(kind, key, True))] = lit
    out[os.path.basename(lift.IND_PICTURE)] = hall_indicator()
    out['led_up.png'] = led_arrow(True)
    out['led_down.png'] = led_arrow(False)
    for ch in LED_CHARS:
        out['led_%s.png' % ch] = led_digit(ch)
    return out


def main(keep_loose=False):
    os.makedirs(FOLDER, exist_ok=True)
    images = made()
    for name, image in images.items():
        image.save(os.path.join(FOLDER, name), optimize=True)
        stem = name[:-4]
        if stem in MATERIAL:
            rough, spread, height, detail, parallax, metal = MATERIAL[stem]
            with open(os.path.join(FOLDER, stem + '.mat.json'), 'w') as handle:
                json.dump({'roughness_base': rough, 'roughness_range': spread, 'height_strength': height,
                           'detail': detail, 'parallax': parallax, 'metal': metal}, handle, indent=2)
    subprocess.run([sys.executable, os.path.join(HERE, 'make_material_maps.py'), '--force']
                   + [a for stem in MATERIAL for a in ('--only', '1970s_lift/%s.png' % stem)], check=True)
    data = {}
    for name in sorted(os.listdir(FOLDER)):
        with open(os.path.join(FOLDER, name), 'rb') as handle:
            data[MEMBER_TEX + name] = handle.read()
    data[MEMBER_MODEL + 'Lift_Surround_70s.obj'] = surround_obj().encode('utf-8')
    data[MEMBER_MODEL + MTL] = mtl_text().encode('utf-8')
    make_office_pack.write(data, PACK)
    print('%s: %d members (%d KB)' % (PACK, len(data), os.path.getsize(PACK) // 1024))
    if not keep_loose:
        shutil.rmtree(FOLDER)


if __name__ == '__main__':
    main('--keep-loose' in sys.argv[1:])
