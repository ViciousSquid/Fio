#!/usr/bin/env python3
"""Add the rooms off ``maps/Office_Corridor.json``: the System/360 machine room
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

    python3 tools/make_office_corridor_rooms.py

Lighting comes in two versions. ``volumes`` (the default): light volumes
(editor.things.LightVolume), flat boxes tiling the room and the corridors,
each lit from above its middle -- an even light, like the photographs'; the
corridor's own point lights are switched off (not removed). ``points``:
point lights over the room, the corridor's point lights on. ``--out``
writes the result to another map:

    python3 tools/make_office_corridor_rooms.py --lighting points \
        --out maps/Office_Corridor_Points.json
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

MAP = os.path.join(ROOT, 'maps', 'Office_Corridor.json')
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
    for i in range(0, len(edges), 2):
        a, b = edges[i], edges[i + 1]
        # The wall's ends in the doorways are the frame's jambs.
        tex = {f: 'default.png' for f in FACES}
        tex['east'] = tex['west'] = FRAME
        lo, hi = (a, -16.0, z0), (b, WALL_TOP, z1)
        out.append(brush('South_Wall_%d' % (i // 2), lo, hi, tex,
                         uv_scale=box_tiling(lo, hi, FRAME_TILE, ('east', 'west'))))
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


# --- props -----------------------------------------------------------------

def load_templates(data):
    prop = next(t for t in data['things'] if t['type'] == 'prop')
    light = next(t for t in data['things'] if t['type'] == 'light')
    return prop, light


class Things:
    def __init__(self, prop, light):
        self.prop, self.light, self.out = prop, light, []

    def model(self, name, path, x, z, yaw=0.0, y=FLOOR, **props):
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

    def volume(self, name, lo, hi, intensity=1.0):
        """A flat light volume filling the box *lo*..*hi*, lit from above
        its middle, SOURCE_Y high."""
        pid = _id(name)
        centre = [round((a + b) / 2.0, 3) for a, b in zip(lo, hi)]
        size = [round(b - a, 3) for a, b in zip(lo, hi)]
        self.out.append({
            'type': 'light_volume', 'pos': centre,
            'properties': {
                'type': 'light_volume', 'name': PREFIX + name, 'id': pid,
                'colour': [255, 252, 244], 'intensity': intensity, 'state': 'on',
                'volume_size': size,
                'source_offset': [0.0, round(SOURCE_Y - centre[1], 3), 0.0],
                'falloff': 'flat', 'casts_shadows': False, 'shadow_map_size': 0,
                'io_enabled': True},
            'io_connections': []})

    def lamp(self, name, x, y, z, radius=420.0, intensity=1.0):
        t = copy.deepcopy(self.light)
        pid = _id(name)
        t['pos'] = [x, y, z]
        t['properties'].update({'id': pid, 'name': PREFIX + name, 'radius': radius,
                                'intensity': intensity})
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


def _volumes(things, name, x0, x1, z0, z1, step_x, step_z, shared, intensity):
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
                          (hi_x, CEILING, hi_z), intensity)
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
    _volumes(things, 'Corridor_Volume_C', *CORRIDORS[2], 224.0, 213.0, ('z0', 'x0'), 1.0)
    _volumes(things, 'Corridor_Volume_D', *CORRIDORS[3], 208.0, 224.0, ('x1',), 1.0)
    # Each doorway its own, lit from over its middle: the jambs face along
    # the wall, side on to the corridor's and the room's sources (one jamb
    # of a doorway with its source behind it, unlit), but both face this.
    _, _, z0, z1 = SOUTH_WALL
    for k, (a, b) in enumerate(DOORWAYS):
        things.volume('Doorway_Volume_%d' % k, (a, FLOOR, z0), (b, DOOR_TOP, z1), DOORWAY_LIGHT)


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
    things.model('Plant_0', 'Retro_Rubber_Plant.obj', RX1 - 30.0, RZ1 - 30.0)
    # Against the west wall, clear of the walk in from Door_S1.
    things.model('Plant_1', 'Retro_Rubber_Plant.obj', RX0 + 30.0, -650.0)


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
        if (lo[0], hi[0], lo[1], hi[1]) == SOUTH_WALL:
            return True
        textures = set(b['textures'].values())
        return ('office_door.png' in textures and -432.0 <= lo[1] and hi[1] <= -414.0)

    data['brushes'] = [b for b in data['brushes'] if not ours(b) and not replaced(b)]
    data['things'] = [t for t in data['things'] if not ours(t)]
    data['brushes'] += south_wall() + doors() + machine_room() + [dolly_trigger()]
    things = Things(prop, light)
    furnish(things)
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
