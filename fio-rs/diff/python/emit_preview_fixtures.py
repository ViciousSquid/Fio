"""Emit the fixtures of the property editor's mover and door previews
(MainWindow.start_mover_preview, _advance_mover_preview): where the brush
is drawn after each of the steps kept.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_preview_fixtures.py

Writes ``fio-rs/diff/fixtures/previews/cases.json``; read by
``fio-rs/crates/fio-app/tests/previews.rs``.
"""
import json
import os
import sys
from types import MethodType, SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'previews')
os.chdir(REPO)
sys.path.insert(0, REPO)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor.editor_state import EditorState  # noqa: E402
from editor.main_window import MainWindow, brush_placement  # noqa: E402


def brush(**more):
    return dict({'id': 'b', 'name': 'B', 'pos': [10.0, 20.0, 30.0], 'size': [96.0, 128.0, 16.0]}, **more)


def node(name, pos, **more):
    return {'type': 'path_node', 'pos': pos, 'properties': dict({'name': name}, **more), 'io_connections': []}


NODES = [node('n1', [10.0, 20.0, 90.0], next_node='n2', speed=2.0, wait_time=0.1),
         node('n2', [74.0, 20.0, 90.0], next_node='n3', speed=2.0),
         node('n3', [74.0, 60.0, 90.0], next_node='n1', speed=0.5)]
CASES = {
    'rotates': (brush(is_mover=True, rotate=True, speed=130.0, rot_axis=[1.0, 1.0, 0.0]), []),
    'slides': (brush(is_mover=True, speed=80.0, distance=50.0, direction=[1.0, 0.0, 2.0]), []),
    'path': (brush(is_mover=True, speed=96.0, path_target='n1'), NODES),
    'no path': (brush(is_mover=True, path_target='gone'), []),
    'door': (brush(is_door=True, door_speed=100.0, door_distance=96.0, door_lip=8.0, door_direction='west'), []),
    'swings': (brush(is_door=True, door_mode='swing', door_speed=100.0, door_hinge='max', door_swing_angle=75.0), []),
    'swings one way': (brush(is_door=True, door_mode='swing', size=[16.0, 128.0, 64.0], door_swing_side='negative'), []),
}


class Timer:
    on = False

    def start(self, _ms):
        self.on = True

    def stop(self):
        self.on = False

    def isActive(self):
        return self.on


out = {}
for case, (b, things) in CASES.items():
    level = {'version': 5, 'brushes': [b], 'things': things}
    state = EditorState()
    state.load_from_data(json.loads(json.dumps(level)))
    win = SimpleNamespace(state=state, preview_timer=Timer(), preview_data={}, update_views=lambda: None,
                          rotate_preview=None, property_editor=SimpleNamespace(_widgets={}),
                          _DOOR_DIR_MAP=MainWindow._DOOR_DIR_MAP, _preview_place=MainWindow._preview_place)
    for name in ('_start_oscillation_preview', '_find_path_node_by_name', 'stop_mover_preview',
                 '_advance_mover_preview', 'start_mover_preview'):
        setattr(win, name, MethodType(getattr(MainWindow, name), win))
    rec = state.brushes[0]
    win.start_mover_preview(rec)
    kept, steps = [], 0
    while win.preview_timer.on and steps < 400:
        win._advance_mover_preview()
        steps += 1
        entry = brush_placement.PREVIEW.runtime_entries.get(id(rec))
        if steps % 7 == 0 and entry is not None:
            kept.append([steps] + list(entry[1]))
    out[case] = {'level': level, 'ended': None if win.preview_timer.on else steps, 'steps': kept}
    brush_placement.PREVIEW.clear()

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, 'cases.json'), 'w', encoding='utf-8') as f:
    json.dump(out, f)
    f.write('\n')
print('previews:', {k: (v['ended'], len(v['steps'])) for k, v in out.items()})
