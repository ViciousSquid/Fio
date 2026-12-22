"""Subtract, Hollow and Room as Python's main window does them.

Runs ``MainWindow.perform_subtraction``, ``hollow_selected_brush`` and
``create_room_from_brush`` on small scenes of boxes and writes the brushes and
lights left to ``diff/fixtures/csg/cases.json``; ``fio-editor/tests/csg.rs``
replays it.

Run from the repository root:
    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen python3 \
        fio-rs/diff/python/emit_csg_fixtures.py
"""
import copy
import json
import os
import sys
from types import SimpleNamespace

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from editor import main_window as mw  # noqa: E402

TEX = {t: 'Dev/512.jpg' for t in ('north', 'south', 'east', 'west', 'top', 'down')}


def box(name, pos, size, **more):
    return dict({'id': name, 'name': name, 'pos': pos, 'size': size, 'operation': 'add',
                 'textures': dict(TEX)}, **more)


def run(what, brushes, thickness=16):
    brushes = copy.deepcopy(brushes)
    state = SimpleNamespace(brushes=brushes, things=[], terrain_data=None, selected_objects=[brushes[0]])

    class Window:
        terrain = None
        last_hollow_thickness = 16
        primary_selection = lambda self: state.selected_objects[0]
        perform_subtraction = mw.MainWindow.perform_subtraction
        hollow_selected_brush = mw.MainWindow.hollow_selected_brush
        create_room_from_brush = mw.MainWindow.create_room_from_brush

        def set_selected_objects(self, objects):
            state.selected_objects = list(objects)

        def __getattr__(self, _name):
            return lambda *a, **k: None

    window = Window()
    window.state = state
    mw.QInputDialog = SimpleNamespace(getInt=lambda *a, **k: (thickness, True))
    getattr(window, what)()
    for b in state.brushes:
        b.pop('id', None)
    return {'brushes': state.brushes,
            'lights': [[float(c) for c in t.pos] for t in state.things],
            'selected': [state.brushes.index(b) for b in state.selected_objects]}


def main():
    wall = box('wall', [0, 64, 0], [512, 128, 32], uv_scale={'east': [2, 3]},
               uv_angle={'top': 45.0}, texture_tiling=True, color=[0.5, 0.25, 1.0])
    floor = box('floor', [10.5, -8, 3], [1024, 16, 777])
    far = box('far', [4000, 0, 0], [64, 64, 64])
    scenes = {
        'door': ('perform_subtraction', [box('cut', [40, 48, 0], [64, 96, 64]), wall, floor, far]),
        'corner': ('perform_subtraction', [box('cut', [256, 128, 16], [100, 100, 33]), wall, floor]),
        'inside': ('perform_subtraction', [box('cut', [3.3, 60, 1], [20, 20.7, 6]), far, wall]),
        'whole': ('perform_subtraction', [box('cut', [0, 0, 0], [5000, 5000, 5000]), wall, far]),
        'touching': ('perform_subtraction', [box('cut', [0, 192, 0], [128, 128, 128]), wall]),
        'thin': ('perform_subtraction', [box('cut', [0.005, 64, 0], [511.99, 128, 32]), wall]),
        'hollow': ('hollow_selected_brush', [wall | {'size': [512, 256, 300.5]}, box('inner', [0, 64, 0], [32, 32, 32])]),
        'hollow_thick': ('hollow_selected_brush', [floor | {'size': [1024, 200, 777]}], 48),
        'room': ('create_room_from_brush', [floor | {'size': [2600, 300, 777]}]),
    }
    out = {name: {'what': s[0], 'before': s[1], 'thickness': s[2] if len(s) > 2 else 16, 'after': run(*s)}
           for name, s in scenes.items()}
    path = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'csg', 'cases.json')
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        json.dump(out, f, indent=1)
        f.write('\n')
    print({k: (len(v['after']['brushes']), len(v['after']['lights'])) for k, v in out.items()})


if __name__ == '__main__':
    main()
