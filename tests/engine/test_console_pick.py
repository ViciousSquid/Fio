"""The console's ``pick`` (editor/console_commands.py) on a real play view.

``pick`` freezes the world without the pause menu and arms a click; the click
selects a monster, door or mover, whose name and UUID the 3D view shows. What
is typed then (kill, unkill, clone, debug; open, close; fire) is only queued:
it happens when the console closes, as the world resumes.
"""

import os

import glm
import pytest

pytest.importorskip("PyQt5", reason="the console and the play view are Qt")

from PyQt5.QtCore import QEvent, QPoint, Qt          # noqa: E402
from PyQt5.QtGui import QKeyEvent, QMouseEvent       # noqa: E402

from editor.things import Monster                    # noqa: E402
from engine.actor_pick import NO_SLOT, pick_moving_brush, pick_target  # noqa: E402
from engine.entity_table import EntityTable          # noqa: E402
from engine.render_table import RenderTable          # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

pytestmark = pytest.mark.qt

EAST = (1.0, 0.0, 0.0)
EYE = (0.0, 64.0, 0.0)


def _monster(name, pos):
    return make_thing(Monster, name, pos, sprite_width=128, sprite_height=128,
                      health=50)


def _door(name, pos, **props):
    return box_brush(name, pos, (16, 128, 128), is_door=True, **props)


# ---------------------------------------------------------------------------
# the picker: doors and movers as well as actors
# ---------------------------------------------------------------------------

def _tables(things=(), brushes=()):
    entities = EntityTable()
    entities.begin_frame(list(things), 1)
    walls = RenderTable()
    walls.begin_frame(list(brushes), 1)
    return entities, walls


def test_a_door_in_front_is_picked_and_a_wall_in_front_hides_it():
    door = _door("door1", (300, 64, 0))
    entities, walls = _tables(brushes=[door])
    row, t = pick_moving_brush(EYE, EAST, walls)
    assert walls.brushes[row] is door and t == pytest.approx(292.0)

    wall = box_brush("wall", (200, 64, 0), (16, 256, 512))
    entities, walls = _tables(brushes=[wall, door])
    assert pick_moving_brush(EYE, EAST, walls)[0] == NO_SLOT


def test_a_plain_wall_is_not_a_moving_brush():
    entities, walls = _tables(brushes=[box_brush("wall", (300, 64, 0), (16, 256, 512))])
    assert pick_moving_brush(EYE, EAST, walls)[0] == NO_SLOT


def test_whichever_is_nearer_wins_between_an_actor_and_a_mover():
    mover = box_brush("lift", (600, 64, 0), (16, 128, 128), is_mover=True)
    near_monster = _monster("m1", (300, 64, 0))
    entities, walls = _tables([near_monster], [mover])
    kind, index = pick_target(EYE, EAST, entities, walls)
    assert kind == 'actor' and entities.things[index] is near_monster

    far_monster = _monster("m2", (900, 64, 0))
    entities, walls = _tables([far_monster], [mover])
    kind, index = pick_target(EYE, EAST, entities, walls)
    assert kind == 'brush' and walls.brushes[index] is mover


def test_nothing_in_the_way_picks_nothing():
    entities, walls = _tables()
    assert pick_target(EYE, EAST, entities, walls) is None


# ---------------------------------------------------------------------------
# the console command on a real play view
# ---------------------------------------------------------------------------

@pytest.fixture
def play(qt_app):
    from editor.main_window import MainWindow
    from engine.logic_thread import LogicThread

    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    hosts = []

    def build(things=(), brushes=()):
        host = MainWindow(root)
        host.state.things.extend(things)
        host.state.brushes.extend(brushes)
        view = host.view_3d
        view.play_mode = True
        view.resize(200, 200)
        view.projection_matrix = glm.perspective(glm.radians(60.0), 1.0, 1.0, 10000.0)
        view.view_matrix = glm.lookAt(glm.vec3(*EYE), glm.vec3(1.0, 64.0, 0.0),
                                      glm.vec3(0, 1, 0))
        logic = LogicThread(view.game_state, host.state)
        view.logic_thread = logic
        hosts.append((host, logic))
        logic.render_runtime.prepare_render_state()
        assert view.game_state.request_swap() is True
        qt_app.processEvents()
        return host, view, logic

    yield build

    for host, logic in hosts:
        logic.stop()
        host.unsaved_changes = False
        host.close()
        host.deleteLater()
    qt_app.processEvents()


def _click_centre(view):
    pos = QPoint(view.width() // 2, view.height() // 2)
    view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, pos, Qt.LeftButton,
                                     Qt.LeftButton, Qt.NoModifier))


def _console(host, line):
    host.console_handler.handle_command(line)


def _close_console(view):
    view._close_console_overlay()


def _pick(host, view):
    _console(host, "pick")
    _close_console(view)          # typing `pick` in the in-game console closes it
    _click_centre(view)


def test_pick_freezes_without_the_pause_menu_and_shows_name_and_uuid(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _console(host, "pick")
    assert logic.session_runtime.world_paused
    assert not logic.session_runtime.pause_menu_open
    assert view.pause_menu is None
    _close_console(view)
    assert logic.session_runtime.world_paused          # still waiting for the click
    _click_centre(view)
    handler = host.console_handler
    assert handler.pick_selected is monster
    assert host.primary_selection() is monster        # SELECTED in the editor
    name, uuid, commands = view.console_pick_label
    assert name == "monster3"
    assert uuid == monster.properties['id'] and uuid
    assert commands == "kill, unkill, clone or debug"
    assert logic.session_runtime.world_paused          # frozen until the console closes


def test_kill_happens_only_when_the_console_closes(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _pick(host, view)
    _console(host, "kill")
    # Typed, but nothing has happened yet.
    assert monster.properties['health'] == 50 and not monster.properties.get('dead')
    assert monster in host.state.things                 # `kill` is not delete here
    _close_console(view)
    assert monster.properties['health'] == 0 and monster.properties['dead'] is True
    assert monster in host.state.things
    assert not logic.session_runtime.world_paused
    assert view.console_pick_label is None
    assert host.console_handler.pick_selected is None


def test_unkill_brings_a_dead_monster_back(play):
    monster = _monster("monster3", (500, 64, 0))
    monster.properties.update(health=0, dead=True)
    host, view, logic = play([monster])
    _pick(host, view)
    _console(host, "unkill")
    assert monster.properties['dead'] is True
    _close_console(view)
    assert monster.properties['dead'] is False and monster.properties['health'] > 0


def test_clone_is_32_units_away_with_its_own_uuid(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _pick(host, view)
    _console(host, "clone")
    assert len(host.state.things) == 1
    _close_console(view)
    clone, = [t for t in host.state.things if t is not monster]
    assert isinstance(clone, Monster)
    assert clone.pos == pytest.approx([532.0, 64.0, 0.0])
    assert clone.properties['id'] != monster.properties['id']
    assert clone.properties['name'] != "monster3"
    assert clone in logic.session_runtime.session_things    # gone when Play stops


def test_debug_opens_monster_debug_on_that_monster(play):
    other = _monster("monster1", (500, 64, 300))
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([other, monster])
    _pick(host, view)
    _console(host, "debug")
    assert getattr(host, '_monster_debug_window', None) is None
    _close_console(view)
    window = host._monster_debug_window
    assert window.isVisible()
    table = window.tables['Perception']
    assert table.item(table.currentRow(), 0).text() == "monster3"
    window.hide()


def test_open_opens_a_door_when_the_console_closes(play):
    door = _door("door1", (300, 64, 0))
    host, view, logic = play(brushes=[door])
    _pick(host, view)
    handler = host.console_handler
    assert handler.pick_selected is door
    assert view.console_pick_label[2] == "open or close"
    _console(host, "open")
    assert not logic.mover_runtime.door_states
    _close_console(view)
    state, = logic.mover_runtime.door_states.values()
    assert state['state'] == 'opening'


def test_fire_starts_a_mover(play):
    lift = box_brush("lift", (300, 64, 0), (16, 128, 128), is_mover=True, start_on=False)
    host, view, logic = play(brushes=[lift])
    _pick(host, view)
    assert view.console_pick_label[2] == "fire"
    _console(host, "fire")
    assert lift.get('start_on') is False
    _close_console(view)
    assert lift.get('start_on') is True


def test_a_word_that_does_not_fit_is_refused_and_kill_still_deletes_after(play):
    door = _door("door1", (300, 64, 0))
    monster = _monster("monster9", (500, 64, 400))
    host, view, logic = play([monster], [door])
    _pick(host, view)
    _console(host, "kill")                              # a door cannot be killed
    _close_console(view)
    assert door in host.state.brushes
    # Out of pick mode `kill <name>` is delete again.
    _console(host, "kill monster9")
    assert monster not in host.state.things


def test_escape_or_pick_again_resumes_and_applies(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _pick(host, view)
    _console(host, "kill")
    view.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_Escape, Qt.NoModifier))
    assert monster.properties['dead'] is True
    assert not logic.session_runtime.world_paused
    assert view.pause_menu is None                      # Esc did not open the pause menu

    _pick(host, view)
    _console(host, "unkill")
    _console(host, "pick")                              # pick again: resume
    assert monster.properties['dead'] is False
    assert not logic.session_runtime.world_paused


def test_cancelling_the_click_resumes_with_nothing_done(play):
    monster = _monster("monster3", (500, 64, 0))
    host, view, logic = play([monster])
    _console(host, "pick")
    _close_console(view)
    view.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_Escape, Qt.NoModifier))
    assert not logic.session_runtime.world_paused
    assert host.console_handler.pick_selected is None
    assert monster.properties['health'] == 50


def test_pick_is_refused_outside_play_and_from_map_logic(play):
    host, view, logic = play()
    view.play_mode = False
    _console(host, "pick")
    assert host.console_handler.pick_selected is None
    assert not logic.session_runtime.world_paused
    view.play_mode = True
    host.console_handler.handle_command("pick", from_map=True)
    assert not logic.session_runtime.world_paused
