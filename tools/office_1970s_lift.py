#!/usr/bin/env python3
"""A working 1970s office lift: brushed-steel car with walnut trim, shaft,
landing doors and photorealistic GUI panels.

    import office_1970s_lift
    brushes = office_1970s_lift.build(things, brushes, x, z, yaw, floors, name)

*things* is a :class:`make_office_floor.Things` (anything with an ``out``
list) or a plain list: the lift's entities are added to it. *brushes* is the
map's brush list so far: brushes that cut into the shaft or a landing
doorway are carved back (``carve``), things standing in the core are taken
out, and the lift's own brushes are returned (not added). ``(x, z)`` is the
middle of the landing doors on the face of the wall they are in, *yaw* the
way a model there faces into the room (``make_office_1970s.YAW_IN``: 0 faces
+z, 90 +x, 180 -z, -90 -x). The shaft is behind that wall. *floors* is
``[(floor top y, label), ...]`` from the bottom up (labels such as ``'B'``,
``'1'``, ``'4'``); the car starts at *start* (an index, default the first
floor whose label is ``'1'``, else the bottom).

The logic is the elevator example's (tools/make_elevator_test_map.py),
unchanged, named after *name* (``Lift`` below):

1. **A button** (the car's, or a landing's up/down) names the floor
   (``Lift`` -> ``SetPathTarget`` -> ``Lift_F<label>``) and triggers
   ``Lift_Go``.
2. **Lift_Go** closes every landing door, enables ``Lift_Ride`` and triggers
   it a second later (for when every door was already shut).
3. **Lift_Ride** (enabled only while a ride is under way) sends the car to
   its path target. A door's ``OnFullyClosed`` triggers it too; a door's
   ``OnOpen`` cancels ``Lift_Go``'s pending trigger.
4. **The PathNode** ``Lift_F<label>`` fires ``OnMoverArrived``: that floor's
   two doors open, it rings, ``Lift_Ride`` is disabled, and the displays and
   call lamps are set.

Every button is greyed out while a ride is under way (**Enabled if**
``!Lift_Ride.enabled``). Each floor has two landing doors (leaves parting
from the middle, linked), locked, closing on their own.

**The GUIs.** All three are pictures made by tools/make_70s_lift_assets.py
(``assets/models_1970s_lift.fiopak``) with live elements over them:

* the car panel (``Lift_Car_Panel``, on the return beside the entrance,
  riding the car), after the user's photograph: brushed stainless, a black
  glass display, a red lamp, a speaker grille and an engraved square button
  per floor. The display's arrow (``Arrow_Up`` / ``Arrow_Down``) and floor
  numeral (``Digit<label>``) are red LED images over the glass. Each button
  (``Floor<label>``, output ``OnFloor<label>``) is a GUI button under a
  picture of itself (``Cap<label>``); its amber-lit picture (``Lit<label>``)
  shows while the call is pending.
* a landing call station (``Lift_Hall_<label>``) beside each landing's
  doors, after the user's photograph: up and down (the bottom floor's up
  only, the top's down only), each a GUI button under its picture, lit amber
  while its call is pending (outputs ``OnUp`` / ``OnDown``).
* a floor indicator (``Lift_Ind_<label>``) above each landing's doors: the
  same red LED arrow and numeral on black glass.

**Bound to the lift.** The displays read GUI parameters the lift's own
events write: ``floor`` (the label of the floor the car last reached, set by
each PathNode's ``OnMoverArrived``) and ``dir`` (``up`` / ``down`` from the
moment a call is accepted until the car arrives, ``none`` at rest). The
direction comes from two relays per floor, ``Lift_Up_<label>`` and
``Lift_Down_<label>``: arriving at a floor enables ``Up`` for the floors
above it and ``Down`` for the floors below, and a call triggers both of its
floor's relays -- only the enabled one fires. Call lamps: ``call_<label>``
(car) and ``call_up`` / ``call_down`` (landing), ``lit`` on a press, ``dark``
when the car arrives there.
"""
from __future__ import annotations

import math
import os
import sys
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
for _p in (HERE, ROOT):
    if _p not in sys.path:
        sys.path.insert(0, _p)

from engine import gui_surface as gs  # noqa: E402

# --- assets -------------------------------------------------------------------

#: Textures and pictures, relative to assets/textures (in the pack
#: assets/models_1970s_lift.fiopak, tools/make_70s_lift_assets.py).
TEX = '1970s_lift/'
STEEL = TEX + 'steel_brushed.png'
STEEL_PANEL = TEX + 'steel_panel.png'
WALNUT = TEX + 'walnut_rich.png'
WALNUT_PANEL = '1970s/walnut_panel.png'
CARPET = '1970s/carpet_rust.png'
LENS = '1970s/prismatic_lens.png'
CONCRETE = '1970s/concrete_board.png'
PLASTER = '1970s/plaster_cream.png'
DOOR_TEX = 'elevator_door_steel.png'
GUI_TEX = 'tools/gui.png'
#: The steel door surround, a model in the pack.
SURROUND = 'assets/models/1970s_lift/Lift_Surround_70s.obj'

# --- dimensions (Fio units; the player is 100 tall) ---------------------------

DOOR_W, DOOR_H = 64.0, 120.0          # each landing's doorway: two 32 leaves
DOOR_GROW = 1.0                       # each leaf this much larger on every side: no gap at the frame
WIDTH = 140.0                         # the core along the wall (lift pitch)
FRONT = 16.0                          # the front wall's depth (behind the face)
FACE = 0.5                            # how far its face stands proud of the wall
SHAFT_HALF = 56.0                     # the shaft's inside, along the wall
SHAFT_D = 96.0                        # the shaft's inside, deep
BACK = 8.0
CAR_HALF, CAR_D0, CAR_D1 = 54.0, -110.0, -18.0   # the car's outside
CAR_WALL = 4.0
CAR_H = 136.0                         # floor to ceiling inside
CAR_T = 8.0                           # the platform (the mover)
SPEED = 140.0
DOOR_SPEED = 64.0                     # a 32 leaf: half a second
DEPART_DELAY = 1.0
DOOR_OPEN_TIME = 5.0
OVERRUN = 16.0                        # shaft above the top car's roof
PIT = 24.0                            # shaft below the bottom car's platform

#: The GUI brushes' faces in units (width, and height from the picture).
CAR_PANEL_W = 18.0
HALL_W = 16.0
IND_W, IND_H = 32.0, 16.0

#: The lift's car light and the LED red.
CAR_LIGHT = [255, 236, 205]


# --- the pictures' layouts (shared with tools/make_70s_lift_assets.py) ---------

#: The car panel photograph's width, in its pixels; its features are given
#: in those pixels and scaled to CAR_CANVAS_W.
PHOTO_W = 328.0
CAR_CANVAS_W = 480
BUTTON_PITCH = 165.0


def labels_key(labels):
    return '_'.join(str(lab) for lab in labels)


def car_panel_layout(labels):
    """The car panel picture's canvas and feature rectangles ``[x, y, w, h]``
    (canvas pixels) for buttons *labels* (floors bottom up; the top floor's
    button is the top one)."""
    n = len(labels)
    s = CAR_CANVAS_W / PHOTO_W

    def r(x0, y0, x1, y1):
        return [int(round(x0 * s)), int(round(y0 * s)),
                int(round((x1 - x0) * s)), int(round((y1 - y0) * s))]

    buttons = {}
    for i, lab in enumerate(reversed(list(labels))):
        y0 = 710.0 + BUTTON_PITCH * i
        buttons[str(lab)] = r(92.0, y0, 193.0, y0 + 112.0)
    height = 935.0 + (n - 1) * BUTTON_PITCH
    return {'size': [CAR_CANVAS_W, int(round(height * s))],
            'display': r(44.0, 104.0, 245.0, 496.0),
            'arrow': r(96.0, 124.0, 188.0, 238.0),
            'digit': r(110.0, 318.0, 200.0, 436.0),
            'light': r(56.0, 582.0, 115.0, 637.0),
            'grille': (207.0 * s, 611.0 * s, 15.0 * s),
            'buttons': buttons, 'scale': s}


HALL_SIZE = [400, 612]
HALL_KINDS = ('up', 'down', 'updown')


def hall_layout(kind):
    """The landing call station: its canvas and button rectangles."""
    w, h = HALL_SIZE
    bw, bh = 100, 96
    x = (w - bw) // 2
    if kind == 'updown':
        centres = {'up': 0.36, 'down': 0.62}
    else:
        centres = {kind: 0.49}
    return {'size': list(HALL_SIZE),
            'buttons': {key: [x, int(round(c * h - bh / 2)), bw, bh] for key, c in centres.items()}}


IND_SIZE = [512, 256]
IND_LAYOUT = {'size': list(IND_SIZE), 'glass': [26, 26, 460, 204],
              'arrow': [96, 52, 120, 152], 'digit': [300, 44, 126, 168]}


def car_picture(labels):
    return TEX + 'car_panel_%s.png' % labels_key(labels)


def car_cap(labels, lab, lit=False):
    return TEX + 'car_panel_%s_%s%s.png' % (labels_key(labels), lab, '_lit' if lit else '')


def hall_picture(kind):
    return TEX + 'hall_call_%s.png' % kind


def hall_cap(kind, key, lit=False):
    return TEX + 'hall_call_%s_%s%s.png' % (kind, key, '_lit' if lit else '')


IND_PICTURE = TEX + 'hall_indicator.png'


def led(ch):
    """The red LED picture of an arrow (``up``, ``down``) or a character."""
    return TEX + 'led_%s.png' % str(ch).lower()


def hall_kind(index, count):
    if count < 2:
        return 'updown'
    return 'up' if index == 0 else 'down' if index == count - 1 else 'updown'


# --- the GUIs -------------------------------------------------------------------

def _display_elements(layout_rects, labels):
    """The LED arrow and a numeral per floor, each shown by the parameters."""
    out = [gs.new_element('image', 'Arrow_Up', layout_rects['arrow'], image=led('up'),
                          visible_if='param.dir == up'),
           gs.new_element('image', 'Arrow_Down', layout_rects['arrow'], image=led('down'),
                          visible_if='param.dir == down')]
    for lab in labels:
        out.append(gs.new_element('image', 'Digit%s' % lab, layout_rects['digit'], image=led(lab),
                                  visible_if='param.floor == %s' % lab))
    return out


def _button(name, rect, idle, picture, lit_picture, lamp):
    """A GUI button under the picture of itself, and its lit picture over
    that while *lamp* (a parameter) is on."""
    return [gs.new_element('button', name, rect, text='', fill=[150, 148, 142],
                           border=[150, 148, 142], enabled_if=idle),
            gs.new_element('image', name + '_Cap', rect, image=picture),
            gs.new_element('image', name + '_Lit', rect, image=lit_picture,
                           visible_if='param.%s == lit' % lamp)]


def car_gui(labels, idle, start):
    rects = car_panel_layout(labels)
    layout = gs.new_layout(rects['size'])
    layout['background'] = car_picture(labels)
    layout['background_colour'] = [140, 138, 132]
    params = {'floor': str(start), 'dir': 'idle'}
    elements = []
    for lab in labels:
        params['call_%s' % lab] = 'dark'
        elements += _button('Floor%s' % lab, rects['buttons'][str(lab)], idle, car_cap(labels, lab),
                            car_cap(labels, lab, True), 'call_%s' % lab)
    elements += _display_elements(rects, labels)
    layout['params'] = params
    layout['elements'] = elements
    return layout


def hall_gui(kind, idle):
    rects = hall_layout(kind)
    layout = gs.new_layout(rects['size'])
    layout['background'] = hall_picture(kind)
    layout['background_colour'] = [140, 138, 132]
    params, elements = {}, []
    for key, rect in rects['buttons'].items():
        params['call_%s' % key] = 'dark'
        elements += _button(key.capitalize(), rect, idle, hall_cap(kind, key), hall_cap(kind, key, True),
                            'call_%s' % key)
    layout['params'] = params
    layout['elements'] = elements
    return layout


def indicator_gui(labels, start):
    layout = gs.new_layout(IND_LAYOUT['size'])
    layout['background'] = IND_PICTURE
    layout['background_colour'] = [20, 20, 22]
    layout['cursor'] = False
    layout['params'] = {'floor': str(start), 'dir': 'idle'}
    layout['elements'] = _display_elements(IND_LAYOUT, labels)
    return layout


# --- geometry -------------------------------------------------------------------

FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def _id(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, 'fio/1970s_lift/' + name))


class Frame:
    """The lift's local frame: *lx* along the wall (``+r``), *ld* out of the
    wall into the room (``+f``), y up; ``(x, z)`` at lx = ld = 0."""

    def __init__(self, x, z, yaw):
        t = math.radians(yaw)
        self.x, self.z = float(x), float(z)
        self.f = (round(math.sin(t)), round(math.cos(t)))
        self.r = (round(math.cos(t)), -round(math.sin(t)))
        self.yaw = float(yaw)

    def point(self, lx, y, ld):
        return [self.x + lx * self.r[0] + ld * self.f[0], float(y), self.z + lx * self.r[1] + ld * self.f[1]]

    def box(self, lx0, lx1, y0, y1, ld0, ld1):
        a, b = self.point(lx0, y0, ld0), self.point(lx1, y1, ld1)
        return [min(a[i], b[i]) for i in range(3)], [max(a[i], b[i]) for i in range(3)]

    def face(self, local):
        """The world face name of local face *local* (front, back, left,
        right, top, down)."""
        if local in ('top', 'down'):
            return local
        v = {'front': self.f, 'back': (-self.f[0], -self.f[1]),
             'right': self.r, 'left': (-self.r[0], -self.r[1])}[local]
        return {(1, 0): 'east', (-1, 0): 'west', (0, 1): 'north', (0, -1): 'south'}[tuple(v)]


def _tiling(lo, hi, per):
    dx, dy, dz = (hi[i] - lo[i] for i in range(3))
    ext = {'north': (dx, dy), 'south': (dx, dy), 'east': (dz, dy), 'west': (dz, dy),
           'top': (dx, dz), 'down': (dx, dz)}
    return {f: [round(u / per, 4), round(v / per, 4)] for f, (u, v) in ext.items()}


class Builder:
    def __init__(self, frame, name):
        self.fr, self.name, self.out = frame, name, []

    def box(self, part, lb, tex, per=64.0, local=None, **extra):
        """A brush over local box *lb* (lx0, lx1, y0, y1, ld0, ld1); *tex* a
        texture, *local* ``{local face: texture}`` over it."""
        lo, hi = self.fr.box(*lb)
        if any(hi[i] - lo[i] <= 1e-6 for i in range(3)):
            return None
        textures = {f: tex for f in FACES}
        for k, v in (local or {}).items():
            textures[self.fr.face(k)] = v
        name = '%s_%s' % (self.name, part)
        b = {'id': _id(name), 'name': name, 'pos': [(lo[i] + hi[i]) / 2.0 for i in range(3)],
             'size': [hi[i] - lo[i] for i in range(3)], 'textures': textures,
             'uv_scale': _tiling(lo, hi, per)}
        b.update(extra)
        self.out.append(b)
        return b


# --- carving --------------------------------------------------------------------

def _plain(b):
    return (isinstance(b, dict) and 'pos' in b and 'size' in b and not b.get('geometry')
            and not b.get('planes') and not any(b.get(k) for k in (
                'is_door', 'is_mover', 'is_trigger', 'is_water', 'brush_group', 'is_portal'))
            and not b.get('rotation'))


def _split(b, lo, hi):
    """The pieces of box brush *b* outside the box lo..hi (None when they
    do not overlap)."""
    p, s = b['pos'], b['size']
    blo = [p[i] - s[i] / 2.0 for i in range(3)]
    bhi = [p[i] + s[i] / 2.0 for i in range(3)]
    if any(bhi[i] <= lo[i] + 1e-6 or blo[i] >= hi[i] - 1e-6 for i in range(3)):
        return None
    pieces = []
    cur_lo, cur_hi = list(blo), list(bhi)
    for axis in (1, 0, 2):
        if cur_lo[axis] < lo[axis]:
            a, c = list(cur_lo), list(cur_hi)
            c[axis] = lo[axis]
            pieces.append((a, c))
            cur_lo[axis] = lo[axis]
        if cur_hi[axis] > hi[axis]:
            a, c = list(cur_lo), list(cur_hi)
            a[axis] = hi[axis]
            pieces.append((a, c))
            cur_hi[axis] = hi[axis]
    out = []
    old = {'north': (s[0], s[1]), 'south': (s[0], s[1]), 'east': (s[2], s[1]), 'west': (s[2], s[1]),
           'top': (s[0], s[2]), 'down': (s[0], s[2])}
    for k, (a, c) in enumerate(pieces):
        if any(c[i] - a[i] <= 1e-6 for i in range(3)):
            continue
        n = dict(b)
        n['name'] = '%s_Cut%d' % (b.get('name', 'Brush'), k)
        n['id'] = _id(n['name'] + '/' + str(b.get('id', '')))
        n['pos'] = [(a[i] + c[i]) / 2.0 for i in range(3)]
        n['size'] = [c[i] - a[i] for i in range(3)]
        sz = n['size']
        new = {'north': (sz[0], sz[1]), 'south': (sz[0], sz[1]), 'east': (sz[2], sz[1]),
               'west': (sz[2], sz[1]), 'top': (sz[0], sz[2]), 'down': (sz[0], sz[2])}
        if isinstance(b.get('uv_scale'), dict):
            n['uv_scale'] = {f: [v[0] * (new[f][0] / old[f][0] if old[f][0] else 1.0),
                                 v[1] * (new[f][1] / old[f][1] if old[f][1] else 1.0)]
                             for f, v in b['uv_scale'].items() if f in new}
        out.append(n)
    return out


def carve(brushes, lo, hi):
    """Cut the box lo..hi out of every plain box brush in *brushes* (in
    place). Returns how many were cut."""
    cut = 0
    k = 0
    while k < len(brushes):
        b = brushes[k]
        pieces = _split(b, lo, hi) if _plain(b) else None
        if pieces is None:
            k += 1
            continue
        brushes[k:k + 1] = pieces
        k += len(pieces)
        cut += 1
    return cut


# --- entities -------------------------------------------------------------------

def _thing(cls, name, pos, **props):
    properties = dict(props)
    properties['name'] = name
    properties['id'] = _id(name)
    t = cls(pos=[float(v) for v in pos], properties=properties)
    return t.to_dict()


def _conn(output, target, input_name, parameter='', delay=0.0):
    return {'output': output, 'target': target, 'input': input_name, 'parameter': parameter,
            'delay': float(delay), 'fire_once': False, 'target_id': _id(target)}


class KeptClear(list):
    """A thing list that turns away a thing placed inside a lift's core
    after the lift is built (furniture dressed later along the wall the
    shaft is behind)."""

    def __init__(self, items=()):
        super().__init__(items)
        self.cores = []

    def _clear(self, t):
        pos = t.get('pos') if isinstance(t, dict) else None
        name = str((t.get('properties') or {}).get('name', '')) if isinstance(t, dict) else ''
        if not pos or any(name.startswith(prefix) for prefix, _lo, _hi in self.cores):
            return True
        return not any(all(lo[i] - 1e-6 <= pos[i] <= hi[i] + 1e-6 for i in range(3))
                       for _prefix, lo, hi in self.cores)

    def append(self, t):
        if self._clear(t):
            super().append(t)

    def extend(self, items):
        super().extend(t for t in items if self._clear(t))

    def insert(self, index, t):
        if self._clear(t):
            super().insert(index, t)


def _out_list(things):
    if hasattr(things, 'out'):
        if not isinstance(things.out, KeptClear):
            things.out = KeptClear(things.out)
        return things.out
    return things


def default_start(floors):
    for i, (_y, lab) in enumerate(floors):
        if str(lab) == '1':
            return i
    return 0


def build(things, brushes, x, z, yaw, floors, name='Lift', start=None, surround=True):
    """Build the lift *name*; see the module's docstring."""
    from editor.things import Light, LogicRelay, PathNode, Speaker
    from engine.prop_entity import Prop

    floors = [(float(y), str(lab)) for y, lab in floors]
    labels = [lab for _y, lab in floors]
    count = len(floors)
    start = default_start(floors) if start is None else int(start)
    fr = Frame(x, z, yaw)
    B = Builder(fr, name)
    n = name
    idle = '!%s_Ride.enabled' % n
    w2 = WIDTH / 2.0
    bottom, top_floor = floors[0][0], floors[-1][0]
    pit = bottom - CAR_T - PIT
    top = top_floor + CAR_H + CAR_WALL + OVERRUN
    d_in0, d_in1 = -FRONT - SHAFT_D, -FRONT          # the shaft's inside, deep
    d_back = d_in0 - BACK

    # Clear the shaft and the doorways of what the building put there.
    if brushes is not None:
        carve(brushes, *fr.box(-SHAFT_HALF, SHAFT_HALF, pit, top, d_in0, d_in1))
        for y, _lab in floors:
            carve(brushes, *fr.box(-DOOR_W / 2.0, DOOR_W / 2.0, y, y + DOOR_H, d_in1, FACE))
    out = _out_list(things)
    clo, chi = fr.box(-w2, w2, pit - 8.0, top + 8.0, d_back, FACE)
    out[:] = [t for t in out if not (isinstance(t, dict) and t.get('pos') and all(
        clo[i] - 1e-6 <= t['pos'][i] <= chi[i] + 1e-6 for i in range(3)))]
    if isinstance(out, KeptClear):
        out.cores.append((n + '_', clo, chi))

    # --- the shaft: back, sides, pit, roof; the front wall with its doorways
    B.box('Shaft_Back', (-w2, w2, pit - 8.0, top, d_back, d_in0), PLASTER, 128.0,
          local={'front': CONCRETE})
    for side, sx in (('L', -1.0), ('R', 1.0)):
        lx0, lx1 = sorted((sx * SHAFT_HALF, sx * w2))
        B.box('Shaft_' + side, (lx0, lx1, pit - 8.0, top, d_in0, d_in1), PLASTER, 128.0,
              local={('right' if sx < 0 else 'left'): CONCRETE})
    B.box('Shaft_Pit', (-SHAFT_HALF, SHAFT_HALF, pit - 8.0, pit, d_in0, d_in1), CONCRETE, 96.0)
    B.box('Shaft_Roof', (-w2, w2, top, top + 8.0, d_back, FACE), CONCRETE, 96.0,
          local={'top': WALNUT_PANEL})
    front = {'back': CONCRETE}
    for side, sx in (('L', -1.0), ('R', 1.0)):
        lx0, lx1 = sorted((sx * DOOR_W / 2.0, sx * w2))
        B.box('Front_' + side, (lx0, lx1, pit - 8.0, top, d_in1, FACE), WALNUT_PANEL, 66.7, local=front)
    below = pit - 8.0
    for y, lab in floors:
        B.box('Front_Sill_' + lab, (-DOOR_W / 2.0, DOOR_W / 2.0, below, y, d_in1, FACE), WALNUT_PANEL, 66.7,
              local=dict(front, top=STEEL))
        below = y + DOOR_H
    B.box('Front_Top', (-DOOR_W / 2.0, DOOR_W / 2.0, below, top, d_in1, FACE), WALNUT_PANEL, 66.7,
          local=dict(front, down=STEEL))

    # --- the car (a mover and its brush group) --------------------------------
    y0 = floors[start][0]
    group = n + '_Car'
    car = dict(brush_group=group)
    ci0, ci1 = CAR_D0 + CAR_WALL, CAR_D1 - CAR_WALL       # inside, deep
    ch = CAR_HALF - CAR_WALL                             # inside, half across
    B.box('', (-CAR_HALF, CAR_HALF, y0 - CAR_T, y0, CAR_D0, CAR_D1), STEEL, 48.0,
          local={'top': CARPET}, is_mover=True, start_on=False, speed=SPEED, distance=0.0, **car)
    mover = B.out[-1]
    mover['name'], mover['id'] = n, _id(n)
    steel_in = {'front': STEEL_PANEL, 'back': STEEL_PANEL, 'left': STEEL_PANEL, 'right': STEEL_PANEL}
    B.box('Car_Back', (-CAR_HALF, CAR_HALF, y0, y0 + CAR_H, CAR_D0, ci0), STEEL, 34.0, local=steel_in, **car)
    for side, sx in (('L', -1.0), ('R', 1.0)):
        lx0, lx1 = sorted((sx * ch, sx * CAR_HALF))
        B.box('Car_Wall_' + side, (lx0, lx1, y0, y0 + CAR_H, ci0, ci1), STEEL, 34.0, local=steel_in, **car)
        rx0, rx1 = sorted((sx * DOOR_W / 2.0, sx * ch))
        B.box('Car_Return_' + side, (rx0, rx1, y0, y0 + CAR_H, ci1, CAR_D1), STEEL, 34.0, local=steel_in, **car)
    B.box('Car_Header', (-DOOR_W / 2.0, DOOR_W / 2.0, y0 + DOOR_H, y0 + CAR_H, ci1, CAR_D1), STEEL, 34.0,
          local=steel_in, **car)
    B.box('Car_Ceiling', (-CAR_HALF, CAR_HALF, y0 + CAR_H, y0 + CAR_H + CAR_WALL, CAR_D0, CAR_D1), STEEL, 48.0,
          **car)
    # The ceiling light: a prismatic diffuser, glowing, framed in walnut.
    lcx, lcd, lhw, lhd = 0.0, (ci0 + ci1) / 2.0, 28.0, 22.0
    B.box('Car_Lamp', (-lhw, lhw, y0 + CAR_H - 1.0, y0 + CAR_H, lcd - lhd, lcd + lhd), LENS, 24.0,
          shader='Glow', colour=[1.0, 0.95, 0.85], glow_intensity=2.2, **car)
    for k, (a, b, c, d) in enumerate(((-lhw - 3, lhw + 3, lcd - lhd - 3, lcd - lhd),
                                      (-lhw - 3, lhw + 3, lcd + lhd, lcd + lhd + 3),
                                      (-lhw - 3, -lhw, lcd - lhd, lcd + lhd),
                                      (lhw, lhw + 3, lcd - lhd, lcd + lhd))):
        B.box('Car_Lamp_Frame_%d' % k, (a, b, y0 + CAR_H - 2.0, y0 + CAR_H, c, d), WALNUT, 24.0, **car)
    # Walnut: the ceiling edge, a band at shoulder height, the kick band,
    # the handrail on its steel brackets -- round the back and both sides.
    def round_walls(part, ya, yb, depth, per=24.0, tex=WALNUT):
        B.box(part + '_Back', (-ch, ch, ya, yb, ci0, ci0 + depth), tex, per, uv_angle={
            fr.face('front'): 90.0}, **car)
        for side, sx in (('L', -1.0), ('R', 1.0)):
            lx0, lx1 = sorted((sx * ch, sx * (ch - depth)))
            B.box('%s_%s' % (part, side), (lx0, lx1, ya, yb, ci0 + depth, ci1), tex, per, uv_angle={
                fr.face('right' if sx < 0 else 'left'): 90.0}, **car)
    round_walls('Car_Cornice', y0 + CAR_H - 9.0, y0 + CAR_H, 2.5)
    B.box('Car_Cornice_Front', (-ch, ch, y0 + CAR_H - 9.0, y0 + CAR_H, ci1 - 2.5, ci1), WALNUT, 24.0,
          uv_angle={fr.face('back'): 90.0}, **car)
    round_walls('Car_Band', y0 + 74.0, y0 + 84.0, 0.6)
    round_walls('Car_Kick', y0, y0 + 9.0, 0.8)
    rail_y = y0 + 50.0
    for side, sx in (('L', -1.0), ('R', 1.0)):
        x_in = sx * (ch - 2.5)
        lx0, lx1 = sorted((x_in, x_in - sx * 3.2))
        B.box('Car_Rail_' + side, (lx0, lx1, rail_y, rail_y + 3.2, ci0 + 8.0, ci1 - 10.0), WALNUT, 24.0,
              **car)
        for k, dd in enumerate((ci0 + 14.0, ci1 - 16.0)):
            bx0, bx1 = sorted((sx * ch, x_in - sx * 1.0))
            B.box('Car_Bracket_%s%d' % (side, k), (bx0, bx1, rail_y + 0.8, rail_y + 2.4, dd - 0.8, dd + 0.8),
                  STEEL, 8.0, **car)
    B.box('Car_Rail_Back', (-ch + 10.0, ch - 10.0, rail_y, rail_y + 3.2, ci0 + 2.5, ci0 + 5.7), WALNUT, 24.0,
          uv_angle={fr.face('front'): 90.0}, **car)
    for k, lx in enumerate((-ch + 16.0, ch - 16.0)):
        B.box('Car_Bracket_B%d' % k, (lx - 0.8, lx + 0.8, rail_y + 0.8, rail_y + 2.4, ci0, ci0 + 3.5),
              STEEL, 8.0, **car)

    # The car panel: on the return left of the entrance (seen from inside,
    # facing out, on the right), facing into the car; it rides the car.
    rects = car_panel_layout(labels)
    cw, chh = rects['size']
    ph = CAR_PANEL_W * chh / float(cw)
    px1 = -DOOR_W / 2.0 - 2.0
    px0 = px1 - CAR_PANEL_W
    pz = 30.0
    panel = B.box('Car_Panel', (px0, px1, y0 + pz, y0 + pz + ph, ci1 - 0.6, ci1), STEEL, 16.0,
                  local={'back': GUI_TEX}, **car)
    gs.set_layout(panel, fr.face('back'), car_gui(labels, idle, labels[start]))

    # --- each landing: doors, call station, indicator, surround ---------------
    leaf_d = (d_in1 + FACE) / 2.0
    for i, (y, lab) in enumerate(floors):
        for side, sx in (('L', -1.0), ('R', 1.0)):
            lx0, lx1 = sorted((0.0, sx * DOOR_W / 2.0))
            direction = fr.face('left' if sx < 0 else 'right')
            # Each leaf shows half the brushed-steel picture, the seam where
            # the two meet (the lower world coordinate takes the left half).
            lo, hi = fr.box(lx0, lx1, y, y + DOOR_H, leaf_d - 2.0, leaf_d + 2.0)
            along = 0 if fr.r[0] else 2
            low_side = (lo[along] < fr.point(0, 0, 0)[along] - 1e-6)
            shift = 0.0 if low_side else 0.5
            faces = (fr.face('front'), fr.face('back'))
            # Each leaf is DOOR_GROW larger on every side than its opening,
            # so no light shows between it and the frame (the two leaves
            # overlap at the seam); it slides the extra DOOR_GROW further, so
            # it opens to the same place.
            g = DOOR_GROW
            B.box('Door_%s_%s' % (lab, side),
                  (lx0 - g, lx1 + g, y - g, y + DOOR_H + g, leaf_d - 2.0 - g, leaf_d + 2.0 + g), DOOR_TEX,
                  64.0, is_door=True, door_direction=direction, door_distance=DOOR_W / 2.0 - 1.0 + g,
                  door_lip=1.0, door_speed=DOOR_SPEED, door_locked=True, open_time=DOOR_OPEN_TIME,
                  door_link='%s_Doors_%s' % (n, lab))
            leaf = B.out[-1]
            leaf['uv_scale'] = {f: [0.5, 1.0] for f in faces}
            leaf['uv_shift'] = {f: [shift, 0.0] for f in faces}
        kind = hall_kind(i, count)
        hw = HALL_W
        hh = hw * HALL_SIZE[1] / float(HALL_SIZE[0])
        hx0 = DOOR_W / 2.0 + 14.0
        station = B.box('Hall_' + lab, (hx0, hx0 + hw, y + 44.0, y + 44.0 + hh, FACE, FACE + 0.8), STEEL, 16.0,
                        local={'front': GUI_TEX})
        gs.set_layout(station, fr.face('front'), hall_gui(kind, idle))
        ind = B.box('Ind_' + lab, (-IND_W / 2.0, IND_W / 2.0, y + DOOR_H + 12.0, y + DOOR_H + 12.0 + IND_H,
                                   FACE, FACE + 0.8), STEEL, 16.0, local={'front': GUI_TEX})
        gs.set_layout(ind, fr.face('front'), indicator_gui(labels, labels[start]))

    # --- entities ---------------------------------------------------------------
    things_out = []
    centre_d = (CAR_D0 + CAR_D1) / 2.0
    for i, (y, lab) in enumerate(floors):
        things_out.append(_thing(PathNode, '%s_F%s' % (n, lab), fr.point(0.0, y - CAR_T / 2.0, centre_d)))
        things_out.append(_thing(Speaker, '%s_Ding_%s' % (n, lab), fr.point(0.0, y + 100.0, 24.0),
                                 sound_file='activate.wav', radius=500.0, volume=0.6))
        if surround:
            things_out.append(Prop.for_model(SURROUND, pos=fr.point(0.0, y, FACE), properties={
                'name': '%s_Surround_%s' % (n, lab), 'id': _id('%s_Surround_%s' % (n, lab)),
                'rotation': [0.0, fr.yaw, 0.0], 'no_collision': True}).to_dict())
    relay_at = fr.point(0.0, top - 20.0, d_in0 + 20.0)
    things_out.append(_thing(LogicRelay, n + '_Go', relay_at))
    things_out.append(_thing(LogicRelay, n + '_Ride', relay_at, disabled=True))
    for j, (_y, lab) in enumerate(floors):
        things_out.append(_thing(LogicRelay, '%s_Up_%s' % (n, lab), relay_at, disabled=not j > start))
        things_out.append(_thing(LogicRelay, '%s_Down_%s' % (n, lab), relay_at, disabled=not j < start))
    light_y = y0 + CAR_H - 12.0
    things_out.append(_thing(Light, n + '_Light', fr.point(0.0, light_y, centre_d), radius=240.0,
                             intensity=1.5, colour=list(CAR_LIGHT), parent_mover=n,
                             parent_offset=[0.0, light_y - (y0 - CAR_T / 2.0), 0.0]))

    # --- the wiring -------------------------------------------------------------
    by_name = {b['name']: b for b in B.out}
    by_name.update({t['properties']['name']: t for t in things_out})

    def wire(source, output, target, input_name, parameter='', delay=0.0):
        by_name[source].setdefault('io_connections', []).append(
            _conn(output, target, input_name, parameter, delay))

    car_panel = n + '_Car_Panel'
    displays = [car_panel] + ['%s_Ind_%s' % (n, lab) for lab in labels]
    doors = {lab: ['%s_Door_%s_%s' % (n, lab, s) for s in 'LR'] for lab in labels}

    def call(source, output, lab, lamp_target, lamp):
        wire(source, output, n, 'SetPathTarget', '%s_F%s' % (n, lab))
        wire(source, output, '%s_Up_%s' % (n, lab), 'Trigger')
        wire(source, output, '%s_Down_%s' % (n, lab), 'Trigger')
        wire(source, output, lamp_target, 'SetGuiParam', '%s=lit' % lamp)
        wire(source, output, n + '_Go', 'Trigger')

    # 1. The buttons: where to go, which way, the lamp, then go.
    for i, (_y, lab) in enumerate(floors):
        call(car_panel, gs.button_output('Floor%s' % lab), lab, car_panel, 'call_%s' % lab)
        hall = '%s_Hall_%s' % (n, lab)
        for key in hall_layout(hall_kind(i, count))['buttons']:
            call(hall, gs.button_output(key.capitalize()), lab, hall, 'call_%s' % key)
    # The direction relays: the displays' arrow.
    for lab in labels:
        for way in ('Up', 'Down'):
            for d in displays:
                wire('%s_%s_%s' % (n, way, lab), 'OnTrigger', d, 'SetGuiParam', 'dir=%s' % way.lower())
    # 2. Lift_Go: shut the doors, start the ride, send it in a moment.
    for lab in labels:
        for door in doors[lab]:
            wire(n + '_Go', 'OnTrigger', door, 'Close')
    wire(n + '_Go', 'OnTrigger', n + '_Ride', 'Enable')
    wire(n + '_Go', 'OnTrigger', n + '_Ride', 'Trigger', delay=DEPART_DELAY)
    # 3. Lift_Ride: off it goes, to its path target.
    wire(n + '_Ride', 'OnTrigger', n, 'MoveToPathNode')
    for lab in labels:
        for door in doors[lab]:
            wire(door, 'OnFullyClosed', n + '_Ride', 'Trigger')
            wire(door, 'OnOpen', n + '_Go', 'CancelPending')
    # 4. Arrived: open the doors, ring, say where, put the lamps out.
    for i, (_y, lab) in enumerate(floors):
        node = '%s_F%s' % (n, lab)
        for door in doors[lab]:
            wire(node, 'OnMoverArrived', door, 'Open')
        wire(node, 'OnMoverArrived', '%s_Ding_%s' % (n, lab), 'PlaySound')
        wire(node, 'OnMoverArrived', n + '_Ride', 'Disable')
        for d in displays:
            wire(node, 'OnMoverArrived', d, 'SetGuiParam', 'floor=%s' % lab)
            wire(node, 'OnMoverArrived', d, 'SetGuiParam', 'dir=idle')
        wire(node, 'OnMoverArrived', car_panel, 'SetGuiParam', 'call_%s=dark' % lab)
        for key in hall_layout(hall_kind(i, count))['buttons']:
            wire(node, 'OnMoverArrived', '%s_Hall_%s' % (n, lab), 'SetGuiParam', 'call_%s=dark' % key)
        for j, (_y2, lab2) in enumerate(floors):
            wire(node, 'OnMoverArrived', '%s_Up_%s' % (n, lab2), 'Enable' if j > i else 'Disable')
            wire(node, 'OnMoverArrived', '%s_Down_%s' % (n, lab2), 'Enable' if j < i else 'Disable')

    out.extend(things_out)
    return B.out


def office_floors(basement, ground, top):
    """The office's stops: B, 1 (the ground floor) and 2 (the top: the
    building has two storeys)."""
    return [(basement, 'B'), (ground, '1'), (top, '2')]
