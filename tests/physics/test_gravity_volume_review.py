"""Soma's bodies in gravity volumes: the edges of asking, waking and
holding -- what a body's gravity answer is kept for and when it is asked
again, what a change in a volume moves, and what the hands turn a body
about. Real SpatialGrid and GravityVolumes, as in play."""
import math

import numpy as np
import pytest

from engine.gravity_volumes import DIRECTIONS
from engine.physics import rigid
from tests.physics.test_gravity_volume_bodies import (
    HALF, INNER, TICK, _crate, _prop, _row, _run, _volume, _world)


def _floating(centre, **props):
    prop = _prop(centre, **props)
    brush = {'pos': list(centre), 'size': [40.0, 40.0, 40.0], '_physics_body': True,
             '_physics_entity': prop, '_collision_mode': 'aabb'}
    return prop, brush


def test_a_gravity_off_body_moved_while_volumes_are_in_play_is_drawn_where_it_is():
    """The solver moves a body with its Gravity off; the step must hand it
    on to be written back to its entity like any other moving body."""
    elsewhere = _volume('east', pos=(-300, 400, -300), size=(100, 100, 100))
    world, field, grid = _world(elsewhere)
    prop, brush = _floating((0.0, 300.0, 0.0), gravity=False)
    world.rebuild([brush])
    world.wake(prop, [300.0, 0.0, 0.0])
    i = _row(world, prop)

    _run(world, field, grid, 20)

    moved = world._rows.position[i, 0]
    assert moved > 50.0
    assert float(prop.pos[0]) == pytest.approx(moved, abs=1.0)


def test_a_gravity_change_neither_releases_nor_wakes_a_gravity_off_body():
    world, field, grid = _world(_volume('down'))
    prop, brush = _floating((0.0, 300.0, 0.0), gravity=False)
    world.rebuild([brush])
    i = _row(world, prop)
    _run(world, field, grid, 60)
    assert not world._rows.awake[i]

    field.handle_input(field.volumes[0].brush, 'SetGravity', 'east')
    _run(world, field, grid, 3)

    assert not world._rows.awake[i]
    assert world._rows.velocity[i] == pytest.approx((0.0, 0.0, 0.0))
    assert world._rows.spin[i] == pytest.approx((0.0, 0.0, 0.0))
    assert world._rows.position[i] == pytest.approx((0.0, 300.0, 0.0))


def test_a_falling_body_beside_a_gravity_change_is_still_released_and_woken():
    """What falls in the volume still goes the new way at once."""
    world, field, grid = _world(_volume('down'))
    prop, brush = _crate((0.0, HALF, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    _run(world, field, grid, 5)
    field.handle_input(field.volumes[0].brush, 'SetGravity', 'east')
    _run(world, field, grid, 3)
    assert world._rows.awake[i]
    assert world._rows.velocity[i, 0] > 0.0


def test_a_volume_switched_on_in_a_bodys_cell_pulls_it_once_it_flies_in():
    """The crate's answer is kept for its whole grid cell while the volume
    there is off. Switched on with the crate still out of its reach, the
    crate must still take the volume's gravity on flying into it."""
    target = _volume('east', pos=(300, 400, 300), size=(100, 100, 100))
    target['gravity_enabled'] = False
    world, field, grid = _world(target)
    prop, brush = _crate((100.0, 480.0, 300.0))
    world.rebuild([brush])
    world.wake(prop, [400.0, 0.0, 0.0])
    i = _row(world, prop)
    _run(world, field, grid, 2)
    assert np.isnan(world._rows.gravity[i]).all()

    field.handle_input(field.volumes[0].brush, 'Enable')
    pulled = False
    for _ in range(40):
        _run(world, field, grid, 1)
        x = world._rows.position[i]
        if 260.0 < x[0] < 340.0 and 360.0 < x[1] < 440.0:
            g = world._rows.gravity[i]
            pulled = bool(np.allclose(g, 800.0 * np.array(DIRECTIONS['east'])))
            if pulled:
                break
    assert pulled


def test_a_body_crossing_into_a_volume_pulling_as_the_world_does_falls_at_once():
    """From an east volume into a down/strength-1 one: the second holds it,
    so no grace from the first (the player is treated so too)."""
    west = _volume('east', pos=(-200, 400, 0), size=(400, 800, 800))
    east = _volume('down', pos=(200, 400, 0), size=(400, 800, 800))
    world, field, grid = _world(west, east)
    prop, brush = _crate((-60.0, 600.0, 0.0))
    world.rebuild([brush])
    world.wake(prop, [600.0, 0.0, 0.0])
    i = _row(world, prop)

    crossed = 0
    for _ in range(60):
        _run(world, field, grid, 1)
        if world._rows.position[i, 0] - HALF > 1.0:
            crossed += 1
            if crossed >= 3:
                break
    assert crossed >= 3
    assert np.isnan(world._rows.gravity[i]).all()


def test_a_body_put_nowhere_is_never_asked_its_gravity():
    """A body whose entity was put at no place sleeps there; asked anew
    (its answer dropped) while another body steps, the step goes on."""
    world, field, grid = _world(_volume('east', pos=(-300, 400, -300), size=(100, 100, 100)))
    lost, brush_a = _crate((0.0, 300.0, 0.0))
    other, brush_b = _crate((200.0, 300.0, 0.0))
    world.rebuild([brush_a, brush_b])
    _run(world, field, grid, 2)
    lost.pos = [float('nan')] * 3
    world.set_kinematic(lost, True)
    world.set_kinematic(lost, False)
    i = _row(world, lost)
    assert not np.isfinite(world._rows.position[i]).all()
    world.gravity_moved(lost)
    world.wake(other)

    _run(world, field, grid, 5)

    assert world._rows.position[_row(world, other), 1] < 300.0


def test_a_barrel_stood_up_in_an_east_volume_turns_in_the_hands_about_its_own_up():
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    world._topples[i] = True
    up = -np.array(DIRECTIONS['east'])

    world.hold(prop, (0.0, 300.0, 0.0), 0.0)
    axis = rigid.qmat(world._hold_q[i:i + 1])[0][:, 1]
    assert float(axis @ up) == pytest.approx(1.0, abs=1e-6)

    for turn in (90.0, -45.0, 180.0):
        world.hold(prop, (0.0, 300.0, 0.0), turn)
        axis = rigid.qmat(world._hold_q[i:i + 1])[0][:, 1]
        assert float(axis @ up) == pytest.approx(1.0, abs=1e-6)


def test_a_body_held_outside_any_volume_still_turns_about_the_vertical():
    world, field, grid = _world(_volume('east', pos=(-300, 400, -300), size=(100, 100, 100)))
    prop, brush = _crate((0.0, HALF, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    world.hold(prop, (0.0, 100.0, 0.0), 0.0)
    world.hold(prop, (0.0, 100.0, 0.0), 90.0)
    want = np.array([math.cos(math.radians(45.0)), 0.0, math.sin(math.radians(45.0)), 0.0])
    assert world._hold_q[i] == pytest.approx(want, abs=1e-9)


def test_a_barrel_already_standing_along_east_gravity_turns_in_the_hands_about_it():
    """Not tipped (it stands along its own up), so not stood up on taking
    -- it is still turned about that up, not the world's vertical."""
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    world._topples[i] = True
    s = math.sqrt(0.5)
    world._rows.orientation[i] = (s, 0.0, 0.0, s)       # its y axis along -x
    up = -np.array(DIRECTIONS['east'])

    for turn in (0.0, 90.0, -45.0, 180.0):
        world.hold(prop, (0.0, 300.0, 0.0), turn)
        axis = rigid.qmat(world._hold_q[i:i + 1])[0][:, 1]
        assert float(axis @ up) == pytest.approx(1.0, abs=1e-6)


def test_a_body_registered_nowhere_while_volumes_are_in_play_packs():
    """A fresh body whose origin is not a number is not asked its gravity
    while packing (its lean is read then)."""
    world, field, grid = _world(_volume('east'))
    lost, brush_a = _crate((float('nan'), 300.0, 0.0))
    other, brush_b = _crate((200.0, 300.0, 0.0))
    world.rebuild([brush_a, brush_b])
    world._pack()
    i = _row(world, lost)
    assert not world._gravity_known[i]
    assert np.isnan(world._rows.gravity[i]).all()
    # Put somewhere, it is asked as any other.
    world._rows.position[i] = (100.0, 300.0, 0.0)
    up, pull = world._ups(np.array([i, _row(world, other)]))
    assert up == pytest.approx(np.tile(-np.array(DIRECTIONS['east']), (2, 1)))


def test_turning_a_volume_leaves_a_body_held_by_a_smaller_one_inside_it_lying_still():
    """A crate at rest in a small east volume within a big one: turning the
    big one does not change the crate's gravity, so it is not let go (no
    spin, no drift) -- it is only asked again."""
    big = _volume('down')
    small = _volume('east', pos=(300, 100, 0), size=(200, 200, 200))
    world, field, grid = _world(big, small)
    prop, brush = _crate((INNER - HALF, HALF, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    _run(world, field, grid, 120)
    assert not world._rows.awake[i]
    at = world._rows.position[i].copy()

    field.handle_input(field.volumes[0].brush, 'SetGravity', 'north')
    _run(world, field, grid, 1)

    assert world._rows.spin[i] == pytest.approx((0.0, 0.0, 0.0), abs=1e-9)
    assert world._rows.velocity[i] == pytest.approx((0.0, 0.0, 0.0), abs=1e-6)
    assert world._rows.position[i] == pytest.approx(at, abs=1e-3)
    assert np.allclose(world._rows.gravity[i], 800.0 * np.array(DIRECTIONS['east']))


def test_turning_a_volume_still_lets_go_of_what_it_alone_holds():
    world, field, grid = _world(_volume('down'))
    prop, brush = _crate((0.0, HALF, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    _run(world, field, grid, 120)
    assert not world._rows.awake[i]

    field.handle_input(field.volumes[0].brush, 'SetGravity', 'up')
    _run(world, field, grid, 1)

    assert np.linalg.norm(world._rows.spin[i]) > 0.0
