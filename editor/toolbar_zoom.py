"""Toolbar Zoom: the tool strip's icons swell under the cursor.

``[Display] ToolbarZoom = True`` (Settings > Display, or the console's
``ToolbarZoom``) makes the toolbar behave like the macOS Dock: the icon under the cursor is
drawn larger, its neighbours a little less so, and the rest move apart to
make room. The Play button keeps its size; its label swells instead. Off,
the toolbar is the plain strip it always was.

Nothing in the toolbar itself changes size -- that would resize the dock
areas beside it on every mouse move. The swollen icons are painted by an
overlay over the strip (and over the edge of the view beside it, which is
where a growing icon goes); the real buttons stay where they are underneath
and take the clicks. The button under the cursor is always the one drawn
under the cursor.

:func:`magnified` is the layout, plain arithmetic with no Qt in it.
"""

import math

from PyQt5.QtCore import QEvent, QObject, QPoint, QRect, QRectF, Qt
from PyQt5.QtGui import QCursor, QPainter
from PyQt5.QtWidgets import QPushButton, QWidget

#: How much larger the icon under the cursor is drawn.
MAX_SCALE = 1.7
#: How far along the strip the swelling reaches, in icons.
REACH_ICONS = 2.6
#: How much larger the Play button's label is drawn under the cursor.
PLAY_LABEL_SCALE = 1.3

#: The setting: ``[Display] ToolbarZoom`` in settings.ini (off when
#: it is not there: the toolbar as it always was).
SETTING = ('Display', 'ToolbarZoom')


def wanted(config):
    """Whether *config* asks for Toolbar Zoom."""
    try:
        return config.getboolean(*SETTING, fallback=False)
    except (ValueError, AttributeError):
        return False


def swell(distance, reach, max_scale=MAX_SCALE):
    """The scale of an icon whose centre is *distance* from the cursor:
    *max_scale* at the cursor, easing to 1 at *reach* and beyond."""
    if reach <= 0 or distance >= reach:
        return 1.0
    fall = math.cos(0.5 * math.pi * distance / reach)
    return 1.0 + (max_scale - 1.0) * fall * fall


#: The icons away from the cursor may be drawn this much smaller, at most,
#: to make room for the swollen ones (the strip itself cannot grow: Play
#: stands at its end).
MIN_REST_SCALE = 0.8


def magnified(items, cursor, low, high, max_scale=MAX_SCALE, reach_icons=REACH_ICONS):
    """Where each icon of a strip is drawn with the cursor at *cursor*.

    *items* is ``[(start, size), ...]`` along the strip, in order; the
    result is ``[(start, size, scale), ...]`` for the same icons. Each icon
    is scaled by how near its centre is to the cursor (:func:`swell`) and
    the gaps between icons stay what they were. The Dock grows to make room
    for a swollen icon; a toolbar cannot (Play stands at its end), so the
    run is kept inside *low* .. *high*: on each side of the cursor's icon
    the others are drawn a little smaller (never under
    :data:`MIN_REST_SCALE`), and where that is not enough the swelling
    itself is reduced. The point of its icon the cursor is on does not move,
    so the icon under the cursor is always the one drawn there.
    """
    if not items:
        return []
    size = max(s for _start, s in items)
    reach = size * reach_icons
    # The icon the cursor is on, or the nearest one.
    under = min(range(len(items)), key=lambda i: (
        0.0 if items[i][0] <= cursor <= items[i][0] + items[i][1]
        else min(abs(cursor - items[i][0]), abs(cursor - items[i][0] - items[i][1]))))
    start, extent = items[under]
    share = min(1.0, max(0.0, (cursor - start) / extent)) if extent else 0.5
    anchor = start + share * extent

    def side(indices, room):
        """How much smaller the icons *indices* (one side of the cursor's)
        must be drawn to fit *room* with their gaps: 1 when they fit."""
        gaps = sum(items[i + 1][0] - (items[i][0] + items[i][1])
                   for i in range(len(items) - 1) if i in indices or i + 1 in indices)
        need = sum(items[i][1] * swells[i] for i in indices)
        if need <= 0.0:
            return 1.0
        return min(1.0, max(0.0, room - gaps) / need)

    before, after = range(under), range(under + 1, len(items))
    for _attempt in range(24):
        swells = [swell(abs(st + sz * 0.5 - cursor), reach, max_scale)
                  for st, sz in items]
        top = anchor - share * extent * swells[under]
        bottom = top + extent * swells[under]
        if top >= low - 1e-9 and bottom <= high + 1e-9:
            fit_before, fit_after = side(before, top - low), side(after, high - bottom)
            if min(fit_before, fit_after) >= MIN_REST_SCALE or max_scale <= 1.0:
                break
        elif max_scale <= 1.0:
            fit_before = fit_after = 1.0
            break
        max_scale = max(1.0, 1.0 + (max_scale - 1.0) * 0.8 - 0.005)
    scales = ([swells[i] * fit_before for i in before] + [swells[under]]
              + [swells[i] * fit_after for i in after])
    placed = [None] * len(items)
    placed[under] = top
    for i in after:
        gap = items[i][0] - (items[i - 1][0] + items[i - 1][1])
        placed[i] = placed[i - 1] + items[i - 1][1] * scales[i - 1] + gap
    for i in reversed(before):
        gap = items[i + 1][0] - (items[i][0] + items[i][1])
        placed[i] = placed[i + 1] - gap - items[i][1] * scales[i]
    return [(placed[i], items[i][1] * scales[i], scales[i])
            for i in range(len(items))]


class _Overlay(QWidget):
    """Paints the swollen icons over the strip; takes no input."""

    def __init__(self, dock, parent):
        super().__init__(parent)
        self.dock = dock
        self.setAttribute(Qt.WA_TransparentForMouseEvents, True)
        self.setAttribute(Qt.WA_NoSystemBackground, True)
        self.setFocusPolicy(Qt.NoFocus)
        self.hide()

    def paintEvent(self, _event):
        self.dock.paint(self)


class ToolbarZoom(QObject):
    """Toolbar Zoom for one toolbar of one main window."""

    def __init__(self, window, toolbar, play_button=None):
        super().__init__(window)
        self.window = window
        self.toolbar = toolbar
        self.play_button = play_button
        self.enabled = False
        self._overlay = _Overlay(self, window)
        self._watched = []
        self._cursor = None             # along the strip, toolbar coordinates
        self._background = None

    # -- switching ---------------------------------------------------------

    def set_enabled(self, enabled):
        enabled = bool(enabled)
        if enabled == self.enabled:
            return
        self.enabled = enabled
        if enabled:
            self._watch()
        else:
            self._unwatch()
            self._leave()

    def buttons(self):
        """The strip's icon buttons, in the order they stand."""
        vertical = self.toolbar.orientation() == Qt.Vertical
        found = [b for b in self.toolbar.findChildren(QPushButton)
                 if b.property("toolbar_icon_button") and b.isVisible()]
        return sorted(found, key=lambda b: b.y() if vertical else b.x())

    def _watch(self):
        self._unwatch()
        widgets = [self.toolbar, *self.toolbar.findChildren(QWidget)]
        for widget in widgets:
            widget.setMouseTracking(True)
            widget.installEventFilter(self)
        self._watched = widgets

    def _unwatch(self):
        for widget in self._watched:
            try:
                widget.removeEventFilter(self)
            except RuntimeError:        # deleted with the toolbar
                pass
        self._watched = []

    # -- following the cursor ---------------------------------------------

    def eventFilter(self, watched, event):
        kind = event.type()
        try:
            if kind in (QEvent.MouseMove, QEvent.Enter, QEvent.HoverMove,
                        QEvent.MouseButtonRelease, QEvent.Leave, QEvent.Hide):
                self._follow()
            elif kind in (QEvent.Resize, QEvent.Move) and watched is self.toolbar:
                self._background = None
                self._follow()
        except RuntimeError:
            # The window is being torn down: the toolbar is gone already.
            self.enabled = False
            self._watched = []
        return False

    def _follow(self, position=None):
        """Bring the swelling up to date with where the cursor is (*position*
        in the toolbar's coordinates; by default where the cursor is now)."""
        toolbar = self.toolbar
        if (not self.enabled or not toolbar.isVisible() or toolbar.isFloating()
                or self.window.toolBarArea(toolbar) == Qt.NoToolBarArea):
            self._leave()
            return
        if position is None:
            position = toolbar.mapFromGlobal(QCursor.pos())
        if not toolbar.rect().contains(position):
            self._leave()
            return
        vertical = toolbar.orientation() == Qt.Vertical
        self._cursor = float(position.y() if vertical else position.x())
        play = self.play_button
        if play is not None and hasattr(play, 'set_label_scale'):
            over = play.isVisible() and play.geometry().contains(position)
            play.set_label_scale(PLAY_LABEL_SCALE if over else 1.0)
        buttons = self.buttons()
        if not buttons:
            self._leave()
            return
        self._place_overlay(buttons)
        self._overlay.show()
        self._overlay.raise_()
        self._overlay.update()

    def _leave(self):
        self._cursor = None
        self._overlay.hide()
        play = self.play_button
        if play is not None and hasattr(play, 'set_label_scale'):
            play.set_label_scale(1.0)

    # -- geometry -----------------------------------------------------------

    def _edge(self):
        """Which edge of the window the strip stands on: where its icons
        stay put while they grow the other way."""
        return self.window.toolBarArea(self.toolbar)

    def _place_overlay(self, buttons):
        toolbar = self.toolbar
        origin = toolbar.mapTo(self.window, QPoint(0, 0))
        area = QRect(origin, toolbar.size())
        grow = int(math.ceil(max(b.width() for b in buttons) * (MAX_SCALE - 1.0))) + 4
        edge = self._edge()
        if edge == Qt.RightToolBarArea:
            area.adjust(-grow, 0, 0, 0)
        elif edge == Qt.LeftToolBarArea:
            area.adjust(0, 0, grow, 0)
        elif edge == Qt.BottomToolBarArea:
            area.adjust(0, -grow, 0, 0)
        else:
            area.adjust(0, 0, 0, grow)
        self._overlay.setGeometry(area.intersected(self.window.rect()))

    def layout(self, buttons=None):
        """``[(button, QRectF in toolbar coordinates, scale)]`` as drawn now,
        or ``[]`` when nothing swells."""
        if self._cursor is None:
            return []
        buttons = self.buttons() if buttons is None else buttons
        if not buttons:
            return []
        toolbar = self.toolbar
        vertical = toolbar.orientation() == Qt.Vertical
        items = [(float(b.y()), float(b.height())) if vertical
                 else (float(b.x()), float(b.width())) for b in buttons]
        # From where the first icon stands to just short of Play (or to
        # where the last one ends, with a little of the strip's own margin).
        low = items[0][0]
        high = items[-1][0] + items[-1][1] + 4.0
        play = self.play_button
        if play is not None and play.isVisible():
            start = float(play.y() if vertical else play.x())
            if start > items[-1][0]:
                high = max(high, start - 3.0)   # the icons stop short of Play
        placed = magnified(items, self._cursor, low, high)
        edge = self._edge()
        out = []
        for button, (start, extent, scale) in zip(buttons, placed):
            # A swollen icon keeps its outer edge and grows into the view; a
            # smaller one stays in the middle of the strip.
            if vertical:
                width = button.width() * scale
                if scale < 1.0:
                    x = button.x() + (button.width() - width) * 0.5
                elif edge == Qt.RightToolBarArea:
                    x = button.x() + button.width() - width
                else:
                    x = float(button.x())
                out.append((button, QRectF(x, start, width, extent), scale))
            else:
                height = button.height() * scale
                if scale < 1.0:
                    y = button.y() + (button.height() - height) * 0.5
                elif edge == Qt.BottomToolBarArea:
                    y = button.y() + button.height() - height
                else:
                    y = float(button.y())
                out.append((button, QRectF(start, y, extent, height), scale))
        return out

    # -- painting -----------------------------------------------------------

    def _strip_colour(self):
        """The strip's own colour, to paint over the icons where they stand
        before the swollen ones are drawn: read off the strip itself."""
        if self._background is None:
            buttons = self.buttons()
            if not buttons:
                return None
            # The strip between its first two icons: its background, not its
            # frame and not a button.
            first = buttons[0].geometry()
            if self.toolbar.orientation() == Qt.Vertical:
                at = QPoint(first.center().x(), first.bottom() + 2)
            else:
                at = QPoint(first.right() + 2, first.center().y())
            image = self.toolbar.grab(QRect(at.x(), at.y(), 1, 1)).toImage()
            self._background = image.pixelColor(0, 0) if not image.isNull() else None
        return self._background

    def paint(self, overlay):
        placed = self.layout()
        if not placed:
            return
        toolbar = self.toolbar
        offset = toolbar.mapTo(self.window, QPoint(0, 0)) - overlay.pos()
        painter = QPainter(overlay)
        painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
        painter.setRenderHint(QPainter.Antialiasing, True)
        painter.translate(offset)
        buttons = [button for button, _rect, _scale in placed]
        vertical = toolbar.orientation() == Qt.Vertical
        # The plain icons underneath are covered: the strip, from the first
        # icon to the last, in its own colour.
        colour = self._strip_colour()
        if colour is not None:
            first, last = buttons[0].geometry(), buttons[-1].geometry()
            if vertical:
                cover = QRect(0, first.top() - 1, toolbar.width(),
                              last.bottom() - first.top() + 3)
            else:
                cover = QRect(first.left() - 1, 0,
                              last.right() - first.left() + 3, toolbar.height())
            painter.fillRect(cover, colour)
        # Largest last: the icon under the cursor is on top.
        for button, rect, _scale in sorted(placed, key=lambda entry: entry[2]):
            picture = button.grab()
            painter.drawPixmap(rect, picture, QRectF(picture.rect()))
        painter.end()
