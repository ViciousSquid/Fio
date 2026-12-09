"""Build ``assets/models/tape_reel_rack.obj``: a tape library rack full of reels.

An open shelving rack in aluminium extrusion -- four corner uprights and a
middle pair, a front and back rail and a perforated steel deck at each of
four shelves, levelling feet -- with tape reels standing on edge along every
shelf. The reels are the size and colours of the bundled ones
(``tape_reel_cream.glb``, ``tape_reel_orange.glb``, ``tape_reel_blue.glb``:
40 across, 9.35 thick): most are cream, the occasional one orange or blue,
a few lean against their neighbours and here and there one is out. Which
reel is where is fixed, so the model is the same each time it is built.

Y-up, Fio units, front +Z, the feet on y = 0; about 182 wide, 52 deep and
200 high, the height of the bundled tall mainframe. Shares the office pack
with the reels (``assets/models_office.fiopak``).

    python tools/make_reel_rack.py [OUT_DIR]
    (default: into assets/models_office.fiopak; with OUT_DIR, loose files there)
"""

from __future__ import annotations

import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from make_ibm360_console import Frame, Mesh, WORLD, _lit  # noqa: E402

NAME = 'tape_reel_rack'

MTL = '''# Tape library rack -- Fio / Wavefront materials
newmtl aluminium
Ka 0.18 0.18 0.18
Kd 0.72 0.74 0.75
Ks 0.55 0.55 0.55
Pr 0.35
Pm 0.90
newmtl aluminium_slot
Ka 0.05 0.05 0.05
Kd 0.30 0.31 0.32
Pr 0.50
Pm 0.70
newmtl shelf
Ka 0.17 0.17 0.17
Kd 0.80 0.81 0.80
Ks 0.20 0.20 0.20
Pr 0.55
newmtl perforation
Ka 0.02 0.02 0.02
Kd 0.12 0.12 0.13
Pr 0.80
newmtl foot
Ka 0.01 0.01 0.01
Kd 0.08 0.08 0.08
Pr 0.85
newmtl steel
Ka 0.12 0.12 0.12
Kd 0.55 0.56 0.57
Ks 0.50 0.50 0.50
Pr 0.40
Pm 0.90
newmtl reel_cream
Ka 0.19 0.18 0.16
Kd 0.941 0.910 0.812
Pr 0.45
newmtl reel_cream_dark
Ka 0.17 0.16 0.14
Kd 0.859 0.820 0.698
Pr 0.45
newmtl reel_orange
Ka 0.18 0.05 0.01
Kd 0.878 0.251 0.055
Pr 0.45
newmtl reel_orange_light
Ka 0.18 0.07 0.02
Kd 0.910 0.369 0.122
Pr 0.45
newmtl reel_blue
Ka 0.02 0.06 0.11
Kd 0.102 0.278 0.549
Pr 0.45
newmtl reel_blue_light
Ka 0.04 0.07 0.12
Kd 0.200 0.361 0.580
Pr 0.45
newmtl reel_hub
Ka 0.08 0.09 0.09
Kd 0.420 0.451 0.459
Ks 0.40 0.40 0.40
Pr 0.32
Pm 0.45
newmtl tape
Ka 0.01 0.01 0.01
Kd 0.075 0.086 0.090
Ks 0.30 0.30 0.30
Pr 0.45
'''

WIDTH, DEPTH, HEIGHT = 182.0, 52.0, 200.0
POST = 4.0                       # extrusion section
SHELVES = (5.0, 52.0, 99.0, 146.0)
DECK = 1.2                       # deck thickness
TOP = HEIGHT - POST
REEL_RADIUS, REEL_WIDTH = 20.0, 9.35
REEL_PITCH = 10.3
#: (flange, flange accent, label) for each reel colour, as the bundled reels.
REEL_COLOURS = {'cream': ('reel_cream', 'reel_cream_dark', 'reel_orange'),
                'orange': ('reel_orange', 'reel_orange_light', 'reel_cream'),
                'blue': ('reel_blue', 'reel_blue_light', 'reel_cream')}


def extrusion(m, lo, hi):
    """An aluminium extrusion with a dark T-slot down each long face."""
    m.box('aluminium', lo, hi, back=True)
    sizes = [hi[i] - lo[i] for i in range(3)]
    axis = sizes.index(max(sizes))
    mid = [(lo[i] + hi[i]) / 2.0 for i in range(3)]
    for k in range(3):
        if k == axis:
            continue
        for side in (lo[k], hi[k]):
            a, b = list(lo), list(hi)
            a[axis] += 0.4
            b[axis] -= 0.4
            other = 3 - axis - k
            a[other], b[other] = mid[other] - 0.35, mid[other] + 0.35
            out = -0.08 if side == lo[k] else 0.08
            a[k], b[k] = (side + out, side) if out < 0 else (side, side + out)
            m.box('aluminium_slot', tuple(a), tuple(b), back=True)


def frame(m):
    m.part('Rack frame')
    x0, x1 = -WIDTH / 2.0, WIDTH / 2.0
    z0, z1 = -DEPTH / 2.0, DEPTH / 2.0
    for x in (x0, -POST / 2.0, x1 - POST):
        for z in (z0, z1 - POST):
            extrusion(m, (x, 3.0, z), (x + POST, HEIGHT, z + POST))
    for y in SHELVES + (TOP,):
        for z in (z0, z1 - POST):
            extrusion(m, (x0 + POST, y, z), (x1 - POST, y + 3.0, z + POST))
        for x in (x0, x1 - POST):
            extrusion(m, (x, y, z0 + POST), (x + POST, y + 3.0, z1 - POST))
    m.part('Levelling feet')
    for x in (x0 + POST / 2.0, 0.0, x1 - POST / 2.0):
        for z in (z0 + POST / 2.0, z1 - POST / 2.0):
            base = Frame((x, 0.0, z), (1, 0, 0), (0, 0, 1), (0, -1, 0))
            m.cylinder('foot', base, 2.6, -1.0, 0.0, sides=12, back=True)
            m.cylinder('steel', base, 0.7, -3.0, -1.0, sides=8, back=True)


def deck(m, y):
    """A shelf deck: a steel plate on the rails, its front lip perforated."""
    x0, x1 = -WIDTH / 2.0 + POST, WIDTH / 2.0 - POST
    z0, z1 = -DEPTH / 2.0 + POST, DEPTH / 2.0 - POST
    top = y + 3.0
    m.box('shelf', (x0, top, z0), (x1, top + DECK, z1), back=True)
    # The front lip, standing 4 high with a row of square holes.
    m.box('shelf', (x0, top, z1), (x1, top + 4.0, z1 + 0.6), back=True)
    x = x0 + 1.6
    while x < x1 - 1.6:
        if abs(x) > POST / 2.0 + 0.8:
            m.box('perforation', (x - 0.45, top + 1.6, z1 + 0.6), (x + 0.45, top + 2.5, z1 + 0.66),
                  back=True)
        x += 2.4


def reel(m, centre, colour, lean=0.0):
    """A reel standing on edge, its hub along x, leaning by *lean* degrees."""
    flange, accent, label = REEL_COLOURS[colour]
    cx, cy, cz = centre
    t = math.radians(lean)
    # Local z is the hub axis (world x, tipped by the lean), y up the reel.
    axis = (math.cos(t), math.sin(t), 0.0)
    up = (-math.sin(t), math.cos(t), 0.0)
    f = Frame(centre, (0.0, 0.0, 1.0), up, axis)
    half = REEL_WIDTH / 2.0
    for side in (-1.0, 1.0):
        inner, outer = side * (half - 0.9), side * half
        m.cylinder(flange, f, REEL_RADIUS, min(inner, outer), max(inner, outer), sides=28,
                   back=True)
        face = outer + side * 0.06
        # Three windows: the dark tape pack showing through the flange.
        for k in range(3):
            a0 = 2.0 * math.pi * k / 3 + 0.35
            for a, b in ((a0, a0 + 0.42), (a0 + 0.42, a0 + 0.84)):
                pts = [(r * math.cos(x), r * math.sin(x)) for r, x in
                       ((7.5, a), (17.0, a), (17.0, b), (7.5, b))]
                c0, c1 = (outer, face) if side > 0 else (face, outer)
                points = [f.point(px, py, c) for c in (c0, c1) for px, py in pts]
                m.solid('tape', points, [(0, 1, 2, 3), (4, 5, 6, 7), (0, 1, 5, 4),
                                         (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)])
        # The accent ring round the hub, and on one side the write ring label.
        lo, hi = (outer, face) if side > 0 else (face, outer)
        m.cylinder(accent, f, 6.6, lo, hi, sides=20, back=True)
    m.box(label, (-1.6, 7.6, half), (1.6, 10.2, half + 0.1), f, back=True)
    # The tape pack between the flanges, the hub and its bore.
    pack = 12.0 + 5.5 * _lit(centre, 'pack')
    m.cylinder('tape', f, pack, -(half - 0.9), half - 0.9, sides=24, back=True)
    m.cylinder('reel_hub', f, 5.0, -half - 0.05, half + 0.05, sides=16, back=True)
    m.cylinder('tape', f, 1.9, -half - 0.12, half + 0.12, sides=12, back=True)


def shelf_reels(m, y, shelf):
    """A shelf of reels: standing in a row each side of the middle posts."""
    top = y + 3.0 + DECK
    z = 0.0
    for x0, x1 in ((-WIDTH / 2.0 + POST + 1.5, -POST / 2.0 - 1.5),
                   (POST / 2.0 + 1.5, WIDTH / 2.0 - POST - 1.5)):
        count = int((x1 - x0) // REEL_PITCH)
        start = x0 + ((x1 - x0) - count * REEL_PITCH) / 2.0 + REEL_PITCH / 2.0
        for i in range(count):
            key = (shelf, x0, i)
            if _lit(key, 'gap') < 0.07:
                continue
            pick = _lit(key, 'colour')
            colour = 'orange' if pick < 0.06 else 'blue' if pick < 0.11 else 'cream'
            lean = 0.0
            # The reel after a gap leans into it.
            if i and _lit((shelf, x0, i - 1), 'gap') < 0.07:
                lean = 7.0
            x = start + i * REEL_PITCH
            reel(m, (x - (1.6 if lean else 0.0), top + REEL_RADIUS + (0.4 if lean else 0.0),
                     z + (_lit(key, 'z') - 0.5) * 3.0), colour, lean)


def build_mesh():
    m = Mesh()
    frame(m)
    m.part('Shelf decks')
    for y in SHELVES:
        deck(m, y)
    m.part('Tape reels')
    for n, y in enumerate(SHELVES):
        shelf_reels(m, y, n)
    return m


def build(out=None):
    text = build_mesh().text(NAME, 'Tape library rack -- built by tools/make_reel_rack.py',
                             mirror=False)
    files = {NAME + '.obj': text, NAME + '.mtl': MTL}
    if out is None:
        import make_office_pack
        make_office_pack.update({make_office_pack.member(name): body.encode('utf-8')
                                 for name, body in files.items()})
    else:
        os.makedirs(out, exist_ok=True)
        for name, body in files.items():
            with open(os.path.join(out, name), 'w', newline='\n') as handle:
                handle.write(body)
    print(f'{NAME}: {text.count(chr(10) + "v ")} vertices, {text.count(chr(10) + "f ")} faces')


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
