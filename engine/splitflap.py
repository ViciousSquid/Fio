"""Split-flap boards: the ``flapboard`` GUI element (engine.gui_surface).

A board is a grid of cells, each a drum of flaps on a horizontal axle, as
on the departure boards of old airports and stations. Setting the board's
text (``SetGuiText Board,LONDON  14:05``, rows split by ``|`` or a new
line) sends every cell round its drum, one flap at a time and always the
same way, until it reaches its new character: the whole board clatters into
motion together and the letters land one by one.

This module holds what both threads share, all of it pure:

* the drum (:data:`DRUM`) and a board's text as cells (:func:`board_cells`);
* the motion: :func:`schedule` (when each cell starts, how fast it turns,
  how many flaps) and :func:`cell_at` (what a cell shows at a moment: the
  flap falling and how far);
* the flap pictures: :func:`glyph_tile`, a flap's face with its character
  drawn by a stroke font of Fio's own (a monoline sans like the boards'),
  and :func:`atlas`, every character of a board's drum on one texture.

The render thread (engine.gui_surface_gl) draws the cells as quads in the
face's own 3D space, every falling flap a quad turning on its axle; the
logic thread (engine.logic_gui) plays the clatter, as loud as the number of
flaps falling.
"""

from __future__ import annotations

import math
import zlib
from functools import lru_cache

#: The characters on every drum, in the order a cell turns through them.
DRUM = " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,-:/'!?+&"

#: Flaps a second a cell turns at, and the most it may vary from cell to
#: cell (a real board's motors are not matched).
FLIP_RATE = 10.0
RATE_JITTER = 0.08

#: The most a cell waits before it starts turning, seconds.
START_SPREAD = 0.5

#: Of each flap's time, the part it falls for; the rest it settles in, a
#: small bounce off the flap below.
FALL = 0.82

#: Board defaults.
DEFAULT_ROWS = 6
DEFAULT_COLUMNS = 24
DEFAULT_FLAP = [26, 26, 28]
DEFAULT_INK = [238, 238, 232]
DEFAULT_HOUSING = [10, 10, 11]

#: Of a cell, the gap round its flaps (fraction of the cell's width and
#: height).
CELL_GAP = (0.07, 0.06)


def _clean(char):
    char = char.upper()
    return char if char in DRUM else ' '


def board_lines(text):
    """*text*'s rows: split at new lines or ``|``."""
    return str(text or '').replace('\r', '').replace('|', '\n').split('\n')


def board_cells(text, rows, cols, align='left'):
    """*text* laid out on a *rows* x *cols* board: a string of
    ``rows * cols`` drum characters, row by row."""
    out = []
    lines = board_lines(text)
    for row in range(rows):
        line = ''.join(_clean(c) for c in (lines[row] if row < len(lines) else ''))
        line = line[:cols]
        if align == 'center':
            pad = (cols - len(line)) // 2
            line = ' ' * pad + line
        elif align == 'right':
            line = ' ' * (cols - len(line)) + line
        out.append(line.ljust(cols)[:cols])
    return ''.join(out)


def _unit(*key):
    """A number in [0, 1), the same for the same *key*."""
    return (zlib.crc32(repr(key).encode()) & 0xffffff) / float(0x1000000)


def schedule(start, target, seed='', rate=FLIP_RATE, spread=START_SPREAD):
    """How each cell goes from *start* to *target* (equal-length drum
    strings): ``[(delay, rate, flips)]``, one per cell."""
    size = len(DRUM)
    plan = []
    for index, (a, b) in enumerate(zip(start, target)):
        flips = (DRUM.index(b) - DRUM.index(a)) % size
        delay = spread * _unit(seed, index, 'delay')
        cell_rate = rate * (1.0 + RATE_JITTER * (2.0 * _unit(seed, index, 'rate') - 1.0))
        plan.append((delay, cell_rate, flips))
    return plan


def duration(plan):
    """Seconds until the last cell of *plan* has landed and settled."""
    return max((d + f / r for d, r, f in plan if f), default=0.0)


def flap_angle(phase):
    """How far over a falling flap is, in degrees (0 up, 180 down), at
    *phase* (0..1) of its time: it falls under gravity, faster and faster,
    and bounces once off the flap below."""
    if phase < FALL:
        return 180.0 * (phase / FALL) ** 1.7
    t = (phase - FALL) / (1.0 - FALL)
    return 180.0 - 14.0 * math.sin(math.pi * t) * (1.0 - t)


def cell_at(start_char, plan_entry, elapsed):
    """What a cell shows *elapsed* seconds after it was sent on: ``(shown,
    next, phase)`` -- the character it shows, the one coming, and how far
    the falling flap is through its time (None when no flap is falling)."""
    delay, rate, flips = plan_entry
    base = DRUM.index(start_char)
    if flips == 0 or elapsed <= delay:
        return start_char, start_char, None
    turned = (elapsed - delay) * rate
    if turned >= flips:
        return DRUM[(base + flips) % len(DRUM)], DRUM[(base + flips) % len(DRUM)], None
    done = int(turned)
    shown = DRUM[(base + done) % len(DRUM)]
    coming = DRUM[(base + done + 1) % len(DRUM)]
    return shown, coming, turned - done


def shown_now(start, plan, elapsed):
    """The board's characters *elapsed* seconds into *plan* (a falling flap
    counted as not yet fallen): where a new text starts from."""
    return ''.join(cell_at(s, p, elapsed)[0] for s, p in zip(start, plan))


def falling(plan, elapsed):
    """How many cells of *plan* have a flap falling *elapsed* seconds in."""
    return sum(1 for d, r, f in plan if f and d < elapsed < d + f / r)


# ---------------------------------------------------------------------------
# The stroke font
# ---------------------------------------------------------------------------
#
# Each glyph is a list of strokes on a 9 x 14 grid (y down, cap height 14):
# a stroke is a polyline of points, made of straight runs ('L' points),
# arcs (``arc(cx, cy, r, a0, a1)``, degrees, y down: 0 is right, 90 is
# down) and cubic curves (``bez(p0, p1, p2, p3)``). ('dot', x, y) is a dot.

def arc(cx, cy, r, a0, a1, steps=None):
    steps = steps or max(6, int(abs(a1 - a0) / 7.5))
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / steps)),
             cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / steps)))
            for i in range(steps + 1)]


def bez(p0, p1, p2, p3, steps=18):
    out = []
    for i in range(steps + 1):
        t = i / steps
        u = 1 - t
        out.append((u ** 3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t ** 3 * p3[0],
                    u ** 3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t ** 3 * p3[1]))
    return out


def _o(cx=4.5, top=0.0, bottom=14.0, r=4.5):
    """A stadium: the O."""
    return (arc(cx, top + r, r, 180, 360) + arc(cx, bottom - r, r, 0, 180)
            + [(cx - r, top + r)])


GLYPHS = {
    'A': [[(0, 14), (4.5, 0), (9, 14)], [(1.55, 9.6), (7.45, 9.6)]],
    'B': [[(0, 6.6), (0, 0), (5.2, 0)] + arc(5.2, 3.3, 3.3, 270, 450) + [(0, 6.6), (5.6, 6.6)]
          + arc(5.6, 10.3, 3.7, 270, 450) + [(0, 14), (0, 6.6)]],
    'C': [arc(4.5, 4.5, 4.5, 330, 180) + arc(4.5, 9.5, 4.5, 180, 30)],
    'D': [[(0, 0), (4.5, 0)] + arc(4.5, 4.5, 4.5, 270, 360) + arc(4.5, 9.5, 4.5, 0, 90)
          + [(0, 14), (0, 0)]],
    'E': [[(8.6, 0), (0, 0), (0, 14), (8.6, 14)], [(0, 6.8), (7.2, 6.8)]],
    'F': [[(8.6, 0), (0, 0), (0, 14)], [(0, 6.8), (7.2, 6.8)]],
    'G': [arc(4.5, 4.5, 4.5, 330, 180) + arc(4.5, 9.5, 4.5, 180, 0) + [(9, 7.6), (5.2, 7.6)]],
    'H': [[(0, 0), (0, 14)], [(9, 0), (9, 14)], [(0, 6.8), (9, 6.8)]],
    'I': [[(4.5, 0), (4.5, 14)]],
    'J': [[(8.4, 0), (8.4, 9.9)] + arc(4.4, 9.9, 4.0, 0, 180)],
    'K': [[(0, 0), (0, 14)], [(8.8, 0), (0, 9.2)], [(3.0, 6.3), (9, 14)]],
    'L': [[(0, 0), (0, 14), (8.6, 14)]],
    'M': [[(0, 14), (0, 0), (4.5, 8.8), (9, 0), (9, 14)]],
    'N': [[(0, 14), (0, 0), (9, 14), (9, 0)]],
    'O': [_o()],
    'P': [[(0, 14), (0, 0), (5.0, 0)] + arc(5.0, 3.7, 3.7, 270, 450) + [(0, 7.4)]],
    'Q': [_o(), [(5.6, 10.2), (9.4, 14.4)]],
    'R': [[(0, 14), (0, 0), (5.0, 0)] + arc(5.0, 3.7, 3.7, 270, 450) + [(0, 7.4)],
          [(4.6, 7.4), (9, 14)]],
    'S': [bez((8.4, 2.4), (7.4, 0.2), (1.0, -0.6), (0.6, 3.6))
          + bez((0.6, 3.6), (0.4, 7.0), (8.6, 6.2), (8.6, 10.2))[1:]
          + bez((8.6, 10.2), (8.6, 14.8), (1.2, 14.6), (0.2, 11.5))[1:]],
    'T': [[(0, 0), (9, 0)], [(4.5, 0), (4.5, 14)]],
    'U': [[(0, 0), (0, 9.5)] + arc(4.5, 9.5, 4.5, 180, 0, 24) + [(9, 0)]],
    'V': [[(0, 0), (4.5, 14), (9, 0)]],
    'W': [[(0, 0), (2.2, 14), (4.5, 3.6), (6.8, 14), (9, 0)]],
    'X': [[(0, 0), (9, 14)], [(9, 0), (0, 14)]],
    'Y': [[(0, 0), (4.5, 7.2), (9, 0)], [(4.5, 7.2), (4.5, 14)]],
    'Z': [[(0.4, 0), (9, 0), (0, 14), (9, 14)]],
    '0': [_o(4.5, 0, 14, 4.3)],
    '1': [[(1.4, 3.0), (5.6, 0), (5.6, 14)]],
    '2': [bez((0.3, 3.6), (0.8, -0.6), (8.8, -0.8), (8.6, 4.2))
          + bez((8.6, 4.2), (8.4, 7.2), (2.0, 9.6), (0, 14))[1:] + [(9, 14)]],
    '3': [[(0.6, 0), (8.4, 0), (3.8, 5.6)]
          + bez((3.8, 5.6), (9.6, 5.2), (9.8, 14.2), (4.5, 14.0))[1:]
          + bez((4.5, 14.0), (2.2, 14.0), (0.8, 12.9), (0.2, 11.4))[1:]],
    '4': [[(6.6, 14), (6.6, 0), (0, 10.0), (9, 10.0)]],
    '5': [[(8.4, 0), (1.0, 0), (0.5, 6.6)]
          + bez((0.5, 6.6), (2.2, 5.2), (9.2, 4.6), (9.0, 9.7))[1:]
          + bez((9.0, 9.7), (8.8, 14.6), (1.4, 14.8), (0.2, 11.6))[1:]],
    '6': [arc(4.5, 9.6, 4.4, 0, 360), bez((0.1, 9.6), (-0.2, 3.0), (3.2, -0.4), (7.8, 0.8))],
    '7': [[(0, 0), (9, 0), (3.0, 14)]],
    '8': [arc(4.5, 3.55, 3.55, 0, 360), arc(4.5, 10.1, 3.9, 0, 360)],
    '9': [arc(4.5, 4.4, 4.4, 0, 360), bez((8.9, 4.4), (9.2, 11.0), (5.8, 14.4), (1.2, 13.2))],
    '.': [('dot', 4.5, 13.0)],
    ',': [('dot', 4.5, 13.0), [(4.9, 13.2), (3.8, 16.0)]],
    '-': [[(1.6, 7.6), (7.4, 7.6)]],
    ':': [('dot', 4.5, 4.6), ('dot', 4.5, 13.0)],
    '/': [[(8.2, 0), (0.8, 14)]],
    "'": [[(4.5, 0), (4.5, 3.6)]],
    '!': [[(4.5, 0), (4.5, 9.4)], ('dot', 4.5, 13.0)],
    '?': [bez((0.4, 3.6), (0.4, -0.4), (8.6, -0.8), (8.6, 3.6))
          + bez((8.6, 3.6), (8.6, 6.4), (4.5, 6.2), (4.5, 9.4))[1:], ('dot', 4.5, 13.0)],
    '+': [[(4.5, 3.6), (4.5, 11.4)], [(0.6, 7.5), (8.4, 7.5)]],
    '&': [bez((8.8, 14), (4.0, 8.6), (0.8, 6.2), (1.6, 2.6))
          + bez((1.6, 2.6), (2.4, -0.8), (7.2, -0.6), (7.0, 2.8))[1:]
          + bez((7.0, 2.8), (6.8, 5.6), (0, 7.4), (0.2, 10.6))[1:]
          + bez((0.2, 10.6), (0.4, 15.2), (6.8, 14.8), (8.8, 9.2))[1:]],
}

#: Stroke width, in glyph units (cap height 14).
STROKE = 1.55


def _draw_glyph(draw, char, x0, y0, scale, colour):
    width = max(1.0, STROKE * scale)
    radius = width / 2.0
    for stroke in GLYPHS.get(char, ()):
        if isinstance(stroke, tuple) and stroke and stroke[0] == 'dot':
            _, x, y = stroke
            cx, cy = x0 + x * scale, y0 + y * scale
            r = radius * 1.15
            draw.ellipse((cx - r, cy - r, cx + r, cy + r), fill=colour)
            continue
        points = [(x0 + x * scale, y0 + y * scale) for x, y in stroke]
        draw.line(points, fill=colour, width=int(round(width)), joint='curve')
        for cx, cy in (points[0], points[-1]):
            draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=colour)


#: A flap tile's size in pixels (width, height): the face of one cell's
#: flaps, both halves.
TILE = (72, 112)


@lru_cache(maxsize=64)
def glyph_tile(char, flap=tuple(DEFAULT_FLAP), ink=tuple(DEFAULT_INK), size=TILE):
    """One cell's flaps showing *char*, as an RGBA PIL image of *size*:
    the top flap above, the bottom flap below, the split between them, the
    axle's ends showing at the sides; transparent round the flaps."""
    from PIL import Image, ImageDraw, ImageFilter
    ss = 4
    w, h = size[0] * ss, size[1] * ss
    image = Image.new('RGBA', (w, h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    corner = int(w * 0.07)
    split = int(h * 0.012) or 1
    mid = h // 2
    top_col = tuple(min(255, int(c * 1.10 + 3)) for c in flap)
    bottom_col = tuple(int(c * 0.86) for c in flap)
    draw.rounded_rectangle((0, 0, w - 1, mid - split), corner, fill=top_col + (255,))
    draw.rounded_rectangle((0, mid + split, w - 1, h - 1), corner, fill=bottom_col + (255,))
    # Shading down each flap: a little light along the top flap's top, a
    # little shade under the split.
    shade = Image.new('L', (1, h))
    for y in range(h):
        if y < mid:
            value = 128 + int(26 * (1.0 - y / mid) ** 2)
        else:
            value = 128 - int(30 * (1.0 - (y - mid) / (h - mid)) ** 3)
        shade.putpixel((0, y), max(0, min(255, value)))
    shade = shade.resize((w, h))
    r, g, b, a = image.split()
    from PIL import ImageChops
    lit = Image.merge('RGB', (r, g, b))
    lit = ImageChops.add(ImageChops.multiply(lit, Image.merge('RGB', (shade,) * 3)),
                         ImageChops.multiply(lit, Image.merge('RGB', (shade,) * 3)))
    image = Image.merge('RGBA', (*lit.split(), a))
    draw = ImageDraw.Draw(image)
    # The character: cap height about two thirds of the cell.
    scale = h * 0.62 / 14.0
    gx = (w - 9.0 * scale) / 2.0
    gy = (h - 14.0 * scale) / 2.0
    _draw_glyph(draw, char, gx, gy, scale, tuple(ink) + (255,))
    # The split line over the character, and the axle's ends at the sides.
    draw.rectangle((0, mid - split, w - 1, mid + split), fill=(0, 0, 0, 0))
    axle = int(h * 0.05)
    tab = int(w * 0.06)
    for x0 in (0, w - tab):
        draw.rectangle((x0, mid - axle, x0 + tab, mid + axle), fill=(6, 6, 7, 255))
    image = image.resize(size, Image.LANCZOS)
    return image.filter(ImageFilter.UnsharpMask(radius=0.6, percent=40, threshold=0))


#: Clear pixels round each tile in the atlas, so a mipmap does not bleed
#: one character into the next.
ATLAS_PAD = 4


def atlas(flap=tuple(DEFAULT_FLAP), ink=tuple(DEFAULT_INK), size=TILE):
    """Every drum character's tile in one RGBA image, in :data:`DRUM` order,
    each in a slot :data:`ATLAS_PAD` wider all round (:func:`atlas_uv`)."""
    from PIL import Image
    sw, sh = size[0] + 2 * ATLAS_PAD, size[1] + 2 * ATLAS_PAD
    image = Image.new('RGBA', (sw * len(DRUM), sh), (0, 0, 0, 0))
    for index, char in enumerate(DRUM):
        image.paste(glyph_tile(char, tuple(flap), tuple(ink), size),
                    (index * sw + ATLAS_PAD, ATLAS_PAD))
    return image


def atlas_uv(char, size=TILE):
    """``(u0, v0, u1, v1)``: where *char*'s tile is in :func:`atlas`."""
    sw, sh = size[0] + 2 * ATLAS_PAD, size[1] + 2 * ATLAS_PAD
    width = float(sw * len(DRUM))
    index = DRUM.index(char) if char in DRUM else 0
    return ((index * sw + ATLAS_PAD) / width, ATLAS_PAD / sh,
            (index * sw + ATLAS_PAD + size[0]) / width, (ATLAS_PAD + size[1]) / sh)


def element_values(element):
    """``(rows, cols, align, flap, ink, housing, rate)`` of a flapboard
    element, with the defaults filled in."""
    def num(key, default, low, high):
        try:
            value = int(element.get(key, default))
        except (TypeError, ValueError):
            value = default
        return max(low, min(high, value))

    def colour(key, default):
        value = element.get(key)
        if isinstance(value, (list, tuple)) and len(value) >= 3:
            return tuple(int(max(0, min(255, c))) for c in value[:3])
        return tuple(default)

    try:
        rate = float(element.get('flip_rate', FLIP_RATE))
    except (TypeError, ValueError):
        rate = FLIP_RATE
    align = str(element.get('align', 'left') or 'left').lower()
    return (num('rows', DEFAULT_ROWS, 1, 32), num('cols', DEFAULT_COLUMNS, 1, 96),
            align if align in ('left', 'center', 'right') else 'left',
            colour('flap_colour', DEFAULT_FLAP), colour('ink', DEFAULT_INK),
            colour('housing', DEFAULT_HOUSING), max(2.0, min(60.0, rate)))


def cell_rects(rect, rows, cols):
    """Each cell's flap rectangle ``(x, y, w, h)`` inside *rect* (x, y, w,
    h), row by row: the grid with :data:`CELL_GAP` round each cell."""
    x, y, w, h = rect
    cw, ch = w / cols, h / rows
    gx, gy = cw * CELL_GAP[0], ch * CELL_GAP[1]
    return [(x + c * cw + gx, y + r * ch + gy, cw - 2 * gx, ch - 2 * gy)
            for r in range(rows) for c in range(cols)]


class BoardMotion:
    """One board's motion, kept by whichever thread watches it: the text
    it is going to, where it started from, and when."""

    __slots__ = ('target', 'start', 'plan', 'since', 'size')

    def __init__(self, cells, now):
        self.target = cells
        self.start = cells
        self.plan = [(0.0, FLIP_RATE, 0)] * len(cells)
        self.since = now
        self.size = len(cells)

    def update(self, cells, now, rate=FLIP_RATE, seed=''):
        """The board is now to show *cells*: set off from what it shows."""
        if cells == self.target:
            return False
        if len(cells) != self.size:
            self.__init__(cells, now)
            return False
        start = shown_now(self.start, self.plan, now - self.since)
        self.start = start
        self.target = cells
        self.plan = schedule(start, cells, seed=(seed, cells), rate=rate)
        self.since = now
        return True

    def cells(self, now):
        """``[(shown, next, phase)]`` for each cell at *now*."""
        elapsed = now - self.since
        return [cell_at(s, p, elapsed) for s, p in zip(self.start, self.plan)]

    def falling(self, now):
        return falling(self.plan, now - self.since)
