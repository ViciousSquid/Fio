"""The terrain brush bar across the top of the 3D view.

Shown while a terrain sculpt or stamp tool is active (the view's
``terrain_sculpt_active``), hidden otherwise. It edits the view's
:class:`engine.terrain_brush.TerrainBrushSettings` -- the same object the
sculpt and stamp code reads -- and follows changes made elsewhere (the
``[`` / ``]`` shortcuts). Sculpting starts from a terrain's right-click
menu ("Sculpt/Stamp", editor/terrain_brush_actions.py). The sculpt
tool's name ("Raise ▾") is a button: its menu (or the mouse wheel over it)
picks Raise, Lower, Flatten or Smooth. The mode word ("Sculpt" / "Stamp") switches
between sculpting and stamping. In Stamp mode a thumbnail shows the texture
that will be stamped (the Asset Browser's selection; a click shows it). The
"⋯" button at the end holds Clear Sculpt, Clear Texture Paint and the stamp
file's Import / Export (editor/terrain_brush_actions.py), for the terrain
being sculpted.

None of its controls take the keyboard focus: the 3D view keeps it, so the
sculpt shortcuts and camera keys work while the sliders are dragged.
"""

import os

from PyQt5.QtCore import QEvent, QPoint, QPointF, QSize, Qt, QTimer
from PyQt5.QtGui import (
    QColor, QFontMetrics, QIcon, QPainter, QPainterPath, QPen, QPixmap, QRadialGradient,
)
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
#: The sculpt tools the bar's tool menu offers.
SCULPT_MENU = ('raise', 'lower', 'flatten', 'smooth')
TOOL_BUTTON_TIP = "Sculpt tool: Raise, Lower, Flatten or Smooth"
THUMB_PX = 22
#: The bar's clickable words and buttons (the mode, the sculpt tool, the
#: stamp thumbnail, the overflow menu) share one look, hover and press.
LINK_BUTTON = 'QFrame#terrainBrushBar QToolButton[brushLink="true"]'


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
        self.slider.setMinimumWidth(36)
        self.slider.setMaximumWidth(150)
        self.slider.setToolTip(tip)
        self.name.setToolTip(tip)
        self.value = QLabel(self)
        self.value.setObjectName("brushValue")
        self.value.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        # Wide enough for the widest readout, so the bar does not jiggle.
        widest = max((fmt(v) for v in (lo, hi)), key=len)
        bold = self.value.font()
        bold.setBold(True)
        self.value.setMinimumWidth(QFontMetrics(bold).horizontalAdvance(widest) + 2)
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
            QLabel#brushName {{ color: #c8c8c8; }}
            QLabel#brushValue {{ color: {ACCENT}; font-weight: bold; }}
            QFrame#brushSep {{ background: rgba(255, 255, 255, 40); border: none; }}
            {LINK_BUTTON} {{
                color: {ACCENT}; font-weight: bold; background: transparent;
                border: 1px solid transparent; border-radius: 4px;
                padding: 1px 5px; margin: 0px;
            }}
            {LINK_BUTTON}:hover {{
                color: {ACCENT_HOVER}; text-decoration: underline;
                background: rgba(240, 128, 0, 45);
                border-color: rgba(240, 128, 0, 170);
            }}
            {LINK_BUTTON}:pressed, {LINK_BUTTON}:open {{
                color: #ffffff; text-decoration: none;
                background: rgba(240, 128, 0, 110);
                border-color: {ACCENT};
            }}
            {LINK_BUTTON}::menu-indicator {{ image: none; width: 0px; }}
            QToolButton#brushThumb {{ padding: 1px; }}
            QToolButton#brushMore {{ padding: 0px 6px; }}
            QLabel#brushDot {{ color: {ACCENT}; font-weight: bold; }}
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
        layout.setContentsMargins(8, 3, 6, 3)
        layout.setSpacing(9)

        # "Sculpt" / "Stamp" with its glyph: a click switches the mode.
        self.mode_button = self._link_button(QToolButton(self), "brushMode")
        self.mode_button.setToolButtonStyle(Qt.ToolButtonTextBesideIcon)
        self.mode_button.setIconSize(QSize(ICON_PX, ICON_PX))
        self.mode_button.clicked.connect(settings.toggle_stamp)
        self.tool_dot = QLabel("·", self)
        self.tool_dot.setObjectName("brushDot")
        # "Raise ▾": click for Raise / Lower / Flatten / Smooth (sculpt only).
        self.tool_button = self._link_button(_ToolModeButton(self), "brushToolMode")
        self.tool_button.setPopupMode(QToolButton.InstantPopup)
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
        # Stamp mode: the texture a click will stamp.
        self.stamp_thumb = self._link_button(QToolButton(self), "brushThumb")
        self.stamp_thumb.setIconSize(QSize(THUMB_PX, THUMB_PX))
        self.stamp_thumb.clicked.connect(self.show_stamp_texture_picker)
        self._thumb_path = False            # nothing shown yet (None: no texture)
        head = QHBoxLayout()
        head.setSpacing(2)
        head.addWidget(self.mode_button)
        head.addWidget(self.tool_dot)
        head.addWidget(self.tool_button)
        head.addWidget(self.stamp_thumb)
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

        # "⋯": Clear Sculpt, Clear Texture Paint, the stamp file.
        self.more_button = self._link_button(QToolButton(self), "brushMore")
        self.more_button.setText("⋯")
        self.more_button.setToolTip("More terrain brush actions")
        self.more_button.setPopupMode(QToolButton.InstantPopup)
        self.more_menu = QMenu(self.more_button)
        self.clear_sculpt_action = self.more_menu.addAction(
            "Clear Sculpt", lambda: self._run('clear_sculpt'))
        self.clear_paint_action = self.more_menu.addAction(
            "Clear Texture Paint", lambda: self._run('clear_texture_paint'))
        self.more_menu.addSeparator()
        self.import_stamp_action = self.more_menu.addAction(
            "Import Stamp…", lambda: self._run('import_stamp', True))
        self.export_stamp_action = self.more_menu.addAction(
            "Export Stamp…", lambda: self._run('export_stamp', True))
        self.more_menu.aboutToShow.connect(self.refresh_more_menu)
        self.more_button.setMenu(self.more_menu)
        layout.addWidget(self._separator())
        layout.addWidget(self.more_button)

        # The Asset Browser has no selection signal: look at its selection
        # while stamping (cheap; the thumbnail reloads only when it changes).
        self._thumb_timer = QTimer(self)
        self._thumb_timer.setInterval(400)
        self._thumb_timer.timeout.connect(self.refresh_stamp_thumb)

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

    def _link_button(self, button, name):
        button.setObjectName(name)
        button.setProperty("brushLink", True)
        button.setAutoRaise(True)
        button.setCursor(Qt.PointingHandCursor)
        return button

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
        self.mode_button.setText("Stamp" if stamp else "Sculpt")
        self.mode_button.setToolTip("Switch to Sculpt" if stamp else "Switch to Stamp")
        self.tool_button.setText(f"{tb.TOOL_NAMES.get(tool, tool.title())} ▾")
        self.tool_dot.setVisible(not stamp)
        self.tool_button.setVisible(not stamp)
        self.stamp_thumb.setVisible(stamp)
        for mode, action in self.tool_actions.items():
            action.setChecked(mode == tool)
        ratio = self.devicePixelRatioF() if self.isVisible() else \
            self.view.devicePixelRatioF()
        if getattr(self, '_icon_key', None) != (stamp, ratio):
            self._icon_key = (stamp, ratio)
            self.mode_button.setIcon(QIcon(_tool_icon(stamp, ratio=ratio)))
        if stamp and self.isVisible():
            self.refresh_stamp_thumb()
            self._thumb_timer.start()
        else:
            self._thumb_timer.stop()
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

    # -- the stamp texture -------------------------------------------------

    def _asset_browser(self):
        editor = getattr(self.view, 'editor', None)
        return getattr(editor, 'asset_browser', None)

    def stamp_texture_path(self):
        browser = self._asset_browser()
        return browser.get_selected_filepath() if browser is not None else None

    def refresh_stamp_thumb(self):
        """Show the texture a stamp would use (the Asset Browser's choice)."""
        path = self.stamp_texture_path()
        if path == self._thumb_path:
            return
        self._thumb_path = path
        icon = QIcon()
        if path:
            # Loose files and packed (.fiopak) assets alike.
            from engine.asset_qt import load_image
            image = load_image(path)
            if not image.isNull():
                px = int(round(THUMB_PX * self.devicePixelRatioF()))
                image = image.scaled(px, px, Qt.KeepAspectRatioByExpanding,
                                     Qt.SmoothTransformation)
                image = image.copy((image.width() - px) // 2,
                                   (image.height() - px) // 2, px, px)
                pixmap = QPixmap.fromImage(image)
                pixmap.setDevicePixelRatio(self.devicePixelRatioF())
                icon = QIcon(pixmap)
            self.stamp_thumb.setText("")
            self.stamp_thumb.setToolTip(
                f"Stamp texture: {os.path.basename(path)}\n"
                "Click to choose another in the Asset Browser.\n"
                "Shift-click a stamp in the view to select it, then drag it "
                "or nudge it with the arrow keys.")
        else:
            self.stamp_thumb.setText("?")
            self.stamp_thumb.setToolTip(
                "No stamp texture: click, then pick a texture in the Asset Browser")
        self.stamp_thumb.setIcon(icon)
        self.stamp_thumb.setToolButtonStyle(
            Qt.ToolButtonIconOnly if path else Qt.ToolButtonTextOnly)
        if self.isVisible():
            self.place()

    def show_stamp_texture_picker(self):
        """Stamp textures are picked in the Asset Browser: bring up its
        Textures tab."""
        editor = getattr(self.view, 'editor', None)
        dock = getattr(editor, 'asset_browser_dock', None)
        if dock is not None:
            dock.show()
            dock.raise_()
        browser = self._asset_browser()
        tab = getattr(browser, 'tab_textures', None)
        if tab is not None:
            browser.tabs.setCurrentWidget(tab)
        if editor is not None and getattr(editor, 'show_toast', None) and \
                not self.stamp_texture_path():
            editor.show_toast("Pick a texture in the Asset Browser to stamp it")

    # -- the overflow menu -------------------------------------------------

    def _terrain(self):
        """The terrain being sculpted: the edited (selected) one."""
        return getattr(getattr(self.view, 'editor', None), 'terrain', None)

    def _run(self, name, dialog=False):
        """Run :mod:`editor.terrain_brush_actions` *name* on the terrain."""
        from editor import terrain_brush_actions
        editor = getattr(self.view, 'editor', None)
        terrain = self._terrain()
        if terrain is not None:
            args = (editor, terrain, self.window()) if dialog else (editor, terrain)
            getattr(terrain_brush_actions, name)(*args)
        self.refresh_more_menu()

    def refresh_more_menu(self):
        """Enable what applies to the terrain being sculpted."""
        terrain = self._terrain()
        points = len(getattr(terrain, 'sculpt_offsets', ()) or ())
        self.clear_sculpt_action.setEnabled(points > 0)
        self.clear_sculpt_action.setText(
            f"Clear Sculpt ({points:,} points)" if points
            else "Clear Sculpt (no sculpt deformations)")
        self.clear_paint_action.setEnabled(
            bool(getattr(terrain, 'texture_paint_maps', None)))
        self.import_stamp_action.setEnabled(terrain is not None)
        self.export_stamp_action.setEnabled(terrain is not None)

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

    def hideEvent(self, event):
        self._thumb_timer.stop()
        super().hideEvent(event)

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
