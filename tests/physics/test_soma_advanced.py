"""Soma in Advanced mode: bodies that never stay inside each other.

Basic Soma stops a moving body at the first face it meets and shares the
momentum of a body it runs into -- but a body already inside another has no
face of it to stop at, so overlapping bodies stay overlapping (see
test_bodies_meet_bodies.py, which describes Basic). Advanced adds a contact
solver that takes them out of each other, recovers bodies placed overlapping,
and simulates at a fixed 30 Hz from the 60 Hz logic ticks. These are its
behaviours, as play sees them.
"""
import itertools
import random

import glm
import numpy as np
import pytest

from engine.physics.soma import Soma, quat_from_rotation
from engine.spatial import set_authored_flag
from engine.spatial_grid import SpatialGrid
from tests.physics.test_dynamic_bodies import (
    DRUM_SIZE, _drum_brush, _floor, _player, _prop)

WIDTH = DRUM_SIZE[0]
HEIGHT = DRUM_SIZE[1]
RADIUS = WIDTH * 0.5
TICK = 1.0 / 60.0
SLIDES = {'friction': 0.0, 'linear_damping': 0.0}


def _world(*statics):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(statics) or [_floor()])
    world = Soma(grid)
    world.mode = 'advanced'
    return world


def _build(*props, statics=()):
    world = _world(*statics)
    world.rebuild([_drum_brush(prop) for prop in props])
    _run(world, 2)
    return world


def _run(world, ticks, player=None):
    for _ in range(ticks):
        world.step(TICK, player)


def _overlap(a, b):
    """How far two drums' boxes overlap on their least axis (<= 0: apart)."""
    return min(DRUM_SIZE[i] - abs(a.pos[i] - b.pos[i]) for i in range(3))


def _worst_overlap(props):
    return max((_overlap(a, b) for a, b in itertools.combinations(props, 2)),
               default=0.0)


def _speed(world, prop, axis=0):
    return world.get_body(prop).velocity[axis]


# -- the mode ------------------------------------------------------------------

def test_soma_starts_basic_and_advanced_is_a_mode_of_the_same_engine():
    world = Soma(SpatialGrid())
    assert world.mode == 'basic' and world.modes == ('basic', 'advanced')
    world.mode = 'advanced'
    assert type(world) is Soma and world.mode == 'advanced'
    with pytest.raises(ValueError):
        world.mode = 'turbo'


# -- dynamic collision ---------------------------------------------------------

def test_two_crates_driven_at_each_other_stop_at_contact():
    left = _prop((0.0, 0.0, 0.0), **SLIDES)
    right = _prop((300.0, 0.0, 0.0), **SLIDES)
    world = _build(left, right)
    world.wake(left, [400.0, 0.0, 0.0])
    world.wake(right, [-400.0, 0.0, 0.0])
    for _ in range(90):
        world.step(TICK)
        assert _overlap(left, right) <= Soma.PENETRATION_SLOP + 1e-3

    # Equal and opposite: they meet in the middle and stop together.
    assert (left.pos[0] + right.pos[0]) * 0.5 == pytest.approx(150.0, abs=0.5)
    assert right.pos[0] - left.pos[0] == pytest.approx(WIDTH, abs=0.1)
    assert _speed(world, left) == pytest.approx(0.0, abs=1e-3)
    assert _speed(world, right) == pytest.approx(0.0, abs=1e-3)


def test_two_equal_crates_share_the_momentum_of_one_that_runs_into_the_other():
    mover = _prop(**SLIDES)
    struck = _prop((200.0, 0.0, 0.0), **SLIDES)
    world = _build(mover, struck)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert _speed(world, mover) == pytest.approx(150.0, abs=0.5)
    assert _speed(world, struck) == pytest.approx(150.0, abs=0.5)
    assert struck.pos[0] - mover.pos[0] >= WIDTH - Soma.PENETRATION_SLOP


def test_a_light_crate_barely_moves_a_heavy_one():
    mover = _prop(**SLIDES)
    heavy = _prop((200.0, 0.0, 0.0), mass=9.0, **SLIDES)
    world = _build(mover, heavy)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert _speed(world, heavy) == pytest.approx(30.0, abs=0.5)    # 300 / 10
    assert _overlap(mover, heavy) <= Soma.PENETRATION_SLOP + 1e-3


def test_a_light_crate_cannot_push_a_carried_one():
    mover = _prop(**SLIDES)
    carried = _prop((200.0, 0.0, 0.0))
    world = _build(mover, carried)
    world.set_kinematic(carried, True)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)

    assert carried.pos == [200.0, 0.0, 0.0]                         # not moved
    assert mover.pos[0] <= 200.0 - WIDTH + Soma.PENETRATION_SLOP   # stopped at it


def test_a_bouncy_body_rebounds_from_another_and_a_dead_one_does_not():
    def collide(bounciness):
        mover = _prop(bounciness=bounciness, **SLIDES)
        other = _prop((200.0, 0.0, 0.0), bounciness=bounciness, **SLIDES)
        world = _build(mover, other)
        world.wake(mover, [300.0, 0.0, 0.0])
        world.wake(other, [-300.0, 0.0, 0.0])
        _run(world, 60)
        return _speed(world, mover), _speed(world, other)

    dead = collide(0.0)
    bouncy = collide(0.8)
    assert dead == (pytest.approx(0.0, abs=1e-3), pytest.approx(0.0, abs=1e-3))
    assert bouncy[0] < -100.0 and bouncy[1] > 100.0                 # apart again


def test_a_body_dropped_on_another_rests_on_top_of_it():
    below = _prop()
    above = _prop((5.0, 200.0, 0.0))
    world = _build(below, above)
    world.wake(above)
    _run(world, 300)

    assert above.pos[1] == pytest.approx(HEIGHT, abs=1e-3)
    assert below.pos[1] == pytest.approx(0.0, abs=1e-3)
    assert not world.get_body(above).awake


def test_bodies_dropped_together_settle_with_none_inside_another():
    rng = random.Random(3)
    props = [_prop((rng.uniform(-60.0, 60.0), 100.0 + 80.0 * k, rng.uniform(-60.0, 60.0)))
             for k in range(30)]
    world = _build(*props)
    for prop in props:
        world.wake(prop)
    _run(world, 1500)

    assert not world._awake.any()                                   # all at rest
    assert _worst_overlap(props) <= Soma.PENETRATION_SLOP * 2.0
    assert min(prop.pos[1] for prop in props) == pytest.approx(0.0, abs=1e-3)


def test_several_bodies_pushed_together_settle_against_each_other():
    props = [_prop((float(x), 0.0, 0.0), **SLIDES) for x in (0.0, 60.0, 120.0, 180.0)]
    world = _build(*props)
    world.wake(props[0], [400.0, 0.0, 0.0])
    world.wake(props[-1], [-400.0, 0.0, 0.0])
    _run(world, 120)

    assert _worst_overlap(props) <= Soma.PENETRATION_SLOP + 1e-3
    xs = [prop.pos[0] for prop in props]
    assert xs == sorted(xs)                                         # none passed through


# -- initial overlap recovery ---------------------------------------------------

def test_two_bodies_at_one_origin_are_parted_the_same_way_every_time():
    def part():
        first, second = _prop(), _prop()
        world = _build(first, second)
        _run(world, 60)
        return first.pos, second.pos

    once, again = part(), part()
    assert once == again                                            # no randomness
    first, second = once
    assert first[0] == pytest.approx(-second[0])                    # parted evenly
    assert second[0] - first[0] >= WIDTH - Soma.PENETRATION_SLOP * 2.0
    assert first[0] < second[0]                                     # lower row to minus
    assert first[1] == second[1] == 0.0                             # still on the floor


def test_parting_bodies_placed_overlapping_launches_neither():
    first, second = _prop(), _prop((5.0, 0.0, 3.0))
    world = _build(first, second)
    fastest = 0.0
    steps_before = world.physics_steps
    for _ in range(60):
        before = (list(first.pos), list(second.pos))
        world.step(TICK)
        for prop, was in zip((first, second), before):
            moved = max(abs(prop.pos[i] - was[i]) for i in range(3))
            assert moved <= Soma.RECOVERY_SPEED * Soma.FIXED_DT + 1e-3
        fastest = max(fastest, *(abs(v) for p in (first, second)
                                 for v in world.get_body(p).velocity))
    assert world.physics_steps > steps_before
    assert fastest < 1.0                                            # moved, not thrown
    assert _overlap(first, second) <= Soma.PENETRATION_SLOP * 2.0


def test_a_body_spawned_onto_another_in_play_is_moved_off_it():
    resting = _prop()
    world = _build(resting)
    spawned = _prop((10.0, 0.0, 0.0))
    world.add_body(_drum_brush(spawned))
    _run(world, 60)

    assert _overlap(resting, spawned) <= Soma.PENETRATION_SLOP * 2.0


def test_a_body_teleported_into_another_is_moved_out():
    a, b = _prop(), _prop((300.0, 0.0, 0.0))
    world = _build(a, b)
    b.pos = [10.0, 0.0, 0.0]
    world.sync_entity_position(b)
    _run(world, 60)

    assert _overlap(a, b) <= Soma.PENETRATION_SLOP * 2.0


def test_recovery_never_pushes_a_body_into_a_wall():
    wall = {'pos': [-60.0, 50.0, 0.0], 'size': [40.0, 100.0, 400.0], 'is_trigger': False}
    # The first is against the wall: the second, at its origin, takes it all.
    first, second = _prop((-17.0, 0.0, 0.0)), _prop((-17.0, 0.0, 0.0))
    world = _build(first, second, statics=[_floor(), wall])
    _run(world, 90)

    face = -40.0
    for prop in (first, second):
        assert prop.pos[0] - RADIUS >= face - 1e-3
    assert _overlap(first, second) <= Soma.PENETRATION_SLOP * 2.0


def test_static_scenery_is_never_moved_and_sleeping_strangers_are_not_looked_at():
    wall = {'pos': [0.0, 50.0, 300.0], 'size': [400.0, 100.0, 20.0], 'is_trigger': False}
    lone = _prop((800.0, 0.0, 800.0))
    world = _build(lone, statics=[_floor(), wall])
    _run(world, 30)
    assert wall['pos'] == [0.0, 50.0, 300.0]
    assert world.last_contact_pairs == 0


# -- world collision -----------------------------------------------------------

def test_a_fast_body_does_not_tunnel_through_a_thin_wall_at_30_hz():
    wall = {'pos': [200.0, 50.0, 0.0], 'size': [2.0, 100.0, 400.0], 'is_trigger': False}
    prop = _prop(**SLIDES)
    world = _build(prop, statics=[_floor(), wall])
    world.wake(prop, [6000.0, 0.0, 0.0])        # 200 units a 30 Hz step
    _run(world, 30)

    assert prop.pos[0] + RADIUS <= 199.0 + 1e-3


def test_a_fast_falling_body_does_not_pass_through_the_floor():
    prop = _prop((0.0, 400.0, 0.0))
    world = _build(prop)
    world.wake(prop, [0.0, -5000.0, 0.0])
    _run(world, 60)

    assert prop.pos[1] == pytest.approx(0.0, abs=1e-3)


# -- object states -------------------------------------------------------------

def test_a_world_at_rest_has_no_contacts_to_solve():
    props = [_prop((float(90 * k - 900), 0.0, 0.0)) for k in range(20)]
    world = _build(*props)
    _run(world, 60)
    assert not world._awake.any()
    asked = []
    original = world._contact_pairs
    world._contact_pairs = lambda rows: asked.append(len(rows)) or original(rows)
    _run(world, 60)
    assert asked == []                                              # nothing to ask


def test_a_sleeping_body_struck_by_another_wakes_and_moves():
    mover = _prop(**SLIDES)
    sleeper = _prop((200.0, 0.0, 0.0), **SLIDES)
    world = _build(mover, sleeper)
    assert not world.get_body(sleeper).awake
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)
    assert sleeper.pos[0] > 200.0


@pytest.mark.parametrize('flag', ['hidden', 'disabled'])
def test_a_dormant_body_is_in_nobodys_way_and_never_moved(flag):
    mover = _prop(**SLIDES)
    dormant = _prop((200.0, 0.0, 0.0), **{flag: True})
    world = _build(mover, dormant)
    world.wake(mover, [300.0, 0.0, 0.0])
    _run(world, 60)
    assert mover.pos[0] > 250.0
    assert dormant.pos == [200.0, 0.0, 0.0]


def test_carrying_off_what_a_body_rests_on_lets_it_fall():
    below = _prop()
    above = _prop((0.0, HEIGHT, 0.0))
    world = _build(below, above)
    _run(world, 30)
    world.set_kinematic(below, True)             # picked up
    below.pos = [500.0, 0.0, 0.0]
    _run(world, 300)
    assert above.pos[1] == pytest.approx(0.0, abs=1e-3)


def test_a_body_put_down_inside_another_is_moved_out_of_it():
    resting = _prop()
    carried = _prop((400.0, 0.0, 0.0))
    world = _build(resting, carried)
    world.set_kinematic(carried, True)
    carried.pos = [15.0, 0.0, 0.0]
    world.set_kinematic(carried, False)          # dropped onto it
    _run(world, 60)
    assert _overlap(resting, carried) <= Soma.PENETRATION_SLOP * 2.0


# -- the player ----------------------------------------------------------------

def test_the_player_never_walks_into_a_body_between_steps():
    prop = _prop()
    world = _build(prop)
    player = _player(-60.0, 200.0)
    for _ in range(60):
        player.pos = glm.vec3(player.pos.x + player.velocity.x * TICK, 50.0, 0.0)
        player.velocity = glm.vec3(200.0, 0.0, 0.0)
        world.step(TICK, player)
        assert prop.pos[0] - player.pos.x >= (WIDTH + 50.0) * 0.5 - 1e-3
    assert prop.pos[0] > 100.0                                      # pushed along


def test_a_pushed_row_of_bodies_stays_a_row():
    first, second = _prop(), _prop((60.0, 0.0, 0.0))
    world = _build(first, second)
    player = _player()
    for _ in range(120):
        player.pos = glm.vec3(player.pos.x + player.velocity.x * TICK, 50.0, 0.0)
        player.velocity = glm.vec3(120.0, 0.0, 0.0)
        world.step(TICK, player)
    assert second.pos[0] > 60.0
    assert second.pos[0] - first.pos[0] >= WIDTH - Soma.PENETRATION_SLOP
    assert first.pos[0] - player.pos.x >= (WIDTH + 50.0) * 0.5 - 1e-3


# -- barrels -------------------------------------------------------------------

def _barrel(pos=(0.0, 0.0, 0.0), **props):
    return _prop(pos, topples=True, **props)


def _lying(world, prop):
    return int(world._lying[world._indices[id(prop)]])


def test_an_upright_barrel_slides_and_a_hard_knock_topples_it_the_way_it_went():
    slid = _barrel()
    world = _build(slid)
    world.wake(slid, [150.0, 0.0, 0.0])
    _run(world, 120)
    assert _lying(world, slid) == 0 and slid.pos[0] > 10.0

    knocked = _barrel()
    world = _build(knocked)
    world.wake(knocked, [0.0, 0.0, -400.0])
    _run(world, 120)
    assert _lying(world, knocked) == 2
    assert world._tip_sign[world._indices[id(knocked)]] == -1.0


def test_a_fallen_barrel_rolls_by_the_distance_it_travels_then_rests():
    barrel = _barrel(friction=0.3)
    world = _build(barrel)
    world.wake(barrel, [0.0, 0.0, 400.0])        # over along z, then rolls along x
    _run(world, 120)
    assert _lying(world, barrel) == 2
    index = world._indices[id(barrel)]
    start = barrel.pos[0]
    world.wake(barrel, [200.0, 0.0, 0.0])
    turned = 0.0
    for _ in range(30):
        was = world._orientation[index].copy()
        world.step(TICK)
        w = abs(float(np.dot(was, world._orientation[index])))
        turned += 2.0 * np.arccos(min(1.0, w))      # a tick's turn: well under pi
    travelled = barrel.pos[0] - start
    assert travelled > 10.0
    assert turned == pytest.approx(travelled / RADIUS, rel=0.02)    # angle = distance / r
    _run(world, 600)
    assert not world.get_body(barrel).awake


def test_a_fallen_barrel_picked_up_stands_upright_again():
    barrel = _barrel()
    world = _build(barrel)
    world.wake(barrel, [400.0, 0.0, 0.0])
    _run(world, 120)
    assert _lying(world, barrel) == 1
    world.set_kinematic(barrel, True)
    assert _lying(world, barrel) == 0
    assert barrel.properties['rotation'] == [0.0, 0.0, 0.0]


def test_an_explosion_pushes_nearby_bodies_away():
    near, far = _prop((60.0, 0.0, 0.0)), _prop((1000.0, 0.0, 0.0))
    world = _build(near, far)
    pushed = world.impulse_radial([0.0, 30.0, 0.0], 300.0, 600.0)
    _run(world, 30)
    assert pushed == [near]
    assert near.pos[0] > 60.0 and far.pos == [1000.0, 0.0, 0.0]


# -- timing --------------------------------------------------------------------

def test_soma_advanced_steps_at_30_hz_from_60_hz_ticks():
    world = _build(_prop((0.0, 300.0, 0.0)))
    before = world.physics_steps
    _run(world, 60)
    assert world.physics_steps - before == 30


def test_how_the_time_is_delivered_does_not_change_what_happens():
    def fall(deliveries):
        prop = _prop((0.0, 300.0, 0.0), **SLIDES)
        world = _world()
        world.rebuild([_drum_brush(prop)])
        world.wake(prop, [90.0, 0.0, 0.0])
        for delta in deliveries:
            world.step(delta)
        return list(prop.pos), world.physics_steps

    even = fall([TICK] * 60)
    long_frames = fall([2 * TICK] * 30)
    rng = random.Random(7)
    ragged, total = [], 0.0
    while total < 1.0 - 1e-9:
        delta = min(rng.choice([TICK * 0.5, TICK, TICK * 1.5]), 1.0 - total)
        ragged.append(delta)
        total += delta
    uneven = fall(ragged)
    assert even[1] == long_frames[1] == uneven[1] == 30
    assert even[0] == long_frames[0] == uneven[0]


def test_catching_up_is_bounded_and_the_remainder_is_kept():
    world = _build(_prop((0.0, 300.0, 0.0)))
    before = world.physics_steps
    world.step(10.0)                             # a ten-second stall
    assert world.physics_steps - before == Soma.MAX_CATCHUP_STEPS
    assert 0.0 <= world._accumulator < Soma.FIXED_DT
    world2 = _build(_prop((0.0, 300.0, 0.0)))
    world2.step(TICK * 0.75)
    assert world2._accumulator == pytest.approx(TICK * 0.75)
    assert world2.interpolation_alpha == pytest.approx(0.375)


def test_drawing_between_steps_never_moves_the_body():
    prop = _prop((0.0, 300.0, 0.0))
    world = _build(prop)
    world.wake(prop)
    _run(world, 9)                               # odd: half way to a step
    assert world.interpolation_alpha == pytest.approx(0.5)
    index = world._indices[id(prop)]
    previous = world._prev_position[index].tolist()
    now = list(prop.pos)
    drawn = world.render_position(prop)
    assert prop.pos == now and world._position[index].tolist() == now
    assert drawn == pytest.approx([(p + n) * 0.5 for p, n in zip(previous, now)])
    assert drawn[1] > now[1]                     # still falling: drawn above


def test_basic_is_unchanged_one_step_a_tick():
    world = Soma(SpatialGrid())
    world.spatial_grid.populate([_floor()])
    prop = _prop((0.0, 300.0, 0.0))
    world.rebuild([_drum_brush(prop)])
    world.wake(prop)
    world.step(TICK)
    assert prop.pos[1] < 300.0                   # one tick, one step
    assert world.physics_steps == 0              # Advanced's clock never ran


# -- the Doom 3 feel -------------------------------------------------------------

def test_a_blast_knocks_an_upright_barrel_over_at_once_in_advanced():
    barrel = _barrel()
    world = _build(barrel)
    pushed = world.impulse_radial([-60.0, 10.0, 0.0], 400.0, 900.0)
    assert pushed == [barrel]
    assert _lying(world, barrel) == 1                    # over, the way it was blown
    assert world._tip_sign[world._indices[id(barrel)]] == 1.0
    _run(world, 600)
    assert _lying(world, barrel) == 1 and not world.get_body(barrel).awake


def test_a_gentle_push_does_not_knock_a_barrel_over():
    barrel = _barrel()
    world = _build(barrel)
    world.impulse(barrel, [100.0, 0.0, 0.0])
    assert _lying(world, barrel) == 0


def test_basic_waits_for_a_blasted_barrel_to_land_before_it_goes_over():
    barrel = _barrel()
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([_floor()])
    world = Soma(grid)                                   # Basic
    world.rebuild([_drum_brush(barrel)])
    world.step(TICK)
    world.impulse(barrel, [900.0, 400.0, 0.0])
    assert _lying(world, barrel) == 0                    # not yet: in the air


def test_a_shot_jolts_the_physics_barrel_it_hits_and_nothing_else():
    from types import SimpleNamespace
    from engine.logic_combat import LogicCombat
    from engine.prop_entity import Prop, PROP_Physics
    barrel = PROP_Physics(pos=[0.0, 0.0, 0.0], properties={'mass': 2.0})
    scenery = Prop(pos=[100.0, 0.0, 0.0])
    world = _world()
    world.rebuild([_drum_brush(barrel)])
    combat = SimpleNamespace(
        SHOT_PUSH=LogicCombat.SHOT_PUSH,
        logic=SimpleNamespace(session_runtime=SimpleNamespace(physics_world=world)))
    LogicCombat._jolt(combat, barrel, (1.0, 0.0, 0.0), 10)
    LogicCombat._jolt(combat, scenery, (1.0, 0.0, 0.0), 10)   # not a body: nothing
    assert world.get_body(barrel).velocity[0] == pytest.approx(
        LogicCombat.SHOT_PUSH * 10 / 2.0)
    assert world.get_body(barrel).velocity[0] < Soma.TOPPLE_SPEED   # a jolt, not a knock
    combat.logic.session_runtime.physics_world = None
    LogicCombat._jolt(combat, barrel, (1.0, 0.0, 0.0), 10)   # physics off: nothing


# -- drawing between steps: the projection, never the entity --------------------

class _Table:
    """The parts of engine.entity_table.EntityTable the overlay touches."""

    def __init__(self, things):
        self._slot_of_obj = {id(t): k for k, t in enumerate(things)}
        self.pos = np.array([list(t.pos) for t in things], dtype=np.float64)
        self.generation = 1
        self.draw_version = 0


def test_moving_bodies_are_drawn_between_steps_and_put_back_when_they_stop():
    from engine.logic_render import overlay_body_positions
    falling = _prop((0.0, 300.0, 0.0))
    resting = _prop((200.0, 0.0, 0.0))
    world = _build(falling, resting)
    world.wake(falling)
    _run(world, 9)                               # half way to the next step
    table = _Table([falling, resting])
    records = {}
    truth = list(falling.pos)
    assert overlay_body_positions(table, world, records) == 1
    drawn = table.pos[0].tolist()
    assert drawn[1] > truth[1]                   # drawn above: still falling
    assert falling.pos == truth                  # the entity is the simulation's
    assert table.pos[1].tolist() == resting.pos  # a body at rest: untouched
    assert table.draw_version == 1

    _run(world, 600)                             # it lands and sleeps
    assert not world.get_body(falling).awake
    overlay_body_positions(table, world, records)
    assert table.pos[0].tolist() == pytest.approx(falling.pos)   # put back
    assert overlay_body_positions(table, world, records) == 0    # and left alone


def test_basic_draws_every_body_where_it_is():
    world = Soma(SpatialGrid())
    world.spatial_grid.populate([_floor()])
    prop = _prop((0.0, 300.0, 0.0))
    world.rebuild([_drum_brush(prop)])
    world.wake(prop)
    world.step(TICK)
    assert world.render_positions() == ((), None)


def test_a_teleported_body_is_drawn_where_it_was_put_not_on_its_way():
    prop = _prop((0.0, 300.0, 0.0))
    world = _build(prop)
    world.wake(prop)
    _run(world, 9)
    prop.pos = [500.0, 300.0, 0.0]
    world.sync_entity_position(prop, wake=True)
    entities, blended = world.render_positions()
    if entities:
        assert blended[0].tolist() == pytest.approx([500.0, 300.0, 0.0])


def test_bodies_wedged_far_from_the_origin_still_go_to_sleep():
    """A correction too small for float32 to show, far from the origin,
    is no correction: it must not wake the bodies it nudges, step after
    step, so a world at rest stays at rest (and costs nothing)."""
    wall_a = {'pos': [5000.0 - 45.0, 50.0, 5000.0], 'size': [40.0, 100.0, 400.0], 'is_trigger': False}
    wall_b = {'pos': [5000.0 + 45.0, 50.0, 5000.0], 'size': [40.0, 100.0, 400.0], 'is_trigger': False}
    floor = _floor((5000.0, -50.0, 5000.0))
    # Two bodies in a gap too narrow for both: they can never be parted.
    first = _prop((5000.0, 0.0, 5000.0))
    second = _prop((5000.0, 0.0, 5000.0))
    world = _build(first, second, statics=[floor, wall_a, wall_b])
    _run(world, 60 * 6)
    assert not world._awake.any()
    calls = []
    original = world._contact_pairs
    world._contact_pairs = lambda rows: calls.append(1) or original(rows)
    _run(world, 60)
    assert calls == []
