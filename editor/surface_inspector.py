"""
surface_inspector.py
A Radiant-style Surface Inspector: the panel you texture geometry from.

It edits one face's mapping, or every face of the selected brushes at once,
and it works the same whether that face is one of a box brush's six tagged
sides or a cut face on an angled plane set — :mod:`editor.face_texture` hides
which of the two places a given face keeps its transform in.

Layout follows Radiant's: a value/step grid for shift, scale and rotation, then
the projection buttons a mapper actually reaches for — Fit (span the face a
given number of times), Natural (one texel per world unit, whatever the face's
size) and Axial (back to a plain world-axis projection).

A run of spin-box clicks is one undo step, not one per click: the panel opens
an undo checkpoint when editing starts and closes it after a pause, the same
coalescing the 2D views use for arrow-key nudges.
"""

import os

from PyQt5.QtWidgets import (
    QAbstractSpinBox, QComboBox, QDialog, QGridLayout, QVBoxLayout, QHBoxLayout,
    QLabel, QPushButton, QDoubleSpinBox, QFrame, QSizePolicy, QRadioButton,
    QButtonGroup,
)
from PyQt5.QtCore import QEvent, Qt, QTimer
from PyQt5.QtGui import QImageReader

from editor import face_texture as ft


#: Fio green: the Play button's, the apply button's and the Asset Browser's
#: OBJ model tiles' border.
FIO_GREEN = '#2E7D32'

#: Every Asset Browser action bar button, and the Inspector's Pick: dark grey, a shade off the bar itself, with Fio
#: orange for its highlights -- an orange rim on hover, and an orange face
#: while pressed or on (FACE in Face Mode, DECAL while its window is open,
#: the folder toggle while the folder panel shows). Square corners.
ACTION_BUTTON_STYLE = """
    QPushButton {
        background-color: #3A3A3A;
        color: white;
        font: 9pt;
        font-weight: bold;
        padding: 0px;
        border: 1px solid #505050;
        border-radius: 0px;
    }
    QPushButton:hover { background-color: #444444; border-color: #F08000; }
    QPushButton:pressed { background-color: #B35F00; border-color: #F08000; }
    QPushButton:checked { background-color: #F08000; border-color: #FFB060; }
    QPushButton:checked:hover { background-color: #FF8C00; }
    QPushButton:disabled { background-color: #333333; color: #777777; border-color: #444444; }
"""

#: The same for the buttons with words on them (FACE, FIT, Add to Scene,
#: Give to Speaker): room either side of the words.
ACTION_TEXT_BUTTON_STYLE = ACTION_BUTTON_STYLE + """
    QPushButton { padding: 0px 12px; }
"""


#: The GUI button: the blue of the tools/gui texture (#8CC8F0) with its
#: white lettering while the face is painted with it; ghosted (the action
#: bar's disabled grey) otherwise.
GUI_TEXTURE_BLUE = '#8CC8F0'
GUI_BUTTON_STYLE = ACTION_TEXT_BUTTON_STYLE + """
    QPushButton:enabled { background-color: #8CC8F0; color: white; border-color: #5E9FCC; }
    QPushButton:enabled:hover { background-color: #A2D4F4; border-color: #F08000; }
    QPushButton:enabled:pressed { background-color: #6FB4E4; }
"""

# Fio's accent orange, as the Settings window and the Asset Browser use it.
ACCENT_BUTTON_STYLE = """
    QPushButton {
        background-color: #F08000;
        color: white;
        font: 9pt;
        font-weight: bold;
        padding: 6px 12px;
        border: 1px solid #B35F00;
        border-radius: 0px;
    }
    QPushButton:hover { background-color: #FF8C00; }
    QPushButton:pressed { background-color: #B35F00; }
    QPushButton:disabled { background-color: #444; color: #888; border: 1px solid #555; }
"""

# The Asset Browser's green, for the button that puts a texture on a face.
APPLY_BUTTON_STYLE = """
    QPushButton {
        background-color: #2E7D32;
        color: white;
        font: 9pt;
        font-weight: bold;
        padding: 6px 12px;
        border: 1px solid #1B5E20;
        border-radius: 0px;
    }
    QPushButton:hover { background-color: #388E3C; }
    QPushButton:pressed { background-color: #1B5E20; }
    QPushButton:disabled { background-color: #444; color: #888; border: 1px solid #555; }
"""


class SurfaceInspector(QDialog):
    """Floating panel that edits the texture mapping of a face or a brush."""

    #: ms of inactivity that closes an undo burst
    UNDO_IDLE_MS = 600

    #: degrees the Rotate arrows move by, and what Match Grid snaps the
    #: rotation to.  It has no Step field of its own.
    ROTATE_STEP = 45.0

    def __init__(self, editor, parent=None):
        super().__init__(parent)
        self.editor = editor
        self.target = None          # (brush, face_key) currently being edited
        #: Whether Face Mode is on (the editor says: sync_face_mode).
        self.face_mode_on = False
        self._loading = False       # suppress apply while populating fields
        self._undo_open = False

        # A burst of spin-box clicks is one undo step; this closes the burst
        # after a pause, exactly like the 2D views' nudge coalescing.
        self._undo_idle = QTimer(self)
        self._undo_idle.setSingleShot(True)
        self._undo_idle.setInterval(self.UNDO_IDLE_MS)
        self._undo_idle.timeout.connect(self._close_undo_burst)

        self._texture_sizes = {}    # filename -> (w, h), read once each

        self.setWindowTitle("Surface Inspector")
        # Floating tool window that stays above the editor without stealing it.
        self.setWindowFlags(Qt.Tool | Qt.WindowStaysOnTopHint |
                            Qt.WindowCloseButtonHint)
        self.setMinimumWidth(360)
        self._build_ui()
        self._guard_controls()

    # ------------------------------------------------------------------ #
    # Controls that must not act unasked                                  #
    # ------------------------------------------------------------------ #
    def _guard_controls(self):
        """Nothing in this panel changes a face unless it was asked to.

        * A dialog's first button is its default: Return anywhere in the
          panel pressed **Apply**, which put the Asset Browser's texture on
          whatever face the panel was bound to -- the face textured last --
          while the user was about to click another. No button here is a
          default button.
        * Qt gives a combo box or a spin box the mouse wheel whenever the
          cursor is over it. Scrolling past the Face picker bound the panel
          to another face of the brush, and past a number field changed that
          face's shift, scale or rotation, with nothing clicked. They take
          the wheel only once clicked into (when they have the focus).
        """
        for button in self.findChildren(QPushButton):
            button.setAutoDefault(False)
            button.setDefault(False)
        for control in (*self.findChildren(QComboBox),
                        *self.findChildren(QAbstractSpinBox)):
            control.setFocusPolicy(Qt.StrongFocus)      # not by the wheel
            control.installEventFilter(self)

    def eventFilter(self, watched, event):
        if (event.type() == QEvent.Wheel
                and isinstance(watched, (QComboBox, QAbstractSpinBox))
                and not watched.hasFocus()):
            event.ignore()
            return True
        return super().eventFilter(watched, event)

    # ------------------------------------------------------------------ #
    # UI construction                                                     #
    # ------------------------------------------------------------------ #
    def _build_ui(self):
        outer = QVBoxLayout(self)
        outer.setSpacing(8)

        # (Face Mode is switched on and off by Pick, beside the Face list,
        # and the Asset Browser's FACE button; its FIT button applies the
        # Fit W / H below.)

        # --- What is being edited ---
        # One grid, so Pick and GUI line up over Apply:
        #   Texture   name
        #   Face      [list]            [Pick] [GUI]
        #   Apply to  (o) face (o) brush [  Apply  ]
        head = QGridLayout()
        head.setColumnStretch(1, 1)
        head.addWidget(QLabel("Texture"), 0, 0)
        self.tex_label = QLabel("(none)")
        self.tex_label.setStyleSheet("font-weight: bold;")
        self.tex_label.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        head.addWidget(self.tex_label, 0, 1, 1, 3)
        self.apply_tex_btn = QPushButton("Apply")
        self.apply_tex_btn.setStyleSheet(APPLY_BUTTON_STYLE)
        self.apply_tex_btn.setToolTip(
            "Put the texture selected in the Asset Browser on the target")
        self.apply_tex_btn.clicked.connect(self._apply_selected_texture)

        # The face being edited, as a picker: every face keeps its own
        # projection, so getting from one to the next has to be quicker than
        # going back to the 3D view and clicking it.
        head.addWidget(QLabel("Face"), 1, 0)
        self.face_combo = QComboBox()
        self.face_combo.setToolTip(
            "The face these controls edit.\n"
            "Each face keeps its own projection, so one side can be Natural "
            "while another is Fit.")
        self.face_combo.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        self.face_combo.currentIndexChanged.connect(self._on_face_picked)
        # Pick: Face Mode, as the Asset Browser's FACE button -- click a face
        # in the 3D view to edit it here. Live with no face: it is how one
        # gets picked.
        self.pick_btn = QPushButton("Pick")
        self.pick_btn.setCheckable(True)
        self.pick_btn.setStyleSheet(ACTION_TEXT_BUTTON_STYLE)
        self.pick_btn.setMinimumHeight(26)
        self.pick_btn.setToolTip(
            "Toggle Face Selection Mode (as the Asset Browser's FACE)\n"
            "Click a face in the 3D view to texture it; drag it to move its "
            "plane\n"
            "Shift+arrows (or Page Up / Page Down) rotate the selected face's texture;\n"
            "arrows nudge it; Shift+5 fits it")
        self.pick_btn.clicked.connect(self._on_pick_clicked)
        head.addWidget(self.face_combo, 1, 1)
        head.addWidget(self.pick_btn, 1, 2)
        # GUI: the GUI Editor for this face. Always there; live (in the
        # tools/gui texture's blue) only while the face is painted with
        # tools/gui, ghosted otherwise (_sync_gui_button).
        self.gui_btn = QPushButton("GUI")
        self.gui_btn.setStyleSheet(GUI_BUTTON_STYLE)
        self.gui_btn.setMinimumHeight(26)
        self.gui_btn.setToolTip(
            "Open the GUI Editor for this face: the interactive screen on a\n"
            "tools/gui face -- text, buttons, images and lists, wired to I/O\n"
            "and LogicState")
        self.gui_btn.clicked.connect(self._edit_gui)
        self.gui_btn.setEnabled(False)
        head.addWidget(self.gui_btn, 1, 3)

        # --- Scope: this face, or every face of the selection ---
        head.addWidget(QLabel("Apply to"), 2, 0)
        scope_row = QHBoxLayout()
        scope_row.setContentsMargins(0, 0, 0, 0)
        self.scope_face = QRadioButton("This face")
        self.scope_brush = QRadioButton("Whole brush")
        self.scope_face.setChecked(True)
        self.scope_group = QButtonGroup(self)
        self.scope_group.addButton(self.scope_face)
        self.scope_group.addButton(self.scope_brush)
        scope_row.addWidget(self.scope_face)
        scope_row.addWidget(self.scope_brush)
        scope_row.addStretch(1)
        head.addLayout(scope_row, 2, 1)
        # Apply: the texture selected in the Asset Browser put on the target
        # -- this face or the whole brush, as the buttons beside it say --
        # under Pick and GUI, as wide as the two.
        self.apply_tex_btn.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        head.addWidget(self.apply_tex_btn, 2, 2, 1, 2)
        outer.addLayout(head)

        outer.addWidget(self._separator())

        # --- Value / Step grid ---
        grid = QGridLayout()
        grid.setColumnStretch(1, 1)
        grid.addWidget(self._dim(QLabel("Value")), 0, 1)
        grid.addWidget(self._dim(QLabel("Step")), 0, 3)
        outer.addLayout(grid)

        self.hshift, self.hshift_step = self._add_row(
            grid, 1, "Horizontal shift", -8192.0, 8192.0, 3, 0.0, 0.125, 'shift')
        self.vshift, self.vshift_step = self._add_row(
            grid, 2, "Vertical shift", -8192.0, 8192.0, 3, 0.0, 0.125, 'shift')
        self.hstretch, self.hstretch_step = self._add_row(
            grid, 3, "Horizontal scale", -64.0, 64.0, 3, 1.0, 0.5, 'scale')
        self.vstretch, self.vstretch_step = self._add_row(
            grid, 4, "Vertical scale", -64.0, 64.0, 3, 1.0, 0.5, 'scale')
        # One field, no Step of its own: a texture has a rotation, not a
        # rotation and an increment to nudge it by.  The arrows still move in
        # ROTATE_STEP degrees, and that is what Match Grid snaps to.
        self.rotate = self._add_row(
            grid, 5, "Rotate", -360.0, 360.0, 2, 0.0, self.ROTATE_STEP, 'angle',
            step=False)
        self.rotate.setSuffix("\u00b0")
        self.rotate.setToolTip(
            "Rotation of the texture on the target, in degrees.\n"
            "Applies to this face or every face of the brush, as the "
            "Apply to setting says.")

        outer.addWidget(self._separator())

        # --- Fit: span the face a given number of times ---
        fit_row = QHBoxLayout()
        fit_label = QLabel("Fit")
        fit_label.setToolTip("Times the texture repeats when the Asset Browser's "
                             "FIT button (or Shift+5) fits it to the face")
        fit_row.addWidget(fit_label)
        self.fit_w = QDoubleSpinBox()
        self.fit_w.setRange(0.01, 256.0)
        self.fit_w.setDecimals(2)
        self.fit_w.setValue(1.0)
        self.fit_w.setToolTip("Times the texture repeats across the face")
        self.fit_h = QDoubleSpinBox()
        self.fit_h.setRange(0.01, 256.0)
        self.fit_h.setDecimals(2)
        self.fit_h.setValue(1.0)
        self.fit_h.setToolTip("Times the texture repeats up the face")
        fit_row.addWidget(QLabel("W"))
        fit_row.addWidget(self.fit_w)
        fit_row.addWidget(QLabel("H"))
        fit_row.addWidget(self.fit_h)
        fit_row.addStretch(1)
        outer.addLayout(fit_row)

        # --- Projection + tidy-up buttons, in one grid so each column lines
        # up: Natural / Axial / Match Grid over Flip H / Flip V / FIT ---
        proj_row = QGridLayout()
        self.natural_btn = QPushButton("Natural")
        self.natural_btn.setCheckable(True)
        self.natural_btn.setToolTip(
            "One texel per world unit — the texture at its own size, neither\n"
            "stretched nor squashed, whatever the face's dimensions.\n"
            "Stays on: resizing the brush reveals more texture instead of\n"
            "stretching it.  Setting a scale by hand switches it off.")
        self.natural_btn.clicked.connect(self._toggle_natural)
        proj_row.addWidget(self.natural_btn, 0, 0)

        self.axial_btn = QPushButton("Axial")
        self.axial_btn.setToolTip(
            "Back to a plain world-axis projection at natural size, dropping\n"
            "any texture rotation the face picked up from turning its brush")
        self.axial_btn.clicked.connect(self._apply_axial)
        proj_row.addWidget(self.axial_btn, 0, 1)

        self.match_grid_btn = QPushButton("Match Grid")
        self.match_grid_btn.setToolTip("Snap every value to its Step increment")
        self.match_grid_btn.clicked.connect(self._match_grid)
        proj_row.addWidget(self.match_grid_btn, 0, 2)

        flip_row = proj_row
        self.flip_h_btn = QPushButton("Flip H")
        self.flip_h_btn.setToolTip("Mirror the texture horizontally")
        self.flip_h_btn.clicked.connect(lambda: self._flip(horizontal=True))
        flip_row.addWidget(self.flip_h_btn, 1, 0)
        self.flip_v_btn = QPushButton("Flip V")
        self.flip_v_btn.setToolTip("Mirror the texture vertically")
        self.flip_v_btn.clicked.connect(lambda: self._flip(vertical=True))
        flip_row.addWidget(self.flip_v_btn, 1, 1)
        # FIT: the Asset Browser's FIT (MainWindow.fit_textures) -- W x H
        # repeats of the texture across the face, from the spinners above.
        self.fit_btn = QPushButton("FIT")
        self.fit_btn.setToolTip(
            "Fit the texture to the face: W times across it and H times up\n"
            "it (the Fit values above). The same as FIT in the Asset Browser.")
        self.fit_btn.clicked.connect(self._fit)
        flip_row.addWidget(self.fit_btn, 1, 2)
        proj_row.setColumnStretch(3, 1)
        outer.addLayout(proj_row)

    def _fit(self):
        """FIT, as the Asset Browser's FIT button does it."""
        fit = getattr(self.editor, 'fit_textures', None)
        if fit is None or fit():
            return
        toast = getattr(self.editor, 'show_toast', None)
        if toast is not None:
            toast("Fit: select a brush or pick a face first")

    @staticmethod
    def _dim(widget):
        widget.setStyleSheet("color: #888;")
        return widget

    @staticmethod
    def _separator():
        line = QFrame()
        line.setFrameShape(QFrame.HLine)
        line.setFrameShadow(QFrame.Sunken)
        return line

    def _add_row(self, grid, row, label, vmin, vmax, decimals, default,
                 default_step, field, step=True):
        """One labelled value, with an editable Step beside it unless ``step``.

        A stepless row spans the Step column instead of leaving it empty, so
        the field reads as the single control it is.
        """
        grid.addWidget(QLabel(label), row, 0)

        value = QDoubleSpinBox()
        value.setRange(vmin, vmax)
        value.setDecimals(decimals)
        value.setValue(default)
        value.setSingleStep(default_step)
        if label == "Rotate":
            value.setWrapping(True)
        value.valueChanged.connect(lambda _v, f=field: self._on_value_changed(f))
        if not step:
            grid.addWidget(value, row, 1, 1, 3)
            return value
        grid.addWidget(value, row, 1)

        step = QDoubleSpinBox()
        step.setRange(0.001, 1000.0)
        step.setDecimals(decimals)
        step.setValue(default_step)
        # Editing the Step live-updates the value spin's increment.
        step.valueChanged.connect(lambda v, val=value: val.setSingleStep(v))
        grid.addWidget(step, row, 3)

        return value, step

    # ------------------------------------------------------------------ #
    # Public API                                                          #
    # ------------------------------------------------------------------ #
    def set_target(self, brush, face_key, raise_window=True, reveal=True):
        """Bind the inspector to a face, or to nothing, and show it.

        ``brush`` of None leaves the panel open with its controls disabled,
        which is what opening it before anything is selected looks like.

        ``raise_window`` is False when the editor re-binds the panel behind
        the user's back -- following a selection change, say -- since taking
        the focus away from the viewport on every click would be intolerable.

        ``reveal`` is False for a re-bind that must not change whether the
        panel is open at all: undo/redo re-point it at the rebuilt brush, and
        a panel the user closed must stay closed.
        """
        self.target = (brush, face_key) if brush is not None else None
        self._fill_face_combo()
        self.refresh_from_face()
        if not reveal and not self.isVisible():
            return
        self.show()
        if raise_window:
            self.raise_()
            self.activateWindow()

    @staticmethod
    def face_display_name(face_key):
        """What a face is called in the picker."""
        if face_key.startswith('#'):
            return 'cut face %s' % face_key[1:]
        return face_key

    def _fill_face_combo(self):
        """List the target brush's faces, with the bound one selected."""
        if not self.target:
            self.face_combo.blockSignals(True)
            self.face_combo.clear()
            self.face_combo.blockSignals(False)
            return
        brush, face_key = self.target
        keys = ft.face_keys(brush)
        if face_key not in keys:        # a face the brush no longer has
            keys = list(keys) + [face_key]

        current = [self.face_combo.itemData(i)
                   for i in range(self.face_combo.count())]
        self.face_combo.blockSignals(True)
        try:
            if current != list(keys):
                self.face_combo.clear()
                for key in keys:
                    self.face_combo.addItem(self.face_display_name(key), key)
            index = self.face_combo.findData(face_key)
            if index >= 0:
                self.face_combo.setCurrentIndex(index)
        finally:
            self.face_combo.blockSignals(False)

    def _on_face_picked(self, index):
        """Re-bind to the face chosen in the picker, same brush."""
        if self._loading or index < 0 or not self.target:
            return
        key = self.face_combo.itemData(index)
        if key is None:
            return
        brush, current = self.target
        if key == current:
            return
        self.target = (brush, key)
        self.refresh_from_face()
        self._remember_target()

    def _remember_target(self):
        """Make the picked face the editor's current one.

        ``face_texture_target`` is what Page Up / Page Down rotates when no
        face is hovered, and what reopening the panel binds to.  Picking a
        face here is choosing what to work on, so it should move that too --
        the viewport's own hover state is left alone, being the mouse's to
        set.

        Set unconditionally: the editor creates the attribute on demand and
        reads it back through getattr, so guarding on hasattr would skip the
        very first pick.
        """
        self.editor.face_texture_target = self.target

    def target_faces(self):
        """The (brush, face key) pairs the current controls apply to.

        One face in "This face" scope; every face of every selected brush in
        "Whole brush" scope, so a wall can be textured in a single gesture.
        """
        if not self.target:
            return []
        brush, face_key = self.target
        if self.scope_face.isChecked():
            return [(brush, face_key)]
        brushes = [brush]
        selected = self.editor._selected_brushes
        if selected is not None:
            chosen = [b for b in selected() if isinstance(b, dict)]
            if brush in chosen:
                brushes = chosen
        return [(b, key) for b in brushes for key in ft.face_keys(b)]

    # ------------------------------------------------------------------ #
    # Reading                                                             #
    # ------------------------------------------------------------------ #
    def refresh_from_face(self):
        """Reload every field from the bound face's stored transform.

        With nothing bound -- the panel opened before anything was selected
        -- the fields go blank and the controls grey out, rather than showing
        the last face's numbers as though they were still live.
        """
        self._set_editable(bool(self.target))
        if not self.target:
            self._loading = True
            try:
                self.tex_label.setText('(none)')
                for spin in (self.hshift, self.vshift, self.rotate):
                    spin.setValue(0.0)
                for spin in (self.hstretch, self.vstretch):
                    spin.setValue(1.0)
                self.natural_btn.setChecked(False)
            finally:
                self._loading = False
            self._sync_gui_button()
            return
        brush, face_key = self.target
        transform = ft.get_transform(
            brush, face_key,
            texture_size=self._texture_size(
                ft.get_transform(brush, face_key)['texture']))
        self._loading = True
        try:
            self.tex_label.setText(transform['texture'] or '(none)')
            self._fill_face_combo()
            self.hshift.setValue(transform['shift'][0])
            self.vshift.setValue(transform['shift'][1])
            self.hstretch.setValue(transform['scale'][0])
            self.vstretch.setValue(transform['scale'][1])
            self.rotate.setValue(transform['angle'])
            self.natural_btn.setChecked(transform['natural'])
        finally:
            self._loading = False
        self._sync_gui_button()

    def _sync_gui_button(self):
        """GUI is live only while the face is painted with tools/gui; it is
        ghosted otherwise (and with no face)."""
        from engine import gui_surface
        shown = False
        if self.target:
            brush, face_key = self.target
            shown = gui_surface.is_gui_texture(gui_surface.face_texture(brush, face_key))
        self.gui_btn.setEnabled(shown)

    def _edit_gui(self):
        if not self.target:
            return
        from editor.gui_editor import open_gui_editor
        brush, face_key = self.target
        open_gui_editor(self.editor, brush, face_key)

    def _set_editable(self, editable):
        """Grey out everything that needs a face when there is not one.

        FACE stays live: turning Face Mode on is exactly how a user with
        nothing selected goes and picks a face to edit.
        """
        for widget in (self.apply_tex_btn, self.face_combo,
                       self.scope_face, self.scope_brush,
                       self.hshift, self.vshift, self.hstretch, self.vstretch,
                       self.rotate, self.hshift_step, self.vshift_step,
                       self.hstretch_step, self.vstretch_step,
                       self.fit_w, self.fit_h,
                       self.natural_btn, self.axial_btn, self.match_grid_btn,
                       self.flip_h_btn, self.flip_v_btn, self.fit_btn):
            widget.setEnabled(editable)

    def sync_face_mode(self, active):
        """Face Mode was switched on or off (the Asset Browser's FACE button,
        Pick, Esc, a shortcut): remembered, so that closing the panel can
        leave it, and shown on Pick."""
        self.face_mode_on = bool(active)
        if self.pick_btn.isChecked() != self.face_mode_on:
            self.pick_btn.blockSignals(True)
            self.pick_btn.setChecked(self.face_mode_on)
            self.pick_btn.blockSignals(False)

    def _on_pick_clicked(self, checked):
        """Pick: hand the toggle to the editor's Face Mode, as FACE does."""
        toggle = getattr(self.editor, 'toggle_face_mode', None)
        if toggle is not None:
            toggle(bool(checked))

    def keyPressEvent(self, event):
        """Escape backs out of a mode; it never closes the panel.

        A QDialog rejects itself on Escape, so pressing it to leave Face Mode
        shut this window instead — and since the panel holds the only FACE
        toggle, the mode and the way out of it disappeared together.  Escape
        now does here exactly what it does in a viewport, and the panel is
        closed the ways it always was: T, Shift+S, or its close button.
        """
        if event.key() == Qt.Key_Escape:
            handler = self.editor.handle_escape
            if handler is not None:
                handler()
            event.accept()
            return
        if self.arrow_key(event):
            event.accept()
            return
        is_fit = getattr(self.editor, 'is_fit_key', None)
        if is_fit is not None and is_fit(event) and self.target:
            self.editor.fit_textures()
            event.accept()
            return
        super().keyPressEvent(event)

    #: Keys that rotate the selected face's texture with Shift held, and the
    #: way each turns it (Page Up is +1); without Shift they nudge it.
    ARROW_TURNS = {Qt.Key_Right: 1, Qt.Key_Up: 1, Qt.Key_Left: -1, Qt.Key_Down: -1}

    def arrow_key(self, event):
        """The arrow keys on the selected face: Shift+arrow rotates its
        texture 90 degrees (Shift+Right/Up as Page Up, Shift+Left/Down as
        Page Down -- for keyboards without those keys); a plain arrow nudges
        it by the Step beside its shift (Left/Right horizontally, Up/Down
        vertically). Returns whether the key was taken: only arrows, with no
        modifier but Shift, while a face is selected."""
        key = event.key()
        if key not in self.ARROW_TURNS or not self.target:
            return False
        # macOS marks the arrow keys as keypad keys.
        modifiers = event.modifiers() & ~Qt.KeypadModifier
        if modifiers & ~Qt.ShiftModifier:
            return False
        if modifiers & Qt.ShiftModifier:
            rotate = getattr(self.editor, 'rotate_textures', None)
            if rotate is not None:
                rotate(self.ARROW_TURNS[key])
            return True
        if key in (Qt.Key_Left, Qt.Key_Right):
            field, step = self.hshift, self.hshift_step.value()
        else:
            field, step = self.vshift, self.vshift_step.value()
        field.setValue(field.value() + self.ARROW_TURNS[key] * step)
        return True

    def hideEvent(self, event):
        """Closing the panel leaves Face Mode behind with it.

        Face Mode picks the face this panel edits: with the panel gone the
        cursor would stay a crosshair and clicks keep texturing faces with
        nothing showing why.  Covers closing and hiding alike, since
        ``hide()`` never raises a close event.
        """
        if self.face_mode_on:
            self.face_mode_on = False
            toggle = self.editor.toggle_face_mode
            if toggle is not None:
                toggle(False)
        # Closing releases the selected face: reopened, the panel binds to
        # whatever is chosen then.
        self.target = None
        self._close_undo_burst()
        super().hideEvent(event)
        update = getattr(self.editor, 'update_views', None)
        if update is not None:
            update()            # the face's highlight goes with it

    def _sync_natural_button(self):
        """Keep the Natural toggle showing the bound face's actual mode."""
        if not self.target:
            return
        wanted = ft.is_natural(*self.target)
        if self.natural_btn.isChecked() != wanted:
            self.natural_btn.blockSignals(True)
            self.natural_btn.setChecked(wanted)
            self.natural_btn.blockSignals(False)

    def _texture_size(self, name):
        """Pixel size of a texture, read from its header and cached."""
        if not name:
            return ft.DEFAULT_TEXTURE_SIZE
        cached = self._texture_sizes.get(name)
        if cached is not None:
            return cached
        size = ft.DEFAULT_TEXTURE_SIZE
        root = self.editor.root_dir
        path = os.path.join(root, 'assets', 'textures', name)
        from engine.asset_qt import image_size
        read = image_size(path)              # loose, or in textures.fiopak
        if read.isValid() and read.width() > 0 and read.height() > 0:
            size = (read.width(), read.height())
        self._texture_sizes[name] = size
        return size

    # ------------------------------------------------------------------ #
    # Undo coalescing                                                     #
    # ------------------------------------------------------------------ #
    def _begin_undo_burst(self):
        """Open one checkpoint for a run of edits, and keep it open."""
        if not self._undo_open:
            self.editor.save_state()
            self._undo_open = True
        self._undo_idle.start()

    def _close_undo_burst(self):
        self._undo_open = False

    def _commit(self):
        """Push the change to the views and mark the map dirty."""
        self.editor.unsaved_changes = True

        # The Surface Inspector can edit a picked face whose brush is not in
        # the editor's object selection. Pass the actual affected brushes so
        # RenderTable invalidates the correct cold rows.
        targets = self.target_faces()
        dirty_brushes = list({id(brush): brush for brush, _ in targets}.values())
        if dirty_brushes:
            self.editor.state.mark_lighting_dirty(dirty_brushes)
        else:
            self.editor.state.mark_lighting_dirty()

        self.editor.update_views()

    # ------------------------------------------------------------------ #
    # Editing                                                             #
    # ------------------------------------------------------------------ #
    def _on_value_changed(self, field=None):
        if self._loading or not self.target:
            return
        self._begin_undo_burst()
        # Only what was edited is written. The panel shows one face's
        # numbers; in "Whole brush" scope, writing all three to every face
        # meant that nudging the shift gave every face this face's rotation
        # and scale as well -- two faces could not keep different rotations.
        shift = (self.hshift.value(), self.vshift.value()) \
            if field in (None, 'shift') else None
        scale = (self.hstretch.value(), self.vstretch.value()) \
            if field in (None, 'scale') else None
        angle = self.rotate.value() if field in (None, 'angle') else None
        for brush, face_key in self.target_faces():
            ft.set_transform(brush, face_key, shift=shift, scale=scale,
                             angle=angle)
        self._commit()
        self._sync_natural_button()

    def _apply_selected_texture(self):
        """Put the Asset Browser's current texture on the target faces."""
        if not self.target:
            return
        browser = self.editor.asset_browser
        path = browser.get_selected_filepath() if browser is not None else None
        if not path:
            self.editor.show_toast("Select a texture first", is_error=True)
            return
        name = ft.texture_name(path)
        self._begin_undo_burst()
        textured = []
        for brush, face_key in self.target_faces():
            ft.set_transform(brush, face_key, texture=name)
            if not any(b is brush for b in textured):
                textured.append(brush)
        # A brush now clip on every face is a plain solid brush, whatever
        # it was (engine.brush_kinds.make_clip).
        settle = getattr(self.editor, 'settle_clip_brushes', None)
        if settle is not None:
            settle(textured)
        self._commit()
        self.refresh_from_face()

    def _apply_fit(self):
        """Stretch the texture to span each target face the given times."""
        if not self.target:
            return
        repeat = (self.fit_w.value(), self.fit_h.value())
        self._begin_undo_burst()
        for brush, face_key in self.target_faces():
            ft.apply_fit(brush, face_key, repeat)
        self._commit()
        self.refresh_from_face()

    def _toggle_natural(self):
        """Turn Natural mode on, or bake its current scale and turn it off.

        Switching off freezes whatever the face is drawing right now, so the
        texture does not jump — it simply stops tracking the face's size.
        """
        if not self.target:
            return
        wanted = self.natural_btn.isChecked()
        self._begin_undo_burst()
        for brush, face_key in self.target_faces():
            size = self._texture_size(ft.get_transform(brush, face_key)['texture'])
            if wanted:
                ft.apply_natural(brush, face_key, size)
            else:
                # An explicit scale write clears the mode for us.
                ft.set_transform(brush, face_key,
                                 scale=ft.natural_scale(brush, face_key, size))
        self._commit()
        self.refresh_from_face()

    def _apply_axial(self):
        """Drop back to a world-axis projection at natural size."""
        if not self.target:
            return
        self._begin_undo_burst()
        for brush, face_key in self.target_faces():
            size = self._texture_size(ft.get_transform(brush, face_key)['texture'])
            ft.apply_axial(brush, face_key, size)
        self._commit()
        self.refresh_from_face()

    def _flip(self, horizontal=False, vertical=False):
        if not self.target:
            return
        self._begin_undo_burst()
        for brush, face_key in self.target_faces():
            ft.flip(brush, face_key, horizontal=horizontal, vertical=vertical)
        self._commit()
        self.refresh_from_face()

    def _match_grid(self):
        """Snap each value to the nearest multiple of its own Step."""
        if not self.target:
            return
        steps = {
            'shift': (self.hshift_step.value(), self.vshift_step.value()),
            'scale': (self.hstretch_step.value(), self.vstretch_step.value()),
            'angle': self.rotate.singleStep(),
        }
        self._begin_undo_burst()
        for brush, face_key in self.target_faces():
            ft.match_grid(brush, face_key, steps)
        self._commit()
        self.refresh_from_face()
