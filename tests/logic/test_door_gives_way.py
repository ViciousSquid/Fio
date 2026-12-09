"""Doors give way to a player in their way.

A door used to move straight into the player, whose collision then pushed
them out by the smallest overlap -- for a door closing across a doorway, down
through the floor and out of the world. Now a closing door turns back and
opens again, and an opening one waits until the way is clear.
Elevator_Test's Door_F1: 128 wide (x -64..64), 8 deep (z 204..212), 176
tall, sliding east to open.
"""

import json

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

pytestmark = pytest.mark.qt

from tests.helpers.paths import repo_path                           # noqa: E402

MAP = 'maps/Elevator_Test.json'
DOORWAY = (0.0, 208.0)


def _level(**door):
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        level = json.load(handle)
    brush = next(b for b in level['brushes'] if b.get('name') == 'Door_F1')
    brush.update(door_locked=False, **door)
    return level


def _door(session):
    return next(b for b in session.state.brushes if b.get('name') == 'Door_F1')


def _input(session, name):
    door = _door(session)
    session.logic.io_manager._execute_input('Door_F1', name, '', 'test', target_id=door['id'])


def _state(session):
    runtime = session.logic.mover_runtime
    index = next(i for i, b in runtime.doors if b is _door(session))
    return runtime.door_states[index]['state']


def _place(session, x, z):
    import glm
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, player.height / 2.0 + 0.5, z)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    session.step(20)                    # settle on the floor
    return player


def _open(session):
    _input(session, 'Open')
    session.step(120)
    assert _state(session) == 'open'


def test_a_door_closing_on_a_player_in_its_doorway_opens_again(fio_session):
    session = fio_session(_level()).start_play()
    session.step(5)
    _open(session)
    player = _place(session, *DOORWAY)
    floor_y = float(player.pos.y)
    opened = []
    session.logic.io_manager.fire_output, real = (
        lambda brush, output, *a, **k: (opened.append(output) if brush is _door(session) else None,
                                        real(brush, output, *a, **k))[1],
        session.logic.io_manager.fire_output)

    _input(session, 'Close')
    for _ in range(180):
        session.step(1)
        assert float(player.pos.y) == pytest.approx(floor_y, abs=0.5)
        assert (float(player.pos.x), float(player.pos.z)) == pytest.approx(DOORWAY, abs=0.5)
    assert _state(session) == 'open'
    assert 'OnOpen' in opened

    # Out of the doorway, it closes.
    _place(session, 0.0, 300.0)
    _input(session, 'Close')
    session.step(120)
    assert _state(session) == 'closed'


def test_a_door_coming_down_on_a_player_goes_back_up(fio_session):
    session = fio_session(_level(door_direction='up', door_distance=176.0)).start_play()
    session.step(5)
    _open(session)
    player = _place(session, *DOORWAY)
    floor_y = float(player.pos.y)
    _input(session, 'Close')
    for _ in range(180):
        session.step(1)
        assert float(player.pos.y) == pytest.approx(floor_y, abs=0.5)
    assert _state(session) == 'open'


def test_a_door_opening_into_a_player_waits_for_them(fio_session):
    # Sliding south into the hallway, to z 84..92.
    session = fio_session(_level(door_direction='south')).start_play()
    session.step(5)
    player = _place(session, 0.0, 120.0)
    floor_y = float(player.pos.y)
    _input(session, 'Open')
    session.step(120)
    assert float(player.pos.y) == pytest.approx(floor_y, abs=0.5)
    assert float(player.pos.z) == pytest.approx(120.0, abs=0.5)
    assert _state(session) == 'stopped'

    _place(session, 200.0, 0.0)
    session.step(120)
    assert _state(session) == 'open'


def test_a_player_against_its_face_is_not_in_its_way(fio_session):
    session = fio_session(_level()).start_play()
    session.step(5)
    _open(session)
    player = _place(session, 0.0, 212.0 + 25.0 + 0.001)
    _input(session, 'Close')
    session.step(120)
    assert _state(session) == 'closed'
    assert float(player.pos.y) > 0.0
