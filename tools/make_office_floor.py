#!/usr/bin/env python3
"""Add the rooms off ``maps/Office_Floor.json``: the System/360 machine room
behind the corridor's south wall, through its three middle doors.

The room follows 1960s machine-room photographs: a bright white room on a
pale raised floor, a tiled ceiling with rows of fluorescent panels, a row of
tape units along the back wall with their reels turning, the CPU's red
frames on the west wall, the big lamp-panel console facing the doors with
its desk wing and operator's chair, two 1052 printer-keyboards on their
stands beside it, card reader, line printer and disk drives in the middle,
work desks by the door, a rack of reels and filing cabinets on the east
wall.

Everything this tool adds is named ``Rooms/...``; it takes away what it
added before and what it replaces (the corridor's south wall, cut now for
the doorways, and the door pictures on it), so running it again rebuilds
the rooms from the map as the user left it otherwise.

    python3 tools/make_office_floor.py

Lighting comes in two versions. ``volumes`` (the default): light volumes
(editor.things.LightVolume), flat boxes tiling the room and the corridors,
each lit from above its middle -- an even light, like the photographs'; the
corridor's own point lights are switched off (not removed). ``points``:
point lights over the room, the corridor's point lights on. ``--out``
writes the result to another map:

    python3 tools/make_office_floor.py --lighting points \
        --out maps/Office_Floor_Points.json
"""
import argparse
import copy
import json
import math
import os
import sys
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
sys.path.insert(0, ROOT)
import make_office_pack  # noqa: E402

MAP = os.path.join(ROOT, 'maps', 'Office_Floor.json')
PREFIX = 'Rooms/'
FACES = ('north', 'south', 'east', 'west', 'top', 'down')

FLOOR = 16.0                 # the corridor's floor top
CEILING = 176.0              # the ceiling's underside
WALL_TOP = 232.0
T = 32.0                     # wall thickness
TILE = 32.0                  # one ceiling tile (ceiling_tile.png at 64 per repeat)

# The corridor's south wall (x -480..864, z -448..-416) and its doorways.
SOUTH_WALL = (-480.0, 864.0, -448.0, -416.0)
DOOR_TOP = 156.0
DOORWAYS = [(-324.0, -252.0), (-36.0, 36.0), (256.0, 328.0), (544.0, 616.0)]

# The machine room, interior.
RX0, RX1, RZ0, RZ1 = -80.0, 672.0, -960.0, -448.0
#: Where the south wall is cut between the conference room and the machine
#: room: the middle of the wall between them.
SPLIT_X = RX0 - 16.0


def _id(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, 'fio/Office_Corridor/' + name))


def brush(name, lo, hi, tex='default.png', **extra):
    """An axis-aligned box from *lo* to *hi*; *tex* a texture for every face
    or a ``{face: texture}`` dict (the rest default.png)."""
    textures = {f: 'default.png' for f in FACES}
    if isinstance(tex, dict):
        textures.update(tex)
    else:
        textures = {f: tex for f in FACES}
    b = {'name': PREFIX + name,
         'pos': [(lo[i] + hi[i]) / 2 for i in range(3)],
         'size': [hi[i] - lo[i] for i in range(3)],
         'textures': textures, 'lock': True, 'id': _id(name)}
    b.update(extra)
    return b


def tiled(size_u, size_v, per):
    return [round(size_u / per, 3), round(size_v / per, 3)]


def box_tiling(lo, hi, per, faces=FACES):
    """``uv_scale`` for *faces* of the box *lo*..*hi*: *per* units a repeat."""
    dx, dy, dz = (hi[i] - lo[i] for i in range(3))
    extent = {'north': (dx, dy), 'south': (dx, dy), 'east': (dz, dy), 'west': (dz, dy),
              'top': (dx, dz), 'down': (dx, dz)}
    return {f: tiled(*extent[f], per) for f in faces}


def frame_brush(name, lo, hi):
    """A piece of a door frame: painted steel on every face."""
    return brush(name, lo, hi, FRAME, uv_scale=box_tiling(lo, hi, FRAME_TILE))


# --- what replaces the corridor's south wall ---------------------------------

#: The doorways' steel frames: the jambs and head lining the opening, the
#: threshold under it, and a casing round it on both faces of the wall,
#: CASING wide and standing CASING_DEPTH proud.
FRAME = 'door_frame.png'
FRAME_TILE = 32.0
CASING = 6.0
CASING_DEPTH = 1.5


def south_wall():
    x0, x1, z0, z1 = SOUTH_WALL
    out = []
    edges = [x0] + [v for d in DOORWAYS for v in d] + [x1]
    segments = []
    for i in range(0, len(edges), 2):
        a, b = edges[i], edges[i + 1]
        # Split where the conference room meets the machine room (the middle
        # of the wall between them): brick on the one side only.
        if a < SPLIT_X < b:
            segments += [('South_Wall_%d' % (i // 2), a, SPLIT_X),
                         ('South_Wall_%db' % (i // 2), SPLIT_X, b)]
        else:
            segments.append(('South_Wall_%d' % (i // 2), a, b))
    for name, a, b in segments:
        # The wall's ends in the doorways are the frame's jambs.
        tex = {f: 'default.png' for f in FACES}
        tex['east'] = tex['west'] = FRAME
        lo, hi = (a, -16.0, z0), (b, WALL_TOP, z1)
        jambs = tuple(f for f, at in (('east', b), ('west', a)) if at != SPLIT_X)
        for f in ('east', 'west'):
            if f not in jambs:
                tex[f] = 'default.png'
        out.append(brush(name, lo, hi, tex, uv_scale=box_tiling(lo, hi, FRAME_TILE, jambs)))
    for k, (a, b) in enumerate(DOORWAYS):
        head = {f: 'default.png' for f in FACES}
        head['down'] = FRAME
        lo, hi = (a, DOOR_TOP, z0), (b, WALL_TOP, z1)
        out.append(brush('Lintel_%d' % k, lo, hi, head,
                         uv_scale=box_tiling(lo, hi, FRAME_TILE, ('down',))))
        out.append(frame_brush('Threshold_%d' % k, (a, -16.0, z0), (b, FLOOR, z1)))
        out += door_casing(k, a, b)
    return out


def door_casing(k, a, b):
    """The casing round doorway *k* (x *a*..*b*) on both faces of the wall:
    two legs and a head across them."""
    _, _, z0, z1 = SOUTH_WALL
    out = []
    for side, (lo, hi) in (('N', (z1, z1 + CASING_DEPTH)), ('S', (z0 - CASING_DEPTH, z0))):
        name = 'Casing_%d%s_' % (k, side)
        out.append(frame_brush(name + 'W', (a - CASING, FLOOR, lo), (a, DOOR_TOP, hi)))
        out.append(frame_brush(name + 'E', (b, FLOOR, lo), (b + CASING, DOOR_TOP, hi)))
        out.append(frame_brush(name + 'Head', (a - CASING, DOOR_TOP, lo),
                               (b + CASING, DOOR_TOP + CASING, hi)))
    return out


def doors():
    """The door leaves, closed in their doorways: the office door on both
    faces, its edges dark. Real doors on hinges: each hangs from its east
    edge and swings 90 degrees away from whoever opens it (use), stays open
    a few seconds and swings shut."""
    out = []
    zc = (SOUTH_WALL[2] + SOUTH_WALL[3]) / 2
    for k, (a, b) in enumerate(DOORWAYS):
        tex = {f: 'black.jpeg' for f in FACES}
        tex['north'] = tex['south'] = 'office_door.png'
        # Both faces map u along +X, so the handle (on the texture's left)
        # is at the west end from either side: the leaf hangs from its east
        # end, away from the handle.
        leaf = brush('Door_S%d' % k, (a, FLOOR, zc - 3.0), (b, DOOR_TOP, zc + 3.0), tex)
        leaf.update({'is_door': True, 'door_mode': 'swing', 'door_hinge': 'max',
                     'door_swing_angle': 90.0, 'door_swing_side': 'away',
                     'door_speed': 150.0, 'open_time': 4.0, 'door_locked': False,
                     'door_auto_open': False})
        out.append(leaf)
    return out


# --- the long corridor's dolly zoom -----------------------------------------

#: Over the long corridor's east stretch, east of the junction the player
#: starts by: walking east, the view widens and the end wall shrinks away --
#: the corridor grows longer (engine.dolly_zoom). Once, east: the first walk
#: east only -- walking west through it sets nothing off.
DOLLY_X = (128.0, 812.0)


def dolly_trigger():
    sys.path.insert(0, ROOT)
    from engine.brush_kinds import make_trigger
    b = brush('Dolly_Trigger', (DOLLY_X[0], FLOOR, -410.0), (DOLLY_X[1], CEILING - 8.0, -198.0))
    b['lock'] = False
    make_trigger(b)
    b.update({'trigger_type': 'Once', 'trigger_poll_interval': 0.1,
              'trigger_activation': 'touch', 'trigger_action': 'target',
              'dolly_zoom': True, 'dolly_strength': 1.4, 'dolly_max_fov': 130.0, 'dolly_direction': 'east',
              'dolly_ease_in': 96.0, 'dolly_return_time': 0.8})
    return b


# --- the machine room --------------------------------------------------------

def machine_room():
    out = []
    w, d = RX1 - RX0, RZ1 - RZ0
    floor = {f: 'default.png' for f in FACES}
    floor['top'] = 'raised_floor.png'
    out.append(brush('S360_Floor', (RX0, -16.0, RZ0), (RX1, FLOOR, RZ1), floor,
                     uv_scale={'top': tiled(w, d, 64.0)}))
    ceiling = {f: 'default.png' for f in FACES}
    ceiling['down'] = 'ceiling_tile.png'
    out.append(brush('S360_Ceiling', (RX0, CEILING, RZ0), (RX1, CEILING + 16.0, RZ1),
                     ceiling, uv_scale={'down': tiled(w, d, 64.0)}))
    out.append(brush('S360_Wall_W', (RX0 - T, -16.0, RZ0 - T), (RX0, WALL_TOP, RZ1)))
    out.append(brush('S360_Wall_E', (RX1, -16.0, RZ0 - T), (RX1 + T, WALL_TOP, RZ1)))
    out.append(brush('S360_Wall_S', (RX0 - T, -16.0, RZ0 - T), (RX1 + T, WALL_TOP, RZ0)))
    # Fluorescent panels, 2 by 4 feet (32 by 64), in rows across the room,
    # each filling two ceiling tiles exactly. The tile grid (32 square, two
    # tiles to a repeat of ceiling_tile.png) runs from the ceiling face's UV
    # origin: its west edge in x, its north edge in z (v runs along -Z).
    k = 0
    for i in range(2, int((RX1 - RX0) // TILE), 4):
        x0 = RX0 + i * TILE
        for j in range(1, int((RZ1 - RZ0) // TILE) - 2, 4):
            z1 = RZ1 - j * TILE
            out.append(brush('S360_Lamp_%02d' % k, (x0, CEILING - 1.0, z1 - 2.0 * TILE),
                             (x0 + TILE, CEILING, z1), 'default.png',
                             shader='Glow', colour=[1.0, 0.99, 0.95], glow_intensity=1.6))
            k += 1
    return out



# --- the conference room -----------------------------------------------------

#: Behind the westmost door: the building's corner. Its west and south sides
#: are glass from floor to ceiling, black mullions, the city outside (the
#: PlayerStart's sky panorama, tools/make_city_panorama.py). Dark brick on
#: the other two walls, a black acoustic ceiling higher than the corridor's,
#: a glossy black marble floor, and on the east wall a curved LED wall with
#: smoke drifting over it.
CX0, CX1, CZ0, CZ1 = -464.0, -112.0, -960.0, -448.0
CONF_CEILING = 216.0
BRICK = 'dark_brick.png'
BRICK_TILE = 64.0
ANODISED = 'anodised_black.png'
#: Window glass: clear, a faint cool tint, a little reflection at a slant.
WINDOW_GLASS = {'shader': 'Glass', 'glass_color': [0.92, 0.97, 1.0], 'glass_opacity': 0.05,
                'glass_distortion': 0.04, 'glass_refraction': 1.05, 'glass_roughness': 0.0,
                'glass_fresnel': 0.25}
MULLION_STEP = 64.0
MULLION = 4.0                # a mullion's width (about 7 cm)


def anodised(name, lo, hi):
    return brush(name, lo, hi, ANODISED, uv_scale=box_tiling(lo, hi, 32.0))


def conference_shell():
    out = []
    # The floor stops at the glass; outside is the drop to the street.
    lo, hi = (CX0 - 6.0, -16.0, CZ0 - 6.0), (CX1, FLOOR, CZ1)
    floor = {f: 'black.jpeg' for f in FACES}
    floor['top'] = 'conference_floor.png'
    out.append(brush('Conf_Floor', lo, hi, floor,
                     uv_scale={'top': tiled(hi[0] - lo[0], hi[2] - lo[2], 400.0 / 6.0)}))
    lo, hi = (CX0 - 6.0, CONF_CEILING, CZ0 - 6.0), (CX1, WALL_TOP, CZ1)
    ceiling = {f: 'black.jpeg' for f in FACES}
    ceiling['down'] = 'acoustic_black.png'
    out.append(brush('Conf_Ceiling', lo, hi, ceiling,
                     uv_scale={'down': tiled(hi[0] - lo[0], hi[2] - lo[2], 64.0)}))
    # Glass: the south side, then the west, each pane between two mullions.
    for side in ('S', 'W'):
        a0, a1 = (CX0, CX1) if side == 'S' else (CZ0, CZ1)
        n = max(1, int(round((a1 - a0) / MULLION_STEP)))
        cuts = [a0 + (a1 - a0) * i / n for i in range(n + 1)]
        for i in range(n):
            u0 = cuts[i] + (MULLION / 2 if i else MULLION)
            u1 = cuts[i + 1] - (MULLION / 2 if i < n - 1 else 0.0)
            if side == 'S':
                lo, hi = (u0, FLOOR + 3.0, CZ0 - 3.0), (u1, CONF_CEILING - 4.0, CZ0 - 2.0)
            else:
                lo, hi = (CX0 - 3.0, FLOOR + 3.0, u0), (CX0 - 2.0, CONF_CEILING - 4.0, u1)
            out.append(brush('Conf_Glass_%s%02d' % (side, i), lo, hi, 'default.png', **WINDOW_GLASS))
        for i, u in enumerate(cuts):
            if side == 'W' and i == len(cuts) - 1:
                continue            # the brick wall's end
            if side == 'S':
                lo, hi = (u - MULLION / 2, FLOOR, CZ0 - 5.0), (u + MULLION / 2, CONF_CEILING, CZ0)
                if i == 0:
                    lo = (CX0 - 5.0, FLOOR, CZ0 - 5.0)
            else:
                lo, hi = (CX0 - 5.0, FLOOR, u - MULLION / 2), (CX0, CONF_CEILING, u + MULLION / 2)
            out.append(anodised('Conf_Mullion_%s%02d' % (side, i), lo, hi))
        # Sill and head, the length of the side.
        if side == 'S':
            sill = ((CX0 - 5.0, FLOOR, CZ0 - 5.0), (CX1, FLOOR + 3.0, CZ0))
            head = ((CX0 - 5.0, CONF_CEILING - 4.0, CZ0 - 5.0), (CX1, CONF_CEILING, CZ0))
        else:
            sill = ((CX0 - 5.0, FLOOR, CZ0), (CX0, FLOOR + 3.0, CZ1))
            head = ((CX0 - 5.0, CONF_CEILING - 4.0, CZ0), (CX0, CONF_CEILING, CZ1))
        out.append(anodised('Conf_Sill_' + side, *sill))
        out.append(anodised('Conf_Head_' + side, *head))
    return out


def conference_brick(b):
    """Dark brick on *b*'s faces that look into the conference room."""
    x, y, z = b['pos']
    sx, sy, sz = b['size']
    lo = (x - sx / 2, y - sy / 2, z - sz / 2)
    hi = (x + sx / 2, y + sy / 2, z + sz / 2)
    scale = dict(b.get('uv_scale') or {})
    faces = []
    if abs(lo[2] - CZ1) < 0.5 and hi[0] > CX0 and lo[0] < CX1:
        faces.append('south')
    if abs(lo[0] - CX1) < 0.5 and hi[2] > CZ0 and lo[2] < CZ1:
        faces.append('west')
    angle = dict(b.get('uv_angle') or {})
    for f in faces:
        b['textures'][f] = BRICK
        scale.update(box_tiling(lo, hi, BRICK_TILE, (f,)))
        if f in ('east', 'west'):
            angle[f] = 90.0          # U runs up a side face: courses level
    if faces:
        b['uv_scale'] = scale
    if angle:
        b['uv_angle'] = angle
    return b


def _led_path():
    """The screen's face, seen from above, as (start point, heading, length)
    pieces from its south end: up the east wall, round the north-east corner
    on a wide curve, a short way along the north wall."""
    ex, nz = CX1 - LED_SETBACK, CZ1 - LED_SETBACK
    r = LED_RADIUS
    pieces = [((ex, LED_SOUTH_Z), 0.0, (nz - r) - LED_SOUTH_Z)]
    step = 90.0 / LED_ARC_PANELS
    centre = (ex - r, nz - r)
    for k in range(LED_ARC_PANELS):
        a0, a1 = math.radians(step * k), math.radians(step * (k + 1))
        p0 = (centre[0] + r * math.cos(a0), centre[1] + r * math.sin(a0))
        p1 = (centre[0] + r * math.cos(a1), centre[1] + r * math.sin(a1))
        pieces.append((p0, step * (k + 0.5), math.hypot(p1[0] - p0[0], p1[1] - p0[1])))
    pieces.append(((ex - r, nz), 90.0, (ex - r) - LED_WEST_X))
    return pieces


def led_wall():
    """The LED wall: one picture across every piece of the path, each piece
    a thin panel turned to face the room (its west face the screen; a turn
    of phi degrees about +Y faces it phi round from west towards south)."""
    from engine.brush_geometry import rotate_brush
    pieces = _led_path()
    total = sum(length for _p, _h, length in pieces)
    height = total / LED_ASPECT
    y0 = LED_Y0
    out, done = [], 0.0
    for k, ((px, pz), heading, length) in enumerate(pieces):
        phi = math.radians(heading)
        # Along the path: north at heading 0, west at 90.
        along = (-math.sin(phi), math.cos(phi))
        back = (math.cos(phi), math.sin(phi))          # into the wall
        mid = (px + along[0] * length / 2.0 + back[0] * LED_DEPTH / 2.0,
               pz + along[1] * length / 2.0 + back[1] * LED_DEPTH / 2.0)
        w = length + 0.5                                # a hair over: no seams
        lo = (mid[0] - LED_DEPTH / 2.0, y0, mid[1] - w / 2.0)
        hi = (mid[0] + LED_DEPTH / 2.0, y0 + height, mid[1] + w / 2.0)
        tex = {f: 'black.jpeg' for f in FACES}
        tex['west'] = LED_TEXTURE
        # Slice of the picture: the path runs right to left for someone
        # facing it, so its far end is the picture's left.
        u = (done if LED_FLIP else total - done - length) / total
        b = brush('LED_Panel_%02d' % k, lo, hi, tex,
                  uv_scale={'west': [length / total, 1.0]},
                  uv_shift={'west': [u, 0.0]},
                  uv_angle={'west': LED_UV_ANGLE})
        rotate_brush(b, -heading, (0.0, 1.0, 0.0))
        for key in [key for key in b if key.startswith('_')]:
            del b[key]
        out.append(b)
        done += length
    return out


#: The LED wall's path: set LED_SETBACK off both walls, from z LED_SOUTH_Z
#: on the east wall round a curve of LED_RADIUS to x LED_WEST_X on the north
#: wall (clear of the door's casing); as tall as the picture's shape makes
#: it, from LED_Y0 up.
LED_SETBACK = 4.0
LED_SOUTH_Z = -856.0
LED_RADIUS = 100.0
LED_ARC_PANELS = 12
LED_WEST_X = -238.0
LED_ASPECT = 400.0 / 150.0
LED_Y0 = 22.0
LED_TEXTURE = 'led_smoke.gif'
LED_DEPTH = 3.0


#: Whether the picture's U runs against the panels' order (set from a look).
LED_FLIP = True
#: A turned face's U runs up it: the picture turned a quarter to lie flat.
LED_UV_ANGLE = 90.0


def conference_room():
    return conference_shell() + led_wall()


def conference_furnish(things):
    # The boardroom table, its length across the room towards the LED wall.
    tx, tz = -322.0, -660.0
    things.model('Conf_Table', 'Boardroom_Table.obj', tx, tz, yaw=90.0)
    for k, x in enumerate((-390.0, -345.0, -299.0, -254.0)):
        things.model('Conf_Chair_N%d' % k, 'Executive_Chair.obj', x, tz + 64.0, yaw=180.0)
        things.model('Conf_Chair_S%d' % k, 'Executive_Chair.obj', x, tz - 64.0)
    things.model('Conf_Chair_Head', 'Executive_Chair.obj', tx - 142.0 + 8.0, tz, yaw=90.0)
    # The lounge by the south windows: a sofa with its back to the glass,
    # two armchairs, a marble coffee table.
    things.model('Conf_Sofa', 'Leather_Sofa.obj', -300.0, CZ0 + 34.0)
    things.model('Conf_Armchair_W', 'Leather_Armchair.obj', -398.0, -862.0, yaw=90.0)
    things.model('Conf_Armchair_E', 'Leather_Armchair.obj', -202.0, -862.0, yaw=-90.0)
    things.model('Conf_Coffee_Table', 'Coffee_Table.obj', -300.0, -868.0)
    for k, (x, z) in enumerate(((CX0 + 26.0, CZ0 + 26.0), (CX0 + 26.0, CZ1 - 30.0),
                                (CX1 - 26.0, CZ0 + 26.0))):
        things.model('Conf_Plant_%d' % k, 'plants/Retro_Rubber_Plant.obj', x, z)
    # The LED wall's light on the room: blue and violet, low and wide.
    things.lamp('LED_Spill_0', CX1 - 80.0, 110.0, -740.0, radius=300.0, intensity=0.6,
                colour=[110, 140, 255])
    things.lamp('LED_Spill_1', CX1 - 110.0, 110.0, -560.0, radius=300.0, intensity=0.6,
                colour=[170, 110, 255])


def conference_lights(out):
    """A linear pendant over the table: a warm strip."""
    out.append(brush('Conf_Pendant', (-412.0, CONF_CEILING - 34.0, -664.0),
                     (-232.0, CONF_CEILING - 31.0, -656.0), 'default.png',
                     shader='Glow', colour=[1.0, 0.86, 0.66], glow_intensity=2.2))
    for k, x in enumerate((-400.0, -244.0)):
        out.append(anodised('Conf_Pendant_Rod_%d' % k, (x - 0.5, CONF_CEILING - 31.0, -660.5),
                            (x + 0.5, CONF_CEILING, -659.5)))
    # Downlights over the lounge, small and warm.
    for k, x in enumerate((-380.0, -300.0, -220.0)):
        out.append(brush('Conf_Downlight_%d' % k, (x - 5.0, CONF_CEILING - 1.0, -872.0),
                         (x + 5.0, CONF_CEILING, -862.0), 'default.png',
                         shader='Glow', colour=[1.0, 0.9, 0.75], glow_intensity=2.0))
    return out


# --- the fishbowls ------------------------------------------------------------

#: The east corridor widened: an open area east of it (x 832..AX1, z
#: AZ0..AZ1), polished concrete underfoot, and against its east wall two
#: glass-walled meeting rooms -- "fishbowls" -- black framed, frameless glass
#: doors on their west sides, a round table and four chairs in each.
AX1, AZ0, AZ1 = 1312.0, 0.0, 576.0
EAST_WALL = (832.0, 864.0, -416.0, 1088.0)
FISHBOWLS = [(1072.0, 1312.0, 32.0, 272.0), (1072.0, 1312.0, 304.0, 544.0)]
FB_FRAME = 3.0
FB_STEP = 60.0
FB_DOOR = 54.0
PARTITION_GLASS = {'shader': 'Glass', 'glass_color': [0.94, 0.98, 1.0], 'glass_opacity': 0.05,
                   'glass_distortion': 0.05, 'glass_refraction': 1.05, 'glass_roughness': 0.0,
                   'glass_fresnel': 0.3}


def open_area():
    out = []
    x0, x1, z0, z1 = EAST_WALL
    # The corridor's east wall, cut for the area.
    out.append(brush('East_Wall_S', (x0, -16.0, z0), (x1, WALL_TOP, AZ0)))
    out.append(brush('East_Wall_N', (x0, -16.0, AZ1), (x1, WALL_TOP, z1)))
    lo, hi = (x0, -16.0, AZ0), (AX1, FLOOR, AZ1)
    floor = {f: 'default.png' for f in FACES}
    floor['top'] = 'concrete02.png'
    out.append(brush('Area_Floor', lo, hi, floor,
                     uv_scale={'top': tiled(hi[0] - lo[0], hi[2] - lo[2], 128.0)}))
    lo, hi = (x0, CEILING, AZ0), (AX1, CEILING + 16.0, AZ1)
    ceiling = {f: 'default.png' for f in FACES}
    ceiling['down'] = 'ceiling_tile.png'
    out.append(brush('Area_Ceiling', lo, hi, ceiling,
                     uv_scale={'down': tiled(hi[0] - lo[0], hi[2] - lo[2], 64.0)}))
    out.append(brush('Area_Wall_S', (x0, -16.0, AZ0 - T), (AX1 + T, WALL_TOP, AZ0)))
    out.append(brush('Area_Wall_N', (x0, -16.0, AZ1), (AX1 + T, WALL_TOP, AZ1 + T)))
    out.append(brush('Area_Wall_E', (AX1, -16.0, AZ0), (AX1 + T, WALL_TOP, AZ1)))
    # Ceiling panels on the tile grid, two tiles each, as in the machine room.
    k = 0
    for i in range(1, int((AX1 - x0) // TILE) - 1, 4):
        px = x0 + i * TILE
        for j in range(1, int((AZ1 - AZ0) // TILE) - 1, 4):
            pz = AZ1 - j * TILE
            out.append(brush('Area_Lamp_%02d' % k, (px, CEILING - 1.0, pz - 2.0 * TILE),
                             (px + TILE, CEILING, pz), 'default.png',
                             shader='Glow', colour=[1.0, 0.99, 0.95], glow_intensity=1.6))
            k += 1
    for n, bowl in enumerate(FISHBOWLS):
        out += fishbowl(n, *bowl)
    return out


def fishbowl(n, x0, x1, z0, z1):
    """Glass on the west, north and south sides (the area's east wall the
    fourth), black frames: posts at the corners and between the panes,
    tracks along the floor and the ceiling; a door in the west side."""
    out = []
    f = FB_FRAME
    name = 'Fishbowl_%d_' % n
    door_z = ((z0 + z1) / 2.0 - FB_DOOR / 2.0, (z0 + z1) / 2.0 + FB_DOOR / 2.0)
    sides = [('W', x0, z0, z1), ('S', z0, x0, x1), ('N', z1, x0, x1)]
    for side, at, a0, a1 in sides:
        if side == 'W':
            spans = [(a0, door_z[0]), (door_z[1], a1)]
        else:
            spans = [(a0, a1)]
        posts = []
        for s0, s1 in spans:
            m = max(1, int(round((s1 - s0) / FB_STEP)))
            posts += [s0 + (s1 - s0) * i / m for i in range(m + 1)]
            for i in range(m):
                u0 = s0 + (s1 - s0) * i / m + f / 2.0
                u1 = s0 + (s1 - s0) * (i + 1) / m - f / 2.0
                if side == 'W':
                    lo, hi = (at - 0.5, FLOOR + f, u0), (at + 0.5, CEILING - f, u1)
                else:
                    lo, hi = (u0, FLOOR + f, at - 0.5), (u1, CEILING - f, at + 0.5)
                out.append(brush(name + 'Glass_%s%d_%d' % (side, len(posts), i), lo, hi,
                                 'default.png', **PARTITION_GLASS))
        for i, u in enumerate(sorted(set(posts))):
            if side == 'W':
                lo, hi = (at - f / 2, FLOOR, u - f / 2), (at + f / 2, CEILING, u + f / 2)
            else:
                lo, hi = (u - f / 2, FLOOR, at - f / 2), (u + f / 2, CEILING, at + f / 2)
            out.append(anodised(name + 'Post_%s%02d' % (side, i), lo, hi))
        # Tracks.
        if side == 'W':
            out.append(anodised(name + 'Head_W', (at - f / 2, CEILING - f, a0), (at + f / 2, CEILING, a1)))
            for k, (s0, s1) in enumerate(spans):
                out.append(anodised(name + 'Track_W%d' % k, (at - f / 2, FLOOR, s0), (at + f / 2, FLOOR + f, s1)))
        else:
            out.append(anodised(name + 'Head_' + side, (a0, CEILING - f, at - f / 2), (a1, CEILING, at + f / 2)))
            out.append(anodised(name + 'Track_' + side, (a0, FLOOR, at - f / 2), (a1, FLOOR + f, at + f / 2)))
    # The door: a frameless glass leaf, hung from its north edge.
    leaf = brush(name + 'Door', (x0 - 0.6, FLOOR + 1.0, door_z[0] + f / 2 + 0.5),
                 (x0 + 0.6, CEILING - f - 1.0, door_z[1] - f / 2 - 0.5), 'default.png',
                 **PARTITION_GLASS)
    leaf['lock'] = False
    leaf.update({'is_door': True, 'door_mode': 'swing', 'door_hinge': 'max',
                 'door_swing_angle': 90.0, 'door_swing_side': 'away',
                 'door_speed': 150.0, 'open_time': 4.0, 'door_locked': False,
                 'door_auto_open': False})
    out.append(leaf)
    # A pull handle on the door's free edge: a black bar, both faces.
    return out


def area_furnish(things):
    for n, (x0, x1, z0, z1) in enumerate(FISHBOWLS):
        cx, cz = (x0 + x1) / 2.0 + 6.0, (z0 + z1) / 2.0
        things.model('Fishbowl_%d_Table' % n, 'Round_Meeting_Table.obj', cx, cz)
        for k, (dx, dz, yaw) in enumerate(((0.0, -44.0, 0.0), (0.0, 44.0, 180.0),
                                           (-44.0, 0.0, 90.0), (44.0, 0.0, -90.0))):
            things.model('Fishbowl_%d_Chair_%d' % (n, k), 'Meeting_Chair.obj',
                         cx + dx, cz + dz, yaw=yaw + (7.0 * k - 10.0))
        things.model('Fishbowl_%d_Plant' % n, 'plants/Retro_Rubber_Plant.obj', x1 - 24.0,
                     z1 - 24.0 if n == 0 else z0 + 24.0)
    # A waiting corner by the corridor: two leather armchairs and a plant.
    things.model('Area_Armchair_0', 'Leather_Armchair.obj', 900.0, AZ1 - 34.0, yaw=180.0)
    things.model('Area_Armchair_1', 'Leather_Armchair.obj', 970.0, AZ1 - 34.0, yaw=180.0)
    things.model('Area_Plant_0', 'plants/Retro_Rubber_Plant.obj', 1030.0, AZ1 - 26.0)
    things.model('Area_Plant_1', 'plants/Retro_Rubber_Plant.obj', 1030.0, AZ0 + 26.0)


# --- props -----------------------------------------------------------------

def load_templates(data):
    prop = next(t for t in data['things'] if t['type'] == 'prop')
    light = next(t for t in data['things'] if t['type'] == 'light')
    return prop, light


#: Desk things a hand picks up: mugs, cups, clipboards and small ashtrays
#: (by model file name), with their mass in the physics' units (an oil drum
#: is 20). A little grip, so a mug set down does not skate off a desk.
CARRIED = (('Mug_', 1.0), ('Cup_And_Saucer', 1.0), ('Clipboard_', 1.0), ('Ashtray_', 1.5))
#: Floor-standing things a shove knocks over (``topples``), and that stand
#: up again in the player's hands: the pedestal ashtrays.
TOPPLED = (('Ashtray_Pedestal_', 8.0),)
#: The clipboard hung on its nail stays put: with gravity it would drop
#: off the wall as the map loads.
FIXED = ('Clipboard_Hanging.obj',)


def physics_of(path):
    """The physics settings a model at *path* is placed with, or None for a
    model that stays a plain Prop."""
    base = path.replace('\\', '/').rsplit('/', 1)[-1]
    if base in FIXED:
        return None
    for prefix, mass in TOPPLED:
        if base.startswith(prefix):
            return {'mass': mass, 'topples': True, 'friction': 0.6}
    for prefix, mass in CARRIED:
        if base.startswith(prefix):
            return {'mass': mass, 'friction': 0.6, 'carry_distance': 40}
    return None


class Things:
    def __init__(self, prop, light):
        self.prop, self.light, self.out = prop, light, []

    def model(self, name, path, x, z, yaw=0.0, y=FLOOR, **props):
        """A model Prop; a model the hand picks up or a shove knocks over
        (:func:`physics_of`) becomes a physics prop instead."""
        physics = physics_of(path)
        if physics is not None:
            return self.physics_model(name, path, x, z, yaw=yaw, y=y, **{**physics, **props})
        t = copy.deepcopy(self.prop)
        pid = _id(name)
        t['pos'] = [round(x, 3), round(y, 3), round(z, 3)]
        p = t['properties']
        p.update({'model_path': 'assets/models/' + path, 'scale': [1, 1, 1],
                  'rotation': [0, float(yaw), 0], 'id': pid, 'name': PREFIX + name,
                  'no_collision': False})
        p.update(props)
        t['io_connections'] = []
        if 'id' in t:
            t['id'] = pid
        self.out.append(t)
        return t

    #: A physics prop's properties beside its model (editor prop_physics):
    #: it sits under gravity, can be pushed and carried, and keeps upright.
    PHYSICS = {
        'collision_shape': 'aabb', 'render_mode': 'model', 'sprite_path': 'assets/sprites/pickup.png',
        'sprite_size': [32, 32], 'collision_size': [0, 0, 0], 'physics_enabled': True, 'no_collision': False,
        'gravity': True, 'friction': 0.3, 'linear_damping': 0.6, 'angular_damping': 0.8,
        'carry_distance': 55, 'carry_offset': [0, -6, 0], 'drop_velocity': 0, 'drop_angular_velocity': [0, 0, 0],
        'disabled': False, 'hidden': False, 'carry_enabled': True, 'carry_reach': 110,
        'collect_enabled': False, 'collect_type': 'health', 'collect_value': 25, 'collect_activation': 'walk_over',
        'collect_collected': False, 'collect_respawns': False, 'collect_respawn_time': 20.0,
        'collect_key_name': 'blue_key', 'collect_item': 'gun1', 'collect_custom_sprite': '', 'topples': False,
        'rotate_enabled': False, 'rotate_mode': 'continuous', 'rotate_axis': 'auto', 'rotate_speed': 90.0,
        'rotate_angle': 90.0, 'rotate_ease': 0.6, 'rotate_autostart': False, 'io_enabled': True}

    def physics_model(self, name, path, x, z, yaw=0.0, y=FLOOR, mass=12.0, **props):
        """A model the player can push about and pick up (a ``prop_physics``):
        a chair on castors, say. *mass* in the physics' units (an oil drum
        is 20); low friction and high damping, so it rolls a little and
        stops, and it does not topple."""
        pid = _id(name)
        p = dict(self.PHYSICS)
        p.update({'type': 'prop_physics', 'name': PREFIX + name, 'id': pid,
                  'model_path': 'assets/models/' + path, 'rotation': [0, float(yaw), 0],
                  'scale': [1, 1, 1], 'mass': float(mass)})
        p.update(props)
        t = {'type': 'prop_physics', 'pos': [round(x, 3), round(y, 3), round(z, 3)],
             'properties': p, 'io_connections': []}
        self.out.append(t)
        return t

    def volume(self, name, lo, hi, intensity=1.0, colour=(255, 252, 244), source=None):
        """A flat light volume filling the box *lo*..*hi*, lit from above
        its middle, SOURCE_Y high, or from the world point *source*."""
        pid = _id(name)
        centre = [round((a + b) / 2.0, 3) for a, b in zip(lo, hi)]
        size = [round(b - a, 3) for a, b in zip(lo, hi)]
        offset = ([0.0, round(SOURCE_Y - centre[1], 3), 0.0] if source is None
                  else [round(source[i] - centre[i], 3) for i in range(3)])
        self.out.append({
            'type': 'light_volume', 'pos': centre,
            'properties': {
                'type': 'light_volume', 'name': PREFIX + name, 'id': pid,
                'colour': list(colour), 'intensity': intensity, 'state': 'on',
                'volume_size': size,
                'source_offset': offset,
                'falloff': 'flat', 'casts_shadows': False, 'shadow_map_size': 0,
                'io_enabled': True},
            'io_connections': []})

    def lamp(self, name, x, y, z, radius=420.0, intensity=1.0, colour=None):
        t = copy.deepcopy(self.light)
        pid = _id(name)
        t['pos'] = [x, y, z]
        t['properties'].update({'id': pid, 'name': PREFIX + name, 'radius': radius,
                                'intensity': intensity, 'state': 'on'})
        if colour is not None:
            t['properties']['colour'] = list(colour)
        t['io_connections'] = []
        if 'id' in t:
            t['id'] = pid
        self.out.append(t)


#: Hub centres, collar fronts and rearmost z / lowest y of the reel
#: machines, as modelled (tools/make_reel_to_reel_test_map.py reads them).
REEL_MACHINES = {
    'tall': ('reel_mainframe_tall.glb', 97.0, (-22.0, 22.0), 151.0, 33.7, -30.5, -0.5),
    'wide': ('reel_mainframe_wide.glb', 125.0, (-27.0, 27.0), 142.0, 32.5, -28.5, -1.0),
}
REEL_BACK = -3.35

#: What each tape unit along the back wall is doing (until the tape mode
#: plays bursts and rewinds): reading (the take-up reel the faster, both the
#: same way), rewinding (fast, the other way), or idle. Reel colours: cream,
#: with a splash of orange and blue.
DRIVES = [
    ('tall', 'read', ('cream', 'cream')),
    ('wide', 'rewind', ('cream', 'orange')),
    ('tall', 'idle', ('cream', 'cream')),
    ('wide', 'read', ('blue', 'cream')),
    ('tall', 'read', ('cream', 'cream')),
    ('wide', 'idle', ('cream', 'cream')),
    ('tall', 'rewind', ('cream', 'blue')),
    ('wide', 'read', ('orange', 'cream')),
]


def tape_row(things):
    s = make_office_pack.TAPE
    x = RX0 + 12.0
    for k, (kind, mode, colours) in enumerate(DRIVES):
        path, width, hubs, hub_y, collar, back_z, foot_y = REEL_MACHINES[kind]
        w = width * s
        cx = x + w / 2
        z = RZ0 + 1.5 - back_z * s
        y = FLOOR - foot_y * s
        things.model('Tape_%d' % k, path, cx, z, y=y)
        reel_z = z + (collar - REEL_BACK) * s
        # Each drive its own pace: a fuller supply reel turns slower than
        # the take-up reel, both the same way.
        pace = 1.0 + 0.13 * ((k * 5) % 7) / 6.0
        speeds = {'read': (-70.0 * pace, -105.0 * pace),
                  'rewind': (520.0 * pace, 610.0 * pace),
                  'idle': (0.0, 0.0)}[mode]
        for side, (hx, colour, speed) in enumerate(zip(hubs, colours, speeds)):
            things.model('Tape_%d_Reel_%d' % (k, side), 'tape_reel_%s.glb' % colour,
                          cx + hx * s, reel_z, y=y + hub_y * s,
                          no_collision=True, rotate_enabled=speed != 0.0,
                          rotate_mode='continuous', rotate_axis='auto',
                          rotate_speed=speed, rotate_ease=1.0,
                          rotate_autostart=speed != 0.0)
        x += w + 4.0
    return x


#: Where two light volumes meet they stand this far apart: each softens out
#: over VOLUME_EDGE past its face (engine.shaders), the one as the other
#: comes in, so across the gap the two add up to one -- no seam.
from engine.shaders import VOLUME_EDGE  # noqa: E402

#: How high the volumes' sources are: 40 under the ceiling, over the
#: tallest machine. Nearer, each would light a hot spot on the ceiling
#: tiles over it; the ceiling now takes them at a broad slant.
SOURCE_Y = CEILING - 40.0

#: The door leaves stand in the 32-thick wall between the corridor and the
#: room (z -448..-416), out of both floors' boxes. The room's volumes reach
#: in to the leaves' south faces (z -435), the corridor's to their north
#: faces (z -429); each fades out inside the wall.
LEAF_SOUTH, LEAF_NORTH = -435.0, -429.0

#: The conference room's daylight: how bright, and the point it comes from.
DAYLIGHT = 1.0
DAYLIGHT_SOURCE = (-1100.0, 900.0, -1500.0)

#: How bright a doorway's own volume is: its floor is lit by the corridor's
#: or the room's as well.
DOORWAY_LIGHT = 0.7

#: The corridors' floors (x0, x1, z0, z1), as the map has them; the first's
#: south side taken in to the door leaves.
CORRIDORS = [(-480.0, 832.0, LEAF_NORTH, -192.0), (-96.0, 128.0, -192.0, 128.0),
             (608.0, 832.0, -192.0, 1088.0), (192.0, 608.0, 416.0, 640.0)]


def _cuts(a, b, step):
    n = max(1, int(round((b - a) / step)))
    return [a + (b - a) * i / n for i in range(n + 1)]


def _volumes(things, name, x0, x1, z0, z1, step_x, step_z, shared, intensity,
             top=CEILING, **light):
    """Tile the floor x0..x1, z0..z1 with volumes from floor to ceiling,
    *shared* the sides ('x0', 'x1', 'z0', 'z1') that meet another lit
    floor (set back half a gap there, as between the tiles)."""
    g = VOLUME_EDGE / 2.0
    xs, zs = _cuts(x0, x1, step_x), _cuts(z0, z1, step_z)
    k = 0
    for i in range(len(xs) - 1):
        for j in range(len(zs) - 1):
            lo_x = xs[i] + (g if i or 'x0' in shared else 0.0)
            hi_x = xs[i + 1] - (g if i < len(xs) - 2 or 'x1' in shared else 0.0)
            lo_z = zs[j] + (g if j or 'z0' in shared else 0.0)
            hi_z = zs[j + 1] - (g if j < len(zs) - 2 or 'z1' in shared else 0.0)
            things.volume('%s_%02d' % (name, k), (lo_x, FLOOR, lo_z),
                          (hi_x, top, hi_z), intensity, **light)
            k += 1


def volume_lights(things):
    """The room and the corridors lit by light volumes: the room one per
    ceiling panel (128 square), the corridors in lengths of about 220."""
    _volumes(things, 'S360_Volume', RX0, RX1, RZ0, LEAF_SOUTH, 128.0, 128.0, (), 1.0)
    # Corridor 1 meets corridor 2 (z1, x -96..128) and the east corridor
    # (z1, x 608..832) along its north side; corridor 2 and the east corridor
    # meet it along their south sides; the east corridor meets the north
    # stretch along its west side. A side shared only in part is set back
    # all along it -- a dim line 8 units wide by the wall, unseen.
    _volumes(things, 'Corridor_Volume_A', *CORRIDORS[0], 218.0, 224.0, ('z1',), 1.0)
    _volumes(things, 'Corridor_Volume_B', *CORRIDORS[1], 224.0, 160.0, ('z0',), 1.0)
    _volumes(things, 'Corridor_Volume_C', *CORRIDORS[2], 224.0, 213.0, ('z0', 'x0', 'x1'), 1.0)
    _volumes(things, 'Corridor_Volume_D', *CORRIDORS[3], 208.0, 224.0, ('x1',), 1.0)
    conference_volumes(things)
    # The fishbowl area, its west side meeting the east corridor.
    _volumes(things, 'Area_Volume', EAST_WALL[0], AX1, AZ0, AZ1, 240.0, 192.0, ('x0',), 1.0)
    # Each doorway its own, lit from over its middle: the jambs face along
    # the wall, side on to the corridor's and the room's sources (one jamb
    # of a doorway with its source behind it, unlit), but both face this.
    _, _, z0, z1 = SOUTH_WALL
    for k, (a, b) in enumerate(DOORWAYS):
        things.volume('Doorway_Volume_%d' % k, (a, FLOOR, z0), (b, DOOR_TOP, z1), DOORWAY_LIGHT)


def conference_volumes(things):
    """The conference room: daylight from the windows -- each volume lit
    from one point far out over the city to the south-west and high, so what
    faces the glass is lit and what faces away is in the room's shade -- and
    a dim warm fill from over each volume's middle."""
    _volumes(things, 'Conf_Daylight', CX0, CX1, CZ0, LEAF_SOUTH, 176.0, 171.0, (), DAYLIGHT,
             top=CONF_CEILING, colour=(236, 243, 255), source=DAYLIGHT_SOURCE)
    _volumes(things, 'Conf_Fill', CX0, CX1, CZ0, LEAF_SOUTH, 176.0, 171.0, (), 0.3,
             top=CONF_CEILING, colour=(255, 236, 214))


def furnish(things):
    end = tape_row(things)
    cm = make_office_pack.CM
    # Two control units at the east end of the tape row, then a third tape
    # unit model (no turning reels: a spare drive with its door shut).
    for k in range(2):
        things.model('Control_Unit_%d' % k, 'ibm360/ibm360_peripheral_control_cabinet.obj',
                     end + 20.0 + k * 40.0, RZ0 + 26.0, yaw=180.0)
    things.model('Tape_Spare', 'ibm360/ibm360_magnetic_tape_drive.obj',
                 end + 120.0, RZ0 + 28.0, yaw=180.0)
    # The CPU: two red frames along the west wall, facing the room.
    for k, z in enumerate((-840.0, -740.0)):
        things.model('CPU_%d' % k, 'ibm360/ibm360_mainframe_cabinet.obj',
                     RX0 + 27.0, z, yaw=YAW_EAST)
    # The console, facing the doors, with its desk wing and chair.
    things.model('Console', 'ibm360/ibm360_control_console.obj', 120.0, -735.0, yaw=180.0)
    things.model('Console_Desk', 'Retro_Office_Desk.obj', 120.0, -690.0, yaw=DESK_YAW)
    things.model('Console_Chair', 'Retro_Chocolate_Swivel_Chair.obj', 120.0, -658.0,
                 yaw=180.0)
    # Two 1052 printer-keyboards on their stands, beside it.
    things.model('Keyboard_1052_0', 'IBM_1052_IO_Printer_Keyboard.obj', 215.0, -700.0)
    things.model('Keyboard_1052_1', 'IBM_1052_IO_Printer_Keyboard.obj', 290.0, -700.0)
    things.model('Operator_Console', 'ibm360/ibm360_operator_console.obj', 20.0, -690.0,
                 yaw=180.0)
    # Middle of the room: card reader, line printer, two disk drives.
    things.model('Card_Reader', 'ibm360/ibm360_card_reader.obj', 360.0, -800.0, yaw=180.0)
    things.model('Line_Printer', 'ibm360/ibm360_line_printer.obj', 430.0, -800.0, yaw=180.0)
    things.model('Disk_0', 'ibm360/ibm360_disk_storage_unit.obj', 500.0, -800.0, yaw=180.0)
    things.model('Disk_1', 'ibm360/ibm360_disk_storage_unit.obj', 545.0, -800.0, yaw=180.0)
    # East wall: the rack of reels and four filing cabinets.
    things.model('Reel_Rack', 'tape_reel_rack.obj', RX1 - 15.0, -830.0, yaw=YAW_WEST)
    for k in range(4):
        things.model('Files_%d' % k, 'Retro_Office_Filing_Cabinet.obj', RX1 - 20.0,
                     -700.0 + k * 29.0, yaw=FILES_YAW)
    # Work desks by the doors: two rows back to back, chairs pushed in.
    for k, x in enumerate((400.0, 475.0, 550.0)):
        things.model('Desk_N%d' % k, 'Retro_Office_Desk.obj', x, -590.0, yaw=DESK_YAW)
        things.model('Chair_N%d' % k, 'Retro_Chocolate_Swivel_Chair.obj', x, -560.0,
                     yaw=180.0)
        things.model('Desk_S%d' % k, 'Retro_Office_Desk.obj', x, -625.0,
                     yaw=DESK_YAW + 180.0)
        things.model('Chair_S%d' % k, 'Retro_Chocolate_Swivel_Chair.obj', x, -655.0)
    things.model('Plant_0', 'plants/Retro_Rubber_Plant.obj', RX1 - 30.0, RZ1 - 30.0)
    # Against the west wall, clear of the walk in from Door_S1.
    things.model('Plant_1', 'plants/Retro_Rubber_Plant.obj', RX0 + 30.0, -650.0)


def point_lights(things):
    """The room lit by point lights under its panels."""
    k = 0
    for x in (40.0, 300.0, 560.0):
        for z in (-560.0, -760.0, -900.0):
            things.lamp('S360_Light_%d' % k, x, CEILING - 12.0, z, radius=460.0,
                        intensity=1.0)
            k += 1


#: Turns (degrees about +Y) that face a model built facing -Z (the
#: System/360 machines) east or west, and the turns for the desk, built with
#: its sitter's side to -Z (its modesty panel at +Z), so DESK_YAW seats its
#: sitter to the north, and the filing cabinet, drawers to +Z. The swivel
#: chair faces +Z.
YAW_EAST = -90.0
YAW_WEST = 90.0
DESK_YAW = 180.0
FILES_YAW = -90.0


SKY_IMAGE = 'assets/backgrounds/city_day_panorama.webp'


def build(lighting='volumes', out=MAP):
    with open(MAP) as handle:
        data = json.load(handle)
    prop, light = load_templates(data)

    def ours(entry):
        name = entry.get('name') or entry.get('properties', {}).get('name') or ''
        return name.startswith(PREFIX)

    def replaced(b):
        """The corridor's own south wall and the door pictures on it."""
        x, y, z = b['pos']
        sx, sy, sz = b['size']
        lo = (x - sx / 2, z - sz / 2)
        hi = (x + sx / 2, z + sz / 2)
        if (lo[0], hi[0], lo[1], hi[1]) in (SOUTH_WALL, EAST_WALL):
            return True
        textures = set(b['textures'].values())
        return ('office_door.png' in textures and -432.0 <= lo[1] and hi[1] <= -414.0)

    data['brushes'] = [b for b in data['brushes'] if not ours(b) and not replaced(b)]
    data['things'] = [t for t in data['things'] if not ours(t)]
    shell = south_wall() + machine_room()
    for b in shell:
        conference_brick(b)
    data['brushes'] += (shell + doors() + [dolly_trigger()] + conference_room()
                        + conference_lights([]) + open_area())
    things = Things(prop, light)
    furnish(things)
    conference_furnish(things)
    area_furnish(things)
    # The city outside the conference room's windows.
    for t in data['things']:
        if t['type'] == 'playerstart' and t['properties'].get('primary', True):
            t['properties']['sky_image'] = SKY_IMAGE
    (volume_lights if lighting == 'volumes' else point_lights)(things)
    # The corridor's own point lights: on with points, off under volumes.
    for t in data['things']:
        if t['type'] == 'light':
            t['properties']['state'] = 'off' if lighting == 'volumes' else 'on'
    data['things'] += things.out
    with open(out, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    print('%s: %d brushes, %d things (%s)' % (os.path.relpath(out, ROOT), len(data['brushes']),
                                              len(data['things']), lighting))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--lighting', choices=('volumes', 'points'), default='volumes')
    parser.add_argument('--out', default=MAP, help='the map to write (default: in place)')
    args = parser.parse_args()
    build(args.lighting, os.path.abspath(args.out))
