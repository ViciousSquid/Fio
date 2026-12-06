"""A body meets the underside of a clipped (angled) brush as it meets a
box's: falling up into it in an up volume, or thrown up into it under the
world's gravity, it stops there instead of passing through or being pushed
out of a side."""
import numpy as np
import pytest

from tests.helpers.worlds import angled_brush, box_brush
from tests.physics.test_gravity_volume_bodies import (
    HALF, _crate, _room_walls, _row, _run, _volume, _world)

BOTTOM = 560.0                  # the slab hangs from here to 760, 400 square


def _slab(kind):
    if kind == 'box':
        brush = box_brush('ceiling', (0, 660, 0), (400, 200, 400))
    elif kind == 'clipped top':
        brush = angled_brush('ceiling', pos=(0, 660, 0), size=(400, 200, 400),
                             clip_normal=(0.3, 1.0, 0.0))
    else:                       # its underside sloping
        brush = angled_brush('ceiling', pos=(0, 660, 0), size=(400, 200, 400),
                             clip_normal=(0.3, -1.0, 0.0))
    brush['is_trigger'] = False
    return brush


def _settle(kind, direction, velocity=(0.0, 0.0, 0.0), ticks=480):
    world, field, grid = _world(_volume(direction), walls=_room_walls() + [_slab(kind)])
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world.wake(prop, list(velocity))
    _run(world, field, grid, ticks)
    i = _row(world, prop)
    return world._rows.position[i].copy(), bool(world._rows.awake[i])


@pytest.mark.parametrize('kind', ['box', 'clipped top'])
def test_a_crate_falling_up_rests_under_a_flat_bottomed_ceiling(kind):
    centre, awake = _settle(kind, 'up')
    assert centre == pytest.approx((0.0, BOTTOM - HALF, 0.0), abs=0.5)
    assert not awake


def test_a_crate_falling_up_rests_against_a_sloping_underside():
    centre, awake = _settle('sloping underside', 'up')
    # Under the slab, square to its underside: half a crate off that plane.
    n = np.array([0.3, -1.0, 0.0]) / np.hypot(0.3, 1.0)
    quarter = np.array([0.0, 660.0, 0.0]) + n * 50.0
    gap = float(n @ centre - n @ quarter)
    assert gap == pytest.approx(HALF, abs=0.5)
    assert abs(centre[0]) < 200.0 - HALF
    assert not awake


@pytest.mark.parametrize('kind', ['box', 'clipped top'])
def test_a_crate_thrown_up_into_a_ceiling_falls_back_straight_down(kind):
    centre, awake = _settle(kind, 'down', velocity=(0.0, 1500.0, 0.0))
    assert centre == pytest.approx((0.0, HALF, 0.0), abs=0.5)
    assert not awake
