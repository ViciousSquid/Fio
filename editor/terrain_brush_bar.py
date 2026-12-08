"""The terrain brush bar across the top of the 3D view.

Shown while a terrain sculpt or stamp tool is active (the view's
``terrain_sculpt_active``), hidden otherwise. It edits the view's
:class:`engine.terrain_brush.TerrainBrushSettings` -- the same object the
sculpt and stamp code reads -- and follows changes made elsewhere (the
``[`` / ``]`` shortcuts, the Terrain Editor's tool buttons). The sculpt
tool's name ("Raise ▾") is a button: its menu (or the mouse wheel over it)
picks Raise, Lower or Flatten, as the Terrain Editor's buttons do.

None of its controls take the keyboard focus: the 3D view keeps it, so the
sculpt shortcuts and camera keys work while the sliders are dragged.
"""

from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt
from PyQt5.QtGui import QColor, QPainter, QPainterPath, QPen, QPixmap, QRadialGradient
from PyQt5.QtWidgets import (
    QActionGroup, QFrame, QHBoxLayout, QLabel, QMenu, QSlider, QToolButton, QWidget,
)

from engine import terrain_brush as tb

ACCENT = "#F08000"
ACCENT_HOVER = "#FFB24D"
#: Room kept free at each end of the view's top edge for its own readouts
#: (the FPS box at the top right, the "Sprites" tag at the top left).
SIDE_RESERVE = 112
TOP_MARGIN = 6
#: Below the FPS box, when the view is too narrow to fit the bar beside it.
LOW_TOP = 30

ICON_PX = 18
#: The sculpt tools the bar's tool menu offers (the Terrain Editor's buttons).
SCULPT_MENU = ('raise', 'lower', 'flatten')
TOOL_BUTTON_TIP = "Sculpt tool: Raise, Lower or Flatten"


def _tool_icon(stamp, px=ICON_PX, ratio=1.0):
    """A small mountain (sculpt) or soft disc (stamp) glyph."""
    size = int(round(px * ratio))
    pixmap = QPixmap(size, size)
    pixmap.fill(Qt.transparent)
    pixmap.setDevicePixelRatio(ratio)
    p = QPainter(pixmap)
    p.setRenderHint(QPainter.Antialiasing)
    accent = QColor(ACCENT)
    if stamp:
        c = px / 2.0
        grad = QRadialGradient(QPointF(c, c), c - 1)
        grad.setColorAt(0.0, accent)
        grad.setColorAt(0.55, accent)
        faded = QColor(accent)
        faded.setAlpha(0)
        grad.setColorAt(1.0, faded)
        p.setPen(Qt.NoPen)
        p.setBrush(grad)
        p.drawEllipse(QPointF(c, c), c - 1, c - 1)
        p.setPen(QPen(QColor(255, 255, 255, 170), 1.2))
        p.setBrush(Qt.NoBrush)
        p.drawEllipse(QPointF(c, c), c - 1.5, c - 1.5)
    else:
        path = QPainterPath()
        path.moveTo(1, px - 3)
        path.lineTo(px * 0.38, px * 0.25)
        path.lineTo(px * 0.56, px * 0.52)
        path.lineTo(px * 0.70, px * 0.36)
        path.lineTo(px - 1, px - 3)
        path.closeSubpath()
        p.setPen(QPen(accent.lighter(130), 1.2))
        p.setBrush(accent)
        p.drawPath(path)
    p.end()
    return pixmap


class _BrushSlider(QWidget):
    """``Label [=====o---] value`` for one brush setting."""

    def __init__(self, label, lo, hi, fmt, tip, parent=None):
        super().__init__(parent)
        self._fmt = fmt
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(6)
        self.name = QLabel(label, self)
        self.name.setObjectName("brushName")
        self.slider = QSlider(Qt.Horizontal, self)
        self.slider.setRange(lo, hi)
        self.slider.setFocusPolicy(Qt.NoFocus)
        self.slider.setMinimumWidth(70)
        self.slider.setMaximumWidth(150)
        self.slider.setToolTip(tip)
        self.name.setToolTip(tip)
        self.value = QLabel(self)
        self.value.setObjectName("brushValue")
        self.value.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        # Wide enough for the widest readout, so the bar does not jiggle.
        widest = max((fmt(v) for v in (lo, hi)), key=len)
        self.value.setMinimumWidth(
            self.value.fontMetrics().horizontalAdvance(widest + "0") + 2)
        layout.addWidget(self.name)
        layout.addWidget(self.slider, 1)
        layout.addWidget(self.value)
        self.slider.valueChanged.connect(self._show)
        for w in (self, self.name, self.value):
            w.setFocusPolicy(Qt.NoFocus)

    def _show(self, value):
        self.value.setText(self._fmt(value))

    def set_value(self, value):
        """Show *value* without emitting (it came from the settings)."""
        value = int(round(value))
        if self.slider.value() != value:
            self.slider.blockSignals(True)
            self.slider.setValue(value)
            self.slider.blockSignals(False)
        self._show(self.slider.value())


class _ToolModeButton(QToolButton):
    """The sculpt tool's name with a menu; the wheel over it steps through
    the tools."""

    def __init__(self, bar):
        super().__init__(bar)
        self._bar = bar

    def wheelEvent(self, event):
        dy = event.angleDelta().y()
        if dy:
            self._bar.step_sculpt_tool(1 if dy < 0 else -1)
        event.accept()


class TerrainBrushBar(QFrame):
    """The slim translucent strip of brush controls at the top of the view."""

    def __init__(self, view, settings):
        super().__init__(view)
        self.view = view
        self.settings = settings
        self.setObjectName("terrainBrushBar")
        self.setFocusPolicy(Qt.NoFocus)
        self.setCursor(Qt.ArrowCursor)
        self.setAttribute(Qt.WA_StyledBackground, True)
        # Presses on the bar must never reach the view under it (a press on
        # the view sculpts).
        self.setAttribute(Qt.WA_NoMousePropagation, True)
        self.setStyleSheet(f"""
            QFrame#terrainBrushBar {{
                background-color: rgba(18, 20, 26, 205);
                border: 1px solid rgba(255, 255, 255, 38);
                border-radius: 6px;
            }}
            QFrame#terrainBrushBar QLabel {{
                background: transparent; border: none; color: #d8d8d8;
            }}
            QLabel#brushTool {{ color: {ACCENT}; font-weight: bold; }}
            QLabel#brushName {{ color: #c8c8c8; }}
            QLabel#brushValue {{ color: {ACCENT}; font-weight: bold; }}
            QFrame#brushSep {{ background: rgba(255, 255, 255, 40); border: none; }}
            QToolButton#brushToolMode {{
                color: {ACCENT}; font-weight: bold; background: transparent;
                border: 1px solid transparent; border-radius: 4px;
                padding: 1px 5px; margin: 0px;
            }}
            QToolButton#brushToolMode:hover {{
                color: {ACCENT_HOVER}; text-decoration: underline;
                background: rgba(240, 128, 0, 45);
                border-color: rgba(240, 128, 0, 170);
            }}
            QToolButton#brushToolMode:pressed, QToolButton#brushToolMode:open {{
                color: #ffffff; text-decoration: none;
                background: rgba(240, 128, 0, 110);
                border-color: {ACCENT};
            }}
            QToolButton#brushToolMode::menu-indicator {{ image: none; width: 0px; }}
            QFrame#terrainBrushBar QSlider {{ background: transparent; min-height: 16px; }}
            QFrame#terrainBrushBar QSlider::groove:horizontal {{
                height: 4px; border-radius: 2px;
                background: rgba(255, 255, 255, 50);
            }}
            QFrame#terrainBrushBar QSlider::sub-page:horizontal {{
                height: 4px; border-radius: 2px; background: #b86400;
            }}
            QFrame#terrainBrushBar QSlider::handle:horizontal {{
                width: 12px; height: 12px; margin: -4px 0; border-radius: 6px;
                background: #f0f0f0; border: 1px solid {ACCENT};
            }}
            QFrame#terrainBrushBar QSlider::handle:horizontal:hover {{
                background: {ACCENT};
            }}
        """)

        layout = QHBoxLayout(self)
        layout.setContentsMargins(10, 4, 12, 4)
        layout.setSpacing(12)

        self.tool_icon = QLabel(self)
        self.tool_icon.setFixedSize(ICON_PX, ICON_PX)
        self.tool_label = QLabel(self)
        self.tool_label.setObjectName("brushTool")
        # "Raise ▾": click for Raise / Lower / Flatten (sculpt only).
        self.tool_button = _ToolModeButton(self)
        self.tool_button.setObjectName("brushToolMode")
        self.tool_button.setPopupMode(QToolButton.InstantPopup)
        self.tool_button.setAutoRaise(True)
        self.tool_button.setCursor(Qt.PointingHandCursor)
        self.tool_button.setToolTip(TOOL_BUTTON_TIP)
        self.tool_menu = QMenu(self.tool_button)
        group = QActionGroup(self.tool_menu)
        group.setExclusive(True)
        self.tool_actions = {}
        for mode in SCULPT_MENU:
            action = self.tool_menu.addAction(tb.TOOL_NAMES[mode])
            action.setCheckable(True)
            action.setActionGroup(group)
            action.triggered.connect(lambda _c=False, m=mode: settings.set_tool(m))
            self.tool_actions[mode] = action
        self.tool_button.setMenu(self.tool_menu)
        head = QHBoxLayout()
        head.setSpacing(4)
        head.addWidget(self.tool_icon)
        head.addSpacing(2)
        head.addWidget(self.tool_label)
        head.addWidget(self.tool_button)
        layout.addLayout(head)
        layout.addWidget(self._separator())

        lo, hi = tb.SIZE_RANGE
        self.size_slider = _BrushSlider(
            "Size", lo, hi, lambda v: str(int(v)),
            "Brush diameter in world units  ( [ / ] )", self)
        self.size_slider.slider.setSingleStep(4)
        self.size_slider.slider.setPageStep(32)
        lo, hi = tb.STRENGTH_RANGE
        self.strength_slider = _BrushSlider(
            "Intensity", lo, hi, lambda v: str(int(v)),
            "Sculpt strength  ( Shift+[ / Shift+] )", self)
        self.opacity_slider = _BrushSlider(
            "Intensity", 0, 100, lambda v: f"{int(v)}%",
            "Stamp opacity  ( Shift+[ / Shift+] )", self)
        self.feather_slider = _BrushSlider(
            "Feather", 0, 100, lambda v: f"{int(v)}%",
            "Softness of the stamp edge", self)
        for w in (self.size_slider, self.strength_slider,
                  self.opacity_slider, self.feather_slider):
            layout.addWidget(w, 1)

        self.size_slider.slider.valueChanged.connect(settings.set_size)
        self.strength_slider.slider.valueChanged.connect(settings.set_strength)
        self.opacity_slider.slider.valueChanged.connect(
            lambda v: settings.set_opacity(v / 100.0))
        self.feather_slider.slider.valueChanged.connect(
            lambda v: settings.set_feather(v / 100.0))
        for w in self.findChildren(QWidget):
            w.setFocusPolicy(Qt.NoFocus)

        settings.changed.connect(self.sync_from_settings)
        view.installEventFilter(self)
        self.sync_from_settings()
        self.hide()

    def _separator(self):
        sep = QFrame(self)
        sep.setObjectName("brushSep")
        sep.setFixedSize(1, 16)
        return sep

    # -- the settings ------------------------------------------------------

    def tool_text(self):
        tool = self.settings.tool
        if tool == 'stamp':
            return "Stamp"
        return f"Sculpt · {tb.TOOL_NAMES.get(tool, tool.title())}"

    def step_sculpt_tool(self, step):
        """The next (*step* 1) or previous (-1) sculpt tool, wrapping."""
        tool = self.settings.tool
        if tool not in SCULPT_MENU:
            return
        index = (SCULPT_MENU.index(tool) + step) % len(SCULPT_MENU)
        self.settings.set_tool(SCULPT_MENU[index])

    def sync_from_settings(self):
        s = self.settings
        stamp = s.is_stamp
        tool = s.tool
        self.tool_label.setText("Stamp" if stamp else "Sculpt ·")
        self.tool_button.setText(f"{tb.TOOL_NAMES.get(tool, tool.title())} ▾")
        self.tool_button.setVisible(not stamp)
        for mode, action in self.tool_actions.items():
            action.setChecked(mode == tool)
        ratio = self.devicePixelRatioF() if self.isVisible() else \
            self.view.devicePixelRatioF()
        self.tool_icon.setPixmap(_tool_icon(stamp, ratio=ratio))
        self.size_slider.set_value(s.size)
        self.strength_slider.set_value(s.strength)
        self.opacity_slider.set_value(s.opacity * 100.0)
        self.feather_slider.set_value(s.feather * 100.0)
        # Sculpting has a strength; stamping an opacity and a soft edge.
        self.strength_slider.setVisible(not stamp)
        self.opacity_slider.setVisible(stamp)
        self.feather_slider.setVisible(stamp)
        if self.isVisible():
            self.place()

    # -- placement ---------------------------------------------------------

    def place(self):
        """Centre the bar at the top of the view, clear of its readouts."""
        view_w = self.view.width()
        hint = self.sizeHint()
        free = view_w - 2 * SIDE_RESERVE
        if hint.width() <= free:
            width, top = hint.width(), TOP_MARGIN
        else:
            # Too narrow beside the FPS box: run the width of the view,
            # under it, letting the sliders shrink.
            width, top = max(self.minimumSizeHint().width(),
                             min(hint.width(), view_w - 2 * TOP_MARGIN)), LOW_TOP
        self.setGeometry((view_w - width) // 2, top, width, hint.height())
        self.raise_()

    def showEvent(self, event):
        super().showEvent(event)
        self.sync_from_settings()
        self.place()

    def eventFilter(self, obj, event):
        if obj is self.view and event.type() == QEvent.Resize and self.isVisible():
            self.place()
        return False

    def enterEvent(self, event):
        # No brush circle under the bar: the mouse is on the controls.
        view = self.view
        if getattr(view, 'terrain_sculpt_active', False):
            view._terrain_brush_mouse_pos = QPoint(-1, -1)
            view._terrain_brush_hit = None
            view.update()
        super().enterEvent(event)

    def mousePressEvent(self, event):
        event.accept()

    def mouseReleaseEvent(self, event):
        event.accept()

    def mouseMoveEvent(self, event):
        event.accept()

    def wheelEvent(self, event):
        event.accept()
