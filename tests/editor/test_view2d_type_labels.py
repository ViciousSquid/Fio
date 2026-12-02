"""2D views: a door's or mover's label turns with the brush, and doors are
tinted a subtle orange (editor/view_2d.py)."""

import math

import pytest

pytest.importorskip("PyQt5")

from PyQt5.QtCore import QPointF                    # noqa: E402

from editor.view_2d import _BRUSH_STYLE_COLOURS, View2D  # noqa: E402

pytestmark = pytest.mark.qt


def _rect(cx, cy, length, thickness, degrees):
    """A brush outline in screen points: *length* along *degrees*."""
    a = math.radians(degrees)
    ux, uy = math.cos(a) * length / 2, math.sin(a) * length / 2
    vx, vy = -math.sin(a) * thickness / 2, math.cos(a) * thickness / 2
    return [QPointF(cx - ux - vx, cy - uy - vy), QPointF(cx + ux - vx, cy + uy - vy),
            QPointF(cx + ux + vx, cy + uy + vy), QPointF(cx - ux + vx, cy - uy + vy)]


@pytest.mark.parametrize("degrees, expected", [
    (0, 0), (45, 45), (-45, -45), (90, -90), (180, 0), (135, -45), (225, 45),
])
def test_the_label_runs_along_the_long_side_kept_upright(degrees, expected):
    angle = View2D.type_label_angle(_rect(100, 100, 220, 40, degrees))
    assert angle == pytest.approx(expected, abs=1e-6)
    assert -90.0 <= angle < 90.0


def test_a_tall_box_reads_up_its_long_side():
    assert View2D.type_label_angle(_rect(0, 0, 300, 30, 90)) == pytest.approx(-90.0)


class _Painter:
    """Records what the label asks of a QPainter."""

    def __init__(self):
        from PyQt5.QtGui import QFont
        self._font, self.calls = QFont("Fio UI", 10), []

    def font(self):
        return self._font

    def __getattr__(self, name):
        def record(*args):
            self.calls.append((name, args))
        return record


def _label(outline, text="DOOR"):
    painter = _Painter()
    View2D._draw_brush_type_label(View2D, painter, text, outline)
    return painter


def test_the_label_is_drawn_turned_about_the_brush_centre(qt_app):
    painter = _label(_rect(300, 200, 220, 40, 45))
    names = [n for n, _ in painter.calls]
    assert ('translate', (300.0, 200.0)) in [(n, tuple(round(v, 6) for v in a))
                                             for n, a in painter.calls if n == 'translate']
    rotate, = [a for n, a in painter.calls if n == 'rotate']
    assert rotate[0] == pytest.approx(45.0)
    assert 'drawText' in names and names[-1] == 'restore'


def test_a_brush_too_thin_to_read_gets_no_label(qt_app):
    painter = _label(_rect(0, 0, 220, 3, 0))
    assert not [n for n, _ in painter.calls if n == 'drawText']


def test_doors_are_tinted_a_subtle_orange_and_movers_stay_blue():
    pen, fill = _BRUSH_STYLE_COLOURS['door']
    r, g, b, alpha = fill
    assert r > g > b and alpha <= 30                   # orange, and faint
    assert _BRUSH_STYLE_COLOURS['mover'][1][2] > _BRUSH_STYLE_COLOURS['mover'][1][0]


def _render_mover_door(qt_app, degrees):
    """A real Top view drawing one 224 x 40 mover door turned by *degrees*,
    as an image, and the brush's centre on it."""
    import os
    from PyQt5.QtCore import QPointF as P
    from editor.main_window import MainWindow
    from engine import brush_geometry
    from tests.helpers.worlds import box_brush
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    window = MainWindow(root)
    try:
        window.state.clear_scene()
        brush = box_brush("md", (0.0, 64.0, 0.0), (224, 128, 40), is_mover=True, is_door=True)
        if degrees:
            brush_geometry.rotate_brush(brush, degrees, [0.0, -1.0, 0.0])
        window.state.brushes.append(brush)
        view = window.view_top
        view.resize(400, 400)
        view.zoom_factor, view.pan_offset = 1.0, P(0.0, 0.0)
        image = view.grab().toImage()
        centre = view.world_to_screen(P(0.0, 0.0))
        return image, int(centre.x()), int(centre.y())
    finally:
        window.unsaved_changes = False
        window.close()
        window.deleteLater()


def _hue(color):
    """'blue', 'orange' or None for a pixel of the fill."""
    r, g, b = color.red(), color.green(), color.blue()
    if b > r + 8:
        return 'blue'
    if r > b + 8:
        return 'orange'
    return None


@pytest.mark.parametrize("degrees", [0, 90])
def test_a_mover_door_is_half_blue_half_orange_split_through_its_centre(qt_app, degrees):
    image, cx, cy = _render_mover_door(qt_app, degrees)
    # Along the brush's long side, one end is blue and the other orange.
    if degrees == 0:
        ends = [image.pixelColor(cx - 80, cy), image.pixelColor(cx + 80, cy)]
    else:
        ends = [image.pixelColor(cx, cy + 80), image.pixelColor(cx, cy - 80)]
    assert [_hue(c) for c in ends] == ['blue', 'orange']


def test_the_orange_half_is_the_doors_orange_as_strong_as_the_blue():
    blue = _BRUSH_STYLE_COLOURS['mover'][1]
    orange = _BRUSH_STYLE_COLOURS['door'][1]
    assert blue[2] > blue[0] and orange[0] > orange[2]


class _View:
    """Just what motion_on_screen reads from a View2D."""

    def __init__(self, view_type):
        self.view_type = view_type

    def get_axes(self):
        return View2D.get_axes(self)


@pytest.mark.parametrize("view_type, brush, expected", [
    ('top', {'is_door': True, 'door_direction': 'east'}, ('arrow', 0.0)),
    ('top', {'is_door': True, 'door_direction': 'north'}, ('arrow', 90.0)),   # +z is screen-down
    ('top', {'is_door': True, 'door_direction': 'west'}, ('arrow', 180.0)),
    ('top', {'is_door': True, 'door_direction': 'up'}, None),             # depth: no arrow
    ('top', {'is_door': True, 'door_direction': 'down'}, None),
    ('top', {'is_door': True}, None),                                      # default: up
    ('front', {'is_mover': True, 'direction': [0, 1, 0]}, ('arrow', -90.0)), # up the screen
    ('front', {'is_mover': True, 'direction': [0, 0, 1]}, None),
    ('side', {'is_mover': True, 'direction': [0, 0, 1]}, ('arrow', 0.0)),     # ...shown here
    ('side', {'is_mover': True, 'direction': [1, 0, 0]}, None),
    ('top', {'is_mover': True, 'is_door': True, 'direction': [-1, 0, 0],
             'door_direction': 'east'}, ('arrow', 180.0)),                   # the mover's way
])
def test_the_movement_mark_shows_the_way_the_brush_travels(view_type, brush, expected):
    motion = View2D.motion_on_screen(_View(view_type), brush)
    if expected is None:
        assert motion is None
        return
    kind, degrees = motion
    assert kind == expected[0]
    assert degrees == pytest.approx(expected[1], abs=1e-6)


def test_a_broken_direction_gives_no_mark():
    assert View2D.motion_on_screen(_View('top'), {'is_mover': True, 'direction': [0, 0, 0]}) is None
    assert View2D.motion_on_screen(_View('top'), {'is_mover': True, 'direction': 'up'}) is None


def test_the_arrow_is_drawn_past_the_label_and_left_off_first_when_short(qt_app):
    roomy = _Painter()
    View2D._draw_brush_type_label(View2D, roomy, "DOOR", _rect(0, 0, 300, 40, 0), ('arrow', 0.0))
    assert len([n for n, _ in roomy.calls if n == 'drawPolygon']) == 1   # the arrow head
    tight = _Painter()
    View2D._draw_brush_type_label(View2D, tight, "DOOR", _rect(0, 0, 36, 40, 0), ("arrow", 0.0))
    assert [n for n, _ in tight.calls if n == 'drawText']                 # the label stays
    assert not [n for n, _ in tight.calls if n == 'drawPolygon']          # the arrow goes
