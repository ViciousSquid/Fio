"""Emit editor-operation fixtures for fio-editor's differential tests.

Drives the real Python editor -- an offscreen ``MainWindow`` (the repository
``main_window`` fixture) -- through scripted gestures: synthesised mouse
presses / moves / releases in the 2D views, arrow-key nudges, Delete, clone,
copy / paste, the 2D "add" context menu, undo and redo. After every step
the saved level (``EditorState.get_level_data()``) and the selection are
recorded. ``crates/fio-editor/tests/editor_fixtures.rs`` replays the same
steps on ``fio_editor::Editor`` and compares both, exactly.

Run from the Python Fio repository root:

    QT_QPA_PLATFORM=offscreen python -m pytest fio-rs/diff/python/test_emit_editor_fixtures.py -q

Writes ``fio-rs/diff/fixtures/editor/<scenario>.json``::

    {"map": "maps/X.json", "steps": [
        {"op": {...}, "level": {...}, "crc": n, "counts": [brushes, things],
         "selection": [["brush", 3], ...]}, ...]}

``crc`` is the CRC-32 of the normalised level as compact JSON text
(``json.dumps(level, separators=(',', ':'))``, which ``fio_json`` writes
byte for byte). ``level`` itself is kept only for maps under
:data:`FULL_LEVEL_LIMIT` bytes, so a large map's fixture stays small.

A scenario marked ``near`` re-cuts brushes: its levels are compared by value,
numbers to 1e-9 (the plane solver's last bits, and a brush Python only rewrote
-- key order, ``128`` as ``128.0`` -- where Rust leaves it alone).

Step 0 is the load itself (``{"op": "load"}``).

Normalisation (applied here, and identically by the Rust test):

* ``uuid.uuid4`` is patched to issue ``00000000-0000-4000-8000-<n:012>``
  (``fio_entities::naming::SequentialIds``' format). Python gives a drawn
  brush its id lazily (at the next checkpoint or save), Rust when it is
  drawn, so the two issue the same ids in a different order: every issued id
  is renamed ``#k`` by its first appearance in the compact level text.
* ``created`` (the save timestamp) is dropped.
* ``_flash_until`` (a 0.5 s highlight timestamp the Python leaves on cloned
  and pasted brushes) is dropped: it is UI state, and Python only leaks it
  into a save made within half a second.

Screen rounding: a gesture's world points go through ``world_to_screen`` and
``toPoint()`` as a mouse event would; the world points the view then sees
(``screen_to_world`` of that pixel) are what the fixture records, so the
Rust replay is given exactly what the Python handled.
"""

import json
import os
import re
import uuid
import zlib

import pytest

pytest.importorskip("PyQt5")

from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt          # noqa: E402
from PyQt5.QtGui import QContextMenuEvent, QKeyEvent, QMouseEvent  # noqa: E402
from PyQt5.QtWidgets import QMenu                              # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'editor'))

pytestmark = pytest.mark.qt

#: A level larger than this (compact JSON) is recorded by its CRC only.
FULL_LEVEL_LIMIT = 1 << 18

ID_PREFIX = '00000000-0000-4000-8000-'
ID_RE = re.compile(re.escape(ID_PREFIX) + r'\d{12}')

#: Menu label of each placeable class (View2D.contextMenuEvent).
MENU_LABEL = {
    'Light': 'Light', 'Effect': 'Effect', 'PlayerStart': 'PlayerStart',
    'Prop': 'Prop', 'Monster': 'Monster', 'Speaker': 'Speaker',
    'LogicSpawner': 'Spawner', 'LevelChanger': 'LevelChanger',
    'ReflectionProbe': 'Reflection Probe', 'Shake': 'Shaker',
    'LogicRelay': 'LogicRelay', 'LogicTimer': 'LogicTimer',
    'LogicGate': 'LogicGate', 'LogicCommand': 'LogicCommand',
    'LogicState': 'State Store', 'LogicCamera': '_Camera',
    'PathNode': 'PathNode', 'Portal': 'Portal (single)',
    'PropPhysics': 'Prop Physics', 'PortalPair': 'Portal Pair (linked)',
}

# Each scenario: a map and a list of steps. World points are in the view's
# two axes (top: x, z; front: x, y; side: z, y).
SCENARIOS = {
    'draw_and_undo': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-600, -600], 'b': [-470, -530]},
            {'op': 'draw', 'view': 'front', 'a': [600, 300], 'b': [700, 420]},
            {'op': 'draw', 'view': 'side', 'a': [-900, 500], 'b': [-860, 640]},
            {'op': 'draw', 'view': 'top', 'a': [900, 900], 'b': [905, 990]},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'grid', 'size': 64},
            {'op': 'draw', 'view': 'top', 'a': [1000, 1000], 'b': [1300, 1100]},
        ],
    },
    'drag_nudge': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -544]},
            {'op': 'tool', 'mode': 'select'},
            {'op': 'drag', 'view': 'top', 'from': [-550, -580],
             'path': [[-540, -575], [-500, -560], [-430, -520]]},
            {'op': 'nudge', 'view': 'top', 'key': 'right', 'shift': False},
            {'op': 'nudge', 'view': 'front', 'key': 'up', 'shift': True},
            {'op': 'nudge', 'view': 'side', 'key': 'left', 'shift': False},
            {'op': 'grid', 'size': 8},
            {'op': 'nudge', 'view': 'top', 'key': 'down', 'shift': False},
            {'op': 'undo'},
            {'op': 'drag', 'view': 'front', 'from': [-470, 0],
             'path': [[-450, 30], [-401, 77]]},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'redo'},
        ],
    },
    'clone_copy_paste_delete': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 0], ['brush', 2], ['thing', 0]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'clone', 'view': 'side'},
            {'op': 'select', 'objects': [['brush', 1]]},
            {'op': 'clone', 'view': 'front'},
            {'op': 'copy'},
            {'op': 'paste'},
            {'op': 'paste'},
            {'op': 'select', 'objects': [['brush', 3], ['thing', 1], ['brush', 0]]},
            {'op': 'delete'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'undo'},
            {'op': 'undo'},
        ],
    },
    'place_entities': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'place', 'class': 'Light', 'view': 'top', 'at': [-700, -700]},
            {'op': 'place', 'class': 'LogicRelay', 'view': 'front', 'at': [-700, 300]},
            {'op': 'place', 'class': 'PlayerStart', 'view': 'side', 'at': [-700, 400]},
            {'op': 'place', 'class': 'Monster', 'view': 'top', 'at': [-850, -700]},
            {'op': 'place', 'class': 'LogicGate', 'view': 'top', 'at': [-1000, -700]},
            {'op': 'place', 'class': 'LogicState', 'view': 'top', 'at': [-1150, -700]},
            {'op': 'place', 'class': 'Portal', 'view': 'top', 'at': [-1300, -700]},
            {'op': 'place', 'class': 'LevelChanger', 'view': 'top', 'at': [-1500, -700]},
            {'op': 'place', 'class': 'PathNode', 'view': 'front', 'at': [-1650, 20]},
            {'op': 'place', 'class': 'Light', 'view': 'top', 'at': [-1800, -700]},
            {'op': 'undo'},
            {'op': 'place', 'class': 'Speaker', 'view': 'top', 'at': [-1950, -700]},
            {'op': 'select', 'objects': [['thing', 3]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'select', 'objects': [['thing', 0]]},
            {'op': 'delete'},
        ],
    },
    'selection_gestures': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'tool', 'mode': 'select'},
            {'op': 'click', 'view': 'top', 'at': [-320, -272]},
            {'op': 'click', 'view': 'top', 'at': [140, -240], 'shift': True},
            {'op': 'click', 'view': 'top', 'at': [-320, -272], 'shift': True},
            {'op': 'click', 'view': 'top', 'at': [-700, -700]},
            {'op': 'marquee', 'view': 'top', 'a': [-700, -700], 'b': [-200, -100]},
            {'op': 'marquee', 'view': 'front', 'a': [-700, -200], 'b': [700, 150], 'alt': True},
            {'op': 'click', 'view': 'top', 'at': [-320, -272], 'alt': True},
            {'op': 'click', 'view': 'top', 'at': [-320, -272], 'alt': True},
            {'op': 'click', 'view': 'side', 'at': [-160, 40]},
            {'op': 'delete'},
            {'op': 'marquee', 'view': 'top', 'a': [-900, -900], 'b': [-899, -899]},
            {'op': 'undo'},
        ],
    },
    'primary_start_sky': {
        # Deleting the primary PlayerStart promotes another; the sky follows.
        'map': 'maps/conference_room.json',
        'ops': [
            {'op': 'place', 'class': 'PlayerStart', 'view': 'top', 'at': [-2000, -2000]},
            {'op': 'select', 'objects': [['thing', 0]]},
            {'op': 'delete'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'select', 'objects': [['thing', 38]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'nudge', 'view': 'top', 'key': 'up', 'shift': False},
        ],
    },
    'place_in_solid': {
        # Placed inside the floor: pushed clear (editor/placement.py).
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'place', 'class': 'Light', 'view': 'front', 'at': [0, -10]},
            {'op': 'place', 'class': 'PlayerStart', 'view': 'front', 'at': [64, -16]},
            {'op': 'place', 'class': 'LogicTimer', 'view': 'side', 'at': [-32, -8]},
        ],
    },
    'hide_unhide': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 0], ['thing', 0]]},
            {'op': 'hide'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'select', 'objects': [['brush', 2]]},
            {'op': 'hide'},
            {'op': 'hide'},
            {'op': 'unhide'},
            {'op': 'unhide'},
            {'op': 'undo'},
        ],
    },
    'area_select': {
        # Radiant's area selections from one region brush.
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 0]]},
            {'op': 'area', 'kind': 'touching', 'view': 'top'},
            {'op': 'select', 'objects': [['brush', 0]]},
            {'op': 'area', 'kind': 'inside', 'view': 'top'},
            {'op': 'undo'},
            {'op': 'select', 'objects': [['brush', 1]]},
            {'op': 'area', 'kind': 'partial_tall', 'view': 'top'},
            {'op': 'undo'},
            {'op': 'select', 'objects': [['brush', 1]]},
            {'op': 'area', 'kind': 'complete_tall', 'view': 'front'},
            {'op': 'undo'},
            {'op': 'select', 'objects': [['brush', 2]]},
            {'op': 'area', 'kind': 'partial_tall', 'view': 'side'},
            {'op': 'select', 'objects': [['brush', 0], ['brush', 1]]},
            {'op': 'area', 'kind': 'inside', 'view': 'top'},
        ],
    },
    'locked_2d': {
        # [Display] locked_not_selectable_2d: every brush here is locked.
        'map': 'maps/conference_room.json',
        'ops': [
            {'op': 'click', 'view': 'top', 'at': [-50, -425]},
            # On a light volume's outline (its box, not its icon).
            {'op': 'click', 'view': 'top', 'at': [-290, -962]},
            # Inside that box, away from its outline: the brush under it.
            {'op': 'click', 'view': 'top', 'at': [-380, -900]},
            # Its light source.
            {'op': 'click', 'view': 'front', 'at': [-380, 116]},
            {'op': 'marquee', 'view': 'top', 'a': [-700, -1100], 'b': [100, -400]},
            {'op': 'locked', 'on': True},
            {'op': 'click', 'view': 'top', 'at': [-50, -425]},
            {'op': 'marquee', 'view': 'top', 'a': [-700, -1100], 'b': [100, -400]},
            {'op': 'select', 'objects': [['brush', 29]]},
            {'op': 'area', 'kind': 'touching', 'view': 'top'},
            {'op': 'locked', 'on': False},
            {'op': 'select', 'objects': [['brush', 29]]},
            {'op': 'area', 'kind': 'touching', 'view': 'top'},
        ],
    },
    'resize_brush': {
        # The lone selected brush's white squares, each view, and past the
        # smallest size.
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -544]},
            {'op': 'gesture', 'view': 'top', 'from': [-480, -576], 'path': [[-440, -570], [-400, -560]]},
            {'op': 'gesture', 'view': 'top', 'from': [-608, -608], 'path': [[-700, -650]]},
            {'op': 'gesture', 'view': 'front', 'from': [-552, 64], 'path': [[-552, 133]]},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'gesture', 'view': 'side', 'from': [-544, 0], 'path': [[-530, 40]]},
        ],
    },
    'component_edit': {
        'map': 'maps/Simple_Map_Test.json',
        'near': True,
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -480]},
            {'op': 'cmode', 'mode': 'vertex'},
            {'op': 'gesture', 'view': 'top', 'from': [-480, -480], 'path': [[-448, -448]]},
            {'op': 'undo'},
            {'op': 'gesture', 'view': 'top', 'from': [-544, -608], 'path': [[-544, -640]], 'ctrl': True},
            {'op': 'cmode', 'mode': 'edge'},
            {'op': 'gesture', 'view': 'top', 'from': [-608, -480], 'path': [[-640, -480]]},
            {'op': 'cmode', 'mode': 'face'},
            {'op': 'gesture', 'view': 'top', 'from': [-480, -544], 'path': [[-416, -544]]},
            {'op': 'cmode', 'mode': 'object'},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'undo'},
        ],
    },
    'delete_corner': {
        'map': 'maps/Simple_Map_Test.json',
        'near': True,
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -480]},
            {'op': 'cmode', 'mode': 'vertex'},
            {'op': 'gesture', 'view': 'top', 'from': [-480, -480], 'path': [[-480, -480]]},
            {'op': 'delete'},
            {'op': 'undo'},
        ],
    },
    'clip_and_split': {
        'map': 'maps/Simple_Map_Test.json',
        'near': True,
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -480]},
            {'op': 'clip', 'view': 'top', 'a': [-608, -608], 'b': [-480, -480], 'keep': [-600, -500]},
            {'op': 'undo'},
            {'op': 'clip', 'view': 'top', 'a': [-544, -640], 'b': [-544, -400], 'keep': [-500, -500]},
            {'op': 'clip', 'view': 'front', 'a': [-700, 32], 'b': [-400, 32], 'keep': [-500, 50], 'split': True},
            {'op': 'undo'},
        ],
    },
    'conversions': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'draw', 'view': 'top', 'a': [-608, -608], 'b': [-480, -480]},
            {'op': 'tool', 'mode': 'select'},
            {'op': 'gravity', 'brushes': [9, 1]},
            {'op': 'gravity', 'brushes': [9, 1]},
            {'op': 'undo'},
            {'op': 'gravity', 'brushes': [9, 2]},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'light_volume', 'brush': 9},
            {'op': 'gesture', 'view': 'top', 'from': [-480, -544], 'path': [[-448, -544]]},
            {'op': 'gesture', 'view': 'top', 'from': [-544, -544], 'path': [[-560, -560]]},
            {'op': 'undo'},
            {'op': 'draw', 'view': 'top', 'a': [-1200, -1200], 'b': [1200, 1200]},
            {'op': 'inside', 'view': 'top', 'brush': 9},
            {'op': 'undo'},
            {'op': 'inside', 'view': 'front', 'brush': 9},
        ],
    },
    'place_pair_and_physics': {
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'place', 'class': 'PropPhysics', 'view': 'top', 'at': [-700, -700]},
            {'op': 'place', 'class': 'PortalPair', 'view': 'top', 'at': [-1300, -700]},
            {'op': 'place', 'class': 'PortalPair', 'view': 'front', 'at': [-1300, 300]},
        ],
    },
    'link_entities': {
        # Ctrl+K: a use button to a light, a relay to a brush, nodes, portals.
        'map': 'maps/Simple_Map_Test.json',
        'ops': [
            {'op': 'place', 'class': 'LogicRelay', 'view': 'top', 'at': [-700, -700]},
            {'op': 'place', 'class': 'Light', 'view': 'top', 'at': [-800, -700]},
            {'op': 'place', 'class': 'PathNode', 'view': 'top', 'at': [-900, -700]},
            {'op': 'place', 'class': 'PathNode', 'view': 'top', 'at': [-1000, -700]},
            {'op': 'place', 'class': 'Portal', 'view': 'top', 'at': [-1100, -700]},
            {'op': 'place', 'class': 'Portal', 'view': 'top', 'at': [-1500, -700]},
            {'op': 'place', 'class': 'Monster', 'view': 'top', 'at': [-1700, -700]},
            {'op': 'link', 'from': ['thing', -7], 'to': ['thing', -6]},
            {'op': 'link', 'from': ['thing', -7], 'to': ['thing', -6]},
            {'op': 'link', 'from': ['thing', -7], 'to': ['brush', 0]},
            {'op': 'link', 'from': ['brush', 1], 'to': ['thing', -6]},
            {'op': 'link', 'from': ['thing', -5], 'to': ['thing', -4]},
            {'op': 'link', 'from': ['thing', -3], 'to': ['thing', -2]},
            {'op': 'link', 'from': ['thing', -1], 'to': ['thing', -5]},
            {'op': 'undo'},
            {'op': 'undo'},
        ],
    },
    # UUIDs and I/O (diff/maps/io_identity.json: connections by id, by name,
    # to a group and a visgroup, to themselves; shared, missing and empty ids;
    # hand-written connection records; an old Model wired by its old inputs;
    # an unknown type). A clone keeps its connections as they are, a pasted
    # copy has none, and nothing else's connections follow either.
    'io_copies': {
        'map': 'fio-rs/diff/maps/io_identity.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 0], ['brush', 1], ['thing', 1], ['thing', 2]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'clone', 'view': 'top'},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'select', 'objects': [['brush', 1], ['brush', 2], ['brush', 6], ['thing', 1],
                                         ['thing', 9], ['thing', 12]]},
            {'op': 'copy'},
            {'op': 'paste'},
            {'op': 'nudge', 'view': 'top', 'key': 'up', 'shift': False},
            {'op': 'paste'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'clone', 'view': 'front'},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'undo'},
            {'op': 'undo'},
        ],
    },
    'io_edits': {
        # What moving, hiding, deleting and undoing do to ids, groups and the
        # connections that point at what went.
        'map': 'fio-rs/diff/maps/io_identity.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 3], ['brush', 4], ['brush', 5]]},
            {'op': 'nudge', 'view': 'top', 'key': 'left', 'shift': False},
            {'op': 'select', 'objects': [['brush', 4]]},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'select', 'objects': [['brush', 0], ['thing', 1], ['thing', 5]]},
            {'op': 'delete'},
            {'op': 'undo'},
            {'op': 'redo'},
            {'op': 'undo'},
            {'op': 'select', 'objects': [['brush', 7], ['thing', 12]]},
            {'op': 'delete'},
            {'op': 'undo'},
            {'op': 'select', 'objects': [['brush', 1]]},
            {'op': 'hide'},
            {'op': 'unhide'},
            {'op': 'select', 'objects': [['thing', 6], ['thing', 7]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'select', 'objects': [['thing', 8]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'delete'},
            # A copy of an unknown entity has its own id in its record. (Not
            # by paste: Python's pasted one is saved with the original's.)
            {'op': 'select', 'objects': [['thing', 11]]},
            {'op': 'clone', 'view': 'top'},
        ],
    },
    'office_floor_edit': {
        # The largest shipped map without world streaming (BigWorld maps edit
        # a resident window of the world in Python; not modelled yet).
        'map': 'maps/Office_Floor.json',
        'ops': [
            {'op': 'select', 'objects': [['brush', 10], ['brush', 11], ['thing', 5]]},
            {'op': 'clone', 'view': 'top'},
            {'op': 'nudge', 'view': 'top', 'key': 'left', 'shift': True},
            {'op': 'delete'},
            {'op': 'undo'},
            {'op': 'undo'},
        ],
    },
}


class SequentialUuid:
    def __init__(self):
        self.n = 0

    def __call__(self):
        self.n += 1
        return uuid.UUID(ID_PREFIX + '%012d' % self.n)


def normalise(level):
    """The level as compared: ids renamed by first appearance, no
    ``created``, no ``_flash_until``."""
    level = dict(level)
    level.pop('created', None)
    for b in level.get('brushes') or []:
        b.pop('_flash_until', None)
    text = json.dumps(level, separators=(',', ':'))
    names = {}

    def rename(m):
        return names.setdefault(m.group(0), '#%d' % (len(names) + 1))

    return json.loads(ID_RE.sub(rename, text))


def selection(mw):
    st = mw.state
    out = []
    for obj in st.selected_objects:
        if isinstance(obj, dict):
            out.append(['brush', next(i for i, b in enumerate(st.brushes) if b is obj)])
        else:
            out.append(['thing', next(i for i, t in enumerate(st.things) if t is obj)])
    return out


def view_of(mw, name):
    return {'top': mw.view_top, 'front': mw.view_front, 'side': mw.view_side}[name]


def seen(view, p):
    """The pixel a world point lands on, and the world point read back."""
    screen = view.world_to_screen(QPointF(*p)).toPoint()
    w = view.screen_to_world(QPointF(screen))
    return screen, [w.x(), w.y()]


def modifiers(op):
    mods = Qt.NoModifier
    if op.get('shift'):
        mods |= Qt.ShiftModifier
    if op.get('alt'):
        mods |= Qt.AltModifier
    if op.get('ctrl'):
        mods |= Qt.ControlModifier
    return mods


def mouse(view, kind, screen, buttons=Qt.LeftButton, mods=Qt.NoModifier):
    if kind == 'press':
        view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, QPointF(screen),
                                         Qt.LeftButton, Qt.LeftButton, mods))
    elif kind == 'move':
        view.mouseMoveEvent(QMouseEvent(QEvent.MouseMove, QPointF(screen),
                                        Qt.NoButton, buttons, mods))
    else:
        view.mouseReleaseEvent(QMouseEvent(QEvent.MouseButtonRelease, QPointF(screen),
                                           Qt.LeftButton, Qt.NoButton, mods))


def find_action(menu, label):
    for action in menu.actions():
        if action.menu() is not None:
            found = find_action(action.menu(), label)
            if found is not None:
                return found
        elif action.text() == label:
            return action
    return None


def run_op(mw, op, monkeypatch):
    """Perform one step; returns the op as recorded (world points as seen)."""
    rec = dict(op)
    kind = op['op']
    if kind == 'draw':
        view = view_of(mw, op['view'])
        mw.set_tool_mode('brush')
        sa, wa = seen(view, op['a'])
        sb, wb = seen(view, op['b'])
        mouse(view, 'press', sa)
        mouse(view, 'move', sb)
        mouse(view, 'release', sb)
        rec['a'], rec['b'] = wa, wb
    elif kind == 'tool':
        mw.set_tool_mode(op['mode'])
    elif kind == 'click':
        # Press and release on the same pixel with the Select tool.
        view = view_of(mw, op['view'])
        mw.set_tool_mode('select')
        sa, wa = seen(view, op['at'])
        mouse(view, 'press', sa, mods=modifiers(op))
        mouse(view, 'release', sa, mods=modifiers(op))
        rec['at'] = wa
    elif kind == 'marquee':
        view = view_of(mw, op['view'])
        mw.set_tool_mode('select')
        sa, wa = seen(view, op['a'])
        sb, wb = seen(view, op['b'])
        mouse(view, 'press', sa)
        mouse(view, 'move', sb)
        mouse(view, 'release', sb, mods=modifiers(op))
        rec['a'], rec['b'] = wa, wb
    elif kind == 'drag':
        view = view_of(mw, op['view'])
        mw.set_tool_mode('select')
        s0, w0 = seen(view, op['from'])
        mouse(view, 'press', s0)
        path = []
        last = s0
        for p in op['path']:
            s, w = seen(view, p)
            mouse(view, 'move', s)
            path.append(w)
            last = s
        mouse(view, 'release', last)
        rec['from'], rec['path'] = w0, path
    elif kind == 'gesture':
        # A drag with the modes left as they are (handles, components).
        view = view_of(mw, op['view'])
        s0, w0 = seen(view, op['from'])
        mouse(view, 'press', s0, mods=modifiers(op))
        path = []
        last = s0
        for p in op['path']:
            last, w = seen(view, p)
            mouse(view, 'move', last, mods=modifiers(op))
            path.append(w)
        mouse(view, 'release', last, mods=modifiers(op))
        rec['from'], rec['path'] = w0, path
    elif kind == 'cmode':
        mw.set_component_mode(op['mode'])
    elif kind == 'clip':
        view = view_of(mw, op['view'])
        mw.set_clip_mode(True)
        for k in ('a', 'b'):
            s, rec[k] = seen(view, op[k])
            mouse(view, 'press', s)
            mouse(view, 'release', s)
        s, rec['keep'] = seen(view, op['keep'])
        mouse(view, 'move', s, buttons=Qt.NoButton)
        view.apply_clip(split=bool(op.get('split')))
        mw.set_clip_mode(False)
    elif kind == 'gravity':
        view_of(mw, 'top').set_brush_gravity_volume([mw.state.brushes[i] for i in op['brushes']])
    elif kind == 'light_volume':
        view_of(mw, 'top').create_light_volume_from_brush(mw.state.brushes[op['brush']])
    elif kind == 'inside':
        view_of(mw, op['view']).select_brushes_inside(mw.state.brushes[op['brush']])
    elif kind == 'link':
        from editor.entity_linking import connect_entities
        st = mw.state
        a, b = ((st.brushes if k == 'brush' else st.things) for k, _ in (op['from'], op['to']))
        rec['from'] = [op['from'][0], op['from'][1] % len(a)]
        rec['to'] = [op['to'][0], op['to'][1] % len(b)]
        try:
            connect_entities(mw, a[rec['from'][1]], b[rec['to'][1]])
        except ValueError:
            pass    # refused: a toast in the editor
    elif kind == 'nudge':
        view = view_of(mw, op['view'])
        key = {'up': Qt.Key_Up, 'down': Qt.Key_Down, 'left': Qt.Key_Left,
               'right': Qt.Key_Right}[op['key']]
        mods = Qt.ShiftModifier if op.get('shift') else Qt.NoModifier
        view.keyPressEvent(QKeyEvent(QEvent.KeyPress, key, mods))
        view._end_nudge_burst()
    elif kind == 'select':
        st = mw.state
        objs = [st.brushes[i] if k == 'brush' else st.things[i] for k, i in op['objects']]
        mw.set_selected_objects(objs)
    elif kind == 'clone':
        mw.right_tabs.setCurrentWidget(view_of(mw, op['view']))
        mw.clone_selected_object()
        mw.finish_clone_placement()
    elif kind == 'copy':
        mw.copy_selection()
    elif kind == 'paste':
        mw.paste_selection()
    elif kind == 'delete':
        mw.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_Delete, Qt.NoModifier))
    elif kind == 'place':
        view = view_of(mw, op['view'])
        screen, w = seen(view, op['at'])
        label = MENU_LABEL[op['class']]
        chosen = {}

        def exec_(menu, *args, **kwargs):
            chosen['action'] = find_action(menu, label)
            return chosen['action']

        monkeypatch.setattr(QMenu, 'exec_', exec_)
        monkeypatch.setattr(QMenu, 'exec', exec_)
        view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, screen,
                                                view.mapToGlobal(screen)))
        assert chosen.get('action') is not None, 'no menu entry %r' % label
        # The click must be on empty space (the "add" menu); recorded snapped
        # the same way the view snaps it.
        snapped = view.snap_to_grid(QPointF(*w))
        rec['at'] = [snapped.x(), snapped.y()]
    elif kind == 'hide':
        mw.hide_selected_brush()
    elif kind == 'unhide':
        mw.unhide_all_brushes()
    elif kind == 'locked':
        if not mw.config.has_section('Display'):
            mw.config.add_section('Display')
        mw.config.set('Display', 'locked_not_selectable_2d', str(bool(op['on'])))
    elif kind == 'area':
        mw.right_tabs.setCurrentWidget(view_of(mw, op['view']))
        {'touching': mw.select_touching, 'inside': mw.select_inside,
         'partial_tall': mw.select_partial_tall,
         'complete_tall': mw.select_complete_tall}[op['kind']]()
    elif kind == 'undo':
        mw.undo()
    elif kind == 'redo':
        mw.redo()
    elif kind == 'grid':
        mw.set_grid_size(op['size'])
    else:
        raise ValueError(kind)
    return rec


@pytest.mark.parametrize('name', sorted(SCENARIOS))
def test_emit(name, main_window, monkeypatch):
    scenario = SCENARIOS[name]
    monkeypatch.setattr(uuid, 'uuid4', SequentialUuid())
    mw = main_window
    mw.load_level_file(os.path.join(REPO, scenario['map']))
    for view in (mw.view_top, mw.view_front, mw.view_side):
        view.zoom_factor = 1.0
        view.pan_offset = QPointF(0.0, 0.0)
        view.resize(1600, 1200)
    mw.set_grid_size(16)
    def step(op):
        level = normalise(mw.state.get_level_data())
        text = json.dumps(level, separators=(',', ':'))
        out = {'op': op, 'crc': zlib.crc32(text.encode('utf-8')),
               'counts': [len(level.get('brushes') or []), len(level.get('things') or [])],
               'selection': selection(mw)}
        if len(text) < FULL_LEVEL_LIMIT:
            out['level'] = level
        return out

    steps = [step({'op': 'load'})]
    for op in scenario['ops']:
        rec = run_op(mw, op, monkeypatch)
        steps.append(step(rec))
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name + '.json'), 'w', encoding='utf-8') as f:
        json.dump(dict({'near': True} if scenario.get('near') else {},
                       map=scenario['map'], steps=steps), f, separators=(',', ':'))
