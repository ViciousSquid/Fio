"""maps/gui_control_test.json: one GUI panel opens the portals, spawns
things, flips a gravity zone and opens a door -- all through ordinary I/O
connections on the panel brush -- and reads each back from the world
(engine.gui_bindings). Built by ``tools/make_gui_control_test_map.py``.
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

MAP = 'maps/gui_control_test.json'
PANEL = 'Control_Panel'


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


def test_the_map_is_the_one_the_tool_writes(tmp_path):
    out = tmp_path / 'gui_control_test.json'
    subprocess.run([sys.executable, repo_path('tools', 'make_gui_control_test_map.py'),
                    str(out)], check=True, cwd=REPO_ROOT, capture_output=True)
    assert json.loads(out.read_text(encoding='utf-8')) == _level()


def test_the_panel_is_wired_with_plain_io():
    level = _level()
    validate_level(level)
    panel = next(b for b in level['brushes'] if b.get('name') == PANEL)
    wires = {(c['output'], c['target'], c['input']) for c in panel['io_connections']}
    assert wires == {('OnPortals', 'Portal_A', 'Toggle'), ('OnSpawn', 'Spawner', 'Spawn'),
                     ('OnGravity', 'Gravity_Zone', 'FlipGravity'), ('OnDoor', 'door', 'Toggle')}


# --- Played -------------------------------------------------------------------

def _named(session, name):
    for brush in session.state.brushes:
        if brush.get('name') == name:
            return brush
    return next(t for t in session.state.things if t.properties.get('name') == name)


def _press(session, element, back=48.0):
    """Stand in front of the panel's *element*, aim at it, press use."""
    import glm
    brush = _named(session, PANEL)
    layout = gs.layout_for(brush, 'north')
    x, y, w, h = gs.find_element(layout, element)['rect']
    cw, ch = gs.canvas_size(layout)
    frame = gs.face_frame(brush, 'north', layout)
    point, normal = frame.point((x + w / 2) / cw, (y + h / 2) / ch), frame.normal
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
    assert focus is not None and focus[0] is brush, 'not aiming at the panel'
    hit = focus[5]
    assert hit is not None and gs.elements(focus[2])[hit[0]]['name'] == element
    session.step(1, use=True)
    session.step(2)


def _shows(session, element):
    """Whether the panel shows *element* now, and its text as drawn."""
    brush = _named(session, PANEL)
    layout = gs.layout_for(brush, 'north')
    lookup = gs.layout_lookup(layout, session.logic.gui_runtime.lookup())
    found = gs.find_element(layout, element)
    return gs.element_shown(found, lookup), gs.format_text(found.get('text', ''), lookup)


def _door_state(session):
    runtime = session.logic.mover_runtime
    brush = _named(session, 'door')
    i = next(i for i, b in runtime.doors if b is brush)
    return runtime.door_states[i]['state']


def test_the_panel_drives_portals_spawner_gravity_and_door(fio_session):
    session = fio_session(MAP).start_play()
    session.step(10)
    portal_a, portal_b = _named(session, 'Portal_A'), _named(session, 'Portal_B')
    assert not portal_a.is_active() and not portal_b.is_active()
    assert _shows(session, 'Portals_Closed')[0] and not _shows(session, 'Portals_Open')[0]
    assert _shows(session, 'Spawned')[1] == '0 / 3'
    assert _shows(session, 'Pull')[1] == 'PULL down'
    assert _shows(session, 'Door_State')[1] == 'closed'

    _press(session, 'Portals')                 # both linked portals open
    assert portal_a.is_active() and portal_b.is_active()
    assert _shows(session, 'Portals_Open')[0]

    things_before = len(session.state.things)
    _press(session, 'Spawn')
    assert len(session.state.things) == things_before + 1
    assert _shows(session, 'Spawned')[1] == '1 / 3'
    _press(session, 'Spawn')
    _press(session, 'Spawn')
    assert _shows(session, 'Spawned')[1] == '3 / 3'
    layout = gs.layout_for(_named(session, PANEL), 'north')
    spawn = gs.find_element(layout, 'Spawn')
    assert not gs.element_enabled(spawn, gs.layout_lookup(layout, session.logic.gui_runtime.lookup()))

    _press(session, 'Gravity')
    session.step(2)
    assert _named(session, 'Gravity_Zone').get('gravity_direction') == 'up'
    assert _shows(session, 'Pull')[1] == 'PULL up'

    _press(session, 'Door')
    session.step(10)
    assert _door_state(session) in ('opening', 'open')
    assert _shows(session, 'Door_State')[1] in ('opening', 'open')

    _press(session, 'Portals')                 # and closed again
    assert not portal_a.is_active() and not portal_b.is_active()


@pytest.mark.parametrize("mode", ["full", "delta"])
def test_a_save_keeps_what_play_did_to_the_screens(fio_session, tmp_path, mode):
    from engine.savegame import normalize_base_level
    session = fio_session(MAP).start_play()
    session.step(5)
    logic = session.logic
    panel = _named(session, PANEL)
    layout = gs.layout_for(panel, 'north')
    gs.apply_input(panel, 'setguitext', 'Title,ALL SYSTEMS GO')
    gs.apply_input(panel, 'hideelement', 'Door')
    gs.apply_input(panel, 'setguiparam', 'shift=night')
    base = normalize_base_level(_level()) if mode == "delta" else None
    path = str(tmp_path / f'gui.{mode}.fiosave')
    ok, why = logic.session_runtime.save_session(path, map_name="GUI", save_mode=mode,
                                                 base_level=base)
    assert ok, why
    gs.apply_input(panel, 'setguitext', 'Title,CHANGED SINCE')
    gs.apply_input(panel, 'showelement', 'Door')
    gs.apply_input(panel, 'setguiparam', 'shift=day')
    ok, why = logic.session_runtime.load_session(path, map_name="GUI", base_level=base)
    assert ok, why
    panel = _named(session, PANEL)
    layout = gs.layout_for(panel, 'north')
    assert gs.find_element(layout, 'Title')['text'] == 'ALL SYSTEMS GO'
    assert gs.find_element(layout, 'Door')['visible'] is False
    assert gs.params_of(layout)['shift'] == 'night'
    # What play never changed is the map's.
    assert gs.find_element(layout, 'Spawn')['text'] == 'SPAWN'
