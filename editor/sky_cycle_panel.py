"""The "Sky cycle" row of the primary PlayerStart's property page.

A map's sky cycle (:mod:`engine.sky_cycle`) is a ``sky_cycle`` property of
its primary PlayerStart: keyframes of the time of day, each with a sky
panorama, an HD look and how the map's lights are lit, that Play moves
through slowly. The row says what the map has and opens a dialog that edits
the value as JSON, checked as it is typed (``sky_cycle.problems``): it
cannot be stored while it has a problem.
"""

import json

from PyQt5.QtGui import QFontDatabase
from PyQt5.QtWidgets import (QDialog, QDialogButtonBox, QHBoxLayout, QLabel,
                             QPlainTextEdit, QPushButton, QVBoxLayout, QWidget)

from engine import sky_cycle

#: What the dialog offers when the map has no cycle yet: two keyframes, the
#: map's sky to a darker one, to be edited.
TEMPLATE = {
    "stage_seconds": sky_cycle.DEFAULT_STAGE_SECONDS,
    "loop": False,
    "ease": "smooth",
    "keyframes": [
        {"name": "Day", "hd": {"hd_exposure": 0.0},
         "lights": [{"match": "*", "intensity": 1.0}]},
        {"name": "Evening", "sky_image": "",
         "hd": {"hd_exposure": -0.5, "hd_tint": [214, 224, 255]},
         "lights": [{"match": "*", "intensity": 0.6}]},
    ],
}


def stored_value(properties):
    """The ``sky_cycle`` value stored in *properties* as a dict, or None."""
    value = (properties or {}).get(sky_cycle.PROPERTY)
    if isinstance(value, str):
        try:
            value = json.loads(value) if value.strip() else None
        except ValueError:
            return None
    return value if isinstance(value, dict) and value else None


def summary(properties):
    """One line on the cycle stored in *properties*, for the row."""
    value = stored_value(properties)
    if value is None:
        return "None"
    cycle = sky_cycle.parse(value)
    if cycle is None:
        return "Off" if value.get("enabled") is False else "Not readable"
    names = [k.name or str(i + 1) for i, k in enumerate(cycle.keyframes)]
    minutes = sky_cycle.duration(cycle) / 60.0
    end = "loops" if cycle.loop else "then holds"
    return "%s (%.1f min, %s)" % (" > ".join(names), minutes, end)


class SkyCycleDialog(QDialog):
    """Edit a sky cycle as JSON; OK only while it has no problem."""

    def __init__(self, value, parent=None):
        super().__init__(parent)
        self.setWindowTitle("Sky cycle")
        self.resize(640, 560)
        layout = QVBoxLayout(self)
        intro = QLabel(
            "Keyframes of the time of day, moved through slowly in Play: each "
            "has a sky_image, an \"hd\" look (hd_* values) and \"lights\" "
            "(a name pattern with a colour and an intensity multiplier). "
            "stage_seconds is the time from one keyframe to the next. "
            "In Play, the console's skycycle command speeds it up.")
        intro.setWordWrap(True)
        layout.addWidget(intro)
        self.text = QPlainTextEdit()
        self.text.setFont(QFontDatabase.systemFont(QFontDatabase.FixedFont))
        self.text.setPlainText(json.dumps(value if value is not None else TEMPLATE, indent=2))
        layout.addWidget(self.text, 1)
        self.problems = QLabel()
        self.problems.setWordWrap(True)
        self.problems.setStyleSheet("color: #e57373;")
        layout.addWidget(self.problems)
        self.buttons = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        self.buttons.accepted.connect(self.accept)
        self.buttons.rejected.connect(self.reject)
        layout.addWidget(self.buttons)
        self.text.textChanged.connect(self.check)
        self.check()

    def check(self):
        found = sky_cycle.problems(self.text.toPlainText())
        self.problems.setText("\n".join(found))
        self.buttons.button(QDialogButtonBox.Ok).setEnabled(not found)
        return found

    def value(self):
        return json.loads(self.text.toPlainText())


def build_sky_cycle_row(panel, form, thing):
    """Add the Sky cycle row for *thing* (the primary PlayerStart) to *form*.
    Edits go through the panel's ``update_object_prop`` (undo, journal)."""
    editor = panel.editor
    if editor.state.resolve_player_start() is not thing:
        return None
    widget = QWidget()
    row = QHBoxLayout(widget)
    row.setContentsMargins(0, 0, 0, 0)
    label = QLabel(summary(thing.properties))
    label.setWordWrap(True)
    label.setToolTip(
        "The time of day passing slowly in Play: the sky panorama, the HD "
        "look and the lights moving from one keyframe to the next.")
    edit_button = QPushButton("Edit...")
    clear_button = QPushButton("Clear")
    clear_button.setEnabled(stored_value(thing.properties) is not None)

    def store(value):
        # Each edit is its own undo step (not merged like a slider's drag).
        close = getattr(panel, "_close_shared_edit_burst", None)
        if close is not None:
            close()
        panel.update_object_prop(sky_cycle.PROPERTY, value)
        label.setText(summary(thing.properties))
        clear_button.setEnabled(stored_value(thing.properties) is not None)

    def edit():
        dialog = SkyCycleDialog(stored_value(thing.properties), panel)
        if dialog.exec_() == QDialog.Accepted:
            store(dialog.value())

    edit_button.clicked.connect(edit)
    clear_button.clicked.connect(lambda: store(""))
    row.addWidget(label, 1)
    row.addWidget(edit_button)
    row.addWidget(clear_button)
    form.addRow(QLabel("Sky cycle:"), widget)
    panel._widgets["player_start_sky_cycle"] = label
    panel._widgets["player_start_sky_cycle_edit"] = edit_button
    panel._widgets["player_start_sky_cycle_clear"] = clear_button
    return widget


def move_to_primary(old, new):
    """Give the new primary PlayerStart *new* the cycle of the old one,
    *old*, when it has none of its own. Returns whether anything moved."""
    if old is None or old is new or stored_value(old.properties) is None:
        return False
    if stored_value(new.properties) is None:
        new.properties[sky_cycle.PROPERTY] = old.properties[sky_cycle.PROPERTY]
    old.properties.pop(sky_cycle.PROPERTY, None)
    return True
