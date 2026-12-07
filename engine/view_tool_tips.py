"""Tip messages drawn in the 3D view, in the style of the gizmo's drag
readout: a dark rounded box, a coloured title, white text, grey keys, and
its own small dark close button at the top right.

Every tip has a key. Its close button hides that tip (not the tool it
describes) until the tool starts again (:meth:`ViewTips.reopen`). The view
asks :meth:`ViewTips.press` first on a left press and :meth:`ViewTips.hover`
on a move; :meth:`ViewTips.begin_frame` starts each frame's drawing.
"""

from PyQt5.QtCore import QRectF, Qt
from PyQt5.QtGui import QColor, QFont, QPen

MARGIN = 8.0
PAD_X = 10.0
PAD_Y = 6.0
CLOSE = 12.0     # the close button's square
GAP = 14.0       # between the text and the close button

TOP_LEFT = 'top_left'
TOP_CENTRE = 'top_centre'


class ViewTips:
    """The tips one 3D view shows, and which of them were closed."""

    def __init__(self, view):
        self.view = view
        self.closed = set()
        self.close_rects = {}           # key -> its close button, as drawn
        self.hot = None                 # the key whose button is under the mouse

    # -- state -------------------------------------------------------------

    def is_closed(self, key):
        return key in self.closed

    def close(self, key):
        self.closed.add(key)
        self.close_rects.pop(key, None)
        if self.hot == key:
            self.hot = None
        self.view.update()

    def reopen(self, key):
        """The tool behind *key* started again: its tip shows again."""
        self.closed.discard(key)

    # -- input -------------------------------------------------------------

    def _hit(self, pos):
        x, y = float(pos.x()), float(pos.y())
        for key, rect in self.close_rects.items():
            if rect.contains(x, y):
                return key
        return None

    def press(self, pos):
        """A left press: True when it closed a tip."""
        key = self._hit(pos)
        if key is None:
            return False
        self.close(key)
        return True

    def hover(self, pos):
        key = self._hit(pos) if self.close_rects else None
        if key != self.hot:
            self.hot = key
            self.view.update()

    # -- drawing -----------------------------------------------------------

    def begin_frame(self):
        self.close_rects = {}

    def paint(self, painter, key, title, text, hint="", anchor=TOP_LEFT, top=None):
        """Draw the tip *key* unless it was closed: *title* and *text* on one
        line, the *hint* of keys under it. Returns the box, or None."""
        if key in self.closed:
            return None
        box, close = paint_tip(painter, title, text, hint, self.view.width(),
                               anchor=anchor, top=top, close_hot=self.hot == key)
        self.close_rects[key] = close
        return box


def paint_tip(painter, title, text, hint, viewport_width, anchor=TOP_LEFT,
              top=None, close_hot=False):
    """Draw one tip box. Returns ``(box, close)``: the box and its close
    button's rect."""
    painter.save()
    try:
        font = QFont(painter.font())
        font.setPointSizeF(10.0)
        font.setBold(True)
        painter.setFont(font)
        fm = painter.fontMetrics()
        row = fm.height() + 3.0
        head = (title + "   ") if title else ""
        head_w = fm.horizontalAdvance(head)
        top_w = head_w + fm.horizontalAdvance(text) + GAP + CLOSE
        font.setBold(False)
        painter.setFont(font)
        hint_w = painter.fontMetrics().horizontalAdvance(hint) if hint else 0.0
        width = max(top_w, hint_w) + 2 * PAD_X
        rows = 2 if hint else 1
        top = MARGIN if top is None else float(top)
        left = (MARGIN if anchor == TOP_LEFT
                else max(MARGIN, (viewport_width - width) / 2.0))
        box = QRectF(left, top, width, rows * row + 2 * PAD_Y)
        painter.setRenderHint(painter.Antialiasing, True)
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor(20, 20, 20, 210))
        painter.drawRoundedRect(box, 4.0, 4.0)

        x, y = left + PAD_X, top + PAD_Y
        font.setBold(True)
        painter.setFont(font)
        if head:
            painter.setPen(QColor(255, 170, 60))
            painter.drawText(QRectF(x, y, width, row), Qt.AlignVCenter | Qt.AlignLeft, head)
        painter.setPen(QColor(255, 255, 255))
        painter.drawText(QRectF(x + head_w, y, width, row),
                         Qt.AlignVCenter | Qt.AlignLeft, text)
        if hint:
            font.setBold(False)
            painter.setFont(font)
            painter.setPen(QColor(160, 160, 160))
            painter.drawText(QRectF(x, y + row, width, row),
                             Qt.AlignVCenter | Qt.AlignLeft, hint)

        close = QRectF(box.right() - PAD_X - CLOSE + 2.0, y + (row - CLOSE) / 2.0,
                       CLOSE, CLOSE)
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor(70, 70, 70, 230) if close_hot else QColor(40, 40, 40, 230))
        painter.drawRoundedRect(close, 2.0, 2.0)
        pen = QPen(QColor(230, 230, 230) if close_hot else QColor(140, 140, 140), 1.2)
        pen.setCapStyle(Qt.RoundCap)
        painter.setPen(pen)
        inset = close.adjusted(3.5, 3.5, -3.5, -3.5)
        painter.drawLine(inset.topLeft(), inset.bottomRight())
        painter.drawLine(inset.topRight(), inset.bottomLeft())
        return box, close
    finally:
        painter.restore()
