"""maps/button_test.json: a locked door opened with a keypad code.

The keypad (``Keypad``, the example GUI) checks the code 1234 itself; its
``OnCodeCorrect`` opens ``door`` and turns ``Lock_Screen`` from LOCKED to
UNLOCKED. Built by ``tools/make_button_test_map.py``.
"""

import json
import math
import subprocess
import sys

import pytest

pytest.importorskip("PyQt5", reason="the editor and play session need Qt")

from engine import gui_surface as gs                                # noqa: E402
from engine.level_validation import validate_level                 # noqa: E402
from tests.helpers.paths import REPO_ROOT, repo_path                # noqa: E402

pytestmark = pytest.mark.qt

MAP = 'maps/button_test.json'


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


def _named(level, name):
    return next(b for b in level['brushes'] if b.get('name') == name)


def test_the_map_is_the_one_the_tool_writes(tmp_path):
    out = tmp_path / 'button_test.json'
    subprocess.run([sys.executable, repo_path('tools', 'make_button_test_map.py'),
                    str(out)], check=True, cwd=REPO_ROOT, capture_output=True)
    assert json.loads(out.read_text(encoding='utf-8')) == _level()


def test_the_button_is_gone_and_a_keypad_opens_the_locked_door():
    level = _level()
    assert level['version'] == 5
    validate_level(level)
    assert not any(b.get('is_trigger') for b in level['brushes'])
    door = _named(level, 'door')
    assert door['is_door'] and door['door_locked']
    keypad = _named(level, 'Keypad')
    layout = gs.layout_for(keypad, 'north')
    assert gs.params_of(layout)['code'] == '1234'
    wires = {(c['output'], c['target'], c['input'], c.get('parameter', ''))
             for c in keypad['io_connections']}
    assert ('OnCodeCorrect', 'door', 'Open', '') in wires
    assert ('OnCodeCorrect', 'Lock_Screen', 'HideElement', 'Locked') in wires
    assert ('OnCodeCorrect', 'Lock_Screen', 'ShowElement', 'Unlocked') in wires
    lock = gs.layout_for(_named(level, 'Lock_Screen'), 'north')
    named = {e['name']: e for e in gs.elements(lock)}
    assert named['Locked'].get('visible', True) and not named['Unlocked']['visible']


# --- Played -------------------------------------------------------------------

def _element_point(brush, face, name):
    layout = gs.layout_for(brush, face)
    x, y, w, h = gs.find_element(layout, name)['rect']
    cw, ch = gs.canvas_size(layout)
    frame = gs.face_frame(brush, face, layout)
    return frame.point((x + w / 2) / cw, (y + h / 2) / ch), frame.normal


def _press(session, element, back=40.0):
    """Stand in front of the keypad's *element*, aim at it, press use."""
    import glm
    brush = next(b for b in session.state.brushes if b.get('name') == 'Keypad')
    point, normal = _element_point(brush, 'north', element)
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(point[0] + normal[0] * back, player.pos.y, point[2] + normal[2] * back)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    session.step(2)
    origin, _direction = session.logic.combat_runtime._aim()
    dx, dy, dz = (point[0] - origin.x, point[1] - origin.y, point[2] - origin.z)
    player.angle = math.atan2(dx, dz)
    player.pitch = math.atan2(dy, math.hypot(dx, dz))
    session.step(2)
    focus = session.logic.gui_runtime.focus
    assert focus is not None and focus[0] is brush, 'not aiming at the keypad'
    hit = focus[5]
    assert hit is not None and gs.elements(focus[2])[hit[0]]['name'] == element
    session.step(1, use=True)
    session.step(2)


def _door_state(session):
    runtime = session.logic.mover_runtime
    brush = next(b for b in session.state.brushes if b.get('name') == 'door')
    i = next(i for i, b in runtime.doors if b is brush)
    return runtime.door_states[i]['state']


def _lock_shows(session, name):
    brush = next(b for b in session.state.brushes if b.get('name') == 'Lock_Screen')
    layout = gs.layout_for(brush, 'north')
    return gs.element_shown(gs.find_element(layout, name), gs.layout_lookup(layout, None))


def test_played_a_wrong_code_then_1234_opens_the_door(fio_session):
    session = fio_session(MAP).start_play()
    session.step(20)
    assert _door_state(session) == 'closed'
    for key in ('Key9', 'Key9', 'Enter'):
        _press(session, key)
    session.step(60)
    assert _door_state(session) == 'closed'
    assert _lock_shows(session, 'Locked')

    for key in ('Key1', 'Key2', 'Key3', 'Key4', 'Enter'):
        _press(session, key)
    session.step(30)
    assert _door_state(session) in ('opening', 'open')
    assert _lock_shows(session, 'Unlocked') and not _lock_shows(session, 'Locked')
