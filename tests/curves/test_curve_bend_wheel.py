"""Bend mode is a pipe bender: a circle is put against the selected curve in
a 2D view and the curve wraps round it. A drag of the circle's green handle
turns the bend, the keys change it (Left / Right the angle, Up / Down the
circle, Tab its side), Enter keeps it as one undo step and Esc puts the
curve back. The 3D view shows a tip with its own close button."""
import numpy as np
import pytest
from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt
from PyQt5.QtGui import QMouseEvent

from engine import patch_geometry as pg

pytestmark = pytest.mark.qt


@pytest.fixture
def bending(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('cylinder')
    # A pipe four times the stock cylinder's height, so there is pipe
    # enough beyond the circle for the bends below.
    pts = pg.world_points(curve).copy()
    low = pts[..., 1].min()
    pts[..., 1] = low + (pts[..., 1] - low) * 4.0
    assert pg.set_world_points(curve, pts)
    assert host.begin_bend()
    return host, curve


def _heading(host):
    step, _hint = host.bend_tip()
    return step


def test_a_bend_starts_straight_with_the_circle_halfway_along(bending):
    host, curve = bending
    bend = host.bend_settings()
    assert bend['angle'] == 0.0 and bend['side'] == 1
    assert bend['pos'] == pytest.approx(bend['length'] * 0.5)
    assert bend['radius'] == pytest.approx(host._bend_grid())   # one grid step
    # An upright cylinder points into the Top view: it is bent seen from
    # the front or side instead.
    assert abs(bend['axis'][1]) < 1e-9
    assert np.allclose(pg.world_points(curve), bend['original'])


def test_the_keys_change_the_angle_the_circle_and_its_side(bending):
    host, _curve = bending
    radius = host.bend_settings()['radius']
    assert host.bend_key(Qt.Key_Right)
    assert host.bend_key(Qt.Key_Right, Qt.ShiftModifier)
    assert host.bend_settings()['angle'] == pytest.approx(6.0)
    host.bend_key(Qt.Key_Left)
    assert host.bend_settings()['angle'] == pytest.approx(1.0)
    grid = host._bend_grid()
    host.bend_key(Qt.Key_Up)
    assert host.bend_settings()['radius'] == pytest.approx(radius + grid)
    host.bend_key(Qt.Key_Down)
    host.bend_key(Qt.Key_Down)
    assert host.bend_settings()['radius'] == pytest.approx(grid * 0.5)   # half a step
    host.bend_key(Qt.Key_Tab)
    assert host.bend_settings()['side'] == -1
    assert not host.bend_key(Qt.Key_A)              # not Bend's key


def test_a_90_degree_bend_adds_rows_round_the_circle(bending):
    host, curve = bending
    rows = pg.world_points(curve).shape[0]
    assert rows == 3
    assert host.set_bend(angle=90.0)
    assert pg.world_points(curve).shape[0] > rows
    assert host.set_bend(angle=0.0)                 # straight again
    assert pg.world_points(curve).shape[0] == rows


def test_enter_keeps_the_bend_as_one_undo_step(bending):
    host, curve = bending
    before = pg.world_points(curve).copy()
    for _ in range(9):
        host.bend_key(Qt.Key_Right)                 # 45 degrees
    assert _heading(host).startswith("Bend: 45° round a")
    assert "Enter: keep" in host.bend_tip()[1]
    assert host.bend_key(Qt.Key_Return)
    assert not host.bend_active()
    assert pg.world_points(curve).shape != before.shape or \
        not np.allclose(pg.world_points(curve), before)
    host.undo()
    restored = next(b for b in host.state.brushes if pg.is_curve(b))
    assert pg.world_points(restored).shape == before.shape     # its 3 rows
    assert np.allclose(pg.world_points(restored), before)


def test_esc_puts_the_curve_back(bending):
    host, curve = bending
    before = pg.world_points(curve).copy()
    host.set_bend(angle=120.0)
    assert host.end_bend(apply=False)
    assert pg.world_points(curve).shape == before.shape
    assert np.allclose(pg.world_points(curve), before)


def test_a_bend_left_straight_leaves_no_undo_step(bending):
    host, _curve = bending
    steps = len(host.state.undo_stack)
    host.bend_key(Qt.Key_Right)
    host.bend_key(Qt.Key_Left)
    host.bend_key(Qt.Key_Return)
    assert len(host.state.undo_stack) == steps - 1


def _view_for(host):
    """The 2D view the bend is seen in, sized and shown in its tab."""
    axis = host.bend_settings()['axis']
    view = next(v for v in (host.view_front, host.view_side, host.view_top)
                if tuple(abs(c) for c in v._rotate_axis_vec()) == axis)
    host.right_tabs.setCurrentWidget(view)
    view.resize(800, 600)
    gizmo = host.bend_gizmo()
    a1, a2, _ = view._axis_indices()
    view.pan_offset = QPointF(float(gizmo['centre'][a1]), float(gizmo['centre'][a2]))
    view.zoom_factor = 2.0
    return view


def _mouse(kind, at, buttons=Qt.LeftButton, modifiers=Qt.NoModifier):
    return QMouseEvent(kind, QPointF(at), Qt.LeftButton, buttons, modifiers)


def test_dragging_the_handle_in_a_2d_view_turns_the_bend(bending):
    import math
    host, curve = bending
    view = _view_for(host)
    gizmo = view._bend_gizmo()
    centre, _radius, handle = view._bend_screen(gizmo)
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, handle))
    assert host.bend_dragging()
    # Round to 60 degrees from where the handle starts (square across the
    # pipe), towards the pipe's dir: on screen, through view coordinates.
    a1, a2, _ = view._axis_indices()
    t = math.radians(61.0)
    u = math.cos(t) * gizmo['toward'] + math.sin(t) * gizmo['dir']
    reach = gizmo['reach'] + 60.0
    target = view.world_to_screen(QPointF(
        float(gizmo['centre'][a1] + u[a1] * reach),
        float(gizmo['centre'][a2] + u[a2] * reach)))
    view.mouseMoveEvent(_mouse(QEvent.MouseMove, target))
    view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, target, Qt.NoButton))
    assert not host.bend_dragging()
    assert host.bend_settings()['angle'] == pytest.approx(60.0)     # 5-degree steps
    assert pg.world_points(curve).shape[0] > 3


def test_dragging_inside_the_circle_slides_it_along_the_pipe(bending):
    host, _curve = bending
    view = _view_for(host)
    gizmo = view._bend_gizmo()
    pos = host.bend_settings()['pos']
    centre, _radius, _handle = view._bend_screen(gizmo)
    a1, a2, _ = view._axis_indices()
    view.mousePressEvent(_mouse(QEvent.MouseButtonPress, centre))
    assert host.bend_dragging()
    d = gizmo['dir'] * 10.0
    to = view.world_to_screen(QPointF(float(gizmo['centre'][a1] + d[a1]),
                                      float(gizmo['centre'][a2] + d[a2])))
    view.mouseMoveEvent(_mouse(QEvent.MouseMove, to))
    view.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, to, Qt.NoButton))
    assert host.bend_settings()['pos'] == pytest.approx(pos + 10.0, abs=0.6)
    assert host.bend_settings()['side'] == 1          # still on its side


def test_a_press_on_the_faint_circle_of_another_view_bends_there(bending):
    host, _curve = bending
    host.set_bend(angle=30.0)
    axis = host.bend_settings()['axis']
    other = next(v for v in (host.view_front, host.view_side)
                 if tuple(abs(c) for c in v._rotate_axis_vec()) != axis)
    other.resize(800, 600)
    gizmo = other._bend_gizmo()
    assert gizmo is not None and not gizmo['active']
    centre, _radius, _handle = other._bend_screen(gizmo)
    other.mousePressEvent(_mouse(QEvent.MouseButtonPress, centre))
    other.mouseReleaseEvent(_mouse(QEvent.MouseButtonRelease, centre, Qt.NoButton))
    bend = host.bend_settings()
    assert bend['axis'] != axis and bend['angle'] == 0.0
    assert other._bend_gizmo()['active']


def test_scrolling_over_the_circle_resizes_it(bending):
    from PyQt5.QtCore import QPoint as P
    from PyQt5.QtGui import QWheelEvent
    host, _curve = bending
    view = _view_for(host)
    host.set_grid_size(8)
    radius = host.bend_settings()['radius']
    assert radius == pytest.approx(8.0)              # one grid step
    zoom = view.zoom_factor
    centre, _r, _h = view._bend_screen(view._bend_gizmo())
    wheel = QWheelEvent(QPointF(centre), QPointF(centre), P(0, 0), P(0, 120), Qt.NoButton,
                        Qt.NoModifier, Qt.NoScrollPhase, False)
    view.wheelEvent(wheel)
    assert host.bend_settings()['radius'] == pytest.approx(radius + 8.0)
    assert view.zoom_factor == zoom                  # not zoomed


def test_the_tip_closes_but_the_bend_goes_on(bending):
    host, _curve = bending
    host.hide_bend_tip()
    assert host.bend_tip() is None
    assert host.bend_active()
    assert host.bend_key(Qt.Key_Right)               # its keys still work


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


def test_the_angle_stops_where_the_pipe_runs_out(main_window):
    """The handle never reads more than the pipe bends: past the angle at
    which the end beyond the circle lies on it, turning does nothing."""
    import math
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    host.create_curve('cylinder')                # 128 tall, radius 64
    assert host.begin_bend()
    bend = host.bend_settings()
    free = bend['length'] - bend['pos']
    most = math.degrees(free / (bend['radius'] + bend['pipe_radius']))
    host.set_bend(angle=90.0)
    assert host.bend_settings()['angle'] == pytest.approx(most)
    host.set_bend(angle=-90.0)
    assert host.bend_settings()['angle'] == pytest.approx(-math.degrees(
        bend['pos'] / (bend['radius'] + bend['pipe_radius'])))
    host.end_bend(apply=False)


def test_the_circle_follows_the_grid_size(bending):
    """The circle is a number of grid steps: a smaller grid makes a smaller
    circle, for tight bends in railings and fine pipework."""
    host, _curve = bending
    host.set_grid_size(16)
    host.bend_key(Qt.Key_Up)                         # 2 steps
    assert host.bend_settings()['radius'] == pytest.approx(32.0)
    host.set_grid_size(4)
    assert host.bend_settings()['radius'] == pytest.approx(8.0)
    assert "2 grid steps" in host.bend_tip()[0]
    host.set_grid_size(2)
    for _ in range(4):
        host.bend_key(Qt.Key_Down)                   # 2 -> 1 -> 1/2 -> 1/4 -> 1/8
    assert host.bend_settings()['radius'] == pytest.approx(0.25)
    host.bend_key(Qt.Key_Down)                       # no smaller than an eighth
    assert host.bend_settings()['radius'] == pytest.approx(0.25)
    host.end_bend(apply=False)


def test_a_thin_pipe_bends_tightly_on_a_small_grid(main_window):
    """A railing-thin pipe on a 2-unit grid bends round a 2-unit circle,
    staying round."""
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('cylinder')
    pts = pg.world_points(curve).copy()
    centre = pts.reshape(-1, 3).mean(axis=0)
    pts[..., 0] = centre[0] + (pts[..., 0] - centre[0]) / 32.0      # radius 2
    pts[..., 2] = centre[2] + (pts[..., 2] - centre[2]) / 32.0
    assert pg.set_world_points(curve, pts)
    host.set_grid_size(2)
    assert host.begin_bend()
    assert host.bend_settings()['radius'] == pytest.approx(2.0)
    host.set_bend(angle=90.0)
    assert host.bend_settings()['angle'] == pytest.approx(90.0)
    assert pg.world_points(curve).shape[0] == 9
    host.end_bend(apply=True)
