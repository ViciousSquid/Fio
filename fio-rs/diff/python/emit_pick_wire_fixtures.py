"""Write ``fio-rs/diff/fixtures/pick_wires.json``: the I/O wires Play's
``pick`` draws for every object of some maps
(``editor.io_system.resolve_entity_links``, with the finders of a running
session): ``{map: {object id: [[from id, to id, words], ...]}}``, objects
without a wire left out.

    QT_QPA_PLATFORM=offscreen PYTHONHASHSEED=0 python3 fio-rs/diff/python/emit_pick_wire_fixtures.py
"""
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor.editor_state import EditorState  # noqa: E402
from editor.io_system import resolve_entity_links  # noqa: E402
from engine.io_groups import resolve_group  # noqa: E402

MAPS = ('_SHOWCASE', 'Elevator_Test', 'Email_Terminals_Test', 'Office_1970s', 'button_test',
        'conference_room', 'gui_control_test')
OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'pick_wires.json')


def uid(entity):
    return entity.get('id') if isinstance(entity, dict) else entity.properties.get('id')


def wires(name):
    state = EditorState()
    with open(os.path.join('maps', name + '.json'), encoding='utf-8') as f:
        state.load_from_data(json.load(f))
    names, ids = {}, {}
    for entity in list(state.brushes) + list(state.things):
        props = entity if isinstance(entity, dict) else entity.properties
        if props.get('name'):
            names[props['name']] = entity
        if props.get('id'):
            ids[props['id']] = entity
    out = {}
    for entity in list(state.brushes) + list(state.things):
        links = resolve_entity_links(
            entity, state.brushes, state.things, find_by_id=ids.get, find_by_name=names.get,
            find_group=lambda name='', group_id='': resolve_group(state, name, group_id))
        if links:
            out[uid(entity)] = sorted(
                [uid(x.source), uid(x.target),
                 f'{x.output_name} → {x.input_name}' if x.input_name else x.output_name] for x in links)
    return out


with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({name: wires(name) for name in MAPS}, f, indent=0, sort_keys=True, ensure_ascii=False)
    f.write('\n')
