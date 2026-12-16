"""The free-rotate tool on a grouped selection, as the Python editor does it.

``View2D.begin_rotate`` / ``update_rotate`` (snapped to the grid's angle
step) driving ``MainWindow.apply_rotation_to_selection`` with the pivot from
``selection_centre``: the brush ``a`` is selected in the Top view, and its
group mates (brush ``b``, the light) turn with it about the centre of the
lot; the locked mate ``c`` and the ungrouped ``d`` stay. Replays the same
three cursor positions through the same engine functions and writes the
records after each (``GEO_RUNTIME_KEYS`` dropped, as a save drops them) to
``diff/fixtures/editor_rotate/rotate.json``; ``fio-editor/tests/rotate.rs``
replays it.

Run from the repository root:
    /opt/fio-venv/bin/python fio-rs/diff/python/emit_rotate_fixture.py
"""
import copy
import json
import math
import os
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from engine import brush_geometry as bg  # noqa: E402
from editor import brush_groups, component_edit  # noqa: E402
from editor.view_2d import rotate_step_for_grid  # noqa: E402

LEVEL = {
    "brushes": [
        {"id": "a", "name": "a", "pos": [0.0, 0.0, 0.0], "size": [64.0, 32.0, 128.0], "brush_group": "G"},
        {"id": "b", "name": "b", "pos": [96.0, 0.0, 16.0], "size": [32.0, 32.0, 32.0], "brush_group": "G"},
        {"id": "c", "name": "c", "pos": [-96.0, 0.0, 0.0], "size": [32.0, 32.0, 32.0], "brush_group": "G", "lock": True},
        {"id": "d", "name": "d", "pos": [0.0, 0.0, 300.0], "size": [32.0, 32.0, 32.0]},
    ],
    "things": [{"type": "light", "pos": [40.0, 64.0, -24.0],
                "properties": {"name": "lamp", "brush_group": "G"}}],
}

# The Top view: world axes x, z; its rotate axis e_x x e_z.
A1, A2 = 0, 2
AXIS = [0.0, -1.0, 0.0]
GRID = 16
CURSOR = [(20.0, 1), (50.0, 1), (95.0, 1)]   # degrees from the start ray


class Thing:
    def __init__(self, rec):
        self.pos = list(rec['pos'])
        self.properties = dict(rec['properties'])


def main():
    brushes = copy.deepcopy(LEVEL['brushes'])
    things = [Thing(t) for t in LEVEL['things']]
    scene = brushes + things
    chosen = [brushes[0]]
    every = brush_groups.with_mates(scene, chosen)
    centre = component_edit.bounds_centre(every)
    pivot = (centre[A1], centre[A2])
    start = (pivot[0] + 100.0, pivot[1])
    start_ang = math.atan2(start[1] - pivot[1], start[0] - pivot[0])
    step = rotate_step_for_grid(GRID)
    movable = [o for o in every
               if not (o.get('lock', False) if isinstance(o, dict) else o.properties.get('lock', False))]
    applied = 0.0
    frames = []
    for deg, _ in CURSOR:
        r = math.radians(deg)
        world = (pivot[0] + 100.0 * math.cos(r), pivot[1] + 100.0 * math.sin(r))
        ang = math.atan2(world[1] - pivot[1], world[0] - pivot[0])
        total = math.degrees(ang - start_ang)
        total = round(total / step) * step
        delta = total - applied
        if abs(delta) >= 1e-6:
            for o in movable:
                if isinstance(o, dict):
                    bg.rotate_brush(o, delta, AXIS, pivot=list(centre))
                else:
                    o.pos = bg.rotate_point(list(o.pos), delta, AXIS, list(centre))
            applied = total
        frames.append({
            'world': list(world), 'applied': applied,
            'brushes': [{k: v for k, v in b.items() if k not in bg.GEO_RUNTIME_KEYS} for b in brushes],
            'things': [t.pos for t in things],
        })
    out = {'level': LEVEL, 'start': list(start), 'centre': centre, 'frames': frames}
    path = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'editor_rotate', 'rotate.json')
    with open(path, 'w') as f:
        json.dump(out, f, indent=1)
    print(path)


if __name__ == '__main__':
    main()
