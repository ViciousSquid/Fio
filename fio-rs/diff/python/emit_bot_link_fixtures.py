"""Write ``fio-rs/diff/fixtures/bot_links.json``: the ``links`` a Bot
Navigation Node gets when it is placed in made-up arenas of floors, steps,
walls, doors and movers (``plugins/deathmatch/authoring.py``):
``[{"level": <map>, "links": <text>}, ...]``, the placed node being the last
entity of each map, there without its links.

    QT_QPA_PLATFORM=offscreen PYTHONHASHSEED=0 python3 fio-rs/diff/python/emit_bot_link_fixtures.py
"""
import copy
import json
import os
import random
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

import plugins.deathmatch.entities  # noqa: E402,F401
from editor.editor_state import EditorState  # noqa: E402
from plugins.deathmatch.authoring import connect_neighbours  # noqa: E402
from tests.helpers.worlds import box_brush  # noqa: E402

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'bot_links.json')


def node(name, pos, **props):
    return {'type': 'deathmatchnode', 'pos': pos,
            'properties': dict({'type': 'deathmatchnode', 'name': name, 'id': f'n-{name}', 'links': '',
                                'radius': 36.0, 'show_radius': False, 'auto_link': True,
                                'link_range': 512.0}, **props)}


def arena(rng):
    brushes, things = [], []
    def add(pos, size, **more):
        brush = box_brush(f'b{len(brushes)}', pos)
        brush.update(size=size, id=f'b-{len(brushes)}', **more)
        brushes.append(brush)
    if rng.random() < 0.9:
        for x in (-1, 1):       # two floors, perhaps with a gap or a step between
            add([x * 300 + rng.choice((0, 0, 60)) * x, rng.choice((-8, -8, 8, 24)), 0], [600, 16, 900])
    for _ in range(rng.randrange(6)):
        add([rng.randrange(-400, 400), rng.choice((40, 64)), rng.randrange(-300, 300)],
            [rng.choice((16, 64, 200)), rng.choice((12, 80, 128)), rng.choice((16, 64, 300))],
            **rng.choice(({}, {}, {'is_door': True}, {'hidden': True}, {'disabled': True}, {'is_trigger': True})))
    if rng.random() < 0.6:
        kind = rng.randrange(3)
        more = {'is_mover': True, 'speed': 64.0, 'distance': float(rng.choice((128, 256, 600))),
                'direction': rng.choice(([0, 1, 0], [1, 0, 0], [0.5, 0, 0.5]))}
        if kind == 1:
            more['path_target'] = 'p1'
            for i in (1, 2, 3):
                pos = [rng.randrange(-400, 400), rng.choice((-8, 120)), rng.randrange(-200, 200)]
                things.append({'type': 'path_node', 'pos': pos, 'properties': {
                    'type': 'path_node', 'name': f'p{i}', 'id': f'p-{i}', 'next_node': f'p{i % 3 + 1}'}})
        elif kind == 2:
            more['move_once'] = rng.random() < 0.5
        add([rng.randrange(-300, 300), -8, rng.randrange(-200, 200)], [128, 16, 128], **more)
        if rng.random() < 0.7:  # somewhere to be carried to
            add([rng.randrange(-300, 300), rng.choice((112, 120, 248)), rng.randrange(-200, 200)], [300, 16, 300])
    for i in range(rng.randrange(1, 10)):
        things.append(node(f'n{i}', [rng.randrange(-500, 500), rng.choice((40, 160)), rng.randrange(-400, 400)]))
    more = rng.choice(({}, {}, {}, {'auto_link': False}, {'link_range': 200.0}, {'link_range': 'x'},
                       {'links': 'n1, gone'}))
    things.append(node('new', [rng.randrange(-400, 400), 40, rng.randrange(-300, 300)], **more))
    return {'version': 5, 'brushes': brushes, 'things': things}


rng, out = random.Random(7), []
for _ in range(300):
    level = arena(rng)
    state = EditorState()
    state.load_from_data(copy.deepcopy(level))
    placed = next(t for t in state.things if t.name == 'new')
    connect_neighbours(placed, state)
    out.append({'level': level, 'links': placed.properties['links']})
with open(OUT, 'w', encoding='utf-8') as f:
    json.dump(out, f, separators=(',', ':'))
    f.write('\n')
print(sum(bool(o['links']) for o in out), 'with links', os.path.getsize(OUT))
