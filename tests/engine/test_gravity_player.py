"""The player in a gravity volume (engine.gravity_frame): its own physics
run in a frame whose -y is the volume's down."""

import math

import glm
import numpy as np
import pytest

from engine import gravity_frame
from engine.gravity_frame import (carry_view_through, frame_for, step_player,
                                  view_basis, view_vectors)
from engine.gravity_volumes import DIRECTIONS, WORLD, GravityState, Volume
from engine.player import Player

DT = 1.0 / 60.0

CEILING = {'name': 'Ceil', 'pos': [0, 520, 0], 'size': [1000, 40, 1000]}
FLOOR = {'name': 'Floor', 'pos': [0, -20, 0], 'size': [1000, 40, 1000]}
WALL_E = {'name': 'WallE', 'pos': [520, 250, 0], 'size': [40, 500, 1000]}
BRUSHES = [CEILING, FLOOR, WALL_E]


def _volume(direction, **extra):
    brush = {'name': 'V', 'pos': [0, 250, 0], 'size': [1000, 500, 1000],
             'is_gravity_volume': True, 'gravity_direction': direction}
    brush.update(extra)
    return Volume(brush)


def _run(player, state, ticks, move=None, brushes=BRUSHES, grid=None):
    """*grid*: the spatial grid a turn is fitted against (None: always room)."""
    move = move or glm.vec3(0)

    def update(frame, zero_g, gravity):
        player.update(DT, move, False, False, brushes, gravity=gravity,
                      frame=frame, zero_g=zero_g)

    for _ in range(ticks):
        step_player(player, state, DT, -800.0, update, grid=grid)


def _grid(brushes):
    from engine.spatial_grid import SpatialGrid
    grid = SpatialGrid()
    grid.populate(list(brushes))
    return grid


@pytest.mark.parametrize('name', [n for n in DIRECTIONS if n != 'down'])
def test_each_frame_is_a_rotation_whose_down_is_the_volumes(name):
    frame = frame_for(DIRECTIONS[name])
    m = np.array(frame.m, dtype=float).reshape(3, 3)
    assert np.linalg.det(m) == pytest.approx(1.0)
    assert tuple(m @ (0.0, -1.0, 0.0)) == DIRECTIONS[name]
    assert np.allclose(m.T, np.array(frame.mt, dtype=float).reshape(3, 3))


def test_the_worlds_gravity_has_no_frame():
    assert frame_for(DIRECTIONS['down']) is None


def test_up_gravity_stands_the_player_on_the_ceiling():
    vol = _volume('up')
    player = Player(0, 250)
    _run(player, GravityState(vol.down, 1.0, vol), 240)
    assert player.gravity_frame is frame_for(DIRECTIONS['up'])
    assert player.on_ground
    assert player.ground_object is CEILING        # the brush, not a copy
    assert player.pos.y == pytest.approx(500.0 - player.height / 2.0, abs=0.05)
    eye, _forward, up = view_basis(player)
    assert tuple(up) == pytest.approx((0.0, -1.0, 0.0))
    assert eye.y < player.pos.y


def test_east_gravity_stands_the_player_on_the_east_wall():
    vol = _volume('east')
    player = Player(0, 250)
    _run(player, GravityState(vol.down, 1.0, vol), 240)
    assert player.on_ground and player.ground_object is WALL_E
    assert player.pos.x == pytest.approx(500.0 - player.height / 2.0, abs=0.05)


def test_walking_on_the_ceiling_goes_where_the_player_looks():
    vol = _volume('up')
    state = GravityState(vol.down, 1.0, vol)
    player = Player(0, 250, angle=0.0)
    _run(player, state, 120)
    start = glm.vec3(player.pos)
    forward = view_basis(player)[1]
    _run(player, state, 60, move=glm.vec3(0, 0, 1))
    moved = player.pos - start
    assert glm.dot(moved, forward) > 100.0
    assert player.on_ground


def test_turning_keeps_where_the_player_looks():
    vol = _volume('east')
    player = Player(0, 250, angle=0.3)
    player.pitch = 0.2
    before = view_vectors(player.angle, player.pitch, None)[0]
    _run(player, GravityState(vol.down, 1.0, vol), 1)
    after = view_vectors(player.angle, player.pitch, player.gravity_frame)[0]
    assert after == pytest.approx(before, abs=1e-6)


def test_the_view_rolls_round_to_the_new_up():
    vol = _volume('up')
    player = Player(0, 250)
    _run(player, GravityState(vol.down, 1.0, vol), 3)
    assert player.view_up is not None
    assert player.view_up[1] > -0.99          # still rolling
    _run(player, GravityState(vol.down, 1.0, vol), 60)
    assert player.view_up == pytest.approx((0.0, -1.0, 0.0))


def test_zero_g_floats_and_drifts():
    vol = _volume('up')
    player = Player(0, 250)
    y0 = float(player.pos.y)
    _run(player, GravityState(vol.down, 0.0, vol), 60, move=glm.vec3(0, 0, 1))
    assert not player.on_ground
    assert abs(float(player.pos.y) - y0) < 1.0
    assert glm.length(player.velocity) > 50.0


def test_leaving_the_volume_puts_the_player_back_on_the_worlds_path():
    vol = _volume('up')
    player = Player(0, 250)
    _run(player, GravityState(vol.down, 1.0, vol), 120)
    _run(player, WORLD, 240)
    assert player.gravity_frame is None and player.view_up is None
    assert player.on_ground and player.ground_object is FLOOR


def test_no_turn_without_room_the_pull_waits():
    # An 80-wide corridor along z: the hull stands upright in it (50 wide)
    # but not on its side (100 along x) -- so under 'east' gravity it does
    # not turn, and the pull pushes it toward the east wall meanwhile.
    west = {'name': 'W', 'pos': [-60, 250, 0], 'size': [40, 500, 2000]}
    east = {'name': 'E', 'pos': [60, 250, 0], 'size': [40, 500, 2000]}
    vol = _volume('east')
    player = Player(0, 0)
    player.pos = glm.vec3(0, 250, 0)
    brushes = [west, east, FLOOR]
    _run(player, GravityState(vol.down, 1.0, vol), 1, brushes=brushes, grid=_grid(brushes))
    assert player.gravity_frame is None
    assert player.velocity.x > 0.0


def test_a_portal_carries_the_whole_view_and_rolls_to_the_new_floor():
    vol = _volume('up')
    player = Player(0, 250, angle=0.0)
    player.pitch = 0.0
    # A portal pair that turns the view over (a half turn about +z).
    flip = lambda d: (-d[0], -d[1], d[2])                  # noqa: E731
    carry_view_through(player, flip, GravityState(vol.down, 1.0, vol))
    assert player.gravity_frame is frame_for(DIRECTIONS['up'])
    forward = view_vectors(player.angle, player.pitch, player.gravity_frame)[0]
    assert forward == pytest.approx((0.0, 0.0, 1.0), abs=1e-6)
    # Came out head-down, into a volume whose up is down: already upright.
    assert player.view_up == pytest.approx((0.0, -1.0, 0.0))


@pytest.mark.qt
def test_no_gravity_volume_takes_the_players_own_path(fio_session, monkeypatch):
    """Zero cost: no volume, no frame -- Player.update as it always was."""
    pytest.importorskip('PyQt5')
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room

    session = fio_session(level_data(
        brushes=room(), things=[make_thing(PlayerStart, 'start', (0, 8, 0))])).start_play()
    calls = []
    monkeypatch.setattr(gravity_frame, 'step_player',
                        lambda *a, **k: calls.append('framed'))
    player = session.logic.player_runtime.player
    seen, updates = {}, []
    original = player.update

    def spy(*args, **kwargs):
        seen.update(kwargs)
        updates.append(1)
        return original(*args, **kwargs)

    player.update = spy
    session.step(5)
    assert calls == [] and updates
    assert not session.logic.gravity_runtime.active
    assert 'frame' not in seen and 'zero_g' not in seen


def test_a_kinematic_tick_in_a_turned_frame_does_not_read_an_unwritten_push():
    """Physics off (Player.update's kinematic return) in a sideways volume:
    no push velocity was written, so none is carried out of the frame."""
    vol = _volume('east')
    player = Player(0, 250, physics_enabled=False)
    assert not hasattr(player, 'push_velocity')
    _run(player, GravityState(vol.down, 1.0, vol), 3, move=glm.vec3(0, 0, 1))
    assert player.gravity_frame is frame_for(DIRECTIONS['east'])
    assert not hasattr(player, 'push_velocity')


def test_a_physical_tick_carries_its_push_out_into_the_world():
    vol = _volume('east')
    player = Player(0, 250)
    _run(player, GravityState(vol.down, 1.0, vol), 5)
    # Falling toward the east wall: in the world that is +x.
    assert player.push_velocity.x > 0.0
    assert abs(player.push_velocity.y) < 1e-6
    held = player.push_velocity
    # A kinematic tick after it leaves the world's push as it was.
    player.physics_enabled = False
    _run(player, GravityState(vol.down, 1.0, vol), 1)
    assert player.push_velocity is held


def test_a_physics_balls_copy_in_a_turned_frame_is_still_a_ball():
    """The resolver lets nobody stand on a ball by its ``_ball_planes``
    marker: the frame's copy keeps it."""
    from engine.brush_placement import collision_shape_at
    from engine.physics.soma import ball_planes
    ball = {'pos': [0.0, 100.0, 0.0], 'size': [40.0, 40.0, 40.0], 'is_mover': True,
            'is_trigger': False, '_ball_planes': ball_planes(20.0)}
    frame = frame_for(DIRECTIONS['east'])
    copy, _local = frame.shape(ball, collision_shape_at(ball, None))
    assert copy['_ball_planes'] is ball['_ball_planes']
    assert gravity_frame.source_of(copy) is ball
    plain = {'name': 'Box', 'pos': [0.0, 100.0, 0.0], 'size': [40.0, 40.0, 40.0]}
    assert '_ball_planes' not in frame.box(plain)


def test_the_roll_never_hands_lookat_an_up_along_the_view():
    """Rolling round to an east wall, the eased up sweeps the plane the view
    looks along: on the tick it lines up with the view, lookAt is given the
    up the roll is heading for instead (the eye stays the displayed one)."""
    east = frame_for(DIRECTIONS['east'])
    start, goal = (0.0, 1.0, 0.0), east.up
    k = 10                                       # the tick the up meets the view
    t = k * DT / gravity_frame.ROLL_TIME
    forward = gravity_frame._rotate_towards(start, goal, (0.0, 0.0, 1.0),
                                            t * t * (3.0 - 2.0 * t))
    player = Player(0, 250)
    angle, pitch = gravity_frame.angles_of(forward, east)
    player.angle, player.pitch = angle, pitch
    player.gravity_frame = east
    player.view_up = start
    player._gravity_roll = [start, 0.0]
    seen = []
    for _ in range(int(gravity_frame.ROLL_TIME / DT) + 2):
        gravity_frame.advance_roll(player, DT)
        eye, fwd, up = view_basis(player)
        shown = player.view_up
        seen.append(abs(float(glm.dot(fwd, glm.normalize(glm.vec3(*shown))))))
        assert abs(float(glm.dot(fwd, up))) <= 0.999
        h = player.view_height
        assert tuple(eye) == pytest.approx((player.pos.x + shown[0] * h,
                                            player.pos.y + shown[1] * h,
                                            player.pos.z + shown[2] * h))
        m = glm.lookAt(eye, eye + fwd, up)
        assert all(math.isfinite(m[c][r]) for c in range(4) for r in range(4))
    assert max(seen) > 0.999                     # the case did come up
