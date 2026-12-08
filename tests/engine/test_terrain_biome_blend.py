"""Terrains of different biomes that touch blend over a wide band
(engine.terrain_set.weld_terrains, Terrain._weld_batch).

* Rocky Mountains beside Desert: across the band the ground runs from one
  to the other as foothills, not a ramp -- the slope the blend itself adds
  is no steeper than the steeper biome's own typical slope -- and beyond the
  band each is its own biome again, to the last bit.
* The join meanders (low-frequency waves seeded by each terrain's id): the
  same every time for the same ids, another line for other ids, and still
  one surface from either side.
* The band's width is each terrain's Blend Width; the wider of two is used
  on both sides, and it is saved.
* A sculpt near the join stands at its full height (it is not blended
  away), the other side is rebuilt, and collision is the drawn surface.
* A biome edit on one side rebuilds the other side's band.
* Grass and trees thin out across the band rather than stopping at a line.
"""

import numpy as np
import pytest

from engine import terrain_set
from engine.terrain import Terrain

EDGE = 768.0                       # the join: A is X -768..768, B 768..2304
STEP = 8.0


#: What a test tunes on each terrain _mountains_and_desert makes (set on
#: the terrain itself; the Terrain class is never patched).
_TUNING = {}


def _mountains_and_desert(a_id='a' * 32, b_id='b' * 32, weld=True):
    a = Terrain(seed=1)
    a.set_bounds(-3, 2, -3, 2)
    a.set_biome('rocky_mountains')
    b = Terrain(seed=2)
    b.set_bounds(3, 8, -3, 2)
    b.set_biome('desert')
    a.id, b.id = a_id, b_id
    for t in (a, b):
        for name, value in _TUNING.items():
            setattr(t, name, value)
        t.enabled = t.solid = True
    if weld:
        assert terrain_set.weld_terrains([a, b])
    return a, b


def _h(terrain, xs, z):
    xs = np.asarray(xs, dtype=np.float32)
    return terrain._get_heights_batch(xs, np.full(len(xs), z, np.float32)).astype(np.float64)


def _typical_slope(terrain, x0, x1):
    """The 95th percentile of the terrain's own slope along X."""
    xs = np.arange(x0, x1, STEP)
    slopes = [np.abs(np.diff(_h(terrain, xs, z))) / STEP
              for z in np.linspace(-700.0, 700.0, 15)]
    return float(np.percentile(np.concatenate(slopes), 95))


def _blend_ramp(width, jitter, monkeypatch):
    """The most slope the blend adds across the join: the welded surface's
    slope less the blend of the two biomes' own slopes there."""
    monkeypatch.setitem(_TUNING, 'WELD_JITTER', jitter)
    own_a, own_b = _mountains_and_desert(weld=False)
    a, b = _mountains_and_desert()
    for t in (a, b):
        t.set_blend_width(width)
    band, reach = a._weld_blend(), a._weld_reach()
    xs = np.arange(EDGE - reach - 64.0, EDGE + reach + 64.0, STEP)
    worst = 0.0
    for z in np.linspace(-700.0, 700.0, 29):
        welded = _h(a, xs, z)
        wa = a._weld_weight(xs, np.full_like(xs, z), band)
        wb = b._weld_weight(xs, np.full_like(xs, z), band)
        share = wa / (wa + wb)
        mid = 0.5 * (share[1:] + share[:-1])
        own = mid * np.diff(_h(own_a, xs, z)) + (1.0 - mid) * np.diff(_h(own_b, xs, z))
        worst = max(worst, float(np.abs(np.diff(welded) - own).max() / STEP))
    return worst


def test_mountains_run_into_desert_as_foothills_not_a_ramp(monkeypatch):
    own_a, own_b = _mountains_and_desert(weld=False)
    typical = max(_typical_slope(own_a, -700.0, 700.0),
                  _typical_slope(own_b, 840.0, 2240.0))
    ramp = _blend_ramp(Terrain.DEFAULT_BLEND_WIDTH, Terrain.WELD_JITTER, monkeypatch)
    assert ramp < typical, f"the blend adds a {ramp:.2f} slope (typical {typical:.2f})"
    # The old quarter-chunk blend was the ramp this replaces.
    assert _blend_ramp(0.5, 0.0, monkeypatch) > typical


def test_the_surface_is_continuous_and_one_from_either_side():
    a, b = _mountains_and_desert()
    reach = a._weld_reach()
    xs = np.arange(EDGE - reach, EDGE + reach, 2.0)
    for z in np.linspace(-700.0, 700.0, 11):
        ha, hb = _h(a, xs, z), _h(b, xs, z)
        np.testing.assert_array_equal(ha, hb)
        assert np.abs(np.diff(ha)).max() < 8.0         # no step anywhere


def test_beyond_the_band_each_is_its_own_biome():
    own_a, own_b = _mountains_and_desert(weld=False)
    a, b = _mountains_and_desert()
    reach = a._weld_reach()
    xa = np.arange(-760.0, EDGE - reach - 1.0, 16.0)
    xb = np.arange(EDGE + reach + 1.0, 2300.0, 16.0)
    for z in (-600.0, 0.0, 600.0):
        np.testing.assert_array_equal(_h(a, xa, z), _h(own_a, xa, z))
        np.testing.assert_array_equal(_h(b, xb, z), _h(own_b, xb, z))
    # And within it, the two are mixed: neither one's own.
    xs = np.array([EDGE - 40.0, EDGE + 40.0])
    assert not np.allclose(_h(a, xs, 0.0), _h(own_a, xs, 0.0))
    assert not np.allclose(_h(b, xs, 0.0), _h(own_b, xs, 0.0))


def _half_way_line(a, b):
    """Where along X the two weigh the same, for Z across the join."""
    band = a._weld_blend()
    xs = np.arange(EDGE - 400.0, EDGE + 400.0, 1.0)
    zs = np.linspace(-560.0, 560.0, 29)       # clear of the corners
    out = []
    for z in zs:
        zz = np.full_like(xs, z)
        share = a._weld_weight(xs, zz, band) / (
            a._weld_weight(xs, zz, band) + b._weld_weight(xs, zz, band))
        out.append(xs[np.argmin(np.abs(share - 0.5))])
    return np.array(out)


def test_the_join_meanders_and_the_same_ids_give_the_same_line():
    line = _half_way_line(*_mountains_and_desert())
    assert line.max() - line.min() > 0.25 * Terrain.DEFAULT_BLEND_WIDTH * 256.0 * 0.5
    # Smooth: a meander, not noise.
    assert np.abs(np.diff(line)).max() < 40.0
    again = _half_way_line(*_mountains_and_desert())
    np.testing.assert_array_equal(line, again)
    a1, b1 = _mountains_and_desert()
    a2, b2 = _mountains_and_desert()
    z = np.linspace(-700.0, 700.0, 9)
    np.testing.assert_array_equal(_h(a1, np.full(9, EDGE), 0.0), _h(a2, np.full(9, EDGE), 0.0))
    other = _half_way_line(*_mountains_and_desert(a_id='c' * 32, b_id='d' * 32))
    assert np.abs(other - line).max() > 20.0
    del z


def test_the_wider_blend_width_is_used_on_both_sides_and_saved():
    a, b = _mountains_and_desert()
    assert a._weld_blend() == b._weld_blend() == 256.0          # 2 chunks: 1 a side
    assert a.set_blend_width(5.0)
    assert a._weld_blend() == b._weld_blend() == 640.0
    assert b.set_blend_width(1.0) and a._weld_blend() == 640.0
    record = a.to_dict()
    assert record['blend_width'] == 5.0
    again = Terrain(seed=1)
    again.from_dict(record)
    assert again.blend_width == 5.0
    assert 'blend_width' not in b.to_dict() or b.to_dict()['blend_width'] == 1.0
    plain = Terrain(seed=3)
    assert 'blend_width' not in plain.to_dict()                 # the default: as before
    assert not a.set_blend_width(5.0)
    a.set_blend_width(100.0)
    assert a.blend_width == Terrain.BLEND_WIDTH_RANGE[1]


def test_a_sculpt_by_the_join_stands_at_full_height_and_collides_as_drawn():
    a, b = _mountains_and_desert()
    x, z = EDGE - 30.0, 100.0
    before = float(_h(a, [x], z)[0])
    for t in (a, b):
        t.table.ensure_bounds(t._chunk_bounds(), t.chunk_size, t.offset_x, t.offset_z)
        t.table.dirty[t.table.live_slots()] = False
    a.apply_sculpt_at(x, z, 120.0, 40.0)
    raised = float(a._sample_sculpt_batch(np.array([x], np.float32),
                                          np.array([z], np.float32))[0])
    after = float(_h(a, [x], z)[0])
    assert after - before == pytest.approx(raised, abs=0.05)    # not blended away
    assert float(_h(b, [x], z)[0]) == after                     # one surface
    slots = b.table.live_slots()
    assert b.table.dirty[slots[b.table.world[slots, 0] == EDGE]].any()
    # Collision is the built surface, here as on screen.
    both = terrain_set.TerrainSet([a, b])
    for t in (a, b):
        for slot in t.table.live_slots():
            t.table.store(slot, 48, t.LOD_RESOLUTIONS.index(48), t._chunk_heights(slot, 48))
    step = a.chunk_size / 48.0
    gz = round(z / step) * step                                 # on the grid
    for k in range(-24, 25, 4):
        px = EDGE + k * step
        drawn = both.get_height_at_safe(px, gz)
        assert drawn == pytest.approx(float(_h(a, [px], gz)[0]), abs=1e-2)


def test_a_biome_edit_rebuilds_the_other_sides_band():
    a, b = _mountains_and_desert()
    for t in (a, b):
        t.table.ensure_bounds(t._chunk_bounds(), t.chunk_size, t.offset_x, t.offset_z)
        t.table.dirty[t.table.live_slots()] = False
    a.biome.height_scale = 450.0
    a.mark_all_dirty()
    slots = b.table.live_slots()
    xs = b.table.world[slots, 0]
    reach = a._weld_reach()
    assert b.table.dirty[slots[xs < EDGE + reach]].all()
    assert not b.table.dirty[slots[xs >= EDGE + reach]].any()


# -- what the Features tab scatters ---------------------------------------------

@pytest.fixture
def even_grass(monkeypatch):
    monkeypatch.setitem(_TUNING, '_grass_chance', lambda tx, tz, h0: np.ones(len(tx)))


def _blades(terrain):
    out = []
    for slot in terrain.table.live_slots():
        terrain.table.store(slot, 8, terrain.LOD_RESOLUTIONS.index(8),
                            terrain._chunk_heights(slot, 8))
        out.append(terrain._generate_grass_blades(slot))
    return np.concatenate(out)


def test_grass_thins_out_across_the_whole_band(even_grass):
    a, b = _mountains_and_desert()
    for t in (a, b):
        t.grass_height_range = (0.0, 1.0)
    a.set_grass(True, density=0.02)
    b.set_grass(False)
    for t in (a, b):
        t.table.ensure_bounds(t._chunk_bounds(), t.chunk_size, t.offset_x, t.offset_z)
    blades = np.concatenate([_blades(a), _blades(b)])
    x = blades[:, 0]
    band = a._weld_blend()
    edges = np.linspace(EDGE - 1.6 * band, EDGE + 1.6 * band, 9)
    counts = np.histogram(x, bins=edges)[0].astype(float)
    deep = np.count_nonzero((x > -600.0) & (x < -200.0)) / 400.0 * (edges[1] - edges[0])
    share = counts / deep
    assert share[0] > 0.8 and share[-1] < 0.1
    # A fade, not a cliff: every step between bins is a part of it.
    assert np.abs(np.diff(share)).max() < 0.45
    assert np.count_nonzero((share > 0.1) & (share < 0.9)) >= 3


def test_trees_cross_fade_over_the_band():
    a, b = _mountains_and_desert()
    a.biome.trees_enabled, a.biome.tree_density = True, 0.02
    assert b.biome.tree_density == 0.0
    trees = [t['pos'] for t in a.generate_tree_data() + b.generate_tree_data()]
    x = np.array([p[0] for p in trees])
    band = a._weld_blend()
    inner = np.count_nonzero((x > EDGE - 2 * band) & (x < EDGE - band)) / band
    at = np.count_nonzero(np.abs(x - EDGE) < 0.5 * band) / band
    outer = np.count_nonzero((x > EDGE + 1.6 * band))
    assert inner > 0
    assert 0.15 * inner < at < 0.85 * inner
    assert np.count_nonzero((x > EDGE) & (x < EDGE + band)) > 0   # the desert's part of the fade
    assert outer == 0


def test_a_biome_edit_is_the_terrains_own():
    """The terrain editor sets a terrain's biome values in place: the edit
    is that terrain's alone -- not another's that started from the same
    preset, nor the preset itself (it used to be shared by all of them)."""
    from engine.terrain import BIOMES, DEFAULT_BIOME
    preset = BIOMES['desert'].height_scale
    a, b = Terrain(seed=1), Terrain(seed=2)
    for t in (a, b):
        t.set_biome('desert')
    a.biome.height_scale = preset + 123.0
    assert b.biome.height_scale == preset
    assert BIOMES['desert'].height_scale == preset
    a.set_biome('desert')                       # choosing the preset again resets it
    assert a.biome.height_scale == preset
    default = Terrain(seed=3)
    default.biome.base_height += 50.0
    assert Terrain(seed=4).biome.base_height == BIOMES[DEFAULT_BIOME].base_height
