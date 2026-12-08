"""Big World with several terrains (engine.terrain_set).

* ``terrain_stream`` and ``terrain_fill`` stream every terrain round the
  camera, each inside its own bounds; stopping restores each exactly.
* ``terrain_fill`` fills the map's first terrain over the world, with a hole
  where each other terrain is: no fill chunk under it, collision there is
  the other terrain's, and the hole's edge is welded like any other join.
* A lone terrain behaves as it always did.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="Big World sessions run on a real LogicThread")

pytestmark = pytest.mark.qt

from engine import terrain_set                                    # noqa: E402
from engine.terrain import Terrain                                # noqa: E402
from plugins.bigworld.runtime import BigWorldSession              # noqa: E402

from .test_bigworld import make_brush, make_logic                 # noqa: E402

CS = 256.0


class _Camera:
    def __init__(self, x, z):
        self.x, self.y, self.z = float(x), 0.0, float(z)


def _terrains():
    """Terrain #0 (X -512..0) and #1 (X 512..1024), apart, both Z 0..512."""
    first, second = Terrain(seed=3), Terrain(seed=9)
    first.set_bounds(-2, -1, 0, 1)
    second.set_bounds(2, 3, 0, 1)
    return first, second


def _session(terrains, **kwargs):
    brushes = [make_brush(x, 0, z) for x in range(-3000, 3001, 1000)
               for z in range(-2000, 2001, 1000)]
    logic = make_logic(brushes, [], terrain=terrain_set.collision_terrain(terrains))
    return BigWorldSession(logic, activation_radius=2048.0,
                           deactivation_radius=2304.0, **kwargs)


def _state(terrain):
    return (terrain.streaming, terrain.stream_radius, terrain.stream_evict_padding,
            terrain.min_chunk_x, terrain.max_chunk_x, terrain.min_chunk_z,
            terrain.max_chunk_z, terrain._holes, terrain._weld_members)


@pytest.mark.parametrize('mode', [dict(terrain_fill=True), dict(terrain_stream=True)],
                         ids=['fill', 'stream'])
def test_every_terrain_streams_and_comes_back_exactly(mode):
    terrains = _terrains()
    before = [_state(t) for t in terrains]
    session = _session(terrains, **mode)
    session.start()
    assert all(t.streaming for t in terrains)
    stats = session.stats()
    assert stats["terrain_count"] == 2
    for t in terrains:
        t.advance(_Camera(600.0, 200.0))
    assert session.stats()["terrain_chunks"] == sum(t.streamed_chunks for t in terrains) > 0
    session.stop()
    assert [_state(t) for t in terrains] == before


def test_the_fill_has_a_hole_where_the_other_terrain_is():
    first, second = _terrains()
    session = _session([first, second], terrain_fill=True)
    session.start()
    try:
        (x0, x1), (z0, z1) = second.get_terrain_bounds()
        assert first._holes == ((x0, x1, z0, z1),)
        assert first.max_chunk_x > 3                       # filled over the world
        first.advance(_Camera(768.0, 256.0))
        table = first.table
        slots = table.live_slots()
        assert len(slots)
        world = table.world[slots]
        under = ((world[:, 0] >= x0) & (world[:, 0] + CS <= x1)
                 & (world[:, 1] >= z0) & (world[:, 1] + CS <= z1))
        assert not under.any(), "the fill made chunks under the other terrain"
        # Round it, the fill is there.
        assert ((world[:, 0] + CS <= x0) | (world[:, 0] >= x1)).any()

        # A height inside the other terrain is the other terrain's.
        ground = session.logic.world_runtime.terrain
        xs, zs = np.array([700.0, 900.0]), np.array([100.0, 400.0])
        np.testing.assert_allclose(ground.get_heights_at_safe(xs, zs),
                                   second.get_heights_at_safe(xs, zs))
        assert ground.terrain_at(700.0, 100.0) is second
        assert first.get_height_at_safe(700.0, 100.0) is None
        assert ground.terrain_at(300.0, 100.0) is first     # the fill between them

        # The hole's edge is a weld: one height either side, no step.
        assert first._weld_members and second._weld_members
        assert len(second._weld_joins) == 4                 # no wall on any side
        edge = np.full(9, x0)
        zz = np.linspace(z0, z1, 9)
        np.testing.assert_allclose(first._get_heights_batch(edge.astype(np.float32), zz.astype(np.float32)),
                                   second._get_heights_batch(edge.astype(np.float32), zz.astype(np.float32)),
                                   atol=1e-3)
        frame = first.publish()
        assert frame.holes is not None and frame.weld is not None
    finally:
        session.stop()
    assert first._holes == () and not first._weld_members


def test_a_lone_terrain_fills_as_it_always_did():
    terrain = Terrain()
    terrain.set_bounds(-2, 2, -2, 2)
    session = _session([terrain], terrain_fill=True)
    assert session.logic.world_runtime.terrain is terrain
    session.start()
    assert terrain.streaming and terrain._holes == () and not terrain._weld_members
    frame = terrain.publish()
    assert frame.holes is None and frame.weld is None
    assert session.stats()["terrain_count"] == 1
    session.stop()
    assert (terrain.min_chunk_x, terrain.max_chunk_x) == (-2, 2)


def test_the_editor_fills_with_holes_and_unfills_exactly(main_window, monkeypatch):
    """The editor's fill preview (MainWindow.sync_bigworld_terrain) does as
    the session does: the first terrain over the world with a hole where
    the other is, that one streamed; turning the fill off restores both."""
    from types import SimpleNamespace
    from tests.helpers.worlds import box_brush
    host = main_window
    brush = box_brush('a', (0, 0, 0), (2 * CS, 32, 2 * CS))
    host.state.brushes.append(brush)
    first = host.convert_brush_to_terrain(brush)
    second = host.add_neighbour_terrain('+x', first)
    # Something to fill the world round (an empty map has no extent).
    host.state.brushes.append(box_brush('b', (3000.0, 0.0, 3000.0), (64, 64, 64)))
    before = [_state(t) for t in (first, second)]
    settings = SimpleNamespace(properties={
        'enabled': True, 'terrain_fill': True, 'terrain_stream_radius': 1024.0})
    monkeypatch.setattr(host, '_find_bigworld_settings', lambda: settings)
    host.sync_bigworld_terrain()
    (x0, x1), (z0, z1) = second.get_terrain_bounds()
    assert first._holes == ((x0, x1, z0, z1),)
    assert first._authored_bounds is not None               # filled over the world
    assert second.streaming and second.stream_radius == 1024.0
    assert second in first._weld_members
    settings.properties['terrain_fill'] = False
    host.sync_bigworld_terrain()
    assert [_state(t) for t in (first, second)] == before
