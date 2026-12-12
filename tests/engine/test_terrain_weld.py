"""Terrains that touch are one surface (engine.terrain_set.weld_terrains).

* On a shared edge both terrains have the same height: (with the join's
  meander off) the mean of their own surfaces there. A blend's width in,
  each is its own again.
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


#: What the fixtures below tune on each terrain _terrain makes (set on the
#: terrain itself; the Terrain class is never patched).
_TUNING = {}


def _terrain(seed, x0, x1, z0=0, z1=1):
    terrain = Terrain(seed=seed)
    for name, value in _TUNING.items():
        setattr(terrain, name, value)
    terrain.set_bounds(x0, x1, z0, z1)
    terrain.enabled = terrain.solid = True
    return terrain


def _h(terrain, xs, zs):
    return terrain._get_heights_batch(np.asarray(xs, np.float32), np.asarray(zs, np.float32))


@pytest.fixture
def narrow(monkeypatch):
    """The blend as these tests measure it: a quarter chunk each side of
    the join, not meandering (tests/engine/test_terrain_biome_blend.py has
    the wide, meandering default)."""
    monkeypatch.setitem(_TUNING, 'blend_width', 0.5)
    monkeypatch.setitem(_TUNING, 'WELD_JITTER', 0.0)


@pytest.fixture
def pair():
    a, b = _terrain(1, 0, 1), _terrain(9, 2, 3)     # X 0..512 | 512..1024
    own = (_h(a, [512.0] * 3, [10.0, 200.0, 500.0]), _h(b, [512.0] * 3, [10.0, 200.0, 500.0]),
           _h(a, [100.0], [200.0]), _h(b, [900.0], [200.0]))
    assert terrain_set.weld_terrains([a, b])
    return a, b, own


def test_the_shared_edge_is_one_height_the_mean_of_both(narrow, pair):
    a, b, (edge_a, edge_b, _, _) = pair
    zs = np.linspace(0.0, 512.0, 193)
    xs = np.full_like(zs, 512.0)
    np.testing.assert_array_equal(_h(a, xs, zs), _h(b, xs, zs))
    np.testing.assert_allclose(_h(a, [512.0] * 3, [10.0, 200.0, 500.0]),
                               (edge_a + edge_b) / 2.0, atol=1e-3)


def test_away_from_the_join_each_is_its_own(narrow, pair):
    # Narrow: at its default width (and jitter, seeded by the terrain's id)
    # the blend may reach 486 units in, past both points.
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


@pytest.mark.qt                     # terrain_gl imports PyOpenGL (not called)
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


def test_a_sculpt_near_the_join_rebuilds_the_other_side(narrow, pair):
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


# -- grass across the join ------------------------------------------------------

@pytest.fixture
def even_grass(monkeypatch):
    """Grass grows wherever it may (no clearings, no height layer), so how
    dense it is is the terrains' settings alone."""
    monkeypatch.setitem(_TUNING, '_grass_chance', lambda tx, tz, h0: np.ones(len(tx)))


def _meadows(a_grass, b_grass):
    """Two welded meadows, X 0..512 | 512..1024, every chunk built, with
    ``set_grass`` arguments *a_grass*, *b_grass* (None: no grass)."""
    pair = []
    for seed, x0, x1, grass in ((3, 0, 1, a_grass), (3, 2, 3, b_grass)):
        t = _terrain(seed, x0, x1)
        t.flat_mode = True
        t.grass_height_range = (0.0, 1.0)
        t.set_grass(grass is not None, **(grass or {}))
        pair.append(t)
    assert terrain_set.weld_terrains(pair)
    return pair


def _all_blades(terrain):
    out = []
    for cx in range(terrain.min_chunk_x, terrain.max_chunk_x + 1):
        for cz in range(terrain.min_chunk_z, terrain.max_chunk_z + 1):
            slot = terrain.table.ensure(cx, cz, terrain.chunk_size,
                                        terrain.offset_x, terrain.offset_z)
            terrain.table.store(slot, 8, terrain.LOD_RESOLUTIONS.index(8),
                                terrain._chunk_heights(slot, 8))
            out.append(terrain._generate_grass_blades(slot))
    return np.concatenate(out)


def test_grass_density_runs_on_across_the_join(narrow, even_grass):
    """Grass on one side only: it thins out across the band, half as dense
    at the join, rather than stopping at it -- and the grassless terrain
    grows the other half of the fade."""
    a, b = _meadows(dict(density=0.05), None)
    assert b._grass_active() and b.publish().grass_enabled
    blades = np.concatenate([_all_blades(a), _all_blades(b)])
    x = blades[:, 0]
    deep = np.count_nonzero((x > 256.0) & (x < 384.0)) / 128.0
    def per_unit(lo, hi):
        return np.count_nonzero((x >= lo) & (x < hi)) / (hi - lo)
    assert deep > 0
    assert per_unit(492.0, 512.0) == pytest.approx(per_unit(512.0, 532.0), rel=0.5)
    assert 0.25 * deep < per_unit(500.0, 524.0) < 0.75 * deep
    assert per_unit(512.0, 580.0) > 0                       # b's half of the fade
    assert per_unit(600.0, 1024.0) == 0                     # and none of its own


def test_blade_colour_and_height_blend_across_the_join(narrow, even_grass):
    a, b = _meadows(dict(density=0.05, color=(1.0, 0.0, 0.0), height=4.0),
                    dict(density=0.05, color=(0.0, 1.0, 0.0), height=12.0))
    assert a.publish().grass_match_ground       # every blade carries its colour
    ba, bb = _all_blades(a), _all_blades(b)
    for blades in (ba, bb):
        at = np.abs(blades[:, 0] - 512.0) < 4.0
        assert at.any()
        np.testing.assert_allclose(blades[at, 6:9].mean(axis=0), [0.5, 0.5, 0.0], atol=0.08)
    far_a = ba[ba[:, 0] < 300.0]
    np.testing.assert_allclose(far_a[:, 6:9], np.tile([1.0, 0.0, 0.0], (len(far_a), 1)))
    # Height: b's blades at the join are drawn half as tall as its own.
    at_b = np.abs(bb[:, 0] - 512.0) < 4.0
    far_b = bb[:, 0] > 800.0
    ratio = bb[at_b, 3].mean() / bb[far_b, 3].mean()
    assert ratio == pytest.approx(8.0 / 12.0, rel=0.12)


def test_a_grass_change_on_one_side_redoes_the_others_blades():
    a, b = _meadows(dict(density=0.05), dict(density=0.05))
    _all_blades(b)
    b.table.grass_dirty[:] = False
    a.set_grass(True, color=(0.2, 0.3, 0.4))
    cap = b.table._capacity
    assert b.table.grass_dirty[:cap][b.table.live[:cap]].all()
