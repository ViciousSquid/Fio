"""Barrels: Props that fall over, roll on their side and are picked back up.

A body that ``topples`` and is round (a barrel model, or no model) is a
cylinder: it goes over as a rigid body does -- knocked at the top, tripped
by its own friction, tumbled down ground too steep to stand on -- lies on
its side and rolls across its length, and is stood up again in the hands.
Nothing here reads Soma's rows: what is asserted is where the body is, how
it is turned, and what the public calls say about it.
"""
import math

import glm
import numpy as np
import pytest

from engine.physics.soma import Soma, quat_from_rotation
from engine.prop_entity import (BALL_MODEL_PATH, DEFAULT_MODEL_PATH, Prop,
                                model_settings, prop_physics, topples_by_default)
from tests.helpers.worlds import box_brush
from tests.physics.test_dynamic_bodies import (
    DRUM_SIZE, _drum_brush, _floor, _player, _prop, _run, _world)
from tests.physics.test_slopes_and_terrain import _above_slope, _ramp
from tests.physics.test_slopes_and_terrain import _world as _shaped_world

RADIUS = DRUM_SIZE[0] * 0.5
HEIGHT = DRUM_SIZE[1]


def _barrel(pos=(0.0, 0.0, 0.0), **props):
    return _prop(pos, topples=True, **props)


def _build(*props, statics=None):
    world = _world(*(statics or [_floor()]))
    world.rebuild([_drum_brush(prop) for prop in props])
    world.step(1.0 / 60.0)
    return world


def _up(prop):
    """Where the Prop's own up points in the world, by how it is drawn."""
    w, x, y, z = quat_from_rotation(prop.properties['rotation'])[0]
    return np.array([2 * (x * y - w * z), 1 - 2 * (x * x + z * z), 2 * (y * z + w * x)])


def _turn(before, after):
    """The angle between two of a Prop's rotations, in radians."""
    a = quat_from_rotation(before)[0]
    b = quat_from_rotation(after)[0]
    return 2.0 * np.arccos(min(1.0, abs(float(a @ b))))


def _push(world, speed, frames=90):
    player = _player(vx=speed)
    for _ in range(frames):
        player.pos = glm.vec3(player.pos.x + player.velocity.x / 60.0, 50.0, 0.0)
        player.velocity = glm.vec3(speed, 0.0, 0.0)
        world.step(1.0 / 60.0, player)
    return player


def _lying(**props):
    """A barrel knocked over along +x and come to rest on its side."""
    barrel = _barrel(**props)
    world = _build(barrel)
    assert world.topple(barrel, [1.0, 0.0, 0.0])
    _run(world, 300)
    return world, barrel


# -- going over ---------------------------------------------------------------

def test_walking_into_a_barrel_slides_it_and_running_into_it_knocks_it_over():
    walked = _barrel()
    world = _build(walked)
    _push(world, Soma.PUSH_LOW_SPEED)
    assert not world.get_body(walked).toppled
    assert walked.pos[0] > 100.0                               # pushed along, upright
    assert _up(walked)[1] > 0.999

    run_into = _barrel()
    world = _build(run_into)
    _push(world, Soma.PUSH_HIGH_SPEED)
    _run(world, 60)
    assert world.get_body(run_into).toppled
    assert abs(_up(run_into)[0]) > 0.99                        # along x: the way it was run into


def test_knocked_over_it_goes_over_steadily_and_lies_on_the_floor_at_rest():
    barrel = _barrel()
    world = _build(barrel)
    body = world.get_body(barrel)
    assert world.topple(barrel, [1.0, 0.0, 0.0]) is True
    tilt = []
    for _ in range(40):
        world.step(1.0 / 60.0)
        tilt.append(float(_up(barrel)[1]))
    assert tilt[0] > 0.8                                       # barely begun
    assert tilt[-1] == pytest.approx(0.0, abs=0.02)            # flat within 40 frames
    assert _up(barrel)[0] > 0.99                               # the way it was knocked

    _run(world, 300)
    assert body.toppled and body.awake is False
    assert body.centre[1] == pytest.approx(RADIUS, abs=1e-3)   # on the floor, not in it
    assert body.half_extents == pytest.approx((RADIUS, HEIGHT * 0.5, RADIUS))  # the same body
    assert world.topple(barrel, [1.0, 0.0, 0.0]) is False      # over already


@pytest.mark.parametrize('velocity', [
    [300.0, 0.0, 0.0], [-300.0, 0.0, 0.0], [0.0, 0.0, 300.0], [0.0, 0.0, -300.0],
    [250.0, 0.0, 120.0],
])
def test_a_barrel_sliding_on_a_grippy_floor_trips_the_way_it_was_going(velocity):
    """Gripping hard enough (friction over its radius to half its height),
    the floor stops its foot and it goes over, forward."""
    barrel = _barrel(friction=1.0)
    world = _build(barrel)
    world.wake(barrel, velocity)
    _run(world, 300)

    going = np.array(velocity) / np.linalg.norm(velocity)
    assert world.get_body(barrel).toppled
    assert _up(barrel) @ going > 0.95


def test_a_barrel_sliding_on_an_ordinary_floor_stays_standing():
    """Friction under its radius to half its height: it slides to a stop."""
    barrel = _barrel()
    assert barrel.properties['friction'] < RADIUS / (HEIGHT * 0.5)
    world = _build(barrel)
    world.wake(barrel, [300.0, 0.0, 0.0])
    _run(world, 300)

    assert not world.get_body(barrel).toppled
    assert barrel.pos[0] > 50.0
    assert world.get_body(barrel).awake is False


def test_a_barrel_never_falls_asleep_part_way_over():
    """Slowed so hard it barely moves: it rests standing or lying, never
    propped on its rim."""
    for velocity in ([600.0, 0.0, 0.0], [900.0, 0.0, 0.0], [1500.0, 0.0, 0.0]):
        barrel = _barrel(friction=1.0, linear_damping=20.0)
        world = _build(barrel)
        world.wake(barrel, velocity)
        _run(world, 600)
        up = _up(barrel)[1]
        assert world.get_body(barrel).awake is False
        assert up == pytest.approx(1.0, abs=1e-3) or up == pytest.approx(0.0, abs=1e-3)


def test_a_barrel_dropped_straight_lands_standing():
    straight = _barrel((0.0, 400.0, 0.0))
    world = _build(straight)
    world.wake(straight)
    _run(world, 300)

    assert not world.get_body(straight).toppled
    assert straight.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_a_barrel_on_ground_too_steep_to_stand_on_goes_over_downhill():
    """A slope steeper than its radius to half its height: gripping it, the
    barrel does not slide down it standing but tips, downhill."""
    world, _grid = _shaped_world(box_brush('floor', (0, -50, 0), (4000, 100, 4000)),
                                 _ramp(0.9))
    barrel = _barrel((0.0, 400.0, 0.0), friction=1.0)
    world.rebuild([_drum_brush(barrel)])
    world.wake(barrel)
    leaned = []
    for _ in range(120):
        world.step(1.0 / 60.0)
        leaned.append(float(_up(barrel)[0]))
    assert min(leaned) < -0.9                                  # the ramp rises along +x


def test_a_barrel_with_no_room_to_lie_stays_standing():
    wall = _floor((80.0, 200.0, 0.0), (20.0, 400.0, 400.0))    # face at x = 70
    barrel = _barrel()
    world = _build(barrel, statics=[_floor(), wall])
    world.topple(barrel, [1.0, 0.0, 0.0])
    _run(world, 300)

    assert barrel.pos[0] + RADIUS <= 70.0 + 0.5                # not into the wall
    assert world.get_body(barrel).centre[0] + RADIUS <= 70.0 + 0.5


def test_what_stood_on_a_barrel_falls_when_it_goes_over():
    barrel = _barrel()
    above = _prop((0.0, HEIGHT, 0.0))
    world = _build(barrel, above)
    _run(world, 30)
    standing = world.get_body(above).centre[1]
    assert standing == pytest.approx(HEIGHT * 1.5, abs=1e-3)

    world.topple(barrel, [1.0, 0.0, 0.0])
    _run(world, 600)
    assert world.get_body(above).centre[1] < standing - 10.0
    assert world.get_body(above).awake is False


# -- on its side --------------------------------------------------------------

def test_a_lying_barrel_rolls_across_its_length_further_than_it_slides_along_it():
    def travel(velocity, axis):
        world, barrel = _lying()
        assert abs(_up(barrel)[0]) > 0.99                      # lying along x
        start = world.get_body(barrel).centre[axis]
        world.wake(barrel, velocity)
        _run(world, 900)
        return abs(world.get_body(barrel).centre[axis] - start)

    rolled = travel([0.0, 0.0, 150.0], 2)
    slid = travel([150.0, 0.0, 0.0], 0)
    assert rolled > 2.0 * slid
    assert slid > 5.0


def test_a_rolling_barrel_turns_about_its_length_by_how_far_it_rolls():
    world, barrel = _lying()
    body = world.get_body(barrel)
    world.wake(barrel, [0.0, 0.0, 150.0])
    _run(world, 20)                                            # skidding, then rolling
    before, start = list(barrel.properties['rotation']), body.centre[2]
    _run(world, 20)

    assert abs(_up(barrel)[0]) == pytest.approx(1.0, abs=1e-6)  # still along x
    turned = _turn(before, barrel.properties['rotation'])
    assert turned == pytest.approx((body.centre[2] - start) / RADIUS, rel=0.02)


def test_a_lying_barrel_rolls_down_a_slope_it_would_stand_on():
    """Upright, friction holds it on a slope of 0.3; on its side across the
    slope, it rolls -- a circle on the slope, not a polygon resting on a face."""
    world, _grid = _shaped_world(box_brush('floor', (0, -50, 0), (4000, 100, 4000)),
                                 _ramp(0.3))
    # Set down standing square on it (its axis along the slope's normal), a
    # little above. Dropped upright instead, it lands on one rim and swings
    # onto the other, and for a drum this squat that swing can carry it over
    # (what a real one does); friction holding it is what is tested here.
    upright = _barrel((0.0, 63.0, 0.0), rotation=[0.0, 0.0, math.degrees(math.atan(0.3))])
    world.rebuild([_drum_brush(upright)])
    world.wake(upright)
    _run(world, 400)
    assert not world.get_body(upright).toppled
    assert world.get_body(upright).awake is False
    # Held there by friction: still standing on the sloping face, its base
    # wholly on it, not slid off the foot onto the floor.
    body = world.get_body(upright)
    assert _above_slope(body, 0.3) == pytest.approx(HEIGHT * 0.5, abs=1.0)
    assert -200.0 + RADIUS < body.centre[0] < 200.0 - RADIUS
    assert abs(body.centre[0]) < 10.0

    world, _grid = _shaped_world(box_brush('floor', (0, -50, 0), (4000, 100, 4000)),
                                 _ramp(0.3))
    lying = _barrel((0.0, 300.0, 0.0), rotation=[90.0, 0.0, 0.0])   # along z
    world.rebuild([_drum_brush(lying)])
    assert world.get_body(lying).toppled
    world.wake(lying)
    _run(world, 900)
    body = world.get_body(lying)
    assert body.centre[0] < -250.0                             # off the foot of it
    assert body.centre[1] == pytest.approx(RADIUS, abs=0.5)    # on the floor there


# -- picking it back up -------------------------------------------------------

def test_picking_a_fallen_barrel_up_stands_it_up():
    world, barrel = _lying()
    assert world.get_body(barrel).toppled

    world.set_kinematic(barrel, True)                          # picked up

    assert not world.get_body(barrel).toppled
    assert _up(barrel)[1] == pytest.approx(1.0, abs=1e-6)
    assert world.get_body(barrel).half_extents == pytest.approx(
        (RADIUS, HEIGHT * 0.5, RADIUS))

    barrel.pos = [300.0, 200.0, 300.0]                         # carried, then dropped
    world.set_kinematic(barrel, False)
    world.wake(barrel)
    _run(world, 300)
    assert not world.get_body(barrel).toppled
    assert barrel.pos[1] == pytest.approx(0.0, abs=1e-3)       # standing on the floor


def test_a_barrel_lying_in_a_saved_game_is_still_lying_when_it_is_loaded():
    """Told by how the entity is turned, so nothing new has to be saved."""
    world, barrel = _lying()
    saved_pos, saved_rotation = list(barrel.pos), list(barrel.properties['rotation'])
    centre = list(world.get_body(barrel).centre)

    reloaded = _barrel(tuple(saved_pos), rotation=saved_rotation)
    again = _world(_floor())
    again.rebuild([_drum_brush(reloaded)])
    body = again.get_body(reloaded)
    assert body.toppled
    assert body.half_extents == pytest.approx((RADIUS, HEIGHT * 0.5, RADIUS))
    _run(again, 120)
    assert again.get_body(reloaded).centre[1] == pytest.approx(centre[1], abs=0.5)
    assert again.get_body(reloaded).toppled

    again.set_kinematic(reloaded, True)                        # and picked up, stands
    assert not again.get_body(reloaded).toppled


# -- which props are barrels --------------------------------------------------

def test_the_oil_barrels_topple_by_default_and_a_ball_does_not():
    assert topples_by_default(DEFAULT_MODEL_PATH)
    assert topples_by_default('assets/models/Oil_Drum_Grey.obj')
    assert not topples_by_default(BALL_MODEL_PATH)
    assert model_settings(DEFAULT_MODEL_PATH)['topples'] is True
    assert model_settings(BALL_MODEL_PATH)['topples'] is False

    # A map saved before barrels could fall over says nothing: its barrels do.
    physics = prop_physics
    assert physics(properties={'model_path': DEFAULT_MODEL_PATH}).properties['topples'] is True
    assert physics.for_model(BALL_MODEL_PATH).properties['topples'] is False
    assert physics(properties={'sprite_path': 'x.png'}).properties['topples'] is False
    # And what a Prop says is what it does.
    told = physics(properties={'model_path': DEFAULT_MODEL_PATH, 'topples': False})
    assert told.properties['topples'] is False
    # A plain Prop has no physics: it never falls over, and says nothing of it.
    assert 'topples' not in Prop(properties={'model_path': DEFAULT_MODEL_PATH}).properties


def test_only_a_round_body_that_topples_is_a_barrel():
    barrel = _barrel()
    crate = _prop()                                            # the same box, no topples
    world = _build(barrel, crate)
    assert world.get_body(barrel).shape == 'cylinder'
    assert world.get_body(crate).shape == 'box'
    assert world.topple(crate, [1.0, 0.0, 0.0]) is False       # a crate is not knocked over


def test_a_rolling_ball_is_not_a_barrel():
    ball = _prop(rolls=True, topples=True)
    world = _build(ball)
    assert world.get_body(ball).shape == 'sphere'
    world.wake(ball, [600.0, 0.0, 0.0])
    _run(world, 60)
    assert not world.get_body(ball).toppled                    # any way up is the same ball
