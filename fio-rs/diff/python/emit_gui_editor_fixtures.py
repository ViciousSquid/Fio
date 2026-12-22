"""Emit the GUI Editor's fixture for fio-diff: what each edit makes of a
face's layout.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_gui_editor_fixtures.py

The oracle is the real window (``editor/gui_editor.py::GuiEditorWindow``,
without a main window) and ``engine/gui_surface.py``'s editor helpers. The
fixture (``diff/fixtures/gui_editor.json``) holds, per scenario, the brush
and the steps done to it, each with the layout after it as JSON text (so key
order and int / float are compared too) and the index selected; then plain
calls (``canvas_for``, ``unique_name``, ``animation_offset``, ``fitted_box``,
``gui_file_text``) with their answers.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'gui_editor.json'))
sys.path.insert(0, REPO)
os.chdir(REPO)

from PyQt5.QtCore import Qt                               # noqa: E402
from PyQt5.QtWidgets import QApplication, QMessageBox     # noqa: E402

app = QApplication([])
from editor.gui_editor import GuiEditorWindow             # noqa: E402
from engine import gui_surface as gs                      # noqa: E402

QMessageBox.question = staticmethod(lambda *a, **k: QMessageBox.Yes)


class At:
    """A mouse event at a canvas point (``to_canvas`` is replaced)."""

    def __init__(self, p):
        self.p = p

    def pos(self):
        return self.p


def text(layout):
    return json.dumps(layout)


def scenario(name, brush, face, steps, view=None):
    start = json.dumps(brush)
    w = GuiEditorWindow(None, brush, face)
    w.canvas.to_canvas = lambda p: p
    out = [{'op': ['open'], 'layout': text(w.layout), 'selected': None}]

    def do(op):
        kind, args = op[0], op[1:]
        if kind == 'add':
            w.add_element(args[0])
        elif kind == 'dup':
            w.duplicate_element()
        elif kind == 'delete':
            w.delete_element()
        elif kind == 'order':
            w.move_element(args[0])
        elif kind == 'select':
            w.select(args[0])
        elif kind == 'grid':
            w._set_grid_step(args[0])
        elif kind == 'snap':
            w.canvas.snap = args[0]
        elif kind == 'drag':
            mode, dx, dy = args
            w.canvas._drag = (mode, (0.0, 0.0), gs.element_rect(w.selected_element()))
            w.canvas.mouseMoveEvent(At((dx, dy)))
            w.canvas._drag = None
        elif kind == 'set':
            w.set_field(args[0], args[1])
        elif kind == 'screen':
            w.set_field(args[0], args[1], element='screen')
        elif kind == 'page+':
            w._ask_page_name = lambda *a, **k: gs.unique_name({'elements': []}, args[0].strip())
            w.add_page()
        elif kind == 'page=':
            w._ask_page_name = lambda *a, **k: gs.unique_name({'elements': []}, args[0].strip())
            w.rename_page()
        elif kind == 'page-':
            w.delete_page()
        elif kind == 'view':
            w._page_picked(args[0])
        elif kind == 'match':
            w._match_face()
        elif kind == 'new':
            w.new_gui()
        else:
            raise ValueError(kind)

    for op in steps:
        do(op)
        out.append({'op': op, 'layout': text(w.layout), 'selected': w.selected_row(),
                    'page': w.current_view_page()})
    w.canvas._timer.stop()
    return {'name': name, 'brush': start, 'face': face, 'steps': out}


def box(size, **extra):
    return dict({'id': 'b', 'pos': [0, 64, 0], 'size': size,
                 'textures': {'north': 'tools/gui.png', 'top': 'tools/gui.png'}}, **extra)


def steps_basic():
    s = []
    for kind in ('text', 'button', 'image', 'list', 'flapboard', 'button'):
        s.append(['add', kind])
    s += [['dup'], ['dup'], ['order', -1], ['order', -1], ['order', 1], ['delete'],
          ['select', 1], ['drag', 'move', 13.4, -7.7], ['drag', 'se', 21.0, 9.0],
          ['drag', 'nw', 500.0, 500.0], ['drag', 'e', -900.0, 0.0], ['grid', 16],
          ['drag', 'n', 0.0, -33.0], ['drag', 's', 0.0, 40.0], ['drag', 'w', -17.0, 3.0],
          ['dup'], ['snap', False], ['drag', 'move', 2.5, 3.5], ['drag', 'sw', -4.6, 8.2],
          ['drag', 'ne', 11.1, -5.5], ['set', 'name', 'Fire'], ['set', 'text', 'FIRE {param.x}'],
          ['set', 'size', 26], ['set', 'size', 30], ['set', 'anim_speed', 60],
          ['set', 'fill', [1, 2, 3]], ['set', 'nothing', None], ['order', 99], ['order', -99],
          ['screen', 'style', 'terminal'], ['screen', 'columns', 60],
          ['screen', 'params', {'x': '1', 'floor': 'Lobby'}], ['add', 'text'], ['select', None],
          ['dup'], ['delete'], ['order', 1], ['new'], ['add', 'list']]
    return s


def steps_pages():
    return [['add', 'button'], ['page+', 'Page2'], ['add', 'list'],
            ['set', 'items', ['One', 'Two => page2', 'Three=>Main', 'Four => nowhere']],
            ['page+', 'page2'], ['page+', 'Crew quarters!'], ['add', 'button'],
            ['set', 'goto', 'Page2'], ['view', 'Page2'], ['page=', 'Lifts'],
            ['view', 'Main'], ['select', 1], ['page-'], ['add', 'text'], ['page-'],
            ['page+', 'Again'], ['page-']]


def steps_random(seed):
    r = random.Random(seed)
    s = [['add', k] for k in gs.ELEMENT_TYPES]
    for _ in range(45):
        k = r.random()
        if k < 0.5:
            s.append(['select', r.randrange(3)])
            s.append(['drag', r.choice(['move', 'n', 'ne', 'e', 'se', 's', 'sw', 'w', 'nw']),
                      r.uniform(-90, 90), r.uniform(-90, 90)])
        elif k < 0.6:
            s.append(['grid', r.choice([2, 4, 8, 16, 32])])
        elif k < 0.65:
            s.append(['snap', r.random() < 0.7])
        elif k < 0.8:
            s.append(['select', r.randrange(3)])
            s.append(['dup'])
        elif k < 0.9:
            s.append(['order', r.choice([-1, 1])])
        elif k < 0.95:
            s.append(['delete'])
            s.append(['add', r.choice(gs.ELEMENT_TYPES)])
        else:
            s.append(['add', r.choice(gs.ELEMENT_TYPES)])
    return s


scenarios = [
    scenario('basic', box([160, 120, 4]), 'north', steps_basic()),
    scenario('tall', box([40, 121, 4]), 'north', steps_basic()[:9] + [['screen', 'size', [100, 90]], ['match']]),
    scenario('floor', box([300, 4, 200]), 'top', [['add', 'image'], ['match']]),
    scenario('pages', box([160, 120, 4]), 'north', steps_pages()),
    scenario('random 1', box([160, 120, 4]), 'north', steps_random(1)),
    scenario('random 2', box([77, 133, 4]), 'north', steps_random(2)),
]

calls = []


def call(name, *args, answer):
    calls.append({'fn': name, 'args': list(args), 'answer': answer})


r = random.Random(5)
for w, h in [(1, 1), (160, 120), (120, 160), (1000, 3), (0, 5), (5, 0)] + \
        [(r.uniform(1, 600), r.uniform(1, 600)) for _ in range(40)]:
    for longest in (512, 640, 37):
        call('canvas_for', w, h, longest, answer=gs.canvas_for(w, h, longest))
names = {'elements': [{'name': n} for n in ('Button1', 'button2', 'Go', '12', 'A_b', 'Element')]}
for base in ('Button1', 'button', 'Button2', 'Go', 'go!', '12', '', '***', 'A_b', 'new one', 'é', 'Element'):
    call('unique_name', json.dumps(names), base, answer=gs.unique_name(names, base))
for animation in gs.ANIMATIONS + ('sideways',):
    for speed in (0, 1, 60.0, 333.3, 'x', -5):
        e = {'animation': animation, 'anim_speed': speed, 'rect': [0, 0, 200, 50]}
        for t in (0.0, 0.3, 0.5, 0.75, 12.345, 1000.2):
            call('animation_offset', json.dumps(e), t, answer=list(gs.animation_offset(e, t)))
for brush, key in ((box([160, 120, 4]), 'north'), (box([160, 100, 4]), 'north'), (box([4, 100, 90]), 'east'),
                   (box([300, 4, 200]), 'top'), (box([300, 4, 200]), 'down')):
    for size in ([512, 384], [512, 512], [100, 333], [640, 360]):
        for rotation in (0, 90, 180):
            layout = gs.new_layout(size)
            layout['rotation'] = rotation
            got = gs.fitted_box(brush, key, layout)
            call('fitted_box', json.dumps(brush), key, json.dumps(layout),
                 answer=[list(got[0]), list(got[1])] if got else None)
for name in sorted(os.listdir(gs.GUI_FOLDER)):
    layout = gs.read_gui_file(os.path.join(gs.GUI_FOLDER, name))
    call('gui_file_text', json.dumps(layout), answer=gs.gui_file_text(layout))
for bad in ('not json', '[]', '{"format": "fiogui", "layout": 3}', '{"elements": []}',
            '{"size": [1, 2], "elements": 4}', '{"format": "fiogui", "version": 99, "layout": {}}',
            '{"format": "fiogui", "version": 2, "layout": {"size": [1, 2]}}', '{"size": [1, 2]}'):
    try:
        got = gs.layout_from_gui_file(bad)
    except ValueError as exc:
        got = str(exc).split(':')[0]
    call('layout_from_gui_file', bad, answer=got)

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({'scenarios': scenarios, 'calls': calls}, f, indent=0)
    f.write('\n')
print(OUT, sum(len(x['steps']) for x in scenarios), 'steps', len(calls), 'calls')
