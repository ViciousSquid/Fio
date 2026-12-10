#!/usr/bin/env python3
"""The halls of the 1970s office building: a message hall four thousand
units deep, full of terminals, and beyond it a control hall three storeys
high, half cut into the mountain the building stands against.

    import office_1970s_halls
    brushes = office_1970s_halls.build(things, origin)

*things* is a :class:`make_office_floor.Things`; models, physics props and
light volumes go through it, and the brushes come back as a list. *origin*
``(x, y, z)`` is the middle of the entrance wall's outer face at floor level
(y the floor's top). The halls run from it toward +z: x within origin +-700,
z from origin to origin + 6000.

* The **message hall** (z 24..4020, ceiling 400): square columns on a 320
  grid, rows of steel desks each with its green-screen terminal, filing
  banks, card indexes, black enamel pendants on long rods and phone lines
  strung from the ceiling to the desks. Galleries run round it at the
  mezzanine (y 192): glass-fronted section offices on the east, open
  terminal desks under the windows on the west. Tall steel windows high in
  both long walls let the afternoon sun in across the columns. The far end
  is a round vault door, sealed, under a glazed lantern.
* The **security checkpoint** under the entrance gallery: turnstiles with
  pass readers, a guard's room with its monitors, the cloakroom.
* The **control hall** (z 4060..5976, ceiling 640): tiers of consoles facing
  back-lit wall displays -- the routing map of the world with its glowing
  nodes and a few red circles nobody mentions, traffic charts, a master
  schedule counting down, a bank of world clocks -- on a steel frame before
  the bare rock. A clerestory high in the west wall, a slot in the east wall
  onto the monorail's cavern, galleries, a catwalk, I-beams overhead.
* The **supervisor's office** on the control hall's gallery, through the
  wall from the message hall's west gallery: glass on two sides over the
  whole hall, a high-backed chair facing it, a desk with a bank of phones.

Entrances, both centred on origin x and DOOR_W wide: the ground doorway
(DOOR_H high) and the mezzanine doorway above it, its sill at MEZZANINE.
Keep both clear in the wall at origin z: this module leaves them open.

Terminals take their screens from tools/office_emails.py (indices from
TERMINAL_BASE). Chairs on castors are physics props. Model names, picture
names and every texture are in assets/1970s.fiopak (tools/make_70s_models.py,
tools/halls_pictures.py).
"""
from __future__ import annotations

import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)
import make_office_floor as rooms  # noqa: E402

try:
    import office_emails
except ImportError:      # the terminal screens are optional
    office_emails = None

# --- the envelope -------------------------------------------------------------

HALF_W = 700.0              # outer half width
IN_X = 676.0                # inner half width (walls 24 thick)
WALL = 24.0
DEPTH = 6000.0
DOOR_W, DOOR_H = 160.0, 140.0
MEZZANINE = 192.0           # gallery floor top
MEZZ_DOOR_H = 140.0
SLAB = 20.0                 # gallery slab thickness

DEEP_Z0, DEEP_Z1 = WALL, 4020.0
DIVIDE_Z1 = 4060.0
CTRL_Z0, CTRL_Z1 = DIVIDE_Z1, DEPTH - WALL
DEEP_CEIL, CTRL_CEIL = 400.0, 640.0
ROOF = 24.0

#: Column grid of the message hall: rows at COL_Z0 + k * BAY.
BAY = 320.0
COL_Z0 = 200.0
COL_ROWS = 12
COL = 48.0
INNER_X = 256.0             # the nave's columns
GAL_X = 456.0               # the galleries' edges
GAL_COL_X = 476.0           # the galleries' columns

#: The control hall: interior x CTRL_X0..CTRL_X1 (the cavern east of it).
CTRL_X0, CTRL_X1 = -IN_X, 520.0
CAVERN_X0 = 544.0
CTRL_GAL_W, CTRL_GAL_E = -456.0, 300.0      # the galleries' edges
CTRL_COLS_Z = [4380.0 + BAY * k for k in range(5)]

#: The supervisor's office: over the control hall's west gallery.
OFFICE = (-676.0, -316.0, CTRL_Z0, 4340.0)
OFFICE_CEIL = MEZZANINE + 150.0

#: Windows in the message hall's long walls (y) and the lantern over the
#: vault end; the control hall's clerestory.
WIN_Y0, WIN_Y1 = 212.0, 388.0
CLERESTORY_Y0, CLERESTORY_Y1 = 470.0, 620.0

TERMINAL_BASE = 10000
DESK_TOP = 41.1
PREFIX = 'Halls/'
T = '1970s/'

#: The HD look the halls are designed under: the afternoon sun low in the
#: west-south-west, through the windows across the columns. A map that
#: uses the halls puts these on its PlayerStart (with the city panorama).
SUN = {'hd_sky': 'panorama', 'hd_sun': True, 'hd_sun_azimuth': 252.0, 'hd_sun_elevation': 27.0,
       'hd_sun_intensity': 4.2, 'hd_sun_color': [255, 226, 186]}

GLASS = {'shader': 'Glass', 'glass_color': [0.90, 0.95, 0.96], 'glass_opacity': 0.06,
         'glass_distortion': 0.03, 'glass_refraction': 1.04, 'glass_roughness': 0.0,
         'glass_fresnel': 0.3}
SCREEN_GLASS = dict(GLASS, glass_opacity=0.04)
CLIP = 'tools/clip.jpg'


def tex(name):
    """A texture path: a bare name is a 1970s pack picture."""
    return name if '/' in name or '.' in name else T + name + '.png'


class Kit:
    """Brushes and things in the halls' own coordinates (x from the
    entrance's middle, y from the floor, z into the halls)."""

    def __init__(self, things, origin):
        self.things = things
        self.ox, self.oy, self.oz = (float(v) for v in origin)
        self.brushes = []
        self.names = set()
        self.terminals = 0
        self.counts = {}

    def _name(self, name):
        name = PREFIX + name
        if name in self.names:
            raise ValueError('duplicate name ' + name)
        self.names.add(name)
        return name

    def w(self, p):
        return (self.ox + p[0], self.oy + p[1], self.oz + p[2])

    def box(self, name, lo, hi, texture, per=64.0, **extra):
        """A box *lo*..*hi*: *texture* a name for every face or a dict of
        faces (the rest the dict's ``'*'`` entry), tiled *per* units."""
        lo, hi = [min(a, b) for a, b in zip(lo, hi)], [max(a, b) for a, b in zip(lo, hi)]
        if isinstance(texture, dict):
            rest = tex(texture.get('*', 'caulk.jpg'))
            faces = {f: tex(texture.get(f, rest)) for f in rooms.FACES}
        else:
            faces = tex(texture)
        b = rooms.brush(self._name(name), self.w(lo), self.w(hi), faces,
                        uv_scale=rooms.box_tiling(lo, hi, per), **extra)
        self.brushes.append(b)
        return b

    def face(self, name, lo, hi, face, picture, back='steel_dark', scale=(1.0, 1.0), **extra):
        """A thin box showing *picture* once on *face*."""
        b = self.box(name, lo, hi, {'*': back, face: picture}, 16.0, **extra)
        b['uv_scale'][face] = list(scale)
        return b

    def clip(self, name, lo, hi):
        return self.box(name, lo, hi, CLIP)

    def glass(self, name, lo, hi, props=GLASS):
        return self.box(name, lo, hi, 'default.png', 64.0, **props)

    def glow(self, name, lo, hi, colour, intensity):
        return self.box(name, lo, hi, 'default.png', 64.0, shader='Glow', colour=list(colour),
                        glow_intensity=intensity)

    def model(self, name, path, x, y, z, yaw=0.0, **props):
        self.counts[path] = self.counts.get(path, 0) + 1
        return self.things.model(self._name(name), T + path,
                                 self.ox + x, self.oz + z, yaw=yaw, y=self.oy + y, **props)

    def plant(self, name, path, x, y, z, yaw=0.0):
        self.counts[path] = self.counts.get(path, 0) + 1
        return self.things.model(self._name(name), 'plants/' + path, self.ox + x, self.oz + z,
                                 yaw=yaw, y=self.oy + y)

    def fixed(self, name, path, x, y, z, yaw=0.0, **props):
        """A model nothing collides with: hanging fittings, things on walls."""
        return self.model(name, path, x, y, z, yaw, no_collision=True, **props)

    def chair(self, name, path, x, y, z, yaw=0.0, mass=12.0):
        """A chair on castors: a physics prop."""
        self.counts[path] = self.counts.get(path, 0) + 1
        return self.things.physics_model(self._name(name), T + path, self.ox + x, self.oz + z,
                                         yaw=yaw, y=self.oy + y, mass=mass)

    def terminal(self, name, x, y, z, yaw=180.0):
        props = {}
        if office_emails is not None:
            props = office_emails.terminal_props(TERMINAL_BASE + self.terminals)
        self.terminals += 1
        return self.model(name, 'Terminal_70s.obj', x, y, z, yaw, **props)

    def volume(self, name, lo, hi, intensity, colour, source, falloff='flat'):
        lo, hi = self.w(lo), self.w(hi)
        self.things.volume(self._name(name), lo, hi, intensity, colour, source=self.w(source))
        self.things.out[-1]['properties']['falloff'] = falloff


# --- walls ----------------------------------------------------------------------

#: The two-tone wall: a dark kick, the dado (its colour per hall), a steel
#: rail on it, pale plaster above.
KICK, DADO = 10.0, 92.0


def _spans(a0, a1, gaps):
    """The parts of a0..a1 outside the *gaps* (sorted (lo, hi) pairs)."""
    out, a = [], a0
    for g0, g1 in sorted(gaps):
        if g1 <= a or g0 >= a1:
            continue
        if g0 > a:
            out.append((a, g0))
        a = max(a, g1)
    if a < a1:
        out.append((a, a1))
    return out


def lining(k, name, axis, plane, sign, a0, a1, y0=0.0, gaps=(), dado='dado_orange', vents=True,
           parts=('Kick', 'Dado', 'Rail')):
    """Kick, dado and rail along a wall face: the face is at *plane* on
    *axis* ('x': a wall along x at z = plane; 'z': along z at x = plane),
    facing *sign*; from a0 to a1 along it, skipping *gaps*; on a floor at
    *y0*. Louvred vents are let into the dado every few metres."""
    for j, (s0, s1) in enumerate(_spans(a0, a1, gaps)):
        for part, (ya, yb, proud, t, per) in (('Kick', (0.0, KICK, 1.5, 'kick_dark', 32.0)),
                                              ('Dado', (KICK, DADO, 0.8, dado, 64.0)),
                                              ('Rail', (DADO, DADO + 3.0, 2.0, 'steel_dark', 16.0))):
            if part not in parts:
                continue
            f0, f1 = sorted((plane, plane + sign * proud))
            if axis == 'x':
                lo, hi = (s0, y0 + ya, f0), (s1, y0 + yb, f1)
            else:
                lo, hi = (f0, y0 + ya, s0), (f1, y0 + yb, s1)
            k.box('%s_%s%d' % (name, part, j), lo, hi, t, per)
        if not vents or 'Dado' not in parts:
            continue
        n = int((s1 - s0) // 230.0)
        for v in range(n):
            c = s0 + (v + 0.5) * (s1 - s0) / n
            f0, f1 = sorted((plane + sign * 0.8, plane + sign * 1.3))
            face = {('x', 1): 'north', ('x', -1): 'south', ('z', 1): 'east', ('z', -1): 'west'}[(axis, sign)]
            if axis == 'x':
                lo, hi = (c - 18.0, y0 + 30.0, f0), (c + 18.0, y0 + 48.0, f1)
            else:
                lo, hi = (f0, y0 + 30.0, c - 18.0), (f1, y0 + 48.0, c + 18.0)
            k.face('%s_Vent%d_%d' % (name, j, v), lo, hi, face, 'vent_louvre', back='cream_enamel')


def column(k, name, x, z, y0, y1, half=COL / 2.0, dado='dado_orange', base=True, capital=True):
    """A square column: plaster on a dark plinth with its dado band, a
    moulded steel capital under the beam."""
    k.box(name, (x - half, y0, z - half), (x + half, y1, z + half), 'plaster_pale', 128.0)
    if base:
        k.box(name + '_Plinth', (x - half - 2.5, y0, z - half - 2.5), (x + half + 2.5, y0 + KICK, z + half + 2.5),
              'kick_dark', 32.0)
        k.box(name + '_Dado', (x - half - 1.0, y0 + KICK, z - half - 1.0), (x + half + 1.0, y0 + DADO, z + half + 1.0),
              dado, 64.0)
        k.box(name + '_Rail', (x - half - 1.8, y0 + DADO, z - half - 1.8),
              (x + half + 1.8, y0 + DADO + 3.0, z + half + 1.8), 'steel_dark', 16.0)
    if capital:
        k.box(name + '_Cap', (x - half - 4.0, y1 - 14.0, z - half - 4.0), (x + half + 4.0, y1 - 6.0, z + half + 4.0),
              'steel_dark', 32.0)
        k.box(name + '_Cap2', (x - half - 2.0, y1 - 20.0, z - half - 2.0), (x + half + 2.0, y1 - 14.0, z + half + 2.0),
              'steel_dark', 32.0)


def window_bay(k, name, side, z0, z1, y0, y1, blinds=True, hall='deep'):
    """A tall steel window in the long wall on *side* (-1 west, +1 east),
    z0..z1, y0..y1: glass in the wall's middle, steel mullions every 60,
    a transom, a deep sill inside and venetian blinds at its head."""
    x_in = side * IN_X
    x_out = side * HALF_W
    gx0, gx1 = sorted((side * (IN_X + 11.0), side * (IN_X + 13.0)))
    k.glass(name + '_Glass', (gx0, y0, z0), (gx1, y1, z1))
    # Frame: head, sill and jambs.
    fx0, fx1 = sorted((side * (IN_X + 8.0), side * (IN_X + 16.0)))
    k.box(name + '_Head', (fx0, y1 - 3.0, z0), (fx1, y1, z1), 'steel_dark', 16.0)
    k.box(name + '_Foot', (fx0, y0, z0), (fx1, y0 + 3.0, z1), 'steel_dark', 16.0)
    sx0, sx1 = sorted((x_in - side * 6.0, side * (IN_X + 12.0)))
    k.box(name + '_Sill', (sx0, y0 - 2.0, z0 - 4.0), (sx1, y0, z1 + 4.0), 'steel_dark', 16.0)
    n = max(1, int(round((z1 - z0) / 60.0)))
    for i in range(1, n):
        z = z0 + i * (z1 - z0) / n
        k.box('%s_Mullion%d' % (name, i), (fx0, y0, z - 1.5), (fx1, y1, z + 1.5), 'steel_dark', 16.0)
    ty = y0 + (y1 - y0) * 0.72
    k.box(name + '_Transom', (fx0, ty - 1.5, z0), (fx1, ty + 1.5, z1), 'steel_dark', 16.0)
    # Reveals: the wall's thickness round the opening, plastered.
    for j, (za, zb) in enumerate(((z0 - 6.0, z0), (z1, z1 + 6.0))):
        rx0, rx1 = sorted((x_in, x_out))
        k.box('%s_Reveal%d' % (name, j), (rx0, y0, za), (rx1, y1, zb), 'plaster_pale', 64.0)
    if blinds:
        bx = x_in - side * 3.0
        m = max(1, int((z1 - z0) // 61.0))
        for i in range(m):
            z = z0 + (i + 0.5) * (z1 - z0) / m
            # Every few blinds drawn up out of sight; the rest half down.
            if (i + int(z0 // 7)) % 5 == 3:
                continue
            k.fixed('%s_Blind%d' % (name, i), 'Venetian_Blind_70s.obj', bx, y1 - 1.0, z, yaw=90.0)


def holed(k, name, axis, t0, t1, a0, a1, y0, y1, holes=(), texture='plaster_pale', per=128.0):
    """A wall *t0*..*t1* thick, running along *axis* ('x' or 'z') from a0
    to a1 and y0 to y1, with rectangular *holes* ((a0, a1, y0, y1) each)
    left open: solid pieces round them."""
    ys = sorted({y0, y1} | {h[2] for h in holes if y0 < h[2] < y1} | {h[3] for h in holes if y0 < h[3] < y1})
    n = 0
    for i in range(len(ys) - 1):
        ya, yb = ys[i], ys[i + 1]
        cut = [(h[0], h[1]) for h in holes if h[2] < yb and h[3] > ya]
        for za, zb in _spans(a0, a1, cut):
            if axis == 'z':
                lo, hi = (t0, ya, za), (t1, yb, zb)
            else:
                lo, hi = (za, ya, t0), (zb, yb, t1)
            k.box('%s_%d' % (name, n), lo, hi, texture, per)
            n += 1


# --- the message hall: its shell -------------------------------------------------

def col_rows():
    return [COL_Z0 + BAY * r for r in range(COL_ROWS)]


#: The openings through the wall between the halls: (x0, x1, y0, y1).
PASSAGES = [(-640.0, -540.0, 0.0, 140.0), (464.0, 516.0, 0.0, 140.0),
            (-660.0, -580.0, MEZZANINE, MEZZANINE + 136.0), (464.0, 516.0, MEZZANINE, MEZZANINE + 136.0)]
#: The glazed lantern over the vault end of the message hall.
LANTERN = (-320.0, 320.0, 3736.0, 4004.0)
LANTERN_TOP = DEEP_CEIL + ROOF + 104.0


def windows_deep():
    """The message hall's window openings in each long wall: one in every
    bay, and one over the entrance gallery."""
    out = [(40.0, 184.0)]
    for c in col_rows():
        out.append((c + 40.0, min(c + 280.0, DEEP_Z1 - 20.0)))
    return out


def deep_shell(k):
    # Floors: quarry tiles at the checkpoint, the speckled vinyl tiles of
    # the hall beyond.
    k.box('Floor_Check', (-HALF_W, -16.0, 0.0), (HALF_W, 0.0, COL_Z0), {'*': 'kick_dark', 'top': 'quarry_tile'}, 67.7)
    k.box('Floor_Deep', (-HALF_W, -16.0, COL_Z0), (HALF_W, 0.0, DIVIDE_Z1),
          {'*': 'kick_dark', 'top': 'vinyl_mottled'}, 67.7)
    # The roof, open over the lantern.
    lx0, lx1, lz0, lz1 = LANTERN
    roof = {'*': 'concrete_board', 'top': 'kick_dark'}
    y0, y1 = DEEP_CEIL, DEEP_CEIL + ROOF
    k.box('Roof_S', (-HALF_W, y0, 0.0), (HALF_W, y1, lz0), roof, 256.0)
    k.box('Roof_N', (-HALF_W, y0, lz1), (HALF_W, y1, DEEP_Z1), roof, 256.0)
    k.box('Roof_W', (-HALF_W, y0, lz0), (lx0, y1, lz1), roof, 256.0)
    k.box('Roof_E', (lx1, y0, lz0), (HALF_W, y1, lz1), roof, 256.0)
    lantern(k)
    # The entrance wall: the two doorways one over the other.
    hw = DOOR_W / 2.0
    holes = [(-hw, hw, 0.0, DOOR_H), (-hw, hw, MEZZANINE, MEZZANINE + MEZZ_DOOR_H)]
    holed(k, 'Entrance_Wall', 'x', 0.0, WALL, -HALF_W, HALF_W, 0.0, DEEP_CEIL + ROOF, holes)
    for j, (ya, yb) in enumerate(((0.0, DOOR_H), (MEZZANINE, MEZZANINE + MEZZ_DOOR_H))):
        # Steel door frames round the openings, on the hall side.
        k.box('Door_Frame_%d_W' % j, (-hw - 8.0, ya, WALL), (-hw, yb + 8.0, WALL + 3.0), 'steel_dark', 16.0)
        k.box('Door_Frame_%d_E' % j, (hw, ya, WALL), (hw + 8.0, yb + 8.0, WALL + 3.0), 'steel_dark', 16.0)
        k.box('Door_Frame_%d_H' % j, (-hw, yb, WALL), (hw, yb + 8.0, WALL + 3.0), 'steel_dark', 16.0)
    # The long walls, windowed above the galleries.
    wins = windows_deep()
    for side, tag in ((-1, 'W'), (1, 'E')):
        t0, t1 = sorted((side * IN_X, side * HALF_W))
        holed(k, 'Wall_' + tag, 'z', t0, t1, 0.0, DIVIDE_Z1, 0.0, DEEP_CEIL + ROOF,
              [(a, b, WIN_Y0, WIN_Y1) for a, b in wins])
        for j, (a, b) in enumerate(wins):
            window_bay(k, 'Win_%s%d' % (tag, j), side, a, b, WIN_Y0, WIN_Y1)
        lining(k, 'Line_%s_G' % tag, 'z', side * IN_X, -side, COL_Z0, DEEP_Z1, 0.0)
        lining(k, 'Line_%s_M' % tag, 'z', side * IN_X, -side, DEEP_Z0, DEEP_Z1, MEZZANINE, parts=('Kick',))
    # The wall between the halls, from the deep hall's floor to the control
    # hall's roof, with its passages.
    holed(k, 'Divider', 'x', DEEP_Z1, DIVIDE_Z1, -HALF_W, HALF_W, 0.0, CTRL_CEIL + ROOF, PASSAGES)
    gaps = [(p[0] - 6.0, p[1] + 6.0) for p in PASSAGES if p[2] == 0.0] + [(-180.0, 186.0)]
    lining(k, 'Line_Div_G', 'x', DEEP_Z1, -1, -IN_X, IN_X, 0.0, gaps=gaps)
    gaps = [(p[0] - 6.0, p[1] + 6.0) for p in PASSAGES if p[2] > 0.0] + [(-GAL_X, GAL_X)]
    lining(k, 'Line_Div_M', 'x', DEEP_Z1, -1, -IN_X, IN_X, MEZZANINE, gaps=gaps)
    lining(k, 'Line_Ent_M', 'x', WALL, 1, -IN_X, IN_X, MEZZANINE, gaps=[(-hw - 8.0, hw + 8.0)])
    for j, p in enumerate(PASSAGES):
        x0, x1, ya, yb = p
        k.box('Passage_%d_Head' % j, (x0 - 6.0, yb, DEEP_Z1 - 3.0), (x1 + 6.0, yb + 6.0, DIVIDE_Z1 + 3.0),
              'steel_dark', 16.0)
        for i, x in enumerate((x0 - 6.0, x1)):
            k.box('Passage_%d_Jamb%d' % (j, i), (x, ya, DEEP_Z1 - 3.0), (x + 6.0, yb, DIVIDE_Z1 + 3.0),
                  'steel_dark', 16.0)
    # Galleries: a slab round three sides at the mezzanine, hazard-striped
    # along its edge, a steel lip under the edge.
    gy0, gy1 = MEZZANINE - SLAB, MEZZANINE
    k.box('Gallery_W', (-IN_X, gy0, DEEP_Z0), (-GAL_X, gy1, DEEP_Z1),
          {'*': 'paint_white', 'top': 'vinyl_mottled', 'east': 'hazard_stripe'}, 67.7)
    k.box('Gallery_E', (GAL_X, gy0, DEEP_Z0), (IN_X, gy1, DEEP_Z1),
          {'*': 'paint_white', 'top': 'vinyl_mottled', 'west': 'hazard_stripe'}, 67.7)
    k.box('Gallery_S', (-GAL_X, gy0, DEEP_Z0), (GAL_X, gy1, COL_Z0),
          {'*': 'paint_white', 'top': 'vinyl_mottled', 'north': 'hazard_stripe'}, 67.7)
    for side in (-1, 1):
        tag = 'W' if side < 0 else 'E'
        x0, x1 = sorted((side * GAL_X, side * (GAL_X + 6.0)))
        k.box('Gallery_%s_Lip' % tag, (x0, gy0 - 14.0, COL_Z0 + 24.0), (x1, gy0, DEEP_Z1), 'steel_dark', 32.0)
    k.box('Gallery_S_Lip', (-GAL_X, gy0 - 14.0, COL_Z0 - 6.0), (GAL_X, gy0, COL_Z0), 'steel_dark', 32.0)
    # Columns, and the beams across the hall on them; steel pilasters on
    # the long walls under each beam.
    for r, z in enumerate(col_rows()):
        for x in (-GAL_COL_X, -INNER_X, INNER_X, GAL_COL_X):
            column(k, 'Col_%d_%d' % (r, int(x)), x, z, 0.0, DEEP_CEIL)
            if abs(x) == GAL_COL_X:
                k.box('Col_%d_%d_GKick' % (r, int(x)), (x - 25.0, MEZZANINE, z - 25.0),
                      (x + 25.0, MEZZANINE + KICK, z + 25.0), 'kick_dark', 32.0)
        k.fixed('Beam_%d' % r, 'I_Beam_Perforated.obj', 0.0, DEEP_CEIL - 34.4, z)
        for side in (-1, 1):
            x0, x1 = sorted((side * IN_X, side * (IN_X - 10.0)))
            k.box('Pilaster_%d_%d' % (r, side), (x0, MEZZANINE + KICK, z - 18.0), (x1, DEEP_CEIL, z + 18.0),
                  'steel_dark', 32.0)


def lantern(k):
    """The glazed lantern over the vault end: steel posts, glass on four
    sides and over the top, glazing bars under the glass."""
    lx0, lx1, lz0, lz1 = LANTERN
    y0, y1 = DEEP_CEIL + ROOF, LANTERN_TOP
    k.glass('Lantern_Top', (lx0, y1, lz0), (lx1, y1 + 2.0, lz1))
    k.glass('Lantern_W', (lx0, y0, lz0), (lx0 + 2.0, y1, lz1))
    k.glass('Lantern_E', (lx1 - 2.0, y0, lz0), (lx1, y1, lz1))
    k.glass('Lantern_S', (lx0 + 2.0, y0, lz0), (lx1 - 2.0, y1, lz0 + 2.0))
    k.glass('Lantern_N', (lx0 + 2.0, y0, lz1 - 2.0), (lx1 - 2.0, y1, lz1))
    n = 0
    x = lx0 + 80.0
    while x < lx1 - 1.0:
        k.box('Lantern_BarX%d' % n, (x - 2.0, y1 - 6.0, lz0), (x + 2.0, y1, lz1), 'steel_dark', 16.0)
        k.box('Lantern_PostS%d' % n, (x - 2.5, y0, lz0 + 2.0), (x + 2.5, y1, lz0 + 6.0), 'steel_dark', 16.0)
        k.box('Lantern_PostN%d' % n, (x - 2.5, y0, lz1 - 6.0), (x + 2.5, y1, lz1 - 2.0), 'steel_dark', 16.0)
        x += 80.0
        n += 1
    for j, z in enumerate((lz0 + 67.0, lz0 + 134.0, lz0 + 201.0)):
        k.box('Lantern_BarZ%d' % j, (lx0, y1 - 6.0, z - 2.0), (lx1, y1, z + 2.0), 'steel_dark', 16.0)
        k.box('Lantern_PostW%d' % j, (lx0 + 2.0, y0, z - 2.5), (lx0 + 6.0, y1, z + 2.5), 'steel_dark', 16.0)
        k.box('Lantern_PostE%d' % j, (lx1 - 6.0, y0, z - 2.5), (lx1 - 2.0, y1, z + 2.5), 'steel_dark', 16.0)
    # The kerb: the roof's edge round the opening, faced in steel.
    k.box('Lantern_Kerb_S', (lx0 - 6.0, DEEP_CEIL, lz0 - 6.0), (lx1 + 6.0, y0 + 6.0, lz0), 'steel_dark', 32.0)
    k.box('Lantern_Kerb_N', (lx0 - 6.0, DEEP_CEIL, lz1), (lx1 + 6.0, y0 + 6.0, lz1 + 6.0), 'steel_dark', 32.0)
    k.box('Lantern_Kerb_W', (lx0 - 6.0, DEEP_CEIL, lz0), (lx0, y0 + 6.0, lz1), 'steel_dark', 32.0)
    k.box('Lantern_Kerb_E', (lx1, DEEP_CEIL, lz0), (lx1 + 6.0, y0 + 6.0, lz1), 'steel_dark', 32.0)


# --- desks ----------------------------------------------------------------------------

def rot(dx, dz, yaw):
    """Model-local (dx, dz) turned by *yaw* degrees (a +Z model at yaw
    faces (sin yaw, cos yaw))."""
    a = math.radians(yaw)
    return dx * math.cos(a) + dz * math.sin(a), -dx * math.sin(a) + dz * math.cos(a)


#: Desk things by slot: (model, slot kind). Slots in desk-local x, z (the
#: sitter at +z): two at each side, the far one behind.
DESK_SLOTS = {'LF': (-31.0, -9.0), 'LN': (-30.0, 9.0), 'RF': (31.0, -9.0), 'RN': (30.0, 9.0)}
FAR_THINGS = ['Wire_Tray_70s.obj', 'Rotary_Phone_70s_Black.obj', 'Card_File_Box_70s.obj', 'Wire_Tray_70s.obj',
              'Rotary_Phone_70s_Cream.obj', 'Fanfold_Stack_70s.obj', 'Punch_Card_Tray_70s.obj',
              'Rotary_Phone_70s.obj', 'props/Paper_Reams.obj', 'Wire_Tray_70s.obj']
NEAR_THINGS = ['props/Mug_Stoneware_Drip.obj', 'props/Ashtray_Glass_Amber.obj', 'props/Clipboard_Carbon_Set.obj',
               None, 'props/Mug_Burnt_Orange.obj', 'props/Ashtray_Melamine_Orange.obj',
               'props/Coffee_Ring_Stain.obj', 'props/Mug_Mustard_Stained.obj', 'props/Clipboard_Hardboard.obj',
               'props/Cigarette_Pack.obj', 'props/Mug_Cream_Stripes.obj', 'props/Ashtray_Ceramic_Square.obj',
               None, 'props/Mug_Diner_Tall.obj', 'props/Clipboard_Pencil.obj', 'props/Ashtray_Spinner.obj',
               'props/Spoiled_Copies.obj', 'props/Mug_Enamel_Camp.obj', 'props/Matchbox.obj',
               'props/Clipboard_Plastic_Orange.obj', 'props/Mug_Flower_Band.obj', 'props/Ashtray_Brass_Bowl.obj']
CHAIRS = ['Task_Chair_70s.obj'] * 5 + ['Task_Chair_70s_Coat.obj', 'Task_Chair_70s.obj', 'Task_Chair_70s_Coat_Grey.obj']


def workstation(k, name, x, y, z, yaw, n, desk='Steel_Desk_70s_Grey.obj', terminal=True, chair=True,
                cord=False, ceiling=DEEP_CEIL):
    """A desk with its terminal, its chair (a physics prop, pushed back a
    little, turned a little), the things on it and the lead to the floor
    box under it. *n* picks the things."""
    k.model(name, desk, x, y, z, yaw)
    top = y + DESK_TOP
    if terminal:
        dx, dz = rot(0.0, -2.0, yaw)
        k.terminal(name + '_Term', x + dx, top, z + dz, yaw)
    if chair:
        push = 40.0 + (n * 7) % 9
        dx, dz = rot(((n * 5) % 7 - 3) * 1.5, push, yaw)
        k.chair(name + '_Chair', CHAIRS[n % len(CHAIRS)], x + dx, y, z + dz, yaw + 180.0 + ((n * 37) % 41 - 20.0))
    # The far slots: a tray, a phone, a card box; the near ones: a mug, an
    # ashtray, a clipboard or nothing.
    far = FAR_THINGS[n % len(FAR_THINGS)]
    far2 = FAR_THINGS[(n * 3 + 4) % len(FAR_THINGS)]
    for slot, model in (('LF', far), ('RF', far2 if far2 != far else None),
                        ('LN', NEAR_THINGS[(n * 7) % len(NEAR_THINGS)]),
                        ('RN', NEAR_THINGS[(n * 11 + 5) % len(NEAR_THINGS)])):
        if model is None:
            continue
        sx, sz = DESK_SLOTS[slot]
        dx, dz = rot(sx, sz, yaw)
        lift = 0.05 if 'Stain' in model else 0.0
        k.model('%s_%s' % (name, slot), model, x + dx, top + lift, z + dz, yaw + (n * 53) % 360 * 0.1 - 18.0,
                no_collision=True)
    # The terminal's lead down the back of the desk to a floor box.
    if terminal:
        bx, bz = rot(-6.0, -22.4, yaw)
        ax, az = rot(-6.0, -24.0, yaw)
        k.box(name + '_Lead', (x + min(bx, ax) - 0.5, y + 0.5, z + min(bz, az) - 0.5),
              (x + max(bx, ax) + 0.5, top, z + max(bz, az) + 0.5), 'kick_dark', 16.0)
        fx, fz = rot(-6.0, -30.0, yaw)
        k.box(name + '_FloorBox', (x + fx - 5.0, y, z + fz - 5.0), (x + fx + 5.0, y + 1.6, z + fz + 5.0),
              'steel_dark', 16.0)
    if cord:
        dx, dz = rot(-36.0, -16.0, yaw)
        k.fixed(name + '_Cord', 'Phone_Cord_Drop_70s.obj', x + dx, top, z + dz, yaw)


# --- the message hall: its floor ------------------------------------------------------

#: Zones of desks across the nave: (name, centre x). Desks in pairs.
ZONES = [('WB', -366.0), ('WA', -144.0), ('EA', 144.0), ('EB', 366.0)]
ROW_DZ = (80.0, 187.0, 293.0)
DESK_BAYS = 11              # the last bay is the vault's
#: Stairs up to the galleries: (bay, side).
STAIRS = [(1, -1), (8, -1), (5, 1)]
STAIR_DZ = 258.0
STAIR_RUN, STAIR_RISE, STAIR_STEPS = 264.0, 16.0, 12


def filing_zone(z0, zi, r):
    return (r * 3 + zi) % 5 == 2


def deep_floor(k):
    n = 0
    for r in range(DESK_BAYS):
        c = COL_Z0 + BAY * r
        stair_sides = [s for b, s in STAIRS if b == r]
        for zi, (zname, zx) in enumerate(ZONES):
            side = -1 if zx < 0 else 1
            tag = 'D%d%s' % (r, zname)
            if filing_zone(c, zi, r):
                filing_block(k, tag, zx, c, r)
                continue
            for j, dz in enumerate(ROW_DZ):
                if side in stair_sides and j == 2:
                    continue
                z = c + dz
                for i, dx in enumerate((-42.2, 42.2)):
                    workstation(k, '%s_%d_%d' % (tag, j, i), zx + dx, 0.0, z, 180.0, n,
                                desk='Steel_Desk_70s.obj' if (n * 13) % 9 == 4 else 'Steel_Desk_70s_Grey.obj',
                                cord=(n % 3 == 1))
                    n += 1
                k.fixed('%s_%d_Pendant' % (tag, j), 'Pendant_Dome_Black_70s.obj', zx, DEEP_CEIL, z + 4.0)
                # A bin at the pair's end, the odd box of paper on the floor.
                if (n + j) % 2 == 0:
                    bx = zx + side * 92.0 if zname.endswith('A') else zx - side * 92.0
                    k.model('%s_%d_Bin' % (tag, j), 'Waste_Bin_70s.obj', bx, 0.0, z + 8.0, n * 17.0)
                if (n * 7 + j) % 11 == 3:
                    k.model('%s_%d_Ream' % (tag, j), 'props/Paper_Reams.obj', zx + 50.0 * side, 0.0, z - 30.0,
                            n * 31.0, no_collision=True)
            # The section's letter on the inner column at the bay's head.
        for side in (-1, 1):
            letter = 'ABCDEFGHIJKL'[r]
            x = side * INNER_X
            for f, dzs in (('south', -1.0), ('north', 1.0)):
                z0 = c + dzs * 24.0
                za, zb = sorted((z0, z0 + dzs * 1.0))
                k.face('Sign_%d_%d_%s' % (r, side, f), (x - 14.0, 196.0, za), (x + 14.0, 224.0, zb), f,
                       'sign_section_' + letter, back='steel_dark')
    stairs(k)
    return n


def filing_block(k, tag, zx, c, r):
    """Filing where a section's desks would be: two banks of cabinets back
    to back, card-index cabinets behind them, paper on the tops, an open
    drawer's worth of folders on the floor."""
    for i, dx in enumerate((-43.5, 43.5)):
        k.model('%s_Bank%d' % (tag, i), 'File_Bank_70s.obj', zx + dx, 0.0, c + 120.0, 90.0 * ((r + i) % 2))
        if (r + i) % 2:
            k.model('%s_Bank%d_Paper' % (tag, i), 'props/Paper_Reams.obj', zx + dx, 73.3, c + 120.0, r * 40.0,
                    no_collision=True)
    for i, dx in enumerate((-60.0, 0.0, 60.0)):
        k.model('%s_Cards%d' % (tag, i), 'Card_Index_Cabinet_70s.obj', zx + dx, 0.0, c + 250.0, 180.0)
        if i == 1:
            k.model('%s_Cards_Tray' % tag, 'Punch_Card_Tray_70s.obj', zx + dx, 57.8, c + 250.0, 90.0,
                    no_collision=True)
    k.model('%s_Spoiled' % tag, 'props/Spoiled_Copies.obj', zx - 30.0, 0.0, c + 185.0, r * 47.0, no_collision=True)
    k.model('%s_Bin' % tag, 'Waste_Bin_70s.obj', zx + 70.0, 0.0, c + 190.0)
    k.fixed('%s_Pendant0' % tag, 'Pendant_Dome_Black_70s.obj', zx, DEEP_CEIL, c + 120.0)
    k.fixed('%s_Pendant1' % tag, 'Pendant_Dome_Black_70s.obj', zx, DEEP_CEIL, c + 250.0)


def stairs(k):
    """Open steel stairs from the hall floor up to the galleries, at right
    angles to them: the model, and clip steps under it to walk on."""
    for b, side in STAIRS:
        zc = COL_Z0 + BAY * b + STAIR_DZ
        x0 = side * (GAL_X - STAIR_RUN)
        k.model('Stair_%d' % b, 'Steel_Stair_70s.obj', x0, 0.0, zc, 90.0 * side, no_collision=True)
        run = STAIR_RUN / STAIR_STEPS
        for i in range(STAIR_STEPS):
            xa, xb = sorted((x0 + side * i * run, x0 + side * (i + 1) * run))
            k.clip('Stair_%d_Step%d' % (b, i), (xa, 0.0, zc - 33.0), (xb, (i + 1) * STAIR_RISE, zc + 33.0))


# --- railings ----------------------------------------------------------------------

def rail_brushes(k, name, axis, a0, a1, at, y0=MEZZANINE):
    """A railing built of brushes where the railing models do not fit: a
    hazard-striped toe plate, steel posts every 60 or so, an orange top
    rail and a mid rail; and a clip over it to the height of a jump."""
    def span(lo_a, hi_a, ya, yb, t0, t1):
        if axis == 'x':
            return (lo_a, ya, at + t0), (hi_a, yb, at + t1)
        return (at + t0, ya, lo_a), (at + t1, yb, hi_a)
    k.box(name + '_Toe', *span(a0, a1, y0, y0 + 8.0, -0.8, 0.8), texture='hazard_stripe', per=32.0)
    k.box(name + '_Top', *span(a0, a1, y0 + 58.0, y0 + 61.0, -1.6, 1.6), texture='steel_orange', per=32.0)
    k.box(name + '_Mid', *span(a0, a1, y0 + 30.0, y0 + 32.0, -1.0, 1.0), texture='steel_orange', per=32.0)
    n = max(1, int(round((a1 - a0) / 60.0)))
    for i in range(n + 1):
        a = a0 + i * (a1 - a0) / n
        a = min(max(a, a0 + 1.2), a1 - 1.2)
        k.box('%s_Post%d' % (name, i), *span(a - 1.2, a + 1.2, y0, y0 + 58.0, -1.2, 1.2), texture='steel_dark',
              per=16.0)
    k.clip(name + '_Clip', *span(a0, a1, y0, y0 + 100.0, -2.0, 2.0))


def gallery_railings(k, side, z0, z1, x=None, skip=()):
    """Railing models along a gallery edge from z0 to z1 between the
    columns, leaving the *skip* bays' stair landings open; and their clips."""
    x = side * (GAL_X + 2.0) if x is None else x
    for r in range(COL_ROWS):
        c = COL_Z0 + BAY * r
        a, b = c + 24.0, min(c + BAY - 24.0, z1)
        if b <= a or a < z0:
            continue
        name = 'Rail_%s%d' % ('W' if side < 0 else 'E', r)
        if r in skip:
            k.model(name, 'Gallery_Railing_200.obj', x, MEZZANINE, a + 100.0, 90.0, no_collision=True)
            k.clip(name + '_Clip', (x - 2.0, MEZZANINE, a), (x + 2.0, MEZZANINE + 100.0, a + 200.0))
        elif abs(b - a - 272.0) < 0.5:
            k.model(name, 'Gallery_Railing_272.obj', x, MEZZANINE, (a + b) / 2.0, 90.0, no_collision=True)
            k.clip(name + '_Clip', (x - 2.0, MEZZANINE, a), (x + 2.0, MEZZANINE + 100.0, b))
        else:
            rail_brushes(k, name, 'z', a, b, x)


# --- the message hall: under and on the galleries -------------------------------------

#: Things on the walls: picture, width, height (units).
NOTICES = [('wall_planner', 90.0, 45.0), ('duty_rota', 40.0, 30.0), ('org_chart', 40.0, 30.0),
           ('poster_security', 30.0, 40.0), ('throughput_chart', 40.0, 30.0), ('poster_clear_desk', 30.0, 40.0),
           ('poster_punctual', 30.0, 40.0)]


def notice(k, name, side, z, y, picture, w, h, plane=None):
    """A sheet pinned to the long wall on *side* (facing into the hall)."""
    x = side * IN_X if plane is None else plane
    x0, x1 = sorted((x, x - side * 0.6))
    face = 'east' if side < 0 else 'west'
    k.face(name, (x0, y, z - w / 2.0), (x1, y + h, z + w / 2.0), face, picture, back='paint_white')


def under_gallery(k, side, n0):
    """The aisle under a gallery: desks facing the wall in some bays,
    lateral files, shelving, card indexes and the copier in the rest; the
    wall over them full of notices; downlights; a fire point by every
    other column. Returns the next desk number."""
    tag = 'W' if side < 0 else 'E'
    n = n0
    x_wall = side * IN_X
    for r in range(COL_ROWS):
        c = COL_Z0 + BAY * r
        p = 'U%s%d' % (tag, r)
        yaw_in = 90.0 if side < 0 else -90.0        # a +Z model turned to face into the hall
        kind = (r + (0 if side < 0 else 1)) % 3
        if r == COL_ROWS - 1:
            kind = 3
        if kind == 0:
            # Two desks facing the wall, their terminals' backs to the aisle.
            for j, dz in enumerate((100.0, 220.0)):
                workstation(k, '%s_Desk%d' % (p, j), x_wall - side * 23.0, 0.0, c + dz, yaw_in, n)
                n += 1
            notice(k, p + '_Rota', side, c + 160.0, 78.0, 'duty_rota', 40.0, 30.0)
        elif kind == 1:
            for j, dz in enumerate((92.0, 228.0)):
                k.model('%s_Files%d' % (p, j), 'Lateral_Files_70s.obj', x_wall - side * 14.5, 0.0, c + dz, yaw_in)
                if (r + j) % 2:
                    k.model('%s_Files%d_Tray' % (p, j), 'Wire_Tray_70s.obj', x_wall - side * 14.5, 55.6,
                            c + dz - 30.0, yaw_in, no_collision=True)
                    k.model('%s_Files%d_Mug' % (p, j), 'props/Mug_Cream_Stripes.obj', x_wall - side * 18.0, 55.6,
                            c + dz + 22.0, r * 30.0)
            if r % 2:
                k.model(p + '_Board', 'Blackboard_70s_Section.obj', x_wall, 66.0, c + 160.0, yaw_in, no_collision=True)
            else:
                pic, w, h = NOTICES[(r * 2 + (side > 0)) % len(NOTICES)]
                notice(k, p + '_Notice', side, c + 160.0, 82.0, pic, w, h)
        elif kind == 2:
            for j, dz in enumerate((70.0, 122.0, 174.0)):
                k.model('%s_Shelf%d' % (p, j), 'Shelving_Binders_70s.obj', x_wall - side * 11.0, 0.0, c + dz, yaw_in)
            k.model(p + '_Copier', 'props/Copier_Console.obj' if r % 2 else 'props/Copier_Console_Out_Of_Order.obj',
                    x_wall - side * 22.0, 0.0, c + 250.0, yaw_in)
            k.model(p + '_Spoiled', 'props/Spoiled_Copies.obj', x_wall - side * 60.0, 0.0, c + 236.0, r * 21.0,
                    no_collision=True)
            k.model(p + '_Cooler', 'Water_Cooler_70s.obj', side * (GAL_COL_X + 34.0), 0.0, c + 40.0, yaw_in)
        k.fixed(p + '_Light0', 'Downlight_70s.obj', side * 590.0, MEZZANINE - SLAB, c + 90.0)
        k.fixed(p + '_Light1', 'Downlight_70s.obj', side * 590.0, MEZZANINE - SLAB, c + 230.0)
        if r % 2 == 0:
            fire_point(k, p + '_Fire', side * (GAL_COL_X + 24.0), c, side)
        if r % 3 == 1:
            k.model(p + '_Coats', 'Coat_Stand_70s.obj', side * 525.0, 0.0, c + 290.0, r * 40.0)
        if r % 4 == 2:
            k.model(p + '_Urn', 'props/Ashtray_Pedestal_Sand.obj', side * 530.0, 0.0, c + 200.0)
        # A clock on the wall every fourth bay; trunking along the wall
        # carrying the hall's wiring.
        if r % 4 == 0:
            k.fixed(p + '_Clock', 'Wall_Clock_70s.obj', x_wall, 132.0, c + 160.0, yaw_in)
    x0, x1 = sorted((x_wall, x_wall - side * 5.0))
    k.box('Trunk_%s' % tag, (x0, 150.0, COL_Z0), (x1, 158.0, DEEP_Z1), 'cable_trunking', 64.0)
    return n


def fire_point(k, name, x, z, side):
    """An extinguisher, a fire bell and its notice on the face of a
    column (x its face, facing *side* along x)."""
    yaw = 90.0 if side > 0 else -90.0
    x += side * 2.6
    k.fixed(name + '_Ext', 'Fire_Extinguisher.obj', x, 12.0, z - 8.0, yaw)
    k.fixed(name + '_Bell', 'Fire_Bell_70s.obj', x, 70.0, z + 12.0, yaw)
    x0, x1 = sorted((x, x + side * 0.6))
    k.face(name + '_Notice', (x0, 50.0, z - 22.0), (x1, 72.0, z - 6.0), 'east' if side > 0 else 'west',
           'fire_notice', back='paint_white')


def west_gallery(k, n0):
    """Open terminal desks along the west gallery under the windows."""
    n = n0
    for r in range(COL_ROWS):
        c = COL_Z0 + BAY * r
        for j, dz in enumerate((70.0, 160.0, 250.0)):
            workstation(k, 'GW%d_%d' % (r, j), -IN_X + 30.0, MEZZANINE, c + dz, 90.0, n,
                        desk='Steel_Desk_70s.obj' if j == 1 else 'Steel_Desk_70s_Grey.obj')
            n += 1
        k.fixed('GW%d_Lamp' % r, 'Pendant_Dome_White_70s.obj', -560.0, DEEP_CEIL, c + 160.0)
        if r % 3 == 0:
            k.plant('GW%d_Plant' % r, 'Kentia_Palm.obj', -520.0, MEZZANINE, c + 30.0, r * 30.0)
        if r % 3 == 2:
            k.model('GW%d_Urn' % r, 'props/Ashtray_Pedestal_Chrome.obj', -500.0, MEZZANINE, c + 120.0)
    gallery_railings(k, -1, COL_Z0, DEEP_Z1, skip=[b for b, s in STAIRS if s < 0])
    return n


def east_gallery(k, n0):
    """Glass-fronted section offices along the east gallery, one a bay."""
    n = n0
    fx = 560.0                       # the offices' glass fronts
    y0, y1 = MEZZANINE, OFFICE_CEIL
    for r in range(COL_ROWS):
        c = COL_Z0 + BAY * r
        a, b = c + 3.0, c + BAY - 3.0
        p = 'Off%d' % r
        # Partition, ceiling, carpet.
        k.box(p + '_Part', (fx, y0, c - 3.0), (IN_X, y1, c + 3.0), 'plaster_pale', 64.0)
        k.box(p + '_Ceil', (fx, y1, c + 3.0), (IN_X, y1 + 8.0, c + BAY - 3.0),
              {'*': 'steel_dark', 'down': 'ceiling_suspended', 'top': 'kick_dark'}, 64.0)
        k.box(p + '_Carpet', (fx, y0, a), (IN_X, y0 + 0.6, b),
              {'*': 'kick_dark', 'top': ('carpet_orange', 'carpet_mustard', 'carpet_hex')[r % 3]}, 96.0)
        # The front: a dado panel, glass over it, a door near one end.
        door = (c + 30.0, c + 86.0)
        for j, (za, zb) in enumerate(((a, door[0]), (door[1], b))):
            k.box('%s_Dado%d' % (p, j), (fx - 1.5, y0, za), (fx + 1.5, y0 + 30.0, zb), 'dado_teal', 64.0)
            k.glass('%s_Glass%d' % (p, j), (fx - 0.5, y0 + 30.0, za), (fx + 0.5, y1 - 12.0, zb))
            k.box('%s_Bead%d' % (p, j), (fx - 2.0, y0 + 30.0, za), (fx + 2.0, y0 + 32.0, zb), 'steel_dark', 16.0)
        k.box(p + '_Head', (fx - 2.0, y1 - 12.0, a), (fx + 2.0, y1 + 8.0, b), 'steel_dark', 16.0)
        z = door[1] + 70.0
        while z < b - 20.0:
            k.box('%s_Post%d' % (p, int(z)), (fx - 2.0, y0 + 30.0, z - 1.5), (fx + 2.0, y1 - 12.0, z + 1.5),
                  'steel_dark', 16.0)
            z += 70.0
        for j, zz in enumerate(door):
            k.box('%s_Jamb%d' % (p, j), (fx - 2.5, y0, zz - 2.0 if j else zz), (fx + 2.5, y1 - 12.0,
                                                                              zz if j else zz + 2.0),
                  'steel_dark', 16.0)
        # The door stands open against the partition.
        k.box(p + '_Door', (fx + 2.0, y0 + 1.0, c + 4.0), (fx + 54.0, y1 - 14.0, c + 6.0),
              {'*': 'steel_dark', 'north': 'door_walnut', 'south': 'door_walnut'}, 64.0)
        if r == 9:
            forgotten_office(k, p, c, n)
            continue
        workstation(k, p + '_Desk', 606.0, y0, c + 170.0, 90.0, n, desk='Exec_Desk_70s.obj', chair=False)
        k.chair(p + '_Chair', 'Tub_Swivel_Chair_70s.obj', 650.0, y0, c + 166.0 + (r % 3) * 4.0, -90.0 + r * 7.0)
        n += 1
        k.model(p + '_Shelf', 'Shelving_Binders_70s.obj', 640.0, y0, c + BAY - 14.0, 180.0)
        k.fixed(p + '_Clock', 'Wall_Clock_70s.obj', 640.0, y0 + 108.0, c + 3.0, 0.0)
        k.face(p + '_Chart', (590.0, y0 + 62.0, c + 3.0), (630.0, y0 + 92.0, c + 3.6), 'north',
               ('throughput_chart', 'org_chart', 'duty_rota')[r % 3], back='paint_white')
        k.model(p + '_Coats', 'Coat_Stand_70s.obj', 580.0, y0, c + 295.0, r * 30.0)
        k.plant(p + '_Plant', ('Rubber_Plant.obj', 'Swiss_Cheese_Plant.obj', 'Yucca_Cane.obj',
                               'Snake_Plant.obj')[r % 4], 655.0, y0, c + 60.0, r * 50.0)
        k.model(p + '_Bin', 'Waste_Bin_70s.obj', 585.0, y0, c + 230.0)
        k.fixed(p + '_Down', 'Downlight_70s.obj', 610.0, y1, c + 160.0)
        k.chair(p + '_Visitor', 'Tub_Swivel_Chair_70s.obj', 590.0, y0, c + 258.0, 100.0 + r * 9.0, mass=14.0)
        k.volume(p + '_Light', (fx + 2.0, y0, a), (IN_X, y1, b), 0.55, (255, 236, 206),
                 (610.0, y1 - 10.0, c + 160.0), 'round')
    gallery_railings(k, 1, COL_Z0, DEEP_Z1, skip=[b for b, s in STAIRS if s > 0])
    # Along the corridor: ashtrays, a plant or two.
    for r in range(0, COL_ROWS, 2):
        c = COL_Z0 + BAY * r
        k.model('GE%d_Urn' % r, 'props/Ashtray_Pedestal_Chrome.obj', 530.0, y0, c + 160.0)
        k.fixed('GE%d_Lamp' % r, 'Pendant_Dome_White_70s.obj', 520.0, DEEP_CEIL, c + 160.0)
    return n


def forgotten_office(k, p, c, n):
    """One office nobody has used for years: the blinds down, dust sheets
    over the desk, the terminal off, boxes, a dead palm, the blackboard
    still showing a backlog from long ago."""
    y0 = MEZZANINE
    k.model(p + '_Desk', 'Steel_Desk_70s.obj', 606.0, y0, c + 170.0, 90.0)
    k.box(p + '_Sheet', (582.0, y0 + 41.2, c + 124.0), (630.0, y0 + 42.0, c + 216.0), 'cream_enamel', 64.0)
    k.box(p + '_SheetHang', (581.0, y0 + 18.0, c + 124.0), (582.0, y0 + 42.0, c + 216.0), 'cream_enamel', 64.0)
    k.model(p + '_OldTerm', 'Terminal_70s.obj', 606.0, y0 + 42.0, c + 250.0, 120.0)
    k.chair(p + '_Chair', 'Task_Chair_70s.obj', 600.0, y0, c + 100.0, 200.0)
    for j, (dx, dz, h) in enumerate(((640.0, 40.0, 14.0), (652.0, 62.0, 14.0), (645.0, 50.0, 28.0))):
        k.box('%s_Box%d' % (p, j), (dx - 12.0, y0 + h - 14.0, c + dz - 9.0), (dx + 12.0, y0 + h, c + dz + 9.0),
              'concrete_board', 32.0)
    k.plant(p + '_Palm', 'Parlour_Palm.obj', 660.0, y0, c + 290.0, 70.0)
    k.model(p + '_Board', 'Blackboard_70s_Section.obj', 620.0, y0 + 40.0, c + 3.0, 0.0, no_collision=True)
    k.model(p + '_Spoiled', 'props/Spoiled_Copies.obj', 590.0, y0, c + 60.0, 33.0, no_collision=True)
    k.volume(p + '_Light', (562.0, y0, c + 3.0), (IN_X, OFFICE_CEIL, c + BAY - 3.0), 0.18, (200, 210, 230),
             (600.0, OFFICE_CEIL - 10.0, c + 160.0), 'round')


def end_gallery(k):
    """The gallery over the checkpoint: railing between the columns, the
    mezzanine doorway's landing, benches of plants, the hall's name."""
    rail_brushes(k, 'Rail_S0', 'x', -INNER_X + 24.0, INNER_X - 24.0, COL_Z0 - 2.0)
    for side in (-1, 1):
        a, b = sorted((side * (INNER_X + 24.0), side * (GAL_X - 4.0)))
        rail_brushes(k, 'Rail_S%d' % (2 + side), 'x', a, b, COL_Z0 - 2.0)
    for j, x in enumerate((-200.0, 200.0)):
        k.plant('GS_Plant%d' % j, 'Planter_Trough_Long.obj', x, MEZZANINE, 80.0, 0.0)
    k.model('GS_Urn', 'props/Ashtray_Pedestal_Sand.obj', 130.0, MEZZANINE, 60.0)
    k.face('GS_Sign', (-90.0, MEZZANINE + 150.0, WALL), (90.0, MEZZANINE + 195.0, WALL + 1.0), 'north',
           'sign_message_hall', back='steel_dark')
    k.fixed('GS_Lamp0', 'Pendant_Dome_White_70s.obj', -300.0, DEEP_CEIL, 110.0)
    k.fixed('GS_Lamp1', 'Pendant_Dome_White_70s.obj', 300.0, DEEP_CEIL, 110.0)
    k.fixed('GS_Clock', 'Wall_Clock_70s.obj', 300.0, MEZZANINE + 120.0, WALL, 0.0)
    k.fixed('GS_Emergency', 'Emergency_Light_70s.obj', 0.0, MEZZANINE + 152.0, WALL, 0.0)


# --- the message hall: overhead -------------------------------------------------------

def overhead(k):
    """Under the beams: the galvanised supply duct down the middle with its
    grilles, cable trays over the column lines, the orange pipe runs over
    the outer desks and the sprinkler mains with their heads."""
    z0, z1 = COL_Z0 - 30.0, LANTERN[2] - 20.0
    k.box('Duct', (-32.0, 326.0, z0), (32.0, 362.0, z1), 'duct_galv', 64.0)
    z = z0 + 80.0
    j = 0
    while z < z1 - 40.0:
        k.face('Duct_Grille%d' % j, (-20.0, 325.4, z - 10.0), (20.0, 326.0, z + 10.0), 'down', 'vent_louvre',
               back='duct_galv')
        for x in (-28.0, 28.0):
            k.box('Duct_Hanger%d_%d' % (j, int(x)), (x - 0.6, 362.0, z - 0.6), (x + 0.6, 365.6, z + 0.6),
                  'steel_dark', 16.0)
        z += 160.0
        j += 1
    for side in (-1, 1):
        tag = 'W' if side < 0 else 'E'
        x = side * INNER_X
        # The cable tray: a ladder of steel along the column line, cables in it.
        k.box('Tray_%s' % tag, (x - 16.0, 344.0, z0), (x + 16.0, 345.0, z1), 'steel_dark', 32.0)
        for s in (-1, 1):
            k.box('Tray_%s_Side%d' % (tag, s), (x + s * 16.0 - 0.6, 344.0, z0), (x + s * 16.0 + 0.6, 350.0, z1),
                  'steel_dark', 32.0)
        k.box('Tray_%s_Cables' % tag, (x - 13.0, 345.0, z0), (x + 9.0, 348.0, z1), 'kick_dark', 32.0)
        # The sprinkler main and its heads.
        sx = side * 120.0
        k.box('Sprinkler_%s' % tag, (sx - 1.2, 360.0, z0), (sx + 1.2, 362.4, z1), 'steel_orange', 32.0)
        z = z0 + 40.0
        j = 0
        while z < z1:
            k.box('Sprinkler_%s_Head%d' % (tag, j), (sx - 1.0, 355.0, z - 1.0), (sx + 1.0, 360.0, z + 1.0),
                  'steel_dark', 16.0)
            z += 160.0
            j += 1
        for r in range(COL_ROWS - 1):
            k.fixed('Pipe_%s%d' % (tag, r), 'Pipe_Run_Orange_70s.obj', side * 420.0, 364.0,
                    COL_Z0 + BAY * r + BAY / 2.0, 90.0)


# --- the message hall: the vault end ------------------------------------------------

def vault_end(k):
    """The last bay: the round vault door in the end wall, sealed, its
    beacons, the hazard frame on the floor before it and a rope barrier;
    the two machines of the hall's own processor, and in the west corner,
    the forgotten end of the hall."""
    zw = DEEP_Z1
    k.model('Vault', 'Vault_Door_Round.obj', 0.0, 0.0, zw, 180.0, no_collision=True)
    k.clip('Vault_Clip', (-185.0, 0.0, zw - 66.0), (185.0, 336.0, zw))
    for j, (x, model) in enumerate(((-240.0, 'Alert_Beacon_70s.obj'), (240.0, 'Alert_Beacon_70s_Off.obj'))):
        k.box('Vault_Bracket%d' % j, (x - 8.0, 288.0, zw - 14.0), (x + 8.0, 292.0, zw), 'steel_dark', 16.0)
        props = {}
        if j == 0:
            props = dict(rotate_enabled=True, rotate_mode='continuous', rotate_axis='y', rotate_speed=40.0,
                         rotate_autostart=True, rotate_ease=1.0)
        k.fixed('Vault_Beacon%d' % j, model, x, 292.0, zw - 7.0, 0.0, **props)
    k.face('Vault_Sign', (-330.0, 150.0, zw - 1.0), (-234.0, 174.0, zw), 'south', 'sign_no_admittance')
    k.face('Vault_Sign2', (234.0, 150.0, zw - 1.0), (330.0, 174.0, zw), 'south', 'sign_restricted')
    # The hazard frame on the floor, and the rope barrier across.
    for j, (lo, hi) in enumerate((((-220.0, 0.0, 3880.0), (220.0, 0.3, 3894.0)),
                                  ((-220.0, 0.0, 3894.0), (-206.0, 0.3, zw - 2.0)),
                                  ((206.0, 0.0, 3894.0), (220.0, 0.3, zw - 2.0)))):
        k.box('Vault_Hazard%d' % j, lo, hi, 'hazard_stripe', 32.0)
    for j, x in enumerate((-180.0, -60.0, 60.0, 180.0)):
        k.box('Vault_Post%d' % j, (x - 2.0, 0.0, 3866.0), (x + 2.0, 38.0, 3870.0), 'steel_dark', 16.0)
        k.box('Vault_PostFoot%d' % j, (x - 6.0, 0.0, 3862.0), (x + 6.0, 2.0, 3874.0), 'steel_dark', 16.0)
        if j < 3:
            k.box('Vault_Rope%d' % j, (x + 2.0, 32.0, 3867.2), (x + 118.0, 33.6, 3868.8), 'steel_orange', 16.0)
    # The machines, either side of the aisle, facing down the hall.
    k.model('Processor', 'Processor_Cabinet_70s.obj', 330.0, 0.0, 3800.0, 180.0)
    k.model('Register', 'Register_Console_70s.obj', -330.0, 0.0, 3800.0, 180.0)
    k.chair('Register_Chair', 'Task_Chair_70s.obj', -322.0, 0.0, 3750.0, 12.0)
    k.model('Register_Fanfold', 'Fanfold_Stack_70s.obj', -250.0, 0.0, 3760.0, 30.0, no_collision=True)
    k.model('Processor_Cards', 'Punch_Card_Tray_70s.obj', 270.0, 0.0, 3770.0, 15.0, no_collision=True)
    k.model('Processor_Cards2', 'Punch_Card_Tray_70s.obj', 276.0, 0.0, 3756.0, 25.0, no_collision=True)
    k.model('Processor_Bin', 'Waste_Bin_70s.obj', 410.0, 0.0, 3760.0)
    forgotten_corner(k)


def forgotten_corner(k):
    """The west end under the gallery, where the hall's old furniture went
    and stayed: desks shoved together, chairs on them upside down (fixed
    there; they are not going anywhere), a terminal still on with nobody
    at it, boxes, a dead plant, a blackboard nobody has wiped since 1974,
    one tube of light."""
    c = COL_Z0 + BAY * (COL_ROWS - 1)
    x = -IN_X
    k.model('Old_Desk0', 'Steel_Desk_70s.obj', x + 40.0, 0.0, c + 120.0, 80.0)
    k.model('Old_Desk1', 'Steel_Desk_70s_Grey.obj', x + 120.0, 0.0, c + 110.0, 95.0)
    k.model('Old_Desk1_Chair', 'Task_Chair_70s.obj', x + 120.0, DESK_TOP + 49.5, c + 110.0, 0.0,
            no_collision=True, rotation=[180.0, 30.0, 0.0])
    k.model('Old_Term', 'Terminal_70s.obj', x + 40.0, DESK_TOP, c + 112.0, 100.0)
    k.terminals += 0
    for j, (dx, dz, h) in enumerate(((40.0, 210.0, 14.0), (64.0, 214.0, 14.0), (50.0, 210.0, 28.0),
                                     (140.0, 240.0, 14.0))):
        k.box('Old_Box%d' % j, (x + dx - 12.0, h - 14.0, c + dz - 9.0), (x + dx + 12.0, h, c + dz + 9.0),
              'concrete_board', 32.0)
    k.model('Old_Board', 'Blackboard_70s.obj', x, 70.0, c + 260.0, 90.0, no_collision=True)
    k.plant('Old_Plant', 'Yucca_Cane.obj', x + 150.0, 0.0, c + 290.0, 200.0)
    k.model('Old_Files', 'Lateral_Files_70s.obj', x + 14.5, 0.0, c + 40.0 + 64.0 - 40.0, 90.0)
    k.model('Old_Spoiled', 'props/Spoiled_Copies.obj', x + 100.0, 0.0, c + 180.0, 12.0, no_collision=True)
    k.model('Old_Chair', 'Task_Chair_70s.obj', x + 90.0, 0.0, c + 60.0, 140.0, no_collision=False)
    k.volume('Old_Light', (x, 0.0, c), (-GAL_X - 24.0, MEZZANINE - SLAB, DEEP_Z1), 0.12, (190, 205, 220),
             (x + 80.0, 160.0, c + 150.0), 'round')


# --- the security checkpoint -------------------------------------------------------

def checkpoint(k):
    """Under the entrance gallery: the turnstiles with their pass readers,
    glazed screens either side, the guard's room with its monitors on the
    west, the cloakroom on the east."""
    y1 = MEZZANINE - SLAB
    zt = 110.0
    pedestals = (-175.0, -105.0, -35.0, 35.0, 105.0)
    for j, x in enumerate(pedestals):
        k.model('Turnstile%d' % j, 'Turnstile_70s.obj', x, 0.0, zt, 0.0, no_collision=True)
        k.clip('Turnstile%d_Clip' % j, (x - 8.5, 0.0, zt - 20.0), (x + 8.5, 60.0, zt + 20.0))
    # Barriers from the outer pedestals to the screens: steel and glass.
    for j, (a, b) in enumerate(((-300.0, pedestals[0] - 8.0), (pedestals[-1] + 8.0, 300.0))):
        k.box('Barrier%d' % j, (a, 0.0, zt - 2.0), (b, 56.0, zt + 2.0), 'aluminium_satin', 32.0)
        k.glass('Barrier%d_Glass' % j, (a, 56.0, zt - 0.5), (b, 100.0, zt + 0.5))
        k.box('Barrier%d_Rail' % j, (a, 100.0, zt - 2.0), (b, 103.0, zt + 2.0), 'aluminium_satin', 32.0)
        k.clip('Barrier%d_Clip' % j, (a, 0.0, zt - 3.0), (b, y1, zt + 3.0))
    k.face('Check_Sign_In', (-48.0, 130.0, zt - 1.0), (48.0, 154.0, zt), 'south', 'sign_present_pass',
           back='steel_dark', scale=(1.0, 1.0))
    k.face('Check_Sign_Out', (-48.0, 130.0, zt + 0.0), (48.0, 154.0, zt + 1.0), 'north', 'sign_restricted')
    for j, x in enumerate((-40.0, 40.0)):
        k.box('Check_Sign_Rod%d' % j, (x - 0.5, 154.0, zt - 0.5), (x + 0.5, y1, zt + 0.5), 'steel_dark', 16.0)
    # The screens between the lanes and the side rooms.
    for side in (-1, 1):
        tag = 'W' if side < 0 else 'E'
        x = side * 300.0
        door = (150.0, 196.0)
        for j, (a, b) in enumerate(((WALL, door[0]), (door[1], COL_Z0))):
            k.box('Screen_%s_Dado%d' % (tag, j), (x - 2.0, 0.0, a), (x + 2.0, 40.0, b), 'dado_teal', 64.0)
            k.glass('Screen_%s_Glass%d' % (tag, j), (x - 0.5, 40.0, a), (x + 0.5, y1 - 10.0, b))
            k.box('Screen_%s_Head%d' % (tag, j), (x - 2.0, y1 - 10.0, a), (x + 2.0, y1, b), 'steel_dark', 16.0)
        for j, zz in enumerate((WALL + 44.0, 100.0)):
            k.box('Screen_%s_Post%d' % (tag, j), (x - 2.0, 40.0, zz - 1.5), (x + 2.0, y1 - 10.0, zz + 1.5),
                  'steel_dark', 16.0)
        k.box('Screen_%s_DoorHead' % tag, (x - 2.0, 140.0, door[0]), (x + 2.0, y1, door[1]), 'steel_dark', 16.0)
        lining(k, 'Line_Check_%s' % tag, 'x', WALL, 1, *sorted((side * 300.0, side * IN_X)))
        lining(k, 'Line_Check_C%s' % tag, 'x', WALL, 1, *sorted((side * 300.0, side * (DOOR_W / 2.0 + 8.0))),
               dado='dado_teal', vents=False)
        k.fixed('Check_Down_%s' % tag, 'Downlight_70s.obj', side * 160.0, y1, 70.0)
        k.fixed('Check_Down2_%s' % tag, 'Downlight_70s.obj', side * 160.0, y1, 160.0)
    # The guard's room: a counter at the screen, the monitors, a chair.
    k.box('Guard_Counter', (-300.0 - 40.0, 0.0, 40.0), (-304.0, 42.0, 140.0),
          {'*': 'dado_teal', 'top': 'steel_dark'}, 64.0)
    k.model('Guard_Monitors', 'CCTV_Monitors_70s.obj', -326.0, 42.0, 90.0, 90.0, no_collision=True)
    k.chair('Guard_Chair', 'Task_Chair_70s_Coat_Grey.obj', -370.0, 0.0, 92.0, 95.0)
    k.model('Guard_Phone', 'Rotary_Phone_70s_Red.obj', -322.0, 42.0, 128.0, 80.0, no_collision=True)
    k.model('Guard_Mug', 'props/Mug_Enamel_Camp.obj', -320.0, 42.0, 52.0, 40.0)
    k.model('Guard_Ashtray', 'props/Ashtray_Brass_Bowl.obj', -322.0, 42.0, 62.0)
    k.model('Guard_Clipboard', 'props/Clipboard_Aluminium.obj', -328.0, 42.0, 116.0, 100.0)
    k.model('Guard_Files', 'Lateral_Files_70s.obj', -500.0, 0.0, WALL + 14.0, 0.0)
    k.model('Guard_Coats', 'Coat_Stand_70s.obj', -620.0, 0.0, 60.0)
    k.face('Guard_Planner', (-560.0, 70.0, WALL), (-470.0, 115.0, WALL + 0.6), 'north', 'wall_planner',
           back='paint_white')
    k.face('Guard_Rota', (-440.0, 75.0, WALL), (-400.0, 105.0, WALL + 0.6), 'north', 'duty_rota',
           back='paint_white')
    k.fixed('Guard_Clock', 'Wall_Clock_70s.obj', -360.0, 120.0, WALL)
    k.box('Guard_Keys', (-640.0, 70.0, WALL), (-600.0, 120.0, WALL + 5.0), {'*': 'steel_teal'}, 32.0)
    # The cloakroom: stands of coats, lockers, a bench.
    for j, (x, z) in enumerate(((360.0, 60.0), (420.0, 140.0), (480.0, 70.0), (560.0, 150.0))):
        k.model('Cloak_Stand%d' % j, 'Coat_Stand_70s.obj', x, 0.0, z, j * 70.0)
    for j in range(8):
        x0 = 340.0 + j * 40.0
        k.box('Locker%d' % j, (x0 + 0.5, 0.0, WALL), (x0 + 39.5, 110.0, WALL + 28.0),
              {'*': 'steel_teal', 'top': 'steel_dark'}, 64.0)
        k.face('Locker%d_Vent' % j, (x0 + 12.0, 90.0, WALL + 28.0), (x0 + 28.0, 98.0, WALL + 28.4), 'north',
               'vent_louvre', back='steel_teal')
    k.box('Cloak_Bench', (380.0, 0.0, 168.0), (560.0, 24.0, 184.0), {'*': 'steel_dark', 'top': 'walnut_panel'}, 64.0)
    k.plant('Check_Plant', 'Umbrella_Tree.obj', 230.0, 0.0, 50.0, 30.0)
    k.plant('Check_Plant2', 'Dracaena_Marginata.obj', -230.0, 0.0, 50.0, 120.0)
    k.model('Check_Urn', 'props/Ashtray_Pedestal_Chrome.obj', 150.0, 0.0, 60.0)
    k.fixed('Check_Emergency', 'Emergency_Light_70s.obj', 0.0, DOOR_H + 14.0, WALL, 0.0)
    fire_point(k, 'Check_Fire', 300.0 - 2.6 - 2.0, 60.0, 1)
