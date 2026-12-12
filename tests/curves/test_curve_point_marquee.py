"""Radiant's way of moving a row of a patch: in Vertex mode a drag box in a
2D view selects every control point inside it, and dragging any one of them
then moves them all, as one undo step."""
import numpy as np
import pytest
from PyQt5.QtCore import QEvent, QPointF, Qt
from PyQt5.QtGui import QMouseEvent

from editor import component_edit as ce
from engine import patch_geometry as pg

pytestmark = pytest.mark.qt


def _event(view, kind, world, button, buttons, modifiers=Qt.NoModifier):
    screen = view.world_to_screen(QPointF(*world)).toPoint()
    return QMouseEvent(kind, screen, button, buttons, modifiers)


def press(view, world, modifiers=Qt.NoModifier):
    view.mousePressEvent(_event(view, QEvent.MouseButtonPress, world,
                                Qt.LeftButton, Qt.LeftButton, modifiers))


def move(view, world, modifiers=Qt.NoModifier):
    view.mouseMoveEvent(_event(view, QEvent.MouseMove, world,
                               Qt.NoButton, Qt.LeftButton, modifiers))


def release(view, world, modifiers=Qt.NoModifier):
    view.mouseReleaseEvent(_event(view, QEvent.MouseButtonRelease, world,
                                  Qt.LeftButton, Qt.NoButton, modifiers))


@pytest.fixture
def curve_view(main_window):
    host = main_window
    host.set_tool_mode('select')
    view = host.view_front                   # x across, y up
    view.resize(800, 600)
    view.zoom_factor = 1.0
    view.pan_offset = QPointF(0.0, 0.0)
    view.grid_size = 8
    view.snap_to_grid_enabled = True
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('cylinder')
    assert host.selected_curves() == [curve]
    host.set_component_mode(ce.MODE_VERTEX)
    return host, view, curve


def _world_points(curve):
    return pg.world_points(curve) if hasattr(pg, 'world_points') else (
        np.asarray(curve['patch']['points'], float) + np.asarray(curve['pos'], float))


def _row_band(curve, row):
    pts = _world_points(curve).reshape(curve['patch']['height'],
                                       curve['patch']['width'], 3)
    y = pts[row, :, 1]
    return float(y.min()) - 4.0, float(y.max()) + 4.0


def test_a_drag_box_selects_a_whole_row(curve_view):
    host, view, curve = curve_view
    lo, hi = _row_band(curve, 0)
    press(view, (-400, lo))
    assert view.is_marquee_select and view.marquee_components
    move(view, (400, hi))
    release(view, (400, hi))
    picked = host.components.selection
    width = curve['patch']['width']
    assert len(picked) == width
    assert all(ref.brush is curve for ref in picked)


def test_shift_adds_a_second_row(curve_view):
    host, view, curve = curve_view
    for row, mods in ((0, Qt.NoModifier), (2, Qt.ShiftModifier)):
        lo, hi = _row_band(curve, row)
        press(view, (-400, lo), mods)
        move(view, (400, hi), mods)
        release(view, (400, hi), mods)
    assert len(host.components.selection) == 2 * curve['patch']['width']


def test_dragging_one_selected_point_moves_the_row_in_one_undo_step(curve_view):
    host, view, curve = curve_view
    height, width = curve['patch']['height'], curve['patch']['width']
    lo, hi = _row_band(curve, height - 1)
    press(view, (-400, lo)); move(view, (400, hi)); release(view, (400, hi))
    assert len(host.components.selection) == width
    before = _world_points(curve).reshape(height, width, 3).copy()
    depth = len(host.state.undo_stack)

    grab = host.components.selection[0].position
    press(view, (grab[0], grab[1]))
    for dy in (8, 16, 24, 32):
        move(view, (grab[0], grab[1] + dy))
    release(view, (grab[0], grab[1] + 32))

    after = _world_points(curve).reshape(height, width, 3)
    assert np.allclose(after[height - 1, :, 1] - before[height - 1, :, 1], 32.0)
    assert np.allclose(after[:height - 1], before[:height - 1])
    assert len(host.state.undo_stack) == depth + 1


def test_a_click_beside_the_points_clears_them(curve_view):
    host, view, curve = curve_view
    lo, hi = _row_band(curve, 0)
    press(view, (-400, lo)); move(view, (400, hi)); release(view, (400, hi))
    assert host.components.selection
    press(view, (-390, -390)); release(view, (-390, -390))
    assert not host.components.selection
    assert host.selected_curves() == [curve]       # the curve stays selected
