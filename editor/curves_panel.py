"""The Curves panel: create and edit curves (engine/patch_geometry.py).

Opened by the Curves button on the tool strip. Like the Terrain Editor it
lies over the Properties pane (MainWindow._show_overlay) and its top-left
button floats it in a window of its own; it is modeless, and there is only
ever one.

Its sections follow GtkRadiant's Patch Inspector: the control grid (its size,
a section of two rows or columns added or removed at a time, a Row and Column
to choose a control point by and that point's X, Y and Z), the shapes a curve
can be made as (with a brush selected, the shape fills the brush and replaces
it -- Radiant's Patch_BrushToMesh), and the curve's settings: subdivisions
per section, Collision, Invert.

Every change is one undo step. The panel holds no copy of a curve: it reads
the primary selection whenever it is asked to show it.
"""

from __future__ import annotations

import math

from PyQt5.QtCore import QRectF, QSize, Qt, QTimer
from PyQt5.QtGui import QIcon, QPainter, QPainterPath, QPen, QPixmap
from PyQt5.QtWidgets import (QCheckBox, QComboBox, QDoubleSpinBox, QFrame,
                             QGridLayout, QGroupBox, QHBoxLayout, QLabel,
                             QPushButton, QScrollArea, QSizePolicy, QSlider,
                             QSpinBox, QVBoxLayout, QWidget)

from engine import patch_geometry, patch_tools
from engine.asset_qt import load_icon

#: The shapes the panel offers; the Curve menu has all of Radiant's
#: (engine/patch_tools.SHAPES).
SHAPE_ORDER = ('cylinder', 'bevel', 'mesh')

#: What the panel and a brush's right-click menu call each shape.
#: A Bevel is Radiant's: a quarter turn across the box, from one edge to
#: the opposite one, its corner control point in the box's +X/+Z corner
#: (rotate or invert it to suit) -- the way to round off a room's corner.
SHAPE_LABELS = {'cylinder': "Cylinder", 'bevel': "Bevel", 'mesh': "Mesh",
                'arch': "Arch"}

def shape_icon(kind, size=64):
    """A white line drawing of *kind* ('cylinder', 'bevel', 'arch' or
    'mesh') on a clear
    ground, in the tool strip's white-on-black manner."""
    pix = QPixmap(size, size)
    pix.fill(Qt.transparent)
    p = QPainter(pix)
    p.setRenderHint(QPainter.Antialiasing)
    pen = QPen(Qt.white, size / 22.0)
    pen.setCapStyle(Qt.RoundCap)
    pen.setJoinStyle(Qt.RoundJoin)
    p.setPen(pen)
    s = float(size)
    if kind == 'cylinder':
        left, right, w = s * 0.22, s * 0.78, s * 0.56
        top, bottom, eh = s * 0.14, s * 0.70, s * 0.18
        p.drawEllipse(QRectF(left, top, w, eh))
        p.drawLine(int(left), int(top + eh / 2), int(left), int(bottom + eh / 2))
        p.drawLine(int(right), int(top + eh / 2), int(right), int(bottom + eh / 2))
        p.drawArc(QRectF(left, bottom, w, eh), 180 * 16, 180 * 16)
        faint = QPen(pen)
        faint.setStyle(Qt.DotLine)
        p.setPen(faint)
        p.drawArc(QRectF(left, bottom, w, eh), 0, 180 * 16)
    elif kind == 'mesh':
        # A flat grid of control points, seen from above at a slant.
        corners = [(s * 0.30, s * 0.20), (s * 0.90, s * 0.20),
                   (s * 0.70, s * 0.80), (s * 0.10, s * 0.80)]

        def at(u, v):
            (ax, ay), (bx, by), (cx, cy), (dx, dy) = corners
            top = (ax + (bx - ax) * u, ay + (by - ay) * u)
            bottom = (dx + (cx - dx) * u, dy + (cy - dy) * u)
            return (top[0] + (bottom[0] - top[0]) * v, top[1] + (bottom[1] - top[1]) * v)
        thin = QPen(pen)
        thin.setWidthF(size / 40.0)
        p.setPen(thin)
        for k in range(3):
            t = k / 2.0
            a, b = at(t, 0.0), at(t, 1.0)
            p.drawLine(int(a[0]), int(a[1]), int(b[0]), int(b[1]))
            a, b = at(0.0, t), at(1.0, t)
            p.drawLine(int(a[0]), int(a[1]), int(b[0]), int(b[1]))
        p.setPen(Qt.NoPen)
        p.setBrush(Qt.white)
        r = size / 18.0
        for i in range(3):
            for j in range(3):
                x, y = at(i / 2.0, j / 2.0)
                p.drawEllipse(QRectF(x - r, y - r, 2 * r, 2 * r))
    elif kind in ('bevel', 'curved_wall'):
        # Radiant's Bevel from above: one surface (a single line, no
        # thickness) bent from one edge of the box to the other toward the
        # corner its middle control point sits in; the control points and
        # the lines between them as the Mesh icon draws them.
        a, c, b = (s * 0.14, s * 0.20), (s * 0.80, s * 0.20), (s * 0.80, s * 0.86)
        faint = QPen(pen)
        faint.setWidthF(size / 40.0)
        faint.setStyle(Qt.DotLine)
        p.setPen(faint)
        p.drawLine(int(a[0]), int(a[1]), int(c[0]), int(c[1]))
        p.drawLine(int(c[0]), int(c[1]), int(b[0]), int(b[1]))
        p.setPen(pen)
        path = QPainterPath()
        path.moveTo(*a)
        path.quadTo(c[0], c[1], b[0], b[1])
        p.drawPath(path)
        p.setPen(Qt.NoPen)
        p.setBrush(Qt.white)
        r = size / 18.0
        for x, y in (a, c, b):
            p.drawEllipse(QRectF(x - r, y - r, 2 * r, 2 * r))
    else:
        # A round arch on two legs, seen a little from the side.
        outer = QPainterPath()
        outer.moveTo(s * 0.12, s * 0.88)
        outer.lineTo(s * 0.12, s * 0.48)
        outer.arcTo(QRectF(s * 0.12, s * 0.12, s * 0.76, s * 0.72), 180, -180)
        outer.lineTo(s * 0.88, s * 0.88)
        inner = QPainterPath()
        inner.moveTo(s * 0.30, s * 0.88)
        inner.lineTo(s * 0.30, s * 0.50)
        inner.arcTo(QRectF(s * 0.30, s * 0.31, s * 0.40, s * 0.38), 180, -180)
        inner.lineTo(s * 0.70, s * 0.88)
        p.drawPath(outer)
        p.drawPath(inner)
        p.drawLine(int(s * 0.12), int(s * 0.88), int(s * 0.30), int(s * 0.88))
        p.drawLine(int(s * 0.70), int(s * 0.88), int(s * 0.88), int(s * 0.88))
    p.end()
    return QIcon(pix)


COLLISION_NOTE = ("Collision uses a rough triangle mesh of the surface "
                  "(4 subdivisions a section): an arch's opening stays "
                  "open. See it with the showcollision console command.")

_STYLE = """
    QWidget#CurvesPanel { background-color: #2b2b2b; color: #f0f0f0; }
    QSpinBox, QDoubleSpinBox, QComboBox {
        padding: 2px 4px; background-color: #444; color: #f0f0f0;
        border: 1px solid #666; }
    QGroupBox { font-weight: bold; border: 2px solid #555; border-radius: 6px;
                margin-top: 18px; padding-top: 14px; }
    QGroupBox::title { subcontrol-origin: margin; subcontrol-position: top left;
                       left: 10px; top: 2px; padding: 0 8px;
                       background-color: #2d3d3b; color: #00A2E8; }
    QPushButton { padding: 4px 10px; min-width: 0px; background-color: #555;
                  color: #f0f0f0; border: 1px solid #666; border-radius: 4px; }
    QPushButton:hover { background-color: #00A2E8; }
    QPushButton:pressed { background-color: #0080b8; }
    QPushButton:disabled { color: #888; background-color: #3a3a3a; }
    QLabel { color: #f0f0f0; border: none; }
    QLabel#CurvesHint { color: #aaaaaa; }
"""


class CurvesPanel(QWidget):
    """The Curves panel. *editor* is the MainWindow."""

    def __init__(self, editor, parent=None):
        super().__init__(parent)
        self.editor = editor
        self.setObjectName("CurvesPanel")
        self.setStyleSheet(_STYLE)
        self._updating = False
        self._shown = None          # what the controls show, to skip repeats
        self._build()
        self.refresh()
        # Follows what changes the curve outside the panel (a Vertex-mode
        # drag, undo, another selection) while it is on screen: one tuple
        # compared four times a second, nothing read when nothing changed.
        self._follow = QTimer(self)
        self._follow.setInterval(250)
        self._follow.timeout.connect(self.refresh)

    # -- building ----------------------------------------------------------

    def _build(self):
        outer = QVBoxLayout(self)
        outer.setSpacing(6)
        outer.setContentsMargins(8, 8, 8, 8)

        top = QHBoxLayout()
        self.float_btn = QPushButton()
        self.float_btn.setFixedSize(30, 30)
        self.float_btn.setCursor(Qt.PointingHandCursor)
        self.float_btn.clicked.connect(self.toggle_floating)
        top.addWidget(self.float_btn)
        title = QLabel("Curves")
        font = title.font()
        font.setBold(True)
        font.setPointSizeF(max(font.pointSizeF(), 9.0) * 1.25)
        title.setFont(font)
        top.addWidget(title)
        top.addStretch()
        close_btn = QPushButton("Close")
        close_btn.clicked.connect(self.request_close)
        top.addWidget(close_btn)
        outer.addLayout(top)
        self.sync_float_button()

        self.hint = QLabel()
        self.hint.setObjectName("CurvesHint")
        self.hint.setWordWrap(True)
        outer.addWidget(self.hint)

        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        body = QWidget()
        body.setObjectName("CurvesPanel")
        layout = QVBoxLayout(body)
        layout.setContentsMargins(0, 0, 4, 0)
        scroll.setWidget(body)
        outer.addWidget(scroll, 1)

        def button(text, tip, slot):
            btn = QPushButton(text)
            btn.setToolTip(tip)
            # The panel is as narrow as the Properties pane: buttons share
            # their row evenly rather than asking for their text's width.
            btn.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Fixed)
            btn.clicked.connect(lambda _c=False: slot())
            return btn

        # -- Type: the shapes a new curve is made as -------------------------
        shapes = QGroupBox("Type")
        shape_grid = QGridLayout(shapes)
        self.shape_buttons = {}
        tip = ("With a brush selected, the shape fills it and replaces it "
               "(Radiant's Curve menu); otherwise it goes ahead of the camera.\n"
               "The Curve menu has the other shapes: cones, bevels, end caps...")
        for i, kind in enumerate(SHAPE_ORDER):
            label = SHAPE_LABELS.get(kind) or patch_tools.SHAPES[kind][0]
            text = ("Mesh\nA flat grid of control points (3 x 3; right-click "
                    "it to add rows and columns)" if kind == 'mesh'
                    else label + "\n" + tip)
            btn = button("", text, lambda k=kind: self.editor.create_curve(k))
            btn.setIcon(shape_icon(kind))
            btn.setIconSize(QSize(44, 44))
            btn.setFixedHeight(56)
            btn.setAccessibleName(label)
            shape_grid.addWidget(btn, 0, i)
            self.shape_buttons[kind] = btn
        layout.addWidget(shapes)

        # -- Bend -----------------------------------------------------------
        bend = QGroupBox("Bend")
        bend_grid = QGridLayout(bend)
        bend_note = QLabel("Right-click a curve and choose Bend (or press B): "
                           "the 3D view shows the steps. Enter moves on and "
                           "keeps the bend; Esc puts the curve back.")
        bend_note.setObjectName("CurvesHint")
        bend_note.setWordWrap(True)
        bend_grid.addWidget(bend_note, 0, 0, 1, 4)
        bend_grid.addWidget(QLabel("1. Axis:"), 1, 0)
        self.bend_axis = QComboBox()
        self.bend_axis.currentIndexChanged.connect(self._bend_axis_chosen)
        bend_grid.addWidget(self.bend_axis, 1, 1, 1, 3)
        bend_grid.addWidget(QLabel("2. Pivot:"), 2, 0)
        self.bend_pivot = QComboBox()
        self.bend_pivot.currentIndexChanged.connect(
            lambda i: self._set_bend(pivot=max(i, 0)))
        bend_grid.addWidget(self.bend_pivot, 2, 1, 1, 3)
        bend_grid.addWidget(QLabel("3. Side:"), 3, 0)
        self.bend_side = QComboBox()
        self.bend_side.addItems(["After the axis", "Before the axis"])
        self.bend_side.currentIndexChanged.connect(
            lambda i: self._set_bend(upper=(i == 0)))
        bend_grid.addWidget(self.bend_side, 3, 1, 1, 3)
        bend_grid.addWidget(QLabel("4. Turn about:"), 4, 0)
        self.bend_about = QComboBox()
        for label, vec in (("Y (Top view)", (0.0, 1.0, 0.0)),
                           ("Z (Front view)", (0.0, 0.0, 1.0)),
                           ("X (Side view)", (1.0, 0.0, 0.0))):
            self.bend_about.addItem(label, vec)
        self.bend_about.currentIndexChanged.connect(
            lambda _i: self._set_bend(about=self.bend_about.currentData()))
        bend_grid.addWidget(self.bend_about, 4, 1, 1, 3)
        bend_grid.addWidget(QLabel("Angle:"), 5, 0)
        self.bend_slider = QSlider(Qt.Horizontal)
        self.bend_slider.setRange(-180, 180)
        self.bend_slider.valueChanged.connect(
            lambda v: None if self._updating else self.bend_angle.setValue(float(v)))
        bend_grid.addWidget(self.bend_slider, 5, 1, 1, 2)
        self.bend_angle = QDoubleSpinBox()
        self.bend_angle.setRange(-360.0, 360.0)
        self.bend_angle.setDecimals(1)
        self.bend_angle.setSingleStep(15.0)
        self.bend_angle.setSuffix("\u00b0")
        self.bend_angle.valueChanged.connect(lambda v: self._set_bend(angle=v))
        bend_grid.addWidget(self.bend_angle, 5, 3)
        self.bend_apply = button("Apply (Enter)", "Keep the bend",
                                 lambda: self.editor.end_bend(apply=True))
        self.bend_cancel = button("Cancel (Esc)", "Put the curve back",
                                  lambda: self.editor.end_bend(apply=False))
        bend_grid.addWidget(self.bend_apply, 6, 0, 1, 2)
        bend_grid.addWidget(self.bend_cancel, 6, 2, 1, 2)
        self.bend_controls = (self.bend_axis, self.bend_pivot, self.bend_side,
                              self.bend_about, self.bend_slider, self.bend_angle,
                              self.bend_apply, self.bend_cancel)
        self.bend_box = bend
        layout.addWidget(bend)

        # -- Control Points -------------------------------------------------
        points = QGroupBox("Control Points")
        grid = QGridLayout(points)
        grid.addWidget(QLabel("Grid Size:"), 0, 0)
        self.size_label = QLabel("-")
        grid.addWidget(self.size_label, 0, 1, 1, 3)

        grid.addWidget(QLabel("Row:"), 1, 0)
        self.row_combo = QComboBox()
        grid.addWidget(self.row_combo, 1, 1)
        grid.addWidget(QLabel("Column:"), 1, 2)
        self.col_combo = QComboBox()
        grid.addWidget(self.col_combo, 1, 3)
        self.row_combo.currentIndexChanged.connect(self._point_chosen)
        self.col_combo.currentIndexChanged.connect(self._point_chosen)

        self.coord_spins = []
        coords = QHBoxLayout()
        for axis in 'XYZ':
            coords.addWidget(QLabel(axis + ":"))
            spin = QDoubleSpinBox()
            spin.setRange(-patch_geometry.brush_geometry.MAX_BRUSH_EXTENT,
                          patch_geometry.brush_geometry.MAX_BRUSH_EXTENT)
            spin.setDecimals(1)
            spin.setSingleStep(8.0)
            # One undo step per value entered or step taken, not per key.
            spin.setKeyboardTracking(False)
            spin.setMinimumWidth(60)
            spin.valueChanged.connect(self._coord_edited)
            self.coord_spins.append(spin)
            coords.addWidget(spin, 1)
        grid.addLayout(coords, 2, 0, 1, 4)

        self.vertex_btn = button("Edit Points in Views (Vertex mode)",
                                 "Drag the control points in the 2D and 3D views (3)",
                                 self.enter_vertex_mode)
        grid.addWidget(self.vertex_btn, 3, 0, 1, 4)
        self.points_box = points
        layout.addWidget(points)

        # -- Patch Settings -------------------------------------------------
        settings = QGroupBox("Patch Settings")
        form = QGridLayout(settings)
        self.sub_spins = []
        for row, label in enumerate(("Horizontal:", "Vertical:")):
            form.addWidget(QLabel(label), row, 0)
            spin = QSpinBox()
            spin.setRange(patch_geometry.MIN_SUBDIVISIONS, patch_geometry.MAX_SUBDIVISIONS)
            spin.setKeyboardTracking(False)
            spin.setToolTip("Subdivisions of each section, fixed (no LOD)")
            spin.valueChanged.connect(self._subdivisions_edited)
            form.addWidget(spin, row, 1)
            self.sub_spins.append(spin)
        self.collision_check = QCheckBox("Collision")
        self.collision_check.setToolTip(COLLISION_NOTE)
        self.collision_check.toggled.connect(self._collision_toggled)
        form.addWidget(self.collision_check, 2, 0)
        self.cap_texture_check = QCheckBox("Cap Texture (flat)")
        self.cap_texture_check.setToolTip("Lay the texture flat across the surface, "
                                          "as on a cap (Ctrl+Shift+N)")
        self.cap_texture_check.toggled.connect(self._cap_texture_toggled)
        form.addWidget(self.cap_texture_check, 2, 1)
        note = QLabel(COLLISION_NOTE)
        note.setObjectName("CurvesHint")
        note.setWordWrap(True)
        form.addWidget(note, 3, 0, 1, 2)
        self.settings_box = settings
        layout.addWidget(settings)

        # -- Operations -----------------------------------------------------
        ops = QGroupBox("Operations")
        ops_grid = QGridLayout(ops)
        self.thicken_btn = button("Thicken... (Ctrl+T)", "Give the curve a thickness: a "
                                  "copy behind it and seams along its open edges",
                                  self.editor.thicken_selected_curve)
        self.transpose_btn = button("Transpose (Ctrl+Shift+M)", "Rows become columns",
                                    self.editor.transpose_selected_curves)
        ops_grid.addWidget(self.thicken_btn, 0, 0)
        ops_grid.addWidget(self.transpose_btn, 0, 1)
        self.redisperse_combo = QComboBox()
        for mode, label in (('rows', 'Rows'), ('columns', 'Columns'),
                            ('intermediate_rows', 'Rows (Intermediate)'),
                            ('intermediate_columns', 'Columns (Intermediate)')):
            self.redisperse_combo.addItem(label, mode)
        ops_grid.addWidget(button("Redisperse", "Space the control points evenly "
                                  "(Rows: Ctrl+E)",
                                  lambda: self.editor.redisperse_selected_curves(
                                      self.redisperse_combo.currentData())), 1, 0)
        ops_grid.addWidget(self.redisperse_combo, 1, 1)
        self.ops_box = ops
        layout.addWidget(ops)

        layout.addStretch()
        for combo in body.findChildren(QComboBox):
            combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            combo.setMinimumContentsLength(3)
            combo.setMinimumWidth(48)
            combo.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Fixed)
        for spin in body.findChildren(QSpinBox) + body.findChildren(QDoubleSpinBox):
            spin.setMinimumWidth(60)
            spin.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Fixed)
        for box in body.findChildren(QGroupBox):
            box_layout = box.layout()
            if isinstance(box_layout, QGridLayout):
                for col in range(box_layout.columnCount()):
                    box_layout.setColumnStretch(col, 1)
        self.show_bend()

    # -- what is shown -----------------------------------------------------

    def curve(self):
        """The curve the panel edits: the primary selection, if a curve."""
        primary = self.editor.primary_selection()
        return primary if patch_geometry.is_curve(primary) else None

    def point_index(self):
        """The chosen control point, row-major, or None."""
        curve = self.curve()
        if curve is None:
            return None
        width = int(curve['patch']['width'])
        row, col = self.row_combo.currentIndex(), self.col_combo.currentIndex()
        if row < 0 or col < 0:
            return None
        return row * width + col

    def hot_points(self):
        """``[(curve, index)]``: the point the views highlight."""
        index = self.point_index()
        return [] if index is None else [(self.curve(), index)]

    def _state_key(self, curve):
        if curve is None:
            return None
        return (id(curve), curve.get('_geo_epoch'), tuple(curve.get('pos') or ()),
                self._component_pick(curve))

    def _component_pick(self, curve):
        """The control point picked in the views (Vertex mode), or None."""
        controller = getattr(self.editor, 'components', None)
        controller = getattr(controller, 'selection', None) if controller is not None else None
        if not controller:
            return None
        for ref in controller:
            if ref.brush is curve and ref.indices:
                return ref.indices[0]
        return None

    def refresh(self):
        """Show the selected curve (cheap when nothing changed)."""
        curve = self.curve()
        key = self._state_key(curve)
        if key == self._shown:
            return
        self._shown = key
        self.editor.check_bend()
        self._updating = True
        try:
            enabled = curve is not None
            for box in (self.points_box, self.settings_box, self.ops_box):
                box.setEnabled(enabled)
            if not enabled:
                self.hint.setText("Select a curve to edit it, or create one below. "
                                  "Select a brush first to make the shape fill it.")
                self.size_label.setText("-")
                self.row_combo.clear()
                self.col_combo.clear()
                for spin in self.coord_spins:
                    spin.setValue(0.0)
                return
            patch = curve['patch']
            w, h = int(patch['width']), int(patch['height'])
            name = curve.get('name') or patch.get('preset') or 'curve'
            self.hint.setText(f"Editing {name}.")
            self.size_label.setText(f"{w} columns \u00d7 {h} rows  "
                                    f"({(w - 1) // 2} \u00d7 {(h - 1) // 2} sections)")
            row, col = self.row_combo.currentIndex(), self.col_combo.currentIndex()
            picked = self._component_pick(curve)
            if picked is not None:
                row, col = divmod(picked, w)
            if self.row_combo.count() != h:
                self.row_combo.clear()
                self.row_combo.addItems([str(i) for i in range(h)])
            if self.col_combo.count() != w:
                self.col_combo.clear()
                self.col_combo.addItems([str(i) for i in range(w)])
            self.row_combo.setCurrentIndex(min(max(row, 0), h - 1))
            self.col_combo.setCurrentIndex(min(max(col, 0), w - 1))
            self._show_point(curve)
            sub = patch_geometry.subdivisions(patch)
            self.sub_spins[0].setValue(sub[0])
            self.sub_spins[1].setValue(sub[1])
            self.collision_check.setChecked(bool(patch.get('solid')))
            self.cap_texture_check.setChecked(bool(patch.get('cap_texture')))
        finally:
            self._updating = False

    def _show_point(self, curve):
        index = self.point_index()
        if index is None:
            return
        point = patch_geometry.world_points(curve).reshape(-1, 3)[index]
        was = self._updating
        self._updating = True
        for spin, value in zip(self.coord_spins, point):
            spin.setValue(float(value))
        self._updating = was

    def _point_chosen(self, _index):
        if self._updating:
            return
        curve = self.curve()
        if curve is None:
            return
        self._show_point(curve)
        index = self.point_index()
        # In Vertex mode the views' selection follows, so a drag moves it.
        controller = self.editor.components
        from editor import component_edit
        if controller.mode == component_edit.MODE_VERTEX and index is not None:
            refs = component_edit.components(curve, component_edit.MODE_VERTEX)
            if index < len(refs):
                controller.set_selection([refs[index]])
        self._shown = self._state_key(curve)
        self.editor.update_views()

    # -- edits: each one undo step -----------------------------------------

    def _edit(self, change, refused="That change would leave no curve"):
        curve = self.curve()
        if curve is None:
            return False
        return self.editor.edit_curve(curve, change, refused)

    def _coord_edited(self, _value):
        if self._updating:
            return
        index = self.point_index()
        if index is None:
            return
        point = [spin.value() for spin in self.coord_spins]
        self._edit(lambda c: patch_geometry.set_point(c, index, point))

    def _subdivisions_edited(self, _value):
        if self._updating:
            return
        values = [spin.value() for spin in self.sub_spins]
        self._edit(lambda c: patch_geometry.set_subdivisions(c, values))

    def _collision_toggled(self, checked):
        if self._updating:
            return
        self._edit(lambda c: patch_geometry.set_solid(c, checked))

    def _cap_texture_toggled(self, checked):
        if self._updating:
            return

        def change(curve):
            patch = dict(curve['patch'])
            patch['cap_texture'] = bool(checked)
            curve['patch'] = patch
            return True
        self._edit(change)

    # -- Bend --------------------------------------------------------------

    def show_bend(self):
        """Show Bend mode's state: its steps enabled only while it is on."""
        bend = self.editor.bend_settings()
        active = bend is not None
        # The steps are shown only while a bend is in progress (it is
        # started from a curve's right-click menu or with B).
        self.bend_box.setVisible(active)
        if not active:
            return
        was = self._updating
        self._updating = True
        try:
            self.bend_axis.clear()
            for line, index in bend['axes']:
                self.bend_axis.addItem(f"{line.title()} {index}")
            self.bend_axis.setCurrentIndex(bend['axis'])
            self._fill_pivots(bend)
            self.bend_side.setCurrentIndex(0 if bend['upper'] else 1)
            for i in range(self.bend_about.count()):
                if tuple(self.bend_about.itemData(i)) == tuple(bend['about']):
                    self.bend_about.setCurrentIndex(i)
            self.bend_angle.setValue(bend['angle'])
            self.bend_slider.setValue(int(round(bend['angle'])))
        finally:
            self._updating = was

    def _fill_pivots(self, bend):
        h, w = bend['original'].shape[:2]
        line, _index = bend['axes'][bend['axis']]
        count = w if line == 'row' else h
        self.bend_pivot.clear()
        self.bend_pivot.addItems([f"Point {i}" for i in range(count)])
        self.bend_pivot.setCurrentIndex(min(bend['pivot'], count - 1))

    def _bend_axis_chosen(self, index):
        if self._updating or index < 0:
            return
        bend = self.editor.bend_settings()
        if bend is None:
            return
        self._set_bend(axis=index, pivot=0)
        was = self._updating
        self._updating = True
        self._fill_pivots(self.editor.bend_settings())
        self._updating = was

    def _set_bend(self, **settings):
        if self._updating or not self.editor.bend_active():
            return
        if 'angle' in settings:
            was = self._updating
            self._updating = True
            self.bend_slider.setValue(int(round(settings['angle'])))
            self._updating = was
        self.editor.set_bend(**settings)

    def enter_vertex_mode(self):
        from editor import component_edit
        self.editor.set_component_mode(component_edit.MODE_VERTEX)
        self._point_chosen(0)

    # -- docking -----------------------------------------------------------

    def toggle_floating(self):
        """Pop out into a floating window, or dock again."""
        self.editor.set_curves_panel_floating(not self.isWindow())

    def sync_float_button(self):
        floating = self.isWindow()
        self.float_btn.setIcon(load_icon(
            "assets/ui/controls/restore.svg" if floating
            else "assets/ui/controls/maximize.svg"))
        self.float_btn.setToolTip(
            "Dock the Curves panel back in the Properties pane" if floating
            else "Open the Curves panel in a floating window")

    def request_close(self):
        self.editor.close_curves_panel()

    def closeEvent(self, event):
        """The floating window's close box docks the panel again."""
        if self.isWindow() and getattr(self.editor, 'curves_panel', None) is self:
            event.ignore()
            self.editor.set_curves_panel_floating(False)
            return
        super().closeEvent(event)

    def showEvent(self, event):
        super().showEvent(event)
        self._shown = None
        self.refresh()
        self._follow.start()

    def hideEvent(self, event):
        self._follow.stop()
        super().hideEvent(event)
