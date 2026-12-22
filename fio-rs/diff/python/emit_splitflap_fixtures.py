"""Emit the split-flap boards' fixture for fio-diff: their cells, what they
show as they turn, and the clatter asked for.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 python fio-rs/diff/python/emit_splitflap_fixtures.py

The oracle is ``engine/splitflap.py::board_cells`` and the real
``LogicGui._tick_boards`` over a board brush, its clock replaced by a tick
count. The fixture (``diff/fixtures/splitflap.json``) holds the plain calls;
and, per board, each tick's time, the text set (when it changes), the cells
shown, the flaps falling and the sound queued.
"""
import json
import os
import sys
from types import SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'splitflap.json'))
sys.path.insert(0, REPO)
os.chdir(REPO)

from engine import gui_surface as gs, logic_gui, splitflap  # noqa: E402

TEXTS = ['', 'London 14:05|Paris\nOslo', "a'b\"c|~#x", 'ß é ŉ|\r\nZ', 'x' * 40, '1|2|3|4|5']
cells = [[t, r, c, a, splitflap.board_cells(t, r, c, a)]
         for t in TEXTS for r, c in ((1, 1), (2, 7), (4, 24)) for a in ('left', 'center', 'right')]

clock = [0.0]
logic_gui.time = SimpleNamespace(perf_counter=lambda: clock[0])
BOARDS = [
    ({'rows': 6, 'cols': 24}, {30: 'LONDON|PARIS|NEW YORK JFK', 90: "IT'S|LATE", 420: ''}),
    ({'rows': 1, 'cols': 3, 'flip_rate': 25, 'align': 'Right'}, {5: 'A', 100: 'ab', 101: 'c'}),
    ({'rows': '3', 'cols': 10, 'align': 'center', 'flip_rate': 'x'}, {10: 'HELLO|WORLD'}),
    ({'rows': 2, 'cols': 10, 'sound': False}, {10: 'HELLO|WORLD'}),
    ({'rows': 32, 'cols': 96, 'flip_rate': 900}, {3: '&' * 96 + ('|' + 'Z' * 90) * 30}),
]
runs = []
for n, (more, texts) in enumerate(BOARDS):
    element = {'type': 'flapboard', 'name': 'Flaps', 'rect': [20, 30, 400, 200], 'text': '', **more}
    layout = {'size': [512, 384], 'enabled': True, 'elements': [{'type': 'text'}, element]}
    brush = {'id': f"board-{n}'s", 'pos': [10, 100, -20], 'size': [160, 120, 4],
             'gui_faces': {'north': layout}}
    asked = []
    gui = logic_gui.LogicGui(SimpleNamespace(
        editor_state=SimpleNamespace(brushes=[brush], things=[], world_epoch=0),
        game_state=SimpleNamespace(queue_sound=asked.append)))
    ticks = []
    first = json.dumps(brush)
    for tick in range(600):
        clock[0] = 3.0 + tick / 60.0
        if tick in texts:
            element['text'] = texts[tick]
        gui._tick_boards()
        motion = next(iter(gui._boards.values()))[0]
        elapsed = clock[0] - motion.since
        # Every tick that sounds, and every seventh.
        if asked or tick in texts or tick % 7 == 0:
            ticks.append({'tick': tick, 'text': element['text'],
                          'shown': splitflap.shown_now(motion.start, motion.plan, elapsed),
                          'falling': motion.falling(clock[0]), 'sounds': list(asked)})
        asked.clear()
    runs.append({'brush': json.loads(first), 'texts': [[k, v] for k, v in sorted(texts.items())],
                 'ticks': ticks})

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({'cells': cells, 'runs': runs}, f, separators=(',', ':'))
    f.write('\n')
print(OUT, os.path.getsize(OUT), sum(len(t['sounds']) for r in runs for t in r['ticks']), 'sounds')
