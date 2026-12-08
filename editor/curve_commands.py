"""The editor's curve commands: MainWindow's half of the Curves tool.

Every command here is one undo step: the new grids are worked out first
(engine/patch_tools.py, which changes nothing), and only a command that can
be done takes a checkpoint, so a refused one leaves no empty step behind.

The commands follow GtkRadiant's Curve menu and keys where Fio has the key
free (Help > Keys):

* B -- Bend mode (the Curves panel's Bend section shows the steps);
* Shift+C -- Cap;
* Ctrl+T -- Thicken, with only curves selected (Select Touching otherwise);
* Ctrl+I -- Invert, with only curves selected (Select Inside otherwise);
* Ctrl+Shift+M -- Matrix > Transpose; Ctrl+E -- Redisperse Rows;
* Ctrl+Shift+N -- Cap texture (flat projection) on or off;
* Ctrl+keypad + / Ctrl+Shift+keypad + -- Insert (2) Rows / Columns;
  with - they delete the last two.
"""

from __future__ import annotations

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
    """*vector* as one of Bend's X, Y, Z axes and the sign to turn by: a 2D
    view's axis can point down an axis (``(0, 0, -1)``)."""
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
        point, or in Bend mode the axis row and the points that will turn."""
        if self._bend is not None:
            return self._bend_hot()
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

    # -- Bend mode ---------------------------------------------------------

    def bend_active(self):
        return self._bend is not None

    def begin_bend(self):
        """B: Radiant's Bend mode on the selected curve. One undo step for
        the whole bend; Esc (or Cancel) puts it back."""
        if self._bend is not None:
            return self.end_bend(apply=True)
        curve = self._single_curve("Bend")
        if curve is None:
            return False
        original = patch_geometry.world_points(curve).copy()
        axes = patch_tools.bend_axes(original)
        self.save_state()
        self._bend = {'curve': curve, 'original': original, 'axes': axes,
                      'axis': 0, 'pivot': 0, 'upper': True, 'angle': 0.0,
                      'about': (0.0, 1.0, 0.0), 'about_chosen': False,
                      'changed': False, 'step': 0}
        self._bend['about'] = self._natural_bend_about(self._bend)
        self.view_3d.tips.reopen('bend')
        # The panel shows the steps' fields, but the keyboard stays where it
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

    def _install_bend_keys(self):
        """While Bend is on, its keys reach it from every window of the
        editor (a floating Curves panel too), as Radiant's do."""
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
        field is read first and Enter then moves on."""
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
            return False                 # arrows and Backspace edit the field
        return self.bend_key(key, event.modifiers())

    def _natural_bend_about(self, bend):
        """The world axis a bend turns about unless one is chosen: the one
        most along the bend row at its pivot and across the curve's length,
        so the part beyond the row swings away -- a cylinder bends rather
        than twisting about its own middle (which is what turning an upright
        one about Y did)."""
        pts = bend['original']
        line, index = bend['axes'][bend['axis']]
        if line == 'column':
            pts = np.swapaxes(pts, 0, 1)
        h, w = pts.shape[:2]
        pivot = min(max(int(bend['pivot']), 0), w - 1)
        row = pts[index]
        tangent = row[min(pivot + 1, w - 1)] - row[max(pivot - 1, 0)]
        if np.linalg.norm(tangent) < 1e-9 and w > 2:
            tangent = row[-1] - row[0]
        side = pts[index + 1:] if bend['upper'] else pts[:index]
        length = (side.reshape(-1, 3).mean(axis=0) - row.mean(axis=0)
                  if len(side) else np.zeros(3))
        best, best_score = self.BEND_ABOUT[0][0], -1.0
        for vector, _name in self.BEND_ABOUT:
            v = np.asarray(vector)
            t = abs(float(v @ tangent)) / (np.linalg.norm(tangent) or 1.0)
            l = abs(float(v @ length)) / (np.linalg.norm(length) or 1.0)
            score = t * (1.0 - l) + 0.25 * (1.0 - l)
            if score > best_score + 1e-9:
                best, best_score = vector, score
        return tuple(best)

    #: Bend mode's steps, as Radiant takes them: Enter moves on, Backspace
    #: goes back, the arrow keys change the step's choice. The 3D view shows
    #: them (bend_tip); the Curves panel has the same choices as fields.
    BEND_STEPS = ('axis', 'pivot', 'side', 'angle')
    BEND_ABOUT = (((0.0, 1.0, 0.0), "Y"), ((0.0, 0.0, 1.0), "Z"),
                  ((1.0, 0.0, 0.0), "X"))

    def bend_key(self, key, modifiers=Qt.NoModifier):
        """A key in Bend mode: True when it was Bend's. Enter: next step
        (on the last, keep the bend); Backspace: the step before; Left/Right:
        the step's choice (the angle by 15 degrees, 1 with Shift); Up/Down on
        the angle step: the axis it turns about."""
        bend = self._bend
        if bend is None:
            return False
        step = self.BEND_STEPS[bend['step']]
        if key in (Qt.Key_Tab, Qt.Key_Backtab):
            # Radiant's TAB: the next choice for this step (Shift: back).
            back = key == Qt.Key_Backtab or bool(modifiers & Qt.ShiftModifier)
            if step == 'angle':
                key = Qt.Key_Down if back else Qt.Key_Up
            else:
                key = Qt.Key_Left if back else Qt.Key_Right
        if key in (Qt.Key_Return, Qt.Key_Enter):
            if bend['step'] + 1 < len(self.BEND_STEPS):
                bend['step'] += 1
                self._bend_shown()
            else:
                self.end_bend(apply=True)
            return True
        if key == Qt.Key_Backspace:
            bend['step'] = max(0, bend['step'] - 1)
            self._bend_shown()
            return True
        arrows = {Qt.Key_Left: -1, Qt.Key_Right: 1, Qt.Key_Down: -1, Qt.Key_Up: 1}
        if key not in arrows:
            return False
        delta = arrows[key]
        h, w = bend['original'].shape[:2]
        if step == 'angle' and key in (Qt.Key_Up, Qt.Key_Down):
            vectors = [v for v, _name in self.BEND_ABOUT]
            at = vectors.index(tuple(bend['about'])) if tuple(bend['about']) in vectors else 0
            self.set_bend(about=vectors[(at + delta) % len(vectors)], about_chosen=True)
        elif step == 'axis':
            self.set_bend(axis=(bend['axis'] + delta) % len(bend['axes']), pivot=0)
        elif step == 'pivot':
            line, _index = bend['axes'][bend['axis']]
            count = w if line == 'row' else h
            self.set_bend(pivot=(bend['pivot'] + delta) % count)
        elif step == 'side':
            self.set_bend(upper=not bend['upper'])
        else:
            turn = 1.0 if modifiers & Qt.ShiftModifier else 15.0
            angle = max(-360.0, min(360.0, bend['angle'] + delta * turn))
            self.set_bend(angle=angle)
        self._bend_shown()
        return True

    def _bend_shown(self):
        panel = self.curves_panel
        if panel is not None:
            panel.show_bend()
        self.update_views()

    def hide_bend_tip(self):
        """The tip's close button: hide Bend's steps in the 3D view for
        this bend (its keys still work; the Curves panel has its fields)."""
        if self._bend is not None:
            self.view_3d.tips.close('bend')

    def bend_tip(self):
        """What the 3D view shows while bending: ``(step, hint)``, the step
        in progress alone (``"Step 2 of 4: Pivot: point 1"``) and its keys."""
        bend = self._bend
        if bend is None or self.view_3d.tips.is_closed('bend'):
            return None
        line, index = bend['axes'][bend['axis']]
        about = dict((v, n) for v, n in self.BEND_ABOUT).get(tuple(bend['about']), "?")
        current = bend['step']
        lines = [i for l, i in bend['axes'] if l == line]
        which = f"{line} {lines.index(index) + 1} of {len(lines)}"
        others = len(bend['axes']) - 1
        h, w = bend['original'].shape[:2]
        count = w if line == 'row' else h
        text, keys = (
            (f"Pick where it bends: the orange {which}",
             ("Tab / \u2190 \u2192: another row or column   " if others
              else "only one: add rows or columns for more   ")),
            (f"Pick the pivot on that {line}: point {bend['pivot'] + 1} of {count} (the big one)",
             "Tab / \u2190 \u2192: another point   "),
            ("Pick the part that turns: the orange points ("
             + ("after" if bend['upper'] else "before") + f" the {line})",
             "Tab / \u2190 \u2192: the other part   "),
            (f"Bend it: {bend['angle']:g}\u00b0 about {about}",
             "drag in a 2D view, or \u2190 \u2192 (Shift: 1\u00b0)   "
             "Tab / \u2191 \u2193: turn about X, Y or Z   "),
        )[current]
        last = current + 1 == len(self.BEND_STEPS)
        hint = (keys + ("Enter: keep the bend" if last else "Enter: next step")
                + ("   Backspace: back" if current else "") + "   Esc: cancel")
        return f"Step {current + 1} of {len(self.BEND_STEPS)}: {text}", hint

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
        return None if self._bend is None else dict(self._bend)

    def set_bend(self, **settings):
        """Change the bend in progress (axis, pivot, upper, angle, about) and
        show it at once."""
        bend = self._bend
        if bend is None:
            return False
        if 'about' in settings and 'about_chosen' not in settings:
            settings['about_chosen'] = True      # the panel's field, a drag
        bend.update({k: v for k, v in settings.items() if k in bend})
        if not bend['about_chosen'] and ({'axis', 'pivot', 'upper'} & set(settings)):
            bend['about'] = self._natural_bend_about(bend)
        line, index = bend['axes'][bend['axis']]
        try:
            points = patch_tools.bend(bend['original'], line, index, bend['pivot'],
                                      bend['upper'], bend['angle'], bend['about'])
        except patch_tools.PatchError as exc:
            self.show_toast(str(exc), is_error=True)
            return False
        if not patch_geometry.set_world_points(bend['curve'], points):
            self.show_toast("That bend leaves no surface", is_error=True)
            return False
        bend['changed'] = bend['changed'] or abs(bend['angle']) > 1e-9
        self._curves_changed([bend['curve']])
        return True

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
            patch_geometry.set_world_points(curve, bend['original'])
            self.state.discard_last_checkpoint()
            self._curves_changed([curve])
        else:
            self.show_toast(f"Bent by {bend['angle']:g}°")
        panel = self.curves_panel
        if panel is not None:
            panel.show_bend()
        self.update_views()
        return True

    def bend_overlay(self):
        """What the views mark while bending, in world space: ``line`` the
        bend row's control points ``(n, 3)``, ``pivot`` ``(3,)``, ``moving``
        the points that turn ``(m, 3)`` (as they are now) and ``step``.
        None when not bending."""
        bend = self._bend
        if bend is None:
            return None
        now = patch_geometry.world_points(bend['curve'])
        original = bend['original']
        line, index = bend['axes'][bend['axis']]
        if line == 'column':
            now, original = np.swapaxes(now, 0, 1), np.swapaxes(original, 0, 1)
        h = original.shape[0]
        moving = now[index + 1:h] if bend['upper'] else now[0:index]
        return {'line': np.asarray(original[index], dtype=np.float64),
                'pivot': np.asarray(original[index, bend['pivot']], dtype=np.float64),
                'moving': np.asarray(moving, dtype=np.float64).reshape(-1, 3),
                'step': self.BEND_STEPS[bend['step']]}

    # -- dragging the bend (Radiant: "use the mouse to bend the patch") --

    def begin_bend_drag(self, about, start_angle_rad):
        """A press in a 2D view on Bend's last step: the bend follows the
        cursor's angle about the pivot, turning about *about* (the view's
        own axis)."""
        bend = self._bend
        if bend is None or self.BEND_STEPS[bend['step']] != 'angle':
            return False
        about, sign = _signed_axis(about)
        self._bend_drag = {'about': about, 'sign': sign, 'start': start_angle_rad,
                           'angle0': bend['angle'] if tuple(bend['about']) == about else 0.0}
        self.set_bend(about=about, angle=self._bend_drag['angle0'])
        self._bend_shown()
        return True

    def update_bend_drag(self, angle_rad, fine=False):
        drag = getattr(self, '_bend_drag', None)
        if drag is None or self._bend is None:
            return False
        import math
        swept = math.degrees(angle_rad - drag['start'])
        swept = (swept + 180.0) % 360.0 - 180.0
        angle = drag['angle0'] + drag['sign'] * swept
        if not fine:
            angle = round(angle / 5.0) * 5.0     # Shift: free; else 5 degree steps
        self.set_bend(angle=max(-360.0, min(360.0, angle)))
        self._bend_shown()
        return True

    def end_bend_drag(self):
        had = getattr(self, '_bend_drag', None) is not None
        self._bend_drag = None
        return had

    def bend_dragging(self):
        return getattr(self, '_bend_drag', None) is not None

    def _bend_hot(self):
        """The points lit while bending, by step: the bend row's while it is
        picked, the pivot alone while that is, then the pivot and the points
        that turn."""
        bend = self._bend
        curve = bend['curve']
        h, w = bend['original'].shape[:2]
        line, index = bend['axes'][bend['axis']]
        step = self.BEND_STEPS[bend['step']]

        def at(along, across):           # (index along the line, the line's)
            return across * w + along if line == 'row' else along * w + across

        count = w if line == 'row' else h
        if step == 'axis':
            hot = [at(i, index) for i in range(count)]
        elif step == 'pivot':
            hot = [at(bend['pivot'], index)]
        else:
            total = h if line == 'row' else w
            moving = range(index + 1, total) if bend['upper'] else range(0, index)
            hot = [at(i, j) for j in moving for i in range(count)]
            hot.append(at(bend['pivot'], index))
        return [(curve, i) for i in hot]

    def curve_hot_lines(self):
        """Segments ``(n, 2, 3)`` the views draw lit: Bend's row."""
        overlay = self.bend_overlay()
        if overlay is None:
            return np.zeros((0, 2, 3), dtype=np.float32)
        line = overlay['line']
        return np.stack([line[:-1], line[1:]], axis=1).astype(np.float32)
