"""Collision on a map with several terrains (engine.terrain_set, phase 2).

Collision asks a :class:`TerrainSet` what it asked the one terrain: the
height at a point comes from the terrain holding it, so a body or the
player stands on the second terrain as on the first, and the bulk query
answers what the single one does.
"""

import numpy as np
import pytest

from engine import terrain_set
from engine.physics.soma import Soma
from engine.spatial_grid import SpatialGrid
from engine.terrain import Terrain
from tests.helpers.worlds import box_brush
from tests.physics.test_dynamic_bodies import _drum_brush, _prop, _run


def _terrain(seed, x):
    terrain = Terrain(seed=seed)
    terrain.set_bounds(x, x + 1, 0, 1)
    terrain.enabled = terrain.solid = True
    return terrain


@pytest.fixture
def two():
    a, b = _terrain(1, 0), _terrain(2, 2)           # X 0..512 and 512..1024
    return a, b, terrain_set.TerrainSet([a, b])


def test_bulk_heights_are_each_terrains_own(two):
    a, b, both = two
    xs = np.array([10.0, 300.0, 600.0, 1000.0, 3000.0])
    zs = np.full_like(xs, 200.0)
    heights = both.get_heights_at_safe(xs, zs)
    np.testing.assert_allclose(heights[:2], a.get_heights_at_safe(xs[:2], zs[:2]))
    np.testing.assert_allclose(heights[2:4], b.get_heights_at_safe(xs[2:4], zs[2:4]))
    assert np.isnan(heights[4])
    for x, terrain in ((300.0, a), (700.0, b)):
        assert both.get_height_at_safe(x, 200.0) == pytest.approx(
            terrain.get_height_at_safe(x, 200.0))


def test_the_set_is_solid_when_any_terrain_is(two):
    a, b, both = two
    a.solid = False
    assert both.is_solid()
    b.solid = False
    assert not both.is_solid()


def test_one_terrain_is_its_own_collision_terrain(two):
    a, b, _both = two
    assert terrain_set.collision_terrain([]) is None
    assert terrain_set.collision_terrain([a]) is a
    assert isinstance(terrain_set.collision_terrain([a, b]), terrain_set.TerrainSet)


def test_a_body_lands_on_the_second_terrain(two):
    _a, b, both = two
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([box_brush('far', (9000, 0, 9000), (10, 10, 10))])
    grid.set_terrain(both)
    world = Soma(grid)
    prop = _prop((760.0, 900.0, 260.0), friction=1.0)
    world.rebuild([_drum_brush(prop)])
    world.wake(prop)
    _run(world, 900)
    body = world.get_body(prop)
    x, _y, z = body.centre
    assert 512.0 < x < 1024.0
    ground = b.get_height_at_safe(x, z)
    assert body.centre[1] > ground
    assert body.centre[1] - ground < 100.0             # on it, not through it


def test_the_player_stands_on_the_second_terrain(two):
    import glm
    from engine.player import Player
    _a, b, both = two
    player = Player(760.0, 260.0, 0.0)
    player.pos = glm.vec3(760.0, b.get_height_at_safe(760.0, 260.0) + 300.0, 260.0)
    for _ in range(240):
        player.update(1.0 / 60.0, glm.vec3(0.0), False, False, [], terrain=both)
    feet = player.pos.y - player.height / 2.0
    assert feet == pytest.approx(b.get_height_at_safe(player.pos.x, player.pos.z), abs=1.0)


def test_a_packaged_map_with_two_terrains_builds_both():
    # The Android player's world (its suite runs in the player's runtime).
    world_module = pytest.importorskip("player.world", exc_type=ImportError)
    PlayerWorld = world_module.PlayerWorld
    textures = {f: "default.png" for f in ("north", "south", "east", "west", "top", "down")}
    a, b = _terrain(1, 0), _terrain(2, 2)
    terrains = terrain_set.build_terrains([a.to_dict(), b.to_dict()], Terrain)
    level = terrain_set.set_level_terrains(
        {"brushes": [{"pos": [0, -16, 0], "size": [64, 32, 64], "textures": textures}],
         "things": [{"type": "PlayerStart", "pos": [0, 600, 0]}]},
        [t.to_dict() for t in terrains])
    world = PlayerWorld(level)
    try:
        assert [t.id for t in world.terrains] == [t.id for t in terrains]
        assert world.terrain is world.terrains[0]
        runtime = world.logic.world_runtime.terrain
        assert isinstance(runtime, terrain_set.TerrainSet) and len(runtime) == 2
    finally:
        world.close()
