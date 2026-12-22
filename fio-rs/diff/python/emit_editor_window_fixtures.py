"""Emit the fixtures of the editor's report windows and panels: Project
Overview, Validate All Connections, HD Readiness Report, and the Scene
Hierarchy's order and search, each as Python's own code answers.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_editor_window_fixtures.py

Writes ``fio-rs/diff/fixtures/editor_windows/*.json``; read by
``fio-rs/crates/fio-app/tests/editor_windows.rs``.
"""
import json
import os
import sys
from types import SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'editor_windows')
os.chdir(REPO)
sys.path.insert(0, REPO)

from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor import hd_readiness, io_system, project_overview  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402
from editor.scene_hierarchy import SceneHierarchy  # noqa: E402


def wire(output, target, inp, target_id=''):
    return {'output': output, 'target': target, 'input': inp, 'target_id': target_id}


def brush(ident, name, **more):
    rec = {'id': ident, 'name': name, 'pos': [0, 0, 0], 'size': [64, 64, 64],
           'textures': {'north': 'default.png'}}
    rec.update(more)
    return rec


def thing(kind, ident, name, wires=(), **more):
    props = {'id': ident, 'name': name, 'type': kind}
    props.update(more)
    return {'type': kind, 'pos': [0, 0, 0], 'properties': props,
            'io_connections': list(wires)}


#: Everything that can be wrong with a map's wiring, and what must not be
#: reported.
BROKEN = {
    'version': 5, 'created': '2026-01-09T14:02:03',
    'brushes': [
        brush('b-door', 'Door_Main', is_door=True, brush_group='Bank',
              io_connections=[wire('OnFullyOpen', 'Lamp_1', 'TurnOn'),
                              wire('OnOpened', 'Lamp_1', 'TurnOn')]),
        brush('b-trig', 'Trig', is_trigger=True, color='red',
              io_connections=[wire('OnTrigger', 'Door_Main', 'Opne'),
                              wire('OnTrigger', 'Gone', 'Open'),
                              wire('OnTrigger', '', 'Open'),
                              wire('OnTrigger', 'Bank', 'Open'),
                              wire('OnTrigger', 'Bank', 'Fire'),
                              wire('OnTrigger', 'Lights', 'TurnOff'),
                              wire('OnTrigger', 'Old name', 'Boil', 'vg-1'),
                              wire('OnTrigger', 'Old name', 'open', 'b-door'),
                              wire('OnTrigger', 'Door_Main', 'SetTint')]),
        brush('b-clip', 'Clip_1', textures={k: 'clip.png' for k in (
            'north', 'south', 'east', 'west', 'top', 'bottom')}),
        brush('b-mover', '', is_mover=True, hidden=True, brush_group='Bank'),
        brush('b-plain', 'alpha', lock=True),
        brush('b-last', '', is_gravity_volume=True),
        brush('b-tagged', 'Zulu', color='blue', hidden=True),
    ],
    'things': [
        thing('light', 'l-1', 'Lamp_1', casts_shadows=True, brush_group='Bank'),
        thing('light', 'l-2', 'lamp_2', casts_shadows='yes'),
        thing('light', 'l-3', 'Lamp_3', casts_shadows='no', hidden=True),
        thing('pathnode', 'p-1', 'Node_1', next_node='Node_2'),
        thing('pathnode', 'p-2', 'Node_2', next_node='Node_9'),
        thing('pathnode', 'p-3', 'Node_3', next_node='Lamp_1'),
        thing('pathnode', 'p-4', 'Node_4', next_node=''),
        thing('monster', 'm-1', 'Imp', [wire('OnDeath', 'Clip_1', 'Hide'),
                                        wire('OnDeath', 'Clip_1', 'Enable'),
                                        wire('OnNothing', 'Imp', 'Kill')]),
        thing('prop', 'pr-1', 'Crate', render_mode='Model'),
        thing('prop', 'pr-2', 'Sign', render_mode='sprite'),
        thing('decal', 'd-1', 'Blood', texture='blood\\splat.png'),
    ],
    'visgroups': [{'id': 'vg-1', 'name': 'Lights', 'visible': True,
                   'ids': ['l-1', 'l-2', 'gone']}],
}


def state_of(level):
    state = EditorState()
    # A copy: loading may keep and complete the records it is given.
    state.load_from_data(json.loads(json.dumps(level)))
    return state


def reports(state):
    stats = project_overview.collect_project_stats(state)
    stats.pop('created'), stats.pop('modified')
    v = io_system.validate_all_scene_connections(
        state.brushes, state.things,
        find_group=lambda name, group_id='': io_system.resolve_group_target(
            state, name, group_id))

    def name(e):
        return (e.properties if hasattr(e, 'properties') else e).get('name') or '?'

    return {
        'overview': stats, 'total': v['total'],
        'problems': [[name(e), getattr(c, 'output_name', c), code, message]
                     for e, c, code, message in v['problems']],
        'textures': [[n, s or 'none', u] for n, s, u in hd_readiness.texture_report(state)],
    }


def hierarchy(state, needles):
    tree = SceneHierarchy(SimpleNamespace(state=state))
    out = {'orders': []}
    for mode in range(SceneHierarchy.SORT_MODE_COUNT):
        tree.sort_mode = mode
        plain, curves = tree._split_curves(tree._get_sorted_brushes())
        out['orders'].append([[i for i, _ in plain], [i for i, _ in curves],
                              [i for i, _ in tree._get_sorted_things()]])
    out['labels'] = [tree._get_brush_display_name(b, i) for i, b in enumerate(state.brushes)]
    out['search'] = {}
    row = {id(o): ['b', i] for i, o in enumerate(state.brushes)}
    row.update({id(o): ['t', i] for i, o in enumerate(state.things)})
    for text, whole in needles:
        tree.match_word_button.blockSignals(True)
        tree.match_word_button.setChecked(whole)
        out['search'][text + ('|word' if whole else '')] = [
            row[id(o)] for o in tree.find_matches(text)]
    return out


NEEDLES = [('lamp', False), ('LAMP', True), ('door', False), ('door', True),
           ('brush', False), ('monster', False), ('trigger', False),
           ('trigger', True), ('_1', False), ('a', False), ('physics', True)]
HIERARCHY_MAPS = ['Elevator_Test.json', 'gui_control_test.json', 'Portal_Test.json',
                  'MonsterTest.json', 'physics_test.json']


def write(name, value):
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), 'w', encoding='utf-8') as f:
        json.dump(value, f, sort_keys=True, separators=(',', ':'))
        f.write('\n')


def main():
    broken = state_of(BROKEN)
    maps, orders = {}, {'': hierarchy(broken, NEEDLES)}
    for name in sorted(os.listdir('maps')):
        if not name.endswith('.json'):
            continue
        with open(os.path.join('maps', name), encoding='utf-8') as f:
            state = state_of(json.load(f))
        maps[name] = reports(state)
        if name in HIERARCHY_MAPS:
            orders[name] = hierarchy(state, NEEDLES)
    write('reports.json', {'broken': BROKEN, 'broken_reports': reports(broken), 'maps': maps})
    write('hierarchy.json', orders)


if __name__ == '__main__':
    main()
