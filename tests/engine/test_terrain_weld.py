"""Terrains that touch are one surface (engine.terrain_set.weld_terrains).

* On a shared edge both terrains have the same height: the mean of their
  own surfaces there. A blend's width in, each is its own again.
* Four meeting at a corner, or one edge only partly shared: still one
  surface, the same from whichever terrain it is asked.
* The samples beyond a chunk's edge (its normals) read the same surface.
* No wall where they join, the finest detail along the join, and a change
  to one rebuilds the other where they meet.
* Collision across the join finds no step.
* A lone terrain, or one built as blocks, is not welded.
"""

import numpy as np
import pytest

from engine import terrain_set
from engine.terrain import Terrain
from engine.terrain_table import GRID_BORDER as B


def _terrain(seed, x0, x1, z0=0, z1=1):
    terrain = Terrain(seed=seed)
    terrain.set_bounds(x0, x1, z0, z1)
    terrain.enabled = terrain.solid = True
    return terrain


def _h(terrain, xs, zs):
    return terrain._get_heights_batch(np.asarray(xs, np.float32), np.asarray(zs, np.float32))


@pytest.fixture
def pair():
    a, b = _terrain(1, 0, 1), _terrain(9, 2, 3)     # X 0..512 | 512..1024
    own = (_h(a, [512.0] * 3, [10.0, 200.0, 500.0]), _h(b, [512.0] * 3, [10.0, 200.0, 500.0]),
           _h(a, [100.0], [200.0]), _h(b, [900.0], [200.0]))
    assert terrain_set.weld_terrains([a, b])
    return a, b, own


def test_the_shared_edge_is_one_height_the_mean_of_both(pair):
    a, b, (edge_a, edge_b, _, _) = pair
    zs = np.linspace(0.0, 512.0, 193)
    xs = np.full_like(zs, 512.0)
    np.testing.assert_array_equal(_h(a, xs, zs), _h(b, xs, zs))
    np.testing.assert_allclose(_h(a, [512.0] * 3, [10.0, 200.0, 500.0]),
                               (edge_a + edge_b) / 2.0, atol=1e-3)


def test_away_from_the_join_each_is_its_own(pair):
    a, b, (_, _, inside_a, inside_b) = pair
    np.testing.assert_array_equal(_h(a, [100.0], [200.0]), inside_a)
    np.testing.assert_array_equal(_h(b, [900.0], [200.0]), inside_b)


def test_the_chunk_grids_meet_and_their_borders_agree(pair):
    a, b, _ = pair
    ga = a._grid_heights(256.0, 0.0, 256.0, 48)
    gb = b._grid_heights(512.0, 0.0, 256.0, 48)
    np.testing.assert_array_equal(ga[B + 48, B:B + 49], gb[B, B:B + 49])
    # The samples beyond A's edge are B's first ones (the normals' input).
    np.testing.assert_allclose(ga[B + 49:, B:B + 49], gb[B + 1:2 * B + 1, B:B + 49], atol=1e-3)


def test_four_terrains_meeting_at_a_corner_are_one_surface():
    ts = [_terrain(1, 0, 1, 0, 1), _terrain(2, 2, 3, 0, 1),
          _terrain(3, 0, 1, 2, 3), _terrain(4, 2, 3, 2, 3)]
    terrain_set.weld_terrains(ts)
    assert all(len(t._weld_members) == 4 for t in ts)
    for x, z in ((512.0, 512.0), (512.0, 300.0), (300.0, 512.0), (512.0, 700.0)):
        heights = [float(_h(t, [x], [z])[0]) for t in ts]
        assert max(heights) - min(heights) < 1e-3, (x, z, heights)


def test_an_edge_shared_in_part():
    a = _terrain(1, 0, 1, 0, 3)                     # Z 0..1024
    b = _terrain(2, 2, 3, 1, 2)                     # Z 256..768 only
    terrain_set.weld_terrains([a, b])
    assert a._weld_joins == ((1, 256.0, 768.0),)
    zs = np.linspace(256.0, 768.0, 65)
    np.testing.assert_array_equal(_h(a, [512.0] * 65, zs), _h(b, [512.0] * 65, zs))


def test_no_wall_on_a_joined_side_and_a_lone_terrains_frame_is_as_it_was(pair):
    from engine.renderer.core.terrain_gl import TerrainGL
    a, b, _ = pair
    skirt = a._published_skirt()
    assert len(skirt) == 9 and skirt[8] == ((1, 0.0, 512.0),)
    world = np.array([[256.0, 0.0], [256.0, 256.0], [0.0, 0.0]])
    sides = TerrainGL.edge_sides(world, np.full(3, 256.0), skirt)
    assert (0, 1) not in sides and (1, 1) not in sides         # the +x join
    assert (2, 0) in sides and (0, 2) in sides                 # the open edges
    lone = _terrain(1, 0, 1)
    assert len(lone._published_skirt()) == 8


def test_the_join_is_built_at_the_finest_detail(pair):
    a, _b, _ = pair
    a.table.ensure_bounds(a._chunk_bounds(), a.chunk_size, a.offset_x, a.offset_z)
    slots = a.table.live_slots()
    pinned = a._joined_edge_slots(slots)
    xs = a.table.world[slots, 0]
    assert pinned.sum() == 2 and (xs[pinned] == 256.0).all()


def test_a_sculpt_near_the_join_rebuilds_the_other_side(pair):
    a, b, _ = pair
    for t in (a, b):
        t.table.ensure_bounds(t._chunk_bounds(), t.chunk_size, t.offset_x, t.offset_z)
        slots = t.table.live_slots()
        t.table.dirty[slots] = False
    a.apply_sculpt_at(500.0, 100.0, 20.0, 10.0)
    slots = b.table.live_slots()
    near = b.table.world[slots, 0] == 512.0
    assert b.table.dirty[slots[near]].any()
    far = (b.table.world[slots, 0] == 768.0)
    assert not b.table.dirty[slots[far]].any()


def test_no_step_across_the_join(pair):
    a, b, _ = pair
    both = terrain_set.TerrainSet([a, b])
    xs = np.linspace(480.0, 544.0, 257)
    heights = np.array([both.get_height_at_safe(x, 200.0) for x in xs])
    steps = np.abs(np.diff(heights))
    assert steps.max() < 0.5, f"a {steps.max():.3f} step at the join"
    bulk = both.get_heights_at_safe(xs, np.full_like(xs, 200.0))
    np.testing.assert_allclose(bulk, heights, atol=1e-2)


def test_the_layers_run_over_the_group(pair):
    a, b, _ = pair
    lo = min(a.own_height_range()[0], b.own_height_range()[0])
    hi = max(a.own_height_range()[1], b.own_height_range()[1])
    assert a._layer_height_range() == b._layer_height_range() == pytest.approx((lo, hi))


def test_lone_apart_or_blocks_terrains_are_not_welded():
    a, b = _terrain(1, 0, 1), _terrain(2, 3, 4)     # a chunk apart
    assert not terrain_set.weld_terrains([a, b])
    assert a._weld_members == () == b._weld_members
    c = _terrain(3, 2, 2)
    c.set_appearance(terrace_mode='blocks')
    terrain_set.weld_terrains([a, c])
    assert a._weld_members == ()


def test_unwelding_restores_the_own_surface(pair):
    a, b, (edge_a, _, _, _) = pair
    b.set_bounds(4, 5, 0, 1)                        # moved away
    terrain_set.weld_terrains([a, b])
    assert a._weld_members == ()
    np.testing.assert_array_equal(_h(a, [512.0] * 3, [10.0, 200.0, 500.0]), edge_a)
