"""Space Columns / Rows Evenly: after Add Column the split section's
points crowd together; evening them out keeps the surface's shape."""
import numpy as np
import pytest
from PyQt5.QtWidgets import QMenu

from engine import patch_geometry as pg
from engine import patch_tools as pt

pytestmark = pytest.mark.qt


def _cylinder(width=3):
    curve = pt.shape_curve('cylinder', np.array([-64.0, 0.0, -64.0]),
                           np.array([64.0, 128.0, 64.0]), 'x.png', [32, 4], 3, 3)
    assert pg.set_grid(curve, pg.resize_grid(curve['patch'], cols=1))
    return curve


def _angles(grid):
    ends = grid[0, 0::2]
    return np.degrees(np.diff(np.unwrap(np.arctan2(ends[:, 2], ends[:, 0]))))


def test_add_column_crowds_the_last_section_and_space_evenly_fixes_it():
    curve = _cylinder()
    grid = pg.grid(curve['patch'])
    assert np.allclose(np.abs(_angles(grid)), [90, 90, 90, 45, 45])
    even = pt.space_evenly(grid, 'columns')
    assert np.allclose(np.abs(_angles(even)), 72.0, atol=1.0)


def test_space_evenly_keeps_the_shape_and_the_end_lines():
    curve = _cylinder()
    def radius(c):      # from the cylinder's axis, in the world
        world = pg.cached_mesh(c).positions.reshape(-1, 3) + np.asarray(c['pos'])
        return np.linalg.norm(world[:, [0, 2]], axis=1)
    lo, hi = radius(curve).min(), radius(curve).max()
    world = pg.world_points(curve)
    assert pg.commit(curve, pt.space_evenly(pg.grid(curve['patch']), 'columns'))
    r = radius(curve)
    assert r.min() >= lo - 0.5 and r.max() <= hi + 0.5
    assert np.allclose(pg.world_points(curve)[:, [0, -1]], world[:, [0, -1]])


def test_a_flat_mesh_is_evened_exactly():
    grid = np.zeros((3, 7, 3))
    grid[..., 0] = np.array([0, 1, 2, 3, 4, 6, 8], float)[None, :] * 16.0
    grid[..., 2] = np.arange(3)[:, None] * 32.0
    even = pt.space_evenly(grid, 'columns')
    assert np.allclose(even[0, :, 0], np.linspace(0.0, 128.0, 7))
    assert np.allclose(pt.space_evenly(grid, 'rows'), grid)   # rows already even


@pytest.mark.qt
def test_the_right_click_menu_offers_it_as_one_undo_step(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('cylinder')
    menu = QMenu()
    actions = {a.text(): a for a in host.add_curve_menu_actions(menu, curve)}
    actions["Add Column"].trigger()
    menu = QMenu()
    actions = {a.text(): a for a in host.add_curve_menu_actions(menu, curve)}
    assert actions["Space Columns Evenly"].isEnabled()
    depth = len(host.state.undo_stack)
    actions["Space Columns Evenly"].trigger()
    assert len(host.state.undo_stack) == depth + 1
    assert np.allclose(np.abs(_angles(pg.world_points(curve))), 72.0, atol=1.0)
