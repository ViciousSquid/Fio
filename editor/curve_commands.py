"""The editor's curve commands: MainWindow's half of the Curves tool.

Every command here is one undo step: the new grids are worked out first
(engine/patch_tools.py, which changes nothing), and only a command that can
be done takes a checkpoint, so a refused one leaves no empty step behind.

The commands follow GtkRadiant's Curve menu and keys where Fio has the key
free (Help > Keys):

* B -- Bend mode, a pipe bender: drag the green handle of the circle in a
  2D view and the curve wraps round it (Enter keeps it, Esc puts it back);
* Shift+C -- Cap;
* Ctrl+T -- Thicken, with only curves selected (Select Touching otherwise);
* Ctrl+I -- Invert, with only curves selected (Select Inside otherwise);
* Ctrl+Shift+M -- Matrix > Transpose; Ctrl+E -- Redisperse Rows;
* Ctrl+Shift+N -- Cap texture (flat projection) on or off;
* Ctrl+keypad + / Ctrl+Shift+keypad + -- Insert (2) Rows / Columns;
  with - they delete the last two.
"""

from __future__ import annotations

import math
import uuid

import numpy as np
from PyQt5.QtCore import QEvent, QObject, Qt
from PyQt5.QtWidgets import (QApplication, QCheckBox, QDialog, QDialogButtonBox,
                             QDoubleSpinBox, QFormLayout, QInputDialog, QWidget)

from engine import brush_placement, patch_geometry, patch_tools
from editor import brush_groups

#: The size of a shape made with no brush selected (Radiant makes them from
#: a brush; Fio also puts one ahead of the camera).
DEFAULT_BOX = 128.0

CAP_LABELS = {
    patch_tools.CAP_BEVEL: 'Bevel',
    patch_tools.CAP_ENDCAP: 'End Cap',
    patch_tools.CAP_INVERTED_BEVEL: 'Inverted Bevel',
    patch_tools.CAP_INVERTED_ENDCAP: 'Inverted End Cap',
}


class ThickenDialog(QDialog):
    """Radiant's Thicken dialog: the amount, Seams, and Group the result."""

    def __init__(self, parent=None, amount=8.0):
        super().__init__(parent)
        self.setWindowTitle("Thicken Curve")
        form = QFormLayout(self)
        self.amount = QDoubleSpinBox()
        self.amount.setRange(-1024.0, 1024.0)
        self.amount.setDecimals(1)
        self.amount.setValue(amount)
        self.amount.setToolTip("How far behind the visible side the copy goes "
                               "(negative: in front)")
        form.addRow("Amount:", self.amount)
        self.seams = QCheckBox("Seams")
        self.seams.setChecked(True)
        self.seams.setToolTip("Close the open edges between the curve and its copy")
        form.addRow(self.seams)
        self.group = QCheckBox("Group the result")
        self.group.setChecked(True)
        form.addRow(self.group)
        buttons = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        form.addRow(buttons)


def _signed_axis(vector):
    """*vector* as one of Bend's X, Y, Z axes and its sign: a 2D view's
    axis can point down an axis (``(0, 0, -1)``)."""
    v = [float(c) for c in vector]
    at = max(range(3), key=lambda i: abs(v[i]))
    axis = [0.0, 0.0, 0.0]
    axis[at] = 1.0
    return tuple(axis), (1.0 if v[at] >= 0 else -1.0)


class _BendKeys(QObject):
    """Bend mode's keys from anywhere in the editor (see
    CurveCommands.bend_key_event); installed on the application while a
    bend is in progress."""

    def __init__(self, editor):
        super().__init__(editor)
        self.editor = editor

    def eventFilter(self, obj, event):
        if (event.type() != QEvent.KeyPress or not isinstance(obj, QWidget)
                or not self.editor.bend_active()
                or QApplication.activeModalWidget() is not None
                or not self.editor._owns_window(obj.window())):
            return False
        return bool(self.editor.bend_key_event(event))


class CurveCommands:
    """Mixed into MainWindow."""

    curves_panel = None
    _bend = None
    _bend_drag = None
    _bend_key_filter = None

    # -- the panel ---------------------------------------------------------

    def open_curves_panel(self):
        """Open the Curves panel over the Properties pane, or bring the open
        one forward (there is only ever one)."""
        panel = self.curves_panel
        if panel is not None:
            if panel.isWindow():
                panel.show()
                panel.raise_()
                panel.activateWindow()
            else:
                self.properties_dock.setVisible(True)
                self.properties_dock.raise_()
            return panel
        from editor.curves_panel import CurvesPanel
        panel = CurvesPanel(self)
        # _show_overlay closes any overlay first (whose callback may clear its
        # own reference), so the reference is stored afterwards.
        self._show_overlay(panel, close_callback=self._on_curves_panel_closed)
        self.curves_panel = panel
        self.properties_dock.setVisible(True)
        self.properties_dock.raise_()
        return panel

    def _on_curves_panel_closed(self):
        self.end_bend(apply=True)
        self.curves_panel = None

    def set_curves_panel_floating(self, floating):
        """Move the Curves panel between the Properties pane and a window of
        its own; the same panel either way."""
        panel = self.curves_panel
        floating = bool(floating)
        if panel is None or floating == panel.isWindow():
            return
        if floating:
            if self._current_overlay is panel:
                self._current_overlay = None
                self._overlay_close_callback = None
            size = panel.size()
            # A tool window of the editor's, as the Surface Inspector is: while
            # it has the focus the editor's shortcuts (X, Shift+A...) still
            # work. A window of its own (Qt.Window) took them all away.
            panel.setParent(self, Qt.Tool)
            if self._original_properties_widget is not None and \
                    self._current_overlay is None:
                self.properties_dock.setWidget(self._original_properties_widget)
                self._original_properties_widget = None
            panel.setWindowTitle("Curves")
            panel.resize(max(size.width(), 380), max(size.height(), 640))
            panel.show()
            panel.raise_()
        else:
            self._show_overlay(panel, close_callback=self._on_curves_panel_closed)
            self.curves_panel = panel
            self.properties_dock.setVisible(True)
            self.properties_dock.raise_()
            panel.show()
        panel.sync_float_button()

    def close_curves_panel(self):
        panel = self.curves_panel
        if panel is None:
            return
        if self._current_overlay is panel:
            self._close_current_overlay()
        else:
            self._on_curves_panel_closed()
            panel.hide()
            panel.setParent(None)
            panel.deleteLater()
        self.curves_panel = None

    def curve_hot_points(self):
        """``[(curve, index)]`` the views highlight: the panel's chosen
        point; none in Bend mode (the 2D views draw its circle)."""
        if self._bend is not None:
            return []
        panel = self.curves_panel
        return panel.hot_points() if panel is not None else []

    def _refresh_curves(self):
        panel = self.curves_panel
        if panel is not None:
            panel.refresh()

    # -- selection ---------------------------------------------------------

    def selected_curves(self):
        return [b for b in self._selected_brushes() if patch_geometry.is_curve(b)]

    def _only_curves_selected(self):
        objs = list(self.state.selected_objects)
        return bool(objs) and all(patch_geometry.is_curve(o) for o in objs)

    def _single_curve(self, what):
        curves = self.selected_curves()
        if len(curves) != 1 or len(self.state.selected_objects) != 1:
            self.show_toast(f"{what}: select one curve", is_error=True)
            return None
        return curves[0]

    # -- making curves -----------------------------------------------------

    def _shape_box(self):
        """``(brush, lo, hi)``: the selected plain brush a shape fills and
        replaces (Radiant's Patch_BrushToMesh), or a box ahead of the camera
        (``brush`` None)."""
        objs = list(self.state.selected_objects)
        if len(objs) == 1 and isinstance(objs[0], dict) \
                and not patch_geometry.is_curve(objs[0]):
            brush = objs[0]
            cx, cy, cz, hx, hy, hz = brush_placement.world_box(brush)
            return brush, (cx - hx, cy - hy, cz - hz), (cx + hx, cy + hy, cz + hz)
        try:
            x, y, z = self.placement_position()
        except Exception:
            x, y, z = 0.0, 0.0, 0.0
        half = DEFAULT_BOX * 0.5
        return None, (x - half, y, z - half), (x + half, y + DEFAULT_BOX, z + half)

    def create_curve(self, kind, width=3, height=3):
        """Make a curve of shape *kind* (patch_tools.SHAPES): filling the
        selected brush and replacing it, or ahead of the camera."""
        from engine import brush_faces
        source, lo, hi = self._shape_box()
        if kind == 'mesh' and source is None:
            # A flat mesh made ahead of the camera lies a little above the
            # floor (it lies across its box's top), facing up.
            hi = (hi[0], lo[1] + 16.0, hi[2])
        texture = None
        if source is not None:
            textures = brush_faces.face_textures(source)
            texture = textures[0] if textures else None
        try:
            curve = patch_tools.shape_curve(
                kind, lo, hi, texture=texture or patch_geometry.DEFAULT_TEXTURE,
                width=width, height=height)
        except patch_tools.PatchError as exc:
            self.show_toast(f"Can't make that curve: {exc}", is_error=True)
            return None
        if source is not None:
            for key in ('tint', 'colour', 'name'):
                if key in source:
                    curve[key] = source[key]
        self.save_state()
        if source is not None:
            self.state.brushes.remove(source)
        self._add_brushes([curve])
        label = patch_tools.SHAPES[kind][0]
        self.show_toast(f"{label} made from the brush" if source is not None
                        else f"Added {label}")
        return curve

    def create_simple_patch_mesh(self, width=None, height=None):
        """Radiant's Simple Patch Mesh: a flat grid of *width* x *height*
        control points (asked for when not given) across the top of the
        selected brush, or ahead of the camera."""
        if width is None or height is None:
            sizes = [str(n) for n in range(patch_geometry.MIN_POINTS,
                                           patch_geometry.MAX_POINTS + 1, 2)]
            w, ok = QInputDialog.getItem(self, "Simple Patch Mesh", "Width (columns):",
                                         sizes, 0, False)
            if not ok:
                return None
            h, ok = QInputDialog.getItem(self, "Simple Patch Mesh", "Height (rows):",
                                         sizes, 0, False)
            if not ok:
                return None
            width, height = int(w), int(h)
        return self.create_curve('mesh', width=width, height=height)

    def _add_brushes(self, brushes, select=None):
        for brush in brushes:
            brush.setdefault('id', str(uuid.uuid4()))
            self.state.brushes.append(brush)
        self.set_selected_objects(list(select if select is not None else brushes))
        self.state.mark_world_changed(tuple(brushes))
        self.components.invalidate()
        self.mark_as_modified()
        self.scene_hierarchy.refresh_list()
        self._refresh_curves()
        self.update_views()

    # -- editing curves ----------------------------------------------------

    def edit_curve(self, curve, change, refused="That change would leave no curve"):
        """Apply *change* (``change(curve) -> bool``) as one undo step;
        refused (and no step) when it returns False."""
        return self.edit_curves([curve], change, refused)

    def edit_curves(self, curves, change, refused="That change would leave no curve"):
        curves = [c for c in curves if patch_geometry.is_curve(c)]
        if not curves:
            return False
        self.save_state()
        changed = []
        for curve in curves:
            keep = {k: curve[k] for k in ('pos', 'size', 'geometry', patch_geometry.KEY)
                    if k in curve}
            if change(curve):
                changed.append(curve)
            else:
                curve.update(keep)
        if not changed:
            self.state.discard_last_checkpoint()
            if refused:
                self.show_toast(refused, is_error=True)
            return False
        self._curves_changed(changed)
        return True

    def _curves_changed(self, curves):
        for curve in curves:
            patch_geometry.brush_geometry.invalidate_geometry_cache(curve)
        self.state.mark_world_changed(tuple(curves))
        self.components.invalidate()
        self.mark_as_modified()
        self._refresh_curves()
        self.update_views()

    def _edit_grids(self, transform, refused, curves=None, swap_subdivisions=False):
        """Replace each selected curve's grid with ``transform(world_grid)``
        (*swap_subdivisions* for Transpose, whose rows become columns)."""
        curves = self.selected_curves() if curves is None else curves
        if not curves:
            self.show_toast("Select a curve first", is_error=True)
            return False

        def change(curve):
            patch = dict(curve[patch_geometry.KEY])
            try:
                points = transform(patch_geometry.world_points(curve))
            except patch_tools.PatchError as exc:
                self.show_toast(str(exc), is_error=True)
                return False
            sub = list(patch_geometry.subdivisions(patch))
            if swap_subdivisions:
                sub.reverse()
            patch.update(patch_geometry.make_patch(
                points - curve['pos'], preset=patch.get('preset', ''),
                solid=patch.get('solid', False), subdivisions=sub,
                inverted=patch.get('inverted', False),
                cap_texture=patch.get('cap_texture', False)))
            return patch_geometry.set_grid(curve, patch)
        return self.edit_curves(curves, change, refused)

    def invert_selected_curves(self):
        """Ctrl+I on curves: show each one's other side."""
        curves = self.selected_curves()
        if not curves:
            self.show_toast("Select a curve to invert", is_error=True)
            return False
        done = self.edit_curves(curves, patch_geometry.invert, None)
        if done:
            self.show_toast("Inverted" if len(curves) == 1 else f"Inverted {len(curves)} curves")
        return done

    def match_selected_curves_to_corner(self):
        """Shift+6: each selected Bevel takes the texture of the corner it
        sits in -- the walls' texture, scale and alignment, continued across
        it from wall to wall (engine.patch_corner_tex) -- as one undo step.
        A curve in no corner of one texture is left as it is. Returns
        whether any was matched."""
        from engine import patch_corner_tex
        curves = self.selected_curves()
        if not curves:
            self.show_toast("Select a bevel in a corner to match", is_error=True)
            return False
        brushes = list(self.state.brushes)
        done = self.edit_curves(
            curves, lambda c: patch_corner_tex.match_corner(c, brushes),
            "No corner of one texture to match: the bevel's two ends must "
            "rest on walls showing the same texture")
        if done:
            self.show_toast("Matched the corner" if len(curves) == 1
                            else "Matched the corners")
        return done

    def select_inside_or_invert(self):
        """Ctrl+I: Invert when only curves are selected (Radiant's key for
        it), else Select Inside as always."""
        if self._only_curves_selected():
            return self.invert_selected_curves()
        return self.select_inside()

    def select_touching_or_thicken(self):
        """Ctrl+T: Thicken when only curves are selected (Radiant's key for
        it), else Select Touching as always."""
        if self._only_curves_selected():
            return self.thicken_selected_curve()
        return self.select_touching()

    def transpose_selected_curves(self):
        if self._edit_grids(patch_tools.transpose, "Nothing to transpose",
                            swap_subdivisions=True):
            self.show_toast("Transposed: rows are now columns")

    def redisperse_selected_curves(self, mode='rows'):
        if self._edit_grids(lambda g: patch_tools.redisperse(g, mode),
                            "Nothing to redisperse"):
            self.show_toast("Redispersed " + mode.replace('_', ' '))

    def space_selected_curves_evenly(self, which='columns'):
        """Even out the spacing of the columns (or rows) of control points
        along the surface, keeping its shape: after Add Column or Add Row
        the split section's points crowd together."""
        if self._edit_grids(lambda g: patch_tools.space_evenly(g, which),
                            f"The {which} are already evenly spaced"):
            self.show_toast(f"Spaced the {which} evenly")
            return True
        return False

    def resize_selected_curves(self, rows=0, cols=0, at=None):
        """Insert (``+1``) or delete (``-1``) two rows or columns: Radiant's
        Insert/Add (2) and Delete First/Last (2) Rows/Columns."""
        def change(curve):
            patch = patch_geometry.resize_grid(curve[patch_geometry.KEY],
                                               rows=rows, cols=cols, at=at)
            return patch is not None and patch_geometry.set_grid(curve, patch)
        curves = self.selected_curves()
        if not curves:
            self.show_toast("Select a curve first", is_error=True)
            return False
        return self.edit_curves(curves, change,
                                "A curve's grid is 3 to 31 points each way")

    def toggle_cap_texture(self):
        curves = self.selected_curves()
        if not curves:
            self.show_toast("Select a curve first", is_error=True)
            return False
        on = not all(c[patch_geometry.KEY].get('cap_texture') for c in curves)

        def change(curve):
            patch = dict(curve[patch_geometry.KEY])
            patch['cap_texture'] = on
            curve[patch_geometry.KEY] = patch
            return True
        if self.edit_curves(curves, change, None):
            self.show_toast("Cap texture: flat" if on else "Cap texture: along the curve")
            return True
        return False

    # -- the right-click menu ---------------------------------------------

    def add_curve_menu_actions(self, menu, curve):
        """A curve's right-click actions (the 2D views, the Scene
        Hierarchy, a quick right-click in the 3D view): Add Column, Add Row,
        Space Columns / Rows Evenly, Bend, Invert, Cap, each acting on
        *curve* (selecting it first). Collision is in Properties."""
        if not patch_geometry.is_curve(curve):
            return []

        def on(command):
            def run(_checked=False):
                if list(self.state.selected_objects) != [curve]:
                    self.set_selected_objects([curve])
                command()
            return run

        patch = curve[patch_geometry.KEY]
        w, h = int(patch['width']), int(patch['height'])
        actions = []
        for label, command, ok, tip in (
                ("Add Column", lambda: self.resize_selected_curves(cols=1),
                 w + 2 <= patch_geometry.MAX_POINTS,
                 "Two more columns of control points: the last section split "
                 "in two (Radiant's Add (2) Columns)"),
                ("Add Row", lambda: self.resize_selected_curves(rows=1),
                 h + 2 <= patch_geometry.MAX_POINTS,
                 "Two more rows of control points: the last section split in two"),
                ("Space Columns Evenly",
                 lambda: self.space_selected_curves_evenly('columns'), w >= 5,
                 "Even out the columns along the surface, keeping its shape "
                 "(after Add Column the split section's points crowd together)"),
                ("Space Rows Evenly",
                 lambda: self.space_selected_curves_evenly('rows'), h >= 5,
                 "Even out the rows along the surface, keeping its shape"),
                ("Bend", self.begin_bend, True,
                 "Turn the rows on one side of an axis row about a point on it "
                 "(B); the 3D view shows the steps"),
                ("Invert", self.invert_selected_curves, True,
                 "Show the curve's other side (Ctrl+I)"),
                ("Cap", self.cap_selected_curve, True,
                 "Close the curve's ends (Shift+C)")):
            action = menu.addAction(label)
            action.setToolTip(tip)
            action.setEnabled(ok)
            action.triggered.connect(on(command))
            actions.append(action)
        return actions

    def set_curves_collision(self, curves, on):
        """Turn collision on or off for *curves*, as one undo step."""
        curves = [c for c in curves if patch_geometry.is_curve(c)
                  and patch_geometry.collides(c) != bool(on)]
        if not curves:
            return False
        done = self.edit_curves(curves, lambda c: patch_geometry.set_solid(c, bool(on)), None)
        if done:
            what = "Collision on" if on else "Collision off"
            self.show_toast(what if len(curves) == 1 else f"{what} for {len(curves)} curves")
        return done

    # -- A brush's right-click: make it a curve (experiment) -------------

    #: How a brush's right-click menu offers Cylinder / Bevel / Mesh, while
    #: the choice is tried out (``[Editor] curve_convert_menu``):
    #: 'buttons' -- the Curves panel's three Type buttons, smaller, in a row
    #: at the top; 'items' -- a menu item each; 'icon_items' -- a menu item
    #: each with its icon.
    CURVE_CONVERT_STYLES = ('buttons', 'items', 'icon_items')

    def curve_convert_style(self):
        style = self.config.get('Editor', 'curve_convert_menu', fallback='buttons')
        return style if style in self.CURVE_CONVERT_STYLES else 'buttons'

    def add_brush_to_curve_actions(self, menu, brush, style=None):
        """Offer to make *brush* a Cylinder, a Bevel or a Mesh at the top of
        its right-click menu (replacing it, one undo step), in *style* (see
        :attr:`CURVE_CONVERT_STYLES`). Returns what was added."""
        from PyQt5.QtCore import QSize
        from PyQt5.QtWidgets import (QHBoxLayout, QToolButton, QWidget,
                                     QWidgetAction)
        from editor.curves_panel import SHAPE_LABELS, SHAPE_ORDER, shape_icon
        style = style or self.curve_convert_style()
        labels = SHAPE_LABELS
        tips = {'cylinder': "Make this brush a cylinder that fills it",
                'bevel': "Make this brush a quarter-turn curve across it, "
                         "as Radiant does (invert it to face the other way)",
                'mesh': "Make this brush a flat grid of control points on its top"}

        def convert(kind):
            def run(_checked=False):
                menu.close()
                if list(self.state.selected_objects) != [brush]:
                    self.set_selected_objects([brush])
                self.create_curve(kind)
            return run

        if style == 'buttons':
            row = QWidget(menu)
            row.setObjectName("CurveConvertRow")
            layout = QHBoxLayout(row)
            layout.setContentsMargins(8, 5, 8, 5)
            layout.setSpacing(5)
            buttons = []
            for kind in SHAPE_ORDER:
                button = QToolButton(row)
                button.setIcon(shape_icon(kind, 64))
                button.setIconSize(QSize(24, 24))
                button.setFixedSize(35, 35)
                button.setToolTip(f"{labels[kind]}: {tips[kind].lower()}")
                button.setAutoRaise(True)
                button.setStyleSheet(
                    "QToolButton { background: #3a3a3a; border: 1px solid #555;"
                    " border-radius: 3px; }"
                    "QToolButton:hover { background: #2f6fbf; border-color: #4a90e2; }")
                button.clicked.connect(convert(kind))
                layout.addWidget(button)
                buttons.append(button)
            layout.addStretch(1)
            action = QWidgetAction(menu)
            action.setDefaultWidget(row)
            menu.addAction(action)
            menu.addSeparator()
            return [action]
        actions = []
        for kind in SHAPE_ORDER:
            action = menu.addAction(f"Make {labels[kind]}")
            if style == 'icon_items':
                action.setIcon(shape_icon(kind, 64))
            action.setToolTip(tips[kind])
            action.triggered.connect(convert(kind))
            actions.append(action)
        menu.addSeparator()
        return actions

    # -- Cap and Thicken: new curves ---------------------------------------

    def cap_selected_curve(self, kind=None):
        """Shift+C: cap the selected curve (Radiant's Cap). A closed edge is
        capped flat; an open bevel or end cap asks which cap."""
        curve = self._single_curve("Cap")
        if curve is None:
            return None
        if kind is None and patch_tools.needs_cap_kind(curve):
            labels = [CAP_LABELS[k] for k in patch_tools.CAP_KINDS]
            choice, ok = QInputDialog.getItem(self, "Cap", "Cap type:", labels, 0, False)
            if not ok:
                return None
            kind = patch_tools.CAP_KINDS[labels.index(choice)]
        try:
            caps = patch_tools.cap(curve, kind)
        except patch_tools.PatchError as exc:
            self.show_toast(f"Can't cap: {exc}", is_error=True)
            return None
        self.save_state()
        self._group_with(curve, caps, 'Capped')
        self._add_brushes(caps, select=[curve] + caps)
        self.show_toast(f"Capped ({len(caps)} caps)")
        return caps

    def thicken_selected_curve(self, amount=None, seams=True, group=True):
        """Ctrl+T on a curve: Radiant's Thicken (the dialog asks the amount,
        Seams and grouping unless *amount* is given)."""
        curve = self._single_curve("Thicken")
        if curve is None:
            return None
        if amount is None:
            dialog = ThickenDialog(self)
            if dialog.exec_() != QDialog.Accepted:
                return None
            amount = dialog.amount.value()
            seams = dialog.seams.isChecked()
            group = dialog.group.isChecked()
        try:
            made = patch_tools.thicken(curve, amount, seams=seams)
        except patch_tools.PatchError as exc:
            self.show_toast(f"Can't thicken: {exc}", is_error=True)
            return None
        self.save_state()
        if group:
            self._group_with(curve, made, 'Thick')
        self._add_brushes(made, select=[curve] + made)
        self.show_toast(f"Thickened by {amount:g}")
        return made

    def _group_with(self, curve, made, base):
        """Radiant's 'Group the result' (a func_group): the curve and what
        was made from it move together. A curve already in a group brings
        the new pieces into it."""
        scene = brush_groups.scene_objects(self.state)
        name = brush_groups.group_of(curve) or brush_groups.unique_name(scene, base)
        brush_groups.set_group([curve] + list(made), name)

    # -- Bend mode: the pipe bender ----------------------------------------
    #
    # A circle (a tube bender's former) is put against the selected curve,
    # seen down one 2D view's axis; the curve wraps round it
    # (patch_tools.wrap_bend). The bend in progress is kept in ``_bend``:
    #
    # * ``original`` -- the grid as it was, every change worked out from it;
    # * ``axis`` -- the world axis the circle is seen down (X, Y or Z, as
    #   ``(0, 1, 0)``: the 2D view it is bent in);
    # * ``pos`` -- where along the pipe the circle touches it, from its
    #   start (world units along patch_tools.bend_frame's dir);
    # * ``side`` -- +1 or -1: which side of the pipe the circle is on;
    # * ``radius`` -- the circle's radius;
    # * ``angle`` -- how far round it the pipe wraps, in degrees: positive
    #   wraps the part beyond the circle (along dir), negative the part
    #   before it.

    #: Left / Right turn the bend by this much (Shift: 1 degree), and a drag
    #: of the handle snaps to it (Shift: free).
    BEND_ANGLE_STEP = 5.0

    def bend_active(self):
        return self._bend is not None

    def begin_bend(self):
        """B: bend the selected curve round a circle (a pipe bender). One
        undo step for the whole bend; Esc (or Cancel) puts it back."""
        if self._bend is not None:
            return self.end_bend(apply=True)
        curve = self._single_curve("Bend")
        if curve is None:
            return False
        original = patch_geometry.world_points(curve).copy()
        axis, frame = self._natural_bend_axis(original)
        if frame is None:
            self.show_toast("That curve has no length to bend round a circle",
                            is_error=True)
            return False
        self.save_state()
        self._bend = {'curve': curve, 'original': original, 'axis': axis,
                      'along': frame['along'], 'frames': {axis: frame},
                      'pos': frame['length'] * 0.5, 'side': 1,
                      'steps': 1.0, 'radius': 1.0,
                      'angle': 0.0, 'changed': False}
        self._bend['radius'] = self._bend_grid()
        self._bend_drag = None
        self.view_3d.tips.reopen('bend')
        # The panel shows the bend's fields, but the keyboard stays where it
        # was: a floating panel brought forward took it, and Enter then went
        # to the panel's fields rather than to Bend.
        focus = QApplication.focusWidget()
        self.open_curves_panel().show_bend()
        if focus is not None and focus.window() is self:
            focus.setFocus()
        else:
            self.view_3d.setFocus()
        self.activateWindow()
        self._install_bend_keys()
        self.update_views()
        return True

    def _bend_view(self):
        """The 2D view being worked in: the one with the keyboard, or the
        one showing in the 2D views' tabs."""
        focus = QApplication.focusWidget()
        if focus is not None and hasattr(focus, '_rotate_axis_vec'):
            return focus
        active = getattr(self, '_active_2d_view', None)
        return active() if active is not None else None

    def _bend_grid(self):
        """The editor's grid size: Up / Down and the scroll wheel change
        the circle by one grid step."""
        view = self._bend_view()
        grid = getattr(view, 'grid_size', None) or getattr(self.view_3d, 'grid_size', None)
        return float(grid or 16)

    def _natural_bend_axis(self, original):
        """The axis a bend starts about, and its frame: the 2D view's being
        worked in, unless the pipe points into it; then the world axis most
        square to the pipe (the one it shows longest in). ``(axis, None)``
        when there is none."""
        frames = {}
        for axis in ((0.0, 0.0, 1.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)):
            try:
                frames[axis] = patch_tools.bend_frame(original, axis)
            except patch_tools.PatchError:
                pass
        if not frames:
            return (0.0, 0.0, 1.0), None
        view = self._bend_view()
        vector = view._rotate_axis_vec() if view is not None else None
        if vector is not None:
            axis = _signed_axis(vector)[0]
            if axis in frames:
                return axis, frames[axis]
        axis = max(frames, key=lambda a: round(frames[a]['length'], 3))   # ties: Z, X, Y
        return axis, frames[axis]

    def _bend_frame(self, axis=None):
        """patch_tools.bend_frame of the bend's curve seen down *axis* (the
        bend's own by default), or None where the pipe points into it."""
        bend = self._bend
        axis = bend['axis'] if axis is None else axis
        frames = bend['frames']
        if axis not in frames:
            try:
                frames[axis] = patch_tools.bend_frame(bend['original'], axis,
                                                      along=bend['along'])
            except patch_tools.PatchError:
                frames[axis] = None
        return frames[axis]

    def _install_bend_keys(self):
        """While Bend is on, its keys reach it from every window of the
        editor (a floating Curves panel too)."""
        if getattr(self, '_bend_key_filter', None) is None:
            self._bend_key_filter = _BendKeys(self)
            QApplication.instance().installEventFilter(self._bend_key_filter)

    def _remove_bend_keys(self):
        keys = getattr(self, '_bend_key_filter', None)
        if keys is not None:
            QApplication.instance().removeEventFilter(keys)
            keys.deleteLater()
            self._bend_key_filter = None

    def _owns_window(self, window):
        """Whether *window* is the editor's own: the main window or a panel
        or tool window it owns (Curves, the Surface Inspector...)."""
        while window is not None:
            if window is self:
                return True
            parent = window.parentWidget()
            window = parent.window() if parent is not None else None
        return False

    def bend_key_event(self, event):
        """A key press from anywhere in the editor while bending: True when
        Bend took it. A text field keeps the keys it types with; a number
        field is read first and Enter then keeps the bend."""
        from PyQt5.QtWidgets import (QAbstractSpinBox, QComboBox, QLineEdit,
                                     QPlainTextEdit, QTextEdit)
        key = event.key()
        focus = QApplication.focusWidget()
        text = (isinstance(focus, (QLineEdit, QTextEdit, QPlainTextEdit))
                or (isinstance(focus, QComboBox) and focus.isEditable()))
        if key == Qt.Key_Escape:
            self.end_bend(apply=False)
            return True
        if key in (Qt.Key_Return, Qt.Key_Enter, Qt.Key_Tab, Qt.Key_Backtab):
            if text:
                return False
            if isinstance(focus, QAbstractSpinBox):
                focus.interpretText()
            return self.bend_key(key, event.modifiers())
        if text or isinstance(focus, (QAbstractSpinBox, QComboBox)):
            return False                 # the arrows change the field
        return self.bend_key(key, event.modifiers())

    def bend_key(self, key, modifiers=Qt.NoModifier):
        """A key in Bend mode: True when it was Bend's. Enter keeps the
        bend, Esc puts the curve back; Left / Right turn it 5 degrees less
        or more (1 with Shift); Up / Down make the circle a grid step bigger
        or smaller; Tab puts the circle on the pipe's other side."""
        bend = self._bend
        if bend is None:
            return False
        if key in (Qt.Key_Return, Qt.Key_Enter):
            self.end_bend(apply=True)
            return True
        if key == Qt.Key_Escape:
            self.end_bend(apply=False)
            return True
        if key in (Qt.Key_Tab, Qt.Key_Backtab):
            self.set_bend(side=-bend['side'])
        elif key in (Qt.Key_Left, Qt.Key_Right):
            step = 1.0 if modifiers & Qt.ShiftModifier else self.BEND_ANGLE_STEP
            self.set_bend(angle=bend['angle'] + (step if key == Qt.Key_Right else -step))
        elif key in (Qt.Key_Up, Qt.Key_Down):
            self.bend_resize(1 if key == Qt.Key_Up else -1)
        else:
            return False
        self._bend_shown()
        return True

    #: The circle is a whole number of grid steps across (its radius), or
    #: a half, quarter or eighth of one for the tightest bends; a smaller
    #: grid makes smaller circles for railings and fine pipework.
    BEND_MIN_STEPS = 0.125

    @classmethod
    def _next_bend_steps(cls, steps, delta):
        """One size up (*delta* > 0) or down from *steps* grid steps:
        whole steps down to one, then halves."""
        steps = float(steps)
        for _ in range(abs(int(delta))):
            if delta > 0:
                steps = steps * 2.0 if steps < 1.0 else math.floor(steps + 1e-9) + 1.0
            else:
                steps = math.ceil(steps - 1e-9) - 1.0 if steps > 1.0 else steps / 2.0
        return max(cls.BEND_MIN_STEPS, steps)

    def bend_resize(self, steps, grid=None):
        """The circle *steps* sizes bigger (or smaller): Up / Down, or the
        scroll wheel over it in a 2D view. Its radius stays a number of grid
        steps, so it follows the grid when that changes."""
        bend = self._bend
        if bend is None:
            return False
        grid = float(grid or self._bend_grid())
        count = self._next_bend_steps(bend.get('steps', 1.0), steps)
        done = self.set_bend(radius=count * grid)
        self._bend_shown()
        return done

    def bend_grid_changed(self, grid=None):
        """The editor's grid size changed: the circle keeps its number of
        grid steps, so a smaller grid makes it smaller."""
        bend = self._bend
        if bend is None:
            return False
        grid = float(grid or self._bend_grid())
        done = self.set_bend(radius=bend.get('steps', 1.0) * grid)
        self._bend_shown()
        return done

    def _bend_shown(self):
        panel = self.curves_panel
        if panel is not None:
            panel.show_bend()
        self.update_views()

    def hide_bend_tip(self):
        """The tip's close button: hide Bend's tip in the 3D view for this
        bend (its keys still work; the Curves panel has its fields)."""
        if self._bend is not None:
            self.view_3d.tips.close('bend')

    def bend_tip(self):
        """What the 3D view shows while bending: ``(what, hint)``, the bend
        as it is and how to change it."""
        bend = self._bend
        if bend is None or self.view_3d.tips.is_closed('bend'):
            return None
        steps = bend.get('steps', 1.0)
        size = (f"{steps:g} grid step" + ("" if steps == 1 else "s"))
        return (f"Bend: {bend['angle']:g}° round a {bend['radius']:g}-unit circle ({size})",
                "Drag the green handle in a 2D view   Drag the circle to slide it, "
                "scroll or \u2191 \u2193 to resize (or change the grid size)   "
                "Tab: other side   Enter: keep   Esc: cancel")

    def check_bend(self):
        """End Bend mode if its curve went away or is no longer the one
        selected (undo, another selection): kept as it is now."""
        bend = self._bend
        if bend is None:
            return
        curve = bend['curve']
        if not any(b is curve for b in self.state.brushes):
            self._bend = None          # undo replaced it: nothing to put back
            self._bend_drag = None
            self._remove_bend_keys()
        elif self.primary_selection() is not curve:
            self.end_bend(apply=True)

    def bend_settings(self):
        """The bend in progress (see the top of this section), with the
        pipe's ``length`` and ``pipe_radius`` seen down its axis; None when
        not bending."""
        if self._bend is None:
            return None
        settings = dict(self._bend)
        frame = self._bend_frame()
        settings['length'] = frame['length']
        settings['pipe_radius'] = frame['radius']
        return settings

    def _bend_centre(self, bend, frame):
        """The circle's centre (at the pipe's depth): *pos* along the pipe,
        out to *side* by the circle's radius and the pipe's, so it just
        touches the pipe."""
        pos = min(max(float(bend['pos']), 0.0), frame['length'])
        spine = np.asarray(frame['start']) + np.asarray(frame['dir']) * pos
        return spine - bend['side'] * np.asarray(frame['side']) * (
            bend['radius'] + frame['radius'])

    def set_bend(self, **settings):
        """Change the bend in progress (axis, pos, side, radius, angle) and
        show it at once. The curve is worked out again from the grid it had,
        so it can gain rows round the bend and lose them again."""
        bend = self._bend
        if bend is None:
            return False
        settings = {k: v for k, v in settings.items()
                    if k in ('axis', 'pos', 'side', 'radius', 'angle')}
        bend.setdefault('steps', 1.0)
        if 'axis' in settings:
            settings['axis'] = _signed_axis(settings['axis'])[0]
            if self._bend_frame(settings['axis']) is None:
                self.show_toast("The curve points into that view: bend it in "
                                "another", is_error=True)
                return False
        if 'side' in settings:
            settings['side'] = 1 if settings['side'] >= 0 else -1
        if 'radius' in settings:
            grid = self._bend_grid()
            settings['radius'] = max(self.BEND_MIN_STEPS * grid,
                                     float(settings['radius']))
            settings['steps'] = settings['radius'] / grid
        if 'angle' in settings:
            settings['angle'] = max(-360.0, min(360.0, float(settings['angle'])))
        keep = {k: bend[k] for k in settings}
        bend.update(settings)
        frame = self._bend_frame()
        bend['pos'] = min(max(float(bend['pos']), 0.0), frame['length'])
        bend['angle'] = self._bend_angle_limit(bend, frame, bend['angle'])
        try:
            points = patch_tools.wrap_bend(
                bend['original'], bend['axis'], self._bend_centre(bend, frame),
                bend['angle'], along=bend['along'])
        except patch_tools.PatchError as exc:
            bend.update(keep)
            self.show_toast(str(exc), is_error=True)
            return False
        if not self._set_bend_grid(bend['curve'], points):
            bend.update(keep)
            self.show_toast("That bend leaves no surface", is_error=True)
            return False
        bend['changed'] = abs(bend['angle']) > 1e-9
        self._curves_changed([bend['curve']])
        return True

    def _bend_angle_limit(self, bend, frame, angle):
        """*angle* held to what the pipe can wrap: once the end beyond the
        circle lies on it, turning further bends nothing, and the handle
        would read more than the pipe shows."""
        try:
            wrap = patch_tools.wrap_frame(bend['original'], bend['axis'],
                                          self._bend_centre(bend, frame),
                                          along=bend['along'])
        except patch_tools.PatchError:
            return angle
        s0 = float(np.dot(np.asarray(wrap['touch']) - np.asarray(wrap['start']),
                          np.asarray(wrap['dir'])))
        free = (wrap['length'] - s0) if angle >= 0 else s0
        most = math.degrees(max(0.0, free) / max(float(wrap['bend_radius']), 1e-6))
        most = min(360.0, most)
        return max(-most, min(most, float(angle)))

    def _set_bend_grid(self, curve, points):
        """Give *curve* the world grid *points*, whatever its shape (the
        bend adds rows round the circle), keeping its other settings."""
        patch = dict(curve[patch_geometry.KEY])
        try:
            patch.update(patch_geometry.make_patch(
                np.asarray(points, dtype=np.float64) - np.asarray(curve['pos']),
                preset=patch.get('preset', ''), solid=patch.get('solid', False),
                subdivisions=patch_geometry.subdivisions(patch),
                inverted=patch.get('inverted', False),
                cap_texture=patch.get('cap_texture', False)))
        except ValueError:
            return False
        return patch_geometry.set_grid(curve, patch)

    def end_bend(self, apply=True):
        """Leave Bend mode: keep the bend (Enter) or put it back (Esc)."""
        bend = self._bend
        if bend is None:
            return False
        self._bend = None
        self._remove_bend_keys()
        self._bend_drag = None
        curve = bend['curve']
        if not apply or not bend['changed']:
            self._set_bend_grid(curve, bend['original'])
            self.state.discard_last_checkpoint()
            self._curves_changed([curve])
        else:
            self.show_toast(f"Bent by {bend['angle']:g}° round a "
                            f"{bend['radius']:g}-unit circle")
        panel = self.curves_panel
        if panel is not None:
            panel.show_bend()
        self.update_views()
        return True

    def bend_gizmo(self, view_axis=None):
        """The circle as a 2D view seen down *view_axis* draws it (the
        bend's own axis by default), in world space, or None: not bending,
        or the pipe points into that view. A dict:

        * ``axis`` -- that view's world axis; ``active`` -- whether it is
          the bend's (the others show the circle faintly: a press on it
          bends in that view instead);
        * ``centre`` -- the circle's centre, at the pipe's depth;
          ``radius`` -- the circle's; ``pipe_radius`` -- the pipe's;
        * ``dir`` / ``side`` -- along and across the pipe (bend_frame's);
          ``toward`` -- from the centre to the pipe;
        * ``handle`` -- the unit direction from the centre to the angle
          handle (``toward`` turned by the angle towards ``dir``) and
          ``reach`` how far out it is in world units: just past the pipe's
          far side (a view adds a few pixels);
        * ``angle`` -- the bend's, in degrees (0 in another view)."""
        bend = self._bend
        if bend is None:
            return None
        axis = bend['axis'] if view_axis is None else _signed_axis(view_axis)[0]
        frame = self._bend_frame(axis)
        if frame is None:
            return None
        import math
        active = axis == bend['axis']
        angle = bend['angle'] if active else 0.0
        side = np.asarray(frame['side'], dtype=np.float64)
        d = np.asarray(frame['dir'], dtype=np.float64)
        toward = bend['side'] * side
        t = math.radians(angle)
        return {'axis': axis, 'active': active,
                'centre': self._bend_centre(bend, frame),
                'radius': float(bend['radius']), 'pipe_radius': float(frame['radius']),
                'dir': d, 'side': side, 'toward': toward,
                'handle': math.cos(t) * toward + math.sin(t) * d,
                'reach': float(bend['radius']) + 2.0 * float(frame['radius']),
                'angle': angle}

    # -- dragging in a 2D view ---------------------------------------------

    def begin_bend_drag(self, kind, point):
        """A press in a 2D view on the bend's circle: *kind* ``'angle'`` on
        the green handle (the bend follows it round), ``'slide'`` inside the
        circle (it slides along the pipe, and over to its other side).
        *point* is the pointer in world space, at the circle's depth."""
        gizmo = self.bend_gizmo()
        if gizmo is None or kind not in ('angle', 'slide'):
            return False
        self._bend_drag = {'kind': kind, 'start': np.asarray(point, dtype=np.float64),
                           'pos': self._bend['pos'], 'free': self._bend['angle']}
        return True

    def update_bend_drag(self, point, fine=False):
        """The pointer moved to *point* (world, at the circle's depth): the
        handle's angle (5-degree steps; *fine*, Shift: free), or the circle
        slid along the pipe and to the side of it the pointer is on."""
        import math
        drag = getattr(self, '_bend_drag', None)
        bend = self._bend
        if drag is None or bend is None:
            return False
        gizmo = self.bend_gizmo()
        p = np.asarray(point, dtype=np.float64)
        if drag['kind'] == 'angle':
            v = p - gizmo['centre']
            raw = math.degrees(math.atan2(float(v @ gizmo['dir']),
                                          float(v @ gizmo['toward'])))
            # Followed round, so it can pass 180 degrees (up to 360).
            free = drag['free'] + ((raw - drag['free'] + 180.0) % 360.0 - 180.0)
            drag['free'] = free = max(-360.0, min(360.0, free))
            step = self.BEND_ANGLE_STEP
            angle = free if fine else round(free / step) * step
            if abs(angle - bend['angle']) > 1e-9:
                self.set_bend(angle=angle)
        else:
            frame = self._bend_frame()
            pos = drag['pos'] + float((p - drag['start']) @ gizmo['dir'])
            across = float((p - np.asarray(frame['start'])) @ gizmo['side'])
            # The circle goes to the side of the pipe the pointer is on.
            side = bend['side'] if abs(across) < 1e-6 else (-1 if across > 0 else 1)
            self.set_bend(pos=pos, side=side)
        self._bend_shown()
        return True

    def end_bend_drag(self):
        had = getattr(self, '_bend_drag', None) is not None
        self._bend_drag = None
        return had

    def bend_dragging(self):
        return getattr(self, '_bend_drag', None) is not None

    def curve_hot_lines(self):
        """Segments ``(n, 2, 3)`` the views draw lit: none (Bend draws its
        circle in the 2D views itself)."""
        return np.zeros((0, 2, 3), dtype=np.float32)
