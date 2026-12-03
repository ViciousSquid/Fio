"""A body held in the hands (Soma.hold): steered there, never put there.

Picked up, a body stays a body. Each step its velocity is made what follows
the hands, so it lags a fast swing and catches up, a wall stops it, it
shoves what is light, and the player neither bumps into it nor stands on it.
Let go it keeps a little of how it moved; thrown it leaves at the throw.
"""

import numpy as np
import pytest

from engine.physics.soma import Soma
from engine.spatial_grid import SpatialGrid
from tests.physics.test_dynamic_bodies import (
    DRUM_SIZE, _drum_brush, _floor, _player, _prop)

TICK = 1.0 / 60.0
HANDS = np.array([0.0, 60.0, 0.0])


def _world(*statics):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(statics) or [_floor()])
    return Soma(grid)


def _held(world, prop, hands, ticks, turn=0.0, player=None):
    for _ in range(ticks):
        world.hold(prop, hands, turn)
        world.step(TICK, player)


def _centre(world, prop):
    return np.array(world.get_body(prop).position, dtype=float)


def _setup(*props, statics=()):
    world = _world(*statics)
    world.rebuild([_drum_brush(prop) for prop in props])
    world.step(TICK)
    return world


def test_a_body_picked_up_is_brought_to_the_hands_and_kept_there():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    assert world.hold(prop, HANDS) is True
    assert world.hold(prop, HANDS) is False          # already held
    _held(world, prop, HANDS, 60)
    assert world.is_held(prop)
    assert world.hold_gap(prop) < 0.5
    assert prop.pos == pytest.approx(list(HANDS), abs=0.5)
    # Held up, not falling: it stays put a while longer.
    _held(world, prop, HANDS, 60)
    assert prop.pos == pytest.approx(list(HANDS), abs=0.5)
    assert world.get_body(prop).awake


def test_a_held_body_lags_a_fast_swing_and_catches_up():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    _held(world, prop, HANDS, 60)
    lags = []
    for k in range(1, 16):
        hands = HANDS + [40.0 * k, 0.0, 0.0]          # 2400 units a second
        _held(world, prop, hands, 1)
        lags.append(world.hold_gap(prop))
    assert max(lags) > 10.0                           # behind the hands
    _held(world, prop, hands, 60)
    assert world.hold_gap(prop) < 0.5                 # and with them again


def test_a_heavier_body_follows_the_hands_more_slowly():
    def lag(mass):
        prop = _prop((0.0, 0.0, 0.0), mass=mass)
        world = _setup(prop)
        _held(world, prop, HANDS, 60)
        _held(world, prop, HANDS + [200.0, 0.0, 0.0], 6)
        return world.hold_gap(prop)
    assert lag(1.0) < lag(4.0) < lag(9.0)


def test_a_wall_stops_a_held_body_and_kept_behind_it_it_slips_from_the_hands():
    wall = _floor((150.0, 200.0, 0.0), (100.0, 400.0, 400.0))   # faces x = 100
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop, statics=(_floor(), wall))
    _held(world, prop, HANDS, 30)
    beyond = HANDS + [300.0, 0.0, 0.0]                # through the wall
    _held(world, prop, beyond, 90)
    right = _centre(world, prop)[0] + DRUM_SIZE[0] * 0.5
    assert right <= 100.0 + 0.5                       # at the wall, not in it
    assert world.hold_gap(prop) > 150.0               # what the hands' owner breaks on


def test_let_go_it_keeps_no_more_than_the_drop_speed():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    _held(world, prop, HANDS, 30)
    for k in range(1, 6):
        _held(world, prop, HANDS + [30.0 * k, 0.0, 0.0], 1)
    world.let_go(prop)
    assert not world.is_held(prop)
    speed = np.linalg.norm(world.get_body(prop).velocity)
    assert 0.0 < speed <= Soma.DROP_SPEED + 1e-6
    for _ in range(120):
        world.step(TICK)
    assert prop.pos[1] == pytest.approx(0.0, abs=0.6)   # fell back to the floor


def test_thrown_it_leaves_at_the_throw():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    _held(world, prop, HANDS, 30)
    world.let_go(prop, [600.0, 0.0, 0.0])
    world.step(TICK)
    assert world.get_body(prop).velocity[0] > 500.0
    for _ in range(30):
        world.step(TICK)
    assert prop.pos[0] > 200.0


def test_a_held_body_turns_with_the_hands():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    _held(world, prop, HANDS, 30)
    _held(world, prop, HANDS, 60, turn=90.0)
    assert prop.properties['rotation'][1] == pytest.approx(90.0, abs=1.0)
    assert abs(prop.properties['rotation'][0]) < 1.0
    assert abs(prop.properties['rotation'][2]) < 1.0


def test_a_barrel_on_its_side_is_stood_up_in_the_hands():
    barrel = _prop((0.0, 0.0, 0.0), topples=True, rotation=[0.0, 0.0, 90.0])
    world = _setup(barrel)
    assert world.get_body(barrel).toppled
    _held(world, barrel, HANDS, 60)
    assert not world.get_body(barrel).toppled


def test_the_player_neither_bumps_into_nor_stands_on_what_it_holds():
    prop = _prop((0.0, 0.0, 0.0))
    world = _setup(prop)
    player = _player(x=0.0, vx=0.0)
    _held(world, prop, HANDS, 30)
    assert world.player_colliders(player) == []
    # Held inside the player's box, it is not moved out of it.
    _held(world, prop, [0.0, 40.0, 0.0], 30, player=player)
    assert prop.pos == pytest.approx([0.0, 40.0, 0.0], abs=0.5)


def test_a_held_body_swung_into_a_light_one_shoves_it():
    held = _prop((0.0, 0.0, 0.0))
    other = _prop((120.0, 0.0, 0.0))
    world = _setup(held, other)
    _held(world, held, [0.0, 0.0, 0.0], 10)
    _held(world, held, [200.0, 0.0, 0.0], 30)
    assert other.pos[0] > 130.0


def test_a_heavier_body_is_thrown_less_far():
    """Fire throws with the same effort whatever is held: the throw's speed
    falls with the square root of the mass, so the distance falls with it."""
    import glm
    from types import SimpleNamespace
    from engine.prop_runtime import PropSession

    def distance(mass):
        prop = _prop((0.0, 0.0, 0.0), mass=mass, carry_enabled=True)
        world = _setup(prop)
        _held(world, prop, HANDS, 30)
        player = SimpleNamespace(angle=np.pi / 2, pitch=0.3, velocity=glm.vec3(0.0))
        logic = SimpleNamespace(player_runtime=SimpleNamespace(player=player),
                                session_runtime=SimpleNamespace(physics_world=world))
        session = PropSession.__new__(PropSession)
        session.logic, session.held, session._held_stuck = logic, prop, 0.0
        session._fire = lambda *args: None
        assert session.throw()
        assert session.held is None and not world.is_held(prop)
        for _ in range(240):
            world.step(TICK)
        return prop.pos[0]

    light, middle, heavy = distance(1.0), distance(3.0), distance(9.0)
    assert light > middle > heavy > 0.0
    assert light > 2.5 * heavy
