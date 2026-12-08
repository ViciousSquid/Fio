"""A terrain resizes as a brush does, by its handles in the 2D views.

* Across the ground (Terrain.resize_chunks) an edge moves by whole chunks,
  one chunk a side at least. Existing ground stays where it is in the
  world; ground grown on continues the edge flat; ground shrunk away is
  cropped, so growing it back gives flat ground again.
* Up Y (the side views) the top edge scales the heights about the floor
  (Terrain.scale_heights) and the bottom edge lifts the whole terrain
  (Terrain.raise_heights).
* A drag is one undo step; undo and redo bring the terrain back.
"""

import numpy as np
import pytest
from PyQt5.QtCore import QEvent, QPointF, Qt
from PyQt5.QtGui import QMouseEvent

pytestmark = pytest.mark.qt

CS = 256.0


def _terrain():
    from engine.terrain import Terrain
    terrain = Terrain(seed=3)
    terrain.set_bounds(0, 1, 0, 1)          # 0..512 a side
    return terrain


def _heights(terrain, xs, zs):
    return terrain._get_heights_batch(np.asarray(xs, np.float32),
                                      np.asarray(zs, np.float32))


def test_growing_keeps_the_ground_and_continues_its_edge_flat():
    terrain = _terrain()
    terrain.apply_sculpt_at(500.0, 200.0, 30.0, 20.0)      # a bump at the edge
    xs = np.linspace(0, 512, 17)
    zs = np.full_like(xs, 200.0)
    before = _heights(terrain, xs, zs)
    assert terrain.resize_chunks(right=2, back=1)
    assert terrain.get_terrain_bounds() == ((0.0, 1024.0), (0.0, 768.0))
    np.testing.assert_allclose(_heights(terrain, xs, zs), before, atol=1e-4)
    for z in (40.0, 200.0, 480.0):
        edge = _heights(terrain, [512.0], [z])[0]
        out = _heights(terrain, [600.0, 800.0, 1000.0], [z] * 3)
        np.testing.assert_allclose(out, edge, atol=1e-3)
    corner = _heights(terrain, [512.0], [512.0])[0]
    np.testing.assert_allclose(_heights(terrain, [900.0], [700.0]), corner, atol=1e-3)


def test_shrinking_crops_and_growing_back_is_flat():
    terrain = _terrain()
    xs = np.linspace(0, 256, 9)
    zs = np.full_like(xs, 100.0)
    before = _heights(terrain, xs, zs)
    assert terrain.resize_chunks(right=-1)
    assert terrain.get_terrain_bounds()[0] == (0.0, 256.0)
    np.testing.assert_allclose(_heights(terrain, xs, zs), before, atol=1e-4)
    assert terrain.resize_chunks(right=1)
    edge = _heights(terrain, [256.0], [100.0])[0]
    np.testing.assert_allclose(_heights(terrain, [300.0, 500.0], [100.0] * 2),
                               edge, atol=1e-3)


def test_never_below_one_chunk_a_side():
    terrain = _terrain()
    assert terrain.resize_chunks(left=-5, front=-5)
    assert (terrain.min_chunk_x, terrain.max_chunk_x) == (1, 1)
    assert (terrain.min_chunk_z, terrain.max_chunk_z) == (1, 1)
    assert not terrain.resize_chunks(right=-3)


def test_scaling_and_raising_the_heights():
    terrain = _terrain()
    low, high = terrain._layer_height_range()
    assert terrain.scale_heights(2.0)
    low2, high2 = terrain._layer_height_range()
    assert low2 == pytest.approx(low, abs=1e-3)
    assert high2 - low2 == pytest.approx(2.0 * (high - low), rel=1e-4)
    assert terrain.raise_heights(-40.0)
    low3, high3 = terrain._layer_height_range()
    assert (low3, high3) == pytest.approx((low2 - 40.0, high2 - 40.0), abs=1e-3)
    # Collision reads the same surface.
    x, z = 123.0, 321.0
    assert terrain.get_height_at(x, z) == pytest.approx(
        float(_heights(terrain, [x], [z])[0]), abs=1e-2)


def test_a_resized_terrain_round_trips_and_an_untouched_one_saves_as_before():
    from engine.terrain import Terrain
    plain = _terrain().to_dict()
    assert not {'height_rect', 'height_gain', 'height_bias'} & set(plain)
    terrain = _terrain()
    terrain.resize_chunks(right=1)
    terrain.scale_heights(1.5)
    terrain.raise_heights(12.0)
    copy = Terrain()
    copy.from_dict(terrain.to_dict())
    for x, z in ((100.0, 100.0), (700.0, 300.0)):
        assert copy.get_height_at(x, z) == pytest.approx(terrain.get_height_at(x, z), abs=1e-3)


# -- The 2D views' handles ----------------------------------------------------

def _with_terrain(host):
    terrain = _terrain()
    host.terrain = terrain
    host.state.terrain_data = terrain.to_dict()
    host.select_terrain()
    return terrain


def _view(host, name, pan):
    view = getattr(host, name)
    view.resize(800, 600)
    view.zoom_factor, view.pan_offset = 0.5, QPointF(*pan)
    return view


def _drag(view, sides, world_to):
    """Press the terrain handle on *sides*, drag it to world *world_to*."""
    terrain = view._handle_terrain()
    assert terrain is not None
    start = dict(view._terrain_handles(terrain))[sides]
    end = view.world_to_screen(QPointF(*world_to))
    view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, start, Qt.LeftButton,
                                     Qt.LeftButton, Qt.NoModifier))
    assert view._terrain_drag is not None
    view.mouseMoveEvent(QMouseEvent(QEvent.MouseMove, end, Qt.NoButton,
                                    Qt.LeftButton, Qt.NoModifier))
    view.mouseReleaseEvent(QMouseEvent(QEvent.MouseButtonRelease, end, Qt.LeftButton,
                                       Qt.NoButton, Qt.NoModifier))
    assert view._terrain_drag is None


def test_dragging_an_edge_in_the_top_view_adds_chunks_in_one_undo_step(main_window):
    host = main_window
    _with_terrain(host)
    view = _view(host, 'view_top', (256, 256))
    depth = len(host.state.undo_stack)
    _drag(view, (1, 0), (512 + 2 * CS + 40, 256))     # +X edge, 2 chunks out
    assert host.terrain.get_terrain_bounds() == ((0.0, 1024.0), (0.0, 512.0))
    assert len(host.state.undo_stack) == depth + 1
    assert host.state.terrain_data['max_chunk_x'] == 3

    host.undo()
    assert host.terrain.get_terrain_bounds() == ((0.0, 512.0), (0.0, 512.0))
    host.redo()
    assert host.terrain.get_terrain_bounds() == ((0.0, 1024.0), (0.0, 512.0))


def test_a_corner_handle_moves_both_edges(main_window):
    host = main_window
    _with_terrain(host)
    view = _view(host, 'view_top', (256, 256))
    sides = next(s for s, p in view._terrain_handles(host.terrain)
                 if s == (-1, -1))
    _drag(view, sides, (256 + 10, 256 + 10))           # both low edges in 1 chunk
    assert host.terrain.get_terrain_bounds() == ((256.0, 512.0), (256.0, 512.0))


def test_the_top_edge_in_a_side_view_scales_the_heights(main_window):
    host = main_window
    terrain = _with_terrain(host)
    low, high = terrain._layer_height_range()
    view = _view(host, 'view_front', (256, (low + high) / 2))
    host.snap_to_grid_enabled = False
    view.snap_to_grid_enabled = False
    target = low + 2.0 * (high - low)
    _drag(view, (0, 1), (256, target))
    low2, high2 = host.terrain._layer_height_range()
    assert low2 == pytest.approx(low, abs=1e-2)
    assert high2 == pytest.approx(target, abs=1.0)
    host.undo()
    assert host.terrain._layer_height_range() == pytest.approx((low, high), abs=1e-2)


def test_the_bottom_edge_in_a_side_view_lifts_the_terrain(main_window):
    host = main_window
    terrain = _with_terrain(host)
    low, high = terrain._layer_height_range()
    view = _view(host, 'view_side', (256, (low + high) / 2))
    view.snap_to_grid_enabled = False
    _drag(view, (0, -1), (256, low + 64.0))
    low2, high2 = host.terrain._layer_height_range()
    assert low2 == pytest.approx(low + 64.0, abs=1.0)    # to the pixel
    assert high2 - low2 == pytest.approx(high - low, abs=1e-2)


def test_a_locked_or_unselected_terrain_has_no_handles(main_window):
    host = main_window
    _with_terrain(host)
    view = _view(host, 'view_top', (256, 256))
    assert view._handle_terrain() is not None
    host.set_selected_objects([])
    assert view._handle_terrain() is None
    host.select_terrain()
    host.set_terrain_locked(True)
    assert view._handle_terrain() is None
