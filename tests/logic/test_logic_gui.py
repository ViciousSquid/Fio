"""Aiming at a GUI face and pressing it in play (engine.logic_gui)."""

import glm
import pytest

from engine import gui_surface as gs
from engine.logic_gui import LogicGui
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt         # editor.things (LogicState) needs PyQt5


class _Bag:
    pass


def _world(monkeypatch):
    from editor.things import LogicState
    brush = box_brush('Panel', pos=(0, 48, 0), size=(48, 64, 8), id='panel')
    brush.setdefault('textures', {})['south'] = gs.GUI_TEXTURE
    layout = gs.new_layout([384, 512])
    layout['elements'].append(gs.new_element('button', 'Floor3', [40, 170, 304, 64],
                                             enabled_if='lift.busy == false'))
    layout['elements'].append(gs.new_element('list', 'Logs', [40, 300, 304, 160],
                                             items=['one', 'two', 'three']))
    gs.set_layout(brush, 'south', layout)
    values = {'busy': False}
    monkeypatch.setitem(LogicState._persistent_registry, 'lift', values)
    fired = []
    logic = _Bag()
    logic.editor_state = _Bag()
    logic.editor_state.brushes = [brush]
    logic.editor_state.things = []
    logic.combat_runtime = _Bag()
    logic.collision_runtime = _Bag()
    logic.collision_runtime.collision_rows = lambda: None
    logic.io_manager = _Bag()
    logic.io_manager.fire_output = (
        lambda entity, name, value=None, activator_entity=None: fired.append((name, value)))
    logic.player_runtime = _Bag()
    logic.player_runtime.player = None
    gui = LogicGui(logic)
    frame = gs.face_frame(brush, 'south', layout)

    def look(x, y):
        point = frame.point(x / 384, y / 512)
        eye = point + frame.normal * 40
        logic.combat_runtime._aim = lambda: (glm.vec3(*eye), glm.normalize(glm.vec3(*(point - eye))))

    return gui, layout, values, fired, look


def test_use_on_a_screen_presses_the_button_and_is_the_screens_alone(monkeypatch):
    gui, _layout, _values, fired, look = _world(monkeypatch)
    look(190, 200)
    assert gui.tick(use_pressed=True) is True
    assert fired == [('OnGuiFocus', None), ('OnFloor3', None), ('OnGuiPress', 'Floor3')]
    key, _u, _v, hit, pressed = gui.published_focus()
    assert key == ('panel', 'south') and hit == (0, -1) and pressed


def test_a_greyed_out_button_fires_nothing_and_a_list_row_sends_its_text(monkeypatch):
    gui, layout, values, fired, look = _world(monkeypatch)
    values['busy'] = True
    look(190, 200)
    gui.tick(use_pressed=True)
    look(190, 300 + gs.list_row_height(layout['elements'][1], layout) * 1.5)
    gui.tick(use_pressed=True)
    assert fired == [('OnGuiFocus', None), ('OnLogsSelect', 'two'), ('OnGuiPress', 'Logs')]
    assert layout['elements'][1]['selected'] == 1


def test_looking_away_blurs_the_screen_and_frees_the_use_key(monkeypatch):
    gui, _layout, _values, fired, look = _world(monkeypatch)
    look(190, 200)
    gui.tick()
    look(3000, 3000)
    assert gui.tick(use_pressed=True) is False
    assert gui.published_focus() is None and fired[-1] == ('OnGuiBlur', None)


def _sounds(gui):
    sounds = []
    gui.logic.game_state = _Bag()
    gui.logic.game_state.queue_sound = sounds.append
    return sounds


def test_coming_onto_a_button_beeps_once_gently(monkeypatch):
    from engine.gameplay_sounds import GUI_BEEP_SOUND, GUI_BEEP_VOLUME
    gui, _layout, _values, _fired, look = _world(monkeypatch)
    sounds = _sounds(gui)
    look(190, 120)                      # the screen, but no button
    gui.tick()
    assert sounds == []
    look(190, 200)                      # onto the button: one beep
    gui.tick()
    look(200, 205)                      # still on it: no more
    gui.tick()
    assert sounds == [{'file': GUI_BEEP_SOUND, 'volume': GUI_BEEP_VOLUME}]
    assert GUI_BEEP_VOLUME < 1.0
    look(190, 120)                      # off it and back on: beeps again
    gui.tick()
    look(190, 200)
    gui.tick()
    assert len(sounds) == 2


def test_a_greyed_out_button_and_a_list_stay_silent(monkeypatch):
    gui, layout, values, _fired, look = _world(monkeypatch)
    sounds = _sounds(gui)
    values['busy'] = True
    look(190, 200)
    gui.tick()
    look(190, 300 + gs.list_row_height(layout['elements'][1], layout) * 1.5)
    gui.tick()
    assert sounds == []


def test_the_beep_is_a_short_quiet_sound_the_game_has():
    import os
    import wave
    from engine.gameplay_sounds import GUI_BEEP_SOUND, is_gameplay_sound
    path = os.path.join(os.path.dirname(__file__), '..', '..', 'assets', 'sounds',
                        GUI_BEEP_SOUND)
    with wave.open(path) as beep:
        assert beep.getnframes() / beep.getframerate() < 0.2
    # The engine's own: kept off the Asset Browser's Audio tab.
    assert is_gameplay_sound(GUI_BEEP_SOUND)


# --- Through a portal ------------------------------------------------------------

def _through_portal_world(monkeypatch, *, active=True):
    """The panel of _world, and an open portal pair: A at x=500 facing +z,
    and its partner B 56 units in front of the panel, facing it."""
    from editor.things import Portal
    from engine import portal_transform as pt
    from tests.helpers.worlds import make_thing
    gui, layout, values, fired, _look = _world(monkeypatch)
    a = make_thing(Portal, 'A', (500.0, 48.0, 0.0), portal_target='B',
                   rotation=[0.0, 0.0, 0.0], active=active)
    b = make_thing(Portal, 'B', (0.0, 48.0, -60.0), portal_target='A',
                   rotation=[0.0, 0.0, 0.0], active=active)
    portals = _Bag()
    portals.portal_things = [a, b]
    portals.portal_target_things = [b, a]
    gui.logic.portal_runtime = portals
    brush = gui.logic.editor_state.brushes[0]
    frame = gs.face_frame(brush, 'south', layout)

    def look(x, y):
        point = frame.point(x / 384, y / 512)
        on_b = (float(point[0]), float(point[1]), -60.0)
        on_a = pt.map_point(b.pos, b.get_basis(), a.pos, a.get_basis(), on_b)
        eye = (on_a[0], on_a[1], on_a[2] + 40.0)
        gui.logic.combat_runtime._aim = lambda: (
            glm.vec3(*eye), glm.normalize(glm.vec3(on_a[0] - eye[0], on_a[1] - eye[1],
                                                   on_a[2] - eye[2])))

    return gui, layout, fired, look


def test_a_screen_seen_through_an_open_portal_is_aimed_at_and_pressed(monkeypatch):
    gui, _layout, fired, look = _through_portal_world(monkeypatch)
    look(190, 200)
    assert gui.tick(use_pressed=True) is True
    assert fired == [('OnGuiFocus', None), ('OnFloor3', None), ('OnGuiPress', 'Floor3')]
    _key, u, v, hit, _pressed = gui.published_focus()
    assert hit == (0, -1)
    assert u == pytest.approx(190 / 384, abs=0.01) and v == pytest.approx(200 / 512, abs=0.01)


def test_a_closed_portal_shows_no_screen_behind_it(monkeypatch):
    gui, _layout, fired, look = _through_portal_world(monkeypatch, active=False)
    look(190, 200)
    assert gui.tick(use_pressed=True) is False
    assert fired == []


def test_the_reach_counts_the_way_to_the_portal_too(monkeypatch):
    gui, _layout, fired, look = _through_portal_world(monkeypatch)
    look(190, 200)
    # Stand back from A until the whole way is out of reach.
    origin, direction = gui.logic.combat_runtime._aim()
    far = origin - direction * (gs.USE_REACH - 60.0)
    gui.logic.combat_runtime._aim = lambda: (far, direction)
    assert gui.tick(use_pressed=True) is False
