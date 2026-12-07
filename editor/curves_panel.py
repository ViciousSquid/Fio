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

from PyQt5.QtCore import Qt, QTimer
from PyQt5.QtWidgets import (QApplication, QCheckBox, QComboBox, QDoubleSpinBox,
                             QGridLayout, QGroupBox, QHBoxLayout, QLabel,
                             QPushButton, QSpinBox, QVBoxLayout, QWidget)

from engine import patch_geometry
from engine.asset_qt import load_icon

#: The shapes, in the order the panel offers them: (preset, label, tip).
SHAPES = (
    ('cylinder', 'Cylinder', 'An open tube, upright. Collision on.'),
    ('arch', 'Arch', 'The underside of a round arch on two legs, facing into '
                     'its opening. Collision off (its hull would fill the opening).'),
    ('curved_wall', 'Curved Wall', 'A wall bent through a quarter circle. '
                                   'Collision off.'),
    ('dome', 'Dome', 'A half sphere. Collision on.'),
)

COLLISION_NOTE = ("Collision uses the curve's convex hull: right for a "
                  "cylinder or a dome, but a concave curve (an arch, a "
                  "curved wall) would collide as if filled in.")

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
        layout = QVBoxLayout(self)
        layout.setSpacing(6)
        layout.setContentsMargins(8, 8, 8, 8)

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
        layout.addLayout(top)
        self.sync_float_button()

        self.hint = QLabel()
        self.hint.setObjectName("CurvesHint")
        self.hint.setWordWrap(True)
        layout.addWidget(self.hint)

        # -- Control Points -------------------------------------------------
        points = QGroupBox("Control Points")
        grid = QGridLayout(points)
        grid.addWidget(QLabel("Grid Size:"), 0, 0)
        self.size_label = QLabel("-")
        grid.addWidget(self.size_label, 0, 1, 1, 3)
        self.add_row_btn = QPushButton("Add Row")
        self.add_col_btn = QPushButton("Add Column")
        self.remove_row_btn = QPushButton("Remove Row")
        self.remove_col_btn = QPushButton("Remove Column")
        for btn, rows, cols, tip in (
                (self.add_row_btn, 1, 0, "Add a section: two more rows of control points"),
                (self.add_col_btn, 0, 1, "Add a section: two more columns of control points"),
                (self.remove_row_btn, -1, 0, "Remove the last section's two rows"),
                (self.remove_col_btn, 0, -1, "Remove the last section's two columns")):
            btn.setToolTip(tip)
            btn.clicked.connect(lambda _c=False, r=rows, c=cols: self.resize_grid(r, c))
        grid.addWidget(self.add_row_btn, 1, 0, 1, 2)
        grid.addWidget(self.add_col_btn, 1, 2, 1, 2)
        grid.addWidget(self.remove_row_btn, 2, 0, 1, 2)
        grid.addWidget(self.remove_col_btn, 2, 2, 1, 2)

        grid.addWidget(QLabel("Row:"), 3, 0)
        self.row_combo = QComboBox()
        grid.addWidget(self.row_combo, 3, 1)
        grid.addWidget(QLabel("Column:"), 3, 2)
        self.col_combo = QComboBox()
        grid.addWidget(self.col_combo, 3, 3)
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
            spin.valueChanged.connect(self._coord_edited)
            self.coord_spins.append(spin)
            coords.addWidget(spin, 1)
        grid.addLayout(coords, 4, 0, 1, 4)
        self.vertex_btn = QPushButton("Edit Points in Views (Vertex mode)")
        self.vertex_btn.setToolTip("Drag the control points in the 2D and 3D views (3)")
        self.vertex_btn.clicked.connect(self.enter_vertex_mode)
        grid.addWidget(self.vertex_btn, 5, 0, 1, 4)
        self.points_box = points
        layout.addWidget(points)

        # -- Create Shape ---------------------------------------------------
        shapes = QGroupBox("Create Shape")
        shape_grid = QGridLayout(shapes)
        self.shape_buttons = {}
        for i, (preset, label, tip) in enumerate(SHAPES):
            btn = QPushButton(label)
            btn.setMinimumHeight(36)
            btn.setToolTip(tip + "\nWith a brush selected, the shape fills it "
                                 "and replaces it.")
            btn.clicked.connect(lambda _c=False, p=preset: self.create(p))
            shape_grid.addWidget(btn, i // 2, i % 2)
            self.shape_buttons[preset] = btn
        layout.addWidget(shapes)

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
        form.addWidget(self.collision_check, 2, 0, 1, 2)
        self.invert_btn = QPushButton("Invert (Ctrl+I)")
        self.invert_btn.setToolTip("Show the curve's other side")
        self.invert_btn.clicked.connect(self.invert)
        form.addWidget(self.invert_btn, 3, 0, 1, 2)
        note = QLabel(COLLISION_NOTE)
        note.setObjectName("CurvesHint")
        note.setWordWrap(True)
        form.addWidget(note, 4, 0, 1, 2)
        self.settings_box = settings
        layout.addWidget(settings)
        layout.addStretch()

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
        self._updating = True
        try:
            enabled = curve is not None
            for box in (self.points_box, self.settings_box):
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
            self.size_label.setText(f"{h} × {w}  ({(h - 1) // 2} × "
                                    f"{(w - 1) // 2} sections)")
            self.add_row_btn.setEnabled(h + 2 <= patch_geometry.MAX_POINTS)
            self.add_col_btn.setEnabled(w + 2 <= patch_geometry.MAX_POINTS)
            self.remove_row_btn.setEnabled(h - 2 >= patch_geometry.MIN_POINTS)
            self.remove_col_btn.setEnabled(w - 2 >= patch_geometry.MIN_POINTS)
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

    def resize_grid(self, rows, cols):
        def change(curve):
            patch = patch_geometry.resize_grid(curve['patch'], rows=rows, cols=cols)
            return patch is not None and patch_geometry.set_grid(curve, patch)
        self._edit(change, "A curve's grid is 3 to 31 points each way")

    def _subdivisions_edited(self, _value):
        if self._updating:
            return
        values = [spin.value() for spin in self.sub_spins]
        self._edit(lambda c: patch_geometry.set_subdivisions(c, values))

    def _collision_toggled(self, checked):
        if self._updating:
            return
        self._edit(lambda c: patch_geometry.set_solid(c, checked))

    def invert(self):
        self.editor.invert_selected_curves()

    def create(self, preset):
        self.editor.create_curve(preset)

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
