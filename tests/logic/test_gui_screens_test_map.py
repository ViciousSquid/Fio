"""maps/gui_screens_test.json: GUIs on the screens of models (engine.gui_models).

Four Props whose models have a ``tools/gui`` screen: a CRT terminal, a flat
panel that switches a lamp and the kiosk's screen, a spare panel with no GUI
(dark in Play) and a portrait information kiosk with pages. Built by
``tools/make_gui_screens_test_map.py``.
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

MAP = 'maps/gui_screens_test.json'
SCREEN = 'screen'


def _level():
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        return json.load(handle)


def test_the_map_is_the_one_the_tool_writes(tmp_path):
    out = tmp_path / 'gui_screens_test.json'
    subprocess.run([sys.executable, repo_path('tools', 'make_gui_screens_test_map.py'),
                    str(out)], check=True, cwd=REPO_ROOT, capture_output=True)
    assert json.loads(out.read_text(encoding='utf-8')) == _level()


def test_three_props_carry_a_gui_and_the_spare_one_none():
    level = _level()
    validate_level(level)
    props = {t['properties']['name']: t for t in level['things'] if t['type'] == 'prop'}
    assert {name: p['properties']['model_path'] for name, p in props.items()} == {
        'Terminal': 'Retro_CRT_Monitor.obj', 'Status_Panel': 'Flat_Panel_Monitor.obj',
        'Spare_Monitor': 'Flat_Panel_Monitor.obj', 'Info_Kiosk': 'Info_Kiosk.obj'}
    held = {name for name, p in props.items() if p['properties'].get('gui_faces')}
    assert held == {'Terminal', 'Status_Panel', 'Info_Kiosk'}
    for name in held:
        assert list(props[name]['properties']['gui_faces']) == [SCREEN]
    # The CRT has its own bezel: the terminal GUI on it draws none.
    terminal = props['Terminal']['properties']['gui_faces'][SCREEN]
    assert gs.is_terminal(terminal) and terminal['bezel'] is False
    wires = {(c['output'], c['target'], c['input'])
             for c in props['Status_Panel']['io_connections']}
    assert wires == {('OnLights', 'Lamp', 'Toggle'), ('OnKiosk', 'Info_Kiosk', 'ToggleGui')}


# --- Played -------------------------------------------------------------------

def _named(session, name):
    return next(t for t in session.state.things if t.properties.get('name') == name)


def _aim_at(session, prop, u, v, back=60.0):
    """Stand in front of *prop*'s screen and aim at GUI point (u, v)."""
    import glm
    layout = gs.layout_for(prop, SCREEN)
    frame = gs.face_frame(prop, SCREEN, layout)
    point, normal = frame.point(u, v), frame.normal
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(point[0] + normal[0] * back, player.pos.y, point[2] + normal[2] * back)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    session.step(2)
    origin, _direction = session.logic.combat_runtime._aim()
    dx, dy, dz = (point[0] - origin.x, point[1] - origin.y, point[2] - origin.z)
    player.angle = math.atan2(dx, dz)
    player.pitch = math.atan2(dy, math.hypot(dx, dz))
    session.step(2)
    return session.logic.gui_runtime.focus


def _press(session, name, element):
    prop = _named(session, name)
    layout = gs.layout_for(prop, SCREEN)
    x, y, w, h = gs.find_element(layout, element)['rect']
    cw, ch = gs.canvas_size(layout)
    focus = _aim_at(session, prop, (x + w / 2) / cw, (y + h / 2) / ch)
    assert focus is not None and focus[0] is prop, f'not aiming at {name}'
    hit = focus[5]
    assert hit is not None and gs.elements(focus[2])[hit[0]]['name'] == element
    session.step(1, use=True)
    session.step(2)


def _shown(session, name, element):
    prop = _named(session, name)
    layout = gs.layout_for(prop, SCREEN)
    lookup = gs.layout_lookup(layout, session.logic.gui_runtime.lookup())
    return gs.element_shown(gs.find_element(layout, element), lookup)


def test_the_panel_switches_the_lamp_and_the_kiosk(fio_session):
    session = fio_session(MAP).start_play()
    session.step(5)
    lamp = _named(session, 'Lamp')
    kiosk = _named(session, 'Info_Kiosk')
    assert lamp.properties.get('state') == 'on'
    assert _shown(session, 'Status_Panel', 'Kiosk_On')
    _press(session, 'Status_Panel', 'Lights')
    assert lamp.properties.get('state') == 'off'
    _press(session, 'Status_Panel', 'Kiosk')         # ToggleGui on the kiosk Prop
    assert gs.layout_for(kiosk, SCREEN)['enabled'] is False
    assert _shown(session, 'Status_Panel', 'Kiosk_Off')
    assert not _shown(session, 'Status_Panel', 'Kiosk_On')
    # A screen switched off cannot be used.
    assert _aim_at(session, kiosk, 0.5, 0.6) is None
    _press(session, 'Status_Panel', 'Kiosk')
    assert gs.layout_for(kiosk, SCREEN)['enabled'] is True


def test_the_kiosk_goes_from_page_to_page(fio_session):
    session = fio_session(MAP).start_play()
    session.step(5)
    layout = gs.layout_for(_named(session, 'Info_Kiosk'), SCREEN)
    assert gs.current_page(layout) == 'Welcome'
    _press(session, 'Info_Kiosk', 'Show_Hours')
    assert gs.current_page(layout) == 'Hours'
    _press(session, 'Info_Kiosk', 'Hours_Back')
    _press(session, 'Info_Kiosk', 'Show_Map')
    assert gs.current_page(layout) == 'Map'


def test_the_terminal_reads_its_mail(fio_session):
    session = fio_session(MAP).start_play()
    session.step(5)
    terminal = _named(session, 'Terminal')
    layout = gs.layout_for(terminal, SCREEN)
    items = gs.find_element(layout, 'Items')
    x, y, w, h = items['rect']
    cw, ch = gs.canvas_size(layout)
    row_h = gs.list_row_height(items, layout)
    focus = _aim_at(session, terminal, (x + w / 2) / cw, (y + row_h * 0.5) / ch)
    assert focus is not None and focus[0] is terminal and focus[5] is not None
    session.step(1, use=True)
    session.step(2)
    assert gs.current_page(layout) != 'Index'


def test_the_spare_monitor_has_no_gui_to_aim_at(fio_session):
    session = fio_session(MAP).start_play()
    session.step(5)
    spare = _named(session, 'Spare_Monitor')
    assert gs.layout_for(spare, SCREEN) is None
    from engine import gui_models
    frame = gs.face_frame(spare, SCREEN)
    assert frame is not None and gui_models.screen_names(spare) == [SCREEN]
    import glm
    player = session.logic.player_runtime.player
    point = frame.point(0.5, 0.5)
    player.pos = glm.vec3(point[0] + frame.normal[0] * 60, player.pos.y,
                          point[2] + frame.normal[2] * 60)
    session.step(2)
    assert session.logic.gui_runtime.focus is None


@pytest.mark.parametrize("mode", ["full", "delta"])
def test_a_save_keeps_what_play_did_to_a_model_screen(fio_session, tmp_path, mode):
    from engine.savegame import normalize_base_level
    session = fio_session(MAP).start_play()
    session.step(5)
    logic = session.logic
    kiosk = _named(session, 'Info_Kiosk')
    gs.apply_input(kiosk, 'setguipage', 'Map')
    gs.apply_input(kiosk, 'setguitext', 'Map_Text,CLOSED TODAY')
    base = normalize_base_level(_level()) if mode == "delta" else None
    path = str(tmp_path / f'screens.{mode}.fiosave')
    ok, why = logic.session_runtime.save_session(path, map_name="Screens", save_mode=mode,
                                                 base_level=base)
    assert ok, why
    gs.apply_input(kiosk, 'setguipage', 'Welcome')
    gs.apply_input(kiosk, 'setguitext', 'Map_Text,OPEN')
    ok, why = logic.session_runtime.load_session(path, map_name="Screens", base_level=base)
    assert ok, why
    layout = gs.layout_for(_named(session, 'Info_Kiosk'), SCREEN)
    assert gs.current_page(layout) == 'Map'
    assert gs.find_element(layout, 'Map_Text')['text'] == 'CLOSED TODAY'
