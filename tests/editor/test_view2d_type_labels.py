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


def test_a_mover_door_alternates_the_mover_blue_and_the_door_orange(qt_app):
    from editor.view_2d import MOVER_DOOR_STRIPE, mover_door_brush
    image = mover_door_brush().textureImage()
    band = MOVER_DOOR_STRIPE
    first, second = image.pixelColor(0, 0), image.pixelColor(band, 0)
    blue = _BRUSH_STYLE_COLOURS['mover'][1]
    orange = _BRUSH_STYLE_COLOURS['door'][1]
    assert (first.red(), first.green(), first.blue()) == pytest.approx(blue[:3], abs=2)
    assert (second.red(), second.green(), second.blue()) == pytest.approx(orange[:3], abs=2)
    # The stripes are diagonal: one step right and one up is the same band.
    assert image.pixelColor(1, band - 1) == image.pixelColor(band - 1, 1)
