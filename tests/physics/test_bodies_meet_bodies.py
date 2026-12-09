"""Bodies meeting bodies (Soma; see test_soma_solver.py for its contact
solver).

To an awake body another body is one more box in its way: something to stop
at, to rest on. Unlike a wall it can be moved -- knocked on by the momentum
the two share -- and when it goes, what rested on it wakes and falls.
"""
import math
import random

import glm
import pytest

from engine.physics.soma import Soma
from engine.spatial import set_authored_flag
from tests.physics.test_dynamic_bodies import (
    DRUM_SIZE, _drum_brush, _floor, _player, _prop, _run, _world)

WIDTH = DRUM_SIZE[0]
HEIGHT = DRUM_SIZE[1]
SLIDES = {'friction': 0.0, 'linear_damping': 0.0}


def _build(*props):
    world = _world(_floor())
    world.rebuild([_drum_brush(prop) for prop in props])
    world.step(1.0 / 60.0)
    return world


def _speed(world, prop, axis=0):
    return world.get_body(prop).velocity[axis]


def test_a_body_dropped_on_another_comes_to_rest_on_it():
    below = _prop()
    above = _prop((5.0, 200.0, 0.0))
    world = _build(below, above)
    world.wake(above)
    _run(world, 300)

    assert above.pos[1] == pytest.approx(HEIGHT, abs=1e-3)
    assert below.pos[1] == pytest.approx(0.0, abs=1e-3)
    assert world.get_body(above).awake is False


def test_bodies_dropped_together_pile_up_and_all_come_to_rest():
    """Thirty drums dropped one after another onto the same spot: they
    tumble off each other and spread, some coming to rest on others, and
    every one comes to rest -- on the floor, not in it, and not inside
    another past the depth a resting contact keeps."""
    rng = random.Random(3)
    props = [_prop((rng.uniform(-60.0, 60.0), 100.0 + 80.0 * k, rng.uniform(-60.0, 60.0)))
             for k in range(30)]
    world = _build(*props)
    for prop in props:
        world.wake(prop)
    _run(world, 1500)

    assert not any(world.get_body(prop).awake for prop in props)
    assert min(prop.pos[1] for prop in props) == pytest.approx(0.0, abs=1e-3)
    assert any(world.get_body(prop).resting_on in props for prop in props)
    for k, prop in enumerate(props):
        for other in props[k + 1:]:
            assert world.overlap(prop, other) <= Soma.PENETRATION_SLOP + 0.05


def test_a_body_run_into_is_knocked_on_with_the_momentum_they_share():
    """Equal masses: the two leave together at half the speed one arrived at."""
    mover = _prop(**SLIDES)
    struck = _prop((200.0, 0.0, 0.0), **SLIDES)
    world = _build(mover, struck)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert _speed(world, mover) == pytest.approx(150.0, rel=1e-3)
    assert _speed(world, struck) == pytest.approx(150.0, rel=1e-3)
    # One behind the other, never inside it (past what a resting contact keeps).
    assert struck.pos[0] - mover.pos[0] >= WIDTH - Soma.PENETRATION_SLOP - 0.05


def test_a_heavy_body_barely_notices_a_light_one():
    mover = _prop(**SLIDES)
    struck = _prop((200.0, 0.0, 0.0), mass=180.0, **SLIDES)     # 9 times the 20 kg mover
    world = _build(mover, struck)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert _speed(world, struck) == pytest.approx(30.0, rel=1e-3)
    assert _speed(world, mover) == pytest.approx(30.0, rel=1e-3)


def test_a_body_too_heavy_to_move_is_a_wall():
    """Knocked on at less than resting speed, it would only be woken to fall
    asleep again: it stays asleep, and what met it stops."""
    mover = _prop(**SLIDES)
    struck = _prop((200.0, 0.0, 0.0), mass=400.0)
    world = _build(mover, struck)
    world.wake(mover, [10.0, 0.0, 0.0])
    _run(world, 1200)

    assert struck.pos[0] == 200.0
    assert world.get_body(struck).awake is False
    assert _speed(world, mover) == 0.0
    assert 0.0 <= 200.0 - (mover.pos[0] + WIDTH) <= 0.1      # against it, not in it


def test_bouncy_bodies_pass_their_speed_on():
    """Billiards: the one that arrives all but stops, the one it hits leaves
    with all but a little of its speed (the contacts are solved together,
    a fixed number of passes: an elastic knock keeps no more than a few
    per cent behind)."""
    cue = _prop(bounciness=1.0, **SLIDES)
    ball = _prop((200.0, 0.0, 0.0), bounciness=1.0, **SLIDES)
    world = _build(cue, ball)
    world.wake(cue, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert _speed(world, cue) == pytest.approx(0.0, abs=9.0)
    assert _speed(world, ball) == pytest.approx(300.0, abs=9.0)


def test_carrying_off_what_a_body_rests_on_lets_it_fall():
    below = _prop()
    above = _prop((0.0, 200.0, 0.0))
    world = _build(below, above)
    world.wake(above)
    _run(world, 300)
    assert world.get_body(above).awake is False

    world.set_kinematic(below, True)             # picked up
    below.pos = [500.0, 0.0, 0.0]
    _run(world, 300)

    assert above.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_knocking_away_what_a_body_rests_on_lets_it_fall():
    below = _prop(**SLIDES)
    above = _prop((0.0, 200.0, 0.0))
    mover = _prop((-300.0, 0.0, 0.0), **SLIDES)
    world = _build(below, above, mover)
    world.wake(above)
    _run(world, 300)
    assert above.pos[1] == pytest.approx(HEIGHT, abs=1e-3)

    world.wake(mover, [600.0, 0.0, 0.0])
    _run(world, 600)

    assert below.pos[0] > 500.0
    assert above.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_hiding_what_a_body_rests_on_lets_it_fall():
    below = _prop()
    above = _prop((0.0, 200.0, 0.0))
    world = _build(below, above)
    world.wake(above)
    _run(world, 300)

    set_authored_flag(below, 'hidden', True)
    _run(world, 300)

    assert above.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_a_body_stays_awake_while_what_it_rests_on_is_moving():
    below = _prop(**SLIDES)
    above = _prop((0.0, 200.0, 0.0))
    world = _build(below, above)
    world.wake(above)
    _run(world, 300)

    world.wake(below, [30.0, 0.0, 0.0])          # slides out from under it
    _run(world, 30)
    assert world.get_body(above).awake is True
    _run(world, 600)
    # Down on the floor, on its end or (gone over the edge) its side.
    body = world.get_body(above)
    assert body.awake is False
    assert body.position[1] <= HEIGHT * 0.5 + 0.5


@pytest.mark.parametrize('flag', ['hidden', 'disabled'])
def test_a_dormant_body_is_in_nobodys_way(flag):
    mover = _prop(**SLIDES)
    other = _prop((200.0, 0.0, 0.0), **{flag: True})
    world = _build(mover, other)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert mover.pos[0] == pytest.approx(300.0, abs=0.5)
    assert other.pos[0] == 200.0


def test_a_ghost_body_is_in_nobodys_way():
    mover = _prop(**SLIDES)
    ghost = _prop((200.0, 0.0, 0.0), no_collision=True)
    world = _build(mover, ghost)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert mover.pos[0] == pytest.approx(300.0, abs=0.5)


def test_the_player_pushes_a_row_of_bodies_without_one_entering_another():
    """The push moves a body before the step begins: it is part of the move,
    and must not put the body inside the one in front of it."""
    first = _prop()
    second = _prop((60.0, 0.0, 0.0))
    world = _build(first, second)
    player = _player()
    for _ in range(120):
        player.pos = glm.vec3(player.pos.x + player.velocity.x / 60.0, 50.0, 0.0)
        player.velocity = glm.vec3(120.0, 0.0, 0.0)
        world.step(1.0 / 60.0, player)

    assert second.pos[0] > 60.0                                 # the row moved
    # In a row: touching, at most the depth a resting contact keeps.
    assert second.pos[0] - first.pos[0] >= WIDTH - Soma.PENETRATION_SLOP - 0.05
    assert first.pos[0] - player.pos.x >= (WIDTH + 50.0) * 0.5  # player behind


def test_bodies_stacked_in_the_map_do_not_fall_or_fire_onrest_at_play_start():
    below = _prop()
    above = _prop((0.0, HEIGHT, 0.0))
    world = _world(_floor())
    rested = []
    world.rebuild([_drum_brush(below), _drum_brush(above)])
    world.set_rest_callback(above, rested.append)
    _run(world, 60)

    assert world.get_body(above).awake is False
    assert above.pos[1] == pytest.approx(HEIGHT)
    assert rested == []
    # And it still knows what it stands on.
    world.set_kinematic(below, True)
    below.pos = [500.0, 0.0, 0.0]
    _run(world, 300)
    assert above.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_a_world_of_sleeping_bodies_asks_nothing_about_them():
    """Bodies meeting bodies costs the awake, not the world: with every body
    asleep the index is never built, let alone asked."""
    props = [_prop((-450.0 + 100.0 * (k % 10), 0.0, -200.0 + 100.0 * (k // 10)))
             for k in range(50)]
    world = _build(*props)
    _run(world, 5)
    world._bodies_dirty = True
    calls = []
    world._bodies_near = lambda *a: calls.append(a)
    _run(world, 60)

    assert calls == []
    assert world._bodies_dirty is True


# -- a ball meets bodies ---------------------------------------------------------

def _ball(x, z=0.0, r=25.0):
    from engine.prop_entity import BALL_MODEL_PATH, prop_physics
    ball = prop_physics.for_model(BALL_MODEL_PATH, pos=[x, r, z])
    return ball, {'pos': [x, r, z], 'size': [2.0 * r] * 3, '_physics_body': True,
                  '_physics_entity': ball, '_collision_mode': 'aabb'}


def _rolled(world, ball, speed, r):
    """*ball* rolling along +x at *speed* (turning as fast as it goes)."""
    world.wake(ball, [speed, 0.0, 0.0])
    world.get_body(ball).angular_velocity = [0.0, 0.0, -speed / r]


def _world_with(*bodies):
    world = _world(_floor())
    world.rebuild([brush for _entity, brush in bodies])
    world.step(1.0 / 60.0)
    return world


def _barrel_at(x):
    barrel = _prop((x, 0.0, 0.0), topples=True)
    return barrel, _drum_brush(barrel)


@pytest.mark.parametrize('r, speed, falls', [
    (40.0, 450.0, True),     # met above its middle, hard: it goes over
    (25.0, 600.0, True),     # met just under it, harder still
    (25.0, 250.0, False),    # rolled gently: it is only nudged
])
def test_a_ball_rolled_into_a_barrel_knocks_it_over_when_hard_enough(r, speed, falls):
    # Gripping the barrel as hard as the floor, a rolling ball's topspin
    # dragged the face it met down as it hit, and held the barrel upright
    # however hard and high it was hit.
    ball, ball_brush = _ball(-250.0, r=r)
    barrel, barrel_brush = _barrel_at(0.0)
    world = _world_with((ball, ball_brush), (barrel, barrel_brush))
    _rolled(world, ball, speed, r)
    _run(world, 150)
    body = world.get_body(barrel)
    assert body.toppled is falls
    if falls:
        assert barrel.pos[0] > 0.0                   # over the way it was hit


def test_a_ball_rolled_into_a_ball_passes_its_speed_on():
    a, a_brush = _ball(-200.0)
    b, b_brush = _ball(0.0)
    world = _world_with((a, a_brush), (b, b_brush))
    _rolled(world, a, 300.0, 25.0)
    for _ in range(60):
        _run(world, 1)
        if world.get_body(b).velocity[0] > 1.0:
            break
    va, vb = world.get_body(a).velocity, world.get_body(b).velocity
    # Just after: most of its speed is the other's (its topspin then rolls
    # it on after, as a followed-through billiard ball does).
    assert vb[0] > 2.0 * va[0] > 0.0
    assert abs(vb[2]) < 1.0 and abs(vb[1]) < 1.0     # straight on
    assert abs(va[1]) < 10.0                         # not hopped up off it


def test_a_ball_met_off_centre_sends_the_other_off_along_the_line_between_them():
    # 25 units off a ball's line, two balls 50 across meet 30 degrees off it.
    a, a_brush = _ball(-200.0, z=25.0)
    b, b_brush = _ball(0.0)
    world = _world_with((a, a_brush), (b, b_brush))
    _rolled(world, a, 300.0, 25.0)
    _run(world, 40)
    vb = world.get_body(b).velocity
    va = world.get_body(a).velocity
    assert 22.0 < math.degrees(math.atan2(-vb[2], vb[0])) < 35.0
    assert va[2] > 0.0                               # and it goes off the other way


@pytest.mark.parametrize('off', [10.0, 25.0, 40.0])
def test_a_struck_ball_leaves_along_the_line_between_them_as_they_touched(off):
    # Frictionless, so nothing but where they touched sends it: met a
    # step's move into each other, the line had turned wider than it was.
    from engine.prop_entity import BALL_MODEL_PATH, prop_physics
    balls = []
    for x, z in ((-200.0, off), (0.0, 0.0)):
        ball = prop_physics.for_model(BALL_MODEL_PATH, pos=[x, 25.0, z], properties={
            'friction': 0.0, 'linear_damping': 0.0, 'bounciness': 0.9})
        balls.append((ball, {'pos': [x, 25.0, z], 'size': [50.0] * 3, '_physics_body': True,
                             '_physics_entity': ball, '_collision_mode': 'aabb'}))
    world = _world_with(*balls)
    (a, _), (b, _) = balls
    world.wake(a, [300.0, 0.0, 0.0])
    _run(world, 60)
    vb = world.get_body(b).velocity
    assert math.degrees(math.atan2(-vb[2], vb[0])) == pytest.approx(
        math.degrees(math.asin(off / 50.0)), abs=0.5)


def test_a_ball_set_dead_on_top_of_another_rolls_off_it():
    below, below_brush = _ball(0.0)
    above, above_brush = _ball(0.0)
    above.pos[1] = above_brush['pos'][1] = 75.0
    world = _world_with((below, below_brush), (above, above_brush))
    world.wake(above)
    _run(world, 240)
    assert above.pos[1] == pytest.approx(25.0, abs=1.0)     # down on the floor
