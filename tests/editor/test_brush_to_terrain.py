"""Convert To > Terrain (2D right-click): a brush's footprint made a terrain.

* Whole chunks, centred on the brush, the footprint rounded to the nearest
  whole number a side; the surface's lowest point on the brush's floor.
* The brush goes; one undo step brings it back and takes the terrain away,
  and redo makes it again.
* A map has one terrain for now: with one already, the mapper is asked
  whether to replace it, and undo brings the old one back.
"""

import pytest
from PyQt5.QtWidgets import QMenu

from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

CS = 256.0          # Terrain.DEFAULT_CHUNK_SIZE


def _ground(host, name='ground', pos=(0, -16, 0), size=(4 * CS, 32, 2 * CS)):
    brush = box_brush(name, pos, size)
    host.state.brushes.append(brush)
    host.state.mark_world_changed((brush,))
    return brush


def test_fit_to_box_covers_the_footprint_in_whole_chunks():
    from engine.terrain import Terrain
    terrain = Terrain(seed=7)
    cs = terrain.chunk_size
    lo, hi = (100.0, -40.0, -300.0), (100.0 + 3.2 * cs, 60.0, -300.0 + 1.7 * cs)
    width, depth = terrain.fit_to_box(lo, hi)
    assert (width, depth) == (3 * cs, 2 * cs)
    (x0, x1), (z0, z1) = terrain.get_terrain_bounds()
    assert x1 - x0 == pytest.approx(width) and z1 - z0 == pytest.approx(depth)
    assert (x0 + x1) / 2 == pytest.approx((lo[0] + hi[0]) / 2)
    assert (z0 + z1) / 2 == pytest.approx((lo[2] + hi[2]) / 2)
    low, high = terrain._layer_height_range()
    assert low == pytest.approx(lo[1], abs=1e-3)
    assert high > low


def test_a_tiny_brush_still_gets_a_chunk():
    from engine.terrain import Terrain
    terrain = Terrain(seed=7)
    width, depth = terrain.fit_to_box((0, 0, 0), (8, 8, 8))
    assert (width, depth) == (terrain.chunk_size, terrain.chunk_size)


def _menu(view, monkeypatch, world_xy, choose=None):
    """The 2D view's right-click menu at world *world_xy*: the texts of its
    Convert To submenu; *choose* picks that entry."""
    from PyQt5.QtCore import QPointF
    from PyQt5.QtGui import QContextMenuEvent
    seen = {}

    def fake_exec(menu, *_a, **_k):
        convert = next((a.menu() for a in menu.actions()
                        if a.text() == 'Convert To:'), None)
        actions = convert.actions() if convert is not None else []
        seen['texts'] = [a.text() for a in actions]
        return next((a for a in actions if a.text() == choose), None)
    monkeypatch.setattr(QMenu, 'exec_', fake_exec)
    p = view.world_to_screen(QPointF(*world_xy)).toPoint()
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, p,
                                            view.mapToGlobal(p)))
    return seen.get('texts')


def _top_view(host):
    from PyQt5.QtCore import QPointF
    view = host.view_top
    view.zoom_factor, view.pan_offset = 1.0, QPointF(0, 0)
    return view


def test_a_selected_brush_offers_convert_to_terrain(main_window, monkeypatch):
    host = main_window
    brush = _ground(host)
    host.set_selected_objects([brush])
    texts = _menu(_top_view(host), monkeypatch, (0, 0))
    assert texts is not None and 'Terrain' in texts


def test_converting_from_the_menu_makes_the_terrain(main_window, monkeypatch):
    host = main_window
    brush = _ground(host)
    host.set_selected_objects([brush])
    _menu(_top_view(host), monkeypatch, (0, 0), choose='Terrain')
    assert host.terrain is not None
    assert brush not in host.state.brushes


def test_convert_a_brush_to_a_terrain_in_one_undo_step(main_window):
    host = main_window
    assert host.terrain is None and not host.state.terrain_data
    brush = _ground(host)
    host.set_selected_objects([brush])
    depth = len(host.state.undo_stack)

    terrain = host.convert_brush_to_terrain(brush)
    assert terrain is not None and host.terrain is terrain
    assert brush not in host.state.brushes
    assert brush not in host.state.selected_objects
    assert host.state.terrain_data
    (x0, x1), (z0, z1) = terrain.get_terrain_bounds()
    assert (x1 - x0, z1 - z0) == (4 * CS, 2 * CS)
    assert ((x0 + x1) / 2, (z0 + z1) / 2) == pytest.approx((0.0, 0.0))
    low, _high = terrain._layer_height_range()
    assert low == pytest.approx(-32.0, abs=1e-3)    # the brush's floor
    assert len(host.state.undo_stack) == depth + 1

    host.undo()
    assert host.terrain is None and not host.state.terrain_data
    assert [b.get('name') for b in host.state.brushes].count('ground') == 1

    host.redo()
    assert host.terrain is not None
    (x0, x1), (z0, z1) = host.terrain.get_terrain_bounds()
    assert (x1 - x0, z1 - z0) == pytest.approx((4 * CS, 2 * CS))
    assert host.terrain._layer_height_range()[0] == pytest.approx(-32.0, abs=1e-3)
    assert not any(b.get('name') == 'ground' for b in host.state.brushes)

    host.undo()                                     # and back again
    assert host.terrain is None
    assert any(b.get('name') == 'ground' for b in host.state.brushes)


def test_replacing_the_maps_terrain_asks_first(main_window, monkeypatch):
    host = main_window
    first = _ground(host, 'a', (0, 0, 0), (CS, 32, CS))
    second = _ground(host, 'b', (2000, 100, 0), (2 * CS, 32, 3 * CS))
    assert host.convert_brush_to_terrain(first) is not None
    old_bounds = host.terrain.get_terrain_bounds()

    asked = []
    monkeypatch.setattr(host, '_confirm_replace_terrain',
                        lambda: asked.append(True) or False)
    depth = len(host.state.undo_stack)
    assert host.convert_brush_to_terrain(second) is None
    assert asked and second in host.state.brushes
    assert len(host.state.undo_stack) == depth

    monkeypatch.setattr(host, '_confirm_replace_terrain', lambda: True)
    terrain = host.convert_brush_to_terrain(second)
    assert terrain is not None and second not in host.state.brushes
    (x0, x1), (z0, z1) = terrain.get_terrain_bounds()
    assert (x1 - x0, z1 - z0) == (2 * CS, 3 * CS)

    host.undo()                         # the first terrain comes back
    assert host.terrain is not None
    (x0, x1), (z0, z1) = host.terrain.get_terrain_bounds()
    assert (x0, x1, z0, z1) == pytest.approx(old_bounds[0] + old_bounds[1])
    assert any(b.get('name') == 'b' for b in host.state.brushes)


def test_a_locked_brush_is_not_converted(main_window):
    host = main_window
    brush = box_brush('a', (0, 0, 0), (256, 32, 256), lock=True)
    host.state.brushes.append(brush)
    assert host.convert_brush_to_terrain(brush) is None
    assert host.terrain is None and brush in host.state.brushes
