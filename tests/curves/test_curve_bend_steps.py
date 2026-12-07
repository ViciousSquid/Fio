"""Bend mode's steps (Radiant's: axis, pivot, side, angle) are walked with
Enter / Backspace / the arrows and shown in the 3D view as a tip with its
own close button; Esc puts the curve back, the last Enter keeps the bend."""
import numpy as np
import pytest
from PyQt5.QtCore import QEvent, QPoint, Qt
from PyQt5.QtGui import QMouseEvent

from engine import patch_geometry as pg

pytestmark = pytest.mark.qt


@pytest.fixture
def bending(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('arch')
    assert host.begin_bend()
    return host, curve


def _step(host):
    step, _hint = host.bend_tip()
    return step


def test_enter_walks_the_steps_and_backspace_goes_back(bending):
    host, _curve = bending
    assert _step(host).startswith("Step 1 of 4: Axis")
    assert host.bend_key(Qt.Key_Return)
    assert host.bend_key(Qt.Key_Return)
    assert _step(host).startswith("Step 3 of 4: Side")
    assert host.bend_key(Qt.Key_Backspace)
    assert _step(host).startswith("Step 2 of 4: Pivot")
    assert "Enter: next" in host.bend_tip()[1]
    assert not host.bend_key(Qt.Key_A)          # not Bend's key


def test_arrows_change_the_current_steps_choice(bending):
    host, _curve = bending
    host.bend_key(Qt.Key_Right)
    assert host.bend_settings()['axis'] == 1
    host.bend_key(Qt.Key_Return)
    host.bend_key(Qt.Key_Right)
    assert host.bend_settings()['pivot'] == 1
    host.bend_key(Qt.Key_Return)
    host.bend_key(Qt.Key_Right)
    assert host.bend_settings()['upper'] is False
    host.bend_key(Qt.Key_Return)
    host.bend_key(Qt.Key_Right)
    host.bend_key(Qt.Key_Right, Qt.ShiftModifier)
    assert host.bend_settings()['angle'] == pytest.approx(16.0)
    host.bend_key(Qt.Key_Up)
    assert host.bend_settings()['about'] == (0.0, 0.0, 1.0)


def test_the_last_enter_keeps_the_bend_as_one_undo_step(bending):
    host, curve = bending
    before = pg.world_points(curve).copy()
    for _ in range(3):
        host.bend_key(Qt.Key_Return)
    for _ in range(3):
        host.bend_key(Qt.Key_Right)                 # 45 degrees
    assert _step(host) == "Step 4 of 4: Angle: 45\u00b0 about Y"
    assert "Enter: keep" in host.bend_tip()[1]
    assert host.bend_key(Qt.Key_Return)
    assert not host.bend_active()
    assert not np.allclose(pg.world_points(curve), before)
    host.undo()
    restored = next(b for b in host.state.brushes if pg.is_curve(b))
    assert np.allclose(pg.world_points(restored), before)


def test_esc_puts_the_curve_back(bending):
    host, curve = bending
    before = pg.world_points(curve).copy()
    for _ in range(3):
        host.bend_key(Qt.Key_Return)
    host.bend_key(Qt.Key_Right)
    assert host.end_bend(apply=False)
    assert np.allclose(pg.world_points(curve), before)


def test_the_tip_closes_but_the_bend_goes_on(bending):
    host, _curve = bending
    host.hide_bend_tip()
    assert host.bend_tip() is None
    assert host.bend_active()
    assert host.bend_key(Qt.Key_Return)            # its keys still work


def test_the_gizmo_is_hidden_while_bending(bending):
    host, _curve = bending
    assert not host.view_3d.gizmo.active()
    host.end_bend(apply=False)
    assert host.view_3d.gizmo.active()


def test_a_click_on_the_close_button_hides_the_tip(bending):
    from PyQt5.QtCore import QRectF
    host, _curve = bending
    view = host.view_3d
    view.tips.close_rects['bend'] = QRectF(500.0, 12.0, 12.0, 12.0)   # as drawn
    view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, QPoint(506, 18),
                                     Qt.LeftButton, Qt.LeftButton, Qt.NoModifier))
    assert host.bend_tip() is None and host.bend_active()


def test_the_tip_comes_back_for_the_next_bend(bending):
    host, _curve = bending
    host.hide_bend_tip()
    host.end_bend(apply=False)
    host.begin_bend()
    assert host.bend_tip() is not None


def test_a_quick_right_click_on_a_curve_in_the_3d_view_opens_its_menu(main_window, monkeypatch):
    """The 3D view's right button looks about; a quick click that does not
    turn the camera, on a curve, opens the curve menu (Invert among it)."""
    from PyQt5.QtWidgets import QMenu
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('cylinder')
    view = host.view_3d
    shown = []
    monkeypatch.setattr(view.picking, 'get_brush_face_at_coords',
                        lambda x, y: (curve, pg.FACE_KEY))
    monkeypatch.setattr(QMenu, 'exec_', lambda menu, *_a: shown.append(
        [a.text() for a in menu.actions()]))
    press = QMouseEvent(QEvent.MouseButtonPress, QPoint(200, 200),
                        Qt.RightButton, Qt.RightButton, Qt.NoModifier)
    release = QMouseEvent(QEvent.MouseButtonRelease, QPoint(200, 200),
                          Qt.RightButton, Qt.NoButton, Qt.NoModifier)
    view.mousePressEvent(press)
    view.mouseReleaseEvent(release)
    assert shown and "Invert" in shown[0] and "Add Column" in shown[0]
