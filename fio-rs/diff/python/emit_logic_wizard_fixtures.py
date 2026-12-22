"""Emit the Logic Wizard fixture: ``editor.logic_wizard``'s scenarios, and
what its Finish leaves in the map for every one of them.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_logic_wizard_fixtures.py

For each scenario the real ``LogicWizard`` runs over an empty map: every
role's entity is made with its "+ Create" button (a second role of a type
picks a second one of its own), a delay of 1.5 is set, and Finish is
pressed. ``made`` is the saved record of each object made, by role, and
``wires`` the ``to_dict()`` of each connection, its source by role.

Python cannot pick a plain brush it made (``_names_of_type`` looks for a
``type`` key brushes do not have): those roles are chosen for it, by adding
the name to the box.

Writes ``fio-rs/diff/fixtures/logic_wizard/scenarios.json``; read by
``fio-rs/crates/fio-app/src/logic_wizard_tests.rs``.
"""
import json
import os
import sys
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'logic_wizard')
os.chdir(REPO)
sys.path.insert(0, REPO)

_ids = iter(range(1, 1 << 30))
uuid.uuid4 = lambda: uuid.UUID(f"00000000-0000-4000-8000-{next(_ids):012d}")

from PyQt5.QtWidgets import QApplication, QMessageBox  # noqa: E402

app = QApplication([])

from editor import logic_wizard as lw  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402
from editor.logic_graph_widget import LogicGraphScene  # noqa: E402
from editor.things import Thing  # noqa: E402

said = []
QMessageBox.information = staticmethod(lambda _p, title, text, *a: said.append([title, text]))
QMessageBox.warning = staticmethod(lambda _p, title, text, *a: said.append([title, text]))


def run(row, sc):
    Thing._counters.clear()
    state = EditorState()
    wiz = lw.LogicWizard(state, LogicGraphScene(state))
    scenario, roles, options, _summary = (wiz._p_scenario, wiz._p_entities,
                                          wiz._p_options, wiz._p_summary)
    scenario._list.setCurrentRow(row)
    wiz.restart()
    wiz.next()
    made = {}
    for role, kind, _desc in sc['roles']:
        before = {id(o) for o in state.things + state.brushes}
        roles._create_entity(role, kind)
        new = [o for o in state.things + state.brushes if id(o) not in before]
        assert len(new) == 1, (sc['id'], role)
        made[role] = new[0]
        name = new[0].properties['name'] if hasattr(new[0], 'properties') else new[0]['name']
        combo = roles._combos[role]
        if combo.findText(name) < 0:
            combo.addItem(name)
            combo.setEnabled(True)
        combo.setCurrentIndex(combo.findText(name))
    # The page is not built again for a second role of a type: choose anew.
    wiz.next()
    options._delay_spin.setValue(1.5)
    wiz.next()
    said.clear()
    wiz._apply()

    ids = {}
    for role, o in made.items():
        ids[role] = o.properties['id'] if hasattr(o, 'properties') else o['id']
    data = json.loads(json.dumps(state.get_level_data()))
    records = {(e.get('id') or e['properties']['id']): e
               for e in data['brushes'] + data['things']}
    wires = []
    for role, o in made.items():
        for c in records[ids[role]].get('io_connections') or []:
            wires.append([role, c])
    out = {}
    for role in made:
        rec = dict(records[ids[role]])
        rec.pop('io_connections', None)
        out[role] = rec
    return {'made': out, 'ids': ids, 'wires': wires, 'said': list(said)}


def main():
    cases = []
    for row, sc in enumerate(lw.SCENARIOS):
        case = run(row, sc)
        case['scenario'] = {
            'id': sc['id'], 'title': sc['title'], 'icon': sc['icon'],
            'short': sc['short'], 'desc': sc['desc'],
            'wiring': [list(w[:4]) for w in sc['wiring']],
            'roles': [list(r) for r in sc['roles']],
            'positions': sc.get('positions', {}),
            'params': sc.get('params', []),
        }
        cases.append(case)
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'scenarios.json'), 'w', encoding='utf-8') as fh:
        json.dump(cases, fh, indent=1, ensure_ascii=False)
    print(len(cases), 'scenarios;', sum(len(c['wires']) for c in cases), 'wires')


main()
