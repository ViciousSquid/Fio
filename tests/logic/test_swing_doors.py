"""Swinging doors: the one door brush, in ``door_mode`` 'swing', turns about
a vertical hinge at one end of its leaf, like a real door, instead of sliding.

Elevator_Test's Door_F1_W, the west leaf of floor 1's shaft doors: 128 wide
(x -128..0), 8 deep (z 204..212), 176 tall. Made a swinging door hung from
its west end (x -128), it opens away from the player.
"""

import json
import math

import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

pytestmark = pytest.mark.qt

from engine import brush_placement                                    # noqa: E402
from engine.mover_table import swing_settings, travel_range          # noqa: E402
from tests.helpers.paths import repo_path                           # noqa: E402

MAP = 'maps/Elevator_Test.json'
DOOR = 'Door_F1_W'


def _level(**door):
    with open(repo_path(*MAP.split('/')), encoding='utf-8') as handle:
        level = json.load(handle)
    brush = next(b for b in level['brushes'] if b.get('name') == DOOR)
    brush.update(door_locked=False, door_mode='swing', door_hinge='min',
                 door_speed=200.0, **door)
    return level


def _door(session):
    return next(b for b in session.state.brushes if b.get('name') == DOOR)


def _input(session, name):
    door = _door(session)
    session.logic.io_manager._execute_input(DOOR, name, '', 'test', target_id=door['id'])


def _state(session):
    runtime = session.logic.mover_runtime
    index = next(i for i, b in runtime.doors if b is _door(session))
    return runtime.door_states[index]


def _stand(session, x, z):
    import glm
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, player.height / 2.0 + 0.5, z)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    session.step(10)
    return player


def _box(session):
    cx, cy, cz, hx, hy, hz = brush_placement.world_box(_door(session))
    return (cx, cz), (hx, hz)


def test_a_swinging_door_turns_about_its_hinge_away_from_the_player(fio_session):
    session = fio_session(_level()).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)               # north of it (+z)
    (cx, cz), (hx, hz) = _box(session)
    assert (cx, cz) == pytest.approx((-64.0, 208.0))
    _input(session, 'Open')
    session.step(120)
    assert _state(session)['state'] == 'open'
    (cx, cz), (hx, hz) = _box(session)
    # Turned a quarter about the hinge at x -128 on its south face (z 204):
    # the leaf now runs south from there, 8 wide in x, 128 long in z.
    assert (hx, hz) == pytest.approx((4.0, 64.0), abs=1e-6)
    assert cx == pytest.approx(-128.0 + 4.0, abs=1e-6)
    assert cz == pytest.approx(204.0 - 64.0, abs=1e-6)


def test_from_the_other_side_it_opens_the_other_way(fio_session):
    session = fio_session(_level()).start_play()
    session.step(5)
    _stand(session, -64.0, 120.0)               # south of it
    _input(session, 'Open')
    session.step(120)
    (cx, cz), (hx, hz) = _box(session)
    assert cz == pytest.approx(212.0 + 64.0, abs=1e-6)


def test_a_fixed_side_always_opens_that_way(fio_session):
    session = fio_session(_level(door_swing_side='positive')).start_play()
    session.step(5)
    _stand(session, -64.0, 420.0)               # north, clear of its sweep; it opens north
    _input(session, 'Open')
    session.step(120)
    (cx, cz), _ = _box(session)
    assert cz == pytest.approx(212.0 + 64.0, abs=1e-6)


def test_it_waits_for_a_player_in_its_sweep(fio_session):
    session = fio_session(_level(door_swing_side='positive')).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)               # where it would swing through
    _input(session, 'Open')
    session.step(120)
    assert _state(session)['state'] == 'stopped'
    _stand(session, -64.0, 420.0)               # out of the way: on it goes
    session.step(120)
    assert _state(session)['state'] == 'open'


def test_it_closes_back_to_where_it_was_authored(fio_session):
    session = fio_session(_level(open_time=0.2)).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)
    _input(session, 'Open')
    session.step(240)
    assert _state(session)['state'] == 'closed'
    (cx, cz), (hx, hz) = _box(session)
    assert (cx, cz, hx, hz) == pytest.approx((-64.0, 208.0, 64.0, 4.0), abs=1e-6)


def test_its_speed_is_its_free_edges(fio_session):
    session = fio_session(_level()).start_play()
    state = None
    session.step(5)
    state = _state(session)
    assert state['distance'] == pytest.approx(128.0 * math.pi / 2.0)


def test_swing_settings_and_travel_range():
    leaf = {'pos': [0.0, 50.0, 0.0], 'size': [128.0, 100.0, 8.0], 'is_door': True,
            'door_mode': 'swing'}
    assert swing_settings(leaf) == (90.0, -1, 0)
    assert swing_settings(dict(leaf, door_mode='slide')) is None
    assert swing_settings(dict(leaf, door_hinge='max', door_swing_angle=400,
                               door_swing_side='negative')) == (180.0, 1, -1)
    lo, hi, turns, reach = travel_range(leaf)
    assert turns
    assert lo[0] <= -128.0 and hi[0] >= 128.0 and lo[2] <= -128.0 and hi[2] >= 128.0


def test_the_editor_preview_pose_is_the_one_in_play(fio_session):
    from engine.mover_table import swing_pose
    session = fio_session(_level()).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)               # opens south (side -1)
    _input(session, 'Open')
    session.step(120)
    centre, angle = swing_pose(_door(session), 1.0, side=-1.0)
    cx, cy, cz, *_ = brush_placement.world_box(_door(session))
    assert (cx, cz) == pytest.approx((centre[0], centre[2]), abs=1e-6)
    assert abs(angle) == pytest.approx(90.0)


def _published_rot(session):
    """The swinging leaf's (axis, angle) and centre in the frame handed to
    the renderer."""
    session.publish()
    with session.render_state() as frame:
        table = frame.render_table
        slot = table._slot_of_obj[id(_door(session))]
        return table.rot[slot].tolist(), table.bounds[slot, :3].tolist()


def test_the_renderer_is_handed_the_leaf_turned_on_its_hinge(fio_session):
    # Every door row held by the render table, so the rows are read as a
    # slice: the case that once failed to publish at all.
    session = fio_session(_level()).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)
    rot, centre = _published_rot(session)
    assert rot[3] == 0.0
    _input(session, 'Open')
    session.step(120)
    rot, centre = _published_rot(session)
    assert rot[:3] == [0.0, 1.0, 0.0] and abs(rot[3]) == pytest.approx(90.0)
    assert (centre[0], centre[2]) == pytest.approx((-124.0, 140.0), abs=1e-4)


def _door_sounds(session):
    from engine.gameplay_sounds import DOOR_SLIDE_SOUND, DOOR_SWING_SOUND
    return [s for s in session.logic.game_state.consume_sounds()
            if s.get('file') in (DOOR_SWING_SOUND, DOOR_SLIDE_SOUND)]


def test_a_swinging_door_creaks_as_it_starts_to_open_and_not_as_it_closes(fio_session):
    from engine.gameplay_sounds import DOOR_SWING_SOUND
    session = fio_session(_level(open_time=0.5)).start_play()
    session.step(5)
    _stand(session, -64.0, 300.0)
    _door_sounds(session)
    _input(session, 'Open')
    session.step(5)
    heard = _door_sounds(session)
    assert [s['file'] for s in heard] == [DOOR_SWING_SOUND]
    # Heard from the leaf, where it stands.
    assert heard[0]['position'][0] == pytest.approx(-64.0, abs=2.0)
    assert heard[0]['position'][2] == pytest.approx(208.0, abs=2.0)
    session.step(300)
    assert _state(session)['state'] == 'closed'
    assert _door_sounds(session) == []


def test_a_sliding_door_sounds_each_time_it_starts_to_open_or_close(fio_session):
    from engine.gameplay_sounds import DOOR_SLIDE_SOUND
    level = _level(open_time=0.5)
    brush = next(b for b in level['brushes'] if b.get('name') == DOOR)
    brush['door_mode'] = 'slide'
    session = fio_session(level).start_play()
    session.step(5)
    _stand(session, -64.0, 400.0)
    _door_sounds(session)
    _input(session, 'Open')
    session.step(5)
    assert [s['file'] for s in _door_sounds(session)] == [DOOR_SLIDE_SOUND]
    session.step(300)
    assert _state(session)['state'] == 'closed'
    assert [s['file'] for s in _door_sounds(session)] == [DOOR_SLIDE_SOUND]
