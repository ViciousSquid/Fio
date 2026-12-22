"""Write ``fio-rs/diff/fixtures/inspect.json``: what the Inspect window
(``editor/entity_inspector.py`` ``generic_document``) shows for the first
three entities of each type of some maps:
``{map: {entity id: [title, subtitle, [[heading, [[label, value], ...]], ...]]}}``.

    QT_QPA_PLATFORM=offscreen PYTHONHASHSEED=0 python3 fio-rs/diff/python/emit_inspect_fixtures.py
"""
import collections
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor.editor_state import EditorState  # noqa: E402
from editor.entity_inspector import generic_document  # noqa: E402

MAPS = ('_SHOWCASE', 'Elevator_Test', 'Office_1970s', 'gui_control_test')
OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'inspect.json')


def documents(name):
    state = EditorState()
    with open(os.path.join('maps', name + '.json'), encoding='utf-8') as f:
        state.load_from_data(json.load(f))
    seen, out = collections.Counter(), {}
    for t in state.things:
        kind = t.properties.get('type')
        seen[kind] += 1
        if seen[kind] <= 3:
            d = generic_document(t)
            out[t.properties['id']] = [d['title'], d['subtitle'],
                                       [[h, [[a, b] for a, b, _ in rows]] for h, rows in d['sections']]]
    return out


with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({name: documents(name) for name in MAPS}, f, indent=0, ensure_ascii=False)
    f.write('\n')
