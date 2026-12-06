"""The player in a gravity volume (engine.gravity_frame): its own physics
run in a frame whose -y is the volume's down."""

import math
from types import SimpleNamespace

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


def _run(player, state, ticks, move=None, brushes=BRUSHES):
    move = move or glm.vec3(0)

    def update(frame, zero_g, gravity):
        player.update(DT, move, False, False, brushes, gravity=gravity,
                      frame=frame, zero_g=zero_g)

    for _ in range(ticks):
        step_player(player, state, DT, -800.0, update)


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
    _run(player, GravityState(vol.down, 1.0, vol), 1, brushes=[west, east, FLOOR])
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


def test_no_gravity_volume_takes_the_players_own_path(monkeypatch):
    """Zero cost: no volume, no frame -- Player.update as it always was."""
    from engine.logic_player import LogicPlayer

    calls = []
    monkeypatch.setattr(gravity_frame, 'step_player',
                        lambda *a, **k: calls.append('framed'))
    player = Player(0, 0)
    seen = {}
    original = player.update

    def spy(*args, **kwargs):
        seen.update(kwargs)
        return original(*args, **kwargs)

    player.update = spy
    logic = SimpleNamespace(
        gravity_runtime=SimpleNamespace(active=False),
        game_state=SimpleNamespace(),
        collision_runtime=SimpleNamespace(_collision_brushes_cache=[FLOOR]),
        mover_runtime=SimpleNamespace(_mover_brush_list=[], _door_brush_list=[]),
        world_runtime=SimpleNamespace(terrain=None),
        session_runtime=SimpleNamespace(spatial_grid=None, physics_world=None,
                                        spawn_start=None),
        portal_runtime=None,
        editor_state=SimpleNamespace(world_epoch=0),
    )
    runtime = LogicPlayer(logic)
    runtime.player = player
    runtime.update_primary(DT, set(), 0.0, 0.0)
    assert calls == []
    assert 'frame' not in seen and 'zero_g' not in seen
