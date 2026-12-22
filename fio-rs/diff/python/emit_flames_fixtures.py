"""Emit the fixtures of "Leaves flames behind" (PropertyEditor
._add_fire_spawner): the spawner made for an Effect or an explosive Prop,
and the connection to it.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_flames_fixtures.py

Writes ``fio-rs/diff/fixtures/flames/cases.json``; read by
``fio-rs/crates/fio-editor/tests/flames.rs``.
"""
import json
import os
import sys
from types import SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'flames')
os.chdir(REPO)
sys.path.insert(0, REPO)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor import property_editor as pe  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402


def effect(name, kind, y=16.0, **more):
    return {'type': 'effect', 'pos': [10.5, y, -3.0],
            'properties': dict({'name': name, 'effect_type': kind}, **more), 'io_connections': []}


CASES = {
    'fire': [effect('Blaze', 'FIRE', height=60.0, lifetime=0.8)],
    'explosion': [effect('Boom', 'EXPLOSION', lifetime=1.23)],
    'taken': [effect('Boom', 'EXPLOSION'), effect('Boom_fires', 'ORB'), effect('Boom_fires_2', 'ORB')],
    'prop': [{'type': 'prop_physics', 'pos': [1, 2, 3], 'io_connections': [],
              'properties': {'name': 'Barrel', 'explosive': True}}],
}

out = {}
for case, records in CASES.items():
    state = EditorState()
    state.load_from_data({'version': 5, 'brushes': [], 'things': json.loads(json.dumps(records))})
    n = len(state.things)
    said = []
    editor = SimpleNamespace(state=state, show_toast=lambda text, *a: said.append(text))
    panel = SimpleNamespace(editor=editor)
    for name in ('FIRE_SPAWNER_COUNT', 'FIRE_SPAWNER_RADIUS', 'FIRE_SPAWNER_FIRE'):
        setattr(panel, name, getattr(pe.PropertyEditor, name))
    panel._linked_fire_spawner = lambda t, p=panel: pe.PropertyEditor._linked_fire_spawner(p, t)
    thing = state.things[0]
    spawner = pe.PropertyEditor._add_fire_spawner(panel, thing, select=False)
    assert state.things[n] is spawner
    rec = spawner.to_dict()
    ident = rec['properties'].pop('id', None)
    wires = [c.to_dict() for c in pe._io_system.get_connections(thing)]
    for w in wires:
        w['target_id'] = w.get('target_id') == ident
    out[case] = {'things': records, 'spawner': rec, 'connections': wires, 'said': said[0]}

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, 'cases.json'), 'w', encoding='utf-8') as f:
    json.dump(out, f, indent=1)
    f.write('\n')
print('flames:', len(out), 'cases')
