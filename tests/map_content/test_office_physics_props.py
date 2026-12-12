"""Desk things a hand picks up and floor things a shove knocks over are
placed as physics props by every map generator (tools/make_office_floor)."""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, 'tools'))

import make_office_floor as office  # noqa: E402
import make_email_terminals_test_map as email_terminals  # noqa: E402

T70 = '1970s/props/'


def test_mugs_clipboards_and_small_ashtrays_are_carried():
    for name in ('Mug_Burnt_Orange.obj', 'Cup_And_Saucer.obj', 'Clipboard_Hardboard.obj',
                 'Ashtray_Glass_Amber.obj', 'Ashtray_Spinner.obj'):
        physics = office.physics_of(T70 + name)
        assert physics is not None, name
        assert not physics.get('topples'), name


def test_pedestal_ashtrays_topple():
    for name in ('Ashtray_Pedestal_Chrome.obj', 'Ashtray_Pedestal_Sand.obj'):
        assert office.physics_of(T70 + name)['topples'] is True


def test_the_hung_clipboard_and_furniture_stay_put():
    assert office.physics_of(T70 + 'Clipboard_Hanging.obj') is None
    assert office.physics_of('1970s/Steel_Desk_70s.obj') is None


def test_things_model_places_them_as_carryable_physics_props():
    things = office.Things({'type': 'prop', 'properties': {}}, {'type': 'light', 'properties': {}})
    mug = things.model('Mug', T70 + 'Mug_Burnt_Orange.obj', 1.0, 2.0, y=57.0)
    urn = things.model('Urn', T70 + 'Ashtray_Pedestal_Sand.obj', 0.0, 0.0)
    desk = things.model('Desk', '1970s/Steel_Desk_70s.obj', 0.0, 0.0)
    assert mug['type'] == 'prop_physics' and mug['pos'] == [1.0, 57.0, 2.0]
    assert mug['properties']['carry_enabled'] and mug['properties']['physics_enabled']
    assert mug['properties']['mass'] == 1.0
    assert urn['type'] == 'prop_physics' and urn['properties']['topples'] is True
    assert desk['type'] == 'prop'


def test_the_email_terminal_room_uses_them(tmp_path):
    """The generated test room applies the office physics rules to its clutter."""
    path = tmp_path / 'Email_Terminals_Test.json'
    email_terminals.build(rows=1, out_path=str(path))
    with open(path, encoding='utf-8') as handle:
        things = json.load(handle)['things']
    for t in things:
        base = t['properties'].get('model_path', '').rsplit('/', 1)[-1]
        if base.startswith(('Mug_', 'Clipboard_', 'Ashtray_')):
            assert t['type'] == 'prop_physics', base
            assert t['properties']['topples'] == base.startswith('Ashtray_Pedestal_'), base
