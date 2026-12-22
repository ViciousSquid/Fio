"""Fixtures for the editor's curve commands (fio-editor/src/curves.rs and
curve_bend.rs): ``editor.curve_commands.CurveCommands`` on a stand-in for
MainWindow, run through sequences of commands; after each one the toast, the
number of undo steps, the brushes and (while bending) the bend.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python3 fio-rs/diff/python/emit_curve_command_fixtures.py
"""
import json
import os
import sys
from types import SimpleNamespace

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor import curve_commands  # noqa: E402
from editor.curve_commands import CurveCommands  # noqa: E402
from engine import patch_geometry as pg  # noqa: E402

# The Cap dialog: its first entry, OK.
curve_commands.QInputDialog = SimpleNamespace(getItem=lambda _s, _t, _l, items, *_a: (items[0], True))

KEEP = ('pos', 'size', 'name', 'brush_group', 'tint', 'colour')


class State:
    def __init__(self):
        self.brushes, self.selected_objects, self.things = [], [], []
        self.steps = 0

    def mark_world_changed(self, *_a):
        pass

    def discard_last_checkpoint(self):
        self.steps -= 1


class Editor(CurveCommands):
    def __init__(self):
        self.state = State()
        self.toast = None
        self.view = SimpleNamespace(grid_size=16, _rotate_axis_vec=lambda: self.axis)
        self.axis = [0.0, 0.0, 1.0]
        self.view_3d = SimpleNamespace(
            grid_size=16, setFocus=lambda: None,
            tips=SimpleNamespace(reopen=lambda _n: None, is_closed=lambda _n: False))
        self.components = SimpleNamespace(invalidate=lambda: None)
        self.scene_hierarchy = SimpleNamespace(refresh_list=lambda: None)

    def show_toast(self, text, is_error=False):
        self.toast = [text, bool(is_error)]

    def save_state(self):
        self.state.steps += 1

    def _selected_brushes(self):
        return [o for o in self.state.selected_objects if isinstance(o, dict)]

    def primary_selection(self):
        return self.state.selected_objects[0] if self.state.selected_objects else None

    def set_selected_objects(self, objs):
        self.state.selected_objects = list(objs)

    def placement_position(self):
        return [32.0, 0.0, -64.0]

    def mark_as_modified(self):
        pass

    update_views = activateWindow = _install_bend_keys = _remove_bend_keys = mark_as_modified

    def open_curves_panel(self):
        return SimpleNamespace(show_bend=lambda: None)

    def _bend_view(self):
        return self.view


def vec(v):
    return [float(x) for x in v]


def brush(b):
    out = {k: b[k] for k in KEEP if k in b}
    if pg.is_curve(b):
        out['patch'] = {k: b['patch'][k] for k in
                        ('width', 'height', 'points', 'subdivisions', 'solid', 'inverted',
                         'cap_texture', 'preset') if k in b['patch']}
        out['texture'] = pg.material_texture(b)
    return out


def bend(ed):
    b = ed.bend_settings()
    if b is None:
        return None
    out = {'axis': [abs(x) for x in b['axis']].index(1.0), 'pos': float(b['pos']),
           'side': float(b['side']), 'steps': float(b['steps']), 'radius': float(b['radius']),
           'angle': float(b['angle']), 'gizmos': []}
    for axis in ((1, 0, 0), (0, 1, 0), (0, 0, 1)):
        g = ed.bend_gizmo(axis)
        out['gizmos'].append(None if g is None else {
            'active': bool(g['active']), 'centre': vec(g['centre']), 'handle': vec(g['handle']),
            'reach': float(g['reach']), 'angle': float(g['angle'])})
    return out


def run(ed, op):
    kind, args = op[0], op[1:]
    if kind == 'select':
        ed.set_selected_objects([ed.state.brushes[i] for i in args])
        ed.check_bend()
    elif kind == 'create':
        ed.create_curve(args[0], width=args[1], height=args[2])
    elif kind == 'resize':
        ed.resize_selected_curves(rows=args[0], cols=args[1], at=args[2])
    elif kind == 'transpose':
        ed.transpose_selected_curves()
    elif kind == 'redisperse':
        ed.redisperse_selected_curves(args[0])
    elif kind == 'space':
        ed.space_selected_curves_evenly(args[0])
    elif kind == 'invert':
        ed.invert_selected_curves()
    elif kind == 'cap_texture':
        ed.toggle_cap_texture()
    elif kind == 'cap':
        ed.cap_selected_curve(args[0])
    elif kind == 'thicken':
        ed.thicken_selected_curve(args[0], args[1], args[2])
    elif kind == 'collision':
        ed.set_curves_collision(ed.selected_curves(), args[0])
    elif kind == 'group':
        ed.state.brushes[args[0]]['brush_group'] = args[1]
    elif kind == 'bend':
        ed.axis = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]][args[0]]
        ed.begin_bend()
    elif kind == 'set':
        s = dict(args[0])
        if 'axis' in s:
            s['axis'] = [float(i == s['axis']) for i in range(3)]
        ed.set_bend(**s)
    elif kind == 'turn':
        ed.set_bend(angle=ed._bend['angle'] + args[0])
    elif kind == 'other_side':
        ed.set_bend(side=-ed._bend['side'])
    elif kind == 'bend_size':
        ed.bend_resize(args[0])
    elif kind == 'grid':
        ed.view.grid_size = args[0]
        ed.bend_grid_changed(args[0])
    elif kind == 'press':
        part, off = args
        g = ed.bend_gizmo()
        at = g['centre'] + (g['handle'] * g['reach'] if part == 'angle' else 0.0)
        ed.begin_bend_drag(part, at)
        ed._pressed = at
        ed.update_bend_drag(at + [o * float(1 - abs(a)) for o, a in zip(off, g['axis'])], args[1] is None)
    elif kind == 'drag':
        g = ed.bend_gizmo()
        ed.update_bend_drag(ed._pressed + [o * float(1 - abs(a)) for o, a in zip(args[0], g['axis'])],
                            args[1])
    elif kind == 'release':
        ed.end_bend_drag()
    elif kind == 'end':
        ed.end_bend(apply=args[0])
    else:
        raise ValueError(kind)


BOX = {'pos': [40.0, 64.0, -24.0], 'size': [96.0, 192.0, 128.0], 'id': 'b0', 'name': 'post',
       'tint': [1.0, 0.5, 0.25],
       'textures': {k: 'brick.png' for k in ('north', 'south', 'east', 'west', 'top', 'down')}}

KINDS = ('cylinder', 'bevel', 'mesh', 'cone', 'sphere', 'dome', 'arch', 'square_cylinder',
         'endcap')


def sequences():
    for kind in KINDS:
        yield [['create', kind, 3, 3]]
        yield [['box'], ['select', 0], ['create', kind, 5, 3]]
        make = ['create', kind, 3, 3]
        yield [make, ['resize', 0, 1, None], ['resize', 1, 0, 0], ['space', 'columns'],
               ['space', 'rows'], ['transpose'], ['redisperse', 'rows'],
               ['redisperse', 'intermediate_columns'], ['resize', -1, -1, 0]]
        yield [make, ['invert'], ['cap_texture'], ['cap_texture'], ['collision', True],
               ['collision', False]]
        for cap in ('bevel', 'endcap'):
            yield [make, ['cap', cap], ['select', 0], ['cap', cap]]
        yield [make, ['cap', None]]
        yield [make, ['thicken', 8.0, True, True], ['cap', None]]
        yield [make, ['group', 0, 'mine'], ['thicken', -12.5, False, True]]
        yield [make, ['thicken', 4.0, True, False]]
        for view in range(3):
            yield [make, ['bend', view], ['turn', 5.0], ['turn', 85.0], ['other_side'],
                   ['bend_size', 1], ['bend_size', 2], ['grid', 32], ['set', {'pos': 20.0}],
                   ['set', {'axis': 0}], ['set', {'axis': 1}], ['set', {'axis': 2}],
                   ['set', {'angle': -400.0}], ['bend_size', -4], ['end', True]]
            yield [make, ['bend', view], ['turn', 30.0], ['end', False]]
            yield [make, ['bend', view], ['end', True]]
            yield [make, make, ['select', 0], ['bend', view], ['turn', 45.0], ['select', 1],
                   ['select', 0, 1], ['bend', view], ['invert']]
            yield [make, ['bend', view], ['set', {'radius': 40.0}],
                   ['press', 'angle', [3.0, 5.0, 2.0]], ['drag', [40.0, 30.0, 25.0], False],
                   ['drag', [70.0, -40.0, 33.0], True], ['release'],
                   ['press', 'slide', [1.0, 0.0, 0.0]], ['drag', [33.0, 21.0, -17.0], False],
                   ['drag', [-90.0, -120.0, 140.0], False], ['release'], ['end', True]]
    yield [['invert'], ['cap', None], ['resize', 1, 0, None], ['thicken', 8.0, True, True],
           ['bend', 0], ['cap_texture'], ['transpose']]
    yield [['create', 'mesh', 31, 31], ['resize', 1, 0, None], ['resize', 0, 1, 0]]


def main():
    cases, uuid_n = [], 0
    for seq in sequences():
        ed = Editor()
        steps = []
        for op in seq:
            ed.toast = None
            if op[0] == 'box':
                ed.state.brushes.append(json.loads(json.dumps(BOX)))
                continue
            if op[0] in ('set', 'turn', 'other_side', 'bend_size', 'press', 'drag', 'release',
                         'end') and not ed.bend_active():
                continue
            run(ed, op)
            steps.append({'op': op, 'toast': ed.toast, 'steps': ed.state.steps,
                          'selected': [next(i for i, b in enumerate(ed.state.brushes) if b is o)
                                       for o in ed.state.selected_objects],
                          'bend': bend(ed), 'brushes': [brush(b) for b in ed.state.brushes]})
        cases.append({'box': BOX if seq[0][0] == 'box' else None, 'steps': steps})
    out = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'curves', 'commands.json')

    def tidy(v):
        if isinstance(v, float):
            return round(v, 9) + 0.0
        if isinstance(v, dict):
            return {k: tidy(x) for k, x in v.items()}
        if isinstance(v, (list, tuple)):
            return [tidy(x) for x in v]
        if hasattr(v, 'tolist'):
            return tidy(v.tolist())
        return v
    with open(out, 'w', encoding='utf-8') as f:
        json.dump(tidy(cases), f, separators=(',', ':'))
    print(len(cases), 'sequences', sum(len(c['steps']) for c in cases), 'steps',
          os.path.getsize(out) // 1024, 'KB')


main()
