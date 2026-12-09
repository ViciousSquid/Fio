"""Tip messages in the 3D view (engine/view_tool_tips.py): each is drawn
in a dark box with its own small close button, which hides that tip, not
its tool, until the tool starts again."""
import pytest
from PyQt5.QtCore import QPoint, QPointF
from PyQt5.QtGui import QImage, QPainter

from engine.view_tool_tips import TOP_CENTRE, ViewTips, paint_tip

pytestmark = pytest.mark.qt


class _View:
    def __init__(self):
        self.updates = 0

    def width(self):
        return 800

    def update(self):
        self.updates += 1


def _paint(tips, key, **kw):
    image = QImage(800, 200, QImage.Format_ARGB32)
    painter = QPainter(image)
    tips.begin_frame()
    box = tips.paint(painter, key, "BEND", "Step 1 of 4: Axis: row 1", "Enter: next", **kw)
    painter.end()
    return box


def test_a_tip_has_a_close_button_inside_its_top_right():
    tips = ViewTips(_View())
    box = _paint(tips, 'bend')
    close = tips.close_rects['bend']
    assert box.contains(close)
    assert close.right() > box.center().x() and close.top() < box.center().y()
    assert close.width() <= 14                     # small


def test_pressing_the_close_button_hides_that_tip_until_reopened():
    tips = ViewTips(_View())
    _paint(tips, 'bend')
    centre = tips.close_rects['bend'].center()
    assert not tips.press(QPoint(2, 190))         # elsewhere: not the tip's
    assert tips.press(QPoint(int(centre.x()), int(centre.y())))
    assert tips.is_closed('bend')
    assert _paint(tips, 'bend') is None and 'bend' not in tips.close_rects
    tips.reopen('bend')
    assert _paint(tips, 'bend') is not None


def test_a_centred_tip_is_centred():
    tips = ViewTips(_View())
    box = _paint(tips, 'actor_pick', anchor=TOP_CENTRE, top=24)
    assert box.center().x() == pytest.approx(400.0, abs=1.0)
    assert box.top() == pytest.approx(24.0)


def test_hover_lights_the_button():
    view = _View()
    tips = ViewTips(view)
    _paint(tips, 'bend')
    centre = tips.close_rects['bend'].center()
    tips.hover(QPointF(centre))
    assert tips.hot == 'bend' and view.updates == 1
