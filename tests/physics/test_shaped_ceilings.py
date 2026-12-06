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


def _thin_clipped_slab():
    from engine.physics import rigid
    from engine.spatial_grid import SpatialGrid
    # 3 units at x = 0 (598..601): thinner than two seams.
    brush = angled_brush('slab', pos=(0, 600, 0), size=(400, 4, 400),
                         clip_normal=(0.02, 1.0, 0.0))
    brush['is_trigger'] = False
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([brush])
    return rigid, grid


@pytest.mark.parametrize('centred', [True, False])
def test_a_point_coming_up_into_a_thin_clipped_slab_meets_its_underside(centred):
    rigid, grid = _thin_clipped_slab()
    point, before = np.array([[0.0, 598.25, 0.0]]), np.array([[0.0, 597.0, 0.0]])
    centres = np.array([[0.0, 580.0, 0.0]]) if centred else None
    depth, normal = rigid.world_contacts(grid, point, before, centres=centres)
    assert depth[0] == pytest.approx(0.25, abs=1e-6)
    assert normal[0] == pytest.approx((0.0, -1.0, 0.0))


@pytest.mark.parametrize('centred', [True, False])
def test_a_point_coming_down_into_a_thin_clipped_slab_still_meets_its_top(centred):
    rigid, grid = _thin_clipped_slab()
    point, before = np.array([[0.0, 599.0, 0.0]]), np.array([[0.0, 603.0, 0.0]])
    centres = np.array([[0.0, 620.0, 0.0]]) if centred else None
    depth, normal = rigid.world_contacts(grid, point, before, centres=centres)
    assert normal[0, 1] > 0.99
    assert depth[0] == pytest.approx(2.0, abs=0.05)
