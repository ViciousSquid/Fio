"""The "Colour from texture" rows of a Light's or Light Volume's page.

A light can take its colour from a picture -- usually an animated GIF on a
screen's brushes -- in Play (engine.texture_light): the texture, the part of
it measured (``colour_region``, u0 v0 u1 v1) and a gain. Edits go through
the panel's ``update_object_prop`` (undo, journal, shared selection).
"""

import os

from PyQt5.QtWidgets import (QDoubleSpinBox, QHBoxLayout, QLabel, QLineEdit,
                             QMessageBox, QPushButton, QWidget)

from engine import texture_light

TEXTURES = "assets/textures/"


def texture_name(path):
    """The name a brush face would give the picture at *path* (relative to
    ``assets/textures``), or None when it is not under it."""
    normal = str(path or "").replace("\\", "/")
    marker = normal.find(TEXTURES)
    if marker < 0:
        return None
    return normal[marker + len(TEXTURES):] or None


def build_texture_colour_rows(panel, form, thing):
    """Add the rows for *thing* (a Light or LightVolume) to *form*."""
    props = thing.properties
    value = str(props.get(texture_light.PROPERTY) or "")

    widget = QWidget()
    row = QHBoxLayout(widget)
    row.setContentsMargins(0, 0, 0, 0)
    line = QLineEdit(value)
    line.setReadOnly(True)
    line.setPlaceholderText("Its own colour")
    line.setToolTip(
        "In Play the light takes the colour this picture shows -- frame by\n"
        "frame for an animated GIF, in step with it on the brushes -- times\n"
        "the gain, tinted by the light's own colour (white: as it is).\n"
        "The light's intensity stays its own.")
    browse = QPushButton("Browse...")
    browse.setFixedWidth(80)
    clear = QPushButton("Clear")
    clear.setFixedWidth(50)
    widgets = {}

    def refresh_enabled():
        on = bool(str(thing.properties.get(texture_light.PROPERTY) or ""))
        clear.setEnabled(on)
        for spin in widgets.values():
            spin.setEnabled(on)

    def choose():
        from editor.asset_dialog import get_open_asset_file
        from editor.property_editor import _project_root
        start = os.path.join(_project_root(), "assets", "textures")
        path, _ = get_open_asset_file(panel, "Select Texture", start,
                                      "Images (*.gif *.png *.jpg *.jpeg *.bmp *.tga *.webp)")
        if not path:
            return
        name = texture_name(path)
        if name is None:
            QMessageBox.warning(panel, "Colour from texture",
                                "Pick a texture inside assets/textures.")
            return
        panel.update_object_prop(texture_light.PROPERTY, name)
        line.setText(name)
        refresh_enabled()

    def remove():
        panel.update_object_prop(texture_light.PROPERTY, "")
        line.setText("")
        refresh_enabled()

    browse.clicked.connect(choose)
    clear.clicked.connect(remove)
    row.addWidget(line, 1)
    row.addWidget(browse)
    row.addWidget(clear)
    form.addRow(QLabel("Colour from texture:"), widget)

    region = texture_light.region_of(props.get(texture_light.REGION)) or (0.0, 0.0, 1.0, 1.0)
    area = QWidget()
    boxes = QHBoxLayout(area)
    boxes.setContentsMargins(0, 0, 0, 0)
    spins = []
    for index, label in enumerate(("u0", "v0", "u1", "v1")):
        spin = QDoubleSpinBox()
        spin.setRange(0.0, 1.0)
        spin.setSingleStep(0.05)
        spin.setDecimals(3)
        spin.setPrefix(label + " ")
        spin.setValue(region[index])
        spin.setToolTip("The part of the picture measured: u across from its left, "
                        "v down from its top (0..1).")
        spins.append(spin)
        boxes.addWidget(spin)
        widgets["region_%d" % index] = spin

    def set_region(_value=None):
        values = [round(s.value(), 3) for s in spins]
        stored = texture_light.region_of(values)
        panel.update_object_prop(texture_light.REGION, list(stored) if stored else "")

    for spin in spins:
        spin.valueChanged.connect(set_region)
    form.addRow(QLabel("Texture region:"), area)

    gain = QDoubleSpinBox()
    gain.setRange(0.0, texture_light.MAX_GAIN)
    gain.setSingleStep(0.1)
    gain.setDecimals(2)
    gain.setValue(texture_light.gain_of(props.get(texture_light.GAIN, 1.0)))
    gain.setToolTip("Multiplies the picture's mean colour (a dark picture lights "
                    "little at 1). A colour past full keeps its hue.")
    gain.valueChanged.connect(lambda v: panel.update_object_prop(texture_light.GAIN,
                                                                 round(float(v), 3)))
    widgets["gain"] = gain
    form.addRow(QLabel("Texture colour gain:"), gain)

    panel._widgets["light_colour_texture"] = line
    panel._widgets["light_colour_texture_browse"] = browse
    panel._widgets["light_colour_texture_clear"] = clear
    for key, spin in widgets.items():
        panel._widgets["light_colour_texture_" + key] = spin
    refresh_enabled()
    return widget
