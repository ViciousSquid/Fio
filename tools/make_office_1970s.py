#!/usr/bin/env python3
"""Write ``maps/Office_1970s.json``: a whole late-1970s office floor.

A large building of 1978 round the deep halls (tools/office_1970s_halls.py,
built by another hand and joined at HALLS_ORIGIN): a double-height
reception hall with a stair up to a gallery, lifts and a security desk;
two open-plan offices with a window wall; long corridors east and west of
the halls with the wings off them -- the data-preparation and systems
rooms full of terminals, two clusters of private offices each side, the
typing pool, two conference rooms, the records hall with its mobile
shelving, the copier and mail alcove, a break corner (a shell for now),
the library, the directors' suite -- and the back of house: stairs down
to a basement of service corridors with pipes, ducts and steel beams, a
plant room of machines, toilets, a cleaner's cupboard.

The house style is tools/make_projector_test_map.py's: brushes for the
shell and the flat things on it (skirting, door frames, switch plates,
sockets, grilles, prints, noticeboards, memos), models (tools/
make_70s_models.py, the props pack, the plants pack) for furniture and
everything repeated.

Lights: daytime, every fitting on (a few dead or flickering). Each space
is lit by flat light volumes whose source sits under its ceiling, with
daylight volumes by the windows lit from out over the city, and the
lit lenses (``prismatic_lens.png``) and fittings glow in HD_High. The
city panorama is the sky (the player start's ``sky_image``).

Things still to come (their places kept here): MUG_SPOTS, CLIPBOARD_SPOTS,
ASHTRAY_SPOTS, PEDESTAL_ASHTRAY_SPOTS and COPIER_SPOTS list where those
props go -- each placed when its model is in a pack -- and BREAK_CORNER is
a bare shell waiting for its furniture and its wallpaper and carpet.

    python3 tools/make_office_1970s.py
"""
import copy
import json
import math
import os
import random
import sys
import zipfile

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import make_office_floor as rooms  # noqa: E402
import office_paper  # noqa: E402

OUT = os.path.join(ROOT, 'maps', 'Office_1970s.json')
# Retexture faces no player can see (turned to the void, or buried) with
# nodraw. False restores every face's texture on the next run.
NODRAW_OUTSIDE = False   # off until the audit finds no visible nodraw face
T = '1970s/'
FACES = rooms.FACES
FLOOR = 16.0
#: The basement's floor top: twelve risers of 16 below the ground floor.
BASEMENT = FLOOR - 208.0
#: Every wall's thickness (each space builds its own four; two spaces side
#: by side leave a gap of 2 * WT between their insides).
WT = 8.0
GAP = 2.0 * WT
#: A door opening: 50 x 116.7 units (90 x 210 cm).
DOOR_W, DOOR_H = 50.0, 117.0
#: The halls' entrance point (their double doorway, on the ground floor);
#: they extend to +z from here, about 1400 wide and up to 6000 deep.
HALLS_ORIGIN = (0.0, FLOOR, 0.0)
HALLS_HALF_W, HALLS_DEPTH = 708.0, 6000.0
#: The upper doorway into the halls' mezzanine is this far above the floor.
MEZZANINE_RISE = 192.0

#: Terminal numbers: ours run from 0 (the halls' from 10000).
TERMINAL_START = 0

SKY_IMAGE = rooms.SKY_IMAGE
WINDOW_GLASS = dict(rooms.WINDOW_GLASS)

#: The model packs, to see which models exist.
PACKS = ('assets/1970s.fiopak', 'assets/models_plants.fiopak', 'assets/office.fiopak')

# --- pending props: where they go -------------------------------------------------
#
# Each spot is ((x, y, z), yaw, kind); a spot is placed only when its kind's
# model is in a pack (see _pending). Filled as the building is laid out.

MUG_SPOTS = []
CLIPBOARD_SPOTS = []
ASHTRAY_SPOTS = []
PEDESTAL_ASHTRAY_SPOTS = []
COPIER_SPOTS = []

#: The kinds each list may hold, and the model each stands for.
SPOT_MODELS = {
    'mug_orange': '1970s/props/Mug_Burnt_Orange.obj', 'mug_avocado': '1970s/props/Mug_Avocado_Milky.obj',
    'mug_stripes': '1970s/props/Mug_Cream_Stripes.obj', 'mug_tall': '1970s/props/Mug_Diner_Tall.obj',
    'mug_enamel': '1970s/props/Mug_Enamel_Camp.obj', 'mug_flower': '1970s/props/Mug_Flower_Band.obj',
    'mug_mustard': '1970s/props/Mug_Mustard_Stained.obj', 'mug_saucer': '1970s/props/Mug_On_Saucer.obj',
    'mug_glass': '1970s/props/Mug_Smoked_Glass.obj', 'mug_drip': '1970s/props/Mug_Stoneware_Drip.obj',
    'cup_saucer': '1970s/props/Cup_And_Saucer.obj', 'coffee_ring': '1970s/props/Coffee_Ring_Stain.obj',
    'coffee_tray': '1970s/props/Coffee_Tray_Set.obj',
    'clip_aluminium': '1970s/props/Clipboard_Aluminium.obj', 'clip_carbon': '1970s/props/Clipboard_Carbon_Set.obj',
    'clip_hanging': '1970s/props/Clipboard_Hanging.obj', 'clip_hardboard': '1970s/props/Clipboard_Hardboard.obj',
    'clip_pencil': '1970s/props/Clipboard_Pencil.obj', 'clip_orange': '1970s/props/Clipboard_Plastic_Orange.obj',
    'ash_amber': '1970s/props/Ashtray_Glass_Amber.obj', 'ash_clear': '1970s/props/Ashtray_Glass_Clear.obj',
    'ash_brass': '1970s/props/Ashtray_Brass_Bowl.obj', 'ash_copper': '1970s/props/Ashtray_Copper_Hammered.obj',
    'ash_melamine': '1970s/props/Ashtray_Melamine_Orange.obj', 'ash_ceramic': '1970s/props/Ashtray_Ceramic_Square.obj',
    'ash_spinner': '1970s/props/Ashtray_Spinner.obj', 'ash_beanbag': '1970s/props/Ashtray_Beanbag.obj',
    'cigarettes': '1970s/props/Cigarette_Pack.obj', 'matches': '1970s/props/Matchbox.obj',
    'pedestal_chrome': '1970s/props/Ashtray_Pedestal_Chrome.obj', 'pedestal_sand': '1970s/props/Ashtray_Pedestal_Sand.obj',
    'copier': '1970s/props/Copier_Console.obj', 'copier_open': '1970s/props/Copier_Console_Open.obj',
    'copier_broken': '1970s/props/Copier_Console_Out_Of_Order.obj',
    'copier_desktop': '1970s/props/Copier_Desktop_Stand.obj',
    'reams': '1970s/props/Paper_Reams.obj', 'ream_wrapper': '1970s/props/Ream_Wrapper.obj',
    'spoiled': '1970s/props/Spoiled_Copies.obj',
}
MUGS = ('mug_orange', 'mug_avocado', 'mug_stripes', 'mug_tall', 'mug_enamel', 'mug_flower', 'mug_mustard',
        'mug_saucer', 'mug_glass', 'mug_drip', 'cup_saucer')
CLIPS = ('clip_aluminium', 'clip_carbon', 'clip_hardboard', 'clip_pencil', 'clip_orange')
ASHTRAYS = ('ash_amber', 'ash_clear', 'ash_brass', 'ash_copper', 'ash_melamine', 'ash_ceramic', 'ash_spinner',
            'ash_beanbag')

#: The break corner: a shell for now (plaster walls, plain carpet). TODO:
#: its furniture (tools/make_70s_breakroom.py) and its own wallpaper
#: (``1970s/wallpaper_ovals.png``) and carpet (``1970s/carpet_maroon.png``)
#: when they are in the pack -- BREAK_WALL / BREAK_CARPET switch to them.
BREAK_WALL, BREAK_CARPET = 'wallpaper_ovals.png', 'carpet_maroon.png'
BREAK_CORNER = None          # set to the Space below


def pack_members():
    out = set()
    for pack in PACKS:
        path = os.path.join(ROOT, pack)
        if os.path.isfile(path):
            with zipfile.ZipFile(path) as z:
                out.update(z.namelist())
    return out


MEMBERS = pack_members()


def have_model(path):
    return ('assets/models/' + path) in MEMBERS


def have_texture(name):
    return ('assets/textures/' + name) in MEMBERS or os.path.isfile(os.path.join(ROOT, 'assets', 'textures', name))


# --- brushes -----------------------------------------------------------------------

BRUSHES = []
_names = {}


def uname(name):
    """*name*, made unique."""
    n = _names.get(name, 0)
    _names[name] = n + 1
    return name if n == 0 else '%s_%d' % (name, n)


def add(b):
    BRUSHES.append(b)
    return b


def box(name, lo, hi, tex, per=64.0, **extra):
    """A brush from *lo* to *hi*, *tex* on every face (or a {face: tex}
    dict, the rest that dict's 'default' or plaster), a repeat every *per*."""
    if isinstance(tex, dict):
        default = tex.get('default', T + 'plaster_cream.png')
        tex = dict({f: default for f in FACES}, **{k: v for k, v in tex.items() if k != 'default'})
    lo, hi = [float(v) for v in lo], [float(v) for v in hi]
    if any(hi[i] - lo[i] <= 0.0 for i in range(3)):
        return None
    return add(rooms.brush(uname(name), lo, hi, tex, uv_scale=rooms.box_tiling(lo, hi, per), **extra))


def face(name, lo, hi, side, tex, back=None, angle=None, scale=(1.0, 1.0), shift=None):
    """A thin brush showing *tex* once on face *side*, its other faces *back*."""
    b = rooms.brush(uname(name), lo, hi, dict({f: back or tex for f in FACES}, **{side: tex}),
                    uv_scale={side: list(scale)})
    if angle is not None:
        b['uv_angle'] = {side: float(angle)}
    if shift is not None:
        b['uv_shift'] = {side: list(shift)}
    return add(b)


def atlas(name, lo, hi, side, tex, grid, index, back=None):
    """A thin brush showing cell *index* of the atlas *tex* (a grid of
    cols x rows) on face *side*, mirrored to read from in front."""
    cols, rows = grid
    c, r = index % cols, index // cols
    sx = 1.0 / cols
    sy = 1.0 / rows
    flip = side in ('north', 'west')
    scale = [(-sx if flip else sx), sy]
    shift = [(-(c + 1) * sx if flip else c * sx), r * sy]
    return face(name, lo, hi, side, tex, back=back, scale=scale, shift=shift)


# --- things ------------------------------------------------------------------------

class Things(rooms.Things):
    """make_office_floor's helper, with castor chairs as physics props."""

    def model(self, name, path, x, z, yaw=0.0, y=FLOOR, physics=False, mass=12.0, **props):
        """A model Prop; with *physics*, a prop_physics the player can push
        about (castor chairs). Mugs, clipboards and ashtrays go physical
        by themselves (make_office_floor.physics_of)."""
        if physics:
            props.setdefault('friction', 0.35)
            props.setdefault('carry_enabled', False)
            return super().physics_model(uname(name), path, x, z, yaw, y, mass=mass, **props)
        return super().model(uname(name), path, x, z, yaw, y, **props)

    def lamp(self, name, x, y, z, radius=420.0, intensity=1.0, colour=None):
        super().lamp(uname(name), x, y, z, radius, intensity, colour)
        return self.out[-1]

    def volume(self, name, lo, hi, intensity=1.0, colour=(255, 250, 238), source=None):
        super().volume(uname(name), lo, hi, intensity, colour, source)
        return self.out[-1]


THINGS = None
CHAIRS = ('1970s/Task_Chair_70s.obj', '1970s/Tub_Swivel_Chair_70s.obj', '1970s/Exec_Chair_70s.obj',
          '1970s/Shell_Lounge_Chair.obj')


#: Models asked for that no pack has (printed by build).
MISSING = set()


def M(name, path, x, z, yaw=0.0, y=FLOOR, **props):
    """Place model *path* (under assets/models/); a castor chair is a
    physics prop. Returns the thing (or None when the model is not in a pack)."""
    if not have_model(path):
        MISSING.add(path)
        return None
    physics = path in CHAIRS
    return THINGS.model(name, path, x, z, yaw, y, physics=physics, **props)


def M70(name, model, x, z, yaw=0.0, y=FLOOR, **props):
    return M(name, '1970s/%s.obj' % model, x, z, yaw, y, **props)


def plant(name, kind, x, z, yaw=0.0, y=FLOOR):
    return M(name, 'plants/%s.obj' % kind, x, z, yaw, y)


#: The terminal count, for office_emails.terminal_props.
_terminal = [TERMINAL_START]


def terminal(name, x, z, yaw=0.0, y=FLOOR):
    """A Terminal_70s, numbered. Its screen is the shared built-in terminal
    picture (engine.gui_models.shared_screen), not a GUI of its own: far too
    small to use, and 366 of them cost the engine for nothing. (The e-mail
    GUIs, tools/office_emails.py, are on the Email_Terminals_Test map.)"""
    props = {'screen_picture': 'terminal'}
    _terminal[0] += 1
    return M70(name, 'Terminal_70s', x, z, yaw, y, **props)


def spot(lst, x, y, z, yaw, kind):
    lst.append(((round(x, 2), round(y, 2), round(z, 2)), round(yaw, 1), kind))


def _pending(things):
    """Place every spot whose model is in a pack."""
    for name, lst in (('Mug', MUG_SPOTS), ('Clipboard', CLIPBOARD_SPOTS), ('Ashtray', ASHTRAY_SPOTS),
                      ('Pedestal_Ashtray', PEDESTAL_ASHTRAY_SPOTS), ('Copier', COPIER_SPOTS)):
        for k, ((x, y, z), yaw, kind) in enumerate(lst):
            path = SPOT_MODELS.get(kind)
            if path and have_model(path):
                things.model('%s_%03d' % (name, k), path, x, z, yaw, y)


# --- spaces --------------------------------------------------------------------------

SIDES = ('S', 'N', 'W', 'E')
#: The face of a side's wall that looks into the space.
INNER = {'S': 'north', 'N': 'south', 'W': 'east', 'E': 'west'}
#: A wall model's yaw (models face +Z) to look into the space from that side.
YAW_IN = {'S': 0.0, 'N': 180.0, 'W': 90.0, 'E': -90.0}

SPACES = []


class Space:
    """A room or corridor: its inside x0..x1, z0..z1 from floor *y* up
    *h*; its four walls WT thick outside that, cut by openings."""

    def __init__(self, name, x0, x1, z0, z1, h=168.0, y=FLOOR, floor=T + 'carpet_oatmeal.png', floor_per=96.0,
                 wall=T + 'plaster_cream.png', wall_per=128.0, ceiling=T + 'ceiling_suspended.png', ceiling_per=68.0,
                 skirting=T + 'walnut_panel.png', style='office', lights='troffer', exterior=(), dado=None):
        self.name, self.x0, self.x1, self.z0, self.z1, self.h, self.y = name, x0, x1, z0, z1, h, y
        self.floor, self.floor_per = floor, floor_per
        self.wall = wall if isinstance(wall, dict) else {s: wall for s in SIDES}
        self.wall_per, self.ceiling, self.ceiling_per = wall_per, ceiling, ceiling_per
        self.skirting, self.style, self.lights, self.dado = skirting, style, lights, dado
        self.exterior = set(exterior)
        self.openings = {s: [] for s in SIDES}
        self.no_ceiling = False
        self.no_floor = False
        self.no_walls = set()        # sides with no wall of their own (outdoors)
        self.ext_span = {}           # side: (a, b), where only part of it is outside
        self.taken = {s: [] for s in SIDES}       # wall stretches used by dressing
        SPACES.append(self)

    @property
    def cx(self):
        return (self.x0 + self.x1) / 2.0

    @property
    def cz(self):
        return (self.z0 + self.z1) / 2.0

    @property
    def top(self):
        return self.y + self.h

    def span(self, side):
        return (self.x0, self.x1) if side in ('S', 'N') else (self.z0, self.z1)

    def opening(self, side, a, b, y0=0.0, y1=None, kind='door', **info):
        y1 = DOOR_H if y1 is None else y1
        o = dict(a=a, b=b, y0=y0, y1=y1, kind=kind, **info)
        self.openings[side].append(o)
        self.taken[side].append((a - 8.0, b + 8.0))
        return o

    def wall_plane(self, side):
        """The coordinate of the inner face of *side*'s wall."""
        return {'S': self.z0, 'N': self.z1, 'W': self.x0, 'E': self.x1}[side]

    def free(self, side, a, b):
        return all(b <= t0 or a >= t1 for t0, t1 in self.taken[side])

    def take(self, side, a, b):
        self.taken[side].append((a, b))


def wall_point(space, side, along, off=0.0):
    """World (x, z) at *along* on *side*'s inner face, *off* into the room."""
    if side == 'S':
        return along, space.z0 + off
    if side == 'N':
        return along, space.z1 - off
    if side == 'W':
        return space.x0 + off, along
    return space.x1 - off, along


def wall_box(space, side, a, b, y0, y1, d0, d1):
    """The box on *side*'s wall from *a* to *b* along it, *y0*..*y1* above
    the floor, *d0*..*d1* out from the inner face into the room (negative
    into the wall)."""
    y0, y1 = space.y + y0, space.y + y1
    if side == 'S':
        return (a, y0, space.z0 + d0), (b, y1, space.z0 + d1)
    if side == 'N':
        return (a, y0, space.z1 - d1), (b, y1, space.z1 - d0)
    if side == 'W':
        return (space.x0 + d0, y0, a), (space.x0 + d1, y1, b)
    return (space.x1 - d1, y0, a), (space.x1 - d0, y1, b)


def shell(space):
    """The floor, the ceiling and the four walls (cut by the openings),
    the skirting along them."""
    s = space
    p = s.name + '_'
    if not s.no_floor:
        box(p + 'Floor', (s.x0, s.y - 16.0, s.z0), (s.x1, s.y, s.z1), {'top': s.floor, 'default': s.floor},
            per=s.floor_per)
    if not s.no_ceiling:
        box(p + 'Ceiling', (s.x0, s.top, s.z0), (s.x1, s.top + 16.0, s.z1),
            {'down': s.ceiling, 'default': T + 'soffit_dark.png'}, per=s.ceiling_per)
    for side in SIDES:
        if side not in s.no_walls:
            _wall(s, side)


def _cut(a, b, openings):
    """The stretches of a..b between openings, and the openings."""
    out = []
    x = a
    for o in sorted(openings, key=lambda o: o['a']):
        if o['a'] > x:
            out.append(('solid', x, o['a'], None))
        out.append(('open', o['a'], o['b'], o))
        x = max(x, o['b'])
    if x < b:
        out.append(('solid', x, b, None))
    return out


def _wall_rect(s, side, a, b, y0, y1):
    """The wall of *side* from a..b (along), y0..y1 (absolute)."""
    if side == 'S':
        return (a, y0, s.z0 - WT), (b, y1, s.z0)
    if side == 'N':
        return (a, y0, s.z1), (b, y1, s.z1 + WT)
    if side == 'W':
        return (s.x0 - WT, y0, a), (s.x0, y1, b)
    return (s.x1, y0, a), (s.x1 + WT, y1, b)


def _wall(s, side):
    p = '%s_Wall%s' % (s.name, side)
    tex = s.wall[side]
    inner = INNER[side]
    a, b = s.span(side)
    if side in ('S', 'N'):
        a, b = a - WT, b + WT                 # the corners
    wtop = s.top + 16.0
    bands = getattr(s, 'bands', None)
    for kind, u0, u1, o in _cut(a, b, s.openings[side]):
        if kind == 'solid':
            _wall_piece(s, side, p, u0, u1, s.y, wtop, tex, bands)
            continue
        if o['y0'] > 0.0:
            _wall_piece(s, side, p + '_Below', u0, u1, s.y, s.y + o['y0'], tex, bands)
        if s.y + o['y1'] < wtop:
            _wall_piece(s, side, p + '_Over', u0, u1, s.y + o['y1'], wtop, tex, bands)


def _wall_piece(s, side, name, u0, u1, y0, y1, tex, bands):
    """One solid piece of wall; in *bands* (a list of (height, texture)
    from the floor up) the inner face changes texture up the wall."""
    inner = INNER[side]
    outside = EXTERIOR_TEX if side in s.exterior else tex
    if not bands:
        lo, hi = _wall_rect(s, side, u0, u1, y0, y1)
        box(name, lo, hi, {inner: tex, 'default': outside}, per=s.wall_per)
        return
    edges = [0.0] + [h for h, _ in bands[:-1]] + [1e6]
    for k, (h, btex) in enumerate(bands):
        b0, b1 = max(y0, s.y + edges[k]), min(y1, s.y + edges[k + 1])
        if b1 > b0:
            lo, hi = _wall_rect(s, side, u0, u1, b0, b1)
            box(name + '_B%d' % k, lo, hi, {inner: btex, 'default': outside}, per=s.wall_per if k == len(bands) - 1
                else 48.0)


def connect(a, side_a, b, lo, hi, y1=DOOR_H, kind='door', **info):
    """An opening from space *a*'s *side_a* wall into space *b* (on the far
    side of the gap): lo..hi along the wall. Returns the opening record."""
    opp = {'S': 'N', 'N': 'S', 'W': 'E', 'E': 'W'}[side_a]
    y0 = 40.0 if kind == 'glass' else 0.0
    o = a.opening(side_a, lo, hi, y0, y1, kind, other=b, **info)
    b.opening(opp, lo, hi, y0, y1, 'pair')
    o['side'], o['space'] = side_a, a
    PORTALS.append(o)
    return o


PORTALS = []


def portal_frame(o):
    """The floor through an opening between two spaces (a threshold), and
    its lining: jambs and head in the gap, casings on both faces."""
    a, side = o['space'], o['side']
    b = o['other']
    lo_u, hi_u = o['a'], o['b']
    y = a.y
    top = y + o['y1']
    if side == 'S':
        g0, g1 = b.z1, a.z0
    elif side == 'N':
        g0, g1 = a.z1, b.z0
    elif side == 'W':
        g0, g1 = b.x1, a.x0
    else:
        g0, g1 = a.x1, b.x0
    along_x = side in ('S', 'N')

    def rect(u0, u1, y0, y1, w0, w1):
        if along_x:
            return (u0, y0, w0), (u1, y1, w1)
        return (w0, y0, u0), (w1, y1, u1)
    kind = o['kind']
    sill_tex = T + ('aluminium_satin.png' if kind in ('arch', 'glass') else 'walnut_panel.png')
    if kind == 'fire':
        sill_tex = T + 'aluminium_satin.png'
    name = 'Portal_%s_%s_%d' % (a.name, side, int(lo_u))
    y = a.y + o['y0']
    box(name + '_Sill', *rect(lo_u, hi_u, y - 16.0, y + 0.3, g0, g1), sill_tex, per=32.0)
    lining = o.get('lining', T + 'walnut_panel.png')
    box(name + '_JambA', *rect(lo_u - 0.1, lo_u + 1.2, y, top, g0, g1), lining, per=48.0)
    box(name + '_JambB', *rect(hi_u - 1.2, hi_u + 0.1, y, top, g0, g1), lining, per=48.0)
    box(name + '_Head', *rect(lo_u, hi_u, top - 1.2, top, g0, g1), lining, per=48.0)
    if o.get('casing', True):
        cas = o.get('casing_tex', T + 'walnut_panel.png')
        for k, (w0, w1) in enumerate(((g0 - 1.2, g0), (g1, g1 + 1.2))):
            box(name + '_CasA%d' % k, *rect(lo_u - 4.0, lo_u, y, top + 4.0, w0, w1), cas, per=24.0)
            box(name + '_CasB%d' % k, *rect(hi_u, hi_u + 4.0, y, top + 4.0, w0, w1), cas, per=24.0)
            box(name + '_CasH%d' % k, *rect(lo_u, hi_u, top, top + 4.0, w0, w1), cas, per=24.0)
    return g0, g1


def _numbered(b, faces, number):
    """Show room *number*'s door (the door_numbers atlas) on the leaf's
    *faces*, each mirrored to read from its own side."""
    cols, rows, first = 8, 6, 401
    k = int(number) - first
    if not (0 <= k < cols * rows) or not have_texture(T + 'door_numbers.png'):
        return False
    c, r = k % cols, k // cols
    sx, sy = 1.0 / cols, 1.0 / rows
    b.setdefault('uv_scale', {})
    b.setdefault('uv_shift', {})
    b.setdefault('textures', {})
    for f in faces:
        flip = f in ('north', 'west')
        b['uv_scale'][f] = [(-sx if flip else sx), sy]
        b['uv_shift'][f] = [(-(c + 1) * sx if flip else c * sx), r * sy]
    return True


def door_leaf(o, state='shut', locked=False, tex=None, kick=True, number=None):
    """The leaf in opening *o*: shut (a working swing door, maybe locked)
    or standing open against the wall (a static leaf)."""
    a, side = o['space'], o['side']
    g0, g1 = o['g']
    mid = (g0 + g1) / 2.0
    lo_u, hi_u = o['a'], o['b']
    y = a.y
    top = y + o['y1'] - 1.2
    if number is not None and have_texture(T + 'door_numbers.png') and 0 <= int(number) - 401 < 48:
        tex = T + 'door_numbers.png'
    else:
        number = None
    tex = tex or T + ('door_walnut_kick.png' if kick else 'door_walnut.png')
    along_x = side in ('S', 'N')
    leaf_faces = ('north', 'south') if along_x else ('east', 'west')
    textures = {f: T + 'walnut_panel.png' for f in FACES}
    for f in leaf_faces:
        textures[f] = tex
    name = 'Door_%s_%s_%d' % (a.name, side, int(lo_u))
    if state == 'shut':
        if along_x:
            lo, hi = (lo_u + 1.2, y + 0.4, mid - 2.0), (hi_u - 1.2, top, mid + 2.0)
        else:
            lo, hi = (mid - 2.0, y + 0.4, lo_u + 1.2), (mid + 2.0, top, hi_u - 1.2)
        b = rooms.brush(uname(name), lo, hi, textures)
        u = hi_u - lo_u - 2.4
        b['uv_scale'] = {f: [1.0, 1.0] for f in leaf_faces}
        if number is not None:
            _numbered(b, leaf_faces, number)
        b.update({'is_door': True, 'door_mode': 'swing', 'door_hinge': 'max', 'door_swing_angle': 95.0,
                  'door_swing_side': 'away', 'door_speed': 140.0, 'open_time': 5.0, 'door_locked': bool(locked),
                  'door_auto_open': False})
        add(b)
        return b
    # Open: swung 90 degrees into space *a* about the +end jamb, flat
    # against... standing square to the wall.
    w = hi_u - lo_u - 2.4
    if along_x:
        z_in = a.z0 if side == 'S' else a.z1
        dz = 1.0 if side == 'S' else -1.0
        zs = sorted((z_in, z_in + dz * w))
        lo, hi = (hi_u - 5.2, y + 0.4, zs[0]), (hi_u - 1.2, top, zs[1])
        faces = ('east', 'west')
    else:
        x_in = a.x0 if side == 'W' else a.x1
        dx = 1.0 if side == 'W' else -1.0
        xs = sorted((x_in, x_in + dx * w))
        lo, hi = (xs[0], y + 0.4, hi_u - 5.2), (xs[1], top, hi_u - 1.2)
        faces = ('north', 'south')
    textures = {f: T + 'walnut_panel.png' for f in FACES}
    for f in faces:
        textures[f] = tex
    b = rooms.brush(uname(name + '_Open'), lo, hi, textures)
    b['uv_scale'] = {f: [1.0, 1.0] for f in faces}
    if number is not None:
        _numbered(b, faces, number)
    return add(b)


# --- the plan -------------------------------------------------------------------------
#
# x runs east, z north. The halls own x -708..708 from z 0 north. South of
# them, z -1600..-16, the reception hall (the atrium) between the two open
# plans; along their north side a cross corridor each side. Up each side of
# the halls a long corridor (x 724..840 east, -840..-724 west), the wings
# off it out to the facades at x +-1900. The service cores at the far ends
# have the stairs down to the basement corridor under the north of it all.

SOUTH = -1600.0              # the south facade's inside
WING = 1900.0                # the wings' facades (+-)
OPEN_X = 2600.0              # the open plans' outer facades (+-)
WING_END = 5000.0            # the corridors' and wings' north end
BASEMENT_Z = (5064.0, 5180.0)
WELL_X = 1740.0              # the stairwells: x 1740..1900 each side

ATRIUM_H = 416.0
GALLERY_Y = FLOOR + MEZZANINE_RISE      # the gallery's floor top (208)
CORRIDOR_H = 160.0
OFFICE_H = 168.0
OPEN_H = 180.0
EXTERIOR_TEX = T + 'concrete_board.png'
ATRIUM_Z0 = -1000.0          # the atrium's south side: the curtain wall onto the terrace
CORRIDOR_FLOOR = T + 'lino_greygreen.png'
CORRIDOR_WALL = T + 'plaster_sage.png'
SERVICE_BANDS = [(12.0, T + 'paint_grey_dark.png'), (44.0, T + 'paint_orange.png'), (1e6, T + 'paint_beige.png')]


def mirror(sx, a, b):
    """The x range a..b (given for the west side, negative) on side *sx*."""
    return (a, b) if sx < 0 else (-b, -a)


def layout():
    """Every space and the openings between them."""
    S = {}
    S['atrium'] = Space('Atrium', -HALLS_HALF_W, HALLS_HALF_W, ATRIUM_Z0, -16.0, h=ATRIUM_H, ceiling_per=96.0,
                        floor=T + ('terrazzo_polished.png' if have_texture(T + 'terrazzo_polished.png')
                                   else 'terrazzo.png'), floor_per=96.0, wall=T + 'hessian_wall.png',
                        ceiling=T + 'walnut_panel.png',
                        style='atrium', lights='atrium', exterior=('S',))
    for sx, key in ((-1.0, 'W'), (1.0, 'E')):
        x0, x1 = mirror(sx, -OPEN_X, -724.0)
        S['open' + key] = Space('Open_Plan_' + ('A' if sx < 0 else 'B'), x0, x1, SOUTH, -156.0, h=OPEN_H,
                                floor=T + ('carpet_mustard.png' if sx < 0 else 'carpet_brown.png'), floor_per=96.0,
                                wall=T + 'plaster_cream.png', ceiling=T + 'ceiling_linear.png', style='open',
                                lights='wrap', exterior=('S', 'W' if sx < 0 else 'E'))
        S['x' + key] = Space('Cross_' + key, x0, x1, -140.0, -16.0, h=CORRIDOR_H, floor=CORRIDOR_FLOOR, floor_per=68.0,
                             wall=CORRIDOR_WALL, style='corridor', lights='panel',
                             exterior=('W' if sx < 0 else 'E',), dado=T + 'walnut_panel.png')
        c0, c1 = mirror(sx, -840.0, -724.0)
        S['c' + key] = Space('Corridor_' + key, c0, c1, 0.0, WING_END, h=CORRIDOR_H, floor=CORRIDOR_FLOOR,
                             floor_per=68.0, wall=CORRIDOR_WALL, style='corridor', lights='panel',
                             dado=T + 'walnut_panel.png', exterior=('N',))
    a = S['atrium']
    # The terrace: the roof of the floor below, open to the sky between
    # the two open plans, the city over its parapet.
    te = Space('Terrace', -HALLS_HALF_W - GAP, HALLS_HALF_W + GAP, SOUTH, ATRIUM_Z0 - WT, h=OPEN_H,
               floor=T + ('paving_slabs.png' if have_texture(T + 'paving_slabs.png') else 'quarry_tiles.png'),
               floor_per=128.0, style='terrace', lights='none')
    te.no_ceiling = True
    te.no_walls = set(SIDES)
    S['terrace'] = te
    for key, sx in (('W', -1.0), ('E', 1.0)):
        o = S['open' + key]
        side = 'E' if sx < 0 else 'W'
        o.exterior.add(side)
        o.ext_span[side] = (SOUTH, ATRIUM_Z0 - WT)
    connect(a, 'S', te, -100.0, 100.0, y1=ATRIUM_H - 20.0, kind='terrace', lining=T + 'bronze_anodised.png',
            casing_tex=T + 'bronze_anodised.png')
    for key, sx in (('W', -1.0), ('E', 1.0)):
        connect(S['x' + key], 'E' if sx < 0 else 'W', a, -140.0, -16.0, y1=150.0, kind='arch', casing=False)
        connect(S['x' + key], 'N', S['c' + key], *sorted((sx * 840.0, sx * 724.0)), y1=150.0, kind='arch',
                casing=False)
        o = S['open' + key]
        side = 'E' if sx < 0 else 'W'
        connect(o, side, a, -940.0, -720.0, y1=150.0, kind='glass')
        connect(o, side, a, -660.0, -580.0, y1=DOOR_H + 10.0, kind='arch')
        for xa in (-2100.0, -1300.0):
            lo, hi = mirror(sx, xa, xa + 110.0)
            connect(o, 'N', S['x' + key], lo, hi, y1=DOOR_H + 10.0, kind='arch')
    # The halls: a double doorway, and the mezzanine's over it from the gallery.
    a.opening('N', -80.0, 80.0, 0.0, 140.0, 'halls')
    a.opening('N', -80.0, 80.0, MEZZANINE_RISE, MEZZANINE_RISE + 140.0, 'halls')
    west_wing(S)
    east_wing(S)
    basement(S)
    return S


def office_row(S, key, sx, z0, label, numbers):
    """A cluster of private offices: a stub corridor from the long
    corridor out to a window at the facade, four offices each side."""
    zs, zc, zn = (z0, z0 + 292.0), (z0 + 308.0, z0 + 424.0), (z0 + 440.0, z0 + 732.0)
    x0, x1 = mirror(sx, -WING, -856.0)
    stub = Space('Stub_%s' % label, x0, x1, zc[0], zc[1], h=CORRIDOR_H, floor=CORRIDOR_FLOOR, floor_per=68.0,
                 wall=CORRIDOR_WALL, style='corridor', lights='panel', dado=T + 'walnut_panel.png',
                 exterior=('W' if sx < 0 else 'E',))
    connect(stub, 'E' if sx < 0 else 'W', S['c' + key], zc[0] + 8.0, zc[1] - 8.0, y1=140.0, kind='arch')
    bounds = [(-1900.0, -1652.0), (-1636.0, -1388.0), (-1372.0, -1124.0), (-1108.0, -856.0)]
    offices = []
    k = 0
    for row, (r0, r1) in (('S', zs), ('N', zn)):
        for i, (b0, b1) in enumerate(bounds):
            ox0, ox1 = mirror(sx, b0, b1)
            carpet = (T + 'carpet_ochre_grid.png', T + 'carpet_avocado.png', T + 'carpet_ochre_grid.png',
                      T + 'carpet_orange.png', T + 'carpet_ochre_grid.png', T + 'carpet_rust.png')[(k + int(z0 / 8)) % 6]
            wall = (T + 'hessian_wall.png' if (k + int(z0)) % 3 == 0 else CORRIDOR_WALL)
            sp = Space('Office_%s%d' % (label, k), ox0, ox1, r0, r1, h=OFFICE_H, floor=carpet, wall=wall,
                       style='office', lights='panel',
                       exterior=(('W' if sx < 0 else 'E',) if i == 0 else ()))
            sp.number = numbers[k]
            sp.front = 'N' if row == 'S' else 'S'
            dx0, dx1 = (ox1 - 70.0, ox1 - 20.0) if sx < 0 else (ox0 + 20.0, ox0 + 70.0)
            sp.door = connect(sp, sp.front, stub, dx0, dx1, kind='door')
            offices.append(sp)
            k += 1
    stub.offices = offices
    return stub, offices


def west_wing(S):
    sx = -1.0
    c = S['cW']
    de = Space('Data_Prep', -WING, -856.0, 0.0, 1000.0, h=OFFICE_H, floor=T + 'carpet_oatmeal.png', floor_per=96.0,
               wall=T + 'plaster_cream.png', style='terminals', lights='troffer', exterior=('W',),
               dado=T + 'laminate_teak.png')
    S['data_prep'] = de
    connect(de, 'E', c, 380.0, 480.0, kind='door2')
    connect(de, 'E', c, 120.0, 172.0, kind='door')
    S['stubW1'], S['officesW1'] = office_row(S, 'W', sx, 1016.0, 'W1', ['%d' % n for n in range(401, 409)])
    tp = Space('Typing_Pool', -WING, -856.0, 1764.0, 2600.0, h=OFFICE_H, floor=T + 'carpet_avocado.png',
               wall=T + 'plaster_cream.png', style='typing', lights='troffer', exterior=('W',),
               dado=T + 'walnut_panel.png')
    S['typing'] = tp
    connect(tp, 'E', c, 2100.0, 2200.0, kind='door2')
    cs = Space('Stub_Conf', -WING, -856.0, 2616.0, 2732.0, h=CORRIDOR_H, floor=CORRIDOR_FLOOR, floor_per=68.0,
               wall=CORRIDOR_WALL, style='corridor', lights='panel', exterior=('W',),
               dado=T + 'walnut_panel.png')
    S['stubConf'] = cs
    connect(cs, 'E', c, 2624.0, 2724.0, y1=140.0, kind='arch')
    for key, (x0, x1) in (('Conf_B', (-WING, -1388.0)), ('Conf_A', (-1372.0, -856.0))):
        r = Space(key, x0, x1, 2748.0, 3232.0, h=176.0, floor=T + 'carpet_orange.png',
                  wall={'S': T + 'plaster_cream.png', 'N': T + 'walnut_panel.png', 'W': T + 'walnut_panel.png',
                        'E': T + 'walnut_panel.png'}, ceiling=T + 'ceiling_perforated.png', ceiling_per=64.0,
                  style='meeting', lights='troffer', exterior=(('W',) if key == 'Conf_B' else ()))
        S[key.lower()] = r
        r.door = connect(r, 'S', cs, x1 - 90.0, x1 - 40.0, kind='door')
    S['stubW2'], S['officesW2'] = office_row(S, 'W', sx, 3248.0, 'W2', ['%d' % n for n in range(409, 417)])
    acc = Space('Accounts', -WING, -856.0, 3996.0, 4596.0, h=OFFICE_H, floor=T + 'vinyl_tiles.png', floor_per=68.0,
                wall=T + 'plaster_cream.png', style='accounts', lights='wrap', exterior=('W',),
                dado=T + 'walnut_panel.png')
    S['accounts'] = acc
    connect(acc, 'E', c, 4200.0, 4300.0, kind='door2')
    service_core(S, 'W', sx)


def east_wing(S):
    sx = 1.0
    c = S['cE']
    rec = Space('Records', 856.0, WING, 0.0, 1000.0, h=OPEN_H, floor=T + 'vinyl_tiles.png', floor_per=68.0,
                wall=T + 'plaster_cream.png', ceiling=T + 'ceiling_linear.png', style='records', lights='wrap',
                exterior=('E',))
    S['records'] = rec
    connect(rec, 'W', c, 440.0, 540.0, kind='door2')
    cop = Space('Copier_Mail', 856.0, 1300.0, 1016.0, 1500.0, h=OFFICE_H, floor=T + 'vinyl_tiles.png', floor_per=68.0,
                wall=T + 'plaster_cream.png', style='copier', lights='troffer', dado=T + 'laminate_teak.png')
    S['copier'] = cop
    connect(cop, 'W', c, 1060.0, 1300.0, y1=140.0, kind='arch')
    global BREAK_CORNER
    wall = T + BREAK_WALL if have_texture(T + BREAK_WALL) else T + 'plaster_cream.png'
    carpet = T + BREAK_CARPET if have_texture(T + BREAK_CARPET) else T + 'carpet_brown.png'
    brk = Space('Break_Corner', 1316.0, WING, 1016.0, 1500.0, h=OFFICE_H, floor=carpet, wall=wall,
                style='break', lights='troffer', exterior=('E',))
    BREAK_CORNER = brk
    S['break'] = brk
    connect(brk, 'W', cop, 1360.0, 1460.0, kind='arch')
    lib = Space('Library', 856.0, WING, 1516.0, 2100.0, h=OFFICE_H, floor=T + 'carpet_rust.png',
                wall={'S': T + 'cork_tiles.png', 'N': T + 'cork_tiles.png', 'W': T + 'plaster_cream.png',
                      'E': T + 'plaster_cream.png'}, style='library', lights='troffer', exterior=('E',))
    S['library'] = lib
    connect(lib, 'W', c, 1760.0, 1860.0, kind='door2')
    ante = Space('Anteroom', 856.0, 1300.0, 2116.0, 2600.0, h=OFFICE_H, floor=T + 'carpet_orange.png',
                 wall=T + 'hessian_wall.png', style='ante', lights='downlight')
    S['ante'] = ante
    connect(ante, 'W', c, 2300.0, 2400.0, kind='door2')
    dire = Space('Director', 1316.0, WING, 2116.0, 2600.0, h=OFFICE_H, floor=T + 'carpet_brown.png',
                 wall={'S': T + 'walnut_panel.png', 'N': T + 'walnut_panel.png', 'W': T + 'walnut_panel.png',
                       'E': T + 'hessian_wall.png'}, style='director', lights='downlight', exterior=('E',))
    S['director'] = dire
    dire.door = connect(dire, 'W', ante, 2440.0, 2490.0, kind='door')
    board = Space('Boardroom', 856.0, WING, 2616.0, 3100.0, h=176.0, floor=T + 'carpet_orange.png',
                  wall={'S': T + 'walnut_panel.png', 'N': T + 'walnut_panel.png', 'W': T + 'hessian_wall.png',
                        'E': T + 'plaster_cream.png'}, ceiling=T + 'ceiling_perforated.png', ceiling_per=64.0,
                  style='boardroom', lights='troffer', exterior=('E',))
    S['board'] = board
    board.door = connect(board, 'S', ante, 1180.0, 1230.0, kind='door')
    sysr = Space('Systems_Office', 856.0, WING, 3116.0, 3848.0, h=OFFICE_H, floor=T + 'carpet_oatmeal.png',
                 wall=T + 'plaster_cream.png', style='terminals', lights='troffer', exterior=('E',),
                 dado=T + 'laminate_teak.png')
    S['systems'] = sysr
    connect(sysr, 'W', c, 3300.0, 3400.0, kind='door2')
    connect(sysr, 'W', c, 3700.0, 3752.0, kind='door')
    S['stubE1'], S['officesE1'] = office_row(S, 'E', sx, 3864.0, 'E1', ['%d' % n for n in range(441, 449)])
    service_core(S, 'E', sx)


def service_core(S, key, sx):
    """At the corridor's north end: a service stub with the stairs down at
    its facade end, doors to the toilets (shut) and the cleaner's cupboard
    (open)."""
    c = S['c' + key]
    x0, x1 = mirror(sx, -WING, -856.0)
    stub = Space('Service_' + key, x0, x1, 4612.0, 4728.0, h=CORRIDOR_H, floor=T + 'vinyl_tiles.png', floor_per=68.0,
                 wall=T + 'paint_beige.png', style='service', lights='troffer', skirting=None)
    stub.bands = SERVICE_BANDS
    connect(stub, 'E' if sx < 0 else 'W', c, 4620.0, 4720.0, y1=140.0, kind='fire')
    S['service' + key] = stub
    w0, w1 = mirror(sx, -WING, -WELL_X)
    well = Space('Stairs_' + key, w0, w1, 4744.0, BASEMENT_Z[1], h=FLOOR + CORRIDOR_H - BASEMENT, y=BASEMENT,
                 floor=T + 'quarry_tiles.png', floor_per=68.0, wall=T + 'paint_beige.png', style='stairs',
                 lights='pendant', skirting=None)
    well.bands = SERVICE_BANDS
    S['stairs' + key] = well
    o = stub.opening('N', w0 + 24.0, w1 - 24.0, 0.0, 140.0, 'fire_well', other=well)
    o['side'], o['space'] = 'N', stub
    well.opening('S', w0 + 24.0, w1 - 24.0, FLOOR - BASEMENT, FLOOR - BASEMENT + 140.0, 'pair')
    PORTALS.append(o)
    stub.well_door = o
    j0, j1 = mirror(sx, -1060.0, -856.0)
    jan = Space('Cleaner_' + key, j0, j1, 4744.0, 4940.0, h=CORRIDOR_H, floor=T + 'quarry_tiles.png', floor_per=68.0,
                wall=T + 'paint_beige.png', style='cleaner', lights='bulb', skirting=None)
    jan.bands = [(44.0, T + 'paint_teal.png'), (1e6, T + 'paint_beige.png')]
    S['cleaner' + key] = jan
    jan.door = connect(jan, 'S', stub, *sorted((sx * -1000.0, sx * -950.0)), kind='door')


def basement(S):
    """The service corridor under the north end, stair to stair; the plant
    room off its middle; the old workings north where the wall gives way
    to rock; the security corridor and its office south."""
    z0, z1 = BASEMENT_Z
    bc = Space('Basement', -WELL_X + 16.0, WELL_X - 16.0, z0, z1, h=150.0, y=BASEMENT, floor=T + 'quarry_tiles.png',
               floor_per=68.0, wall=T + 'plaster_cream.png', ceiling=T + 'concrete_board.png', ceiling_per=128.0,
               style='basement', lights='pendant', skirting=None)
    bc.bands = [(12.0, T + 'paint_grey_dark.png'), (48.0, T + 'paint_orange.png'), (1e6, T + 'plaster_cream.png')]
    S['basement'] = bc
    connect(S['stairsW'], 'E', bc, z0 + 4.0, z1 - 4.0, y1=140.0, kind='arch', casing=False)
    connect(S['stairsE'], 'W', bc, z0 + 4.0, z1 - 4.0, y1=140.0, kind='arch', casing=False)
    plant = Space('Plant_Room', -600.0, 600.0, z1 + 16.0, z1 + 616.0, h=150.0, y=BASEMENT,
                  floor=T + 'concrete_board.png', floor_per=128.0, wall=T + 'concrete_board.png',
                  ceiling=T + 'concrete_board.png', ceiling_per=128.0, style='plant', lights='pendant', skirting=None)
    plant.bands = [(12.0, T + 'paint_grey_dark.png'), (1e6, T + 'concrete_board.png')]
    S['plant'] = plant
    connect(bc, 'N', plant, -90.0, 90.0, y1=140.0, kind='fire')
    old = Space('Old_Workings', 1200.0, 1316.0, z1 + 16.0, z1 + 700.0, h=150.0, y=BASEMENT,
                floor=T + 'concrete_board.png', floor_per=128.0, wall=T + 'plaster_cream.png',
                ceiling=T + 'concrete_board.png', ceiling_per=128.0, style='workings', lights='pendant', skirting=None)
    old.bands = bc.bands
    S['old'] = old
    connect(bc, 'N', old, 1200.0, 1316.0, y1=140.0, kind='arch', casing=False)
    sec = Space('Security_Corridor', 1100.0, 1216.0, 4300.0, z0 - 16.0, h=150.0, y=BASEMENT,
                floor=T + 'vinyl_tiles.png', floor_per=68.0, wall=T + 'paint_beige.png',
                ceiling=T + 'concrete_board.png', ceiling_per=128.0, style='security', lights='pendant', skirting=None)
    sec.bands = [(12.0, T + 'paint_grey_dark.png'), (60.0, T + 'paint_teal.png'), (1e6, T + 'paint_beige.png')]
    S['security'] = sec
    connect(sec, 'N', bc, 1100.0, 1216.0, y1=140.0, kind='arch', casing=False)
    office = Space('Security_Office', 1232.0, 1640.0, 4500.0, 4800.0, h=150.0, y=BASEMENT, floor=T + 'vinyl_tiles.png',
                   floor_per=68.0, wall=T + 'paint_beige.png', ceiling=T + 'concrete_board.png', ceiling_per=128.0,
                   style='secoffice', lights='wrap', skirting=None)
    office.bands = sec.bands
    S['secoffice'] = office
    office.door = connect(office, 'W', sec, 4540.0, 4590.0, kind='door')
    o = connect(office, 'W', sec, 4640.0, 4760.0, y1=110.0, kind='mesh', casing=False)
    o['y0'] = 60.0
    for op in sec.openings['E']:
        if op['a'] == 4640.0:
            op['y0'] = 60.0


# --- windows, screens and doors ------------------------------------------------------------

BAY = 68.0                   # a window bay: the blinds' width and then some
MULLION_W = 3.0
FRAME_TEX = T + 'aluminium_satin.png'
SILL_TEX = T + 'laminate_teak.png'


def windows(S):
    """Window bays along every exterior side, round what is already open."""
    for s in SPACES:
        for side in s.exterior:
            a, b = s.ext_span.get(side, s.span(side))
            if s.style == 'terrace':
                continue
            if s.style == 'atrium':
                y0, y1 = 4.0, s.h - 20.0         # the curtain wall, floor to ceiling
            elif s.style == 'corridor':
                y0, y1 = 14.0, s.h - 10.0        # a tall light at the corridor's end
            elif s.style == 'forgotten':
                y0, y1 = 30.0, s.h - 8.0
            else:
                y0, y1 = 40.0, s.h - 10.0        # ribbon windows, sill to ceiling
            width = b - a
            if width < BAY + 30.0:
                continue
            n = int((width - 40.0) // BAY)
            start = (a + b) / 2.0 - n * BAY / 2.0
            # Runs of bays, broken where a column or a partition meets the wall.
            run = []
            for k in range(n):
                u0, u1 = start + k * BAY, start + (k + 1) * BAY
                if s.free(side, u0 - 4.0, u1 + 4.0):
                    run.append((u0, u1))
                else:
                    _window_run(s, side, run, y0, y1)
                    run = []
                if s.style in ('open',) and k % 6 == 5:
                    _window_run(s, side, run, y0, y1)
                    run = []
            _window_run(s, side, run, y0, y1)


def _window_run(s, side, bays, y0, y1):
    if not bays:
        return
    o = s.opening(side, bays[0][0], bays[-1][1], y0, y1, 'window')
    o['bays'] = list(bays)


def _plane_rect(s, side, u0, u1, y0, y1, d0, d1):
    """A box on *side*'s wall: u along it, y absolute, d from the inner
    face outward (positive into the wall and beyond)."""
    if side == 'S':
        return (u0, y0, s.z0 - d1), (u1, y1, s.z0 - d0)
    if side == 'N':
        return (u0, y0, s.z1 + d0), (u1, y1, s.z1 + d1)
    if side == 'W':
        return (s.x0 - d1, y0, u0), (s.x0 - d0, y1, u1)
    return (s.x1 + d0, y0, u0), (s.x1 + d1, y1, u1)


def window_details(s, side, o, rng):
    """Glass, mullions and transom, the frame, a deep sill inside with
    things on it, a radiator under, a venetian blind in each bay."""
    p = '%s_Win%s_%d' % (s.name, side, int(o['a']))
    y0, y1 = s.y + o['y0'], s.y + o['y1']
    a, b = o['a'], o['b']
    glass = rooms.brush(uname(p + '_Glass'), *_plane_rect(s, side, a, b, y0, y1, WT * 0.5 - 0.3, WT * 0.5 + 0.3),
                        'default.png', **WINDOW_GLASS)
    add(glass)
    tall = (y1 - y0) > 200.0
    transoms = ([y0 + (y1 - y0) * f for f in (0.28, 0.56, 0.84)] if tall else [y0 + (y1 - y0) * 0.74])
    for u in [a] + [u1 for _, u1 in o['bays'][:-1]] + [b]:
        lo, hi = max(a, u - MULLION_W / 2.0), min(b, u + MULLION_W / 2.0)
        if hi - lo < 1.0:
            lo, hi = (u - MULLION_W, u) if u >= b else (u, u + MULLION_W)
        box(p + '_Mullion', *_plane_rect(s, side, lo, hi, y0, y1, -0.6, WT * 0.5 + 0.8), FRAME_TEX, per=16.0)
    for yt in transoms:
        box(p + '_Transom', *_plane_rect(s, side, a, b, yt - 1.2, yt + 1.2, -0.4, WT * 0.5 + 0.8), FRAME_TEX, per=16.0)
    box(p + '_Head', *_plane_rect(s, side, a, b, y1 - 2.0, y1, -0.6, WT), FRAME_TEX, per=16.0)
    # The sill: a deep teak board standing into the room.
    if o['y0'] > 0.0:
        box(p + '_Sill', *_plane_rect(s, side, a - 3.0, b + 3.0, y0 - 1.6, y0, -11.0, WT * 0.5), SILL_TEX, per=48.0)
    blinds = ('Venetian_Blind_70s', 'Venetian_Blind_70s_Half', 'Venetian_Blind_70s_Up', 'Venetian_Blind_70s_Half',
              'Venetian_Blind_70s', 'Venetian_Blind_70s_Up', 'Venetian_Blind_70s_Half', 'Venetian_Blind_70s_Shut')
    sill_things = ('Cactus_Desk', 'Succulent_Bowl', 'Spider_Plant_Desk', 'Snake_Plant', 'Aspidistra')
    for k, (u0, u1) in enumerate(o['bays']):
        uc = (u0 + u1) / 2.0
        x, z = wall_point(s, side, uc, 3.0)
        if not tall:
            choice = blinds[int(rng.integers(0, len(blinds)))] if s.style not in ('corridor', 'forgotten') else 'Venetian_Blind_70s_Up'
            M70(p + '_Blind', choice, x, z, YAW_IN[side], y=y1 - 0.5)
        else:
            if k % 2 == 0:
                M70(p + '_Blind', 'Venetian_Blind_70s_Up', x, z, YAW_IN[side], y=y1 - 0.5)
        if o['y0'] > 0.0 and not tall:
            if k % 2 == 0 and u1 + BAY * 0.5 <= b + 1.0:
                rx, rz = wall_point(s, side, u1, 2.0)
                M70(p + '_Radiator', 'Radiator_70s', rx, rz, YAW_IN[side], y=s.y)
            r = rng.random()
            sx_, sz_ = wall_point(s, side, uc + rng.uniform(-14.0, 14.0), -5.0)
            if r < 0.28:
                plant(p + '_SillPlant', sill_things[int(rng.integers(0, len(sill_things)))], sx_, sz_,
                      rng.uniform(0, 360), y=y0)
            elif r < 0.42:
                _paper_stack(p + '_SillPapers', sx_, sz_, y0, rng)
            elif r < 0.5:
                spot(MUG_SPOTS, sx_, y0, sz_, rng.uniform(0, 360), MUGS[int(rng.integers(0, len(MUGS)))])


def _paper_stack(name, x, z, y, rng, n=None):
    n = n or int(rng.integers(2, 6))
    for k in range(n):
        dx, dz = rng.uniform(-1.5, 1.5), rng.uniform(-1.5, 1.5)
        tex = (T + 'typed_memo.png', T + 'requisition_form.png', T + 'ledger_page.png', T + 'rota.png')[k % 4]
        face(name, (x - 6.0 + dx, y + k * 0.12, z - 8.0 + dz), (x + 6.0 + dx, y + 0.1 + k * 0.12, z + 8.0 + dz),
             'top', tex, back=T + 'laminate_white.png', angle=float(rng.integers(0, 4) * 90 + rng.uniform(-8, 8)))


def glass_screen(o, mesh=False):
    """A glazed screen in an opening between two spaces: aluminium
    mullions every bay, glass, a transom; wired glass for *mesh*."""
    a, side = o['space'], o['side']
    g0, g1 = o['g']
    mid = (g0 + g1) / 2.0
    y0, y1 = a.y + o['y0'], a.y + o['y1']
    along_x = side in ('S', 'N')

    def rect(u0, u1, ya, yb, w0, w1):
        return ((u0, ya, w0), (u1, yb, w1)) if along_x else ((w0, ya, u0), (w1, yb, u1))
    p = 'Screen_%s_%s_%d' % (a.name, side, int(o['a']))
    add(rooms.brush(uname(p + '_Glass'), *rect(o['a'], o['b'], y0, y1, mid - 0.3, mid + 0.3), 'default.png',
                    **WINDOW_GLASS))
    n = max(1, int(round((o['b'] - o['a']) / BAY)))
    for k in range(n + 1):
        u = o['a'] + (o['b'] - o['a']) * k / n
        box(p + '_Mullion', *rect(u - 1.5, u + 1.5, y0, y1, g0 - 0.5, g1 + 0.5), FRAME_TEX, per=16.0)
    box(p + '_Base', *rect(o['a'], o['b'], y0 - 1.0, y0 + 1.0, g0 - 1.0, g1 + 1.0), FRAME_TEX, per=16.0)
    if mesh:
        u = o['a']
        while u < o['b']:
            box(p + '_WireV', *rect(u, u + 0.3, y0, y1, mid + 0.3, mid + 0.6), T + 'rubber_black.png', per=8.0)
            u += 4.0
        y = y0
        while y < y1:
            box(p + '_WireH', *rect(o['a'], o['b'], y, y + 0.3, mid + 0.3, mid + 0.6), T + 'rubber_black.png', per=8.0)
            y += 4.0
    else:
        yt = y0 + (y1 - y0) * 0.8
        box(p + '_Transom', *rect(o['a'], o['b'], yt - 1.2, yt + 1.2, g0 - 0.5, g1 + 0.5), FRAME_TEX, per=16.0)


def openings_details(S, rng):
    """Every portal's threshold and lining; the doors in it."""
    for o in PORTALS:
        o['g'] = portal_frame(o)
        kind = o['kind']
        s = o['space']
        if kind == 'door':
            locked = getattr(o.get('other'), 'style', '') == 'corridor' and rng.random() < 0.55
            number = getattr(s, 'number', None)
            if s.style in ('office',) and rng.random() < 0.3:
                door_leaf(o, 'open', number=number)
            else:
                door_leaf(o, 'shut', locked=(s.style == 'office' and locked), number=number)
        elif kind in ('door2', 'terrace'):
            _double_doors(o, rng, glazed=kind == 'terrace')
        elif kind == 'fire':
            _fire_doors(o)
        elif kind == 'fire_well':
            door_leaf(o, 'shut', tex=T + 'door_walnut_kick.png')
        elif kind == 'glass':
            glass_screen(o)
        elif kind == 'mesh':
            glass_screen(o, mesh=True)
    # The halls' doorways: the lining through our wall.
    a = S['atrium']
    for o in a.openings['N']:
        if o['kind'] != 'halls':
            continue
        y0, y1 = a.y + o['y0'], a.y + o['y1']
        n = 'Halls_Door_%d' % int(o['y0'])
        box(n + '_Sill', (o['a'], y0 - 16.0, a.z1), (o['b'], y0 + 0.3, a.z1 + WT + 8.0), T + 'aluminium_satin.png',
            per=32.0)
        for u0, u1 in ((o['a'] - 0.1, o['a'] + 1.5), (o['b'] - 1.5, o['b'] + 0.1)):
            box(n + '_Jamb', (u0, y0, a.z1), (u1, y1, a.z1 + WT + 8.0), T + 'bronze_anodised.png', per=32.0)
        box(n + '_Head', (o['a'], y1 - 1.5, a.z1), (o['b'], y1, a.z1 + WT + 8.0), T + 'bronze_anodised.png', per=32.0)
        for u0, u1 in ((o['a'] - 6.0, o['a']), (o['b'], o['b'] + 6.0)):
            box(n + '_Casing', (u0, y0, a.z1 - 1.5), (u1, y1 + 6.0, a.z1), T + 'bronze_anodised.png', per=32.0)
        box(n + '_CasingH', (o['a'], y1, a.z1 - 1.5), (o['b'], y1 + 6.0, a.z1), T + 'bronze_anodised.png', per=32.0)


def _double_doors(o, rng, glazed=False):
    """Two leaves meeting in the middle, each hung from its outer jamb;
    the pair sometimes propped open."""
    a, side = o['space'], o['side']
    g0, g1 = o['g']
    mid = (g0 + g1) / 2.0
    um = (o['a'] + o['b']) / 2.0
    along_x = side in ('S', 'N')
    faces = ('north', 'south') if along_x else ('east', 'west')
    top = a.y + min(o['y1'], DOOR_H + 10.0) - 1.2
    if glazed and o['y1'] > DOOR_H + 20.0:
        # Fixed glass over the doors, a bronze transom between.
        along = side in ('S', 'N')

        def rect(ua, ub, ya, yb, wa, wb):
            return ((ua, ya, wa), (ub, yb, wb)) if along else ((wa, ya, ua), (wb, yb, ub))
        add(rooms.brush(uname('Door2_%s_Overlight' % a.name), *rect(o['a'], o['b'], top + 4.0, a.y + o['y1'],
                                                                     mid - 0.3, mid + 0.3), 'default.png',
                        **WINDOW_GLASS))
        box('Door2_%s_Transom' % a.name, *rect(o['a'], o['b'], top + 1.2, top + 4.0, g0 - 0.5, g1 + 0.5),
            T + 'bronze_anodised.png', per=16.0)
        for yt in (top + (a.y + o['y1'] - top) * f for f in (0.35, 0.7)):
            box('Door2_%s_Transom' % a.name, *rect(o['a'], o['b'], yt - 1.2, yt + 1.2, g0 - 0.5, g1 + 0.5),
                T + 'bronze_anodised.png', per=16.0)
        box('Door2_%s_Mullion' % a.name, *rect(um - 1.5, um + 1.5, top, a.y + o['y1'], g0 - 0.5, g1 + 0.5),
            T + 'bronze_anodised.png', per=16.0)
    for half, (u0, u1), hinge in (('A', (o['a'] + 1.2, um - 0.2), 'min'), ('B', (um + 0.2, o['b'] - 1.2), 'max')):
        tex = {f: T + 'walnut_panel.png' for f in FACES}
        for f in faces:
            tex[f] = T + 'door_walnut_kick.png'
        lo, hi = ((u0, a.y + 0.4, mid - 2.0), (u1, top, mid + 2.0)) if along_x else \
            ((mid - 2.0, a.y + 0.4, u0), (mid + 2.0, top, u1))
        if glazed:
            tex = {f: T + 'bronze_anodised.png' for f in FACES}
        b = rooms.brush(uname('Door2_%s_%s_%d%s' % (a.name, side, int(o['a']), half)), lo, hi, tex)
        if glazed:
            # A bronze frame round a big pane: the leaf brush is the frame's
            # stile; the glass goes in as a door of its own, moving with it?
            # No -- a leaf is one brush: the glass door is the whole leaf.
            b.update(WINDOW_GLASS)
        b['uv_scale'] = {f: [(-1.0 if half == 'A' else 1.0), 1.0] for f in faces}
        b.update({'is_door': True, 'door_mode': 'swing', 'door_hinge': hinge, 'door_swing_angle': 95.0,
                  'door_swing_side': 'away', 'door_speed': 140.0, 'open_time': 5.0, 'door_locked': False,
                  'door_auto_open': False})
        add(b)


def _fire_doors(o):
    """A pair of fire doors held open on their magnets (the model), with
    the FIRE DOOR KEEP SHUT sign over -- ironically."""
    a, side = o['space'], o['side']
    g0, g1 = o['g']
    mid = (g0 + g1) / 2.0
    um = (o['a'] + o['b']) / 2.0
    if side in ('S', 'N'):
        x, z = um, mid
        yaw = 0.0 if side == 'N' else 180.0
    else:
        x, z = mid, um
        yaw = 90.0 if side == 'E' else -90.0
    M70('Fire_Doors_%s' % a.name, 'Fire_Door_Pair_70s', x, z, yaw, y=a.y)


# --- light ---------------------------------------------------------------------------------

#: Where the daylight comes from: high over the city to the south-west.
#: The sun: bearing 235 (south-west by west), 30 degrees up; the point the
#: sunlit volumes are lit from, far out along that line.
SUN_AZIMUTH, SUN_ELEVATION = 235.0, 30.0
SUN_POINT = (16000.0 * math.sin(math.radians(SUN_AZIMUTH)), 16000.0 * math.tan(math.radians(SUN_ELEVATION)),
             16000.0 * math.cos(math.radians(SUN_AZIMUTH)))
DAY_COLOUR = (226, 236, 255)
TUBE_COLOUR = (255, 248, 232)
FLICKER = []                 # (light thing) to flicker


def _cells(a, b, step):
    n = max(1, int(math.ceil((b - a) / step)))
    return [a + (b - a) * i / n for i in range(n + 1)]


def volumes(s, intensity=1.0, colour=TUBE_COLOUR, step=420.0, drop=34.0):
    """Tile the space with flat volumes, each lit from just under the
    ceiling over its middle; neighbours meet VOLUME_EDGE apart."""
    g = 8.0
    xs, zs = _cells(s.x0, s.x1, step), _cells(s.z0, s.z1, step)
    for i in range(len(xs) - 1):
        for j in range(len(zs) - 1):
            lo = (xs[i] + (g if i else 0.0), s.y, zs[j] + (g if j else 0.0))
            hi = (xs[i + 1] - (g if i < len(xs) - 2 else 0.0), s.top, zs[j + 1] - (g if j < len(zs) - 2 else 0.0))
            src = ((lo[0] + hi[0]) / 2.0, s.top - drop, (lo[2] + hi[2]) / 2.0)
            k = intensity
            if s.style == 'open' and _near_window(s, src[0], src[2], WINDOW_BAND):
                k = intensity * 0.3     # the window side's rows are switched off
            THINGS.volume('%s_Light' % s.name, lo, hi, round(k, 3), colour, source=src)


#: Which way each side's windows look, and whether the sun (south-west,
#: hd_sun_azimuth 215) comes in at them.
OUTWARD = {'S': (0.0, -1.0), 'N': (0.0, 1.0), 'W': (-1.0, 0.0), 'E': (1.0, 0.0)}
SUNNY = ('S', 'W')
SKY_COLOUR = (214, 228, 255)
SUN_COLOUR = (255, 238, 212)


def daylight(s, strength=1.0):
    """By each window wall: daylight. On the sunny sides (south and west) a
    deep band lit from the sun's point far out over the city, warm; on the
    others a shallower one lit from the sky high outside the glass, cool.
    Each band is cut in lengths along the wall."""
    for side in s.exterior:
        wins = [o for o in s.openings[side] if o['kind'] == 'window']
        if not wins:
            continue
        across = (s.x1 - s.x0) if side in ('W', 'E') else (s.z1 - s.z0)
        sunny = side in SUNNY
        depth = min(across, (360.0 if sunny else 220.0) * (1.6 if s.style == 'atrium' else 1.0))
        a, b = min(o['a'] for o in wins), max(o['b'] for o in wins)
        steps = _cells(a, b, 420.0)
        sky_depth = min(across, 200.0 * (1.8 if s.style == 'atrium' else 1.0))
        for u0, u1 in zip(steps[:-1], steps[1:]):
            ox, oz = OUTWARD[side]
            if sunny:
                lo, hi = wall_box(s, side, u0 + 4.0, u1 - 4.0, 0.0, s.h, 0.0, depth)
                THINGS.volume('%s_Daylight_Sun' % s.name, lo, hi, round(0.95 * strength, 3), SUN_COLOUR,
                              source=SUN_POINT)
            # The sky's light through the glass, from high outside it: on
            # the floor and desks by the window, falling off into the room.
            lo, hi = wall_box(s, side, u0 + 4.0, u1 - 4.0, 0.0, s.h, 0.0, sky_depth)
            cx, cz = (lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0
            src = (cx + ox * 300.0, s.y + s.h + 260.0, cz + oz * 300.0)
            THINGS.volume('%s_Daylight_Sky' % s.name, lo, hi, round(0.6 * strength, 3), SKY_COLOUR, source=src)


#: How far in from the glass an open plan's lights are left off on a
#: bright day (the energy campaign's posters say so).
WINDOW_BAND = 400.0


def _near_window(s, x, z, d):
    """Whether (x, z) is within *d* of one of the space's window walls:
    where people leave the lights off on a bright day."""
    for side in s.exterior:
        if not any(o['kind'] == 'window' for o in s.openings[side]):
            continue
        dist = {'S': z - s.z0, 'N': s.z1 - z, 'W': x - s.x0, 'E': s.x1 - x}[side]
        if dist < d:
            return True
    return False


def fittings(s, rng):
    """The light fittings on the ceiling, by the space's kind of light:
    troffers in a grid, wrap-around battens in rows, white domes, cylinder
    downlights; a few dead, one or two flickering."""
    y = s.top
    w, d = s.x1 - s.x0, s.z1 - s.z0
    kind = s.lights
    if kind in ('troffer', 'troffer_small'):
        # Long along the space's long axis.
        along_z = d >= w
        L, W_ = (d, w) if along_z else (w, d)
        n = max(1, int(L // 150.0))
        m = max(1, int(W_ // 170.0))
        if kind == 'troffer_small':
            n, m = 1 if L < 300 else 2, 1
        for i in range(n):
            for j in range(m):
                u = (i + 0.5) * L / n
                v = (j + 0.5) * W_ / m
                x, z = (s.x0 + v, s.z0 + u) if along_z else (s.x0 + u, s.z0 + v)
                dead = rng.random() < 0.06
                M70('%s_Troffer' % s.name, 'Troffer_70s_Off' if dead else 'Troffer_70s', x, z,
                    0.0 if along_z else 90.0, y=y)
                if dead and rng.random() < 0.5 and s.style == 'corridor':
                    FLICKER.append(THINGS.lamp('%s_Flicker' % s.name, x, y - 12.0, z, radius=180.0, intensity=0.9,
                                               colour=TUBE_COLOUR))
    elif kind == 'wrap':
        along_z = d >= w
        L, W_ = (d, w) if along_z else (w, d)
        rows = max(1, int(W_ // 130.0))
        per = max(1, int(L // 90.0))
        for j in range(rows):
            v = (j + 0.5) * W_ / rows
            for i in range(per):
                u = (i + 0.5) * L / per
                x, z = (s.x0 + v, s.z0 + u) if along_z else (s.x0 + u, s.z0 + v)
                if getattr(s, 'avoid', None) and any(ax0 <= x <= ax1 and az0 <= z <= az1
                                                    for ax0, ax1, az0, az1 in s.avoid):
                    continue
                near = _near_window(s, x, z, WINDOW_BAND if s.style == 'open' else 260.0)
                dead = rng.random() < 0.04 or (near and rng.random() < (0.93 if s.style == 'open' else 0.75))
                M70('%s_Wrap' % s.name, 'Fluorescent_Wrap_70s_Off' if dead else 'Fluorescent_Wrap_70s', x, z,
                    90.0 if along_z else 0.0, y=y)
    elif kind in ('panel', 'panel_off'):
        # Big square opal panels on standoffs, on the ceiling grid: a row
        # down a corridor, a grid in a room; a few dead.
        along_z = d >= w
        L, W_ = (d, w) if along_z else (w, d)
        n = max(1, int(L // 140.0))
        m = max(1, int(W_ // 160.0))
        for i in range(n):
            for j in range(m):
                u = (i + 0.5) * L / n
                v = (j + 0.5) * W_ / m
                x, z = (s.x0 + v, s.z0 + u) if along_z else (s.x0 + u, s.z0 + v)
                dead = kind == 'panel_off' or rng.random() < 0.07 or (
                    s.style != 'corridor' and _near_window(s, x, z, 120.0) and rng.random() < 0.6)
                long_ = s.style != 'corridor' and (i + j) % 3 == 1
                model = 'Panel_Light_70s' + ('_Long' if long_ else '') + ('_Off' if dead else '')
                M70('%s_Panel' % s.name, model, x, z, 90.0 if along_z else 0.0, y=y)
                if dead and kind == 'panel' and rng.random() < 0.5 and s.style == 'corridor':
                    FLICKER.append(THINGS.lamp('%s_Flicker' % s.name, x, y - 12.0, z, radius=160.0, intensity=0.8,
                                               colour=TUBE_COLOUR))
    elif kind == 'pendant':
        along_z = d >= w
        L = max(d, w)
        n = max(1, int(L // 170.0))
        for i in range(n):
            u = (i + 0.5) * L / n
            x, z = (s.cx, s.z0 + u) if along_z else (s.x0 + u, s.cz)
            M70('%s_Pendant' % s.name, 'Dome_Pendant_70s_White', x, z, 0.0, y=y)
    elif kind == 'downlight':
        for i in range(max(1, int(w // 110.0))):
            for j in range(max(1, int(d // 110.0))):
                M70('%s_Downlight' % s.name, 'Downlight_70s', s.x0 + (i + 0.5) * w / max(1, int(w // 110.0)),
                    s.z0 + (j + 0.5) * d / max(1, int(d // 110.0)), 0.0, y=y)
    elif kind == 'bulb':
        M70('%s_Pendant' % s.name, 'Dome_Pendant_70s_White', s.cx, s.cz, 0.0, y=y)


#: How strong a space's own lights are, by its kind; a space with windows
#: has them dimmed by DAYLIT_DIM so the daylight does the work.
OWN_LIGHT = {'corridor': 0.8, 'service': 0.8, 'basement': 0.6, 'stairs': 0.6, 'plant': 0.55, 'workings': 0.35,
             'security': 0.55, 'secoffice': 0.7, 'cleaner': 0.5, 'director': 0.5, 'ante': 0.75, 'boardroom': 0.7,
             'meeting': 0.8, 'atrium': 0.45, 'terminals': 0.9, 'forgotten': 0.12, 'open': 0.6, 'office': 0.6,
             'library': 0.7, 'records': 0.8, 'typing': 0.8, 'accounts': 0.8, 'copier': 0.85, 'break': 0.75}
DAYLIT_DIM = 0.5


def light_space(s, rng):
    if s.style == 'terrace':
        return
    fittings(s, rng)
    intensity = OWN_LIGHT.get(s.style, 0.8)
    windows_ = any(o['kind'] == 'window' for side in s.exterior for o in s.openings[side])
    if windows_ and s.style not in ('terminals', 'corridor'):
        intensity *= DAYLIT_DIM
    colour = (255, 238, 214) if s.style in ('director', 'ante', 'boardroom', 'library') else TUBE_COLOUR
    if s.style in ('basement', 'stairs', 'plant', 'workings', 'security', 'cleaner'):
        colour = (255, 236, 205)
    if s.style == 'atrium':
        volumes(s, intensity, colour, step=480.0, drop=120.0)
    elif s.style == 'stairs':
        # Two storeys: a volume each.
        mid = FLOOR - 4.0
        THINGS.volume('%s_Light_Low' % s.name, (s.x0, s.y, s.z0), (s.x1, mid, s.z1), intensity, colour,
                      source=(s.cx, mid - 40.0, (s.z0 + s.z1) / 2.0 + 80.0))
        THINGS.volume('%s_Light_High' % s.name, (s.x0, mid + 16.0, s.z0), (s.x1, s.top, s.z1), intensity, colour,
                      source=(s.cx, s.top - 30.0, s.z0 + 60.0))
    elif s.style == 'corridor' and s.lights == 'panel':
        # A pool under each panel, darker between: a volume a fitting.
        along_z = (s.z1 - s.z0) >= (s.x1 - s.x0)
        L = max(s.z1 - s.z0, s.x1 - s.x0)
        n = max(1, int(L // 140.0))
        for i in range(n):
            u0, u1 = L * i / n, L * (i + 1) / n
            if along_z:
                lo, hi = (s.x0, s.y, s.z0 + u0 + (8.0 if i else 0.0)), (s.x1, s.top, s.z0 + u1)
            else:
                lo, hi = (s.x0 + u0 + (8.0 if i else 0.0), s.y, s.z0), (s.x0 + u1, s.top, s.z1)
            src = ((lo[0] + hi[0]) / 2.0, s.top - 14.0, (lo[2] + hi[2]) / 2.0)
            THINGS.volume('%s_Light' % s.name, lo, hi, intensity * float(rng.uniform(0.85, 1.1)), colour, source=src)
    else:
        volumes(s, intensity, colour)
    daylight(s, 1.0 if s.style != 'forgotten' else 1.3)


#: The rooms whose light switch works: it puts out the room's own light
#: (its volumes and lamps, not the daylight) and its fittings go dark.
SWITCHED = ('office', 'meeting', 'boardroom', 'director', 'ante', 'library', 'break', 'copier', 'secoffice',
            'cleaner', 'records', 'typing', 'accounts', 'terminals')
LIT_FITTINGS = ('Panel_Light_70s', 'Panel_Light_70s_Long', 'Troffer_70s', 'Fluorescent_Wrap_70s')


def _io(target, input_, parameter='', delay=0.0):
    p = target['properties']
    return {'output': 'OnTrigger', 'target': p['name'], 'input': input_, 'parameter': parameter,
            'delay': float(delay), 'fire_once': False, 'target_id': p['id']}


def use_button(name, lo, hi, conns, label='Use'):
    """An invisible use trigger over *lo*..*hi*: pressing Use at it fires
    *conns* (OnTrigger)."""
    b = rooms.brush(uname(name), lo, hi, {f: 'tools/trigger.jpg' for f in FACES})
    b.update({'is_trigger': True, 'trigger_type': 'Multiple', 'trigger_activation': 'use', 'use_label': label,
              'io_connections': conns})
    return add(b)


def wire_switches():
    """Each switched room's switch, by its door: a use trigger that toggles
    the room's light volumes and lamps and swaps its lit fittings for dark
    ones (twins placed hidden)."""
    n = 0
    for s in SPACES:
        if s.style not in SWITCHED or not getattr(s, 'switches', None):
            continue
        conns = []
        for t in getattr(s, 'light_things', []):
            p = t['properties']
            name = p.get('name', '')
            if t['type'] == 'light_volume' and 'Daylight' not in name:
                conns.append(_io(t, 'ToggleVisibility'))
            elif t['type'] == 'light':
                conns.append(_io(t, 'Toggle'))
            elif t['type'] == 'prop':
                path = p.get('model_path', '')
                base = path.rsplit('/', 1)[-1][:-4]
                if base in LIT_FITTINGS and have_model('1970s/%s_Off.obj' % base):
                    twin = M70(name.split('/')[-1] + '_Dark', base + '_Off', t['pos'][0], t['pos'][2],
                               p['rotation'][1], y=t['pos'][1], hidden=True)
                    conns += [_io(t, 'ToggleVisibility'), _io(twin, 'ToggleVisibility')]
        if not conns:
            continue
        side, u = s.switches[0]
        lo, hi = wall_box(s, side, u - 4.0, u + 9.0, 54.0, 76.0, -2.0, 6.0)
        use_button(s.name + '_Light_Switch', lo, hi, conns, label='Light switch')
        n += 1
    return n


def flicker_timers(rng):
    """Each flickering tube's light: a timer toggling it in a stutter."""
    for k, light in enumerate(FLICKER):
        p = light['properties']
        name = uname('Flicker_Timer_%d' % k)
        tid = rooms._id(name)
        conns = []
        t = 0.0
        for j in range(6):
            t += float(rng.uniform(0.04, 0.3))
            conns.append({'output': 'OnTimer', 'target': p['name'], 'input': 'Toggle', 'parameter': '',
                          'delay': round(t, 3), 'fire_once': False, 'target_id': p['id']})
        THINGS.out.append({'type': 'logic_timer', 'pos': [light['pos'][0], light['pos'][1] - 20.0, light['pos'][2]],
                           'properties': {'type': 'logic_timer', 'name': rooms.PREFIX + name, 'id': tid,
                                          'interval': round(float(rng.uniform(2.5, 6.0)), 2), 'timer_enabled': True,
                                          'start_on': True, 'one_shot': False, 'io_enabled': True},
                           'io_connections': conns})


# --- the finish on every wall ----------------------------------------------------------------

CROWN_TEX = T + 'walnut_panel.png'
CAMPAIGN = sorted(office_paper.CAMPAIGN)
PRINTS = ('print_circles.png', 'print_arcs.png', 'painting_field.png', 'painting_stripes.png', 'poster_travel.png',
          'poster_coast.png', 'photo_woodland.png', 'poster_tidy.png', 'poster_energy.png')
BOARDS = ('corkboard.png', 'corkboard_b.png', 'corkboard_c.png', 'corkboard_d.png')
SHEETS = ('rota.png', 'holiday_sheet.png', 'price_list.png', 'requisition_form.png', 'ledger_page.png',
          'typed_memo.png', 'calendar_1979.png')


def finish(s):
    """Skirting and dado rail along every solid stretch, the dark crown
    band round the top of the walls."""
    p = s.name + '_'
    if s.style == 'terrace':
        return
    for side in SIDES:
        a, b = s.span(side)
        for kind, u0, u1, o in _cut(a, b, s.openings[side]):
            if kind == 'open' and o['y0'] <= 0.0:
                continue
            if s.skirting:
                lo, hi = wall_box(s, side, u0, u1, 0.0, 7.0, 0.0, 1.0)
                box(p + 'Skirting', lo, hi, s.skirting, per=48.0)
            if s.dado and (kind == 'solid' or o['y0'] >= 54.0):
                lo, hi = wall_box(s, side, u0, u1, 50.0, 53.0, 0.0, 1.2)
                box(p + 'Dado', lo, hi, s.dado, per=48.0)
        if s.style not in ('basement', 'plant', 'workings', 'stairs', 'cleaner', 'security', 'secoffice', 'atrium',
                           'terrace'):
            lo, hi = wall_box(s, side, a, b, s.h - 6.0, s.h, 0.0, 1.0)
            box(p + 'Crown', lo, hi, CROWN_TEX, per=48.0)


def _slot(s, side, width, rng, margin=12.0, tries=10, lo=None, hi=None):
    """A free stretch *width* long on *side*'s wall, or None; taken."""
    a, b = s.span(side)
    a, b = (lo if lo is not None else a) + margin, (hi if hi is not None else b) - margin - width
    if b <= a:
        return None
    for _ in range(tries):
        u = float(rng.uniform(a, b))
        if s.free(side, u - 6.0, u + width + 6.0):
            s.take(side, u, u + width)
            return u
    return None


def _flat(s, side, name, u0, u1, y0, y1, tex, depth=0.25, back=None, off=0.0):
    """A flat picture on the wall: *tex* once on the face looking in."""
    lo, hi = wall_box(s, side, u0, u1, y0, y1, off, off + depth)
    inner = INNER[side]
    flip = side in ('S', 'E')
    return face(name, lo, hi, inner, T + tex, back=back or T + 'laminate_white.png',
                scale=(-1.0 if flip else 1.0, 1.0))


def poster(s, side, u, rng, tex=None, taped=None):
    """A campaign poster, taped (curling) or in an aluminium clip frame."""
    tex = tex or (rng.choice(CAMPAIGN) + '.png')
    w, h = 24.0, 36.0
    y0 = 58.0 + float(rng.uniform(-3, 5))
    taped = rng.random() < 0.55 if taped is None else taped
    if taped:
        _flat(s, side, s.name + '_Poster', u, u + w, y0, y0 + h, tex, depth=0.15)
        for du in (0.0, w - 4.0):
            _flat(s, side, s.name + '_Tape', u + du, u + du + 4.0, y0 + h - 2.0, y0 + h + 1.2, 'laminate_white.png',
                  depth=0.2, off=0.0)
    else:
        lo, hi = wall_box(s, side, u - 1.0, u + w + 1.0, y0 - 1.0, y0 + h + 1.0, 0.0, 0.6)
        box(s.name + '_Clip_Frame', lo, hi, T + 'aluminium_satin.png', per=16.0)
        _flat(s, side, s.name + '_Poster', u, u + w, y0, y0 + h, tex, depth=0.1, off=0.6)


def framed(s, side, u, rng, tex=None, w=40.0, h=30.0, y0=None):
    tex = tex or rng.choice(PRINTS)
    if tex in ('poster_travel.png', 'poster_coast.png', 'poster_tidy.png', 'poster_energy.png'):
        w, h = 26.0, 39.0
    y0 = y0 if y0 is not None else 66.0 + float(rng.uniform(-2, 4))
    frame = T + ('walnut_panel.png' if rng.random() < 0.6 else 'aluminium_satin.png')
    lo, hi = wall_box(s, side, u - 1.4, u + w + 1.4, y0 - 1.4, y0 + h + 1.4, 0.0, 1.0)
    box(s.name + '_Frame', lo, hi, frame, per=16.0)
    _flat(s, side, s.name + '_Print', u, u + w, y0, y0 + h, tex, depth=0.1, off=1.0)
    return w


def noticeboard(s, side, u, rng, tex=None, w=72.0):
    tex = tex or rng.choice(BOARDS)
    lo, hi = wall_box(s, side, u - 2.0, u + w + 2.0, 56.0, 106.0, 0.0, 1.2)
    box(s.name + '_Board_Frame', lo, hi, T + 'walnut_panel.png', per=16.0)
    _flat(s, side, s.name + '_Board', u, u + w, 58.0, 104.0, tex, depth=0.1, off=1.2)


def sheet(s, side, u, rng, tex=None, y0=None):
    tex = tex or rng.choice(SHEETS)
    y0 = y0 if y0 is not None else 70.0 + float(rng.uniform(-6, 10))
    _flat(s, side, s.name + '_Sheet', u, u + 15.0, y0, y0 + 20.0, tex, depth=0.12)


def planner(s, side, u, rng):
    lo, hi = wall_box(s, side, u - 1.0, u + 101.0, 61.0, 113.0, 0.0, 0.6)
    box(s.name + '_Planner_Frame', lo, hi, T + 'aluminium_satin.png', per=16.0)
    _flat(s, side, s.name + '_Planner', u, u + 100.0, 62.0, 112.0, 'wall_planner.png', depth=0.1, off=0.6)


def wall_model(s, side, u, model, y, off=0.0, w=0.0):
    x, z = wall_point(s, side, u + w / 2.0, off)
    return M70(s.name + '_' + model, model, x, z, YAW_IN[side], y=s.y + y)


def floor_model(s, side, u, model, off, w=0.0, yaw_jitter=0.0, rng=None, path=None):
    x, z = wall_point(s, side, u + w / 2.0, off)
    yaw = YAW_IN[side] + (float(rng.uniform(-yaw_jitter, yaw_jitter)) if rng is not None else 0.0)
    if path:
        return M(s.name + '_' + os.path.basename(path)[:-4], path, x, z, yaw, y=s.y)
    return M70(s.name + '_' + model, model, x, z, yaw, y=s.y)


def socket(s, side, u):
    lo, hi = wall_box(s, side, u, u + 8.0, 9.0, 13.0, 1.0, 1.4)
    face(s.name + '_Socket', lo, hi, INNER[side], T + 'wall_socket.png', back=T + 'plaster_cream.png')


def switch(s, side, u):
    lo, hi = wall_box(s, side, u, u + 5.0, 62.0, 67.0, 0.0, 0.5)
    box(s.name + '_Switch', lo, hi, T + 'plaster_cream.png', per=8.0)
    lo, hi = wall_box(s, side, u + 1.7, u + 3.3, 64.4, 66.0, 0.5, 0.9)
    box(s.name + '_Rocker', lo, hi, T + 'laminate_white.png', per=4.0)


def sign(s, side, u, index, y0=96.0, w=26.0, h=13.0, off=0.0):
    lo, hi = wall_box(s, side, u, u + w, y0, y0 + h, off, off + 0.6)
    atlas(s.name + '_Sign', lo, hi, INNER[side], T + 'signs_70s.png', office_paper.SIGN_GRID, index,
          back=T + 'aluminium_satin.png')


def room_plate(s, side, u, number, y0=86.0):
    k = int(number) - 401
    lo, hi = wall_box(s, side, u, u + 12.0, y0, y0 + 6.0, 0.0, 0.5)
    atlas(s.name + '_Plate', lo, hi, INNER[side], T + 'room_plates.png', office_paper.PLATE_GRID, k,
          back=T + 'bronze_anodised.png')


def wall_dressing(s, rng, palette, step=(60.0, 140.0)):
    """Fill each side's free wall with things from *palette*: a list of
    (weight, width, function(s, side, u, rng))."""
    weights = [w for w, _, _ in palette]
    total = sum(weights)
    for side in SIDES:
        a, b = s.span(side)
        u = a + float(rng.uniform(20.0, 60.0))
        while u < b - 30.0:
            r = rng.random() * total
            for w, width, fn in palette:
                r -= w
                if r <= 0:
                    break
            if u + width < b - 16.0 and s.free(side, u - 6.0, u + width + 6.0) and _wall_clear(s, side, u, u + width):
                s.take(side, u, u + width)
                fn(s, side, u, rng)
                u += width + float(rng.uniform(*step))
            else:
                u += 24.0


def _wall_clear(s, side, u0, u1):
    """Not across a window (whose wall is glass from the sill up)."""
    for o in s.openings[side]:
        if o['kind'] in ('window', 'glass', 'pair') and not (u1 <= o['a'] - 4.0 or u0 >= o['b'] + 4.0):
            return False
    return True


def sockets(s, rng, every=180.0):
    for side in SIDES:
        a, b = s.span(side)
        u = a + float(rng.uniform(30.0, 90.0))
        while u < b - 20.0:
            if _wall_clear(s, side, u, u + 8.0) and all(not (o['a'] - 4.0 < u + 8.0 and u < o['b'] + 4.0)
                                                         for o in s.openings[side]):
                socket(s, side, u)
            u += every * float(rng.uniform(0.7, 1.3))


def door_furniture(s, rng):
    """By each door into the space: the light switch, and on the corridor
    side the room's plate or sign."""
    for side in SIDES:
        for o in s.openings[side]:
            if o['kind'] in ('door', 'door2', 'arch', 'fire', 'fire_well', 'pair'):
                u = o['b'] + 10.0
                if s.free(side, u, u + 6.0) and s.style not in ('corridor', 'basement', 'atrium', 'terrace'):
                    switch(s, side, u)
                    s.take(side, u, u + 6.0)
                    s.switches = getattr(s, 'switches', []) + [(side, u)]


# --- what is in each kind of space ---------------------------------------------------------

def P_poster(w=24.0):
    return (3.0, w, lambda s, side, u, rng: poster(s, side, u, rng))


def P_print():
    return (2.0, 42.0, lambda s, side, u, rng: framed(s, side, u, rng))


def P_board():
    return (1.0, 76.0, lambda s, side, u, rng: noticeboard(s, side, u, rng))


def P_sheet():
    return (1.5, 16.0, lambda s, side, u, rng: sheet(s, side, u, rng))


def P_clock():
    return (0.6, 18.0, lambda s, side, u, rng: wall_model(s, side, u, rng.choice(CLOCKS), 118.0, 0.0, 18.0))


def P_extinguisher():
    def fn(s, side, u, rng):
        wall_model(s, side, u, 'Fire_Extinguisher', 28.0, 0.0, 20.0)
        sign(s, side, u - 3.0, 29, y0=72.0)
    return (0.8, 26.0, fn)


def P_alarm():
    def fn(s, side, u, rng):
        wall_model(s, side, u, 'Fire_Call_Point_70s', 76.0, 0.0, 10.0)
        wall_model(s, side, u, 'Fire_Bell_70s', 128.0, 0.0, 10.0)
    return (0.5, 12.0, fn)


def P_shelf():
    return (1.0, 68.0, lambda s, side, u, rng: wall_model(s, side, u, rng.choice(('Binder_Shelf_70s',
                                                                                     'Binder_Shelf_70s_B')),
                                                          62.0, 0.0, 68.0))


def P_files(n=None):
    def fn(s, side, u, rng):
        k = n or int(rng.integers(2, 4))
        for i in range(k):
            model = 'Filing_Cabinet_70s_Open' if rng.random() < 0.3 else 'Filing_Cabinet_70s'
            if not have_model('1970s/%s.obj' % model):
                model = 'Filing_Cabinet_70s'
            floor_model(s, side, u + i * 27.0, model, 19.0, 26.0, 1.5, rng)
            if rng.random() < 0.3:
                x, z = wall_point(s, side, u + i * 27.0 + 13.0, 19.0)
                top = s.y + 73.4
                if rng.random() < 0.5:
                    M70(s.name + '_Box_File', 'Box_File_70s', x, z, YAW_IN[side] + float(rng.uniform(-20, 20)), y=top)
                else:
                    spot(CLIPBOARD_SPOTS, x, top, z, YAW_IN[side] + float(rng.uniform(-30, 30)), rng.choice(CLIPS))
    return (1.2, 84.0, fn)


def P_lateral():
    return (0.8, 74.0, lambda s, side, u, rng: floor_model(s, side, u, 'Lateral_Files_70s', 15.0, 72.0, 0.0, rng))


def P_plant():
    return (0.9, 30.0, lambda s, side, u, rng: floor_model(s, side, u, None, 20.0, 30.0, 180.0, rng,
                                                           path='plants/%s.obj' % rng.choice(FLOOR_PLANTS)))


def P_cooler():
    return (0.3, 24.0, lambda s, side, u, rng: floor_model(s, side, u, 'Water_Cooler_70s', 14.0, 24.0, 3.0, rng))


def P_chairs():
    def fn(s, side, u, rng):
        if have_model('1970s/Waiting_Chairs_70s.obj') and rng.random() < 0.6:
            floor_model(s, side, u, 'Waiting_Chairs_70s', 16.0, 110.0, 1.0, rng)
        else:
            for i in range(3):
                floor_model(s, side, u + i * 30.0 + 5.0, rng.choice(('Side_Chair_70s', 'Side_Chair_70s_Brown')),
                            18.0, 20.0, 8.0, rng)
        x, z = wall_point(s, side, u - 8.0, 10.0)
        spot(PEDESTAL_ASHTRAY_SPOTS, x, s.y, z, float(rng.uniform(0, 360)), rng.choice(('pedestal_chrome',
                                                                                      'pedestal_sand')))
    return (0.5, 112.0, fn)


def P_bench():
    return (0.3, 86.0, lambda s, side, u, rng: floor_model(s, side, u, 'Bench_70s', 13.0, 84.0, 2.0, rng))


def P_planner():
    return (0.7, 102.0, lambda s, side, u, rng: planner(s, side, u, rng))


def P_coat():
    return (0.5, 30.0, lambda s, side, u, rng: floor_model(s, side, u, rng.choice(('Coat_Stand_70s',
                                                                                    'Coat_Stand_70s_Coat')),
                                                           18.0, 30.0, 40.0, rng))


def P_bookcase():
    return (1.0, 52.0, lambda s, side, u, rng: floor_model(s, side, u, rng.choice(('Bookcase_70s', 'Bookcase_70s_B')),
                                                           10.0, 52.0, 0.0, rng))


def P_boxes():
    def fn(s, side, u, rng):
        _archive_stack(s, *wall_point(s, side, u + 14.0, 16.0), YAW_IN[side], rng)
    return (0.4, 30.0, fn)


FLOOR_PLANTS = ('Kentia_Palm', 'Rubber_Plant', 'Swiss_Cheese_Plant', 'Umbrella_Tree', 'Yucca_Cane', 'Parlour_Palm',
                'Dracaena_Marginata', 'Weeping_Fig_Small', 'Boston_Fern', 'Rubber_Plant_Tall', 'Kentia_Palm_Tall')
CLOCKS = ('Wall_Clock_70s',)


def _archive_stack(s, x, z, yaw, rng):
    n = int(rng.integers(1, 4))
    for k in range(n):
        M70(s.name + '_Archive_Box', 'Archive_Box_70s', x + float(rng.uniform(-2, 2)), z + float(rng.uniform(-2, 2)),
            yaw + float(rng.uniform(-12, 12)), y=s.y + k * 16.7)
    if rng.random() < 0.4:
        spot(MUG_SPOTS, x + 3.0, s.y + n * 16.7, z, float(rng.uniform(0, 360)), rng.choice(MUGS))


def _desk_top(s, name, x, z, yaw, top, rng, kind='steel', phone=True):
    """The things on a desk whose sitter is on its +Z side (yaw turns it):
    a phone, a tray, papers and the small things; mugs and ashtrays as
    pending spots."""
    c, sn = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))

    def at(dx, dz):
        return x + dx * c + dz * sn, z - dx * sn + dz * c
    y = s.y + top
    if phone:
        px, pz = at(rng.choice((-30.0, 30.0)), -8.0)
        M70(name + '_Phone', rng.choice(('Rotary_Phone_70s', 'Key_Phone_70s')), px, pz, yaw + float(rng.uniform(-25, 25)),
            y=y)
    tray_side = -1.0 if rng.random() < 0.5 else 1.0
    if rng.random() < 0.85:
        tx, tz = at(34.0 * tray_side, 6.0)
        M70(name + '_Tray', 'In_Tray_70s', tx, tz, yaw + float(rng.uniform(-10, 10)), y=y)
    if rng.random() < 0.3:
        lx, lz = at(-36.0 * tray_side, -16.0)
        M70(name + '_Lamp', rng.choice(('Desk_Lamp_70s', 'Desk_Lamp_70s_On')), lx, lz,
            yaw + 180.0 + float(rng.uniform(-40, 40)), y=y)
    if rng.random() < 0.3:
        bx_, bz_ = at(-30.0 * tray_side, 10.0)
        BR(name + '_Books', 'Books_Stack_Flat', bx_, bz_, yaw + float(rng.uniform(-30, 30)), y=y)
    r = rng.random()
    kx, kz = at(float(rng.uniform(-20, 20)), -12.0)
    if r < 0.35:
        M70(name + '_Kit', rng.choice(('Desk_Kit_70s', 'Desk_Kit_70s_B')), kx, kz, yaw + float(rng.uniform(-30, 30)), y=y)
    elif r < 0.5:
        M70(name + '_Rolodex', 'Rolodex_70s', kx, kz, yaw + float(rng.uniform(-30, 30)), y=y)
    elif r < 0.62:
        M70(name + '_Adder', 'Adding_Machine_70s', kx, kz, yaw + float(rng.uniform(-20, 20)), y=y)
    if rng.random() < 0.55:
        fx, fz = at(float(rng.uniform(-26, 26)), -14.0)
        M70(name + '_Photo', rng.choice(('Photo_Frame_70s', 'Photo_Frame_70s_B')), fx, fz,
            yaw + 180.0 + float(rng.uniform(-30, 30)), y=y)
    for k in range(int(rng.integers(1, 4))):
        px, pz = at(float(rng.uniform(-22, 22)), float(rng.uniform(0, 12)))
        _paper_stack(name + '_Papers', px, pz, y + 0.05, rng, n=int(rng.integers(1, 4)))
    if rng.random() < 0.3:
        bx, bz = at(float(rng.uniform(-10, 10)), 4.0)
        face(name + '_Blotter', (bx - 14.0, y, bz - 9.0), (bx + 14.0, y + 0.12, bz + 9.0), 'top', T + 'blotter.png',
             back=T + 'laminate_white.png', angle=float((yaw + 180.0) % 360.0))
    if rng.random() < 0.85:
        mx, mz = at(float(rng.uniform(-30, 30)), float(rng.uniform(-4, 14)))
        spot(MUG_SPOTS, mx, y, mz, float(rng.uniform(0, 360)), rng.choice(MUGS))
        if rng.random() < 0.3:
            spot(MUG_SPOTS, mx + 6.0, y + 0.05, mz + 3.0, 0.0, 'coffee_ring')
    if rng.random() < 0.6:
        ax, az = at(float(rng.uniform(-30, 30)), float(rng.uniform(-10, 10)))
        spot(ASHTRAY_SPOTS, ax, y, az, float(rng.uniform(0, 360)), rng.choice(ASHTRAYS))
        if rng.random() < 0.4:
            spot(ASHTRAY_SPOTS, ax + 7.0, y, az - 2.0, float(rng.uniform(0, 360)), rng.choice(('cigarettes', 'matches')))
    if rng.random() < 0.35:
        cx_, cz_ = at(float(rng.uniform(-24, 24)), 8.0)
        spot(CLIPBOARD_SPOTS, cx_, y, cz_, yaw + float(rng.uniform(-40, 40)), rng.choice(CLIPS))


def desk(s, name, x, z, yaw, rng, model='Steel_Desk_70s', chair='Task_Chair_70s', top=41.2, typewriter=False,
         terminal_on=False, bin_=True):
    """A desk with its sitter's chair pulled out a little, its things, a
    bin by it."""
    c, sn = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
    M70(name, model, x, z, yaw)
    if chair:
        d = 44.0 + float(rng.uniform(0, 10))
        jx = float(rng.uniform(-10, 10))
        M70(name + '_Chair', chair, x + jx * c + d * sn, z - jx * sn + d * c, yaw + 180.0 + float(rng.uniform(-35, 35)))
    if typewriter:
        M70(name + '_Typewriter', 'Typewriter_70s', x, z - 2.0 * c, yaw + float(rng.uniform(-6, 6)), y=s.y + top)
    if terminal_on:
        terminal(name + '_Terminal', x - 2.0 * sn, z - 2.0 * c, yaw + float(rng.uniform(-5, 5)), y=s.y + top)
    _desk_top(s, name, x, z, yaw, top, rng, phone=not terminal_on or rng.random() < 0.4)
    if bin_ and rng.random() < 0.7:
        side = rng.choice((-1.0, 1.0))
        bx, bz = x + side * 52.0 * c + 10.0 * sn, z - side * 52.0 * sn + 10.0 * c
        M70(name + '_Bin', 'Waste_Bin_70s', bx, bz, float(rng.uniform(0, 360)))
        if rng.random() < 0.4:
            _crumpled(s, bx + float(rng.uniform(-14, 14)), bz + float(rng.uniform(-14, 14)), rng)


def _crumpled(s, x, z, rng):
    """A ball of paper that missed the bin."""
    r = float(rng.uniform(1.6, 2.4))
    box(s.name + '_Crumpled', (x - r, s.y, z - r), (x + r, s.y + r * 1.6, z + r), T + 'typed_memo.png', per=8.0)


def scatter_papers(s, x, z, rng, n=12, spread=60.0):
    """Papers spilled across the floor from (x, z)."""
    for k in range(n):
        px, pz = x + float(rng.normal(0, spread * 0.5)), z + float(rng.normal(0, spread * 0.5))
        face(s.name + '_Floor_Paper', (px - 6.0, s.y, pz - 8.0), (px + 6.0, s.y + 0.08 + 0.01 * k, pz + 8.0), 'top',
             T + rng.choice(('typed_memo.png', 'ledger_page.png', 'requisition_form.png', 'rota.png')),
             back=T + 'laminate_white.png', angle=float(rng.uniform(0, 360)))


def cable(s, pts, name='Cable'):
    """A black lead along the floor through the points (x, z)."""
    for (x0, z0), (x1, z1) in zip(pts[:-1], pts[1:]):
        lo = (min(x0, x1) - 0.4, s.y, min(z0, z1) - 0.4)
        hi = (max(x0, x1) + 0.4, s.y + 0.7, max(z0, z1) + 0.4)
        box(s.name + '_' + name, lo, hi, T + 'rubber_black.png', per=4.0)


# Each style's dressing. ------------------------------------------------------------

def dress_corridor(s, rng):
    pal = [P_poster(), P_print(), P_board(), P_extinguisher(), P_alarm(), P_clock(), P_plant(), P_chairs(),
           P_cooler(), P_bench(), P_sheet()]
    wall_dressing(s, rng, pal, step=(50.0, 140.0))
    # Grilles in the ceiling, every so often, and an access hatch.
    along_z = (s.z1 - s.z0) > (s.x1 - s.x0)
    L = max(s.z1 - s.z0, s.x1 - s.x0)
    for k in range(int(L // 260.0)):
        u = (k + 0.7) * 260.0
        x, z = (s.cx, s.z0 + u) if along_z else (s.x0 + u, s.cz)
        tex = T + ('return_grille.png' if k % 3 else 'access_hatch.png')
        face(s.name + '_Grille', (x - 14.0, s.top - 0.6, z - 14.0), (x + 14.0, s.top, z + 14.0), 'down', tex,
             back=T + 'laminate_white.png')


def dress_office(s, rng):
    """A private office: its own furniture, the person's things."""
    front = s.front
    back = {'N': 'S', 'S': 'N'}[front]
    w = s.x1 - s.x0
    # The desk faces the door; the sitter's back to the far wall.
    dz = (s.z0 + 72.0) if back == 'S' else (s.z1 - 72.0)
    yaw = 180.0 if back == 'S' else 0.0
    # Sitter on the far-wall side: the model's sitter is at +Z.
    yaw = 0.0 if back == 'S' else 180.0
    dx = s.cx + float(rng.uniform(-30, 30))
    model = 'Exec_Desk_70s' if rng.random() < 0.25 else 'Steel_Desk_70s'
    chair = 'Exec_Chair_70s' if model == 'Exec_Desk_70s' else 'Task_Chair_70s'
    # Desk with its sitter towards the back wall: place, chair behind it.
    zc = dz
    desk(s, s.name + '_Desk', dx, zc, yaw + 180.0, rng, model=model, chair=chair, top=41.1)
    # Visitors' chairs on the door side.
    vz = zc + (60.0 if back == 'S' else -60.0)
    for k in range(int(rng.integers(1, 3))):
        M70(s.name + '_Visitor', rng.choice(('Side_Chair_70s', 'Side_Chair_70s_Brown')), dx - 30.0 + k * 46.0, vz,
            (180.0 if back == 'S' else 0.0) + float(rng.uniform(-25, 25)))
    if rng.random() < 0.6:
        M70(s.name + '_Radio', 'Radio_70s', dx + 30.0, zc, yaw + float(rng.uniform(-20, 20)), y=s.y + 41.1 + 0.1)
    pal = [P_print(), P_sheet(), P_files(), P_shelf(), P_coat(), P_plant(), P_bookcase(),
           (0.8, 20.0, lambda s_, side, u, r: sheet(s_, side, u, r, tex='calendar_1979.png', y0=80.0)),
           (0.4, 76.0, lambda s_, side, u, r: noticeboard(s_, side, u, r)), P_clock(), P_boxes()]
    wall_dressing(s, rng, pal, step=(20.0, 70.0))
    sockets(s, rng, 140.0)


def dress_terminals(s, rng):
    """Rows of workstations, each with its terminal, partitions between
    the rows; wall charts, planners, rotas, the trunking along the dado."""
    w, d = s.x1 - s.x0, s.z1 - s.z0
    rows = int((w - 160.0) // 160.0)
    per = int((d - 120.0) // 100.0)
    x_start = s.x0 + 110.0
    fabrics = ('', '_Brown', '_Olive', '_Mustard', '_Rust')
    for i in range(rows):
        x = x_start + i * 160.0
        yaw = -90.0 if i % 2 == 0 else 90.0
        for j in range(per):
            z = s.z0 + 80.0 + j * 100.0
            if rng.random() < 0.08:
                continue
            name = '%s_WS_%d_%d' % (s.name, i, j)
            M70(name, 'Workstation_70s', x, z, yaw)
            terminal(name + '_Terminal', x - (8.0 if yaw > 0 else -8.0), z, yaw + float(rng.uniform(-6, 6)),
                     y=FLOOR + 41.2)
            cx = x + (46.0 if yaw > 0 else -46.0) + float(rng.uniform(0, 8)) * (1 if yaw > 0 else -1)
            M70(name + '_Chair', 'Task_Chair_70s', cx, z + float(rng.uniform(-10, 10)),
                yaw + 180.0 + float(rng.uniform(-40, 40)))
            if rng.random() < 0.5:
                spot(MUG_SPOTS, x + (6.0 if yaw > 0 else -6.0), FLOOR + 41.2, z + 30.0, float(rng.uniform(0, 360)),
                     rng.choice(MUGS))
            if rng.random() < 0.35:
                spot(ASHTRAY_SPOTS, x + (10.0 if yaw > 0 else -10.0), FLOOR + 41.2, z - 32.0,
                     float(rng.uniform(0, 360)), rng.choice(ASHTRAYS))
            if rng.random() < 0.5:
                _paper_stack(name + '_Print', x + (4.0 if yaw > 0 else -4.0), z + 22.0, FLOOR + 41.3, rng)
            if rng.random() < 0.25:
                spot(CLIPBOARD_SPOTS, x, FLOOR + 41.3, z - 20.0, yaw + float(rng.uniform(-30, 30)), rng.choice(CLIPS))
        # Partition panels between back-to-back rows.
        if i % 2 == 0 and i + 1 < rows:
            px = x + 80.0
            for j in range(int((per * 100.0) // 67.0)):
                M70('%s_Partition' % s.name, 'Partition_Panel_70s%s' % fabrics[(i + j) % 5], px,
                    s.z0 + 80.0 - 30.0 + j * 67.0 + 33.0, 90.0)
    # Cable trunking along the dado, all round.
    for side in SIDES:
        a, b = s.span(side)
        for kind, u0, u1, o in _cut(a, b, s.openings[side]):
            if kind == 'open':
                continue
            lo, hi = wall_box(s, side, u0, u1, 36.0, 44.0, 0.0, 3.0)
            box(s.name + '_Trunking', lo, hi, T + 'laminate_white.png', per=32.0)
    pal = [P_planner(), P_shelf(), P_sheet(), P_sheet(),
           (2.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex=r.choice(('poster_switch_off.png',
                                                                                    'poster_report_faults.png',
                                                                                    'poster_save_paper.png',
                                                                                    'poster_discretion.png')))),
           P_clock(), P_files(), P_board()]
    wall_dressing(s, rng, pal, step=(20.0, 60.0))


def dress_open(s, rng):
    """An open-plan office: clad columns, desks in pairs and fours among
    screens and plants, files along the walls."""
    w, d = s.x1 - s.x0, s.z1 - s.z0
    cols_x = [s.x0 + w * f for f in (0.25, 0.5, 0.75)]
    cols_z = [s.z0 + d * f for f in (0.33, 0.66)]
    s.avoid = []
    for cx in cols_x:
        for cz in cols_z:
            box(s.name + '_Column', (cx - 14.0, s.y, cz - 14.0), (cx + 14.0, s.top, cz + 14.0),
                {'default': T + 'walnut_panel.png', 'top': T + 'walnut_panel.png'}, per=64.0)
            box(s.name + '_Column_Skirt', (cx - 15.0, s.y, cz - 15.0), (cx + 15.0, s.y + 7.0, cz + 15.0),
                T + 'rubber_black.png', per=16.0)
            s.avoid.append((cx - 40.0, cx + 40.0, cz - 40.0, cz + 40.0))
    fabrics = ('_Brown', '_Olive', '_Mustard', '_Rust', '')
    k = 0
    for i in range(9):
        for j in range(5):
            gx = s.x0 + 150.0 + i * (w - 300.0) / 8.0
            gz = s.z0 + 200.0 + j * (d - 360.0) / 4.0
            if any(abs(gx - cx) < 90.0 and abs(gz - cz) < 110.0 for cx in cols_x for cz in cols_z):
                continue
            r = rng.random()
            name = '%s_Desk_%d' % (s.name, k)
            k += 1
            if r < 0.08:
                plant(name + '_Plant', rng.choice(FLOOR_PLANTS), gx, gz, float(rng.uniform(0, 360)))
                continue
            if r < 0.13:
                # Office landscape: a planted trough and a coat stand mark a bay.
                plant(name + '_Trough', 'Planter_Trough_Long', gx, gz, 90.0 * int(rng.integers(0, 2)))
                M70(name + '_Coats', rng.choice(('Coat_Stand_70s', 'Coat_Stand_70s_Coat')), gx + 60.0, gz + 60.0,
                    float(rng.uniform(0, 360)))
                continue
            if r < 0.18:
                # A bank of files back to back, drawers left out.
                M70(name + '_BankA', rng.choice(('Filing_Bank_70s_Open', 'Filing_Bank_70s_Open_B', 'Filing_Bank_70s')),
                    gx, gz - 22.0, 180.0)
                M70(name + '_BankB', rng.choice(('Filing_Bank_70s_Open', 'Filing_Bank_70s')), gx, gz + 22.0, 0.0)
                if rng.random() < 0.6:
                    _archive_stack(s, gx + 70.0, gz, float(rng.uniform(0, 360)), rng)
                continue
            terminals = s.name == 'Open_Plan_B' and gx > s.x0 + w * 0.55
            # A pair of desks face to face, a screen at one end.
            desk(s, name + 'a', gx, gz - 23.0, 180.0, rng, terminal_on=terminals and rng.random() < 0.8,
                 typewriter=(not terminals) and rng.random() < 0.3)
            desk(s, name + 'b', gx, gz + 23.0, 0.0, rng, terminal_on=terminals and rng.random() < 0.8,
                 typewriter=(not terminals) and rng.random() < 0.3)
            if rng.random() < 0.6:
                M70(name + '_Screen', 'Partition_Panel_70s%s' % fabrics[k % 5], gx + 78.0, gz, 90.0)
            if rng.random() < 0.3:
                M70(name + '_Files', 'Filing_Cabinet_70s', gx - 66.0, gz + 50.0, 0.0)
    pal = [P_poster(), P_board(), P_lateral(), P_files(), P_plant(), P_clock(), P_planner(), P_sheet(), P_cooler(),
           P_extinguisher(), P_boxes()]
    wall_dressing(s, rng, pal, step=(30.0, 100.0))
    sockets(s, rng)


def dress_typing(s, rng):
    """Rows of typists' desks facing the supervisor's desk at the front."""
    w, d = s.x1 - s.x0, s.z1 - s.z0
    for i in range(5):
        for j in range(6):
            x = s.x0 + 150.0 + i * (w - 260.0) / 4.0
            z = s.z0 + 90.0 + j * (d - 260.0) / 5.0
            if rng.random() < 0.06:
                continue
            desk(s, '%s_Typist_%d_%d' % (s.name, i, j), x, z, 180.0, rng, typewriter=True)
    desk(s, s.name + '_Supervisor', s.cx, s.z1 - 70.0, 0.0, rng, model='Exec_Desk_70s', chair='Task_Chair_70s',
         top=41.1)
    pal = [P_poster(), P_sheet(), P_clock(), P_files(), P_shelf(), P_board(), P_plant(),
           (0.8, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex='poster_tidy_desk.png'))]
    wall_dressing(s, rng, pal, step=(30.0, 90.0))
    sockets(s, rng, 120.0)


def dress_accounts(s, rng):
    """The accounts clerks: dark hardwood desks in rows, adding machines,
    ledgers, card files; banks of filing cabinets back to back."""
    w, d = s.x1 - s.x0, s.z1 - s.z0
    for i in range(4):
        for j in range(4):
            x = s.x0 + 140.0 + i * (w - 280.0) / 3.0
            z = s.z0 + 90.0 + j * 110.0
            name = '%s_Clerk_%d_%d' % (s.name, i, j)
            desk(s, name, x, z, 180.0, rng, model='Clerk_Desk_70s', top=41.2)
            if rng.random() < 0.5:
                M70(name + '_Adder2', 'Adding_Machine_70s', x + 22.0, z + 6.0, 180.0 + float(rng.uniform(-15, 15)),
                    y=s.y + 41.3)
            if rng.random() < 0.3:
                M70(name + '_Cards', 'Card_File_70s', x - 24.0, z + 4.0, 90.0 + float(rng.uniform(-10, 10)),
                    y=s.y + 41.3)
    for k in range(3):
        bank = 'Filing_Bank_70s_Open' if have_model('1970s/Filing_Bank_70s_Open.obj') and k == 1 else 'Filing_Bank_70s'
        M70(s.name + '_Bank', bank, s.x0 + 180.0 + k * 280.0, s.z1 - 90.0, 0.0)
    scatter_papers(s, s.x0 + 460.0, s.z1 - 170.0, rng, n=14, spread=50.0)
    M70(s.name + '_Dropped_Box', 'Archive_Box_70s_Tipped', s.x0 + 440.0, s.z1 - 160.0, 33.0)
    pal = [P_sheet(), P_planner(), P_clock(), P_shelf(), P_poster(), P_plant(), P_board()]
    wall_dressing(s, rng, pal, step=(30.0, 90.0))
    sockets(s, rng, 120.0)


def dress_atrium(s, rng):
    """The reception hall: the stair up to the gallery before the halls'
    upper doorway, the lifts, reception, the lounge, the security desk."""
    gx0, gx1, gz0 = -320.0, 420.0, -200.0
    # The gallery: a slab on two clad columns, a walnut-capped balustrade.
    box('Gallery_Slab', (gx0, GALLERY_Y - 16.0, gz0), (gx1, GALLERY_Y, s.z1),
        {'top': T + 'terrazzo.png', 'down': T + 'ceiling_linear.png', 'default': T + 'walnut_panel.png'}, per=160.0)
    box('Gallery_Fascia', (gx0, GALLERY_Y - 22.0, gz0 - 1.0), (gx1, GALLERY_Y + 1.0, gz0), T + 'walnut_panel.png', per=64.0)
    for x in (gx0 + 20.0, 120.0 - 220.0, 160.0):
        box('Gallery_Column', (x - 9.0, s.y, gz0 + 8.0), (x + 9.0, GALLERY_Y - 16.0, gz0 + 26.0), T + 'bronze_anodised.png',
            per=64.0)
    for name, lo, hi in (('S', (gx0, GALLERY_Y, gz0), (340.0, GALLERY_Y + 50.0, gz0 + 4.0)),
                         ('W', (gx0, GALLERY_Y, gz0), (gx0 + 4.0, GALLERY_Y + 50.0, s.z1))):
        box('Gallery_Balustrade_' + name, lo, hi, {'default': T + 'walnut_panel.png'}, per=64.0)
        box('Gallery_Rail_' + name, (lo[0] - 1.0, hi[1], lo[2] - 1.0), (hi[0] + 1.0, hi[1] + 3.0, hi[2] + 1.0),
            T + 'bronze_anodised.png', per=16.0)
    # The stair, up along x 340..420 to the gallery's east end.
    sx0, sx1 = 340.0, 420.0
    for i in range(11):
        z0 = gz0 - (11 - i) * 24.0
        top = s.y + 16.0 * (i + 1)
        box('Stair_Step', (sx0, s.y, z0), (sx1, top, z0 + 24.0),
            {'top': T + 'terrazzo.png', 'default': T + 'walnut_panel.png'}, per=64.0)
        box('Stair_Nosing', (sx0, top - 1.0, z0 - 0.5), (sx1, top + 0.3, z0 + 2.0), T + 'bronze_anodised.png', per=16.0)
        for bx in (sx0 - 4.0, sx1):
            box('Stair_Balustrade', (bx, top, z0), (bx + 4.0, top + 50.0, z0 + 24.0), T + 'walnut_panel.png', per=64.0)
            box('Stair_Rail', (bx - 1.0, top + 50.0, z0), (bx + 5.0, top + 53.0, z0 + 24.0), T + 'bronze_anodised.png',
                per=16.0)
    box('Gallery_Balustrade_E', (gx1 - 4.0, GALLERY_Y, gz0 + 30.0), (gx1, GALLERY_Y + 50.0, s.z1),
        T + 'walnut_panel.png', per=64.0)
    s.take('N', gx0 - 10.0, gx1 + 10.0)
    # Lifts, three a side, between the screens and the cross corridors.
    for side in ('W', 'E'):
        for k, zc in enumerate((-560.0, -420.0, -280.0)):
            x, z = wall_point(s, side, zc, 0.0)
            import office_1970s_lift as lift70     # the working lifts: tools/office_1970s_lift.py
            BRUSHES.extend(lift70.build(THINGS, BRUSHES, x, z, YAW_IN[side], lift70.office_floors(
                BASEMENT, FLOOR, globals().get('ATRIUM_MEZZANINE_Y', FLOOR + 720.0)), 'Lift_%s%d' % (side, k)))
            s.take(side, zc - 62.0, zc + 62.0)
        u = -360.0 + 13.0 if side == 'W' else -500.0
        # The directory between two lifts, the odd notices by the other.
        xx, zz = wall_point(s, side, -490.0, 0.0)
    _flat(s, 'W', 'Directory', -505.0, -475.0, 70.0, 115.0, 'floor_directory.png', depth=0.8)
    s.take('W', -505.0, -475.0)
    noticeboard(s, 'E', -510.0, rng, tex='corkboard_d.png', w=60.0)
    s.take('E', -512.0, -448.0)
    # Reception: the desk on the west side facing across the hall, the
    # filing wall behind it, the sun coming in past it from the terrace.
    rx, rz = -400.0, -640.0
    M70('Reception_Desk', 'Reception_Desk_70s', rx, rz, 90.0)
    M70('Reception_Chair', 'Exec_Chair_70s', rx - 50.0, rz + 20.0, 100.0)
    for k in range(2):
        M70('Filing_Wall', 'Filing_Wall_70s', rx - 150.0, rz - 66.5 + k * 133.0, 90.0)
    M70('Reception_Phone', 'Key_Phone_70s', rx - 8.0, rz - 40.0, 80.0, y=s.y + 42.2)
    M70('Reception_Rolodex', 'Rolodex_70s', rx - 10.0, rz + 30.0, 100.0, y=s.y + 42.2)
    M70('Reception_Book', 'In_Tray_70s', rx + 5.0, rz - 10.0, 90.0, y=s.y + 42.2)
    M70('Reception_Lamp', 'Desk_Lamp_70s_On', rx - 14.0, rz + 52.0, 120.0, y=s.y + 42.2)
    spot(MUG_SPOTS, rx - 12.0, s.y + 42.2, rz + 50.0 - 12.0, 40.0, 'cup_saucer')
    spot(ASHTRAY_SPOTS, rx + 10.0, s.y + 42.2, rz - 60.0, 0.0, 'ash_brass')
    spot(CLIPBOARD_SPOTS, rx + 4.0, s.y + 42.2, rz + 12.0, 80.0, 'clip_hardboard')
    M70('Reception_Bin', 'Waste_Bin_70s', rx - 40.0, rz - 60.0, 0.0)
    M70('Bird', 'Bird_Sculpture_70s', -180.0, -760.0, 30.0, y=s.y + 22.2)
    M70('Bird_Plinth', 'Smoked_Glass_Table_70s', -180.0, -760.0, 0.0)
    # Waiting chairs along the west wall by the reception desk.
    M70('Waiting_Chairs', 'Waiting_Chairs_70s', -540.0, -900.0, 45.0)
    BR('Waiting_Magazines', 'Magazine_Pile', -470.0, -950.0, 20.0)
    # The lounges, by the glass: orange cube chairs round smoked-glass tables.
    for gx, gz in ((-330.0, -870.0), (380.0, -820.0)):
        # A shag rug under each lounge, on the polished floor.
        box('Lounge_Rug', (gx - 120.0, s.y, gz - 95.0), (gx + 120.0, s.y + 0.5, gz + 95.0),
            {'top': T + ('carpet_rust.png' if gx < 0 else 'carpet_avocado.png'), 'default': T + 'rubber_black.png'},
            per=96.0)
        M70('Lounge_Table', 'Smoked_Glass_Table_70s', gx, gz, 0.0)
        for k, (dx, dz, yaw) in enumerate(((0.0, -62.0, 0.0), (-80.0, 0.0, 90.0), (80.0, 0.0, -90.0), (0.0, 62.0, 180.0))):
            if k == 3 and gx > 0:
                continue
            M70('Lounge_Chair', 'Cube_Lounge_Chair_70s_Orange' if k % 2 == 0 else 'Cube_Lounge_Chair_70s',
                gx + dx, gz + dz, yaw + float(rng.uniform(-12, 12)))
        spot(ASHTRAY_SPOTS, gx + 12.0, s.y + 22.3, gz - 4.0, 0.0, 'ash_amber')
        spot(MUG_SPOTS, gx - 20.0, s.y + 22.3, gz + 6.0, 0.0, 'mug_saucer')
        spot(PEDESTAL_ASHTRAY_SPOTS, gx + 110.0, s.y, gz + 30.0, 0.0, 'pedestal_chrome')
    for k, (x, z, kind) in enumerate(((-650.0, -950.0, 'Kentia_Palm_Tall'), (650.0, -950.0, 'Kentia_Palm_Tall'),
                                      (-640.0, -60.0, 'Swiss_Cheese_Plant'), (640.0, -60.0, 'Rubber_Plant_Tall'),
                                      (-150.0, -940.0, 'Umbrella_Tree'), (150.0, -940.0, 'Yucca_Cane'),
                                      (520.0, -960.0, 'Dracaena_Marginata'), (-560.0, -260.0, 'Kentia_Palm'))):
        plant('Atrium_Plant', kind, x, z, float(rng.uniform(0, 360)))
    # Two planted islands either side of the axis to the terrace doors:
    # a tall trough, a slatted bench each side of it, an ashtray.
    for ix in (-200.0, 200.0):
        iz = -600.0
        plant('Atrium_Island', 'Planter_Trough_Tall', ix, iz, 0.0)
        plant('Atrium_Island_Low', 'Planter_Trough_Long', ix + (-1 if ix < 0 else 1) * 110.0, iz, 90.0)
        for dz in (-46.0, 46.0):
            M70('Atrium_Bench', 'Bench_70s', ix, iz + dz, 0.0 if dz < 0 else 180.0)
        spot(PEDESTAL_ASHTRAY_SPOTS, ix - (-1 if ix < 0 else 1) * 80.0, s.y, iz + 50.0, 0.0, 'pedestal_sand')
        BR('Atrium_Island_Paper', 'Magazine_Pile', ix + 20.0, iz - 46.0, float(rng.uniform(0, 360)), y=s.y + 24.4)
    for x, z in ((-120.0, -300.0), (120.0, -300.0), (-600.0, -700.0), (600.0, -700.0)):
        spot(PEDESTAL_ASHTRAY_SPOTS, x, s.y, z, 0.0, rng.choice(('pedestal_chrome', 'pedestal_sand')))
    # Security: a desk near the halls' doors, its bank of monitors.
    M70('Security_Desk', 'Clerk_Desk_70s', 220.0, -320.0, 180.0)
    M70('Security_Monitors', 'Monitor_Bank_70s', 220.0, -306.0, 180.0, y=s.y + 41.2)
    M70('Security_Chair', 'Task_Chair_70s', 220.0, -370.0, 10.0)
    M70('Security_Phone', 'Key_Phone_70s', 186.0, -330.0, 200.0, y=s.y + 41.2)
    spot(CLIPBOARD_SPOTS, 254.0, s.y + 41.2, -334.0, 170.0, 'clip_aluminium')
    spot(MUG_SPOTS, 246.0, s.y + 41.2, -312.0, 0.0, 'mug_enamel')
    # Card readers by the halls' doors.
    for x in (-110.0, 96.0):
        M70('Card_Reader', 'Keycard_Reader_70s', x, s.z1, 180.0, y=s.y + 58.0)
    sign(s, 'N', -150.0, 20, y0=92.0)
    s.take('N', -160.0, -120.0)
    pal = [P_print(), P_poster(), P_clock()]
    wall_dressing(s, rng, pal, step=(160.0, 260.0))
    # The skirting and the halls' signs come from finish().


def dress_meeting(s, rng, board=False):
    """A meeting room as the projector room: a boat table, tub chairs, the
    cupboards, the screen, prints; lights on."""
    along_z = (s.z1 - s.z0) >= (s.x1 - s.x0)
    tx, tz = s.cx, s.cz + 10.0
    yaw = 0.0 if along_z else 90.0
    M70(s.name + '_Table', 'Boat_Table_70s', tx, tz, yaw)
    for k, d in enumerate((-62.0, 0.0, 52.0)):
        for side in (-1.0, 1.0):
            chair = 'Exec_Chair_70s' if board else 'Tub_Swivel_Chair_70s'
            if along_z:
                M70(s.name + '_Chair', chair, tx + side * (52.0 + rng.uniform(0, 8)), tz + d, -90.0 * side +
                    float(rng.uniform(-20, 20)))
            else:
                M70(s.name + '_Chair', chair, tx + d, tz + side * (52.0 + rng.uniform(0, 8)), (180.0 if side > 0 else 0.0)
                    + float(rng.uniform(-20, 20)))
            px, pz = (tx + side * 32.0, tz + d) if along_z else (tx + d, tz + side * 32.0)
            face(s.name + '_Pad', (px - 6.0, s.y + 40.0, pz - 8.0), (px + 6.0, s.y + 40.4, pz + 8.0), 'top',
                 T + 'legal_pad.png', back=T + 'laminate_white.png', angle=(90.0 if side < 0 else 270.0) +
                 (0 if along_z else 90.0) + float(rng.uniform(-10, 10)))
            if rng.random() < 0.5:
                spot(MUG_SPOTS, px + 4.0, s.y + 40.0, pz + 10.0, float(rng.uniform(0, 360)), 'cup_saucer')
            if rng.random() < 0.4:
                spot(ASHTRAY_SPOTS, px - 2.0, s.y + 40.0, pz - 12.0, 0.0, rng.choice(('ash_clear', 'ash_amber')))
    M70(s.name + '_Carafe', 'Carafe_Tray_70s', tx, tz, 0.0, y=s.y + 40.0)
    spot(MUG_SPOTS, tx + 14.0, s.y + 40.0, tz + 30.0, 0.0, 'coffee_tray')
    # The end wall: a projection screen, the projector on the table.
    if along_z:
        M70(s.name + '_Screen', 'Projection_Screen_70s', tx, s.z1 - 40.0, 180.0)
        M70(s.name + '_Projector', 'Overhead_Projector_70s', tx, tz + 90.0, 180.0, y=s.y + 40.0)
        s.take('N', tx - 70.0, tx + 70.0)
    M70(s.name + '_Cupboards', 'Walnut_Cupboard_Wall_70s', s.x0 + 80.0 if s.x1 - s.x0 > 300 else s.cx, s.z0 + 18.0,
        0.0) if False else None
    pal = [P_print(), P_clock(), (1.0, 100.0, lambda s_, side, u, r: wall_model(s_, side, u, 'Blackboard_70s', 40.0,
                                                                                0.0, 100.0)),
           P_plant(), (0.5, 26.0, lambda s_, side, u, r: poster(s_, side, u, r, tex='poster_discretion.png'))]
    wall_dressing(s, rng, pal, step=(40.0, 120.0))
    sockets(s, rng)


def dress_records(s, rng):
    """The records hall: mobile shelving carriages on their rails, filing
    banks, a clerk's desk with the card index, trolley-free aisles."""
    for k in range(9):
        z = s.z0 + 120.0 + k * 62.0
        if k == 5:
            continue                    # the open aisle
        M70(s.name + '_Stacks', 'Rolling_Stacks_70s' if k % 2 else 'Rolling_Stacks_70s_B', s.x0 + 320.0, z, 0.0)
        M70(s.name + '_Stacks', 'Rolling_Stacks_70s_B' if k % 2 else 'Rolling_Stacks_70s', s.x0 + 680.0, z, 180.0)
        for x in (s.x0 + 230.0, s.x0 + 770.0):
            box(s.name + '_Rail', (x - 100.0, s.y, z - 30.0), (x + 100.0, s.y + 0.5, z - 28.0), T + 'aluminium_satin.png',
                per=16.0)
    desk(s, s.name + '_Clerk', s.x0 + 120.0, s.z1 - 90.0, 180.0, rng, model='Clerk_Desk_70s', top=41.2)
    M70(s.name + '_Cards', 'Card_File_70s', s.x0 + 140.0, s.z1 - 80.0, 180.0, y=s.y + 41.3)
    pal = [P_files(4), P_sheet(), P_clock(), P_extinguisher(),
           (1.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex='poster_lock_it_away.png')), P_boxes()]
    wall_dressing(s, rng, pal, step=(20.0, 80.0))


def dress_copier(s, rng):
    """The copier and mail alcove: copiers (pending spots), pigeonholes, a
    bench with the franking machine and guillotine, reams, the pneumatic
    tube station."""
    spot(COPIER_SPOTS, s.x0 + 80.0, s.y, s.z0 + 70.0, 0.0, 'copier')
    spot(COPIER_SPOTS, s.x0 + 210.0, s.y, s.z0 + 70.0, 0.0, 'copier_broken')
    spot(COPIER_SPOTS, s.x1 - 70.0, s.y, s.cz - 60.0, -90.0, 'copier_open')
    spot(COPIER_SPOTS, s.x1 - 60.0, s.y, s.z0 + 180.0, -90.0, 'reams')
    spot(COPIER_SPOTS, s.x0 + 145.0, s.y, s.z0 + 60.0, 10.0, 'spoiled')
    spot(COPIER_SPOTS, s.x0 + 280.0, s.y, s.z0 + 40.0, 0.0, 'ream_wrapper')
    s.take('S', s.x0, s.x0 + 300.0)
    M70(s.name + '_Pigeonholes', 'Pigeonholes_70s', s.x0 + 120.0, s.z1 - 20.0, 180.0, y=s.y + 40.0)
    box(s.name + '_Pigeon_Base', (s.x0 + 80.0, s.y, s.z1 - 40.0), (s.x0 + 160.0, s.y + 40.0, s.z1),
        T + 'laminate_teak.png', per=48.0)
    box(s.name + '_Bench', (s.x0 + 200.0, s.y + 38.0, s.z1 - 40.0), (s.x0 + 380.0, s.y + 41.0, s.z1),
        T + 'laminate_teak.png', per=48.0)
    for x in (s.x0 + 204.0, s.x0 + 372.0):
        box(s.name + '_Bench_Leg', (x, s.y, s.z1 - 38.0), (x + 4.0, s.y + 38.0, s.z1 - 2.0), T + 'aluminium_satin.png',
            per=16.0)
    M70(s.name + '_Franking', 'Franking_Machine_70s', s.x0 + 240.0, s.z1 - 20.0, 180.0, y=s.y + 41.0)
    M70(s.name + '_Guillotine', 'Guillotine_70s', s.x0 + 320.0, s.z1 - 20.0, 170.0, y=s.y + 41.0)
    s.take('N', s.x0 + 60.0, s.x0 + 390.0)
    M70(s.name + '_Tubes', 'Pneumatic_Station_70s', s.x1, s.z1 - 70.0, -90.0)
    s.take('E', s.z1 - 100.0, s.z1 - 40.0)
    for k in range(3):
        spot(COPIER_SPOTS, s.x0 + 150.0 + k * 24.0, s.y, s.cz + 20.0, float(rng.uniform(-20, 20)), 'reams')
    pal = [(2.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex=r.choice(('poster_no_smoking.png',
                                                                                  'poster_save_paper.png')))),
           P_sheet(), P_clock(), P_board()]
    wall_dressing(s, rng, pal, step=(20.0, 60.0))


def speaker(name, x, y, z, sound, radius=360.0, volume=0.6, on=True):
    """A speaker thing playing *sound* (looping)."""
    t = {'type': 'speaker', 'pos': [round(x, 3), round(y, 3), round(z, 3)],
         'properties': {'type': 'speaker', 'io_enabled': True, 'name': rooms.PREFIX + uname(name),
                        'id': rooms._id(uname(name) + '_id'), 'sound_file': sound, 'radius': radius, 'global': False,
                        'show_radius': False, 'volume': volume, 'looping': True, 'play_on_start': bool(on),
                        'state': 'on' if on else 'off', 'hidden': False, 'disabled': False},
         'io_connections': []}
    THINGS.out.append(t)
    return t


def dress_break(s, rng):
    """The break corner: the kitchenette and its fridge, the urn, a
    vending machine, the lime sofa and armchair round a cluttered coffee
    table by the window, a cafe table with the radio on it (it plays; Use
    turns it off and on), the rota, the wall phone."""
    y = s.y
    BR('Break_Kitchenette', 'Kitchenette_70s', s.x0 + 190.0, s.z1, 180.0)
    s.take('N', s.x0 + 120.0, s.x0 + 260.0)
    BR('Break_Fridge', 'Fridge_70s_Notes', s.x0 + 290.0, s.z1 - 22.0, 180.0)
    BR('Break_Urn', 'Water_Boiler_Urn', s.x0 + 340.0, s.z1 - 20.0, 190.0, y=y + 0.0) if False else None
    BR('Break_Bin', 'Bin_Pedal_70s', s.x0 + 330.0, s.z1 - 18.0, 200.0)
    s.take('N', s.x0 + 270.0, s.x0 + 350.0)
    BR('Break_Vending', 'Vending_Machine_70s', s.x0 + 60.0, s.z0 + 24.0, 0.0)
    s.take('S', s.x0 + 30.0, s.x0 + 90.0)
    BR('Break_Rota', 'Notice_Rota_Board', s.x0 + 160.0, s.z0, 0.0, y=y + 52.0)
    s.take('S', s.x0 + 130.0, s.x0 + 190.0)
    BR('Break_Phone', 'Wall_Phone_70s', s.x0, s.z0 + 120.0, 90.0, y=y + 62.0)
    s.take('W', s.z0 + 108.0, s.z0 + 132.0)
    # The lounge by the window.
    lx, lz = s.x1 - 150.0, s.z0 + 120.0
    BR('Break_Sofa', 'Sofa_Lime_70s_Throw', lx, s.z0 + 30.0, 0.0)
    BR('Break_Armchair', 'Armchair_Lime_70s', lx + 110.0, lz + 30.0, -100.0)
    BR('Break_Table', 'Coffee_Table_70s_Clutter', lx, lz, 4.0)
    BR('Break_Beanbag', 'Beanbag_Cord_Orange', lx - 110.0, lz + 40.0, 40.0)
    BR('Break_Beanbag', 'Beanbag_Vinyl_Brown', lx - 30.0, lz + 110.0, 160.0)
    BR('Break_Records', 'Record_Rack_70s', s.x1 - 20.0, s.z0 + 40.0, -90.0)
    spot(MUG_SPOTS, lx + 12.0, y + 28.5, lz + 4.0, 30.0, 'mug_orange')
    spot(ASHTRAY_SPOTS, lx - 14.0, y + 28.5, lz - 2.0, 0.0, 'ash_melamine')
    spot(PEDESTAL_ASHTRAY_SPOTS, lx + 70.0, y, lz - 70.0, 0.0, 'pedestal_chrome')
    # The cafe tables.
    for k, (tx, tz) in enumerate(((s.x0 + 150.0, s.z0 + 300.0), (s.x0 + 330.0, s.z0 + 250.0))):
        BR('Break_Cafe_Table', 'Cafe_Table_70s', tx, tz, float(rng.uniform(0, 90)))
        for j in range(3):
            a_ = j * 2.1 + float(rng.uniform(-0.3, 0.3))
            BR('Break_Chair', ('Stacking_Chair_70s', 'Stacking_Chair_70s_Avocado', 'Stacking_Chair_70s_Brown')[j],
               tx + 44.0 * math.sin(a_), tz + 44.0 * math.cos(a_), math.degrees(a_) + 180.0 + float(rng.uniform(-20, 20)))
        spot(MUG_SPOTS, tx + 8.0, y + 40.2, tz - 6.0, float(rng.uniform(0, 360)), MUGS[(k * 3) % len(MUGS)])
        spot(MUG_SPOTS, tx - 10.0, y + 40.2, tz + 4.0, float(rng.uniform(0, 360)), 'cup_saucer')
        if k == 0:
            BR('Break_Biscuits', 'Biscuit_Tin', tx - 4.0, tz + 12.0, 20.0, y=y + 40.2)
            radio = BR('Break_Radio', 'Radio_70s', tx + 2.0, tz - 14.0, 200.0, y=y + 40.2)
            snd = speaker('Break_Radio_Sound', tx, y + 50.0, tz, 'assets/sounds/Ambient_Loop02.wav', radius=320.0,
                          volume=0.45)
            if radio is not None:
                use_button('Break_Radio_Knob', (tx - 10.0, y + 38.0, tz - 22.0), (tx + 14.0, y + 58.0, tz - 6.0),
                           [_io(snd, 'Toggle')], label='Radio')
    pal = [P_board(), P_sheet(), P_poster(), P_clock(),
           (1.0, 24.0, lambda s_, side, u, r: sheet(s_, side, u, r, tex='wall_calendar.png', y0=78.0))]
    wall_dressing(s, rng, pal, step=(30.0, 90.0))
    sockets(s, rng, 120.0)


def dress_library(s, rng):
    """Bookcases round the walls and in two rows, reading tables, club
    chairs by the window, the card catalogue."""
    for side in ('W',):
        pass
    for row in range(2):
        z = s.z0 + 200.0 + row * 200.0
        for k in range(6):
            x = s.x0 + 130.0 + k * 52.0
            M70(s.name + '_Case', 'Bookcase_70s' if (k + row) % 2 else 'Bookcase_70s_B', x, z - 9.0, 180.0)
            M70(s.name + '_Case', 'Bookcase_70s_B' if (k + row) % 2 else 'Bookcase_70s', x, z + 9.0, 0.0)
    for k in range(2):
        desk(s, s.name + '_Reader', s.x1 - 300.0, s.z0 + 150.0 + k * 220.0, 180.0, rng, model='Clerk_Desk_70s',
             top=41.2)
    for k in range(3):
        M70(s.name + '_Club', 'Club_Chair_70s', s.x1 - 70.0, s.z0 + 120.0 + k * 150.0, -90.0 + float(rng.uniform(-25, 25)))
    M70(s.name + '_Catalogue', 'Card_File_70s', s.x0 + 70.0, s.z1 - 60.0, 0.0, y=s.y + 41.2)
    pal = [P_bookcase(), P_bookcase(), P_print(), P_clock(), P_plant(),
           (0.6, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex='poster_discretion.png'))]
    wall_dressing(s, rng, pal, step=(4.0, 30.0))


def dress_ante(s, rng):
    """The secretary's anteroom: her desk and typewriter before the
    director's door, a filing wall, two lounge chairs for those waiting."""
    desk(s, s.name + '_Secretary', s.cx + 40.0, s.cz + 40.0, -90.0, rng, model='Exec_Desk_70s', typewriter=True,
         top=41.1)
    M70(s.name + '_Filing', 'Filing_Wall_70s', s.cx, s.z0 + 18.0, 0.0)
    s.take('S', s.cx - 125.0, s.cx + 125.0)
    for k in range(2):
        M70(s.name + '_Wait', 'Cube_Lounge_Chair_70s', s.x0 + 60.0, s.z1 - 110.0 - k * 80.0, 90.0)
    M70(s.name + '_Table', 'Smoked_Glass_Table_70s', s.x0 + 130.0, s.z1 - 150.0, 90.0)
    plant(s.name + '_Plant', 'Kentia_Palm', s.x1 - 40.0, s.z1 - 40.0, 0.0)
    pal = [P_print(), P_clock(), P_sheet()]
    wall_dressing(s, rng, pal, step=(40.0, 90.0))


def dress_director(s, rng):
    """The director's office: the walnut desk at the window, the leather
    chair, club chairs, the bookcases -- one standing a little out of
    line, as a door would -- the drinks, the radio."""
    desk(s, s.name + '_Desk', s.x1 - 130.0, s.cz, 90.0, rng, model='Exec_Desk_70s', chair='Exec_Chair_70s', top=41.1)
    for k in range(2):
        M70(s.name + '_Club', 'Club_Chair_70s', s.x1 - 240.0, s.cz - 50.0 + k * 100.0, -90.0 + (k - 0.5) * 30.0)
    M70(s.name + '_Coffee', 'Smoked_Glass_Table_70s', s.x0 + 150.0, s.z0 + 110.0, 0.0)
    for k, (dx, dz, yaw) in enumerate(((-70.0, 0.0, 90.0), (70.0, 0.0, -90.0))):
        M70(s.name + '_Lounge', 'Club_Chair_70s', s.x0 + 150.0 + dx, s.z0 + 110.0 + dz, yaw)
    # The bookcases on the north wall; the third stands proud and turned.
    for k in range(5):
        x = s.x0 + 80.0 + k * 52.0
        if k == 2:
            M70(s.name + '_Bookcase_Hidden', 'Bookcase_70s', x + 1.5, s.z1 - 14.0, 182.5)
            box(s.name + '_Bookcase_Gap', (x - 25.0, s.y, s.z1 - 1.0), (x + 25.0, s.y + 100.0, s.z1), T + 'soffit_dark.png',
                per=32.0)
        else:
            M70(s.name + '_Bookcase', 'Bookcase_70s_B' if k % 2 else 'Bookcase_70s', x, s.z1 - 10.0, 180.0)
    s.take('N', s.x0 + 50.0, s.x0 + 340.0)
    M70(s.name + '_Carafe', 'Carafe_Tray_70s', s.x0 + 150.0, s.z0 + 110.0, 15.0, y=s.y + 22.2)
    spot(ASHTRAY_SPOTS, s.x0 + 170.0, s.y + 22.2, s.z0 + 100.0, 0.0, 'ash_brass')
    spot(PEDESTAL_ASHTRAY_SPOTS, s.x1 - 280.0, s.y, s.cz + 110.0, 0.0, 'pedestal_chrome')
    plant(s.name + '_Plant', 'Swiss_Cheese_Plant', s.x1 - 40.0, s.z1 - 40.0, 40.0)
    plant(s.name + '_Plant2', 'Rubber_Plant_Tall', s.x1 - 40.0, s.z0 + 40.0, 10.0)
    pal = [P_print(), P_clock()]
    wall_dressing(s, rng, pal, step=(60.0, 120.0))


def dress_service(s, rng):
    """The service stub: louvred vents in the dado, the toilets' doors
    (shut), signs."""
    for k, (u, idx) in enumerate(((-1600.0, 1), (-1300.0, 2))):
        x = u if s.x0 < 0 else -u - 50.0
        if s.free('N', x - 6.0, x + 56.0):
            lo, hi = wall_box(s, 'N', x, x + 50.0, 0.5, DOOR_H, 0.0, 1.6)
            face(s.name + '_WC_Door', lo, hi, 'south', T + 'door_walnut_kick.png', back=T + 'walnut_panel.png')
            sign(s, 'N', x + 12.0, idx, y0=DOOR_H + 6.0, off=0.0)
            s.take('N', x - 6.0, x + 56.0)
    for side in ('S', 'N'):
        a, b = s.span(side)
        u = a + 60.0
        while u < b - 60.0:
            if s.free(side, u, u + 34.0):
                wall_model(s, side, u, 'Louvre_Vent_70s', 16.0, 0.0, 34.0)
                s.take(side, u, u + 34.0)
            u += 240.0
    pal = [P_poster(), P_extinguisher(), P_sheet()]
    wall_dressing(s, rng, pal, step=(80.0, 160.0))


def dress_stairs(s, rng):
    """Twelve steps down and a landing: quarry-tiled, steel nosings, a
    handrail along the wall; the sign."""
    x0, x1 = s.x0, s.x1
    land = s.z0 + 96.0
    box(s.name + '_Landing', (x0, FLOOR - 16.0, s.z0), (x1, FLOOR, land), {'top': T + 'quarry_tiles.png',
                                                                            'default': T + 'concrete_board.png'},
        per=68.0)
    for i in range(12):
        z0 = land + i * 20.0
        top = FLOOR - 16.0 * (i + 1)
        box(s.name + '_Step', (x0, s.y, z0), (x1, top, z0 + 20.0), {'top': T + 'quarry_tiles.png',
                                                                    'default': T + 'concrete_board.png'}, per=68.0)
        box(s.name + '_Nosing', (x0, top - 1.0, z0), (x1, top + 0.2, z0 + 1.5), T + 'galvanised.png', per=16.0)
        # The handrail on the wall: brackets and a rail stepping down.
        for xr, sgn in ((x0, 1.0), (x1, -1.0)):
            xa, xb = sorted((xr + sgn * 2.0, xr + sgn * 5.0))
            box(s.name + '_Rail', (xa, top + 50.0, z0), (xb, top + 52.5, z0 + 20.0), T + 'paint_orange.png', per=16.0)
    sign(s, 'S', s.cx - 13.0, 0, y0=FLOOR - s.y + 128.0)
    wall_model(s, 'W' if s.x0 < 0 else 'E', s.z0 + 40.0, 'Exit_Sign_70s', FLOOR - s.y + 130.0, 0.0, 0.0)


def dress_cleaner(s, rng):
    """The cleaner's cupboard: a galvanised mop bucket with its mop, a
    slop sink, shelves of tins and bottles, the cleaner's coat."""
    M70(s.name + '_Bucket', 'Mop_Bucket_70s', s.x0 + 40.0, s.z1 - 50.0, float(rng.uniform(0, 360)))
    bx, bz = s.x1 - 40.0, s.z1 - 40.0
    if not have_model('1970s/Mop_Bucket_70s.obj'):
        box(s.name + '_Bucket', (bx - 12.0, s.y, bz - 10.0), (bx + 12.0, s.y + 16.0, bz + 10.0), T + 'galvanised.png',
            per=16.0)
        box(s.name + '_Mop', (bx - 1.0, s.y + 10.0, bz - 1.0), (bx + 1.0, s.y + 80.0, bz + 1.0), T + 'laminate_teak.png',
            per=16.0)
    box(s.name + '_Sink', (s.x0 + 100.0, s.y + 40.0, s.z1 - 28.0), (s.x0 + 150.0, s.y + 52.0, s.z1),
        T + 'laminate_white.png', per=32.0)
    for k in range(3):
        y = 60.0 + k * 26.0
        lo, hi = wall_box(s, 'W', s.z0 + 30.0, s.z1 - 30.0, y, y + 1.5, 0.0, 16.0)
        box(s.name + '_Shelf', lo, hi, T + 'laminate_teak.png', per=32.0)
        for j in range(int(rng.integers(3, 7))):
            z = s.z0 + 40.0 + j * 18.0
            h = float(rng.uniform(6.0, 12.0))
            x = s.x0 + 6.0 if True else 0.0
            box(s.name + '_Tin', (x, s.y + y + 1.5, z), (x + 6.0, s.y + y + 1.5 + h, z + 6.0),
                T + rng.choice(('paint_orange.png', 'paint_teal.png', 'enamel_putty.png', 'laminate_white.png')),
                per=8.0)
    M70(s.name + '_Coat', 'Coat_Stand_70s_Coat', s.x1 - 30.0, s.z0 + 40.0, 200.0)
    poster(s, 'E', s.z0 + 60.0, rng, tex='poster_safety.png', taped=True)


def dress_basement(s, rng):
    """The service corridor: steel beams across, orange pipes along one
    wall and the galvanised duct along the other, a ventilation unit,
    louvres in the dado, the white domes; the tube station; signs."""
    L = s.x1 - s.x0
    top = s.top
    x = s.x0 + 90.0
    while x < s.x1 - 60.0:
        M70(s.name + '_Beam', 'I_Beam_70s', x, s.cz, 90.0, y=top)
        x += 170.0
    x = s.x0 + 84.0
    k = 0
    while x < s.x1 - 84.0:
        M70(s.name + '_Pipes', 'Pipe_Run_70s', x, s.z0, 0.0, y=top - 21.0)
        if k % 2 == 0:
            M70(s.name + '_Duct', 'Duct_Run_70s', x, s.z1 - 22.0, 0.0, y=top - 21.0)
        x += 166.7
        k += 1
    M70(s.name + '_Vent_Unit', 'Vent_Unit_70s', -300.0, s.z1 - 40.0, 180.0, y=top - 21.0)
    for side in ('S', 'N'):
        a, b = s.span(side)
        u = a + 120.0
        while u < b - 60.0:
            if s.free(side, u, u + 34.0):
                wall_model(s, side, u, 'Louvre_Vent_70s', 16.0, 0.0, 34.0)
                s.take(side, u, u + 34.0)
            u += 300.0
    # The tube station by the plant room's doors, signs.
    wall_model(s, 'S', 150.0, 'Pneumatic_Station_70s', 0.0, 0.0, 26.0)
    s.take('S', 140.0, 186.0)
    sign(s, 'N', -150.0, 20, y0=90.0)
    sign(s, 'N', 110.0, 19, y0=90.0)
    s.take('N', -160.0, 140.0)
    # The machine at the far end of each run.
    M70(s.name + '_End_Machine', 'Computer_Cabinet_70s_Scope', s.x0 + 30.0, s.z1 - 40.0, 90.0)
    pal = [P_extinguisher(), P_alarm(), (1.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, taped=True,
                                                                                  tex=r.choice((
                                                                                      'poster_level_4.png',
                                                                                      'poster_report_faults.png',
                                                                                      'poster_shut_doors.png')))),
           P_sheet()]
    wall_dressing(s, rng, pal, step=(120.0, 260.0))
    cable(s, [(s.x0 + 200.0, s.z0 + 4.0), (s.x0 + 200.0, s.z0 + 30.0), (s.x0 + 420.0, s.z0 + 40.0)])


def dress_plant(s, rng):
    """The plant room: rows of the computer's cabinets and tape drives,
    vent units overhead, the console desk."""
    models = ('Computer_Cabinet_70s', 'Computer_Cabinet_70s_Scope', 'Tape_Drive_70s', 'Computer_Cabinet_70s',
              'Tape_Drive_70s')
    for row in range(3):
        z = s.z0 + 150.0 + row * 170.0
        for k in range(10):
            x = s.x0 + 180.0 + k * 44.0
            if row == 1 and k in (4, 5):
                continue
            M70(s.name + '_Cabinet', models[(k + row) % len(models)], x, z, 180.0 if row % 2 else 0.0)
            M70(s.name + '_Cabinet', models[(k + row + 2) % len(models)], -x, z, 180.0 if row % 2 else 0.0)
    for k in range(4):
        M70(s.name + '_Vent', 'Vent_Unit_70s', s.x0 + 180.0 + k * 280.0, s.z1 - 60.0, 180.0, y=s.top)
    for k in range(3):
        M70(s.name + '_Beam', 'I_Beam_70s', s.cx + (k - 1) * 330.0, s.cz, 0.0, y=s.top)
        M70(s.name + '_Beam', 'I_Beam_70s', s.cx + (k - 1) * 330.0 + 165.0, s.cz, 0.0, y=s.top)
    desk(s, s.name + '_Console', s.cx, s.z1 - 90.0, 180.0, rng, model='Steel_Desk_70s', terminal_on=True, top=41.2)
    pal = [P_extinguisher(), (1.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex='poster_level_4.png')),
           P_sheet(), P_clock()]
    wall_dressing(s, rng, pal, step=(120.0, 220.0))


def dress_workings(s, rng):
    """Where the building stops: the plaster gives out and the walls and
    the far end are bare rock, rough-hewn; a work lamp; a pallet of
    blocks; the floor broken to rubble."""
    z_rock = s.z0 + 300.0
    for side in ('W', 'E'):
        z = z_rock
        while z < s.z1:
            dz = float(rng.uniform(30.0, 70.0))
            depth = float(rng.uniform(4.0, 22.0))
            for band in range(3):
                y0, y1 = band * 50.0, (band + 1) * 50.0 + 2.0
                d = depth + float(rng.uniform(-6.0, 10.0))
                lo, hi = wall_box(s, side, z, z + dz, y0, y1, -WT, max(2.0, d))
                box(s.name + '_Rock', lo, hi, T + 'rock_bare.png', per=96.0)
            z += dz
    for band in range(3):
        for k in range(4):
            x0 = s.x0 + k * (s.x1 - s.x0) / 4.0
            d = float(rng.uniform(4.0, 30.0))
            box(s.name + '_Rock_End', (x0, s.y + band * 50.0, s.z1 - d), (x0 + (s.x1 - s.x0) / 4.0 + 1.0,
                                                                          s.y + band * 50.0 + 52.0, s.z1 + WT),
                T + 'rock_bare.png', per=96.0)
    for k in range(10):
        x, z = float(rng.uniform(s.x0 + 10, s.x1 - 10)), float(rng.uniform(z_rock, s.z1 - 30))
        r = float(rng.uniform(2.0, 7.0))
        box(s.name + '_Rubble', (x - r, s.y, z - r), (x + r, s.y + r, z + r), T + 'rock_bare.png', per=32.0)
    sign(s, 'W', s.z0 + 60.0, 19, y0=88.0)
    sign(s, 'E', s.z0 + 110.0, 20, y0=88.0)


def dress_security(s, rng):
    """The security corridor: teal below, beige above, the wired window
    into the security office; a card reader by its door."""
    pal = [(1.0, 24.0, lambda s_, side, u, r: poster(s_, side, u, r, tex=r.choice(('poster_discretion.png',
                                                                                  'poster_lock_it_away.png')))),
           P_extinguisher(), P_sheet()]
    wall_dressing(s, rng, pal, step=(100.0, 200.0))
    for o in s.openings['E']:
        if o['kind'] == 'pair' and o['y0'] == 0.0:
            wall_model(s, 'E', o['b'] + 6.0, 'Keycard_Reader_70s', 58.0, 0.0, 0.0)
    sign(s, 'W', s.z1 - 200.0, 20, y0=90.0)


def dress_secoffice(s, rng):
    desk(s, s.name + '_Desk', s.x0 + 90.0, s.z0 + 180.0, -90.0, rng, model='Steel_Desk_70s', top=41.2)
    M70(s.name + '_Monitors', 'Monitor_Bank_70s', s.x0 + 112.0 + 40.0, s.z0 + 180.0, -90.0, y=s.y + 41.2)
    for k in range(3):
        M70(s.name + '_Files', 'Filing_Cabinet_70s', s.x1 - 20.0, s.z0 + 40.0 + k * 27.0, -90.0)
    M70(s.name + '_Board', 'Blackboard_70s', s.cx, s.z1, 180.0, y=s.y + 40.0)
    s.take('N', s.cx - 55.0, s.cx + 55.0)
    pal = [P_sheet(), P_clock(), P_board()]
    wall_dressing(s, rng, pal, step=(40.0, 100.0))


def dress_forgotten(s, rng):
    """The office nobody comes to: a man counting days on the blackboard,
    six clocks telling six times, plans on a flip chart, boxes, a lead
    across the floor, papers, the chair alone."""
    back = 'S' if s.front == 'N' else 'N'
    # The tally board along the side wall, edge to edge.
    side = 'W' if s.x0 < -1500 or s.x0 > 0 else 'E'
    side = 'E' if s.x0 < 0 else 'W'
    a, b = s.span(side)
    wall_model(s, side, (a + b) / 2.0, 'Blackboard_70s_Tally', 36.0, 0.0, 0.0)
    s.take(side, a, b)
    # More counting, in chalk on the wall itself above the board.
    lo, hi = wall_box(s, side, a + 30.0, b - 30.0, 110.0, 150.0, 0.0, 0.2)
    # The clocks on the back wall, each its own time; one on the floor.
    a, b = s.span(back)
    for k in range(9):
        u = (a + b) / 2.0 - 66.0 + (k % 3) * 44.0
        y = 70.0 + (k // 3) * 26.0
        if k == 7:
            continue
        model = 'Wall_Clock_70s_T%d' % (k % 6) if have_model('1970s/Wall_Clock_70s_T0.obj') else 'Wall_Clock_70s'
        wall_model(s, back, u, model, y, 0.0, 0.0)
    s.take(back, (a + b) / 2.0 - 90.0, (a + b) / 2.0 + 90.0)
    fx, fz = wall_point(s, back, (a + b) / 2.0 + 30.0, 14.0)
    M70(s.name + '_Fallen_Clock', 'Wall_Clock_70s_Fallen', fx, fz, 160.0)
    # The flip chart, the archive boxes, the leaning frame, the chair.
    M70(s.name + '_Flip_Chart', 'Flip_Chart_70s', s.cx - 40.0, s.cz, 200.0)
    _archive_stack(s, s.x0 + 30.0 if s.x0 < 0 else s.x1 - 30.0, s.z0 + 40.0, 10.0, rng)
    _archive_stack(s, s.x0 + 30.0 if s.x0 < 0 else s.x1 - 30.0, s.z0 + 62.0, -5.0, rng)
    M70(s.name + '_Box_Broken', 'Archive_Box_70s_Tipped', s.cx + 40.0, s.cz + 30.0, 70.0)
    scatter_papers(s, s.cx + 20.0, s.cz + 20.0, rng, n=18, spread=90.0)
    desk(s, s.name + '_Desk', s.cx + 50.0, s.z0 + 60.0 if back == 'S' else s.z1 - 60.0,
         180.0 if back == 'S' else 0.0, rng, terminal_on=True)
    cx_ = s.x1 - 30.0 if s.x0 < 0 else s.x0 + 30.0
    cz_ = s.z1 - 34.0 if back == 'N' else s.z0 + 34.0
    M70(s.name + '_Lamp_Cabinet', 'Filing_Cabinet_70s_Open', cx_, cz_, 180.0 if back == 'N' else 0.0)
    M70(s.name + '_Lamp', 'Desk_Lamp_70s_On', cx_, cz_ + (8.0 if back == 'S' else -8.0), 200.0, y=s.y + 73.4)
    THINGS.lamp(s.name + '_Lamp_Glow', cx_, s.y + 95.0, cz_ + (14.0 if back == 'S' else -14.0), radius=120.0,
                intensity=0.7, colour=[255, 214, 160])
    M70(s.name + '_Phone', 'Rotary_Phone_70s', s.cx + 70.0, (s.z1 - 50.0) if back == 'N' else (s.z0 + 50.0), 170.0,
        y=s.y + 41.2)
    M70(s.name + '_Mirror', 'Leaning_Mirror_70s', s.cx + 20.0, s.z0 + 3.0 if back == 'N' else s.z1 - 3.0,
        0.0 if back == 'N' else 180.0)
    M70(s.name + '_Stack_Mug', 'Archive_Box_70s_Stack_Mug', s.x0 + 40.0, s.cz - 40.0, 80.0)
    M70(s.name + '_Box_Files', 'Box_Files_70s_Row', s.x1 - 60.0, s.cz - 60.0, 90.0)
    M70(s.name + '_Armchair', 'Club_Chair_70s', s.cx - 50.0, s.cz + 50.0, 130.0)
    M70(s.name + '_Bucket', 'Mop_Bucket_70s', s.x0 + 26.0, s.z1 - 26.0 if back == 'N' else s.z0 + 26.0, 30.0)
    cable(s, [(s.cx + 50.0, s.z0 + 60.0 if back == 'S' else s.z1 - 60.0), (s.cx + 10.0, s.cz),
              (s.cx - 30.0, s.cz + 20.0), (s.x0 + 2.0 if s.x0 < 0 else s.x1 - 2.0, s.cz + 40.0)])
    lx, lz = wall_point(s, back, a + 30.0, 4.0)
    M70(s.name + '_Leaning_Frame', 'Leaning_Frame_70s', lx, lz, YAW_IN[back] + 4.0)
    s.lights = 'panel_off'


def BR(name, model, x, z, yaw=0.0, y=FLOOR, **props):
    """A break-room / lounge model (1970s/breakroom/)."""
    return M(name, '1970s/breakroom/%s.obj' % model, x, z, yaw, y, **props)


def PR(name, model, x, z, yaw=0.0, y=FLOOR, **props):
    """A desk prop (1970s/props/)."""
    return M(name, '1970s/props/%s.obj' % model, x, z, yaw, y, **props)


def dress_terrace(s, rng):
    """The roof terrace outside the reception hall's glass: paving, a
    parapet with a steel rail and the city over it, troughs of planting,
    benches and a couple of cafe tables where the smokers go."""
    y = s.y
    z0 = s.z0
    box('Terrace_Parapet', (s.x0, y - 16.0, z0 - 20.0), (s.x1, y + 64.0, z0), T + 'concrete_board.png', per=128.0)
    box('Terrace_Coping', (s.x0, y + 64.0, z0 - 22.0), (s.x1, y + 67.0, z0 + 2.0), T + 'aluminium_satin.png', per=32.0)
    x = s.x0 + 20.0
    while x < s.x1 - 10.0:
        box('Terrace_Post', (x - 1.5, y + 67.0, z0 - 12.0), (x + 1.5, y + 104.0, z0 - 9.0), T + 'steel_plate.png', per=16.0)
        x += 120.0
    box('Terrace_Rail', (s.x0, y + 104.0, z0 - 13.0), (s.x1, y + 108.0, z0 - 8.0), T + 'steel_plate.png', per=16.0)
    box('Terrace_Rail_Mid', (s.x0, y + 85.0, z0 - 11.5), (s.x1, y + 86.5, z0 - 9.5), T + 'steel_plate.png', per=16.0)
    # Planters: concrete troughs, along the parapet and the side walls.
    for k, x in enumerate(np.linspace(s.x0 + 140.0, s.x1 - 140.0, 4)):
        box('Terrace_Trough', (x - 100.0, y, z0 + 4.0), (x + 100.0, y + 40.0, z0 + 52.0), T + 'concrete_board.png',
            per=96.0)
        box('Terrace_Soil', (x - 96.0, y + 36.0, z0 + 8.0), (x + 96.0, y + 38.0, z0 + 48.0), T + 'rock_bare.png',
            per=64.0)
        for j, dx in enumerate((-60.0, 0.0, 60.0)):
            plant('Terrace_Shrub', ('Yucca_Cane', 'Aspidistra', 'Boston_Fern', 'Snake_Plant')[(k + j) % 4],
                  x + dx, z0 + 28.0, float(rng.uniform(0, 360)), y=y + 37.0)
    for side, xx in (('W', s.x0 + 36.0), ('E', s.x1 - 36.0)):
        for zz in (z0 + 200.0, z0 + 420.0):
            plant('Terrace_Palm', 'Kentia_Palm_Tall' if zz < z0 + 300.0 else 'Umbrella_Tree', xx, zz,
                  float(rng.uniform(0, 360)))
    # Benches facing the view, a cafe table or two, the smokers' ashtrays.
    for k, x in enumerate((-300.0, 0.0, 300.0)):
        M70('Terrace_Bench', 'Bench_70s', x + rng.uniform(-20, 20), z0 + 120.0, 180.0 + float(rng.uniform(-6, 6)))
        spot(PEDESTAL_ASHTRAY_SPOTS, x + 70.0, y, z0 + 130.0, 0.0, 'pedestal_sand')
    for k, (x, z) in enumerate(((-420.0, z0 + 330.0), (420.0, z0 + 300.0), (180.0, z0 + 420.0))):
        BR('Terrace_Table', 'Cafe_Table_70s', x, z, float(rng.uniform(0, 90)))
        for j in range(3 if k != 2 else 2):
            a = j * 2.1 + rng.uniform(-0.3, 0.3)
            BR('Terrace_Chair', ('Stacking_Chair_70s', 'Stacking_Chair_70s_Avocado', 'Stacking_Chair_70s_Brown')[j % 3],
               x + 46.0 * math.sin(a), z + 46.0 * math.cos(a), math.degrees(a) + 180.0 + float(rng.uniform(-15, 15)))
        spot(ASHTRAY_SPOTS, x + 6.0, y + 40.0, z - 4.0, 0.0, ASHTRAYS[k % len(ASHTRAYS)])
        spot(MUG_SPOTS, x - 10.0, y + 40.0, z + 8.0, float(rng.uniform(0, 360)), MUGS[k % len(MUGS)])
        PR('Terrace_Cigarettes', 'Cigarette_Pack', x + 12.0, z + 10.0, float(rng.uniform(0, 360)), y=y + 40.0)
    PR('Terrace_Matches', 'Matchbox', -410.0, z0 + 318.0, 30.0, y=y + 40.0)
    # A drift of leaves and a dropped paper by the doors.
    for k in range(8):
        x, z = rng.uniform(-200, 200), rng.uniform(s.z1 - 120.0, s.z1 - 10.0)
        face('Terrace_Leaf', (x - 3.0, y + 0.05, z - 2.0), (x + 3.0, y + 0.1, z + 2.0), 'top', T + 'carpet_rust.png',
             angle=float(rng.uniform(0, 360)))


DRESS = {'terrace': dress_terrace, 'corridor': dress_corridor, 'office': dress_office, 'terminals': dress_terminals, 'open': dress_open,
         'typing': dress_typing, 'accounts': dress_accounts, 'atrium': dress_atrium, 'meeting': dress_meeting,
         'boardroom': lambda s, r: dress_meeting(s, r, board=True), 'records': dress_records, 'copier': dress_copier,
         'break': dress_break, 'library': dress_library, 'ante': dress_ante, 'director': dress_director,
         'service': dress_service, 'stairs': dress_stairs, 'cleaner': dress_cleaner, 'basement': dress_basement,
         'plant': dress_plant, 'workings': dress_workings, 'security': dress_security, 'secoffice': dress_secoffice,
         'forgotten': dress_forgotten}


def signage(S, rng):
    """Plates by the office doors, signs by the rooms', exit signs over the
    ways out, the corridor's direction signs."""
    for key in ('officesW1', 'officesW2', 'officesE1'):
        for sp in S[key]:
            o = sp.door
            stub = o['other']
            side = {'N': 'S', 'S': 'N'}[o['side']]
            u = o['b'] + 8.0 if stub.x0 < 0 else o['a'] - 20.0
            if stub.free(side, u - 2.0, u + 14.0):
                room_plate(stub, side, u, sp.number)
                stub.take(side, u - 2.0, u + 14.0)
                if rng.random() < 0.5:
                    wall_model(stub, side, u + 2.0, 'Keycard_Reader_70s', 58.0, 0.0, 0.0) if sp.number in (
                        '404', '412', '444') else None
    named = {'Data_Prep': 11, 'Typing_Pool': 10, 'Records': 9, 'Copier_Mail': 8, 'Library': 14, 'Accounts': 17,
             'Systems_Office': 30, 'Anteroom': 23, 'Conf_A': 12, 'Conf_B': 13}
    for s in SPACES:
        if s.name not in named:
            continue
        for side in SIDES:
            for o in s.openings[side]:
                if o.get('other') is None or o['kind'] not in ('door', 'door2', 'arch'):
                    continue
                c = o['other']
                cs = {'S': 'N', 'N': 'S', 'W': 'E', 'E': 'W'}[side]
                u = o['b'] + 8.0
                if c.free(cs, u - 2.0, u + 30.0):
                    sign(c, cs, u, named[s.name], y0=88.0)
                    c.take(cs, u - 2.0, u + 30.0)
                break
    # Exit signs over the corridors' ends and the stair doors.
    for key in ('cW', 'cE'):
        c = S[key]
        for z in (200.0, 1800.0, 3400.0, 4800.0):
            M70('Exit_Hanging', 'Exit_Sign_70s_Hanging', c.cx, z, 0.0 if z < 4000 else 180.0, y=c.top)
    for key in ('serviceW', 'serviceE'):
        st = S[key]
        o = st.well_door
        u = (o['a'] + o['b']) / 2.0
        wall_model(st, 'N', u, 'Exit_Sign_70s', DOOR_H + 8.0, 0.0, 0.0)
        sign(st, 'N', u - 13.0, 0, y0=DOOR_H + 26.0)
    # The unmarked steel door at the dead end of the security corridor,
    # the red lamp over it.
    c = S['security']
    M70('Steel_Door', 'Blast_Door_70s', c.cx, c.z0, 0.0)
    M70('Red_Lamp', 'Red_Lamp_70s', c.cx, c.z0, 0.0, y=c.y + 128.0)
    THINGS.lamp('Red_Lamp_Glow', c.cx, c.y + 133.0, c.z0 + 12.0, radius=160.0, intensity=1.0, colour=[255, 60, 40])
    M70('Steel_Door_Reader', 'Keycard_Reader_70s', c.x1 - 6.0, c.z0, 0.0, y=c.y + 58.0)
    c.take('S', c.x0, c.x1)
    # The direction signs where the corridors begin.
    for key, idx in (('cW', 26), ('cE', 24)):
        c = S[key]
        sign(c, 'W' if key == 'cW' else 'E', 30.0, idx, y0=108.0, w=40.0, h=20.0)
        c.take('W' if key == 'cW' else 'E', 30.0, 72.0)


# --- the layers: every space, after its own dressing ---------------------------------------
#
# Overhead: smoke detectors, sprinklers, grilles. On the walls: whatever
# still has room -- thermostats, calendars, coat hooks, emergency lights,
# small notices. On the floor against the walls: boxes, bins, cabinets with
# their drawers out, a partition leant up, a stand of umbrellas, cables.

INDOOR = ('corridor', 'office', 'terminals', 'open', 'typing', 'accounts', 'meeting', 'records', 'copier', 'break',
          'library', 'ante', 'director', 'boardroom', 'service', 'cleaner', 'forgotten', 'atrium', 'secoffice')


def _floor_free(s, side, u0, u1):
    """Nothing standing on the floor along *side* from u0 to u1: no door,
    no window (radiators), nothing put there already."""
    for o in s.openings[side]:
        if not (u1 <= o['a'] - 18.0 or u0 >= o['b'] + 18.0):
            if o['kind'] == 'window' or o['y0'] <= 30.0:
                return False
    for t0, t1 in getattr(s, 'floor_taken', {}).get(side, []):
        if not (u1 <= t0 or u0 >= t1):
            return False
    return True


def _floor_take(s, side, u0, u1):
    if not hasattr(s, 'floor_taken'):
        s.floor_taken = {k: [] for k in SIDES}
    s.floor_taken[side].append((u0, u1))


def _along(s, side, u, off, model, yaw_extra=0.0, path=None, rng=None, y=None):
    x, z = wall_point(s, side, u, off)
    yaw = YAW_IN[side] + yaw_extra + (float(rng.uniform(-8, 8)) if rng is not None else 0.0)
    if path:
        return M(s.name + '_' + model, path % model, x, z, yaw, s.y if y is None else y)
    return M70(s.name + '_' + model, model, x, z, yaw, y=s.y if y is None else y)


def F_boxes(s, side, u, rng):
    _along(s, side, u, 24.0, rng.choice(('Archive_Box_70s_Stack', 'Archive_Box_70s_Stack_Mug', 'Archive_Box_70s')),
           float(rng.uniform(-10, 10)), rng=rng)


def F_bin(s, side, u, rng):
    if rng.random() < 0.5:
        _along(s, side, u, 16.0, 'Waste_Bin_70s', rng=rng)
    else:
        _along(s, side, u, 16.0, 'Bin_Pedal_70s', path='1970s/breakroom/%s.obj', rng=rng)
    x, z = wall_point(s, side, u + float(rng.uniform(-20, 20)), float(rng.uniform(26, 40)))
    if rng.random() < 0.5:
        _crumpled(s, x, z, rng)


def F_cabinet(s, side, u, rng):
    _along(s, side, u, 32.0, rng.choice(('Filing_Cabinet_70s_Open', 'Filing_Cabinet_70s_Open_B',
                                         'Filing_Cabinet_70s_5D_Open', 'Filing_Cabinet_70s')), rng=rng)


def F_files(s, side, u, rng):
    _along(s, side, u, 16.0, 'Box_Files_70s_Row', 90.0, rng=rng)


def F_partition(s, side, u, rng):
    _along(s, side, u, 0.6, 'Partition_Leaning_70s', rng=None)


def F_frame(s, side, u, rng):
    _along(s, side, u, 0.6, rng.choice(('Leaning_Frame_70s', 'Leaning_Mirror_70s')), rng=None)


def F_umbrella(s, side, u, rng):
    _along(s, side, u, 16.0, 'Umbrella_Stand_70s', rng=rng)


def F_plant(s, side, u, rng):
    x, z = wall_point(s, side, u, 24.0)
    plant(s.name + '_Floor_Plant', rng.choice(('Aspidistra', 'Snake_Plant', 'Kentia_Palm', 'Rubber_Plant',
                                               'Parlour_Palm', 'Yucca_Cane')), x, z, float(rng.uniform(0, 360)))


def F_magazines(s, side, u, rng):
    _along(s, side, u, 18.0, 'Magazine_Pile', path='1970s/breakroom/%s.obj', rng=rng)


def F_reams(s, side, u, rng):
    _along(s, side, u, 18.0, 'Paper_Reams', path='1970s/props/%s.obj', rng=rng)


def F_tipped(s, side, u, rng):
    _along(s, side, u, 20.0, 'Archive_Box_70s_Tipped', float(rng.uniform(-40, 40)), rng=rng)


def F_mop(s, side, u, rng):
    _along(s, side, u, 24.0, 'Mop_Bucket_70s', float(rng.uniform(-30, 30)), rng=rng)


def F_ashtray(s, side, u, rng):
    x, z = wall_point(s, side, u, 20.0)
    spot(PEDESTAL_ASHTRAY_SPOTS, x, s.y, z, 0.0, rng.choice(('pedestal_chrome', 'pedestal_sand')))


def F_chairs(s, side, u, rng):
    _along(s, side, u, 26.0, 'Waiting_Chairs_70s', rng=None)


FLOOR_PALETTE = {
    # style: [(weight, width, fn)]
    'corridor': [(3, 60, F_boxes), (1, 30, F_bin), (3, 50, F_cabinet), (1, 104, F_partition), (1, 62, F_frame),
                 (1.5, 40, F_plant), (0.6, 30, F_umbrella), (0.5, 40, F_tipped), (1, 26, F_ashtray),
                 (0.8, 214, F_chairs), (0.3, 50, F_mop), (0.8, 50, F_files)],
    'office': [(2, 60, F_boxes), (1, 30, F_bin), (1.5, 50, F_cabinet), (1, 30, F_umbrella), (1, 40, F_plant),
               (0.6, 62, F_frame), (0.8, 50, F_files), (0.6, 30, F_magazines)],
    'open': [(2, 60, F_boxes), (2, 30, F_bin), (2, 50, F_cabinet), (1, 40, F_plant), (1, 104, F_partition),
             (1, 50, F_files), (0.6, 30, F_umbrella), (0.6, 26, F_ashtray), (0.5, 30, F_reams)],
    'terminals': [(2, 60, F_boxes), (1, 30, F_bin), (2, 50, F_cabinet), (2, 30, F_reams), (1, 50, F_files),
                  (0.6, 40, F_tipped)],
    'typing': [(2, 60, F_boxes), (1, 30, F_bin), (2, 50, F_cabinet), (1, 30, F_reams), (1, 40, F_plant)],
    'accounts': [(3, 60, F_boxes), (2, 50, F_cabinet), (1, 30, F_bin), (1, 50, F_files), (0.6, 40, F_tipped)],
    'records': [(3, 60, F_boxes), (2, 50, F_cabinet), (1, 40, F_tipped), (1, 50, F_files)],
    'copier': [(2, 30, F_reams), (2, 60, F_boxes), (1, 30, F_bin), (0.6, 26, F_ashtray)],
    'meeting': [(1, 40, F_plant), (1, 30, F_bin), (0.6, 60, F_boxes)],
    'boardroom': [(1, 40, F_plant), (0.5, 30, F_bin)],
    'library': [(1, 60, F_boxes), (1, 30, F_magazines), (1, 40, F_plant)],
    'break': [(1, 30, F_magazines), (1, 30, F_bin), (1, 40, F_plant)],
    'ante': [(1, 40, F_plant), (1, 30, F_umbrella), (1, 30, F_magazines)],
    'director': [(1, 40, F_plant)],
    'service': [(1, 50, F_mop), (2, 60, F_boxes), (1, 30, F_bin)],
    'cleaner': [(1, 50, F_mop), (2, 60, F_boxes)],
    'forgotten': [(2, 60, F_boxes), (1, 40, F_tipped)],
    'atrium': [(1, 26, F_ashtray)],
    'secoffice': [(2, 60, F_boxes), (1, 50, F_cabinet)],
}


def floor_layer(s, rng, per_metre=1.0 / 180.0):
    """Things standing against the walls, about one every *1/per_metre*
    units of wall, wherever there is room."""
    pal = FLOOR_PALETTE.get(s.style)
    if not pal:
        return
    weights = [w for w, _, _ in pal]
    total = sum(weights)
    perimeter = 2.0 * ((s.x1 - s.x0) + (s.z1 - s.z0))
    n = int(perimeter * per_metre) + 1
    for _ in range(n * 3):
        if n <= 0:
            break
        r = rng.random() * total
        for w, width, fn in pal:
            r -= w
            if r <= 0:
                break
        side = SIDES[int(rng.integers(0, 4))]
        a, b = s.span(side)
        if b - a < width + 40.0:
            continue
        u0 = float(rng.uniform(a + 16.0, b - 16.0 - width))
        if not _floor_free(s, side, u0, u0 + width):
            continue
        _floor_take(s, side, u0 - 6.0, u0 + width + 6.0)
        fn(s, side, u0 + width / 2.0, rng)
        n -= 1


def wall_layer(s, rng):
    """The small things on what wall is left: a thermostat by a door, a
    calendar, the coat hooks, an emergency light over a door, notices,
    a clock, a blackboard where there is length for one."""
    if s.style in ('terrace', 'stairs', 'basement', 'plant', 'workings'):
        return
    for side in SIDES:
        for o in s.openings[side]:
            if o['kind'] in ('door', 'door2', 'pair') and o['y0'] == 0.0 and rng.random() < 0.5:
                u = (o['a'] + o['b']) / 2.0
                if s.free(side, u - 18.0, u + 18.0) or True:
                    wall_model(s, side, u, 'Emergency_Light_70s', o['y1'] + 10.0, 0.0, 0.0)
                break
    pal = [(1.0, 10.0, lambda s_, side, u, r: wall_model(s_, side, u + 5.0, 'Thermostat_70s', 80.0, 0.0, 0.0)),
           (1.2, 24.0, lambda s_, side, u, r: sheet(s_, side, u, r, tex='wall_calendar.png', y0=78.0)),
           (1.0, 58.0, lambda s_, side, u, r: wall_model(s_, side, u + 29.0, 'Coat_Hooks_70s', 34.0, 0.0, 0.0)),
           (1.6, 24.0, lambda s_, side, u, r: poster(s_, side, u, r)),
           (1.4, 20.0, lambda s_, side, u, r: sheet(s_, side, u, r)),
           (0.8, 18.0, lambda s_, side, u, r: wall_model(s_, side, u + 9.0, r.choice(CLOCKS_ALL), 112.0, 0.0, 0.0)),
           (0.5, 70.0, lambda s_, side, u, r: wall_model(s_, side, u + 35.0, 'Blackboard_70s_Small', 46.0, 0.0, 0.0)),
           (0.6, 34.0, lambda s_, side, u, r: framed(s_, side, u, r, w=34.0, h=26.0))]
    if s.style in ('corridor', 'atrium', 'service'):
        pal = [p for p in pal if p[1] != 58.0 and p[1] != 70.0]
    wall_dressing(s, rng, pal, step=(14.0, 60.0))


CLOCKS_ALL = ('Wall_Clock_70s', 'Wall_Clock_70s_T0', 'Wall_Clock_70s_T3')


def ceiling_layer(s, rng):
    """Smoke detectors (sparse), sprinkler heads on a grid, the odd grille."""
    if s.style in ('terrace',) or s.no_ceiling:
        return
    y = s.top
    w, d = s.x1 - s.x0, s.z1 - s.z0
    step = 150.0
    nx, nz = max(1, int(w // step)), max(1, int(d // step))
    for i in range(nx):
        for j in range(nz):
            x = s.x0 + (i + 0.5) * w / nx + 22.0
            z = s.z0 + (j + 0.5) * d / nz + 18.0
            if s.x0 + 10 < x < s.x1 - 10 and s.z0 + 10 < z < s.z1 - 10:
                M70(s.name + '_Sprinkler', 'Sprinkler_70s', x, z, 0.0, y=y)
    area = w * d
    for k in range(max(1, int(area // 400000.0))):
        x = float(rng.uniform(s.x0 + 30.0, s.x1 - 30.0))
        z = float(rng.uniform(s.z0 + 30.0, s.z1 - 30.0))
        M70(s.name + '_Smoke', 'Smoke_Detector_70s', x, z, 0.0, y=y)


def layers(s, rng):
    if s.style not in INDOOR:
        return
    ceiling_layer(s, rng)
    wall_layer(s, rng)
    floor_layer(s, rng)


# --- the whole --------------------------------------------------------------------------------

def roof():
    """A roof over everything of ours (not the halls'): the sky's light
    comes in at the windows only."""
    y = FLOOR + ATRIUM_H + 24.0
    for lo, hi in (((-OPEN_X - 24.0, y, SOUTH - 24.0), (-HALLS_HALF_W, y + 16.0, WING_END + 400.0)),
                   ((HALLS_HALF_W, y, SOUTH - 24.0), (OPEN_X + 24.0, y + 16.0, WING_END + 400.0)),
                   ((-HALLS_HALF_W, y, ATRIUM_Z0 - 2.0 * WT), (HALLS_HALF_W, y + 16.0, 0.0))):
        box('Roof', lo, hi, T + 'concrete_board.png', per=256.0)


def player_start(base):
    start = json.loads(json.dumps(next(t for t in base['things'] if t['type'] == 'playerstart')))
    # In the reception hall by the lifts, facing the sunlit glass and the
    # terrace (angle 90: towards -Z).
    start['pos'] = [40.0, 96.0, -330.0]
    p = start['properties']
    p['angle'] = 90.0
    p['sky_image'] = SKY_IMAGE
    p.update({'hd_sky': 'panorama', 'hd_sun': True, 'hd_sun_azimuth': SUN_AZIMUTH, 'hd_sun_elevation': SUN_ELEVATION,
              'hd_sun_intensity': 3.2, 'hd_shadow_strength': 1.0, 'hd_exposure': -0.2, 'hd_bloom': 0.14,
              'hd_contrast': 1.1, 'hd_saturation': 1.04, 'hd_vignette': 0.24, 'hd_tint': [255, 248, 236]})
    return start


def halls(things):
    """The halls, from their own module, at HALLS_ORIGIN (when it is there)."""
    try:
        import office_1970s_halls
    except ImportError:
        return []
    office_1970s_halls.STATIC_TERMINALS = True
    return office_1970s_halls.build(things, HALLS_ORIGIN) or []


def build(out_path=OUT, seed=1978):
    global THINGS
    import numpy as np
    rng = np.random.default_rng(seed)
    del BRUSHES[:], SPACES[:], PORTALS[:], FLICKER[:]
    MISSING.clear()
    for lst in (MUG_SPOTS, CLIPBOARD_SPOTS, ASHTRAY_SPOTS, PEDESTAL_ASHTRAY_SPOTS, COPIER_SPOTS):
        del lst[:]
    _names.clear()
    _terminal[0] = TERMINAL_START
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    THINGS = Things(prop, light)
    S = layout()
    # The office nobody comes to: the last of the west's second row, by
    # the long corridor.
    forgotten = S['officesW2'][4]
    forgotten.style = 'forgotten'
    forgotten.floor = T + ('lino_greygreen.png' if have_texture(T + 'lino_greygreen.png') else 'vinyl_tiles.png')
    windows(S)
    for s in SPACES:
        shell(s)
    openings_details(S, rng)
    for s in SPACES:
        finish(s)
    signage(S, rng)
    for s in SPACES:
        door_furniture(s, rng)
    for s in SPACES:
        for side in s.exterior:
            for o in s.openings[side]:
                if o['kind'] == 'window':
                    window_details(s, side, o, rng)
    for s in SPACES:
        fn = DRESS.get(s.style)
        if fn:
            fn(s, rng)
    for s in SPACES:
        layers(s, rng)
    for s in SPACES:
        start = len(THINGS.out)
        light_space(s, rng)
        s.light_things = THINGS.out[start:]
    switches = wire_switches()
    flicker_timers(rng)
    _pending(THINGS)
    hall_brushes = halls(THINGS)
    start = player_start(base)
    data = {k: v for k, v in base.items() if k not in ('brushes', 'things')}
    data['brushes'] = BRUSHES + list(hall_brushes)
    data['things'] = [start] + THINGS.out
    try:
        import office_1970s_speakers
    except ImportError:
        office_1970s_speakers = None
    if office_1970s_speakers is not None:
        print('speakers: %s' % office_1970s_speakers.add(data))
    if NODRAW_OUTSIDE:
        import nodraw_outside               # unseen faces -> nodraw: tools/nodraw_outside.py
        print('nodraw: %d faces' % nodraw_outside.apply(data))
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    kinds = {}
    for t in data['things']:
        kinds[t['type']] = kinds.get(t['type'], 0) + 1
    print('%s: %d brushes, %d things %s; %d terminals' % (os.path.relpath(out_path, ROOT), len(data['brushes']),
                                                         len(data['things']), kinds, _terminal[0] - TERMINAL_START))
    if MISSING:
        print('not in a pack (left out): %s' % ', '.join(sorted(MISSING)))
    return data


if __name__ == '__main__':
    build()
