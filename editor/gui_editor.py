"""The GUI Editor: lays out the GUI on one ``tools/gui`` face (engine.gui_surface).

Fio's answer to Doom 3's GUI editor, working on the map itself. Its own Qt
window, opened from the Surface Inspector (GUI, beside Pick) for the face it is
inspecting. What the canvas shows is the GUI exactly as the game draws it --
the same bake (:func:`engine.gui_surface.bake`), the animations moving, LogicState
values and parameters filled in -- with the selection drawn over it, so it is
WYSIWYG; Preview lets the pointer hover and press as the player's aim will.

It edits a model's screen the same way: a Prop whose model has a
``tools/gui`` material (engine.gui_models), opened from the Prop's Properties
(Edit GUI...), the material standing in for the face.

Every edit is made to the face's layout on the brush straight away, so the
3D view shows it as it is made, and one pause-delimited burst of edits is one
undo step (as in the Surface Inspector).

* Elements: Text, Button, Image (a texture, or one of Fio's symbols such as
  ``@arrow_up``) and List. Drag to move, the handles to resize; arrows nudge
  (Shift: a grid step), Delete removes, Ctrl+D duplicates.
* Each element can be shown only while a condition holds (``visible_if``)
  and animated (scroll, blink); buttons and lists can be greyed out by one
  (``enabled_if``).
* A button fires ``On<Name>`` on the brush and a list ``On<Name>Select``:
  the Actions box wires them with the I/O editor's own dialog.
* Parameters (``{param.name}``) let one GUI serve many screens: Copy GUI and
  Paste GUI carry a GUI from face to face, and each face keeps its own values.
"""

from __future__ import annotations

import json
import os
import time

import numpy as np

from PyQt5.QtCore import Qt, QPointF, QRectF, QTimer, pyqtSignal
from PyQt5.QtGui import (QColor, QImage, QKeySequence, QPainter, QPen, QBrush,
                         QPixmap)
from PyQt5.QtWidgets import (
    QAbstractItemView, QApplication, QCheckBox, QColorDialog, QComboBox,
    QDialog, QDoubleSpinBox, QFileDialog, QFormLayout, QGroupBox, QHBoxLayout, QLabel,
    QLineEdit, QListWidget, QListWidgetItem, QPlainTextEdit, QPushButton,
    QScrollArea, QShortcut, QSizePolicy, QSpinBox, QSplitter, QToolButton,
    QVBoxLayout, QWidget)

from engine import gui_surface as gs

#: The clipboard Copy GUI / Paste GUI share (a JSON string of a layout).
_CLIPBOARD = {'layout': None}

HANDLE = 7          # half-size of a resize handle, screen pixels

#: The Elements tab's + (add) and - (delete) buttons: square, green and red.
_ADD_STYLE = ('QToolButton { background-color: #2E7D32; color: white; font-weight: bold;'
              ' border: 1px solid #4CAF50; border-radius: 0px; padding: 2px 10px; }'
              ' QToolButton:hover { background-color: #388E3C; }'
              ' QToolButton:pressed { background-color: #1B5E20; }'
              ' QToolButton::menu-indicator { image: none; width: 0px; }')
#: Apply, at the right of that bar: square, Fio orange.
_APPLY_STYLE = ('QPushButton { background-color: #F08000; color: black; font-weight: bold;'
                ' border: 1px solid #FFA040; border-radius: 0px; padding: 3px 14px; }'
                ' QPushButton:hover { background-color: #FF9A30; }'
                ' QPushButton:pressed { background-color: #C06600; }')
_DELETE_STYLE = ('QToolButton { background-color: #C62828; color: white; font-weight: bold;'
                 ' border: 1px solid #B71C1C; border-radius: 0px; padding: 2px 10px; }'
                 ' QToolButton:hover { background-color: #D32F2F; }'
                 ' QToolButton:pressed { background-color: #B71C1C; }')
UNDO_IDLE_MS = 600


def _icon(name):
    """One of Fio's own control icons (assets/ui/controls), the same on
    every platform; None when it cannot be loaded."""
    try:
        from engine.asset_qt import load_icon
        icon = load_icon(f'assets/ui/controls/{name}.svg')
        return icon if icon is not None and not icon.isNull() else None
    except Exception:
        return None


def _drawn_icon(kind, size=32):
    """An icon Fio has no file for, drawn here so it looks the same
    everywhere: ``pin`` or ``panel`` (a window with its right-hand panel)."""
    from PyQt5.QtGui import QIcon, QPolygonF
    pixmap = QPixmap(size, size)
    pixmap.fill(Qt.transparent)
    painter = QPainter(pixmap)
    painter.setRenderHint(QPainter.Antialiasing, True)
    ink = QColor(224, 224, 224)
    pen = QPen(ink, size / 14.0)
    painter.setPen(pen)
    s = float(size)
    if kind == 'pin':
        painter.setBrush(QBrush(ink))
        # A push-pin: head, collar, needle.
        painter.drawRoundedRect(QRectF(s * 0.32, s * 0.08, s * 0.36, s * 0.30), s * 0.06, s * 0.06)
        painter.drawPolygon(QPolygonF([QPointF(s * 0.22, s * 0.52), QPointF(s * 0.78, s * 0.52),
                                       QPointF(s * 0.64, s * 0.38), QPointF(s * 0.36, s * 0.38)]))
        painter.drawLine(QPointF(s * 0.5, s * 0.52), QPointF(s * 0.5, s * 0.92))
    else:
        painter.setBrush(Qt.NoBrush)
        painter.drawRect(QRectF(s * 0.12, s * 0.18, s * 0.76, s * 0.64))
        painter.setBrush(QBrush(ink))
        painter.drawRect(QRectF(s * 0.58, s * 0.18, s * 0.30, s * 0.64))
    painter.end()
    return QIcon(pixmap)


def _dim(label):
    """Secondary text, in the palette's own quiet colour."""
    from PyQt5.QtGui import QPalette
    label.setForegroundRole(QPalette.PlaceholderText)
    return label


def _warn(label):
    """Warning text, in the palette's accent colour."""
    from PyQt5.QtGui import QPalette
    label.setForegroundRole(QPalette.Link)
    return label


def pil_to_qimage(image):
    """A PIL RGBA image as a QImage (a copy: the bytes are not borrowed)."""
    data = image.convert('RGBA').tobytes('raw', 'RGBA')
    q = QImage(data, image.width, image.height, image.width * 4, QImage.Format_RGBA8888)
    return q.copy()


def _qcolour(value):
    r, g, b = gs._colour(value, (255, 255, 255))
    return QColor(r, g, b)


class ColourButton(QPushButton):
    """A swatch that opens a colour picker; ``changed(list)`` on a pick."""

    changed = pyqtSignal(list)

    def __init__(self, value, parent=None):
        super().__init__(parent)
        self.setFixedWidth(64)
        self._value = gs._colour(value, (255, 255, 255))
        self._paint()
        self.clicked.connect(self._pick)

    def _paint(self):
        r, g, b = self._value
        self.setStyleSheet(f"background: rgb({r},{g},{b}); border: 1px solid #888;")
        self.setText('')
        self.setToolTip(f'{r} {g} {b}')

    def _pick(self):
        colour = QColorDialog.getColor(QColor(*self._value), self, 'Colour')
        if colour.isValid():
            self._value = [colour.red(), colour.green(), colour.blue()]
            self._paint()
            self.changed.emit(list(self._value))


# ---------------------------------------------------------------------------
# The canvas
# ---------------------------------------------------------------------------

class GuiCanvas(QWidget):
    """The GUI as the game draws it, with the selection over it."""

    def __init__(self, window):
        super().__init__(window)
        self.gui_window = window
        self.setMouseTracking(True)
        self.setFocusPolicy(Qt.StrongFocus)
        self.setMinimumSize(360, 300)
        self._bake_key = None
        self._bake = None
        self._anim = {}                 # element index -> (key, QImage)
        self._drag = None               # (mode, start canvas point, rect at start)
        self._hover = None              # preview: element_at result
        self._pressed = None
        self._started = time.perf_counter()
        self.grid = 8
        self.snap = True
        self.show_grid = False
        self._timer = QTimer(self)
        self._timer.setInterval(33)
        self._timer.timeout.connect(self._tick)
        self._timer.start()

    # -- geometry ------------------------------------------------------------
    def _view(self):
        """``(scale, ox, oy)``: canvas pixel -> widget pixel."""
        cw, ch = gs.canvas_size(self.gui_window.view_layout())
        margin = 24
        scale = min((self.width() - 2 * margin) / cw, (self.height() - 2 * margin) / ch)
        scale = max(scale, 0.05)
        ox = (self.width() - cw * scale) / 2.0
        oy = (self.height() - ch * scale) / 2.0
        return scale, ox, oy

    def to_canvas(self, point):
        scale, ox, oy = self._view()
        return (point.x() - ox) / scale, (point.y() - oy) / scale

    def to_widget(self, x, y):
        scale, ox, oy = self._view()
        return QPointF(ox + x * scale, oy + y * scale)

    def _widget_rect(self, rect):
        x, y, w, h = rect
        scale, ox, oy = self._view()
        return QRectF(ox + x * scale, oy + y * scale, w * scale, h * scale)

    # -- baking --------------------------------------------------------------
    def _current_bake(self):
        layout = self.gui_window.view_layout()
        lookup = self.gui_window.lookup()
        key = (json.dumps(layout, sort_keys=True, default=str),
               gs.bound_values(layout, lookup))
        if key != self._bake_key:
            self._bake_key = key
            self._bake = pil_to_qimage(gs.bake(layout, lookup, scale=1.0))
            self._anim = {}
        return self._bake

    def _anim_image(self, index, element, lookup):
        key = json.dumps(element, sort_keys=True, default=str)
        held = self._anim.get(index)
        if held is None or held[0] != key:
            picture = gs.bake_element(self.gui_window.view_layout(), element, lookup, scale=1.0)
            held = (key, pil_to_qimage(picture) if picture is not None else None)
            self._anim[index] = held
        return held[1]

    def _tick(self):
        if self.gui_window.view_layout() and gs.animated_elements(self.gui_window.view_layout(), self.gui_window.lookup()):
            self.update()

    # -- painting ------------------------------------------------------------
    def paintEvent(self, event):
        painter = QPainter(self)
        painter.fillRect(self.rect(), QColor(38, 40, 44))
        layout = self.gui_window.view_layout()
        if layout is None:
            painter.setPen(QColor(200, 200, 200))
            painter.drawText(self.rect(), Qt.AlignCenter, 'No GUI')
            return
        painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
        cw, ch = gs.canvas_size(layout)
        target = self._widget_rect((0, 0, cw, ch))
        painter.drawImage(target, self._current_bake())
        lookup = self.gui_window.lookup()
        seconds = time.perf_counter() - self._started
        if layout.get('enabled', True):
            for index, element in gs.animated_elements(layout, lookup):
                self._paint_animated(painter, index, element, lookup, seconds)
        if gs.is_terminal(layout):
            self._paint_scanlines(painter, layout)
        if self.show_grid:
            self._paint_grid(painter, cw, ch)
        if self.gui_window.preview:
            self._paint_preview(painter, layout)
        else:
            self._paint_outlines(painter, layout)
        painter.setPen(QPen(QColor(120, 120, 130), 1))
        painter.setBrush(Qt.NoBrush)
        painter.drawRect(target)

    def _paint_animated(self, painter, index, element, lookup, seconds):
        picture = self._anim_image(index, element, lookup)
        if picture is None:
            return
        du, dv, alpha = gs.animation_offset(element, seconds)
        if alpha <= 0.0:
            return
        rect = self._widget_rect(gs.element_rect(element))
        painter.save()
        painter.setClipRect(rect)
        painter.setOpacity(alpha)
        w, h = rect.width(), rect.height()
        # Scrolled by (du, dv) of its own size, wrapping round.
        x0 = rect.x() - du * w
        y0 = rect.y() - dv * h
        for dx in (-w, 0.0, w):
            for dy in (-h, 0.0, h):
                painter.drawImage(QRectF(x0 + dx, y0 + dy, w, h), picture)
        painter.restore()

    def _paint_scanlines(self, painter, layout):
        """The scanlines the view's shader draws on a terminal's glass."""
        gx, gy, gw, gh = gs.glass_rect(layout)
        scale, _ox, _oy = self._view()
        period = gs.SCANLINE_PERIOD
        painter.save()
        painter.setClipRect(self._widget_rect((gx, gy, gw, gh)))
        if period * scale >= 2.0:
            y = gy
            while y < gy + gh:
                painter.fillRect(self._widget_rect((gx, y + period * 0.5, gw, period * 0.5)),
                                 QColor(0, 0, 0, 44))
                y += period
        else:
            painter.fillRect(self._widget_rect((gx, gy, gw, gh)), QColor(0, 0, 0, 40))
        painter.restore()

    def _paint_grid(self, painter, cw, ch):
        painter.setPen(QPen(QColor(255, 255, 255, 28), 1))
        step = max(2, int(self.grid))
        for x in range(0, cw + 1, step):
            painter.drawLine(self.to_widget(x, 0), self.to_widget(x, ch))
        for y in range(0, ch + 1, step):
            painter.drawLine(self.to_widget(0, y), self.to_widget(cw, y))

    def _paint_outlines(self, painter, layout):
        selected = self.gui_window.selected_row()
        for index, element in enumerate(gs.elements(layout)):
            rect = self._widget_rect(gs.element_rect(element))
            if index == selected or not self.gui_window.on_view_page(element):
                continue
            painter.setPen(QPen(QColor(255, 255, 255, 70), 1, Qt.DashLine))
            painter.setBrush(Qt.NoBrush)
            painter.drawRect(rect)
        element = self.gui_window.selected_element()
        if element is not None:
            rect = self._widget_rect(gs.element_rect(element))
            painter.setPen(QPen(QColor(255, 170, 40), 2))
            painter.drawRect(rect)
            painter.setBrush(QBrush(QColor(255, 170, 40)))
            for point in self._handles(rect).values():
                painter.drawRect(QRectF(point.x() - HANDLE / 2, point.y() - HANDLE / 2,
                                        HANDLE, HANDLE))

    def _paint_preview(self, painter, layout):
        rect = gs.highlight_rect(layout, self._hover, self.gui_window.lookup())
        if rect is None:
            return
        if gs.is_terminal(layout):
            # Inverse video, as the view's shader draws it.
            ink, _glass = gs.phosphor(layout)
            painter.save()
            painter.setCompositionMode(QPainter.CompositionMode_Difference)
            painter.fillRect(self._widget_rect(rect), QColor(*ink))
            painter.restore()
            if self._pressed is not None:
                painter.fillRect(self._widget_rect(rect), QColor(0, 0, 0, 90))
            return
        colour = QColor(0, 0, 0, 70) if self._pressed is not None else QColor(255, 255, 255, 46)
        painter.fillRect(self._widget_rect(rect), colour)

    @staticmethod
    def _handles(rect):
        l, t, r, b = rect.left(), rect.top(), rect.right(), rect.bottom()
        mx, my = (l + r) / 2, (t + b) / 2
        return {'nw': QPointF(l, t), 'n': QPointF(mx, t), 'ne': QPointF(r, t),
                'e': QPointF(r, my), 'se': QPointF(r, b), 's': QPointF(mx, b),
                'sw': QPointF(l, b), 'w': QPointF(l, my)}

    # -- mouse ---------------------------------------------------------------
    def _snap(self, value):
        if not self.snap or self.grid <= 1:
            return round(value)
        return round(value / self.grid) * self.grid

    def _element_under(self, point):
        x, y = self.to_canvas(point)
        items = gs.elements(self.gui_window.view_layout())
        for index in range(len(items) - 1, -1, -1):
            if not self.gui_window.on_view_page(items[index]):
                continue
            ex, ey, ew, eh = gs.element_rect(items[index])
            if ex <= x <= ex + ew and ey <= y <= ey + eh:
                return index
        return None

    def mousePressEvent(self, event):
        self.setFocus()
        layout = self.gui_window.view_layout()
        if layout is None or event.button() != Qt.LeftButton:
            return
        if self.gui_window.preview:
            self._preview_press(event)
            return
        element = self.gui_window.selected_element()
        if element is not None:
            rect = self._widget_rect(gs.element_rect(element))
            for name, point in self._handles(rect).items():
                if abs(point.x() - event.x()) <= HANDLE and abs(point.y() - event.y()) <= HANDLE:
                    self.gui_window.begin_change()
                    self._drag = (name, self.to_canvas(event.pos()), gs.element_rect(element))
                    return
        index = self._element_under(event.pos())
        self.gui_window.select(index)
        # A click on the canvas shows what was clicked (or the screen).
        self.gui_window.tabs.setCurrentWidget(self.gui_window.props_area)
        if index is not None:
            self.gui_window.begin_change()
            self._drag = ('move', self.to_canvas(event.pos()),
                          gs.element_rect(gs.elements(layout)[index]))

    def mouseMoveEvent(self, event):
        layout = self.gui_window.view_layout()
        if layout is None:
            return
        if self.gui_window.preview:
            x, y = self.to_canvas(event.pos())
            cw, ch = gs.canvas_size(layout)
            hit = gs.element_at(layout, x / cw, y / ch, self.gui_window.lookup())
            if hit != self._hover:
                self._hover = hit
                self.update()
            return
        if self._drag is None:
            element = self.gui_window.selected_element()
            cursor = Qt.ArrowCursor
            if element is not None:
                rect = self._widget_rect(gs.element_rect(element))
                for name, point in self._handles(rect).items():
                    if abs(point.x() - event.x()) <= HANDLE and abs(point.y() - event.y()) <= HANDLE:
                        cursor = (Qt.SizeFDiagCursor if name in ('nw', 'se') else
                                  Qt.SizeBDiagCursor if name in ('ne', 'sw') else
                                  Qt.SizeHorCursor if name in ('e', 'w') else Qt.SizeVerCursor)
                        break
                else:
                    if rect.contains(event.pos()):
                        cursor = Qt.SizeAllCursor
            self.setCursor(cursor)
            return
        mode, (sx, sy), (x, y, w, h) = self._drag
        cx, cy = self.to_canvas(event.pos())
        dx, dy = cx - sx, cy - sy
        if mode == 'move':
            rect = [self._snap(x + dx), self._snap(y + dy), w, h]
        else:
            left, top, right, bottom = x, y, x + w, y + h
            if 'w' in mode:
                left = min(self._snap(x + dx), right - 4)
            if 'e' in mode:
                right = max(self._snap(x + w + dx), left + 4)
            if 'n' in mode:
                top = min(self._snap(y + dy), bottom - 4)
            if mode in ('s', 'se', 'sw'):
                bottom = max(self._snap(y + h + dy), top + 4)
            rect = [left, top, right - left, bottom - top]
        self.gui_window.set_rect(rect)

    def mouseReleaseEvent(self, event):
        if self.gui_window.preview and self._pressed is not None:
            hit, self._pressed = self._pressed, None
            self.update()
            if hit == self._hover:
                self.gui_window.preview_activate(hit)
            return
        self._drag = None

    def _preview_press(self, event):
        layout = self.gui_window.view_layout()
        x, y = self.to_canvas(event.pos())
        cw, ch = gs.canvas_size(layout)
        self._hover = gs.element_at(layout, x / cw, y / ch, self.gui_window.lookup())
        self._pressed = self._hover
        self.update()

    def mouseDoubleClickEvent(self, event):
        if not self.gui_window.preview and self._element_under(event.pos()) is not None:
            self.gui_window.focus_text()

    def keyPressEvent(self, event):
        if self.gui_window.preview or self.gui_window.selected_element() is None:
            return super().keyPressEvent(event)
        step = self.grid if event.modifiers() & Qt.ShiftModifier else 1
        moves = {Qt.Key_Left: (-step, 0), Qt.Key_Right: (step, 0),
                 Qt.Key_Up: (0, -step), Qt.Key_Down: (0, step)}
        if event.key() in moves:
            dx, dy = moves[event.key()]
            x, y, w, h = gs.element_rect(self.gui_window.selected_element())
            self.gui_window.begin_change()
            self.gui_window.set_rect([x + dx, y + dy, w, h])
            return
        if event.key() in (Qt.Key_Delete, Qt.Key_Backspace):
            self.gui_window.delete_element()
            return
        super().keyPressEvent(event)


# ---------------------------------------------------------------------------
# The window
# ---------------------------------------------------------------------------

class GuiEditorWindow(QDialog):
    """The GUI Editor for face *face_key* of *brush*.

    *editor* is Fio's main window (undo, the map's LogicStates, the I/O
    dialog); None edits the layout alone (tools, tests)."""

    def __init__(self, editor, brush, face_key, parent=None):
        super().__init__(parent)
        self.editor = editor
        self.brush = brush
        self.face_key = face_key
        self.preview = False
        self.view_page = None           # the page looked at (None: the start page)
        self._selected = None
        self._loading = False
        self._undo_open = False
        self._undo_idle = QTimer(self)
        self._undo_idle.setSingleShot(True)
        self._undo_idle.setInterval(UNDO_IDLE_MS)
        self._undo_idle.timeout.connect(self._close_undo)
        self.setWindowFlags(Qt.Window | Qt.WindowCloseButtonHint
                            | Qt.WindowMinMaxButtonsHint)
        self.resize(940, 600)
        self._ensure_layout()
        self._build()
        self._refresh_all()

    # -- the layout being edited ---------------------------------------------
    @property
    def layout(self):
        brush = self._live_brush()
        return gs.layout_for(brush, self.face_key) if brush is not None else None

    def _live_brush(self):
        """The brush -- or the Prop, for a screen of its model -- found
        again by id after an undo replaced it."""
        brush = self.brush
        state = getattr(self.editor, 'state', None)
        if state is None:
            return brush
        thing = gs.is_thing(brush)
        pool = getattr(state, 'things' if thing else 'brushes', None) or []
        if any(b is brush for b in pool):
            return brush
        wanted = gs.carrier_id(brush)
        if isinstance(wanted, int):
            wanted = None                       # no map id: only itself will do
        for candidate in pool:
            if wanted and (gs.is_thing(candidate) == thing) and gs.carrier_id(candidate) == wanted:
                self.brush = candidate
                return candidate
        return None

    @property
    def is_model(self):
        """Whether the GUI is on a screen of a Prop's model, not a brush face."""
        return gs.is_thing(self.brush)

    def _ensure_layout(self):
        brush = self._live_brush()
        if brush is None or gs.layout_for(brush, self.face_key) is not None:
            return
        if self.editor is not None and hasattr(self.editor, 'save_state'):
            self.editor.save_state()
        gs.set_layout(brush, self.face_key, self._blank_layout(brush))
        # Before the window is built: the map changed, nothing to repaint yet.
        self._note_change()

    def current_view_page(self):
        layout = self.layout
        pages = gs.pages_of(layout) if layout else []
        if not pages:
            return ''
        if self.view_page:
            for page in pages:
                if page.lower() == str(self.view_page).lower():
                    return page
        return gs.current_page(layout)

    def view_layout(self):
        """The layout as the page being looked at shows it (a shallow copy
        when that is not its start page: the elements are the same)."""
        layout = self.layout
        if layout is None:
            return None
        page = self.current_view_page()
        if page and page != gs.current_page(layout):
            shown = dict(layout)
            shown['page'] = page
            return shown
        return layout

    def on_view_page(self, element):
        page = str(element.get('page', '') or '')
        return not page or page.lower() == self.current_view_page().lower()

    def lookup(self):
        state = getattr(self.editor, 'state', None)
        things = getattr(state, 'things', ()) or ()
        brushes = getattr(state, 'brushes', ()) or ()
        return gs.store_lookup(things, brushes)

    # -- undo and commit -------------------------------------------------------
    def begin_change(self):
        """Open one undo step for a run of edits (closed after a pause)."""
        if not self._undo_open and self.editor is not None and hasattr(self.editor, 'save_state'):
            self.editor.save_state()
            self._undo_open = True
        self._undo_idle.start()

    def _close_undo(self):
        self._undo_open = False

    def _note_change(self):
        """The map changed: GUI faces redraw, the level is unsaved."""
        gs.touch()
        editor = self.editor
        if editor is not None:
            try:
                editor.unsaved_changes = True
                if hasattr(editor, 'update_views'):
                    editor.update_views()
            except Exception as exc:
                print(f'[GUI Editor] commit: {exc}')

    def _commit(self, rebuild_list=False):
        self._note_change()
        if rebuild_list:
            self._refresh_list()
        self.canvas.update()
        self._refresh_status()

    # -- building ------------------------------------------------------------
    def _build(self):
        brush = self._live_brush() or {}
        name = gs.carrier_name(brush) or ('prop' if self.is_model else 'brush')
        self.setWindowTitle(f'GUI Editor - {name} / {self.face_key}')
        outer = QVBoxLayout(self)
        outer.setContentsMargins(6, 6, 6, 6)

        bar = QHBoxLayout()
        bar.setSpacing(3)

        def tool(text, slot=None, tip='', checkable=False, icon=None):
            button = QToolButton()
            if icon is not None:
                button.setIcon(icon)
                button.setToolButtonStyle(Qt.ToolButtonIconOnly)
            button.setText(text)
            button.setToolTip(tip)
            button.setCheckable(checkable)
            button.setAutoRaise(False)
            if slot is not None:
                (button.toggled if checkable else button.clicked).connect(slot)
            bar.addWidget(button)
            return button

        from PyQt5.QtWidgets import QMenu
        # Adding and deleting are the Elements tab's + and - buttons.
        tool('Dup', self.duplicate_element, 'Duplicate the element (Ctrl+D)')
        tool('Up', lambda: self.move_element(1), 'Draw it later (over the others)', icon=_icon('up'))
        tool('Down', lambda: self.move_element(-1), 'Draw it sooner (under the others)',
             icon=_icon('down'))
        bar.addSpacing(6)
        grid = tool('Grid', tip='Snapping and the grid')
        grid_menu = QMenu(grid)
        self.snap_action = grid_menu.addAction('Snap to grid')
        self.snap_action.setCheckable(True)
        self.snap_action.setChecked(True)
        self.show_grid_action = grid_menu.addAction('Show grid')
        self.show_grid_action.setCheckable(True)
        grid_menu.addSeparator()
        from PyQt5.QtWidgets import QActionGroup
        steps = QActionGroup(grid_menu)
        for step in (2, 4, 8, 16, 32):
            action = grid_menu.addAction(f'Step {step}')
            action.setCheckable(True)
            action.setChecked(step == 8)
            action.triggered.connect(lambda _=False, v=step: self._set_grid_step(v))
            steps.addAction(action)
        grid.setMenu(grid_menu)
        grid.setPopupMode(QToolButton.InstantPopup)
        bar.addSpacing(6)
        self.page_combo = QComboBox()
        self.page_combo.setToolTip('The page you are looking at')
        self.page_combo.setMinimumWidth(80)
        self.page_combo.currentTextChanged.connect(self._page_picked)
        bar.addWidget(self.page_combo)
        page = tool('Page', tip='Pages: screens of this GUI to move between')
        page_menu = QMenu(page)
        page_menu.addAction('Add page...', self.add_page)
        page_menu.addAction('Rename page...', self.rename_page)
        page_menu.addAction('Delete page', self.delete_page)
        page.setMenu(page_menu)
        page.setPopupMode(QToolButton.InstantPopup)
        bar.addSpacing(6)
        self.preview_button = tool('Preview', self._set_preview,
                                   'Hover and press as the player will', checkable=True)
        gui = tool('GUI', tip='Start a new blank GUI, copy this GUI to another face, or '
                              'save it as a .fiogui file to reuse')
        gui_menu = QMenu(gui)
        gui_menu.addAction('New GUI', self.new_gui)
        gui_menu.addSeparator()
        gui_menu.addAction('Copy GUI', self.copy_gui)
        gui_menu.addAction('Paste GUI', self.paste_gui)
        gui_menu.addSeparator()
        gui_menu.addAction('Save GUI As...', self.save_gui_as)
        gui_menu.addAction('Load GUI...', self.load_gui)
        gui.setMenu(gui_menu)
        gui.setPopupMode(QToolButton.InstantPopup)
        bar.addStretch(1)
        self.props_toggle = tool('Panel', tip='Show or hide the Properties and Elements panel',
                                 checkable=True,
                                 icon=_drawn_icon('panel'))
        outer.addLayout(bar)

        split = self.split = QSplitter(Qt.Horizontal)
        split.setChildrenCollapsible(True)

        self.canvas = GuiCanvas(self)
        self.canvas.setMinimumSize(240, 200)
        split.addWidget(self.canvas)
        self.snap_action.toggled.connect(lambda on: setattr(self.canvas, 'snap', on))
        self.show_grid_action.toggled.connect(self._show_grid)

        # The right-hand column: the selected element's (or the screen's)
        # properties, and the list of elements.
        from PyQt5.QtWidgets import QTabWidget
        self.tabs = QTabWidget()
        self.props_area = QScrollArea()
        self.props_area.setWidgetResizable(True)
        self.props_area.setHorizontalScrollBarPolicy(Qt.ScrollBarAsNeeded)
        self.tabs.addTab(self.props_area, 'Properties')
        elements = QWidget()
        elements_box = QVBoxLayout(elements)
        elements_box.setContentsMargins(4, 4, 4, 4)
        elements_box.addWidget(_dim(QLabel('Top of the list: drawn last. '
                                           'Double-click: its properties.')))
        self.element_list = QListWidget()
        self.element_list.setSelectionMode(QAbstractItemView.SingleSelection)
        self.element_list.currentRowChanged.connect(self._list_selected)
        self.element_list.itemDoubleClicked.connect(
            lambda _item: self.tabs.setCurrentWidget(self.props_area))
        elements_box.addWidget(self.element_list, 1)
        self.tabs.addTab(elements, 'Elements')
        # Under the tabs, on both of them: + (adds an element: a menu of
        # kinds) and - (deletes the selected one) at the left, Apply at the
        # right. (The screen's settings: click an empty part of the canvas.)
        list_bar = QHBoxLayout()
        list_bar.setContentsMargins(4, 4, 4, 4)
        list_bar.setSpacing(3)
        self.apply_button = QPushButton('Apply')
        self.apply_button.setDefault(True)
        self.apply_button.setStyleSheet(_APPLY_STYLE)
        self.apply_button.setToolTip('Finish: offers to reshape the brush to the GUI\'s '
                                     'proportions, then closes the editor (every edit is '
                                     'already on the brush)')
        self.apply_button.clicked.connect(self.apply)
        self.add_button = QToolButton()
        self.add_button.setText('+')
        self.add_button.setToolTip('Add an element')
        self.add_button.setStyleSheet(_ADD_STYLE)
        add_menu = QMenu(self.add_button)
        for label, kind in (('Text', 'text'), ('Button', 'button'),
                            ('Image', 'image'), ('List', 'list'),
                            ('Split-flap board', 'flapboard')):
            add_menu.addAction(label, lambda k=kind: self.add_element(k))
        self.add_button.setMenu(add_menu)
        self.add_button.setPopupMode(QToolButton.InstantPopup)
        list_bar.addWidget(self.add_button)
        self.delete_button = QToolButton()
        self.delete_button.setText('-')
        self.delete_button.setToolTip('Delete the element (Delete)')
        self.delete_button.setStyleSheet(_DELETE_STYLE)
        self.delete_button.clicked.connect(self.delete_element)
        list_bar.addWidget(self.delete_button)
        list_bar.addStretch(1)
        list_bar.addWidget(self.apply_button)
        column = QWidget()
        column_box = QVBoxLayout(column)
        column_box.setContentsMargins(0, 0, 0, 0)
        column_box.setSpacing(0)
        column_box.addWidget(self.tabs, 1)
        column_box.addLayout(list_bar)
        split.addWidget(column)
        split.setCollapsible(0, False)
        split.setStretchFactor(0, 1)
        split.setStretchFactor(1, 0)
        split.setSizes([600, 300])
        split.splitterMoved.connect(lambda *_: self._sync_toggles())
        self.props_toggle.setChecked(True)
        self.props_toggle.toggled.connect(lambda on: self._show_panel(1, on, 300))
        outer.addWidget(split, 1)

        footer = QHBoxLayout()
        self.status = QLabel()
        _dim(self.status)
        footer.addWidget(self.status, 1)
        outer.addLayout(footer)

        QShortcut(QKeySequence('Ctrl+D'), self, activated=self.duplicate_element)

    def _show_panel(self, index, shown, width):
        """Collapse the properties panel (*index* 1) or give it *width*
        back, taken from the canvas."""
        sizes = self.split.sizes()
        if shown and sizes[index] == 0:
            take = min(width, max(0, sizes[0] - 240))
            sizes[index] = take
            sizes[0] -= take
        elif not shown and sizes[index]:
            sizes[0] += sizes[index]
            sizes[index] = 0
        self.split.setSizes(sizes)

    def _sync_toggles(self):
        toggle, size = self.props_toggle, self.split.sizes()[1]
        toggle.blockSignals(True)
        toggle.setChecked(size > 0)
        toggle.blockSignals(False)

    def _set_grid_step(self, step):
        self.canvas.grid = int(step)
        self.canvas.update()

    def _show_grid(self, on):
        self.canvas.show_grid = on
        self.canvas.update()

    def _set_preview(self, on):
        self.preview = bool(on)
        # What Preview typed into a keypad is not part of the design.
        if not self.preview and gs.reset_keypad(self.layout):
            self._commit()
        self.canvas._hover = None
        self.canvas._pressed = None
        self.canvas.update()
        self._refresh_status()

    # -- selection -------------------------------------------------------------
    def selected_row(self):
        items = gs.elements(self.layout)
        if self._selected is not None and 0 <= self._selected < len(items):
            return self._selected
        return None

    def selected_element(self):
        index = self.selected_row()
        return gs.elements(self.layout)[index] if index is not None else None

    def select(self, index):
        self._selected = index
        if index is not None:
            element = gs.elements(self.layout)[index]
            if not self.on_view_page(element):
                self.view_page = element.get('page')
                self._refresh_pages()
        self._loading = True
        try:
            row = -1
            if index is not None:
                row = len(gs.elements(self.layout)) - 1 - index
            self.element_list.setCurrentRow(row)
        finally:
            self._loading = False
        self._build_properties()
        self.canvas.update()
        self._refresh_status()

    def _list_selected(self, row):
        if self._loading:
            return
        count = len(gs.elements(self.layout))
        self.select(count - 1 - row if 0 <= row < count else None)

    # -- element operations ----------------------------------------------------
    def add_element(self, kind):
        layout = self.layout
        if layout is None:
            return
        cw, ch = gs.canvas_size(layout)
        sizes = {'text': (cw * 0.6, ch * 0.12), 'button': (cw * 0.35, ch * 0.12),
                 'image': (cw * 0.25, cw * 0.25), 'list': (cw * 0.6, ch * 0.3),
                 'flapboard': (cw * 0.9, ch * 0.6)}
        w, h = sizes.get(kind, (cw * 0.3, ch * 0.1))
        base = {'text': 'Text', 'button': 'Button', 'image': 'Image', 'list': 'List',
                'flapboard': 'Board'}[kind]
        name = gs.unique_name(layout, base + '1')
        rect = [round((cw - w) / 2), round((ch - h) / 2), round(w), round(h)]
        element = gs.new_element(kind, name, rect)
        element['page'] = self.current_view_page()
        if kind == 'image':
            element['image'] = '@arrow_up'
        self.begin_change()
        layout.setdefault('elements', []).append(element)
        self._close_undo()
        self._commit(rebuild_list=True)
        self.select(len(gs.elements(layout)) - 1)

    def duplicate_element(self):
        element = self.selected_element()
        layout = self.layout
        if element is None or layout is None:
            return
        copy = json.loads(json.dumps(element))
        copy['name'] = gs.unique_name(layout, element.get('name', 'Element'))
        x, y, w, h = gs.element_rect(element)
        copy['rect'] = [x + self.canvas.grid * 2, y + self.canvas.grid * 2, w, h]
        self.begin_change()
        layout['elements'].append(copy)
        self._close_undo()
        self._commit(rebuild_list=True)
        self.select(len(layout['elements']) - 1)

    def delete_element(self):
        index = self.selected_row()
        layout = self.layout
        if index is None or layout is None:
            return
        self.begin_change()
        del layout['elements'][index]
        self._close_undo()
        self._commit(rebuild_list=True)
        self.select(None)

    def move_element(self, step):
        index = self.selected_row()
        layout = self.layout
        if index is None:
            return
        other = index + step
        items = layout['elements']
        if not 0 <= other < len(items):
            return
        self.begin_change()
        items[index], items[other] = items[other], items[index]
        self._commit(rebuild_list=True)
        self.select(other)

    def set_rect(self, rect):
        element = self.selected_element()
        if element is None:
            return
        element['rect'] = [float(v) for v in rect]
        self._commit()
        self._sync_rect_fields()

    def set_field(self, field, value, element=None, rebuild=False):
        """Write *field* of the selected element (or the screen, for
        ``element='screen'``)."""
        if self._loading:
            return
        target = self.layout if element == 'screen' else (element or self.selected_element())
        if target is None:
            return
        if target.get(field) == value:
            return
        self.begin_change()
        target[field] = value
        self._commit(rebuild_list=(field == 'name'))
        if rebuild:
            self._build_properties()

    def focus_text(self):
        widget = getattr(self, '_text_field', None)
        if widget is not None:
            widget.setFocus()
            if hasattr(widget, 'selectAll'):
                widget.selectAll()

    # -- pages -------------------------------------------------------------------
    def _refresh_pages(self):
        self._loading = True
        try:
            self.page_combo.clear()
            pages = gs.pages_of(self.layout) if self.layout else []
            if not pages:
                self.page_combo.addItem('(one page)')
                self.page_combo.setEnabled(False)
            else:
                self.page_combo.setEnabled(True)
                self.page_combo.addItems(pages)
                self.page_combo.setCurrentText(self.current_view_page())
        finally:
            self._loading = False

    def _page_picked(self, page):
        if self._loading or not page or page == '(one page)':
            return
        self.view_page = page
        element = self.selected_element()
        if element is not None and not self.on_view_page(element):
            self.select(None)
        self.canvas.update()
        self._refresh_status()

    def _ask_page_name(self, title, text=''):
        from PyQt5.QtWidgets import QInputDialog
        name, ok = QInputDialog.getText(self, title, 'Page name:', text=text)
        name = gs.unique_name({'elements': []}, name.strip()) if ok and name.strip() else ''
        return name

    def add_page(self):
        layout = self.layout
        if layout is None:
            return
        pages = gs.pages_of(layout)
        name = self._ask_page_name('Add page', f'Page{len(pages) + 1 if pages else 2}')
        if not name or name.lower() in (p.lower() for p in pages):
            return
        self.begin_change()
        if not pages:
            # The GUI so far becomes the first page; what is on it stays on
            # every page until it is moved.
            pages = ['Main']
            layout['page'] = 'Main'
        layout['pages'] = pages + [name]
        self._close_undo()
        self.view_page = name
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self.select(None)

    def rename_page(self):
        layout = self.layout
        old = self.current_view_page()
        if layout is None or not old:
            return
        name = self._ask_page_name('Rename page', old)
        if not name or name == old:
            return
        self.begin_change()
        layout['pages'] = [name if p == old else p for p in gs.pages_of(layout)]
        if str(layout.get('page', '')).lower() == old.lower():
            layout['page'] = name
        for element in gs.elements(layout):
            if str(element.get('page', '')).lower() == old.lower():
                element['page'] = name
            if str(element.get('goto', '')).lower() == old.lower():
                element['goto'] = name
            if element.get('type') == 'list':
                element['items'] = [gs.row_text(i) + ' => ' + name
                                    if gs.row_page(i).lower() == old.lower() else i
                                    for i in element.get('items') or ()]
        self._close_undo()
        self.view_page = name
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self._build_properties()

    def delete_page(self):
        from PyQt5.QtWidgets import QMessageBox
        layout = self.layout
        page = self.current_view_page()
        if layout is None or not page:
            return
        on_it = [e for e in gs.elements(layout) if str(e.get('page', '')).lower() == page.lower()]
        if QMessageBox.question(
                self, 'Delete page',
                f"Delete page '{page}' and the {len(on_it)} element(s) only on it?") != QMessageBox.Yes:
            return
        self.begin_change()
        layout['elements'] = [e for e in gs.elements(layout) if e not in on_it]
        pages = [p for p in gs.pages_of(layout) if p != page]
        layout['pages'] = pages if len(pages) > 1 else []
        if len(pages) <= 1:
            for element in gs.elements(layout):
                element['page'] = ''
        layout['page'] = pages[0] if len(pages) > 1 else ''
        self._close_undo()
        self.view_page = None
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self.select(None)

    # -- copy and paste ----------------------------------------------------------
    def copy_gui(self):
        if self.layout is not None:
            _CLIPBOARD['layout'] = json.dumps(self.layout)
            self.status.setText('GUI copied: Paste GUI on another face to use it there.')

    def _blank_layout(self, brush):
        """A new empty layout, its canvas shaped like the face."""
        frame = gs.face_frame(brush, self.face_key)
        size = gs.canvas_for(frame.width, frame.height) if frame else None
        return self._for_carrier(gs.new_layout(size))

    def _for_carrier(self, layout):
        """*layout* as it goes onto this face: on a model's screen, without
        a terminal bezel of its own (the model has one round the screen)."""
        if self.is_model:
            from engine import gui_models
            gui_models.for_model_screen(layout)
        return layout

    def new_gui(self):
        """Replace this face's GUI with a new blank one, its canvas shaped
        like the face (one undo step)."""
        brush = self._live_brush()
        if brush is None:
            return
        if self.editor is not None and hasattr(self.editor, 'save_state'):
            self.editor.save_state()
        gs.set_layout(brush, self.face_key, self._blank_layout(brush))
        self.view_page = None
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self.select(None)
        self.status.setText('New blank GUI. Undo brings the old one back.')

    def paste_gui(self):
        text = _CLIPBOARD.get('layout')
        brush = self._live_brush()
        if not text or brush is None:
            self.status.setText('Nothing to paste: Copy GUI on a face first.')
            return
        if self.editor is not None and hasattr(self.editor, 'save_state'):
            self.editor.save_state()
        gs.set_layout(brush, self.face_key, self._for_carrier(json.loads(text)))
        self.view_page = None
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self.select(None)

    # -- .fiogui files -------------------------------------------------------------
    def gui_folder(self):
        """``assets/gui`` under the project (made when a GUI is saved)."""
        root = getattr(self.editor, 'root_dir', None) or os.getcwd()
        return os.path.join(root, *gs.GUI_FOLDER.split('/'))

    def save_gui_as(self):
        """Save this face's GUI as a ``.fiogui`` file, to load onto other
        faces and in other maps."""
        if self.layout is None:
            return
        brush = self._live_brush() or {}
        name = ''.join(c if c.isalnum() or c in '-_' else '_'
                       for c in str(gs.carrier_name(brush) or 'gui')).strip('_') or 'gui'
        folder = self.gui_folder()
        path, _filter = QFileDialog.getSaveFileName(
            self, 'Save GUI', os.path.join(folder, name + gs.GUI_FILE_EXTENSION),
            f'Fio GUI (*{gs.GUI_FILE_EXTENSION})')
        if not path:
            return
        if not path.lower().endswith(gs.GUI_FILE_EXTENSION):
            path += gs.GUI_FILE_EXTENSION
        try:
            gs.save_gui_file(self.layout, path)
        except (OSError, ValueError) as exc:
            self.status.setText(f'Could not save the GUI: {exc}')
            return
        self.status.setText(f'GUI saved as {os.path.basename(path)}: Load GUI on any face '
                            f'to use it there.')

    def load_gui(self):
        """Put a ``.fiogui`` file's GUI on this face (one undo step); the
        face holds its own copy, so the map does not need the file."""
        brush = self._live_brush()
        if brush is None:
            return
        folder = self.gui_folder()
        path, _filter = QFileDialog.getOpenFileName(
            self, 'Load GUI', folder if os.path.isdir(folder) else '',
            f'Fio GUI (*{gs.GUI_FILE_EXTENSION})')
        if not path:
            return
        try:
            layout = gs.read_gui_file(path)
        except (OSError, ValueError) as exc:
            self.status.setText(f'Could not load {os.path.basename(path)}: {exc}')
            return
        if self.editor is not None and hasattr(self.editor, 'save_state'):
            self.editor.save_state()
        gs.set_layout(brush, self.face_key, self._for_carrier(layout))
        self.view_page = None
        self._commit(rebuild_list=True)
        self._refresh_pages()
        self.select(None)
        self.status.setText(f'Loaded {os.path.basename(path)}.')

    # -- preview -----------------------------------------------------------------
    def preview_activate(self, hit):
        if hit is None:
            return
        shown = self.view_layout()
        element = gs.elements(shown)[hit[0]]
        if not gs.element_enabled(element, gs.layout_lookup(shown, self.lookup())):
            self.status.setText(f"'{element.get('name')}' is greyed out: pressing it fires nothing.")
            return
        before = gs.current_page(shown)
        fired = gs.press_element(shown, hit[0], hit[1], self.lookup())
        after = gs.current_page(shown)
        if after != before:
            # Preview moves the view, not the page the map starts on.
            if shown is self.layout:
                shown['page'] = before
                gs.touch()
            self.view_page = after
            self._refresh_pages()
        self.canvas.update()
        words = []
        for output, value in fired:
            words.append(f"{output} ('{value}')" if value not in (None, '') else output)
        self.status.setText(('Fires ' + ', '.join(words)) if words else 'Fires nothing.')

    # -- refreshing ----------------------------------------------------------------
    def _refresh_all(self):
        self._refresh_pages()
        self._refresh_list()
        self.select(None)

    def _refresh_list(self):
        self._loading = True
        try:
            self.element_list.clear()
            for element in reversed(gs.elements(self.layout)):
                kind = element.get('type', '?')
                extra = gs.element_output(element)
                text = f"{element.get('name', '')}   [{kind}]"
                if element.get('page'):
                    text += f"  @{element.get('page')}"
                if extra:
                    text += f'  -> {extra}'
                    rows = gs.row_outputs(element)
                    if rows:
                        text += f' (+{len(rows)} row outputs)'
                if gs.is_animated(element):
                    text += '  ~'
                QListWidgetItem(text, self.element_list)
            index = self.selected_row()
            if index is not None:
                self.element_list.setCurrentRow(len(gs.elements(self.layout)) - 1 - index)
        finally:
            self._loading = False

    def _refresh_status(self):
        if self.preview:
            self.status.setText('Preview: hover and press as the player will. '
                                'Buttons show what they fire.')
            return
        layout = self.layout
        if layout is None:
            self.status.setText('This face has no GUI.')
            return
        cw, ch = gs.canvas_size(layout)
        element = self.selected_element()
        if element is None:
            self.status.setText(f'Canvas {cw} x {ch}. Click an element to edit it, '
                                'or add one with +.')
        else:
            x, y, w, h = gs.element_rect(element)
            self.status.setText(f"{element.get('name')}: {int(x)}, {int(y)}  "
                                f"{int(w)} x {int(h)}   Arrows nudge (Shift: a grid step), "
                                "Delete removes, Ctrl+D duplicates.")

    # -- the properties panel ------------------------------------------------------
    def _sync_rect_fields(self):
        fields = getattr(self, '_rect_fields', None)
        element = self.selected_element()
        if not fields or element is None:
            return
        self._loading = True
        try:
            for spin, value in zip(fields, gs.element_rect(element)):
                spin.setValue(value)
        finally:
            self._loading = False

    def _build_properties(self):
        panel = QWidget()
        box = QVBoxLayout(panel)
        box.setContentsMargins(4, 4, 4, 4)
        self._text_field = None
        self._rect_fields = None
        self._loading = True
        try:
            element = self.selected_element()
            if element is None:
                self._screen_properties(box)
            else:
                self._element_properties(box, element)
        finally:
            self._loading = False
        box.addStretch(1)
        self.props_area.setWidget(panel)


    def _text_edit(self, value, on_change, multiline=False):
        if multiline:
            field = QPlainTextEdit(str(value))
            field.setFixedHeight(64)
            field.textChanged.connect(lambda: on_change(field.toPlainText()))
        else:
            field = QLineEdit(str(value))
            field.textChanged.connect(on_change)
        return field

    def _spin(self, value, low, high, on_change, decimals=0, step=1.0):
        spin = QDoubleSpinBox()
        spin.setDecimals(decimals)
        spin.setRange(low, high)
        spin.setSingleStep(step)
        spin.setValue(float(value))
        spin.valueChanged.connect(on_change)
        return spin

    def _colour(self, value, on_change):
        button = ColourButton(value)
        button.changed.connect(on_change)
        return button

    def _combo(self, options, value, on_change, editable=False):
        combo = QComboBox()
        combo.setEditable(editable)
        combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        combo.setMinimumContentsLength(6)
        combo.addItems(list(options))
        index = combo.findText(str(value))
        if index >= 0:
            combo.setCurrentIndex(index)
        elif editable:
            combo.setEditText(str(value))
        if editable:
            combo.editTextChanged.connect(on_change)
        else:
            combo.currentTextChanged.connect(on_change)
        return combo

    def _screen_properties(self, box):
        layout = self.layout
        if layout is None:
            return
        group = QGroupBox('Screen')
        form = QFormLayout(group)
        cw, ch = gs.canvas_size(layout)

        def set_size(axis, value):
            size = list(gs.canvas_size(layout))
            size[axis] = int(value)
            self.set_field('size', size, element='screen')

        form.addRow('Width', self._spin(cw, 16, 4096, lambda v: set_size(0, v)))
        form.addRow('Height', self._spin(ch, 16, 4096, lambda v: set_size(1, v)))
        fit = QPushButton('Match the face\'s shape')
        fit.clicked.connect(self._match_face)
        form.addRow('', fit)
        form.addRow('Style', self._combo(
            ('modern', 'terminal'), gs.style_of(layout),
            lambda v: self.set_field('style', v, element='screen', rebuild=True)))
        terminal = gs.is_terminal(layout)
        if terminal:
            form.addRow('Phosphor', self._combo(
                tuple(gs.PHOSPHORS), gs.phosphor_name(layout),
                lambda v: self.set_field('phosphor', v, element='screen')))
            form.addRow('Columns', self._spin(
                layout.get('columns', gs.DEFAULT_COLUMNS), 8, 200,
                lambda v: self.set_field('columns', int(v), element='screen')))
            from engine import decal_text
            form.addRow('Font', self._combo(
                decal_text.font_names(), layout.get('terminal_font', '') or gs.TERMINAL_FONT,
                lambda v: self.set_field('terminal_font', v, element='screen')))
            bezel = QCheckBox('Vintage bezel round the glass')
            bezel.setChecked(bool(layout.get('bezel', True)))
            bezel.toggled.connect(lambda on: self.set_field('bezel', bool(on), element='screen'))
            form.addRow('', bezel)
            form.addRow('Bezel colour', self._colour(
                layout.get('bezel_colour', gs.DEFAULT_BEZEL_COLOUR),
                lambda v: self.set_field('bezel_colour', v, element='screen')))
        pages = gs.pages_of(layout)
        if pages:
            form.addRow('Start page', self._combo(
                pages, gs.current_page(layout),
                lambda v: self.set_field('page', v, element='screen')))
        if terminal:
            note = QLabel('Terminal: one phosphor colour; an element\'s colour sets '
                          'only how bright it is. Columns set the text size.')
            note.setWordWrap(True)
            _dim(note)
            form.addRow(note)
            form.addRow('Background image', self._combo(
                self._texture_choices(), layout.get('background', ''),
                lambda v: self.set_field('background', v.strip(), element='screen'),
                editable=True))
            box.addWidget(group)
            self._screen_extras(box, layout)
            return
        form.addRow('Background', self._colour(
            layout.get('background_colour', gs.DEFAULT_BACKGROUND),
            lambda v: self.set_field('background_colour', v, element='screen')))
        form.addRow('Background image', self._combo(
            self._texture_choices(), layout.get('background', ''),
            lambda v: self.set_field('background', v.strip(), element='screen'), editable=True))
        form.addRow('Border', self._colour(
            layout.get('border', [90, 160, 210]),
            lambda v: self.set_field('border', v, element='screen')))
        form.addRow('Border width', self._spin(
            layout.get('border_width', 0), 0, 64,
            lambda v: self.set_field('border_width', int(v), element='screen')))
        form.addRow('Rotation', self._combo(
            ('0', '90', '180', '270'), str(int(gs._number(layout.get('rotation', 0), 0))),
            lambda v: self.set_field('rotation', int(v), element='screen')))
        box.addWidget(group)
        self._screen_extras(box, layout)

    def _screen_extras(self, box, layout):
        group = QGroupBox('Use')
        form = QFormLayout(group)
        cursor = QCheckBox('Show a cursor while aimed at')
        cursor.setChecked(bool(layout.get('cursor', True)))
        cursor.toggled.connect(lambda on: self.set_field('cursor', bool(on), element='screen'))
        form.addRow('', cursor)
        box.addWidget(group)

        params = QGroupBox('Parameters: {param.name} in any text')
        pform = QVBoxLayout(params)
        note = QLabel('One per line, name=value. Copy this GUI to other faces '
                      'and give each its own values.')
        note.setWordWrap(True)
        pform.addWidget(note)
        text = '\n'.join(f'{k}={v}' for k, v in gs.params_of(layout).items())
        field = QPlainTextEdit(text)
        field.setFixedHeight(90)

        def set_params():
            held = {}
            for line in field.toPlainText().splitlines():
                key, sep, value = line.partition('=')
                if sep and key.strip():
                    held[key.strip()] = value.strip()
            self.set_field('params', held, element='screen')

        field.textChanged.connect(set_params)
        pform.addWidget(field)
        box.addWidget(params)

        io = QGroupBox('I/O')
        iform = QVBoxLayout(io)
        outputs = [name for name, _ in gs.brush_outputs(self._live_brush() or {})]
        label = QLabel('Outputs: ' + (', '.join(outputs) if outputs else
                                     '(add a button or a list; paint the face with tools/gui)'))
        label.setWordWrap(True)
        iform.addWidget(label)
        inputs = QLabel('Inputs: ' + ', '.join(name for name, *_ in gs.GUI_INPUTS))
        inputs.setWordWrap(True)
        iform.addWidget(inputs)
        box.addWidget(io)

    def _match_face(self):
        brush = self._live_brush()
        frame = gs.face_frame(brush, self.face_key, self.layout) if brush else None
        if frame is None:
            return
        cw, ch = gs.canvas_size(self.layout)
        self.set_field('size', gs.canvas_for(frame.width, frame.height, max(cw, ch)),
                       element='screen', rebuild=True)

    def _texture_choices(self):
        choices = ['']
        brush = self._live_brush() or {}
        if not isinstance(brush, dict):
            return choices
        try:
            from engine import brush_faces
            for name in brush_faces.face_textures(brush):
                if name not in choices and not gs.is_gui_texture(name):
                    choices.append(name)
        except Exception:
            pass
        return choices

    def _element_properties(self, box, element):
        kind = element.get('type')
        group = QGroupBox(f'{kind.title()}')
        form = QFormLayout(group)
        form.addRow('Name', self._text_edit(
            element.get('name', ''), lambda v: self.set_field('name', v.strip())))
        self._rect_fields = []
        rows = []
        for pair in ((0, 1), (2, 3)):
            holder = QWidget()
            row_box = QHBoxLayout(holder)
            row_box.setContentsMargins(0, 0, 0, 0)
            for i in pair:
                value = gs.element_rect(element)[i]
                spin = self._spin(value, -4096 if i < 2 else 1, 8192,
                                  lambda v, i=i: self._rect_edited(i, v))
                spin.setFixedWidth(56)
                spin.setButtonSymbols(QSpinBox.NoButtons)
                row_box.addWidget(spin)
                self._rect_fields.append(spin)
            row_box.addStretch(1)
            rows.append(holder)
        form.addRow('X  Y', rows[0])
        form.addRow('W  H', rows[1])
        layout = self.layout
        terminal = gs.is_terminal(layout)
        pages = gs.pages_of(layout)
        if pages:
            every = '(every page)'
            form.addRow('Page', self._combo(
                [every] + pages, element.get('page', '') or every,
                lambda v: self.set_field('page', '' if v == every else v, rebuild=True)))

        if kind in ('text', 'button'):
            self._text_field = self._text_edit(
                element.get('text', ''), lambda v: self.set_field('text', v), multiline=True)
            form.addRow('Text', self._text_field)
        if kind == 'list':
            items = QPlainTextEdit('\n'.join(str(i) for i in element.get('items') or ()))
            items.setFixedHeight(90)
            items.textChanged.connect(
                lambda: self.set_field('items', [line for line in items.toPlainText().splitlines()]))
            form.addRow('Rows', items)
            form.addRow('Selected row', self._spin(
                element.get('selected', -1), -1, 999,
                lambda v: self.set_field('selected', int(v))))
            per_row = QCheckBox('Output per row')
            per_row.setToolTip('Each row also fires an output of its own, as well as '
                               f'{gs.list_output(element.get("name", ""))}, so each row '
                               'can be wired to do something different.')
            per_row.setChecked(bool(element.get('row_outputs')))
            # Rebuild once the toggle has returned: the rebuild deletes this box.
            per_row.toggled.connect(lambda on: (
                self.set_field('row_outputs', bool(on)),
                QTimer.singleShot(0, self._build_properties)))
            form.addRow('', per_row)
        if kind == 'flapboard':
            from engine import splitflap
            board = QPlainTextEdit(str(element.get('text', '')).replace('|', '\n'))
            board.setFixedHeight(110)
            board.setToolTip('One line a row. In play, SetGuiText "<name>,<text>" changes it '
                             '(rows split by |): every cell turns round its drum to its '
                             'new letter. Shows: ' + splitflap.DRUM.strip())
            board.textChanged.connect(
                lambda: self.set_field('text', '|'.join(board.toPlainText().splitlines())))
            form.addRow('Board text', board)
            form.addRow('Rows', self._spin(element.get('rows', splitflap.DEFAULT_ROWS), 1, 32,
                                           lambda v: self.set_field('rows', int(v))))
            form.addRow('Columns', self._spin(element.get('cols', splitflap.DEFAULT_COLUMNS), 1, 96,
                                              lambda v: self.set_field('cols', int(v))))
            form.addRow('Align', self._combo(('left', 'center', 'right'),
                                             element.get('align', 'left'),
                                             lambda v: self.set_field('align', v)))
            form.addRow('Flaps a second', self._spin(
                element.get('flip_rate', splitflap.FLIP_RATE), 2, 60,
                lambda v: self.set_field('flip_rate', float(v)), decimals=1, step=0.5))
            form.addRow('Flaps', self._colour(element.get('flap_colour', splitflap.DEFAULT_FLAP),
                                              lambda v: self.set_field('flap_colour', v)))
            form.addRow('Letters', self._colour(element.get('ink', splitflap.DEFAULT_INK),
                                                lambda v: self.set_field('ink', v)))
            form.addRow('Case', self._colour(element.get('housing', splitflap.DEFAULT_HOUSING),
                                             lambda v: self.set_field('housing', v)))
            clatter = QCheckBox('Clatter as it turns')
            clatter.setChecked(bool(element.get('sound', True)))
            clatter.toggled.connect(lambda on: self.set_field('sound', bool(on)))
            form.addRow('', clatter)
        if terminal and kind in ('text', 'button', 'list'):
            form.addRow('Brightness', self._colour(
                element.get('colour', gs.DEFAULT_TEXT_COLOUR), lambda v: self.set_field('colour', v)))
            if kind in ('text', 'button'):
                form.addRow('Align', self._combo(('left', 'center', 'right'),
                                                 element.get('align', 'left' if kind == 'text' else 'center'),
                                                 lambda v: self.set_field('align', v)))
            checks = (('frame', 'Line box round it'), ('inverse', 'Inverse video (a lit bar)'),
                      ('large', 'Double size')) if kind == 'text' else (
                     (('frame', 'Line box round it'),) if kind == 'list' else ())
            for field, label in checks:
                box_ = QCheckBox(label)
                box_.setChecked(bool(element.get(field)))
                box_.toggled.connect(lambda on, f=field: self.set_field(f, bool(on)))
                form.addRow('', box_)
        if kind == 'button':
            # A keypad key: types its value, clears, or enters the code
            # (the screen's parameter code) -- see gs.BUTTON_ACTIONS.
            plain = '(output only)'
            action = str(element.get('action', '') or '').lower()
            form.addRow('Action', self._combo(
                [plain] + [a for a in gs.BUTTON_ACTIONS if a],
                action if action in gs.BUTTON_ACTIONS and action else plain,
                lambda v: self.set_field('action', '' if v == plain else v, rebuild=True)))
            if action == 'type':
                form.addRow('Value', self._text_edit(
                    element.get('value', ''), lambda v: self.set_field('value', v)))
        if kind == 'button' and pages:
            none = '(stay)'
            form.addRow('Go to page', self._combo(
                [none] + pages, element.get('goto', '') or none,
                lambda v: self.set_field('goto', '' if v == none else v)))
        if kind == 'list':
            hint = QLabel('A row "text => Page" opens that page when chosen.')
            hint.setWordWrap(True)
            _dim(hint)
            form.addRow(hint)
        if terminal and kind != 'image':
            box.addWidget(group)
            self._element_rules(box, element, kind)
            return
        if kind in ('text', 'button', 'list'):
            from engine import decal_text
            form.addRow('Font', self._combo(decal_text.font_names(), element.get('font', 'Fio UI'),
                                            lambda v: self.set_field('font', v)))
            form.addRow('Size', self._spin(element.get('size', 24), 4, 512,
                                           lambda v: self.set_field('size', int(v))))
            form.addRow('Colour', self._colour(element.get('colour', gs.DEFAULT_TEXT_COLOUR),
                                               lambda v: self.set_field('colour', v)))
        if kind == 'text':
            form.addRow('Align', self._combo(('left', 'center', 'right'),
                                             element.get('align', 'center'),
                                             lambda v: self.set_field('align', v)))
            # A strip behind the text (a banner): its colour, or none.
            strip = element.get('fill')
            has_strip = isinstance(strip, (list, tuple)) and len(strip) >= 3
            strip_box = QCheckBox('Strip behind it')
            strip_box.setChecked(has_strip)
            strip_box.toggled.connect(lambda on: self.set_field(
                'fill', [0, 0, 0] if on else None, rebuild=True))
            form.addRow('', strip_box)
            if has_strip:
                form.addRow('Strip', self._colour(list(strip),
                                                  lambda v: self.set_field('fill', v)))
        if kind == 'button':
            form.addRow('Cut corner', self._combo(
                gs.CUT_CORNERS, str(element.get('cut_corner') or 'none'),
                lambda v: self.set_field('cut_corner', v)))
        if kind in ('button', 'list'):
            form.addRow('Fill', self._colour(element.get('fill', gs.DEFAULT_BUTTON_FILL),
                                             lambda v: self.set_field('fill', v)))
            form.addRow('Border', self._colour(element.get('border', gs.DEFAULT_BUTTON_BORDER),
                                               lambda v: self.set_field('border', v)))
        if kind == 'list':
            form.addRow('Selected fill', self._colour(element.get('highlight', gs.DEFAULT_HIGHLIGHT),
                                                      lambda v: self.set_field('highlight', v)))
        if kind == 'image':
            choices = list(gs.SYMBOLS) + self._texture_choices()[1:]
            form.addRow('Image', self._combo(choices, element.get('image', ''),
                                             lambda v: self.set_field('image', v.strip()),
                                             editable=True))
            form.addRow('Colour', self._colour(element.get('tint', [255, 255, 255]),
                                               lambda v: self.set_field('tint', v)))
            form.addRow('Repeat (symbols)', self._spin(element.get('count', 1), 1, 32,
                                                       lambda v: self.set_field('count', int(v))))
        box.addWidget(group)
        self._element_rules(box, element, kind)

    def _element_rules(self, box, element, kind):
        state = QGroupBox('When')
        sform = QFormLayout(state)
        visible = QCheckBox('Visible')
        visible.setChecked(bool(element.get('visible', True)))
        visible.toggled.connect(lambda on: self.set_field('visible', bool(on)))
        sform.addRow('', visible)
        visible_if = self._text_edit(element.get('visible_if', ''),
                                     lambda v: self.set_field('visible_if', v.strip()))
        visible_if.setPlaceholderText('e.g. lift.busy == true')
        sform.addRow('Visible if', visible_if)
        if kind in ('button', 'list'):
            enabled = QCheckBox('Enabled')
            enabled.setChecked(bool(element.get('enabled', True)))
            enabled.toggled.connect(lambda on: self.set_field('enabled', bool(on)))
            sform.addRow('', enabled)
            enabled_if = self._text_edit(element.get('enabled_if', ''),
                                         lambda v: self.set_field('enabled_if', v.strip()))
            enabled_if.setPlaceholderText('e.g. lift.busy == false')
            sform.addRow('Enabled if', enabled_if)
        hint = QLabel('Conditions read LogicState: store.key, !store.key, or '
                      'store.key == value (also != > < >= <=). {store.key} and '
                      '{param.name} in text show values.')
        hint.setWordWrap(True)
        _dim(hint)
        sform.addRow(hint)
        box.addWidget(state)

        anim = QGroupBox('Animation')
        aform = QFormLayout(anim)
        aform.addRow('Animation', self._combo(gs.ANIMATIONS, gs.animation_of(element),
                                              lambda v: self.set_field('animation', v)))
        aform.addRow('Speed', self._spin(element.get('anim_speed', 60.0), 0, 5000,
                                         lambda v: self.set_field('anim_speed', float(v)),
                                         decimals=1))
        note = QLabel('Scroll: GUI pixels a second. Blink: times a second.')
        note.setWordWrap(True)
        _dim(note)
        aform.addRow(note)
        box.addWidget(anim)

        if kind in ('button', 'list'):
            box.addWidget(self._actions_box(element))

    def _rect_edited(self, axis, value):
        element = self.selected_element()
        if element is None or self._loading:
            return
        rect = list(gs.element_rect(element))
        rect[axis] = float(value)
        self.begin_change()
        element['rect'] = rect
        self._commit()

    # -- actions: the element's output and its connections ---------------------------
    def _actions_box(self, element):
        group = QGroupBox('Actions')
        box = QVBoxLayout(group)
        output = gs.element_output(element)
        thing = "Prop" if self.is_model else "brush"
        rows = gs.row_outputs(element)
        if rows:
            fires = QLabel(f"Fires <b>{output}</b> on the {thing} for any row (value: the "
                           "row's text), and each row's own output as well:")
        else:
            fires = QLabel(f'Fires <b>{output}</b> on the {thing}'
                           + (" (value: the row's text)" if element.get('type') == 'list' else ''))
        fires.setWordWrap(True)
        box.addWidget(fires)
        # With an output per row, choose which output's connections to show.
        choices = [output] + [name for _row, name, _text in rows]
        current = getattr(self, '_actions_output', '')
        if current not in choices:
            current = output
        self._actions_output = current
        chooser = None
        if rows:
            chooser = QComboBox()
            chooser.addItem(f'{output}  (any row)', output)
            for _row, name, text in rows:
                chooser.addItem(f'{name}  (row "{text}")', name)
            chooser.setCurrentIndex(choices.index(current))
            box.addWidget(chooser)
        brush = self._live_brush()
        connections = []
        listing = QListWidget()
        listing.setFixedHeight(90)

        def show(name):
            self._actions_output = name
            connections[:] = []
            if brush is not None:
                try:
                    from editor.io_system import get_connections
                    connections.extend(c for c in get_connections(brush)
                                       if c.output_name.lower() == name.lower())
                except Exception:
                    pass
            listing.clear()
            for conn in connections:
                text = f'{conn.target_name}.{conn.input_name}'
                if conn.parameter:
                    text += f' ({conn.parameter})'
                if conn.delay:
                    text += f'  after {conn.delay:g}s'
                QListWidgetItem(text, listing)

        show(current)
        if chooser is not None:
            chooser.currentIndexChanged.connect(lambda i: show(choices[i]))
        self._actions_listing = listing
        box.addWidget(listing)
        buttons = QHBoxLayout()
        add = QPushButton('Add...')
        add.clicked.connect(lambda: self._add_connection(self._actions_output))
        remove = QPushButton('Remove')
        remove.clicked.connect(lambda: self._remove_connection(connections, listing.currentRow()))
        buttons.addWidget(add)
        buttons.addWidget(remove)
        buttons.addStretch(1)
        box.addLayout(buttons)
        if self._live_brush() is not None and not gs.is_gui_texture(
                gs.face_texture(self._live_brush(), self.face_key)):
            warn = QLabel('The model has no tools/gui screen called this any more.'
                          if self.is_model else
                          'Paint this face with tools/gui to show the GUI and use its outputs.')
            warn.setWordWrap(True)
            _warn(warn)
            box.addWidget(warn)
        return group

    def _add_connection(self, output):
        brush = self._live_brush()
        if brush is None or self.editor is None:
            return
        try:
            from editor.io_editor_widget import IOConnectionDialog
            from editor.io_system import add_connection
        except Exception:
            return
        dialog = IOConnectionDialog(self, entity=brush, editor_state=self.editor.state)
        index = dialog.output_combo.findText(output)
        if index >= 0:
            dialog.output_combo.setCurrentIndex(index)
        else:
            dialog.output_combo.setEditText(output)
        if dialog.exec_() == QDialog.Accepted:
            connection = dialog.get_connection() if hasattr(dialog, 'get_connection') else None
            if connection is not None:
                self.editor.save_state()
                add_connection(brush, connection)
                self._commit()
                self._build_properties()

    def _remove_connection(self, connections, row):
        brush = self._live_brush()
        if brush is None or not 0 <= row < len(connections):
            return
        from editor.io_system import remove_connection
        if self.editor is not None:
            self.editor.save_state()
        remove_connection(brush, connections[row])
        self._commit()
        self._build_properties()

    # -- finishing ---------------------------------------------------------------
    def offer_to_fit_brush(self):
        """Ask, if the face is a different shape from the GUI, whether to
        reshape the brush to match. Asked once per shape: No is remembered
        until the GUI or the face changes shape."""
        from PyQt5.QtWidgets import QMessageBox
        brush, layout = self._live_brush(), self.layout
        if self.is_model:
            return          # a model's screen is its own shape (Match the face's shape)
        if brush is None or layout is None or not gs.shape_mismatch(brush, self.face_key, layout):
            return
        frame = gs.face_frame(brush, self.face_key, layout)
        cw, ch = gs.canvas_size(layout)
        asked = (cw, ch, round(frame.width, 3), round(frame.height, 3))
        if asked == getattr(self, '_declined_shape', None):
            return
        fitted = gs.fitted_box(brush, self.face_key, layout)
        if fitted is None:
            QMessageBox.information(
                self, 'GUI shape',
                f'The GUI is {cw} x {ch} but the face is {frame.width:g} x {frame.height:g}, '
                'so the GUI is stretched on it.\n\nOnly a box brush can be reshaped here; '
                'the screen\'s settings (click an empty part of the canvas) > Match the face\'s '
                'shape fits the GUI to the face instead.')
            self._declined_shape = asked
            return
        pos, size = fitted
        new_height = size[int(np.argmax(np.abs(frame.down)))]
        answer = QMessageBox.question(
            self, 'Resize the brush?',
            f'The GUI is {cw} x {ch} but the face is {frame.width:g} x {frame.height:g}, '
            'so the GUI is stretched on it.\n\n'
            f'Resize the brush so the face is {frame.width:g} x {new_height:g}? '
            '(Its width and depth stay the same.)',
            QMessageBox.Yes | QMessageBox.No, QMessageBox.Yes)
        if answer != QMessageBox.Yes:
            self._declined_shape = asked
            return
        self._fit_brush(brush, pos, size)

    def _fit_brush(self, brush, pos, size):
        editor = self.editor
        if editor is not None and hasattr(editor, 'save_state'):
            editor.save_state()
        brush['pos'] = list(pos)
        brush['size'] = list(size)
        try:
            from engine import brush_geometry
            brush_geometry.invalidate_geometry_cache(brush)
        except Exception:
            pass
        state = getattr(editor, 'state', None)
        for name in ('mark_world_changed', 'mark_lighting_dirty'):
            method = getattr(state, name, None)
            if method is not None:
                try:
                    method([brush])
                except Exception as exc:
                    print(f'[GUI Editor] {name}: {exc}')
        self._commit()
        self.status.setText('The brush now has the GUI\'s proportions.')

    def apply(self):
        """Finish editing: the shape check, then close."""
        self.offer_to_fit_brush()
        self._applied = True
        self.close()

    def closeEvent(self, event):
        if not getattr(self, '_applied', False):
            self.offer_to_fit_brush()
        self._applied = False
        self.canvas._timer.stop()
        super().closeEvent(event)


def open_gui_editor(editor, brush, face_key):
    """Open (or raise) the GUI Editor for one face; the window is kept on
    the editor so there is one per face."""
    windows = getattr(editor, '_gui_editors', None)
    if windows is None:
        windows = editor._gui_editors = {}
    key = (gs.carrier_id(brush), face_key)
    window = windows.get(key)
    if window is not None and window.isVisible():
        window.raise_()
        window.activateWindow()
        return window
    window = GuiEditorWindow(editor, brush, face_key, parent=editor)
    windows[key] = window
    window.show()
    return window
