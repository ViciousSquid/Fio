from engine.asset_qt import load_icon
import copy
import functools
import math
import re
import json
from types import SimpleNamespace
import os
from PyQt5.QtWidgets import (QWidget, QVBoxLayout, QLabel, QLineEdit, QSpinBox,
                             QFormLayout, QCheckBox, QComboBox, QPushButton,
                             QHBoxLayout, QColorDialog, QFileDialog, QGridLayout,
                             QToolButton, QSlider, QTabWidget, QGroupBox, QScrollArea,
                             QFrame, QDoubleSpinBox, QSizePolicy,
                             QTableWidget, QTableWidgetItem, QMessageBox)
from PyQt5.QtCore import Qt, QTimer, pyqtSignal
from PyQt5.QtGui import QColor, QIcon
from PyQt5 import sip
from engine.items import ITEM_IDS
from engine.pickup_look import is_lit as pickup_is_lit
from engine.effect_entity import (EFFECT_TYPES, EMITTER_NONE, EMITTER_PRESETS,
                                  EMITTER_SCALE_RANGE, EXPLOSION_DEFAULT_EMITTER,
                                  PARTICLES_DEFAULT_EMITTER,
                                  PARTICLES_DEFAULT_SIZE)
from engine.explosions import returns_after_explosion
from engine.physics.rules import HEAVY_MASS, MIN_MASS, STANDARD_MASS
from engine.prop_entity import (MODEL_PRESETS, OIL_BARREL_VARIANTS, oil_barrel_variant,
                                 model_preset_name, model_settings,
                                 normalise_collect_type,
                                 PHYSICS_ONLY_FLAGS as _PHYSICS_ONLY_FLAGS,
                                 is_physics_prop as _is_physics_prop,
                                 is_physics_setting as _is_physics_setting,
                                 PROP_PHYSICS_COLLISION_SHAPE,
                                 physics_collision_shape,
                                 rescale_mass)
from editor.things import (Thing, Light, Effect, Prop, Monster, Speaker,
                           LogicGate, PathNode, LogicCamera, LogicSpawner, Portal,
                           LogicState, PlayerStart, LevelChanger, Decal, Shake,
                           LightVolume)
from editor.terrain_selection import TerrainHandle
from engine import player_starts as start_rules
from editor import state_values as _sv
from editor.sky_assets import store_sky_image_in_project
# Every Browse button picks from Fio's filesystem: loose files and the
# ones packed in mounted .fiopak archives (editor/asset_dialog.py).
from editor.asset_dialog import get_open_asset_file
from editor.portal_links import sync_group_to
from engine.brush_geometry import GEO_RUNTIME_KEYS
from engine.monster_constants import MONSTER_VARIANTS
from engine.constants import (WATER_FLOW_DIRECTIONS, WATER_FLOW_SPEED_MAX,
                              WATER_FLOW_SPEED_MIN, water_flow_speed, water_high_quality)
from editor.tooltips import set_tooltips_enabled
from editor.form_layout import configure_property_forms

def item_choices(definitions):
    """``[(label, item id)]`` for every item slot, by its user-facing name.

    Shared by the Prop panel's builder and its refresh so the two cannot drift
    apart. Two items given the same name are told apart by their id.
    """
    names = [(definitions.name(item_id), item_id) for item_id in ITEM_IDS]
    counts = {}
    for name, _ in names:
        counts[name] = counts.get(name, 0) + 1
    return [(f"{name} ({item_id})" if counts[name] > 1 else name, item_id)
            for name, item_id in names]


def _plugin_to_float(text):
    try:
        return float(text)
    except (TypeError, ValueError):
        return 0.0


def _plugin_section_header(text):
    lbl = QLabel(text.upper())
    font = lbl.font()
    font.setBold(True)
    font.setLetterSpacing(font.PercentageSpacing, 108)
    lbl.setFont(font)
    lbl.setStyleSheet(
        "color:#F08000; border:none; border-bottom:1px solid #555;"
        "margin-top:8px; padding:3px 0 2px 0;")
    return lbl


def _plugin_widget_for_spec(editor_self, spec, value):
    t = (getattr(spec, "type", "string") or "string").lower()
    name = spec.name

    if t == "enum" and spec.choices:
        choices = [str(choice) for choice in spec.choices]
        default = spec.default if spec.default is not None else choices[0]
        current = str(value if value is not None else default)
        if current not in choices:
            choices = [current] + choices
        return _make_combo(
            choices,
            current,
            lambda text, key=name: editor_self.update_object_prop(key, text),
        )

    if t == "bool":
        checked = (
            value if isinstance(value, bool)
            else str(value).strip().lower() in ("1", "true", "yes", "on")
        )
        return _make_checkbox(
            "",
            checked,
            lambda checked, key=name:
            editor_self.update_object_prop(key, checked),
        )

    if t == "int":
        lo = int(spec.min) if spec.min is not None else -99999
        hi = int(spec.max) if spec.max is not None else 99999
        try:
            current = int(float(value))
        except (TypeError, ValueError):
            current = int(spec.default) if isinstance(spec.default, (int, float)) else 0
        spin = _make_spin(current, lo, hi)
        spin.editingFinished.connect(
            lambda widget=spin, key=name:
            editor_self.update_object_prop(key, widget.value()))
        return spin

    if t == "float":
        edit = QLineEdit("" if value is None else str(value))
        edit.editingFinished.connect(
            lambda widget=edit, key=name:
            editor_self.update_object_prop(key, _plugin_to_float(widget.text())))
        return edit

    edit = QLineEdit("" if value is None else str(value))
    edit.editingFinished.connect(
        lambda widget=edit, key=name:
        editor_self.update_object_prop(key, widget.text()))
    return edit


def _render_plugin_schema_rows(editor_self, form, thing, specs):
    hidden = {"name", "id", "type", "_io_connections"}
    hidden.update(getattr(thing, "EDITOR_HIDDEN_PROPERTIES", ()) or ())
    covered = set()
    current_group = None

    for spec in specs:
        if spec.name in hidden:
            continue
        covered.add(spec.name)
        group = getattr(spec, "group", "") or ""
        if group and group != current_group:
            current_group = group
            form.addRow(_plugin_section_header(group))
        value = thing.properties.get(spec.name, spec.default)
        label = (spec.label or spec.name.replace("_", " ").title()) + ":"
        widget = _plugin_widget_for_spec(editor_self, spec, value)
        if getattr(spec, "help", ""):
            widget.setToolTip(spec.help)
        form.addRow(label, widget)

    uncovered = [
        (key, value)
        for key, value in sorted(thing.properties.items())
        if key not in hidden and key not in covered
    ]
    if uncovered and current_group is not None:
        form.addRow(_plugin_section_header("Other"))

    for key, value in uncovered:
        label = key.replace("_", " ").title() + ":"
        if isinstance(value, bool):
            widget = _make_checkbox(
                "",
                value,
                lambda checked, field=key:
                editor_self.update_object_prop(field, checked),
            )
        elif isinstance(value, int):
            widget = _make_spin(value, -99999, 99999)
            widget.editingFinished.connect(
                lambda spin=widget, field=key:
                editor_self.update_object_prop(field, spin.value()))
        elif isinstance(value, float):
            widget = QLineEdit(str(value))
            widget.editingFinished.connect(
                lambda edit=widget, field=key:
                editor_self.update_object_prop(field, _plugin_to_float(edit.text())))
        else:
            widget = QLineEdit("" if value is None else str(value))
            widget.editingFinished.connect(
                lambda edit=widget, field=key:
                editor_self.update_object_prop(field, edit.text()))
        form.addRow(label, widget)


def _append_plugin_extra_fields(editor_self, form, thing, specs):
    for spec in specs:
        if spec.name in ("name", "id", "type", "_io_connections"):
            continue
        value = thing.properties.get(spec.name, spec.default)
        label = (spec.label or spec.name.replace("_", " ").title()) + ":"
        widget = _plugin_widget_for_spec(editor_self, spec, value)
        if getattr(spec, "help", ""):
            widget.setToolTip(spec.help)
        form.addRow(label, widget)


def _wire_plugin_lazy_section(section, factory, thing, label):
    state = {"built": False}

    def build(*_args):
        if state["built"]:
            return
        state["built"] = True
        try:
            inner = factory(thing)
        except Exception as exc:
            debug_log("Plugins", f"property section '{label}' failed ({exc})")
            return
        if inner is not None:
            section.addWidget(inner)

    section.toggle.toggled.connect(lambda checked: checked and build())
    if section.toggle.isChecked():
        build()


def _project_root() -> str:
    """Return Fio's project root independently of the process working directory."""
    return os.path.abspath(os.path.join(os.path.dirname(__file__), os.pardir))


def _truthy(value) -> bool:
    """A property flag that may be saved as a bool or a "true"/"false" str."""
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def _normalise_project_asset_path(path: object) -> str:
    """Return an authored asset path relative to Fio's project root.

    Asset paths are serialized with forward slashes on every platform.  The
    selected file may arrive from Qt with native separators, and Fio may have
    been launched with a working directory other than the project root.
    """
    raw = str(path or "").strip().replace("\\", "/")
    if not raw:
        return ""

    root = _project_root()
    native = raw.replace("/", os.sep)
    absolute = os.path.abspath(native)
    try:
        relative = os.path.relpath(absolute, root)
    except ValueError:
        # Different Windows drives cannot have a relative path; retain the
        # normalized absolute path so the renderer can still address it.
        relative = raw

    relative = relative.replace("\\", "/")
    if relative.startswith("./"):
        relative = relative[2:]
    return relative



try:
    from editor.debug_console import debug_log
except Exception:  # pragma: no cover - console unavailable (headless/import cycle)
    def debug_log(category, message):
        print(f"[{category}] {message}")

# I/O System imports
try:
    from editor.io_editor_widget import IOEditorWidget, IOInputsWidget
    from editor.io_system import get_entity_type_for_io, IO_REGISTRY
    from editor import io_system as _io_system
    IO_AVAILABLE = True
except ImportError:
    IO_AVAILABLE = False
    _io_system = None


# ────────────────────────────
# Centralised styles
# ────────────────────────────
class _Style:
    TAB_BAR = """
        QTabWidget::tab-bar { alignment: left; }
        QTabBar::tab:selected { background: #F08000; color: white; }
        QTabBar::tab { background: #425f5d; color: #ccc; padding: 5px 10px; border: 1px solid #333; }
        QTabBar::tab:hover { background: #5a7a82; }
    """
    SCROLL_V = """
        QScrollBar:vertical { width: 12px; background: #2b2b2b; border: none; margin: 0px; }
        QScrollBar::handle:vertical { background: #4b4d4d; min-height: 20px; border-radius: 0px; }
        QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0px; }
    """
    CHECKBOX = """
        QCheckBox::indicator:checked { background-color: #F08000; border: 1px solid #333; }
        QCheckBox::indicator:unchecked { background-color: #425f5d; border: 1px solid #333; }
        QCheckBox::indicator { width: 22px; height: 22px; }
    """
    # A brush kind another kind excludes is greyed out, not just inert: a
    # gravity volume ghosts Trigger, Mover, Door and Physics.
    BEHAVIOUR_CHECKBOX = CHECKBOX + """
        QCheckBox:disabled { color: #6a6a6a; }
        QCheckBox::indicator:disabled { background-color: #2e3837; border: 1px solid #3a3a3a; }
    """
    HEADER = "QLabel {{ background-color: {color}; color: white; font-weight: bold; padding: 8px 12px; border-radius: 0px; font-size: 12px; }}"
    SECTION = "QLabel { color: #F08000; font-weight: bold; padding: 4px 0px; border-bottom: 1px solid #F08000; margin-top: 8px; }"
    NAME_LBL = "QLabel { color: #e0e0e0; font-weight: bold; padding: 3px 0; border: none; }"
    NAME_INP = ("QLineEdit { background-color: #3c3f41; color: white; padding: 3px; "
                "border: 2px solid #8B5AC2; border-radius: 0px; } "
                "QLineEdit:focus { border: 2px solid #A875D6; background-color: #7B4AB9; }")
    TARGETED = ("QLabel { color: #00FF00; font-weight: bold; padding: 2px; "
                "background-color: #1a3d1a; border: 1px solid #00AA00; border-radius: 0px; }")
    ID_BTN = ("QPushButton { background-color: #3c3f41; color: white; min-width: 0px; padding: 3px; "
              "border: 2px solid #8B5AC2; border-radius: 0px; } "
              "QPushButton:hover { background-color: #7B4AB9; border: 2px solid #A875D6; } "
              "QPushButton:pressed { background-color: #5A2E96; }")
    ID_FIELD = ("QLineEdit { background-color: #6C3BAA; color: white; font-weight: bold; padding: 6px; "
                "border: 2px solid #8B5AC2; border-radius: 0px; font-family: 'Fio Mono'; } "
                "QLineEdit:focus { border: 2px solid #A875D6; background-color: #7B4AB9; }")

    @staticmethod
    def group_box(color: str, title_bg: str = "#2b3d3b") -> str:
        return (f"QGroupBox {{ font-weight: bold; color: {color}; border: 1px solid {color}; "
                f"border-radius: 0px; margin-top: 12px; padding-top: 8px; }}"
                f"QGroupBox::title {{ subcontrol-origin: margin; subcontrol-position: top left; left: 8px; "
                f"padding: 0 4px; background-color: {title_bg}; }}")

    # -- one shared style sheet --------------------------------------------
    #
    # A style sheet of its own on a control makes Qt build and match a
    # separate sheet for it as it is polished: about a quarter of building a
    # page. The panel's recurring looks are instead rules in ONE sheet, set
    # once on the PropertyEditor, each scoped to a dynamic property
    # (``fio="key"``) that :meth:`apply` sets on the control. Rules for the
    # control itself match it alone; rules for other kinds of widget (a tab
    # widget's tab bar) match its descendants, as its own sheet did.

    #: ``sheet text -> (key, Qt class name)`` for every shared look.
    _shared = {}

    @classmethod
    def register(cls, key, class_name, sheet):
        cls._shared[sheet] = (key, class_name)

    @classmethod
    def apply(cls, widget, sheet):
        """Give *widget* the look *sheet*: through the shared sheet when it is
        registered for this kind of widget, otherwise its own style sheet."""
        entry = cls._shared.get(sheet)
        if entry is not None and widget.inherits(entry[1]):
            widget.setProperty('fio', entry[0])
            if widget.testAttribute(Qt.WA_WState_Polished):
                # Already styled (a scroll area's own scroll bar): a property
                # set now is read only when the widget is polished again.
                style = widget.style()
                style.unpolish(widget)
                style.polish(widget)
            return
        widget.setStyleSheet(sheet)

    @classmethod
    def panel_sheet(cls):
        """The shared sheet: every registered look, scoped to its key."""
        rules = []
        for sheet, (key, class_name) in cls._shared.items():
            scope = f'{class_name}[fio="{key}"]'
            body = sheet.strip()
            if '{' not in body:                 # bare declarations: the widget itself
                rules.append(f'{scope} {{ {body} }}')
                continue
            for selectors, declarations in re.findall(r'([^{}]+)\{([^{}]*)\}', body):
                scoped = []
                for selector in selectors.split(','):
                    selector = selector.strip()
                    head = re.match(r'[A-Za-z_][A-Za-z0-9_]*', selector)
                    if head and head.group(0) == class_name:
                        scoped.append(scope + selector[head.end():])
                    else:
                        scoped.append(f'{scope} {selector}')
                rules.append(f'{", ".join(scoped)} {{{declarations}}}')
        return '\n'.join(rules)


# ────────────────────────────
# Widget factories
# ────────────────────────────
def _hbox(*widgets, stretch=True, margins=(0, 0, 0, 0), spacing=4) -> QHBoxLayout:
    """Helper to build a horizontal layout with common defaults."""
    lay = QHBoxLayout()
    lay.setContentsMargins(*margins)
    lay.setSpacing(spacing)
    for w in widgets:
        lay.addWidget(w)
    if stretch:
        lay.addStretch()
    return lay


def _make_slider(parent, value: float, range0: int, range1: int, fmt: str = "{:.2f}",
                 callback=None, tooltip: str = "") -> tuple[QSlider, QLabel]:
    """Return a slider + value-label pair wired to a callback."""
    slider = QSlider(Qt.Horizontal)
    slider.setRange(range0, range1)
    slider.setValue(int(value * (100 if range1 <= 100 else 1)))
    label = QLabel(fmt.format(value))
    if tooltip:
        slider.setToolTip(tooltip)

    def _on_change(v):
        real = v / (100 if range1 <= 100 else 1)
        label.setText(fmt.format(real))
        if callback:
            callback(real)

    slider.valueChanged.connect(_on_change)
    return slider, label


def _kg_text(mass) -> str:
    """*mass* (kilograms, as everything stores it) for a tooltip: '200 kg'."""
    return f"{float(mass):g} kg"


def _kg_spin(min_mass, mass) -> QDoubleSpinBox:
    """A Mass field, in kilograms: the stored mass, shown and taken as is."""
    spin = QDoubleSpinBox()
    spin.setRange(float(min_mass), 1.0e7)
    spin.setDecimals(1)
    spin.setSingleStep(1.0)
    spin.setSuffix(" kg")
    spin.setValue(float(mass))
    return spin


#: The Qt property naming the key a generic boolean's checkbox edits.
_BOOL_KEY_PROPERTY = "fio_prop_key"


def _make_checkbox(label: str, checked: bool, callback, style=None) -> QCheckBox:
    cb = QCheckBox(label)
    cb.setChecked(checked)
    if style:
        _Style.apply(cb, style)
    if callback is not None:
        cb.toggled.connect(callback)
    return cb


class ClickableComboBox(QComboBox):
    """QComboBox that toggles its dropdown on any click, not just the arrow."""

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            # Toggle popup: if already open, hide it; otherwise show it
            if self.view().isVisible():
                self.hidePopup()
            else:
                self.showPopup()
        else:
            super().mousePressEvent(event)


def _make_combo(items, current, callback=None, editable=False, tooltip="") -> "ClickableComboBox":
    c = ClickableComboBox()
    c.setEditable(editable)
    c.addItems(items)
    if current in items:
        c.setCurrentText(current)
    if callback:
        c.currentTextChanged.connect(callback)
    if tooltip:
        c.setToolTip(tooltip)
    return c


def _make_spin(value, range0, range1, suffix="", decimals=0, step=1, callback=None, tooltip=""):
    if decimals:
        s = QDoubleSpinBox()
        s.setDecimals(decimals)
        s.setSingleStep(step)
    else:
        s = QSpinBox()
        s.setSingleStep(step)
    s.setRange(range0, range1)
    # Qt spin boxes are backed by a C int/double; a property that somehow holds a
    # value outside the widget's range (e.g. a hand-edited or imported int beyond
    # 2**31) would raise OverflowError from setValue. Clamp defensively so a stray
    # value can never crash the property panel — the stored data is untouched
    # unless the user actually commits an edit.
    try:
        if value < range0:
            value = range0
        elif value > range1:
            value = range1
    except TypeError:
        value = range0
    s.setValue(value)
    if suffix:
        s.setSuffix(suffix)
    if tooltip:
        s.setToolTip(tooltip)
    if callback:
        s.valueChanged.connect(callback)
    return s


#: The five FIRE variants, as the Effect panel lists them.
FIRE_VARIANTS = tuple(
    (f"Fire {index:02d}", f"assets/textures/effects/fire{index:02d}.gif")
    for index in range(1, 6))
_FIRE_ICONS = {}


def _fire_icon(path):
    """A small still of a FIRE variant (its first frame), cached."""
    icon = _FIRE_ICONS.get(path)
    if icon is None:
        from PyQt5.QtGui import QPixmap
        pixmap = QPixmap(path)
        icon = QIcon(pixmap.scaled(36, 48, Qt.KeepAspectRatio, Qt.SmoothTransformation)
                     if not pixmap.isNull() else pixmap)
        if not pixmap.isNull():
            # A still that failed to load (the path is relative to the
            # project, and the working directory was elsewhere) is tried
            # again next time, not remembered blank for the session.
            _FIRE_ICONS[path] = icon
    return icon


def _fire_variant_combo(current_path, tooltip=""):
    """A chooser of the five FIRE variants, each shown by a still of it;
    an item's data is its GIF path."""
    from PyQt5.QtCore import QSize
    combo = QComboBox()
    combo.setIconSize(QSize(24, 32))
    for label, path in FIRE_VARIANTS:
        combo.addItem(_fire_icon(path), label, path)
    current = str(current_path or FIRE_VARIANTS[0][1]).replace("\\", "/")
    combo.setCurrentIndex(next(
        (i for i, (_, path) in enumerate(FIRE_VARIANTS) if path == current), 0))
    if tooltip:
        combo.setToolTip(tooltip)
    return combo


def _kv_suggestions(store):
    """Plugin-supplied preset keys for the LogicState editor (API 1.5.0).

    Fio offers none of its own; plugins register them through
    ``EditorAPI.register_kv_suggestions`` and this only collects what the
    plugin manager holds for *store*. ``[]`` when none are registered or the
    plugin system is unavailable.
    """
    try:
        from plugins.manager import get_manager
        return get_manager().kv_suggestions(store)
    except Exception as exc:
        debug_log("Plugins", f"LogicState key suggestions unavailable ({exc})")
        return []


class ClickableLineEdit(QLineEdit):
    clicked_while_empty = pyqtSignal()

    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton and not self.text().strip():
            self.clicked_while_empty.emit()
        super().mousePressEvent(event)

class CollapsibleSection(QWidget):
    """A titled, click-to-collapse container — keeps the property panel from
    being one long flat list. Add rows via :meth:`addLayout` / :meth:`addWidget`."""

    # Palette matches the application-wide dark theme (main.dark_stylesheet:
    # #3c3f41 controls, #555 borders, #e0e0e0 text) so the panel reads as one.
    HEADER = ("QToolButton { background:#3c3f41; color:#e0e0e0; font-weight:bold; "
              "border:1px solid #555; border-radius: 0px; padding:6px 8px; text-align:left; }"
              "QToolButton:hover { background:#4b4d4d; }")

    def __init__(self, title, expanded=True, count=0, parent=None):
        super().__init__(parent)
        v = QVBoxLayout(self)
        v.setContentsMargins(0, 4, 0, 0)
        v.setSpacing(0)
        self.toggle = QToolButton()
        label = f"{title}" + (f"  ({count})" if count else "")
        self.toggle.setText(label)
        self.toggle.setCheckable(True)
        self.toggle.setChecked(expanded)
        _Style.apply(self.toggle, self.HEADER)
        self.toggle.setToolButtonStyle(Qt.ToolButtonTextBesideIcon)
        self.toggle.setArrowType(Qt.DownArrow if expanded else Qt.RightArrow)
        self.toggle.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.content = QWidget(self)
        self.content_layout = QVBoxLayout(self.content)
        self.content_layout.setContentsMargins(8, 6, 4, 4)
        self.content_layout.setSpacing(4)
        self.content.setVisible(expanded)
        self.toggle.toggled.connect(self._on_toggled)
        v.addWidget(self.toggle)
        v.addWidget(self.content)

    def _on_toggled(self, checked):
        self.content.setVisible(checked)
        self.toggle.setArrowType(Qt.DownArrow if checked else Qt.RightArrow)

    def addLayout(self, lay):
        self.content_layout.addLayout(lay)

    def addWidget(self, w):
        self.content_layout.addWidget(w)



# The panel's recurring looks, shared through one sheet (_Style.apply).
for _key, _cls, _sheet in (
        ('check', 'QCheckBox', _Style.CHECKBOX),
        ('name_lbl', 'QLabel', _Style.NAME_LBL),
        ('name_inp', 'QLineEdit', _Style.NAME_INP),
        ('id_btn', 'QPushButton', _Style.ID_BTN),
        ('id_field', 'QLineEdit', _Style.ID_FIELD),
        ('targeted', 'QLabel', _Style.TARGETED),
        ('section', 'QLabel', _Style.SECTION),
        ('tabs', 'QTabWidget', _Style.TAB_BAR),
        ('scroll', 'QScrollBar', _Style.SCROLL_V),
        ('header', 'QToolButton', CollapsibleSection.HEADER)):
    _Style.register(_key, _cls, _sheet)
for _colour, _title in (
        ('#00BFFF', '#2b3d3b'), ('#00CED1', '#2b3d3b'), ('#26A69A', '#1a2f2d'),
        ('#42A5F5', '#1a2a3d'), ('#48D1CC', '#2b3d3b'), ('#87CEEB', '#2b3d3b'),
        ('#98FB98', '#2b3d3b'), ('#AB47BC', '#2a1a3d'), ('#B0C4DE', '#2b3d3b'),
        ('#F08000', '#2b3d3b'), ('#FFD700', '#2b3d3b')):
    _Style.register('group_%s_%s' % (_colour[1:], _title[1:]), 'QGroupBox',
                    _Style.group_box(_colour, _title))
del _key, _cls, _sheet, _colour, _title


def _collection_edit(handler):
    """A Prop collection control's handler: every edit it makes -- the sprite
    it shows included -- reaches only the selected prop_physics, never a plain
    Prop selected with them (:meth:`PropertyEditor.update_object_prop`)."""
    @functools.wraps(handler)
    def wrapper(self, *args, **kwargs):
        self._collection_edits += 1
        try:
            return handler(self, *args, **kwargs)
        finally:
            self._collection_edits -= 1
    return wrapper


class PropertyEditor(QWidget):
    #: Collection handlers running (:func:`_collection_edit`).
    _collection_edits = 0

    def __init__(self, editor):
        super().__init__()
        # The panel's recurring control looks, once (_Style.apply), rather
        # than a style sheet on each control of every page built.
        self.setStyleSheet(_Style.panel_sheet())
        self.editor = editor
        self.current_object = None
        self._populating = False
        self._widgets: dict[str, QWidget] = {}
        self._linked_key_collect = None
        self._linked_door_brush = None
        self.tab_widget = None

        # --- Rebuild avoidance -------------------------------------------
        # Building a panel means constructing several tabs' worth of widgets,
        # which is milliseconds of work.  set_object() is called after every
        # editor operation — including once per mouse-move during a rotate
        # drag — so most of those builds produce a panel identical to the one
        # already on screen.  _signature() captures everything the panel reads
        # from an object; an unchanged signature means there is nothing to
        # rebuild, and a page built earlier for another object can be put back
        # as it was instead of being built again.
        self._signature = None
        self._page = None                 # the QScrollArea currently shown
        self._page_cache = []             # [(obj, signature, page, state)], LRU

        # Parked pages stay children of this panel, hidden. Never reparented
        # to nothing: a widget with no parent is a top-level window, and Qt
        # walks every top-level window when it propagates style/font/palette
        # changes. Nor moved under a holder widget: reparenting makes Qt
        # re-polish the page's whole widget tree against the style sheet, on
        # parking and again on restore -- 37 ms of a 6 ms switch back to a
        # page that is kept.

        # Settings > Editor > Tooltips.  Held here rather than read from the
        # config on every build: a page is rebuilt often enough that this sits
        # on the hot path.
        self._tooltips_enabled = True

        # A multi-selection edit checkpoints the whole scene for undo. A
        # slider or spin box sends valueChanged on every step, so one drag is
        # one undo step: the checkpoint stays open across a run of edits to
        # the same property of the same objects until they pause, as the
        # Surface Inspector's spin boxes and the 2D views' nudges do.
        self._shared_edit_burst = None    # (key, object ids, undo entry)
        self._shared_edit_idle = QTimer(self)
        self._shared_edit_idle.setSingleShot(True)
        self._shared_edit_idle.setInterval(self.SHARED_EDIT_IDLE_MS)
        self._shared_edit_idle.timeout.connect(self._close_shared_edit_burst)

        self.main_layout = QVBoxLayout(self)
        self.main_layout.setContentsMargins(5, 5, 5, 5)
        self.main_layout.setSpacing(2)
        self.setLayout(self.main_layout)
        self.set_object(None)

    # ────────────────────────────
    # Internal helpers
    # ────────────────────────────
    def _find_targeting_sources(self, target_name: str, target_id: str = ""):
        """
        Find entities whose I/O connections point at this entity.

        A connection matches if its stored target_id equals target_id
        (identity-addressed) OR its target_name equals target_name (legacy /
        name-addressed). This keeps the "Targeted by" list correct even when
        the target has been renamed.

        Backed by the I/O system's reverse index rather than a scan of every
        brush and entity: this runs on each panel build, and on a large map the
        scan was the build's dominant cost.  The index is shared and rebuilt
        only when connections change.
        """
        if not target_name and not target_id:
            return []
        if _io_system is None:
            return []
        return _io_system.find_targeting_sources(
            self.editor.state.brushes, self.editor.state.things,
            target_name, target_id)

    def _check_target_exists(self, target_name: str) -> bool:
        """Whether anything in the scene answers to ``target_name``.

        Nothing in the editor calls this today; it is kept as the counterpart
        to :meth:`_find_targeting_sources` and now shares that lookup's index
        instead of scanning the scene.
        """
        if not target_name or _io_system is None:
            return False
        return target_name in _io_system.entity_names(
            self.editor.state.brushes, self.editor.state.things)

    # ────────────────────────────
    # Rebuild avoidance
    # ────────────────────────────

    #: How many built pages to keep around.  Enough to cover flicking between
    #: a handful of entities; small enough that the widgets they hold onto are
    #: never a meaningful amount of memory.
    PAGE_CACHE_SIZE = 6

    #: Keys a panel never reads, so a change to one cannot alter what is
    #: displayed.  Geometry and position are the important ones: they change on
    #: every frame of a drag or rotate, and rebuilding the panel for them was
    #: pure waste.
    _SIGNATURE_IGNORED = frozenset({
        'pos', 'size', 'geometry', '_flash_until', 'original_pos',
        # Face material: the Surface Inspector shows it, not this panel, and it
        # moves between the per-tag dicts and the planes when a box becomes an
        # angled brush (engine.brush_faces).
        'textures', 'uv_scale', 'uv_shift', 'uv_angle', 'uv_natural',
    # Derived-geometry bookkeeping the geometry layer writes onto brushes. None
    # of it is displayed, and it changes on every drag, rotate and clip, so a
    # panel that folded it in would rebuild itself for edits it does not show.
    # Taken from the geometry module's own list rather than spelled out again,
    # so a key added there can never quietly start costing a rebuild here.
    }) | frozenset(GEO_RUNTIME_KEYS)

    #: Attributes that belong to the editor itself rather than to whichever
    #: page is on screen; everything else is part of a page's state.
    _PERSISTENT_ATTRS = frozenset({
        'editor', 'current_object', 'main_layout', '_populating',
        '_signature', '_page', '_page_cache',
        '_tooltips_enabled',
    })

    @staticmethod
    def _hashable(value):
        """A comparable stand-in for a property value.

        Property values include lists (colours, directions) and dicts (per-face
        textures), so they cannot go into a tuple key as they are.
        """
        if isinstance(value, (str, int, float, bool, type(None))):
            return value
        if isinstance(value, (list, tuple)):
            return tuple(PropertyEditor._hashable(v) for v in value)
        if isinstance(value, dict):
            return tuple(sorted((k, PropertyEditor._hashable(v))
                                for k, v in value.items()))
        return repr(value)

    def _connection_signature(self, connections):
        """What the I/O tab shows about a set of connections."""
        out = []
        for conn in connections or ():
            if isinstance(conn, dict):
                out.append(tuple(sorted((k, self._hashable(v))
                                        for k, v in conn.items())))
            else:
                out.append(tuple(
                    (k, self._hashable(getattr(conn, k, None)))
                    for k in ('output_name', 'target_name', 'target_id',
                              'input_name', 'parameter', 'delay', 'fire_once')))
        return tuple(out)

    def _object_signature(self, obj):
        """Everything the panel would read to build itself for ``obj``.

        Two calls returning the same value mean the panel that is already on
        screen is exactly the panel a rebuild would produce.

        The page also shows things read from the rest of the scene. The
        "Targeted by" line (other entities' connections to this one) is in the
        signature itself, looked up through the I/O reverse index. The global
        I/O revision -- bumped by every undo checkpoint -- stands in for the
        rest (the names listed in target, path-node and portal pickers): it
        decides whether a *parked* page may be reused (see
        :meth:`_same_page_on_screen`), but no longer rebuilds the page on
        screen after every edit, which cost ~100 ms an edit.
        """
        if obj is None:
            return ('none',)
        if isinstance(obj, TerrainHandle):
            return ('terrain', self.editor.terrain_locked(),
                    self.editor.scene_hierarchy._get_terrain_display_name())

        revision = _io_system.io_revision() if _io_system is not None else 0
        if isinstance(obj, dict):
            source = obj
            kind = 'brush'
            target_name, target_id = obj.get('name', ''), obj.get('id', '')
        else:
            source = obj.properties
            kind = type(obj).__name__
            target_name = getattr(obj, 'name', '') or source.get('name', '')
            target_id = source.get('id', '')
        try:
            targeted_by = tuple(self._find_targeting_sources(target_name, target_id)
                                if (target_name or target_id) else ())
        except Exception:
            targeted_by = None

        fields = []
        # A snapshot, taken in one step: the logic thread adds its cache keys
        # (_geo_epoch, _geo_cache, _aabb_*) to a brush dict the first time it
        # projects it -- a brush undo/redo/paste has just created is being
        # read here at that moment -- and iterating the live dict raised
        # "dictionary changed size during iteration" out of the UI refresh.
        for key, value in list(source.items()):
            if key in self._SIGNATURE_IGNORED or key.startswith('_geo_cache') \
                    or key.startswith('_box_shape') or key.startswith('_mesh_') \
                    or key.startswith('_mat_') or key.startswith('_nmat_') \
                    or key.startswith('_render_') or key.startswith('_aabb'):
                continue
            if key == '_io_connections':
                fields.append((key, self._connection_signature(value)))
            else:
                fields.append((key, self._hashable(value)))
        fields.sort()
        return (kind, id(obj), revision, tuple(fields), self._hashable(targeted_by))

    @staticmethod
    def _same_page_on_screen(current, signature):
        """Whether the page built for signature *current* still shows what a
        rebuild for *signature* would: equal apart from the global I/O
        revision (index 2 of an object's signature)."""
        if current == signature:
            return True
        if current is None or len(current) != 5 or len(signature) != 5:
            return False
        return current[:2] == signature[:2] and current[3:] == signature[3:]

    def _capture_page_state(self):
        """The instance attributes the page on screen owns.

        Captured wholesale rather than by name: the builders set a couple of
        dozen attributes between them (tab indices, per-widget handles, linked
        objects), and a page restored without one of them would leave a
        callback poking at the previous page's widgets.
        """
        return {k: v for k, v in self.__dict__.items()
                if k not in self._PERSISTENT_ATTRS}

    def _restore_page_state(self, state):
        """Put back the attributes captured by :meth:`_capture_page_state`."""
        for key in list(self.__dict__):
            if key not in self._PERSISTENT_ATTRS:
                del self.__dict__[key]
        self.__dict__.update(state)

    def _detach_page(self):
        """Take the current page out of the layout without destroying it."""
        page = self._page
        if page is not None:
            self.main_layout.removeWidget(page)
            page.setVisible(False)
        self._page = None
        return page

    def _restore_page_bindings(self, page):
        """Rebind widget/layout handles owned by a cached property page.
        
        Property pages are deliberately parked and reused. The callbacks still
        live on this PropertyEditor instance, however, so any instance-level
        _prop_* references must follow the page being restored rather than the
        last page that happened to be built.
        """
        bindings = getattr(page, '_fio_property_bindings', None)
        if not bindings:
            return
        for name, value in bindings.items():
            setattr(self, name, value)

    def _capture_page_bindings(self, page):
        """Attach this page's Prop-specific widget handles for cache restore."""
        names = (
            '_prop_form',
            '_prop_collection_form',
            '_prop_collection_rows',
            '_prop_collectible_cb',
            '_prop_collect_type_combo',
            '_prop_collect_type_values',
            '_prop_item_combo',
            '_prop_item_values',
            '_prop_key_combo',
            '_prop_key_values',
            '_prop_activation_combo',
            '_prop_value_label',
            '_prop_value_spin',
            '_prop_sprite_path',
            '_prop_sprite_label',
            '_prop_sprite_widget',
            '_prop_respawn_cb',
            '_prop_respawn_label',
            '_prop_respawn_spin',
            '_prop_render_form',
            '_prop_model_path_row',
            '_prop_sprite_path_row',
            '_prop_sprite_size_row',
        )
        page._fio_property_bindings = {
            name: getattr(self, name, None) for name in names
        }

    def _cache_current_page(self):
        """Park the page on screen so selecting its object again is instant."""
        page = self._detach_page()
        if page is None or self.current_object is None or self._signature is None:
            if page is not None:
                page.deleteLater()
            return
        # A page already parked for this object was built for an older
        # signature and is superseded; destroy it rather than just forgetting
        # it, or it stays parented (hidden) for the rest of the session.
        kept = []
        for entry in self._page_cache:
            if entry[0] is self.current_object:
                entry[2].deleteLater()
            else:
                kept.append(entry)
        self._page_cache = kept
        self._page_cache.append((self.current_object, self._signature, page,
                                 self._capture_page_state()))
        while len(self._page_cache) > self.PAGE_CACHE_SIZE:
            _, _, stale, _ = self._page_cache.pop(0)
            stale.deleteLater()

    def _take_cached_page(self, obj, signature):
        """A previously built page for ``obj``, if it is still accurate."""
        for i, (cached_obj, cached_sig, page, state) in enumerate(self._page_cache):
            if cached_obj is not obj:
                continue
            del self._page_cache[i]
            if cached_sig == signature:
                return page, state
            # The object changed while the page sat in the cache; the widgets
            # would show stale values, so throw it away and build again.
            page.deleteLater()
            return None, None
        return None, None

    def _strip_tooltips(self):
        """Take the tooltips off a page that has just been built.

        Only on the build path, and only when they are switched off: a page
        restored from the cache was stripped when it was built, and when
        tooltips are on there is nothing to do at all -- so the common case
        costs one attribute read rather than a walk of the widget tree.
        """
        if not self._tooltips_enabled:
            set_tooltips_enabled(self, False)

    def set_tooltips_enabled(self, enabled):
        """Settings > Editor > Tooltips > Property Editor.

        Applies to the page on screen and every page parked in the cache, so
        the setting does not reappear to change back when an older selection
        is returned to.
        """
        self._tooltips_enabled = bool(enabled)
        set_tooltips_enabled(self, self._tooltips_enabled)
        for _, _, page, _ in self._page_cache:
            set_tooltips_enabled(page, self._tooltips_enabled)

    def invalidate_cache(self):
        """Drop every cached page.

        For changes no signature can see — a scene load or an undo, which
        replace the objects themselves.
        """
        for _, _, page, _ in self._page_cache:
            page.deleteLater()
        self._page_cache = []
        self._signature = None

    def clear_layout(self):
        while self.main_layout.count():
            child = self.main_layout.takeAt(0)
            if child.widget():
                child.widget().deleteLater()
            elif child.layout():
                while child.layout().count():
                    item = child.layout().takeAt(0)
                    if item.widget():
                        item.widget().deleteLater()
        # Rebind rather than clear: a page parked in the cache captured this
        # dict, and emptying it in place would strip the widget handles its
        # callbacks look themselves up in.
        self._widgets = {}
        self.tab_widget = None
        self._page = None

    def set_object(self, obj, force=False):
        """Show ``obj``'s properties, rebuilding the panel only if it must.

        Three paths, cheapest first:

        * the panel already shows exactly this — nothing to do at all, and the
          tab and scroll position are preserved because they were never
          disturbed;
        * a page built for this object earlier is still accurate — put it back
          with the state its callbacks expect;
        * otherwise build a fresh page.

        ``force`` skips straight to a rebuild, for the handful of callers that
        change something a signature cannot see and then ask for a refresh.
        """
        signature = self._object_signature(obj)

        if not force and obj is self.current_object \
                and self._same_page_on_screen(self._signature, signature) \
                and (self._page is not None or obj is None):
            # self._signature keeps the revision the page was *built* at, so
            # once parked it is reused only if nothing changed since.
            return

        saved_tab_index = None
        saved_scroll_pos = 0
        if self.current_object is obj and self.tab_widget is not None:
            saved_tab_index = self.tab_widget.currentIndex()
            if self._page is not None:
                saved_scroll_pos = self._page.verticalScrollBar().value()

        if obj is None and self.current_object is not None:
            if self.editor.properties_tab_widget:
                prev = self.editor._previous_tab_index
                if prev is not None and self.editor.properties_tab_widget.currentIndex() == 0:
                    self.editor.properties_tab_widget.setCurrentIndex(prev)

        self._populating = True

        # Tearing down and rebuilding the whole panel triggers a relayout/repaint
        # for every widget removed and added; freezing updates across the rebuild
        # collapses that into a single repaint, which is the bulk of the
        # per-selection cost on entities with many fields/tabs.
        self.setUpdatesEnabled(False)
        try:
            cached_page, cached_state = (None, None)
            if not force and obj is not None and obj is not self.current_object:
                cached_page, cached_state = self._take_cached_page(obj, signature)

            # Park the outgoing page (or drop it, if this is a forced rebuild
            # whose widgets are about to be out of date).
            if force and obj is self.current_object:
                self.clear_layout()
            else:
                self._cache_current_page()
                self.clear_layout()

            self.current_object = obj
            self._signature = signature

            if cached_page is not None:
                self._restore_page_state(cached_state)
                self.main_layout.addWidget(cached_page)
                cached_page.setVisible(True)
                self._page = cached_page
                # Cached pages own their widget/layout handles. Rebind the
                # instance-level callback references to this page before any
                # signal can reach a handler such as _refresh_prop_collection_ui.
                self._restore_page_bindings(cached_page)
            elif obj is None:
                self.main_layout.addWidget(QLabel("Nothing selected."))
                self._strip_tooltips()
            elif isinstance(obj, TerrainHandle):
                self.populate_for_terrain()
                self._strip_tooltips()
            elif isinstance(obj, dict):
                self.populate_for_brush(obj)
                self._strip_tooltips()
            elif isinstance(obj, Thing):
                self.populate_for_thing(obj)
                self._strip_tooltips()
        finally:
            self.setUpdatesEnabled(True)
            if obj is None:
                self._populating = False

        # Cached Prop pages can outlive changes to their type-specific
        # collection controls. Re-apply visibility from the live Prop state
        # whenever a Prop page becomes active, regardless of whether the page
        # was rebuilt or restored from the cache.
        if isinstance(obj, Prop):
            self._refresh_prop_collection_ui(obj)

        if saved_tab_index is not None and self.tab_widget is not None:
            if saved_tab_index < self.tab_widget.count():
                self.tab_widget.setCurrentIndex(saved_tab_index)

        if saved_scroll_pos > 0 and self._page is not None:
            page = self._page
            QTimer.singleShot(
                0, lambda w=page, p=saved_scroll_pos: w.verticalScrollBar().setValue(p))

        self._populating = False

    # ────────────────────────────
    # Terrain
    # ────────────────────────────
    def populate_for_terrain(self):
        """The selected terrain: its name, its lock, and the way into its
        editor. Everything else about a terrain is edited there."""
        from editor.surface_inspector import ACCENT_BUTTON_STYLE
        editor = self.editor
        content = QWidget(self)
        layout = QVBoxLayout(content)
        layout.setContentsMargins(8, 8, 8, 8)
        layout.setSpacing(8)

        title = QLabel("Terrain: %s" % editor.scene_hierarchy._get_terrain_display_name())
        title.setStyleSheet("font-weight: bold; color: #8FBC8F;")
        layout.addWidget(title)

        locked = editor.terrain_locked()
        lock_cb = _make_checkbox("Prevent selection/editing", locked,
                                 lambda c: editor.set_terrain_locked(bool(c)),
                                 _Style.CHECKBOX)
        lock_cb.setToolTip(
            "Locked, the terrain is not picked by Shift+click in the 3D view and\n"
            "its editor does not open -- the same lock a brush has.\n"
            "Select it from the Scene Hierarchy to unlock it.")
        layout.addWidget(lock_cb)
        self._widgets['terrain_lock_cb'] = lock_cb

        edit_btn = QPushButton("EDIT")
        edit_btn.setStyleSheet(ACCENT_BUTTON_STYLE)
        edit_btn.setToolTip("Open the Terrain Editor")
        edit_btn.setEnabled(not locked)
        edit_btn.clicked.connect(editor.open_terrain_editor)
        layout.addWidget(edit_btn)
        self._widgets['terrain_edit_btn'] = edit_btn

        layout.addStretch()
        self.main_layout.addWidget(content)
        self._page = None

    # ────────────────────────────
    # Brush population
    # ────────────────────────────
    def populate_for_brush(self, brush):
        scroll = QScrollArea(self)
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        _Style.apply(scroll.verticalScrollBar(), _Style.SCROLL_V)

        content = QWidget(scroll)
        layout = QVBoxLayout(content)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(4)

        # Name row
        form = QFormLayout()
        form.setSpacing(4)
        name_lbl = QLabel("Name:")
        _Style.apply(name_lbl, _Style.NAME_LBL)
        name_inp = QLineEdit(brush.get('name', ''))
        _Style.apply(name_inp, _Style.NAME_INP)
        name_inp.setPlaceholderText("Enter name...")
        name_inp.editingFinished.connect(lambda: self.update_object_prop('name', name_inp.text()))

        id_btn = QPushButton("ID")
        _Style.apply(id_btn, _Style.ID_BTN)
        id_btn.setFixedWidth(32)
        id_btn.setToolTip("Show/hide UUID")

        name_row = QHBoxLayout()
        name_row.setSpacing(4)
        name_row.addWidget(name_inp, 1)
        name_row.addWidget(id_btn)

        form.addRow(name_lbl, name_row)
        self._widgets['name_input'] = name_inp

        uuid_field = QLineEdit(brush.get('id', ''))
        _Style.apply(uuid_field, _Style.ID_FIELD)
        uuid_field.setReadOnly(True)
        uuid_field.setVisible(False)
        form.addRow("", uuid_field)
        self._widgets['uuid_field'] = uuid_field

        id_btn.clicked.connect(lambda: uuid_field.setVisible(not uuid_field.isVisible()))

        brush_name = brush.get('name', '')
        if brush_name or brush.get('id'):
            sources = self._find_targeting_sources(brush_name, brush.get('id', ''))
            if sources:
                txt = ", ".join(f"{n} ({t})" for n, t in sources)
                lbl = QLabel(txt)
                _Style.apply(lbl, _Style.TARGETED)
                lbl.setWordWrap(True)
                form.addRow("Targeted by:", lbl)

        layout.addLayout(form)

        # A clip or nodraw brush (engine.brush_kinds): what it is, and for
        # clip which actors it blocks; a collision piece's own controls.
        self._add_solid_tool_section(layout, brush)

        # Tabs
        self.tab_widget = QTabWidget(content)
        _Style.apply(self.tab_widget, _Style.TAB_BAR)

        is_trigger = brush.get('is_trigger', False)
        is_mover = brush.get('is_mover', False)
        is_door = brush.get('is_door', False)
        shader_type = brush.get('shader', '<None>')

        self.tab_widget.addTab(self._create_general_tab(brush), "General")

        # A tab the brush does not use yet (Trigger, Mover, Door on a plain
        # brush) is added empty and built the first time it is shown -- when
        # the brush is made one, which switches to it. Building three hidden
        # tabs on every selection was a quarter of selecting a brush.
        self.trigger_tab, self.trigger_tab_index = self._add_brush_tab(
            lambda: self._create_trigger_tab(brush), "assets/ui/controls/target.svg",
            "Trigger", is_trigger)
        self.mover_tab, self.mover_tab_index = self._add_brush_tab(
            lambda: self._create_mover_tab(brush), "assets/ui/controls/move.svg",
            "Mover", is_mover)
        self.door_tab, self.door_tab_index = self._add_brush_tab(
            lambda: self._create_door_tab(brush), "assets/ui/controls/door.svg",
            "Door", is_door)
        from engine import patch_geometry
        from engine.physics.brush_body import is_physics_brush
        from engine.gravity_volumes import is_gravity_volume
        is_volume = is_gravity_volume(brush)
        self.physics_tab, self.physics_tab_index = self._add_brush_tab(
            lambda: self._create_physics_tab(brush), "assets/ui/controls/dice.svg",
            "Physics", is_physics_brush(brush))
        # A gravity volume's settings (engine.gravity_volumes); a volume is
        # never a trigger, mover, door or prop_physics (engine.brush_kinds),
        # so those tabs stay hidden for it.
        self.gravity_tab, self.gravity_tab_index = self._add_brush_tab(
            lambda: self._create_gravity_tab(brush), "assets/ui/controls/down.svg",
            "Gravity", is_volume)

        self.shader_tab = self._create_shader_tab(brush)
        self.shader_tab_index = self.tab_widget.addTab(self.shader_tab, load_icon("assets/ui/controls/shader.svg"), "Shader")
        self.tab_widget.setTabVisible(
            self.shader_tab_index,
            shader_type not in ('<None>', None, '') and not (is_trigger or is_volume)
            and not patch_geometry.is_curve(brush))

        # A trigger or a gravity volume is never drawn in play: no colour.
        self.appearance_tab_index = self.tab_widget.addTab(
            self._create_appearance_tab(brush), "Appearance")
        self.tab_widget.setTabVisible(self.appearance_tab_index,
                                      not (is_trigger or is_volume))

        self.io_tab_index = None
        self.io_tab = None
        if IO_AVAILABLE and (is_trigger or is_mover or is_door or is_volume):
            self.io_tab = self._create_io_tab_for_brush(brush)
            self.io_tab_index = self.tab_widget.addTab(self.io_tab, load_icon("assets/ui/controls/links.svg"), "I/O")

        layout.addWidget(self.tab_widget)

        layout.addStretch()
        configure_property_forms(content)
        scroll.setWidget(content)
        self.main_layout.addWidget(scroll)
        self._page = scroll

    def _add_brush_tab(self, builder, icon, title, shown):
        """``(widget, index)`` of a brush tab: built now when *shown*,
        otherwise added hidden and empty, and built on its first showing
        (the tab bar is the same either way)."""
        if shown:
            widget = builder()
            index = self.tab_widget.addTab(widget, load_icon(icon), title)
            return widget, index
        holder = QWidget(self.tab_widget)
        QVBoxLayout(holder).setContentsMargins(0, 0, 0, 0)
        index = self.tab_widget.addTab(holder, load_icon(icon), title)
        self.tab_widget.setTabVisible(index, False)
        tabs = self.tab_widget

        def fill(current, _index=index, _holder=holder):
            if current != _index or _holder.property('tab_built'):
                return
            _holder.setProperty('tab_built', True)
            inner = builder()
            configure_property_forms(inner)
            if not self._tooltips_enabled:
                set_tooltips_enabled(inner, False)
            _holder.layout().addWidget(inner)

        tabs.currentChanged.connect(fill)
        return holder, index

    def _add_deferred_tab(self, builder, title):
        """Add tab *title* empty now and fill it with ``builder()`` the first
        time it is shown (the tab bar looks the same). Returns its index."""
        holder = QWidget(self.tab_widget)
        QVBoxLayout(holder).setContentsMargins(0, 0, 0, 0)
        index = self.tab_widget.addTab(holder, title)
        tabs = self.tab_widget

        def fill(current, _index=index, _holder=holder):
            if current != _index or _holder.property('tab_built'):
                return
            _holder.setProperty('tab_built', True)
            inner = builder()
            configure_property_forms(inner)
            if not self._tooltips_enabled:
                set_tooltips_enabled(inner, False)
            _holder.layout().addWidget(inner)

        tabs.currentChanged.connect(fill)
        if tabs.currentIndex() == index:
            fill(index)
        return index

    def _defer_io_tab(self, builder):
        """Add the I/O tab now, but build its contents the first time it is shown.

        ``IOEditorWidget`` is a table plus a row of controls and is about a
        fifth of the cost of building a page, yet the I/O tab is never the one
        selected when a page appears.  The tab is added empty so the tab bar
        looks the same, and ``builder`` runs once, on the first switch to it.
        """
        placeholder = QWidget(self.tab_widget)
        QVBoxLayout(placeholder).setContentsMargins(0, 0, 0, 0)
        index = self.tab_widget.addTab(placeholder, load_icon("assets/ui/controls/links.svg"), "I/O")
        tabs = self.tab_widget

        def fill(current, _tabs=tabs, _index=index, _holder=placeholder):
            if current != _index or _holder.property('io_built'):
                return
            _holder.setProperty('io_built', True)
            inner = builder()
            configure_property_forms(inner)
            _holder.layout().addWidget(inner)

        tabs.currentChanged.connect(fill)
        if tabs.currentIndex() == index:
            fill(index)
        return index

    #: A clip or nodraw brush's line on its page.
    SOLID_TOOL_TEXT = {
        'clip': ("Clip brush: solid to what it blocks, unseen in Play. Bullets, "
                 "projectiles, sight and light pass through it. Hide and Show "
                 "are its only inputs (hidden, it is not solid)."),
        'nodraw': ("Nodraw brush: solid to everything and blocks bullets, sight "
                   "and light, unseen in Play. Hide and Show are its only inputs "
                   "(hidden, it is not solid)."),
    }

    def _add_solid_tool_section(self, layout, brush):
        """For a clip or nodraw brush: a line saying what it is, a clip
        brush's Blocks filter (engine.actor_filters), and -- for a piece of
        a model's collision (editor.collision_edit) -- Save, Discard and
        Select Model. Nothing for any other brush."""
        from engine import actor_filters, brush_kinds
        from engine.collision_file import PIECE_KEY
        kind = brush_kinds.solid_tool_kind(brush)
        if kind is None and not brush.get(PIECE_KEY):
            return
        box = QGroupBox("Clip" if kind == 'clip' else
                        "Nodraw" if kind == 'nodraw' else "Collision")
        _Style.apply(box, _Style.group_box("#E53935", "#2a1a1a"))
        box_layout = QVBoxLayout(box)
        box_layout.setSpacing(4)
        box_layout.setContentsMargins(8, 8, 8, 8)
        if kind is not None:
            text = QLabel(self.SOLID_TOOL_TEXT[kind])
            text.setWordWrap(True)
            box_layout.addWidget(text)
        if kind == 'clip':
            row = QHBoxLayout()
            row.setSpacing(8)
            row.addWidget(QLabel("Blocks:"))
            blocks = brush_kinds.clip_blocks(brush)
            for actor in actor_filters.ACTORS:
                cb = _make_checkbox(
                    actor_filters.LABELS[actor], actor in blocks,
                    lambda checked, name=actor: self._set_actor_filter(
                        brush_kinds.CLIP_FILTERS_KEY, actor_filters.ACTORS,
                        name, checked),
                    _Style.CHECKBOX)
                cb.setToolTip({
                    'player': "The player cannot pass through it",
                    'props': "Physics props (prop_physics) cannot pass through it",
                    'monsters': "Monsters cannot pass through it",
                }[actor])
                row.addWidget(cb)
                self._widgets[f'clip_filter_{actor}_cb'] = cb
            row.addStretch()
            box_layout.addLayout(row)
        if brush.get(PIECE_KEY):
            self._add_collision_piece_row(box_layout, brush)
        layout.addWidget(box)

    def _add_collision_piece_row(self, layout, brush):
        """A piece of a model's collision being edited: whose it is, and
        Save / Discard / Select Model (editor.collision_edit)."""
        from editor import collision_edit
        owner = collision_edit.owner_of(self.editor, brush)
        if owner is None:
            note = QLabel("A piece of a model's collision whose model is gone.")
            note.setWordWrap(True)
            layout.addWidget(note)
            return
        label = (owner.properties.get('name') or getattr(owner, 'name', '')
                 or os.path.basename(str(owner.properties.get('model_path', ''))))
        note = QLabel(f"A piece of the collision of {label}: edit it like any "
                      "brush, then Save it to the model's collision file.")
        note.setWordWrap(True)
        layout.addWidget(note)
        row = QHBoxLayout()
        row.setSpacing(4)
        for text, tip, action in (
                ("Save", "Write every piece to the model's collision file and "
                         "take them out of the scene", collision_edit.save),
                ("Discard", "Take every piece out of the scene; nothing is written",
                 collision_edit.discard),
                ("Select Model", "Select the model these pieces belong to", None)):
            button = QPushButton(text)
            button.setToolTip(tip)
            if action is None:
                button.clicked.connect(
                    lambda _=False, t=owner: self.editor.set_selected_objects([t]))
            else:
                button.clicked.connect(
                    lambda _=False, t=owner, a=action: a(self.editor, t))
            row.addWidget(button)
        row.addStretch()
        layout.addLayout(row)

    def _set_trigger_filter(self, filter_name, checked):
        """Update one trigger activation filter (engine.actor_filters)."""
        self._set_actor_filter('trigger_filters', ('player',), filter_name, checked)

    def _set_actor_filter(self, key, default, filter_name, checked):
        """Turn one actor (engine.actor_filters) on or off in the brush's
        *key* list, saved in the usual order; *default* is what a brush
        without the key has."""
        from engine import actor_filters
        brush = self.current_object
        if not isinstance(brush, dict):
            return
        actors = set(actor_filters.parse(brush.get(key), default=default))
        if checked:
            actors.add(filter_name)
        else:
            actors.discard(filter_name)
        self.update_object_prop(key, actor_filters.ordered(actors))

    def _create_io_tab_for_brush(self, brush):
        tab = QWidget()
        layout = QVBoxLayout(tab)
        layout.setContentsMargins(4, 4, 4, 4)

        entity_type = 'trigger' if brush.get('is_trigger') else 'door' if brush.get('is_door') else 'mover' if brush.get('is_mover') else 'brush'
        io_editor = IOEditorWidget(entity=brush, entity_type=entity_type,
                                   editor_state=self.editor.state, editor=self.editor)
        io_editor.connections_changed.connect(self._on_io_connections_changed)
        layout.addWidget(io_editor)
        self._widgets['io_editor'] = io_editor

        inputs = IOInputsWidget()
        inputs.set_entity(brush)     # the brush itself: it reads its own I/O type
        layout.addWidget(inputs)
        return tab

    def _ensure_io_tab(self):
        if not IO_AVAILABLE or self.io_tab_index is not None or self.current_object is None:
            return
        if not any(self.current_object.get(k) for k in
                   ('is_trigger', 'is_mover', 'is_door', 'is_gravity_volume')):
            return
        brush = self.current_object
        self.io_tab_index = self._defer_io_tab(
            lambda b=brush: self._create_io_tab_for_brush(b))
        self.io_tab = self.tab_widget.widget(self.io_tab_index)

    def _remove_io_tab(self):
        if hasattr(self, 'io_tab_index') and self.io_tab_index is not None:
            self.tab_widget.removeTab(self.io_tab_index)
            self.io_tab_index = None
            if hasattr(self, 'io_tab'):
                self.io_tab.deleteLater()
                self.io_tab = None

    def _update_io_tab_presence(self):
        if not IO_AVAILABLE:
            return
        needs = any(self.current_object.get(k) for k in
                    ('is_trigger', 'is_mover', 'is_door', 'is_gravity_volume'))
        has = self.io_tab_index is not None
        if needs and not has:
            self._ensure_io_tab()
        elif not needs and has:
            self._remove_io_tab()

    def _create_io_tab_for_thing(self, thing):
        tab = QWidget()
        layout = QVBoxLayout(tab)
        layout.setContentsMargins(4, 4, 4, 4)

        io_enabled = bool(thing.properties.get('io_enabled', True))
        etype = get_entity_type_for_io(thing)

        io_editor = IOEditorWidget(
            entity=thing,
            entity_type=etype,
            editor_state=self.editor.state,
            editor=self.editor
        )
        io_editor.connections_changed.connect(self._on_io_connections_changed)
        layout.addWidget(io_editor)
        self._widgets['io_editor'] = io_editor

        inputs = IOInputsWidget()
        inputs.set_entity(thing)
        layout.addWidget(inputs)
        # Spare height goes below everything, not into gaps inside the
        # sections (the Disabled indicator sits right under its header).
        layout.addStretch(1)

        # I/O participation checkbox
        io_cb = _make_checkbox(
            "I/O Enabled",
            io_enabled,
            lambda checked: self._on_io_enabled_changed(
                checked,
                io_editor,
                inputs
            ),
            _Style.CHECKBOX
        )
        io_cb.setToolTip(
            "When disabled, this entity does not send or receive entity I/O events."
        )

        # Move the checkbox above the I/O widgets.
        layout.insertWidget(0, io_cb)

        self._widgets['io_enabled_cb'] = io_cb

        # Apply the initial visual state.
        io_editor.set_io_enabled(io_enabled)
        inputs.set_io_enabled(io_enabled)

        return tab

    def _on_io_enabled_changed(self, enabled, io_editor, inputs):
        """
        Update the entity's I/O-enabled property and refresh the I/O tab
        """
        enabled = bool(enabled)

        self.update_object_prop('io_enabled', enabled)

        io_editor.set_io_enabled(enabled)
        inputs.set_io_enabled(enabled)

    def _on_io_connections_changed(self):
        self.editor.state.save_state()
        self.editor.mark_as_modified()
        if not self._populating:
            self.editor.update_all_ui()

    # ────────────────────────────
    # Brush tabs
    # ────────────────────────────
    def _create_general_tab(self, brush):
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        from engine import patch_geometry
        if patch_geometry.is_curve(brush):
            # A curve is only a surface: never a trigger, mover, door, physics
            # object, gravity or light volume, and never shaded as glass,
            # glow, water or fog. Its own settings and Lock are all it has.
            layout.addWidget(self._create_curve_group(brush))
            layout.addStretch()
            return w

        type_group = QGroupBox("Brush Type")
        _Style.apply(type_group, _Style.group_box("#F08000"))
        type_layout = QVBoxLayout(type_group)

        # Shader + Lock row
        shader_row = _hbox(QLabel("Shader:"), stretch=False)
        shader_combo = _make_combo(['<None>', 'Glass', 'Glow', 'Water', 'Fog'],
                                   brush.get('shader', '<None>'),
                                   self.on_shader_changed)
        shader_row.addWidget(shader_combo)
        shader_row.addSpacing(12)
        lock_cb = _make_checkbox("Lock", brush.get('lock', False),
                                 lambda c: self.update_object_prop('lock', c), _Style.CHECKBOX)
        lock_cb.setToolTip("Prevent selection/editing")
        shader_row.addWidget(lock_cb)
        shader_row.addStretch()
        type_layout.addLayout(shader_row)
        self._widgets['shader_combo'] = shader_combo
        self._widgets['lock_cb'] = lock_cb

        type_layout.addWidget(self._section("Behaviours"))
        # Two per row, the columns at their natural width with the spare
        # width to their right, so each pair reads as one line.
        behaviours = QGridLayout()
        behaviours.setContentsMargins(0, 0, 0, 0)
        behaviours.setHorizontalSpacing(28)
        behaviours.setColumnStretch(2, 1)
        type_layout.addLayout(behaviours)
        for i, (key, label, tip, handler) in enumerate((
            ('is_trigger', "Trigger", "Activates other objects", self.on_trigger_changed),
            ('is_mover', "Mover", "Moves back and forth", self.on_mover_changed),
            ('is_door', "Door", "Opens when triggered", self.on_door_changed),
            ('is_physics', "Physics", "Falls, is pushed and tumbles in play",
             self.on_physics_changed),
            ('is_gravity_volume', "Gravity",
             "Changes gravity inside it in play",
             self.on_gravity_volume_changed),
            # Not a flag a brush keeps: ticking it replaces the brush with a
            # LightVolume filling its box (one undo puts the brush back).
            ('is_light_volume', "Light volume",
             "Replaces this brush with a light that lights exactly its box",
             self.on_light_volume_changed),
        )):
            cb = _make_checkbox(label, brush.get(key, False), handler, _Style.BEHAVIOUR_CHECKBOX)
            cb.setToolTip(tip)
            behaviours.addWidget(cb, i // 2, i % 2)
            self._widgets[f'{key}_cb'] = cb
        # The tabs are not added yet: only the Brush Type controls here.
        self._sync_brush_kind_widgets(brush, tabs=False)

        layout.addWidget(type_group)
        layout.addStretch()
        return w

    def _create_curve_group(self, brush):
        """A curve's own settings, one row of checkboxes: Collision on or off (on: it collides as
        a rough mesh of its surface; off: it is only seen), and Lock."""
        from engine import patch_geometry
        group = QWidget()
        row = QHBoxLayout(group)
        row.setContentsMargins(0, 0, 0, 0)
        cb = _make_checkbox("Collision", patch_geometry.collides(brush), None,
                            _Style.BEHAVIOUR_CHECKBOX)
        cb.setToolTip(
            "Whether the player, monsters, physics objects and shots collide "
            "with the curve: a rough mesh of its surface (see it with the "
            "collisions console command). Off: it is only seen.")

        def toggled(checked):
            if self._populating:
                return
            # Every selected curve, when this one is among them.
            selected = self.editor.selected_curves()
            targets = selected if any(c is brush for c in selected) else [brush]
            self.editor.set_curves_collision(targets, checked)
        cb.toggled.connect(toggled)
        row.addWidget(cb)
        row.addSpacing(28)
        lock_cb = _make_checkbox("Lock", brush.get('lock', False),
                                 lambda c: self.update_object_prop('lock', c),
                                 _Style.BEHAVIOUR_CHECKBOX)
        lock_cb.setToolTip("Prevent selection/editing")
        row.addWidget(lock_cb)
        row.addStretch()
        self._widgets['curve_collision_cb'] = cb
        self._widgets['lock_cb'] = lock_cb
        return group

    def _section(self, text):
        lbl = QLabel(text)
        _Style.apply(lbl, _Style.SECTION)
        return lbl

    def _create_trigger_tab(self, brush):
        # Read-only: this tab is built (hidden) for every brush, so writing
        # defaults here stamped trigger keys onto plain walls, changed the
        # page signature and defeated the page cache. Readers use .get()
        # defaults; on_trigger_changed() writes them when a brush becomes one.

        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        form = QFormLayout()
        form.setSpacing(8)

        # Show the runtime AABB used for trigger containment.
        show_aabb_cb = _make_checkbox(
            "Show AABB",
            brush.get('show_aabb_bounds', False),
            lambda checked: self.update_object_prop(
                'show_aabb_bounds', checked
            ),
            _Style.CHECKBOX
        )
        form.addRow(show_aabb_cb)
        self._widgets['show_aabb_bounds_cb'] = show_aabb_cb

        type_combo = _make_combo(
            ['Once', 'Multiple'],
            brush.get('trigger_type', 'Once'),
            lambda t: self.update_object_prop('trigger_type', t)
        )
        form.addRow("Trigger Type:", type_combo)
        self._widgets['trigger_type_combo'] = type_combo

        # Activation mode: touch fires on entry; use requires E press.
        collect_activation_combo = _make_combo(
            ['touch', 'use'],
            brush.get('trigger_activation', 'touch'),
            tooltip=(
                "touch — fires when player walks inside\n"
                "use — fires when player presses E while inside"
            )
        )
        form.addRow("Activation:", collect_activation_combo)
        self._widgets['trigger_activation_combo'] = collect_activation_combo

        poll_interval_values = {
            '1.0 s': 1.0,
            '0.5 s': 0.5,
            '0.25 s': 0.25,
        }
        current_poll_interval = float(
            brush.get('trigger_poll_interval', 1.0)
        )
        poll_interval_text = min(
            poll_interval_values,
            key=lambda text: abs(poll_interval_values[text] - current_poll_interval)
        )
        poll_interval_combo = _make_combo(
            list(poll_interval_values),
            poll_interval_text,
            lambda text: self.update_object_prop(
                'trigger_poll_interval',
                poll_interval_values[text]
            ),
        )
        poll_interval_combo.setToolTip(
            'How often this trigger checks for collect_activation'
        )
        form.addRow("Poll interval:", poll_interval_combo)
        self._widgets['trigger_poll_interval_combo'] = poll_interval_combo

        # Use Label: custom HUD prompt shown when collect_activation == 'use'
        use_label_lbl = QLabel("Use Label:")
        use_label_input = QLineEdit(brush.get('use_label', ''))
        use_label_input.setPlaceholderText("Activate")
        use_label_input.editingFinished.connect(
            lambda: self.update_object_prop(
                'use_label',
                use_label_input.text().strip()
            )
        )

        is_use_mode = brush.get('trigger_activation', 'touch') == 'use'
        use_label_lbl.setVisible(is_use_mode)
        use_label_input.setVisible(is_use_mode)

        form.addRow(use_label_lbl, use_label_input)
        self._widgets['trigger_use_label_lbl'] = use_label_lbl
        self._widgets['trigger_use_label_input'] = use_label_input

        def _on_collect_activation_changed(val):
            self.update_object_prop('trigger_activation', val)
            show = (val == 'use')
            use_label_lbl.setVisible(show)
            use_label_input.setVisible(show)

        collect_activation_combo.currentTextChanged.connect(
            _on_collect_activation_changed
        )

        # Detection filters are independent of the trigger action. Any selected
        # category can activate the trigger when its object enters the volume.
        filter_group = QGroupBox("Detection Filters")
        _Style.apply(filter_group, _Style.group_box("#42A5F5", "#1a2a3d"))
        filter_layout = QVBoxLayout(filter_group)
        filter_layout.setSpacing(4)
        filter_layout.setContentsMargins(8, 8, 8, 8)

        from engine import actor_filters
        filters = actor_filters.parse(brush.get('trigger_filters'), default=('player',))
        for filter_name, label, tooltip in (
            ('player', actor_filters.LABELS['player'],
             'Allow the player to activate this trigger'),
            ('props', actor_filters.LABELS['props'],
             'Allow physics props (prop_physics) to activate this trigger. '
             'A plain Prop is scenery and never does.'),
            ('monsters', actor_filters.LABELS['monsters'],
             'Allow monsters to activate this trigger'),
        ):
            cb = _make_checkbox(
                label,
                filter_name in filters,
                lambda checked, name=filter_name: self._set_trigger_filter(name, checked),
                _Style.CHECKBOX
            )
            cb.setToolTip(tooltip)
            filter_layout.addWidget(cb)
            self._widgets[f'trigger_filter_{filter_name}_cb'] = cb

        layout.addWidget(filter_group)

        action_combo = _make_combo(
            ['target', 'hurt', 'teleport'],
            brush.get('trigger_action', 'target'),
            tooltip=(
                "target — fire I/O outputs\n"
                "hurt — damage player\n"
                "teleport — move player to PathNode"
            )
        )
        form.addRow("Action:", action_combo)
        self._widgets['trigger_action_combo'] = action_combo

        # Optional checkpoint, independent of the action: the trigger also
        # quicksaves (or quickloads) the play session when it fires.
        save_combo = _make_combo(
            ['none', 'quicksave', 'quickload'],
            brush.get('trigger_save', 'none'),
            lambda t: self.update_object_prop('trigger_save', t),
            tooltip=(
                "none — no save action\n"
                "quicksave — save the session to the quicksave slot when fired\n"
                "quickload — load the quicksave slot when fired"
            )
        )
        form.addRow("Save:", save_combo)
        self._widgets['trigger_save_combo'] = save_combo

        # Target node (teleport only)
        node_lbl = QLabel("Target Node:")
        node_combo = self._pathnode_combo(
            brush.get('target_node', '')
        )
        node_combo.currentTextChanged.connect(
            lambda t: self.update_object_prop(
                'target_node',
                '' if t.strip() == '(none)' else t.strip()
            )
        )

        is_teleport = (
            brush.get('trigger_action', 'target') == 'teleport'
        )
        node_lbl.setVisible(is_teleport)
        node_combo.setVisible(is_teleport)

        form.addRow(node_lbl, node_combo)
        self._widgets['trigger_target_node_label'] = node_lbl
        self._widgets['trigger_target_node_combo'] = node_combo

        def _on_action_changed(txt):
            self.update_object_prop('trigger_action', txt)

            show = txt == 'teleport'
            node_lbl.setVisible(show)
            node_combo.setVisible(show)

            if txt == 'hurt':
                self.update_object_prop('hurt', True)
            elif brush.get('trigger_action') == 'hurt':
                self.update_object_prop('hurt', False)

        action_combo.currentTextChanged.connect(
            _on_action_changed
        )

        layout.addLayout(form)

        # Damage group
        dmg_group = QGroupBox("Damage")
        dmg_group.setStyleSheet(
            _Style.group_box("#F08000")
        )

        dmg_layout = QVBoxLayout(dmg_group)

        hurt_cb = _make_checkbox(
            "Hurts on contact",
            brush.get('hurt', False),
            self.on_hurt_changed,
            _Style.CHECKBOX
        )
        dmg_layout.addWidget(hurt_cb)
        self._widgets['hurt_cb'] = hurt_cb

        dmg_spin = _make_spin(
            brush.get('hurt_amount', 10),
            1,
            1000
        )
        dmg_spin.setEnabled(brush.get('hurt', False))
        dmg_spin.editingFinished.connect(
            lambda: self.update_object_prop(
                'hurt_amount',
                dmg_spin.value()
            )
        )
        dmg_layout.addLayout(
            _hbox(
                QLabel("Damage Amount:"),
                dmg_spin,
                stretch=False
            )
        )
        self._widgets['damage_spin'] = dmg_spin

        # A trigger that detects Props cannot currently deal player damage.
        # Keep the Damage section visible so its configuration is preserved, but
        # disable it while the Props filter is selected.
        props_filter_cb = self._widgets.get('trigger_filter_props_cb')
        damage_enabled = not (
            props_filter_cb is not None and props_filter_cb.isChecked()
        )
        dmg_group.setEnabled(damage_enabled)
        if props_filter_cb is not None:
            props_filter_cb.toggled.connect(
                lambda checked: (
                    dmg_group.setEnabled(not checked),
                    self._disable_trigger_damage_if_props(checked)
                )
            )
            self._disable_trigger_damage_if_props(props_filter_cb.isChecked())

        layout.addWidget(dmg_group)
        layout.addWidget(self._trigger_dolly_group(brush))
        layout.addStretch()

        return w

    def _trigger_dolly_group(self, brush):
        """The trigger's Dolly Zoom (engine.dolly_zoom): the player's view
        widens as they walk through it, the far wall held or shrinking."""
        from engine.dolly_zoom import (DOLLY_DEFAULTS as D, STRENGTH_RANGE, DIRECTION_NAMES,
                                       MAX_FOV_RANGE, EASE_IN_RANGE, RETURN_TIME_RANGE)
        group = QGroupBox("Dolly Zoom")
        group.setStyleSheet(_Style.group_box("#F08000"))
        box = QVBoxLayout(group)
        on = _make_checkbox(
            "Dolly zoom while walking through", bool(brush.get('dolly_zoom', False)),
            lambda c: self.update_object_prop('dolly_zoom', bool(c)), _Style.CHECKBOX)
        on.setToolTip(
            "The player's view widens as they walk towards the wall ahead,\n"
            "in the trigger's Direction, while they look down it; they keep\n"
            "control. Once: the first walk through only. Multiple: every time.\n"
            "Classic and HD_High both draw it.")
        box.addWidget(on)
        self._widgets['trigger_dolly_cb'] = on
        # Its settings show only while it is ticked.
        settings = QWidget()
        form = QFormLayout(settings)
        form.setContentsMargins(0, 0, 0, 0)
        names = [n.capitalize() for n in DIRECTION_NAMES]
        current = str(brush.get('dolly_direction') or D['dolly_direction']).strip().lower()
        way = _make_combo(
            names, current.capitalize(),
            lambda t: self.update_object_prop('dolly_direction', t.lower()),
            tooltip="Which way the walk runs: the corridor the player looks down.\n"
                    "East +X, West -X, North +Z, South -Z; the 2D views draw it as\n"
                    "orange arrows on the trigger. The effect fades while the player\n"
                    "looks away from it, and comes back when they look down it again.\n"
                    "A set direction is also the way in: a player walking through the\n"
                    "other way sets nothing off (no zoom, no outputs), and a Once\n"
                    "trigger is still to come.\n"
                    "Auto: the trigger's long side, the way the player faces on entry.")
        form.addRow("Direction:", way)
        self._widgets['trigger_dolly_direction_combo'] = way
        rows = (
            ('dolly_strength', "Strength:", STRENGTH_RANGE, 2, 0.1, "",
             "1: the far wall keeps its size (the classic dolly zoom).\n"
             "Above 1: the far wall shrinks as the player nears it -- the\n"
             "corridor grows longer. Below 1: a gentler stretch."),
            ('dolly_max_fov', "Max FOV:", MAX_FOV_RANGE, 0, 5, "\u00b0",
             "The widest the view goes (degrees)."),
            ('dolly_ease_in', "Ease In:", EASE_IN_RANGE, 0, 16, " u",
             "How far into the trigger the effect takes to come in (world units)."),
            ('dolly_return_time', "Return Time:", RETURN_TIME_RANGE, 2, 0.1, " s",
             "Seconds back to the player's own view after they step out."),
        )
        for key, label, bounds, decimals, step, suffix, tip in rows:
            value = brush.get(key, D[key])
            try:
                value = float(value)
            except (TypeError, ValueError):
                value = float(D[key])
            lo, hi = bounds
            if not decimals:
                value, lo, hi = int(round(value)), int(lo), int(hi)
            spin = _make_spin(value, lo, hi, suffix=suffix,
                              decimals=decimals, step=step, tooltip=tip)
            spin.editingFinished.connect(
                lambda k=key, sp=spin: self.update_object_prop(k, float(sp.value())))
            form.addRow(label, spin)
            self._widgets['trigger_' + key + '_spin'] = spin
        settings.setHidden(not on.isChecked())
        on.toggled.connect(lambda c: settings.setHidden(not c))
        box.addWidget(settings)
        self._widgets['trigger_dolly_settings'] = settings
        return group

    def _disable_trigger_damage_if_props(self, props_selected):
        """Temporarily clear trigger damage while Props detection is selected."""
        hurt_cb = self._widgets.get('hurt_cb')
        if hurt_cb is None:
            return

        if props_selected:
            # Remember the state so disabling Props restores exactly what the
            # user had configured before the damage controls were greyed out.
            self._trigger_damage_before_props = hurt_cb.isChecked()
            if hurt_cb.isChecked():
                hurt_cb.setChecked(False)
        else:
            previous = getattr(self, '_trigger_damage_before_props', None)
            if previous is not None:
                hurt_cb.setChecked(previous)
                self._trigger_damage_before_props = None

    def _create_mover_tab(self, brush):
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)

        preview_btn = self._preview_button("▶ Preview Movement", self.toggle_mover_preview)
        layout.addWidget(preview_btn)
        self._widgets['mover_preview_btn'] = preview_btn

        form = QFormLayout()
        form.setSpacing(8)

        for key, label, default in (('speed', "Speed:", 64.0), ('distance', "Distance:", 128.0)):
            inp = QLineEdit(str(brush.get(key, default)))
            inp.editingFinished.connect(lambda k=key, le=inp, d=default:
                                      self.update_object_prop(k, float(le.text()) if le.text() else d))
            form.addRow(label, inp)
            self._widgets[f'{key}_input'] = inp

        # Direction vector
        dir_vec = brush.get('direction', [0, 1, 0])
        dir_widget, dir_inputs = self._vec3_row(dir_vec, lambda v: self.update_object_prop('direction', v))
        form.addRow("Direction:", dir_widget)
        self._widgets['dir_x'], self._widgets['dir_y'], self._widgets['dir_z'] = dir_inputs

        layout.addLayout(form)

        # PathNode waypoint
        path_group = QGroupBox("PathNode Waypoint")
        _Style.apply(path_group, _Style.group_box("#26A69A", "#1a2f2d"))
        path_form = QFormLayout(path_group)
        path_target = self._pathnode_combo(brush.get('path_target', ''))
        path_target.currentTextChanged.connect(
            lambda t: self.update_object_prop('path_target', '' if t.strip() == '(none)' else t.strip()))
        path_form.addRow("Path Target:", path_target)
        self._widgets['mover_path_target_combo'] = path_target
        layout.addWidget(path_group)

        # Options
        opt_group = QGroupBox("Options")
        _Style.apply(opt_group, _Style.group_box("#F08000"))
        opt_layout = QVBoxLayout(opt_group)

        start_cb = _make_checkbox("Start moving immediately", brush.get('start_on', False),
                                  lambda c: self.update_object_prop('start_on', c), _Style.CHECKBOX)
        opt_layout.addWidget(start_cb)
        self._widgets['start_on_cb'] = start_cb

        rotate_cb = _make_checkbox("Rotate continuously (func_rotating)", brush.get('rotate', False),
                                   None, _Style.CHECKBOX)
        opt_layout.addWidget(rotate_cb)
        self._widgets['rotate_cb'] = rotate_cb

        rot_axis = brush.get('rot_axis', [0, 1, 0])
        rot_widget, rot_inputs = self._vec3_row(rot_axis, lambda v: self.update_object_prop('rot_axis', v),
                                                indent=16)
        opt_layout.addWidget(rot_widget)
        self._widgets['rot_ax'], self._widgets['rot_ay'], self._widgets['rot_az'] = rot_inputs

        def on_rotate(checked):
            self.update_object_prop('rotate', checked)
            rot_widget.setVisible(checked)
            if checked:
                self.update_object_prop('direction', [0, 0, 0])
                for k, v in (('dir_x', '0'), ('dir_y', '0'), ('dir_z', '0')):
                    if k in self._widgets:
                        self._widgets[k].setText(v)
            else:
                self.update_object_prop('direction', [0, 1.0, 0])
                for k, v in (('dir_x', '0'), ('dir_y', '1.0'), ('dir_z', '0')):
                    if k in self._widgets:
                        self._widgets[k].setText(v)
            if 'distance_input' in self._widgets:
                self._widgets['distance_input'].setEnabled(not checked)
            for k in ('dir_x', 'dir_y', 'dir_z'):
                if k in self._widgets:
                    self._widgets[k].setEnabled(not checked)

        rotate_cb.toggled.connect(on_rotate)
        rot_widget.setVisible(brush.get('rotate', False))

        layout.addWidget(opt_group)
        layout.addStretch()
        return w

    def _create_door_tab(self, brush):
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)

        preview_btn = self._preview_button("▶ Preview Door", self.toggle_door_preview)
        layout.addWidget(preview_btn)
        self._widgets['door_preview_btn'] = preview_btn

        form = QFormLayout()
        form.setSpacing(8)

        # One door brush, two ways to open: slide along a direction, or
        # swing on a hinge at one end of the leaf like a real door.
        modes = {'slide': "Slide", 'swing': "Swing (hinged)"}
        current_mode = str(brush.get('door_mode', 'slide') or 'slide').lower()
        mode_combo = _make_combo(list(modes.values()), modes.get(current_mode, "Slide"),
                                 tooltip="Slide: the leaf moves along Open Direction.\n"
                                         "Swing: it turns on a hinge at one end of its\n"
                                         "long side, like a real door.")
        form.addRow("Mode:", mode_combo)
        self._widgets['door_mode_combo'] = mode_combo

        dir_combo = _make_combo(['up', 'down', 'north', 'south', 'east', 'west'],
                                brush.get('door_direction', 'up'),
                                lambda t: self.update_object_prop('door_direction', t))
        form.addRow("Open Direction:", dir_combo)
        self._widgets['door_dir_combo'] = dir_combo

        slide_rows = [dir_combo]
        for key, label, default in (('door_distance', "Open Distance:", 128.0),
                                    ('door_lip', "Lip (stay closed):", 8.0),
                                    ('door_speed', "Speed:", 64.0)):
            inp = QLineEdit(str(brush.get(key, default)))
            inp.editingFinished.connect(lambda k=key, le=inp, d=default:
                                      self.update_object_prop(k, float(le.text()) if le.text() else d))
            form.addRow(label, inp)
            self._widgets[f'{key}_input'] = inp
            if key != 'door_speed':
                slide_rows.append(inp)

        hinges = {'min': "-X / -Z end", 'max': "+X / +Z end"}
        hinge_combo = _make_combo(
            list(hinges.values()), hinges.get(str(brush.get('door_hinge', 'min')).lower(),
                                              hinges['min']),
            lambda t: self.update_object_prop(
                'door_hinge', next(k for k, v in hinges.items() if v == t)),
            tooltip="The end of the leaf's long side it hangs from.")
        form.addRow("Hinge:", hinge_combo)
        self._widgets['door_hinge_combo'] = hinge_combo

        angle_spin = _make_spin(int(round(float(brush.get('door_swing_angle', 90.0)))), 1, 180,
                                suffix="\u00b0", tooltip="How wide it opens.")
        angle_spin.editingFinished.connect(
            lambda sp=angle_spin: self.update_object_prop('door_swing_angle',
                                                          float(sp.value())))
        form.addRow("Swing Angle:", angle_spin)
        self._widgets['door_swing_angle_spin'] = angle_spin

        sides = {'away': "Away from the opener", 'positive': "Towards +X / +Z",
                 'negative': "Towards -X / -Z"}
        side_combo = _make_combo(
            list(sides.values()), sides.get(str(brush.get('door_swing_side', 'away')).lower(),
                                            sides['away']),
            lambda t: self.update_object_prop(
                'door_swing_side', next(k for k, v in sides.items() if v == t)),
            tooltip="Away: it swings away from whoever opens it (a\n"
                    "double-acting door). Or always the one way.")
        form.addRow("Opens:", side_combo)
        self._widgets['door_swing_side_combo'] = side_combo
        swing_rows = [hinge_combo, angle_spin, side_combo]

        def show_mode(text):
            swing = text == modes['swing']
            for widget in swing_rows:
                widget.setVisible(swing)
                label = form.labelForField(widget)
                if label is not None:
                    label.setVisible(swing)
            for widget in slide_rows:
                widget.setVisible(not swing)
                label = form.labelForField(widget)
                if label is not None:
                    label.setVisible(not swing)

        def on_mode(text):
            self.update_object_prop(
                'door_mode', next(k for k, v in modes.items() if v == text))
            show_mode(text)

        mode_combo.currentTextChanged.connect(on_mode)
        show_mode(mode_combo.currentText())

        # Doors with the same link name give way together (a double door's
        # leaves): one that reopens for a player takes the others with it.
        link_inp = QLineEdit(str(brush.get('door_link', '') or ''))
        link_inp.setPlaceholderText("e.g. lobby_doors")
        link_inp.setToolTip("Doors with the same link give way together: when one "
                            "reopens for a player, every closing door of the link does.")
        link_inp.editingFinished.connect(
            lambda le=link_inp: self.update_object_prop('door_link', le.text().strip()))
        form.addRow("Linked Doors:", link_inp)
        self._widgets['door_link_input'] = link_inp

        layout.addLayout(form)

        opt_group = QGroupBox("Door Options")
        _Style.apply(opt_group, _Style.group_box("#F08000"))
        opt_layout = QVBoxLayout(opt_group)

        for key, label in (('door_auto_open', "Auto-open when player is near"),
                           ('door_locked', "Locked (requires trigger to open)"),
                           ('door_needs_key', "Requires key to open")):
            cb = _make_checkbox(label, brush.get(key, False),
                                getattr(self, f'on_{key}_changed', None) or (lambda c, k=key: self.update_object_prop(k, c)),
                                _Style.CHECKBOX)
            opt_layout.addWidget(cb)
            self._widgets[f'{key}_cb'] = cb

        # Key dropdown
        key_lbl = QLabel("Key Name:")
        key_combo = _make_combo(list(Prop.KEY_NAMES) + ['custom'],
                                brush.get('door_key_name', Prop.DEFAULT_KEY_NAME),
                                lambda t: self.update_object_prop('door_key_name', t))
        key_lbl.setVisible(brush.get('door_needs_key', False))
        key_combo.setVisible(brush.get('door_needs_key', False))
        opt_layout.addLayout(_hbox(key_lbl, key_combo, stretch=False))
        self._widgets['door_key_input'] = key_combo
        self._widgets['door_key_label'] = key_lbl

        # Link label + select button
        link_lbl = QLabel("")
        link_lbl.setWordWrap(True)
        link_lbl.setStyleSheet("QLabel { padding: 4px; }")
        opt_layout.addWidget(link_lbl)
        self._widgets['door_key_link_label'] = link_lbl

        sel_btn = QPushButton("Select Key Prop ▸")
        sel_btn.setStyleSheet("""
            QPushButton { background-color: #2a5a2a; color: #88FF88; border: 1px solid #44AA44;
                          border-radius: 0px; padding: 4px 8px; font-size: 11px; }
            QPushButton:hover { background-color: #3a6a3a; }
        """)
        sel_btn.setVisible(False)
        sel_btn.clicked.connect(self._select_linked_key_collect)
        opt_layout.addWidget(sel_btn)
        self._widgets['door_key_select_btn'] = sel_btn

        key_combo.currentTextChanged.connect(lambda _: self._update_door_key_link(brush))
        self._update_door_key_link(brush)

        layout.addWidget(opt_group)
        layout.addStretch()
        return w

    def _create_shader_tab(self, brush):
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        stype = brush.get('shader', '<None>')
        factory = {
            'Glass': self._create_glass_properties,
            'Glow': self._create_glow_properties,
            'Water': self._create_water_properties,
            'Fog': self._create_fog_properties,
        }.get(stype)
        if factory:
            layout.addWidget(factory(brush))
        else:
            layout.addWidget(QLabel("No shader-specific properties."))
        layout.addStretch()
        return w

    def _create_glass_properties(self, brush):
        group = QGroupBox("Glass Properties")
        _Style.apply(group, _Style.group_box("#00BFFF"))
        layout = QVBoxLayout(group)
        layout.setSpacing(8)
        form = QFormLayout()
        form.setSpacing(6)

        color_btn = self._color_button(brush.get('glass_color', [0.9, 0.95, 1.0]),
                                       lambda: self._pick_color('glass_color', color_btn, [0.9, 0.95, 1.0]))
        form.addRow("Tint Color:", color_btn)
        self._widgets['glass_color_btn'] = color_btn

        slider, label = _make_slider(self, brush.get('glass_opacity', 0.3), 0, 100,
                                     callback=lambda v: self.update_object_prop('glass_opacity', v))
        form.addRow("Opacity:", _hbox(slider, label, stretch=False))

        layout.addLayout(form)

        # Distortion
        dist_group = QGroupBox("Distortion Effects")
        _Style.apply(dist_group, _Style.group_box("#87CEEB", "#2b3d3b"))
        dist_form = QFormLayout(dist_group)
        for key, label_txt, default, tip in (
            ('glass_distortion', "Warp Strength:", 0.5, "How much the view through glass is warped"),
            ('glass_refraction', "Refraction:", 1.5, "Index of refraction (1.0=air, 1.5=glass, 2.4=diamond)"),
            ('glass_roughness', "Roughness:", 0.0, "Surface roughness (0=clear, 1=frosted)"),
        ):
            if key == 'glass_refraction':
                # IOR is 1.00..2.50, in hundredths. The generic slider helper
                # treats ranges above 100 as raw integers, which would quantise
                # the material's advertised 1.50-style values to whole numbers.
                ior = float(brush.get(key, default))
                slider = QSlider(Qt.Horizontal)
                slider.setRange(100, 250)
                slider.setValue(max(100, min(250, int(round(ior * 100)))))
                label = QLabel(f"{ior:.2f}")

                def _on_ior_change(v, _slider=slider, _label=label):
                    real = v / 100.0
                    _label.setText(f"{real:.2f}")
                    self.update_object_prop('glass_refraction', real)

                slider.valueChanged.connect(_on_ior_change)
                slider.setToolTip(tip)
            else:
                slider, label = _make_slider(
                    self, brush.get(key, default), 0, 100,
                    fmt="{:.2f}",
                    callback=lambda v, k=key: self.update_object_prop(k, v),
                    tooltip=tip)
            dist_form.addRow(label_txt, _hbox(slider, label, stretch=False))
            self._widgets[f'{key}_slider'] = slider
        layout.addWidget(dist_group)

        # Fresnel
        fres_group = QGroupBox("Fresnel Effect")
        _Style.apply(fres_group, _Style.group_box("#98FB98", "#2b3d3b"))
        fres_form = QFormLayout(fres_group)
        slider, label = _make_slider(self, brush.get('glass_fresnel', 0.5), 0, 100,
                                     callback=lambda v: self.update_object_prop('glass_fresnel', v),
                                     tooltip="Edge reflection intensity")
        fres_form.addRow("Intensity:", _hbox(slider, label, stretch=False))
        self._widgets['glass_fresnel_slider'] = slider
        layout.addWidget(fres_group)

        return group

    def _create_glow_properties(self, brush):
        group = QGroupBox("Glow Properties")
        _Style.apply(group, _Style.group_box("#FFD700"))
        layout = QVBoxLayout(group)
        layout.setSpacing(8)
        form = QFormLayout()

        # The brush's one colour (Appearance > Brush Colour, the Asset
        # Browser's Tint): what it glows in, and lights with when emissive.
        color_btn = self._color_button(self.editor.brush_colour(brush),
                                       lambda: self._pick_brush_colour(color_btn))
        color_btn.setToolTip("The brush's colour -- the same setting as Appearance >\n"
                             "Brush Colour and the Asset Browser's Tint button: what it\n"
                             "glows in, and lights its surroundings with when Emissive.")
        form.addRow("Glow Color:", color_btn)
        self._widgets['glow_color_btn'] = color_btn

        slider, label = _make_slider(self, brush.get('glow_intensity', 3.0), 300, 1000,
                                     fmt="{:.2f}", callback=lambda v: self.update_object_prop('glow_intensity', v))
        form.addRow("Intensity:", _hbox(slider, label, stretch=False))
        self._widgets['glow_intensity_slider'] = slider

        glowing_cb = _make_checkbox(
            "Glowing", not brush.get('glow_off', False),
            lambda checked: self.update_object_prop('glow_off', not checked),
            _Style.CHECKBOX)
        glowing_cb.setToolTip(
            "Whether the brush glows when the map starts. Off, it is drawn as an\n"
            "ordinary brush in its colour and gives no light, until a GlowOn or\n"
            "ToggleGlow input switches it on (GlowOff switches it off again).")
        form.addRow("", glowing_cb)
        self._widgets['glow_glowing_cb'] = glowing_cb

        self._add_emissive_rows(
            form, brush, 'glow',
            "The brush lights its surroundings in the colour it glows: its tint,\n"
            "if it has one, else its colour. This is how neon is made.\n"
            "Off, the brush is not a light and costs nothing extra.")

        layout.addLayout(form)
        return group

    def _add_emissive_rows(self, form, brush, prefix, tooltip):
        """The Emissive checkbox with its Light Intensity and Light Radius.

        The one set of controls for everything that can glow -- a decal, a
        Glow brush, water -- so the amount of light is always set the same
        way: two numeric fields, never a slider in one place and a number in
        another. *brush* is the object's properties (a brush is its own).
        """
        emissive_cb = _make_checkbox(
            "Emissive", bool(brush.get('emissive', False)),
            lambda checked: self.update_object_prop('emissive', bool(checked)),
            _Style.CHECKBOX)
        emissive_cb.setToolTip(tooltip)
        form.addRow("", emissive_cb)
        self._widgets[prefix + '_emissive_cb'] = emissive_cb
        emissive_rows = []
        for key, label_text, default, top, tip in (
                ('emissive_intensity', "Light Intensity:", 1.0, 100.0,
                 "How bright the emitted light is, as a Light's intensity."),
                ('emissive_radius', "Light Radius:", 256.0, 100000.0,
                 "How far the emitted light reaches, in world units.")):
            spin = QDoubleSpinBox()
            spin.setRange(0.0, top)
            spin.setDecimals(2)
            spin.setSingleStep(0.1 if top <= 100.0 else 16.0)
            try:
                spin.setValue(float(brush.get(key, default)))
            except (TypeError, ValueError):
                spin.setValue(default)
            spin.setToolTip(tip)
            spin.valueChanged.connect(
                lambda value, k=key: self.update_object_prop(k, float(value)))
            label = QLabel(label_text)
            form.addRow(label, spin)
            emissive_rows.append((label, spin))
            self._widgets[prefix + '_' + key] = spin
            self._widgets[prefix + '_' + key + '_label'] = label

        def set_emissive_rows_visible(visible):
            for label, spin in emissive_rows:
                label.setVisible(bool(visible))
                spin.setVisible(bool(visible))

        emissive_cb.toggled.connect(set_emissive_rows_visible)
        set_emissive_rows_visible(bool(brush.get('emissive', False)))

    def _create_water_properties(self, brush):
        group = QGroupBox("Water Properties")
        _Style.apply(group, _Style.group_box("#00CED1"))
        layout = QVBoxLayout(group)
        layout.setSpacing(8)

        quality_cb = _make_checkbox(
            "High quality",
            water_high_quality(brush),
            self._set_water_high_quality,
            _Style.CHECKBOX)
        quality_cb.setToolTip(
            "This water brush only.\n"
            "On: depth-based colour, shoreline foam, caustics and reflections\n"
            "of the scene. Off: cheap water - waves, refraction and sky\n"
            "reflection only (faster).")
        self._widgets['water_quality_cb'] = quality_cb

        plane_cb = _make_checkbox(
            "Draw top surface only",
            brush.get('water_plane', False),
            lambda c: self.update_object_prop('water_plane', c),
            _Style.CHECKBOX)
        self._widgets['water_plane_cb'] = plane_cb
        layout.addLayout(_hbox(quality_cb, plane_cb, spacing=16))

        form = QFormLayout()
        form.setSpacing(6)

        color_btn = self._color_button(
            brush.get('water_tint', [0.0, 0.4, 0.6]),
            lambda: self._pick_color('water_tint', color_btn, [0.0, 0.4, 0.6]))
        form.addRow("Water Tint:", color_btn)
        self._widgets['water_color_btn'] = color_btn

        for key, label_txt, default, tip in (
            ('water_opacity', "Opacity:", 0.5, "Surface opacity"),
        ):
            slider, label = _make_slider(
                self, brush.get(key, default), 0, 100,
                callback=lambda v, k=key: self.update_object_prop(k, v),
                tooltip=tip)
            form.addRow(label_txt, _hbox(slider, label, stretch=False))
            self._widgets[f'{key}_slider'] = slider

        self._add_emissive_rows(
            form, brush, 'water',
            "The water glows in its Water Tint and lights its surroundings\n"
            "in that colour, from its surface: lava, toxic waste, a lit pool.\n"
            "Off, the water is not a light and costs nothing extra.")
        self._add_water_caustics_row(brush, form)
        layout.addLayout(form)

        dist_group = QGroupBox("Distortion Effects")
        _Style.apply(dist_group, _Style.group_box("#87CEEB", "#2b3d3b"))
        dist_form = QFormLayout(dist_group)
        dist_form.setSpacing(6)
        for key, label_txt, default, tip in (
            ('water_distortion', "Warp Strength:", 0.5,
             "How much the view through water is warped"),
            ('water_refraction', "Refraction:", 1.333,
             "Index of refraction (1.00=air, 1.333=water, 1.50=glass)"),
            ('water_roughness', "Roughness:", 0.0,
             "Surface roughness (0=clear, 1=rough)"),
        ):
            if key == 'water_refraction':
                ior = float(brush.get(key, default))
                slider = QSlider(Qt.Horizontal)
                slider.setRange(100, 250)
                slider.setValue(max(100, min(250, int(round(ior * 100)))))

                label = QLabel(f"{ior:.2f}")

                def _on_ior_change(v, _label=label):
                    real = v / 100.0
                    _label.setText(f"{real:.2f}")
                    self.update_object_prop('water_refraction', real)

                slider.valueChanged.connect(_on_ior_change)
                slider.setToolTip(tip)
            else:
                slider, label = _make_slider(
                    self, brush.get(key, default), 0, 100,
                    fmt="{:.2f}",
                    callback=lambda v, k=key: self.update_object_prop(k, v),
                    tooltip=tip)
            dist_form.addRow(label_txt, _hbox(slider, label, stretch=False))
            self._widgets[f'{key}_slider'] = slider
        layout.addWidget(dist_group)

        wave_group = QGroupBox("Surface")
        _Style.apply(wave_group, _Style.group_box("#48D1CC", "#2b3d3b"))
        wave_layout = QFormLayout(wave_group)
        wave_layout.setSpacing(6)

        wave_cb = _make_checkbox(
            "Enable Waves",
            brush.get('water_wave_enabled', True),
            lambda c: self.update_object_prop('water_wave_enabled', c),
            _Style.CHECKBOX)
        wave_layout.addRow("", wave_cb)
        self._widgets['water_wave_cb'] = wave_cb

        wave_h = min(float(brush.get('water_wave_height', 0.5)), 1.0)
        slider, label = _make_slider(
            self, wave_h, 0, 100,
            callback=lambda v: self.update_object_prop('water_wave_height', v),
            tooltip="Amplitude of the waves")
        wave_layout.addRow("Wave Height:", _hbox(slider, label, stretch=False))
        self._widgets['water_wave_h_slider'] = slider

        spread = min(max(float(brush.get('water_wave_spread', 1.0)), 0.0), 1.0)
        slider, label = _make_slider(
            self, spread, 0, 100,
            callback=lambda v: self.update_object_prop('water_wave_spread', v),
            tooltip="How far apart the waves are. Left: tight, choppy water "
                    "(the earlier look). Right: a broad, calm swell.")
        wave_layout.addRow("Wave Spacing:", _hbox(slider, label, stretch=False))
        self._widgets['water_wave_spread_slider'] = slider

        self._add_water_flow_rows(brush, wave_layout)

        layout.addWidget(wave_group)

        return group

    def _add_water_caustics_row(self, brush, form):
        """"Caustics": Off, Top, Side or Both -- the moving light the water
        casts on what is above it (Top), beside it (Side, for water behind
        glass) or both, in its Water Tint -- and its Reach (16 to 4096 world
        units) and Strength (0 to 8), shown while caustics are on. Off takes
        those settings off the brush: water without caustics costs nothing for them."""
        from engine.water_caustics import (CHOICES, DEFAULT_REACH, DEFAULT_STRENGTH,
                                           REACH_MAX, REACH_MIN, SIDES, STRENGTH_MAX,
                                           UP, mode_of, reach_of, strength_of)
        names = [choice.capitalize() for choice in CHOICES]
        mode = mode_of(brush)
        current = {0: 'Off', UP: 'Top', SIDES: 'Side', UP | SIDES: 'Both'}.get(mode, 'Off')
        combo = _make_combo(
            names, current,
            tooltip="Moving light the water casts, in its Water Tint.\n"
                    "Top: on what is above it (a ceiling, a bridge).\n"
                    "Side: out through its sides (water behind glass).\n"
                    "Both: above and beside it.\n"
                    "Off: none, at no cost.")
        form.addRow("Caustics:", combo)
        slider, value_label = _make_slider(
            self, reach_of(brush), int(REACH_MIN), int(REACH_MAX), fmt="{:.0f}",
            tooltip="How far the caustics reach from the water, in world units "
                    "(a player is about 64 tall): above it for Top, out from "
                    "its sides for Side. Full strength to half this, gone at it.")
        reach_label = QLabel("Caustic Reach:")
        form.addRow(reach_label, _hbox(slider, value_label, stretch=False))
        # Strength: 0 to STRENGTH_MAX in hundredths (a slider holds integers).
        strength_slider = QSlider(Qt.Horizontal)
        strength_slider.setRange(0, int(STRENGTH_MAX * 100))
        strength_slider.setValue(int(round(strength_of(brush) * 100)))
        strength_slider.setToolTip(
            "How bright the caustics are: 1 is as they come, 0 none, "
            f"up to {STRENGTH_MAX:.0f} for bright water in a dark room.")
        strength_value = QLabel(f"{strength_of(brush):.2f}")
        strength_label = QLabel("Caustic Strength:")
        form.addRow(strength_label, _hbox(strength_slider, strength_value, stretch=False))
        self._widgets['water_caustics_combo'] = combo
        self._widgets['water_caustic_reach_slider'] = slider
        self._widgets['water_caustic_strength_slider'] = strength_slider
        reach_rows = (reach_label, slider, value_label,
                      strength_label, strength_slider, strength_value)

        def show_reach(on):
            for widget in reach_rows:
                widget.setVisible(on)

        def chosen(text):
            value = text.strip().lower()
            on = value != 'off'
            show_reach(on)
            if not on:
                self._remove_object_props(('water_caustics', 'caustic_reach',
                                           'caustic_strength'))
                return
            self.update_object_prop('water_caustics', value)
            if float(slider.value()) != DEFAULT_REACH:
                self.update_object_prop('caustic_reach', float(slider.value()))
            if strength_slider.value() / 100.0 != DEFAULT_STRENGTH:
                self.update_object_prop('caustic_strength', strength_slider.value() / 100.0)

        def reach_chosen(value):
            if combo.currentText() != 'Off':
                self.update_object_prop('caustic_reach', float(value))

        show_reach(mode != 0)
        combo.currentTextChanged.connect(chosen)
        slider.valueChanged.connect(reach_chosen)

        def strength_chosen(value):
            strength_value.setText(f"{value / 100.0:.2f}")
            if combo.currentText() != 'Off':
                self.update_object_prop('caustic_strength', value / 100.0)

        strength_slider.valueChanged.connect(strength_chosen)

    def _add_water_flow_rows(self, brush, form):
        """"Direction": ticked, the water flows -- N, S, E or W, at its Flow
        Speed -- and both controls show; unticked, they hide and the brush's
        flow keys go, leaving the water exactly as it was before. The
        controls keep their values while the panel is open, so ticking it
        again brings the same flow back."""
        flow = brush.get('water_flow')
        direction = flow.strip().upper() if isinstance(flow, str) else ''
        flowing = direction in WATER_FLOW_DIRECTIONS
        directions = list(WATER_FLOW_DIRECTIONS)

        flow_cb = _make_checkbox("Direction", flowing, None, _Style.CHECKBOX)
        flow_cb.setToolTip("Make the water flow: its waves, ripples, foam and "
                           "caustics drift the way chosen beside it.\nOff: still "
                           "water, exactly as before.")
        combo = _make_combo(directions, direction if flowing else directions[0],
                            tooltip="The way the water flows: north (+Z), south, "
                                    "east (+X) or west")
        # One letter: as wide as that and its arrow, beside the checkbox.
        from editor.form_layout import SNUG
        combo.setProperty(SNUG, True)
        widest = max(combo.fontMetrics().horizontalAdvance(d) for d in directions)
        combo.setFixedWidth(widest + 54)
        combo.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)
        form.addRow("", _hbox(flow_cb, combo, spacing=10))
        speed = water_flow_speed(brush)
        slider, value_label = _make_slider(
            self, speed, int(WATER_FLOW_SPEED_MIN), int(WATER_FLOW_SPEED_MAX),
            fmt="{:.0f}", tooltip="How fast the water flows, in world units a "
                                  "second (a player is about 64 tall)")
        speed_label = QLabel("Flow Speed:")
        form.addRow(speed_label, _hbox(slider, value_label, stretch=False))
        self._widgets['water_flow_cb'] = flow_cb
        self._widgets['water_flow_combo'] = combo
        self._widgets['water_flow_speed_slider'] = slider

        flow_rows = (combo, speed_label, slider, value_label)

        def show_rows(on):
            for widget in flow_rows:
                widget.setVisible(on)

        def toggled(on):
            show_rows(on)
            if on:
                self.update_object_prop('water_flow', combo.currentText())
                self.update_object_prop('water_flow_speed', float(slider.value()))
            else:
                self._remove_object_props(('water_flow', 'water_flow_speed'))

        def direction_chosen(text):
            if flow_cb.isChecked():
                self.update_object_prop('water_flow', text)

        def speed_chosen(value):
            if flow_cb.isChecked():
                self.update_object_prop('water_flow_speed', float(value))

        show_rows(flowing)
        flow_cb.toggled.connect(toggled)
        combo.currentTextChanged.connect(direction_chosen)
        slider.valueChanged.connect(speed_chosen)

    def _remove_object_props(self, keys):
        """Take *keys* off the current brush (back to how it was without
        them), as a property edit: journalled, repainted, unsaved."""
        obj = self.current_object
        if not isinstance(obj, dict):
            return
        removed = [obj.pop(key) for key in keys if key in obj]
        if not removed:
            return
        self.editor.state.mark_world_changed([obj])
        if not self._populating:
            self.editor.view_3d.update()
            for v in ('view_top', 'view_front', 'view_side'):
                if hasattr(self.editor, v):
                    getattr(self.editor, v).update()
            self.editor.mark_as_modified()

    def _create_fog_properties(self, brush):
        group = QGroupBox("Fog Properties")
        _Style.apply(group, _Style.group_box("#B0C4DE"))
        layout = QFormLayout(group)
        layout.setSpacing(8)

        color_btn = self._color_button(brush.get('fog_color', [0.5, 0.6, 0.7]),
                                       lambda: self._pick_color('fog_color', color_btn, [0.5, 0.6, 0.7]))
        layout.addRow("Fog Color:", color_btn)
        self._widgets['fog_color_btn'] = color_btn

        density_inp = QLineEdit(str(brush.get('fog_density', 2.0)))
        density_inp.editingFinished.connect(
            lambda: self.update_object_prop('fog_density', float(density_inp.text()) if density_inp.text() else 2.0))
        layout.addRow("Density:", density_inp)
        self._widgets['fog_density_input'] = density_inp

        return group

    def _create_appearance_tab(self, brush):
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        form = QFormLayout()
        form.setSpacing(8)

        current = self.editor.brush_colour(brush)
        btn = self._color_button(current, lambda: self._pick_brush_colour(btn), size=(140, 32))
        reset = QPushButton("Reset")
        reset.setFixedSize(60, 32)
        reset.setToolTip("Reset to default grey")
        reset.clicked.connect(lambda: self._reset_brush_colour(btn))
        form.addRow("Brush Colour:", _hbox(btn, reset, stretch=False))
        self._widgets['brush_colour_btn'] = btn

        layout.addLayout(form)
        layout.addStretch()
        return w

    # ────────────────────────────
    # Thing population
    # ────────────────────────────
    def populate_for_thing(self, thing):
        scroll = QScrollArea(self)
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        _Style.apply(scroll.verticalScrollBar(), _Style.SCROLL_V)

        content = QWidget(scroll)
        layout = QVBoxLayout(content)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(4)

        # Name row (shared with brush layout)
        name_layout = QFormLayout()
        name_layout.setSpacing(4)
        name_lbl = QLabel("Name:")
        _Style.apply(name_lbl, _Style.NAME_LBL)
        name_inp = QLineEdit(str(thing.properties.get('name', '')))
        _Style.apply(name_inp, _Style.NAME_INP)
        name_inp.setPlaceholderText("Enter name...")
        name_inp.editingFinished.connect(lambda: self.update_object_prop('name', name_inp.text()))

        id_btn = QPushButton("ID")
        _Style.apply(id_btn, _Style.ID_BTN)
        id_btn.setFixedWidth(32)
        id_btn.setToolTip("Show/hide UUID")

        name_row = QHBoxLayout()
        name_row.setSpacing(4)
        name_row.addWidget(name_inp, 1)
        name_row.addWidget(id_btn)

        name_layout.addRow(name_lbl, name_row)

        uuid_field = QLineEdit(thing.properties.get('id', ''))
        _Style.apply(uuid_field, _Style.ID_FIELD)
        uuid_field.setReadOnly(True)
        uuid_field.setVisible(False)
        name_layout.addRow("", uuid_field)
        self._widgets['uuid_field'] = uuid_field

        id_btn.clicked.connect(lambda: uuid_field.setVisible(not uuid_field.isVisible()))

        tname = getattr(thing, 'name', '') or thing.properties.get('name', '')
        tid = thing.properties.get('id', '')
        sources = self._find_targeting_sources(tname, tid) if (tname or tid) else []
        if sources:
            txt = ", ".join(f"{n} ({t})" for n, t in sources)
            lbl = QLabel(txt)
            _Style.apply(lbl, _Style.TARGETED)
            lbl.setWordWrap(True)
            name_layout.addRow("Targeted by:", lbl)

        layout.addLayout(name_layout)

        self.tab_widget = QTabWidget(content)
        _Style.apply(self.tab_widget, _Style.TAB_BAR)
        self.tab_widget.setUsesScrollButtons(True)

        props_tab = self._create_thing_properties_tab(thing)
        self.tab_widget.addTab(props_tab, "Properties")

        if isinstance(thing, Prop):
            # Never the tab on screen when a page appears: added empty and
            # built, from the Prop's values then, the first time it is shown.
            # Building it with every Prop page was over half the page's
            # widgets (a placed model is a Prop: the commonest selection).
            # Only a prop_physics has physics, so only it has a Physics tab; a
            # Prop is scenery and gets its collision alone, on a Collision tab.
            if _is_physics_prop(thing):
                self._add_deferred_tab(
                    lambda t=thing: self._create_prop_physics_tab(t), "Physics")
            else:
                self._add_deferred_tab(
                    lambda t=thing: self._create_prop_collision_tab(t), "Collision")
            # Animation (a model's Rotate): on every Prop page, built on first
            # showing like Physics, and hidden unless the Prop shows a model.
            # Always present, so the tabs after it keep their indexes, and
            # switching Representation shows or hides it without a rebuild
            # (_refresh_animation_tab).
            index = self._add_deferred_tab(
                lambda t=thing: self._create_prop_animation_tab(t), "Animation")
            self._widgets['animation_tab'] = self.tab_widget.widget(index)
            self._refresh_animation_tab(thing)

        advanced_tab = self._create_thing_advanced_tab(thing)
        if advanced_tab is not None:
            self.tab_widget.addTab(advanced_tab, "Advanced")

        if IO_AVAILABLE:
            etype = get_entity_type_for_io(thing)
            if etype and etype in IO_REGISTRY:
                self._defer_io_tab(lambda t=thing: self._create_io_tab_for_thing(t))

        layout.addWidget(self.tab_widget)

        entity_type = thing.properties.get('type')
        if entity_type:
            from plugins.manager import get_manager
            plugin_tabs = get_manager().property_tabs_for(entity_type)
            if plugin_tabs:
                pending = {}
                for label, factory in plugin_tabs:
                    placeholder = QWidget()
                    placeholder_layout = QVBoxLayout(placeholder)
                    placeholder_layout.setContentsMargins(0, 0, 0, 0)
                    index = self.tab_widget.addTab(placeholder, label)
                    pending[index] = (placeholder, factory)
                self.tab_widget._fio_pending_tabs = pending

                def build_plugin_tab(index, widget=self.tab_widget, entity=thing):
                    pending_tabs = widget._fio_pending_tabs
                    if index not in pending_tabs:
                        return
                    placeholder, factory = pending_tabs.pop(index)
                    try:
                        inner = factory(entity)
                    except Exception as exc:
                        debug_log("Plugins", f"custom tab build failed ({exc})")
                        return
                    if inner is not None:
                        configure_property_forms(inner)
                        placeholder.layout().addWidget(inner)

                self.tab_widget.currentChanged.connect(build_plugin_tab)
                build_plugin_tab(self.tab_widget.currentIndex())

        layout.addStretch()
        configure_property_forms(content)
        scroll.setWidget(content)
        self.main_layout.addWidget(scroll)
        self._page = scroll
        # The page may later be parked in the cache. Keep the Prop-specific
        # widget/layout handles with it so restoring the page cannot leave
        # callbacks pointing at a deleted QFormLayout.
        if isinstance(thing, Prop):
            self._capture_page_bindings(scroll)

    def _create_thing_properties_tab(self, thing) -> QWidget:
        w = QWidget(self.tab_widget)
        tab_layout = QVBoxLayout(w)
        tab_layout.setContentsMargins(8, 8, 8, 8)
        tab_layout.setSpacing(4)
        form = QFormLayout()
        tab_layout.addLayout(form)

        if isinstance(thing, Prop):
            model_mode = True
            is_prop = isinstance(thing, Prop)
            mode_combo = None

            if _is_physics_prop(thing):
                # A prop_physics's Interaction comes first, and Collection
                # (shown while it is Collectible) right under it, above
                # Representation. Built before this page's representation
                # rows exist: a previous page's must not be refreshed.
                self._prop_render_form = None
                self._prop_sprite_path_row = None
                self._build_collect_ui(form, thing)

            if is_prop:
                render_mode = str(
                    thing.properties.get('render_mode', 'model')
                ).lower()
                mode_combo = _make_combo(
                    ['Model', 'Sprite'],
                    'Sprite' if render_mode == 'billboard' else 'Model',
                    None,
                    tooltip=(
                        "Model renders the Prop as its 3D model. Sprite "
                        "renders it as a camera-facing 2D sprite."
                    ),
                )
                model_mode = render_mode != 'billboard'

                # Representation is added before every row it shows and hides,
                # so all of them sit below it and it never moves. Added after
                # them, switching to Model inserted three visible rows above
                # the control and pushed it down the panel mid-click.
                form.addRow("Representation:", mode_combo)

            model_path_widget = self.add_model_path_widget(form, thing)
            scale_before = form.rowCount()
            self.add_vector3_widget(form, thing, 'scale')
            rotation_before = form.rowCount()
            self.add_vector3_widget(form, thing, 'rotation')
            tint_before = form.rowCount()
            self._add_tint_widget(form, thing)
            self._add_gui_screen_widget(form, thing)

            if is_prop:
                sprite_widget = QWidget(w)
                sprite_layout = QHBoxLayout(sprite_widget)
                sprite_layout.setContentsMargins(0, 0, 0, 0)
                sprite_edit = QLineEdit(
                    str(thing.properties.get('sprite_path', ''))
                )
                sprite_edit.setReadOnly(True)
                sprite_btn = QPushButton("...")
                sprite_btn.setFixedWidth(30)

                def pick_sprite():
                    fp, _ = get_open_asset_file(
                        self, "Select Billboard Sprite", "assets/sprites",
                        "Image Files (*.png *.jpg *.jpeg *.bmp)"
                    )
                    if fp:
                        try:
                            rel = os.path.relpath(fp, ".").replace("\\", "/")
                        except Exception:
                            rel = fp
                        if rel.startswith("./"):
                            rel = rel[2:]
                        self.update_object_prop('sprite_path', rel)
                        sprite_edit.setText(rel)

                sprite_btn.clicked.connect(pick_sprite)
                sprite_layout.addWidget(sprite_edit)
                sprite_layout.addWidget(sprite_btn)
                form.addRow("Sprite Path:", sprite_widget)

                sprite_size_widget = QWidget(w)
                sprite_size_layout = QHBoxLayout(sprite_size_widget)
                sprite_size_layout.setContentsMargins(0, 0, 0, 0)
                sprite_size = thing.properties.get('sprite_size', [32.0, 32.0])
                if not isinstance(sprite_size, (list, tuple)) or len(sprite_size) < 2:
                    sprite_size = [32.0, 32.0]
                sprite_inputs = []
                for idx in range(2):
                    spin = QDoubleSpinBox()
                    spin.setRange(1.0, 4096.0)
                    spin.setDecimals(1)
                    spin.setSingleStep(1.0)
                    spin.setValue(float(sprite_size[idx]))
                    spin.valueChanged.connect(
                        lambda value, idx=idx: self._on_prop_sprite_size_changed(
                            thing, idx, value
                        )
                    )
                    sprite_size_layout.addWidget(spin)
                    sprite_inputs.append(spin)
                sprite_size_layout.addStretch()
                form.addRow("Sprite Size:", sprite_size_widget)

                self._widgets['prop_render_mode_combo'] = mode_combo
                self._widgets['prop_sprite_path_edit'] = sprite_edit
                self._widgets['prop_sprite_size_inputs'] = sprite_inputs

                model_path_row = form.getWidgetPosition(model_path_widget)[0]
                variant_combo = self._prop_variant_combo
                variant_row = form.getWidgetPosition(variant_combo)[0]
                scale_row = scale_before
                rotation_row = rotation_before
                tint_row = tint_before
                sprite_path_row = form.getWidgetPosition(sprite_widget)[0]
                sprite_size_row = form.getWidgetPosition(sprite_size_widget)[0]
                self._prop_render_form = form
                self._prop_model_path_row = model_path_row
                self._prop_sprite_path_row = sprite_path_row
                self._prop_sprite_size_row = sprite_size_row

                def set_representation(label):
                    is_model = label == 'Model'
                    self.update_object_prop(
                        'render_mode', 'model' if is_model else 'billboard'
                    )
                    # Switching to Model with no mesh yet would leave the Prop
                    # with nothing to draw, so give it the default one. Only
                    # when the field is empty: an authored model is never
                    # replaced, and nothing is added to a billboard Prop.
                    if is_model:
                        # A Prop model representation always has a concrete mesh:
                        # with none chosen yet it is the Oil Barrel -- the whole
                        # preset, as if picked from Presets (Browse changes it).
                        default_model = getattr(
                            type(thing), 'DEFAULT_MODEL_PATH', '')
                        if not thing.properties.get('model_path') and default_model:
                            for key, value in (model_settings(default_model)
                                               or {'model_path': default_model}).items():
                                self.update_object_prop(key, value)
                            preset_combo = self._widgets.get('prop_model_preset_combo')
                            if preset_combo is not None:
                                preset_combo.setCurrentText('Oil Barrel')
                            variant_combo.setCurrentText('None')
                    else:
                        # Restore the Prop's resolved visual asset rather than a
                        # generic placeholder: weapon -> gun1, key -> its key,
                        # health -> health.png, custom -> custom sprite.
                        if thing.properties.get('collect_enabled'):
                            default_sprite = thing.get_collect_sprite_path()
                        else:
                            default_sprite = thing.properties.get(
                                'sprite_path',
                                'assets/sprites/pickup.png',
                            )
                        self.update_object_prop('sprite_path', default_sprite)
                        self.update_object_prop('sprite_size', [32.0, 32.0])
                        sprite_edit.setText(default_sprite)
                        for spin, value in zip(sprite_inputs, (32.0, 32.0)):
                            spin.blockSignals(True)
                            spin.setValue(value)
                            spin.blockSignals(False)
                    for row in (model_path_row, scale_row, rotation_row, tint_row):
                        self._set_form_row_visible(form, row, is_model)
                    for row in (sprite_path_row, sprite_size_row):
                        self._set_form_row_visible(form, row, not is_model)
                    refresh_variant_row()
                    self._refresh_animation_tab(thing)

                def refresh_variant_row():
                    shown = (thing.properties.get('render_mode', 'model') != 'billboard'
                             and oil_barrel_variant(thing.properties.get('model_path'))
                             is not None)
                    self._set_form_row_visible(form, variant_row, shown)

                mode_combo.currentTextChanged.connect(set_representation)
                for row in (model_path_row, scale_row, rotation_row, tint_row):
                    self._set_form_row_visible(form, row, model_mode)
                for row in (sprite_path_row, sprite_size_row):
                    self._set_form_row_visible(form, row, not model_mode)
                refresh_variant_row()

                # Collection type can own the sprite path, so the appearance row
                # is further narrowed by _refresh_prop_collection_appearance().
                self._refresh_prop_collection_appearance(thing)

            # Collision lives on the Prop's Collision tab, or a
            # prop_physics's Physics tab.

            if IO_AVAILABLE:
                note = QLabel("Use the I/O tab for advanced targeting")
                note.setStyleSheet(
                    "QLabel { color: #88AAFF; font-style: italic; padding: 4px; }"
                )
                form.addRow("", note)

        if isinstance(thing, Effect):
            self._build_effect_ui(form, thing)

        if isinstance(thing, Light):
            self.add_color_picker_widget(form, thing, 'colour')
            self._build_attach_to_mover(form, thing)
            self._build_follow_path(form, thing)

        if isinstance(thing, (Light, LightVolume)):
            from editor.texture_light_panel import build_texture_colour_rows
            build_texture_colour_rows(self, form, thing)

        if isinstance(thing, Decal):
            # Rides the mover in play: slid and turned with it (a sign on a
            # lift's wall, a mark on a turning door).
            self._build_attach_to_mover(form, thing, prefix='decal_')

        if isinstance(thing, Portal):
            self._build_attach_to_mover(form, thing, prefix='portal_')
            form.addRow(QLabel(""))  # spacer
            self._build_portal_target(form, thing)

        # Prop interaction/collection controls use human-facing concepts
        # rather than exposing the serialized collect_* / carry_* schema.
        # A plain Prop is scenery and has none of them: carrying, collecting
        # and exploding are a prop_physics's.
        if isinstance(thing, Prop):
            self._prop_form = form
        if _is_physics_prop(thing):
            # Interaction and Collection were built first (above).
            self._build_explosive_ui(form, thing)

        # Explicit primary properties. Props have a dedicated editor above:
        # do not expose their serialized implementation fields as a flat list.
        primary_properties = getattr(
            thing,
            'EDITOR_PRIMARY_PROPERTIES',
            (),
        )

        if primary_properties and not isinstance(thing, Prop):
            self._iterate_thing_properties(
                form,
                thing,
                property_keys=primary_properties,
            )

        if isinstance(thing, PlayerStart):
            self._build_player_start_primary(form, thing)
            self._build_player_start_weapon(form, thing)
            self._build_player_start_sky_image(form, thing)
            from editor.sky_cycle_panel import build_sky_cycle_row
            build_sky_cycle_row(self, form, thing)
            from editor.hd_sky_panel import build_hd_sky_section
            build_hd_sky_section(self, form, thing, CollapsibleSection)

        if isinstance(thing, LevelChanger):
            self._build_destination_spawn(form, thing)

        # Type-specific grouped editors (already visually grouped).
        if isinstance(thing, PathNode):
            self._build_pathnode_group(tab_layout, thing)

        if isinstance(thing, LogicCamera):
            self._build_logic_camera_group(tab_layout, thing)

        if isinstance(thing, LogicSpawner):
            self._build_spawner_group(tab_layout, thing)

        if isinstance(thing, Shake):
            self._build_shake_group(tab_layout, thing)

        if isinstance(thing, LogicState):
            self._build_keyvalue_group(tab_layout, thing)

        if isinstance(thing, Monster):
            self._build_monster_groups(tab_layout, thing)

        entity_type = thing.properties.get('type')
        if entity_type:
            from plugins.manager import get_manager
            plugin_sections = get_manager().property_sections_for(entity_type)
            for label, factory, expanded in plugin_sections:
                section = CollapsibleSection(label, expanded=expanded)
                section.setObjectName(f"fio_property_section:{label}")
                _wire_plugin_lazy_section(section, factory, thing, label)
                tab_layout.insertWidget(
                    max(0, tab_layout.count() - 1),
                    section)

        tab_layout.addStretch()
        return w

    def _create_thing_advanced_tab(self, thing):
        """Build the dedicated Advanced tab from explicitly classified properties.

        Advanced properties must be explicitly listed by the Thing class in
        EDITOR_ADVANCED_PROPERTIES. Generic/unclassified properties no longer
        automatically become Advanced.
        """
        advanced_properties = getattr(thing, 'EDITOR_ADVANCED_PROPERTIES', ())

        if not advanced_properties:
            return None

        adv_form = QFormLayout()
        adv_form.setSpacing(4)

        self._iterate_thing_properties(
            adv_form,
            thing,
            property_keys=advanced_properties,
        )

        if adv_form.rowCount() == 0:
            return None

        w = QWidget(self.tab_widget)
        tab_layout = QVBoxLayout(w)
        tab_layout.setContentsMargins(8, 8, 8, 8)
        tab_layout.setSpacing(4)

        section = CollapsibleSection(
            "Other Properties",
            expanded=True,
            count=adv_form.rowCount(),
        )
        section.addLayout(adv_form)

        tab_layout.addWidget(section)
        tab_layout.addStretch()

        return w

    def _create_prop_physics_tab(self, thing):
        """A prop_physics's Physics tab: its dynamics and its collision."""
        w = QWidget(self.tab_widget)
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        layout.setSpacing(4)
        self._build_prop_physics_group(layout, thing)
        layout.addStretch()
        return w

    #: A plain Prop's one collision choice, and what each saves.
    PROP_COLLISION_CHOICES = (
        ('Off', {'no_collision': True}),
        ('AABB', {'no_collision': False, 'collision_shape': 'aabb'}),
        ('Mesh', {'no_collision': False, 'collision_shape': 'mesh'}),
        ('Simplified', {'no_collision': False, 'collision_shape': 'simple'}),
    )

    @staticmethod
    def _prop_collision_label(props):
        """Which of PROP_COLLISION_CHOICES *props* is."""
        if props.get('no_collision', False):
            return 'Off'
        shape = str(props.get('collision_shape', 'mesh')).lower()
        return {'mesh': 'Mesh', 'simple': 'Simplified'}.get(shape, 'AABB')

    def _create_prop_collision_tab(self, thing):
        """A Prop's Collision tab: Off, AABB or Mesh (the default). A Prop is
        scenery -- physics, carrying, collecting and exploding are a
        prop_physics's -- so this is all it has."""
        w = QWidget(self.tab_widget)
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        layout.setSpacing(4)
        form = QFormLayout()
        form.setSpacing(4)
        choices = dict(self.PROP_COLLISION_CHOICES)

        def on_collision(label):
            # One choice is one undo step, however many keys it writes.
            if not self._populating:
                self._close_shared_edit_burst()
                self.editor.save_state()
            for key, value in choices.get(label, {}).items():
                self.update_object_prop(key, value, checkpoint=False)
            self._close_shared_edit_burst()
            self._collision_changed(thing)

        combo = _make_combo(
            [label for label, _ in self.PROP_COLLISION_CHOICES],
            self._prop_collision_label(thing.properties),
            on_collision,
            tooltip=(
                "Off: nothing collides with it; the player walks through.\n"
                "AABB: it collides as a box around its model. Cheap.\n"
                "Mesh: it collides as its model's actual shape. Costs more, "
                "in proportion to the model's triangles.\n"
                "Simplified: it collides as a few convex pieces fitted to its "
                "model -- its collision file's, else generated. Cheap and "
                "close; the default for new models (settings.ini "
                "simplified_collision).\n"
                "A Prop shown as a sprite has no model, so does not collide."
            ),
        )
        form.addRow("Collision:", combo)
        self._widgets['prop_collision_combo'] = combo
        self._add_collision_preview_rows(form, thing)
        section = CollapsibleSection("Collision", expanded=True,
                                     count=form.rowCount())
        section.addLayout(form)
        layout.addWidget(section)
        layout.addStretch()
        return w

    def _add_collision_preview_rows(self, form, thing):
        """Show (draw the selected model's collision in the views, as Play
        builds it), a line saying where a Simplified model's collision comes
        from, and Edit / Save / Discard (editor.collision_edit)."""
        from editor import collision_edit
        config = getattr(self.editor, 'config', None)
        shown = bool(config is not None and config.getboolean(
            'Display', 'show_model_collision', fallback=False))
        show_cb = _make_checkbox("Show", shown, self._set_show_model_collision,
                                 _Style.CHECKBOX)
        show_cb.setToolTip(
            "Draw a selected model's collision in the 2D and 3D views, as Play "
            "would build it: green outlines for Simplified pieces, the box for "
            "AABB, the triangles for Mesh. Changing the choice above redraws it.")
        form.addRow("", show_cb)
        self._widgets['prop_collision_show_cb'] = show_cb

        status = QLabel("")
        status.setWordWrap(True)
        _Style.apply(status, _Style.TARGETED)
        form.addRow("", status)
        self._widgets['prop_collision_status'] = status

        row = QHBoxLayout()
        row.setSpacing(4)
        buttons = {}
        for text, tip, action in (
                ("Edit", "Put this model's collision into the scene as clip brushes "
                         "to edit like any brush (vertices, gizmo, undo); Save writes "
                         "the model's collision file", collision_edit.start),
                ("Save", "Write the edited pieces to the model's collision file "
                         "(every Prop showing this model uses it)", collision_edit.save),
                ("Discard", "Take the edited pieces out of the scene; nothing is "
                            "written", collision_edit.discard)):
            button = QPushButton(text)
            button.setToolTip(tip)
            button.clicked.connect(
                lambda _=False, a=action: (a(self.editor, thing),
                                           self._refresh_collision_status(thing)))
            row.addWidget(button)
            buttons[text] = button
        row.addStretch()
        form.addRow("", row)
        self._widgets['prop_collision_buttons'] = buttons
        self._refresh_collision_status(thing)

    def _refresh_collision_status(self, thing):
        """The Collision rows' status line and buttons, for *thing* now."""
        from editor import collision_edit
        status = self._widgets.get('prop_collision_status')
        buttons = self._widgets.get('prop_collision_buttons') or {}
        if status is None:
            return
        try:
            if not thing.properties.get('model_path'):
                status.setText("No model: nothing to collide with.")
                editing = False
            else:
                editing = bool(collision_edit.editing_pieces(self.editor, thing))
                shape = str(thing.properties.get('collision_shape', 'mesh')).lower()
                if editing or shape == 'simple':
                    status.setText(collision_edit.describe(self.editor, thing))
                else:
                    status.setText("Simplified would use: "
                                   + collision_edit.describe(self.editor, thing))
        except RuntimeError:            # the label went with its page
            return
        has_model = bool(thing.properties.get('model_path'))
        if 'Edit' in buttons:
            buttons['Edit'].setEnabled(has_model)
            buttons['Edit'].setText("Select Pieces" if editing else "Edit")
        for name in ('Save', 'Discard'):
            if name in buttons:
                buttons[name].setEnabled(editing)

    def _set_show_model_collision(self, checked):
        """The Show box: ``[Display] show_model_collision``, saved, and the
        views redrawn at once."""
        config = getattr(self.editor, 'config', None)
        if config is None:
            return
        if not config.has_section('Display'):
            config.add_section('Display')
        config.set('Display', 'show_model_collision', 'True' if checked else 'False')
        save = getattr(self.editor, 'save_config', None)
        if save is not None:
            save()
        self.editor.update_views()

    def _collision_changed(self, thing):
        """A collision choice changed: the views redraw it now (the Show
        overlay follows the choice) and the status line says what it is."""
        self._refresh_collision_status(thing)
        self.editor.update_views()

    def _add_prop_solid_row(self, form, thing):
        """The Solid checkbox; returns it."""
        solid_cb = _make_checkbox(
            "Solid",
            not bool(thing.properties.get('no_collision', True)),
            lambda checked: self.update_object_prop('no_collision', not bool(checked)),
            _Style.CHECKBOX,
        )
        solid_cb.setToolTip(
            "Collide with this prop: the player and other props cannot pass through it."
        )
        form.addRow("", solid_cb)
        self._widgets['prop_solid_cb'] = solid_cb
        return solid_cb

    def _build_prop_physics_group(self, parent_layout, thing):
        """A prop_physics's dynamics and collision as one Physics section.
        It always has physics, so there is nothing to switch it on with."""
        physics_form = QFormLayout()
        physics_form.setSpacing(4)

        solid_cb = self._add_prop_solid_row(physics_form, thing)

        def set_checkbox(widget, value):
            previous_block = widget.blockSignals(True)
            try:
                widget.setChecked(bool(value))
            finally:
                widget.blockSignals(previous_block)

        mass = max(MIN_MASS, float(thing.properties.get('mass', STANDARD_MASS)))
        mass_spin = _kg_spin(MIN_MASS, mass)
        mass_spin.setToolTip(
            "What the prop weighs, in kilograms, for pushing and other Prop "
            "physics. Heavier props are harder to move and bounce lower. From "
            f"{_kg_text(HEAVY_MASS)} the player cannot push it: it pushes the "
            "player, and crushes a player it pins to a wall."
        )
        mass_spin.valueChanged.connect(
            lambda kg: self.update_object_prop('mass', float(kg))
        )
        physics_form.addRow("Mass:", mass_spin)
        self._widgets['prop_mass_spin'] = mass_spin

        gravity_cb = _make_checkbox(
            "Gravity",
            bool(thing.properties.get('gravity', True)),
            lambda checked: self.update_object_prop('gravity', bool(checked)),
            _Style.CHECKBOX,
        )
        gravity_cb.setToolTip(
            "Apply world gravity to this prop while physics is enabled."
        )
        physics_form.addRow("", gravity_cb)
        self._widgets['prop_gravity_cb'] = gravity_cb

        linear_damping = min(
            100.0,
            max(0.0, float(thing.properties.get('linear_damping', 0.08)))
        )
        linear_damping_spin = QDoubleSpinBox()
        linear_damping_spin.setRange(0.0, 100.0)
        linear_damping_spin.setDecimals(3)
        linear_damping_spin.setSingleStep(0.01)
        linear_damping_spin.setValue(linear_damping)
        linear_damping_spin.setToolTip(
            "Air/overall linear damping applied to the prop's velocity."
        )
        linear_damping_spin.valueChanged.connect(
            lambda value: self.update_object_prop('linear_damping', value)
        )
        physics_form.addRow("Linear Damping:", linear_damping_spin)
        self._widgets['prop_linear_damping_spin'] = linear_damping_spin

        angular_damping = min(
            100.0,
            max(0.0, float(thing.properties.get('angular_damping', 0.12)))
        )
        angular_damping_spin = QDoubleSpinBox()
        angular_damping_spin.setRange(0.0, 100.0)
        angular_damping_spin.setDecimals(3)
        angular_damping_spin.setSingleStep(0.01)
        angular_damping_spin.setValue(angular_damping)
        angular_damping_spin.setToolTip(
            "Angular damping value used by prop rotation physics."
        )
        angular_damping_spin.valueChanged.connect(
            lambda value: self.update_object_prop('angular_damping', value)
        )
        physics_form.addRow("Angular Damping:", angular_damping_spin)
        self._widgets['prop_angular_damping_spin'] = angular_damping_spin

        friction = min(1.0, max(0.0, float(thing.properties.get('friction', 0.55))))
        friction_spin = QDoubleSpinBox()
        friction_spin.setRange(0.0, 1.0)
        friction_spin.setDecimals(2)
        friction_spin.setSingleStep(0.05)
        friction_spin.setValue(friction)
        friction_spin.setToolTip(
            "Ground friction coefficient. 0.0 = slides freely, 1.0 = very strong friction."
        )
        friction_spin.valueChanged.connect(
            lambda value: self.update_object_prop('friction', value)
        )
        physics_form.addRow("Friction:", friction_spin)
        self._widgets['prop_friction_spin'] = friction_spin

        rolls_cb = _make_checkbox(
            "Rolls like a ball",
            bool(thing.properties.get('rolls', False)),
            lambda checked: self.update_object_prop('rolls', bool(checked)),
            _Style.CHECKBOX,
        )
        rolls_cb.setToolTip(
            "Turn as a ball rolling along the ground, losing far less speed "
            "to friction than a sliding prop. Collision stays the AABB."
        )
        physics_form.addRow("", rolls_cb)
        self._widgets['prop_rolls_cb'] = rolls_cb

        topples_cb = _make_checkbox(
            "Falls over like a barrel",
            bool(thing.properties.get('topples', False)),
            None,
            _Style.CHECKBOX,
        )

        def on_topples_toggled(checked):
            self.update_object_prop('topples', bool(checked))
            # Only a solid body can fall over: ticking this says that is
            # what the prop is (unticking leaves Solid as it is).
            if checked and not solid_cb.isChecked():
                set_checkbox(solid_cb, True)
                self.update_object_prop('no_collision', False)

        topples_cb.toggled.connect(on_topples_toggled)
        topples_cb.setToolTip(
            "Needs Solid; ticking this ticks it. "
            "Knocked hard enough -- run into, hit by another prop, dropped, "
            "or stood on a steep slope -- it goes over and lies on its side, "
            "rolling across its length. Picking it up stands it up again. "
            "A prop that rolls like a ball does not."
        )
        physics_form.addRow("", topples_cb)
        self._widgets['prop_topples_cb'] = topples_cb

        bounciness = min(1.0, max(0.0, float(thing.properties.get('bounciness', 0.0) or 0.0)))
        bounciness_spin = QDoubleSpinBox()
        bounciness_spin.setRange(0.0, 1.0)
        bounciness_spin.setDecimals(2)
        bounciness_spin.setSingleStep(0.05)
        bounciness_spin.setValue(bounciness)
        bounciness_spin.setToolTip(
            "Share of its speed the prop keeps when it hits the floor or a "
            "wall. Mass takes it away: from "
            f"{_kg_text(HEAVY_MASS)} it does not bounce at all."
        )
        bounciness_spin.valueChanged.connect(
            lambda value: self.update_object_prop('bounciness', float(value))
        )
        physics_form.addRow("Bounciness:", bounciness_spin)
        self._widgets['prop_bounciness_spin'] = bounciness_spin

        self._add_prop_collision_shape_rows(physics_form, thing)

        section = CollapsibleSection(
            "Physics",
            expanded=True,
            count=physics_form.rowCount(),
        )
        section.addLayout(physics_form)
        parent_layout.addWidget(section)

    def _add_prop_collision_shape_rows(self, form, thing):
        """The Collision Shape and Collision Size rows."""
        physics_form = form
        # Two shapes, both taken from the model: a box around it (AABB, the
        # default and the cheap one) or its actual triangles (Mesh). Physics
        # honours the choice. 'auto', which older maps hold, is AABB.
        shape_mode = str(thing.properties.get('collision_shape', 'aabb')).lower()
        shape_labels = {
            'aabb': 'AABB',
            'mesh': 'Mesh',
            'simple': 'Simplified',
        }
        shape_combo = _make_combo(
            list(shape_labels.values()),
            shape_labels.get(shape_mode, 'AABB'),
            None,
            tooltip=(
                "AABB: collisions use a box derived from the model's bounds. "
                "Cheap, and the steady choice for anything stacked.\n"
                "Mesh: collisions use the model's actual shape -- other physics "
                "objects rest on its real surface and are stopped by its real "
                "sides. Costs more, in proportion to the model's triangles.\n"
                "Simplified: a few convex pieces fitted to the model (its "
                "collision file's, else generated): close to Mesh, far cheaper.\n"
                "Newly placed custom models use Mesh by default; the Ball and "
                "Oil Barrel presets and older maps keep AABB."
            ),
        )
        reverse_shape_labels = {label: value for value, label in shape_labels.items()}

        def on_shape_changed(label):
            self.update_object_prop(
                'collision_shape',
                reverse_shape_labels.get(label, 'aabb'),
            )
            self._collision_changed(thing)

        shape_combo.currentTextChanged.connect(on_shape_changed)
        if _is_physics_prop(thing):
            # A prop_physics always collides as its Simplified shape
            # (engine.prop_entity.PROP_PHYSICS_COLLISION_SHAPE): shown, not
            # chosen. Show and Edit below still work on it.
            shape_combo.blockSignals(True)
            shape_combo.setCurrentText(shape_labels['simple'])
            shape_combo.blockSignals(False)
            shape_combo.setEnabled(False)
            shape_combo.setToolTip(
                "A prop_physics always collides as its Simplified shape: a few "
                "convex pieces fitted to its model (its collision file's, else "
                "generated) -- close to its real shape and far cheaper than its "
                "triangles. Show draws it; Edit changes it.")
        physics_form.addRow("Collision Shape:", shape_combo)
        self._widgets['prop_collision_shape_combo'] = shape_combo
        self._add_collision_preview_rows(physics_form, thing)

        collision_size = thing.properties.get('collision_size')
        cs_widget, cs_inputs = self._vec3_row(
            collision_size if collision_size else [0, 0, 0],
            lambda v: self._on_collision_size_changed(v, thing)
        )
        cs_label = QLabel("Collision Size:")
        cs_label.setToolTip(
            "Custom collision box size (0,0,0 = automatic model bounds)"
        )
        physics_form.addRow(cs_label, cs_widget)
        self._widgets['prop_collision_size_inputs'] = cs_inputs

    @staticmethod
    def _shows_animation_tab(thing):
        """Whether *thing* has an Animation tab: a Prop showing a model."""
        if not isinstance(thing, Prop):
            return False
        props = thing.properties
        return (str(props.get('render_mode', 'model')).lower() == 'model'
                and bool(props.get('model_path')))

    def _refresh_animation_tab(self, thing):
        """Show the page's Animation tab only while *thing* shows a model;
        hidden, a Rotate preview of it stops."""
        holder = self._widgets.get('animation_tab')
        tabs = self.tab_widget
        if holder is None or tabs is None:
            return
        index = tabs.indexOf(holder)
        if index < 0:
            return
        shown = self._shows_animation_tab(thing)
        tabs.setTabVisible(index, shown)
        preview = getattr(self.editor, 'rotate_preview', None)
        if not shown and preview is not None and preview.prop is thing:
            self.editor.stop_rotate_preview()

    #: The Animation tab's Axis and Mode choices, in the order of
    #: model_rotate.ROTATE_AXES and ROTATE_MODES.
    ROTATE_AXIS_LABELS = ("Auto (thinnest side)", "X", "Y", "Z")
    ROTATE_MODE_LABELS = ("Continuous", "Swing", "Turn to angle")

    def _create_prop_animation_tab(self, thing):
        """A model Prop's Animation tab: its Rotate, and a Preview of it."""
        w = QWidget(self.tab_widget)
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        layout.setSpacing(4)
        form = QFormLayout()
        form.setSpacing(4)
        self._build_rotate_ui(form, thing)
        section = CollapsibleSection("Rotate", expanded=True, count=form.rowCount())
        section.addLayout(form)
        layout.addWidget(section)
        layout.addStretch()
        return w

    def _build_rotate_ui(self, form, thing):
        """The Rotate rows (engine.model_rotate): off by default; on, the
        model turns about its own axis in Play -- continuously, swinging or
        turning to an angle -- from the start, or when an I/O input starts
        it."""
        from engine.model_rotate import (ROTATE_DEFAULTS, ROTATE_AXES, ROTATE_MODES,
                                         MAX_ROTATE_SPEED, MAX_ROTATE_ANGLE,
                                         MAX_ROTATE_EASE, CONTINUOUS, SWING, TURN,
                                         rotate_mode)
        props = thing.properties

        def number(key):
            try:
                value = float(props.get(key, ROTATE_DEFAULTS[key]))
            except (TypeError, ValueError):
                return ROTATE_DEFAULTS[key]
            return value if math.isfinite(value) else ROTATE_DEFAULTS[key]

        rotate_cb = _make_checkbox("Rotate", bool(props.get('rotate_enabled', False)),
                                   None, _Style.CHECKBOX)
        rotate_cb.setToolTip(
            "The model rotates about one of its own axes in Play -- round and "
            "round, swinging back and forth, or turning to an angle -- from the "
            "start, or when an I/O input starts it.")
        form.addRow("", rotate_cb)
        from engine.model_rotate import physics_owns_turn
        if physics_owns_turn(props):
            note = QLabel("Physics is on, so the physics simulation turns this "
                          "model: Rotate does not run in Play.")
            note.setWordWrap(True)
            note.setStyleSheet("color: #FFAC1C;")
            self._widgets['rotate_physics_note'] = note
            form.addRow("", note)

        mode_labels = self.ROTATE_MODE_LABELS
        mode = rotate_mode(props)
        mode_combo = _make_combo(
            list(mode_labels), mode_labels[ROTATE_MODES.index(mode)],
            tooltip="Continuous: round and round (a fan, a wheel, a reel).\n"
                    "Swing: back and forth across Angle, centred on how it was "
                    "placed (a CCTV camera, a sign, a pendulum).\n"
                    "Turn to angle: turns by Angle and stops; again, it turns "
                    "back (a valve, a lever, a hatch).")
        form.addRow("Mode:", mode_combo)

        labels = self.ROTATE_AXIS_LABELS
        axis = str(props.get('rotate_axis', 'auto')).lower()
        if axis not in ROTATE_AXES:
            axis = 'auto'
        axis_combo = _make_combo(
            list(labels), labels[ROTATE_AXES.index(axis)],
            tooltip="The model's own axis it rotates about. Auto: its thinnest "
                    "side -- a reel's, a fan's, a wheel's or a valve's hub.")
        form.addRow("Axis:", axis_combo)

        speed_spin = _make_spin(
            number('rotate_speed'), -MAX_ROTATE_SPEED, MAX_ROTATE_SPEED,
            suffix=" °/s", decimals=1, step=15.0,
            tooltip="Degrees a second. Continuous: its full speed, negative "
                    "turns the other way. Swing and Turn: how fast it moves.")
        form.addRow("Speed:", speed_spin)

        angle_label = QLabel("Angle:")
        angle_spin = _make_spin(
            number('rotate_angle'), -MAX_ROTATE_ANGLE, MAX_ROTATE_ANGLE,
            suffix=" °", decimals=1, step=15.0,
            tooltip="Swing: the whole arc it sweeps, centred on how it was "
                    "placed. Turn to angle: how far it turns (negative: the "
                    "other way).")
        form.addRow(angle_label, angle_spin)

        ease_label = QLabel("Ease in / out:")
        ease_spin = _make_spin(
            number('rotate_ease'), 0.0, MAX_ROTATE_EASE, suffix=" s", decimals=2,
            step=0.1,
            tooltip="Seconds to get up to speed when started and to come to "
                    "rest when stopped. 0: at once. (Turn to angle always "
                    "eases in and out.)")
        form.addRow(ease_label, ease_spin)

        autostart_cb = _make_checkbox(
            "Rotating at start", bool(props.get('rotate_autostart', False)),
            None, _Style.CHECKBOX)
        autostart_cb.setToolTip(
            "Rotating from the moment Play starts (Turn to angle: already "
            "turned). Off, it waits for a StartRotate or ToggleRotate input.")
        form.addRow("", autostart_cb)

        note = QLabel(
            "In Play, the I/O inputs StartRotate, StopRotate, ToggleRotate, "
            "ReverseRotate and SetRotateSpeed control it, and the outputs "
            "OnRotateStarted and OnRotateStopped fire as it starts and comes "
            "to rest.")
        note.setWordWrap(True)
        note.setStyleSheet(
            "QLabel { color: #88AAFF; font-style: italic; padding: 4px; }")
        form.addRow("", note)

        preview_btn = self._preview_button("▶ Preview Rotate", self.toggle_rotate_preview)
        preview_btn.setToolTip(
            "Rotate the model in the 3D view, as it will in Play (Turn to "
            "angle: there and back again). Stops when pressed again, the "
            "selection changes, the map is saved or Play starts; the model "
            "goes back as placed.")
        preview = getattr(self.editor, 'rotate_preview', None)
        if preview is not None and preview.prop is thing:
            # Rebuilt while its preview runs: the button shows it running.
            preview_btn.blockSignals(True)
            preview_btn.setChecked(True)
            preview_btn.setText("■ Stop Preview")
            preview_btn.blockSignals(False)
        form.addRow("", preview_btn)

        self._widgets.update({
            'rotate_enabled_cb': rotate_cb,
            'rotate_mode_combo': mode_combo,
            'rotate_axis_combo': axis_combo,
            'rotate_speed_spin': speed_spin,
            'rotate_angle_spin': angle_spin,
            'rotate_ease_spin': ease_spin,
            'rotate_autostart_cb': autostart_cb,
            'rotate_preview_btn': preview_btn,
        })
        rows = (mode_combo, axis_combo, speed_spin, angle_label, angle_spin,
                ease_label, ease_spin, autostart_cb, preview_btn)

        def previewing():
            preview = getattr(self.editor, 'rotate_preview', None)
            return (preview is not None and preview.active
                    and preview.prop is self.current_object)

        def refresh():
            on = rotate_cb.isChecked()
            for widget in rows:
                widget.setEnabled(on)
            chosen = ROTATE_MODES[mode_labels.index(mode_combo.currentText())] \
                if mode_combo.currentText() in mode_labels else CONTINUOUS
            # Angle: Swing's arc, Turn's angle. Ease: Continuous and Swing.
            angle_label.setText("Swing arc:" if chosen == SWING else "Turn angle:")
            for widget in (angle_label, angle_spin):
                widget.setVisible(chosen != CONTINUOUS)
            for widget in (ease_label, ease_spin):
                widget.setVisible(chosen != TURN)

        def on_rotate(checked):
            self.update_object_prop('rotate_enabled', bool(checked))
            if not checked and previewing():
                self.editor.stop_rotate_preview()
            refresh()

        def on_mode(label):
            if label not in mode_labels:
                return
            self.update_object_prop('rotate_mode', ROTATE_MODES[mode_labels.index(label)])
            refresh()           # the running preview restarts in the new mode

        def on_axis(label):
            if label not in labels:
                return
            self.update_object_prop('rotate_axis', ROTATE_AXES[labels.index(label)])
            if previewing():
                # The axis is chosen as a preview starts (Auto measures the
                # model): start again about the new one.
                self.editor.start_rotate_preview(self.current_object)

        # Speed, Angle and Ease are read by the preview every tick.
        rotate_cb.toggled.connect(on_rotate)
        mode_combo.currentTextChanged.connect(on_mode)
        axis_combo.currentTextChanged.connect(on_axis)
        speed_spin.valueChanged.connect(
            lambda v: self.update_object_prop('rotate_speed', float(v)))
        angle_spin.valueChanged.connect(
            lambda v: self.update_object_prop('rotate_angle', float(v)))
        ease_spin.valueChanged.connect(
            lambda v: self.update_object_prop('rotate_ease', float(v)))
        autostart_cb.toggled.connect(
            lambda checked: self.update_object_prop('rotate_autostart', bool(checked)))
        refresh()

    def _build_effect_ui(self, form, thing):
        """Compact authoring UI for the one Effect primitive."""
        props = thing.properties

        type_combo = QComboBox()
        type_combo.addItems(list(EFFECT_TYPES))
        type_combo.setCurrentText(
            str(props.get('effect_type', 'FIRE')).upper()
        )
        form.addRow("Type:", type_combo)

        preview_check = QCheckBox("Preview")
        preview_check.setToolTip(
            "Editor-only preview and billboard AABB. Runtime behavior is unchanged."
        )
        preview_check.setChecked(bool(props.get('preview', False)))
        form.addRow("Preview:", preview_check)

        volume_widget, _volume_slider = self._explosion_volume_row(thing)
        form.addRow("Volume:", volume_widget)
        shake_widget, _shake_slider = self._explosion_shake_row(thing)
        form.addRow("Shake:", shake_widget)
        from engine.explosions import BLAST_DEFAULTS
        form.addRow(self._section("Blast"))
        self._blast_rows(form, thing, BLAST_DEFAULTS, "the middle of its fireball")

        fire_combo = _fire_variant_combo(props.get("fire_texture"))
        fire_label = QLabel("Fire:")
        form.addRow(fire_label, fire_combo)
        # Over a fire and where an explosion goes off, unless turned off.
        haze_check = _make_checkbox("Heat haze", False, None, _Style.CHECKBOX)
        haze_check.toggled.connect(lambda on: self.update_object_prop('heat_haze', bool(on)))
        form.addRow("", haze_check)

        orb_combo = QComboBox()
        orb_textures = [
            (f"Orb {index:02d}", f"assets/textures/effects/orb{index:02d}.gif")
            for index in range(1, 6)
        ]
        for label, path in orb_textures:
            orb_combo.addItem(label, path)

        current_orb = str(
            props.get("orb_texture", orb_textures[0][1])
        ).replace("\\", "/")
        orb_index = next(
            (index for index, (_, path) in enumerate(orb_textures)
             if path == current_orb),
            0,
        )
        orb_combo.setCurrentIndex(orb_index)
        orb_label = QLabel("Orb:")
        form.addRow(orb_label, orb_combo)

        custom_widget = QWidget()
        custom_layout = QHBoxLayout(custom_widget)
        custom_layout.setContentsMargins(0, 0, 0, 0)
        custom_layout.setSpacing(4)
        custom_edit = QLineEdit(str(props.get("custom_gif", "")))
        custom_edit.setReadOnly(True)
        custom_edit.setToolTip("Animated GIF used by the CUSTOM effect type.")
        custom_button = QPushButton("Browse...")
        custom_button.setToolTip("Choose a GIF for this CUSTOM effect.")

        def pick_custom_gif():
            project_root = _project_root()
            start = os.path.join(
                project_root, "assets", "textures", "effects"
            )
            os.makedirs(start, exist_ok=True)
            fp, _ = get_open_asset_file(
                self,
                "Select Custom Effect GIF",
                start,
                "GIF Files (*.gif)",
            )
            if fp:
                rel = _normalise_project_asset_path(fp)
                if rel:
                    self.update_object_prop("custom_gif", rel)
                    custom_edit.setText(rel)

        custom_button.clicked.connect(pick_custom_gif)
        custom_layout.addWidget(custom_edit, 1)
        custom_layout.addWidget(custom_button)
        custom_label = QLabel("GIF:")
        form.addRow(custom_label, custom_widget)

        loop_check = QCheckBox("Loop")
        loop_check.setToolTip(
            "Loop the CUSTOM GIF. Enabled by default, like FIRE and ORB."
        )
        loop_check.setChecked(bool(props.get("custom_loop", True)))
        loop_check.toggled.connect(
            lambda value: self.update_object_prop("custom_loop", bool(value))
        )
        loop_label = QLabel("Loop:")
        form.addRow(loop_label, loop_check)

        def refresh_fire_texture():
            effect_type = str(
                thing.properties.get("effect_type", "FIRE")
            ).upper()
            show_fire = effect_type == "FIRE"
            show_orb = effect_type == "ORB"
            show_custom = effect_type == "CUSTOM"
            fire_label.setVisible(show_fire)
            fire_combo.setVisible(show_fire)
            show_haze = show_fire or effect_type == "EXPLOSION"
            haze_check.setVisible(show_haze)
            if show_haze:
                haze_check.blockSignals(True)
                haze_check.setChecked(bool(thing.properties.get('heat_haze', True)))
                haze_check.blockSignals(False)
                haze_check.setToolTip(
                    "Hot air shimmers over the flame, bending what is seen through it."
                    if show_fire else
                    "The air over and around the fireball shimmers, bending what is "
                    "seen through it, and settles as the fireball burns out.")
            orb_label.setVisible(show_orb)
            orb_combo.setVisible(show_orb)
            custom_label.setVisible(show_custom)
            custom_widget.setVisible(show_custom)
            loop_label.setVisible(show_custom)
            loop_check.setVisible(show_custom)
            loop_check.setEnabled(show_custom)
            preview_check.setEnabled(True)

        def fire_texture_changed(index):
            path = fire_combo.itemData(index)
            if path:
                self.update_object_prop("fire_texture", str(path))

        fire_combo.currentIndexChanged.connect(fire_texture_changed)

        def orb_texture_changed(index):
            path = orb_combo.itemData(index)
            if path:
                self.update_object_prop("orb_texture", str(path))

        orb_combo.currentIndexChanged.connect(orb_texture_changed)

        preview_check.toggled.connect(
            lambda value: self.update_object_prop('preview', bool(value))
        )

        def add_scaled_slider(label, key, minimum, maximum, default, fmt):
            scale = 100
            widget = QWidget()
            h = QHBoxLayout(widget)
            h.setContentsMargins(0, 0, 0, 0)
            slider = QSlider(Qt.Horizontal)
            slider.setRange(
                int(minimum * scale),
                int(maximum * scale),
            )
            value = float(props.get(key, default))
            value = max(minimum, min(maximum, value))
            slider.setValue(int(round(value * scale)))
            value_label = QLabel(fmt.format(value))
            value_label.setMinimumWidth(56)

            def changed(raw):
                real = raw / scale
                value_label.setText(fmt.format(real))
                self.update_object_prop(key, real)

            slider.valueChanged.connect(changed)
            h.addWidget(slider, 1)
            h.addWidget(value_label)
            form.addRow(label + ":", widget)
            return slider, value_label

        width_slider, width_label = add_scaled_slider(
            "Width", "width", 4.0, 256.0, 32.0, "{:.1f}"
        )
        height_slider, height_label = add_scaled_slider(
            "Height", "height", 4.0, 256.0, 46.0, "{:.1f}"
        )
        add_scaled_slider("Intensity", "intensity", 0.0, 3.0, 1.0, "{:.2f}")

        light_check = QCheckBox("Enable intrinsic light")
        light_check.setChecked(bool(props.get('light_enabled', True)))
        light_check.toggled.connect(
            lambda value: self.update_object_prop('light_enabled', bool(value))
        )
        form.addRow("Light:", light_check)

        add_scaled_slider("Radius", "light_radius", 16.0, 512.0, 128.0, "{:.1f}")
        add_scaled_slider(
            "Brightness", "light_intensity", 0.0, 8.0, 2.5, "{:.2f}"
        )

        self.add_color_picker_widget(
            form, thing, 'colour',
            label="Colour:",
            dialog_title="Choose Effect Colour",
        )
        self.add_color_picker_widget(
            form, thing, 'light_colour',
            label="Light Colour:",
            dialog_title="Choose Effect Light Colour",
        )

        lifetime_slider, lifetime_label = add_scaled_slider(
            "Lifetime", "lifetime", 0.05, 3.0, 0.5, "{:.2f} s"
        )
        lifetime_slider.setToolTip(
            "How long its explosion plays: an EXPLOSION's, or any Effect's "
            "when it is sent Explode.")

        # Explosion: play it here, what happens after, fires around it.
        play_button = QPushButton("\u25B6 Play explosion")
        play_button.setToolTip(
            "Play this Effect's explosion in the 3D view, with its light, "
            "sound and particles. In the editor it is a preview (nothing "
            "changes, no outputs fire); in Play it sends Explode.")
        play_button.clicked.connect(lambda: self._play_effect_explosion(thing))
        form.addRow("Explosion:", play_button)

        return_check = QCheckBox("Burns again after exploding")
        return_check.setToolTip(
            "When sent Explode, play the explosion and then go back to this "
            "type (a FIRE burns again). Off: it becomes an EXPLOSION for good.")
        return_check.setChecked(returns_after_explosion(props))
        return_check.toggled.connect(
            lambda on: self.update_object_prop('return_after_explosion', bool(on)))
        form.addRow("", return_check)

        flames = self._leaves_flames_rows(form, thing, "this Effect")

        def refresh_explosion_controls():
            kind = str(thing.properties.get('effect_type', 'FIRE')).upper()
            return_check.setVisible(kind != 'EXPLOSION')
            return_check.setText(
                "Burns again after exploding" if kind == 'FIRE'
                else "Back to %s after exploding" % kind)
            flames.refresh()

        # Particle emitter: optional on every type, the whole of PARTICLES.
        emitter_combo = QComboBox()
        emitter_combo.addItems(list(EMITTER_PRESETS))
        emitter_combo.setToolTip(
            "Stateless GPU particles drawn with this Effect. On a PARTICLES "
            "Effect, Width and Height are the emitter's extent."
        )
        current_emitter = str(props.get("emitter", EMITTER_NONE)).upper()
        if current_emitter not in EMITTER_PRESETS:
            current_emitter = EMITTER_NONE
        emitter_combo.setCurrentText(current_emitter)
        form.addRow("Emitter:", emitter_combo)
        rate_slider, _ = add_scaled_slider(
            "Rate", "emitter_rate", 0.0, 1.0, 1.0, "{:.2f}"
        )
        rate_slider.setToolTip("Fraction of the emitter's particles alive at once.")
        scale_slider, _ = add_scaled_slider(
            "Particle Scale", "emitter_scale",
            EMITTER_SCALE_RANGE[0], EMITTER_SCALE_RANGE[1], 1.0, "{:.2f}x"
        )
        scale_slider.setToolTip("Scales particle size, speed and spread.")
        tint_widget = self.add_color_picker_widget(
            form, thing, 'emitter_tint',
            label="Particle Tint:",
            dialog_title="Choose Particle Tint",
        )

        def refresh_emitter():
            on = str(thing.properties.get("emitter", EMITTER_NONE)) != EMITTER_NONE
            rate_slider.setEnabled(on)
            scale_slider.setEnabled(on)
            if tint_widget is not None:
                tint_widget.setEnabled(on)

        def emitter_changed(value):
            self.update_object_prop("emitter", str(value).upper())
            refresh_emitter()

        emitter_combo.currentTextChanged.connect(emitter_changed)

        def refresh_lifetime():
            # Every type can explode, for this long: always editable.
            lifetime_slider.setEnabled(True)
            try:
                lifetime = float(thing.properties.get('lifetime', 0.5))
            except (TypeError, ValueError):
                lifetime = 0.5
            lifetime = max(0.05, min(3.0, lifetime))
            lifetime_slider.blockSignals(True)
            lifetime_slider.setValue(int(round(lifetime * 100)))
            lifetime_slider.blockSignals(False)
            lifetime_label.setText(f"{lifetime:.2f} s")
            refresh_explosion_controls()

        def effect_type_changed(value):
            value = str(value).upper()
            self.update_object_prop('effect_type', value)

            if value == 'ORB':
                self.update_object_prop('width', 32.0)
                self.update_object_prop('height', 32.0)
                for slider, label in (
                    (width_slider, width_label),
                    (height_slider, height_label),
                ):
                    slider.blockSignals(True)
                    slider.setValue(3200)
                    slider.blockSignals(False)
                    label.setText("32.0")
            elif value == 'PARTICLES':
                # The emitter alone: width/height become its extent, it has
                # no light of its own, and it emits something.
                sizes = PARTICLES_DEFAULT_SIZE
                self.update_object_prop('width', float(sizes[0]))
                self.update_object_prop('height', float(sizes[1]))
                for slider, label, size in (
                    (width_slider, width_label, sizes[0]),
                    (height_slider, height_label, sizes[1]),
                ):
                    slider.blockSignals(True)
                    slider.setValue(int(round(max(4.0, size) * 100)))
                    slider.blockSignals(False)
                    label.setText(f"{size:.1f}")
                self.update_object_prop('light_enabled', False)
                light_check.blockSignals(True)
                light_check.setChecked(False)
                light_check.blockSignals(False)
                if thing.properties.get('emitter', EMITTER_NONE) == EMITTER_NONE:
                    emitter_combo.setCurrentText(PARTICLES_DEFAULT_EMITTER)

            refresh_fire_texture()
            if value == 'EXPLOSION':
                try:
                    lifetime = float(thing.properties.get('lifetime', 0.5))
                except (TypeError, ValueError):
                    lifetime = 0.5
                if lifetime < 0.05:
                    self.update_object_prop('lifetime', 0.5)
                # A burst of sparks with the fireball, unless the Effect
                # already has an emitter of its own.
                if thing.properties.get('emitter', EMITTER_NONE) == EMITTER_NONE:
                    emitter_combo.setCurrentText(EXPLOSION_DEFAULT_EMITTER)
            refresh_lifetime()

        type_combo.currentTextChanged.connect(effect_type_changed)
        refresh_fire_texture()
        refresh_lifetime()
        refresh_emitter()

    def _build_attach_to_mover(self, form, thing, prefix=''):
        """Shared attach-to-mover logic for Light, Portal and Decal."""
        current = thing.properties.get('parent_mover', '')
        is_attached = bool(current)

        cb = _make_checkbox("Attach to Mover", is_attached, None)
        form.addRow("", cb)

        combo = ClickableComboBox()
        filled = []

        def fill_movers():
            """List the map's movers.

            Deferred because the list is a scan of every brush in the map and
            the combo is hidden unless the light is actually attached, which
            most are not.  Building it at the moment it is shown also means it
            cannot go stale between a mover being renamed and the box opening.
            """
            if filled:
                return
            filled.append(True)
            combo.blockSignals(True)
            combo.addItem("(none)")
            for brush in self.editor.state.brushes:
                if brush.get('is_mover'):
                    mname = brush.get('name', '')
                    if mname:
                        combo.addItem(mname)
            chosen = thing.properties.get('parent_mover', '')
            if chosen:
                idx = combo.findText(chosen)
                if idx >= 0:
                    combo.setCurrentIndex(idx)
                else:
                    combo.addItem(chosen + " (missing)")
                    combo.setCurrentIndex(combo.count() - 1)
            combo.blockSignals(False)

        if is_attached:
            fill_movers()

        lbl = QLabel("Parent Mover:")
        lbl.setVisible(is_attached)
        combo.setVisible(is_attached)

        def on_toggle(checked):
            if checked:
                fill_movers()
            lbl.setVisible(checked)
            combo.setVisible(checked)
            if not checked:
                thing.properties['parent_mover'] = ''
                thing.properties['parent_offset'] = [0.0, 0.0, 0.0]
                combo.setCurrentIndex(0)
                self.editor.update_all_ui()

        def on_changed(text):
            clean = text.replace(" (missing)", "")
            if clean == "(none)":
                thing.properties['parent_mover'] = ''
                thing.properties['parent_offset'] = [0.0, 0.0, 0.0]
            else:
                thing.properties['parent_mover'] = clean
                for b in self.editor.state.brushes:
                    if b.get('is_mover') and b.get('name') == clean:
                        thing.properties['parent_offset'] = [
                            thing.pos[0] - b['pos'][0],
                            thing.pos[1] - b['pos'][1],
                            thing.pos[2] - b['pos'][2],
                        ]
                        break
            self.editor.update_all_ui()

        cb.toggled.connect(on_toggle)
        combo.currentTextChanged.connect(on_changed)
        form.addRow(lbl, combo)

    def _build_follow_path(self, form, thing):
        """A Light travelling along a path-node chain in Play
        (engine.light_paths): its first node, speed and whether it sets off
        with Play. A light attached to a mover follows the mover instead."""
        from engine.light_paths import LIGHT_PATH_DEFAULTS, MAX_PATH_SPEED
        props = thing.properties
        current = str(props.get('path_target') or '')
        cb = _make_checkbox("Follow Path", bool(current), None)
        cb.setToolTip("Travel along a chain of path nodes in Play, pausing at\n"
                      "each node's Wait Time; a chain that loops back keeps going.\n"
                      "I/O: StartPath, StopPath, TogglePath; OnPathNodeReached,\n"
                      "OnPathEnd. Ignored while attached to a mover.")
        form.addRow("", cb)

        combo = ClickableComboBox()
        combo.addItem("(none)")
        nodes = sorted({t.properties.get('name', '') for t in self.editor.state.things
                        if isinstance(t, PathNode) and t.properties.get('name')})
        for name in nodes:
            combo.addItem(name)
        if current:
            idx = combo.findText(current)
            if idx < 0:
                combo.addItem(current + " (missing)")
                idx = combo.count() - 1
            combo.setCurrentIndex(idx)
        combo.setToolTip("The path node the light travels to first")
        start_lbl = QLabel("Path Start:")
        form.addRow(start_lbl, combo)

        speed = _make_spin(props.get('path_speed', LIGHT_PATH_DEFAULTS['path_speed']),
                           0.0, MAX_PATH_SPEED, suffix=" u/s", decimals=1, step=8.0,
                           tooltip="World units a second, times each node's Speed")
        speed_lbl = QLabel("Path Speed:")
        form.addRow(speed_lbl, speed)

        start_on = _make_checkbox("Start moving with Play",
                                  bool(props.get('path_start_on', True)), None)
        start_on.setToolTip("Off: the light waits where it is for StartPath")
        form.addRow("", start_on)

        rows = (start_lbl, combo, speed_lbl, speed, start_on)

        def refresh():
            on = cb.isChecked()
            for w in rows:
                w.setVisible(on)
                w.setEnabled(not props.get('parent_mover'))

        def on_toggle(checked):
            if not checked:
                self.update_object_prop('path_target', '')
                combo.blockSignals(True)
                combo.setCurrentIndex(0)
                combo.blockSignals(False)
            refresh()

        def on_node(text):
            clean = text.replace(" (missing)", "")
            self.update_object_prop('path_target', '' if clean == "(none)" else clean)

        cb.toggled.connect(on_toggle)
        combo.currentTextChanged.connect(on_node)
        speed.valueChanged.connect(lambda v: self.update_object_prop('path_speed', float(v)))
        start_on.toggled.connect(lambda c: self.update_object_prop('path_start_on', bool(c)))
        refresh()

    def _build_portal_target(self, form, thing):
        current = thing.properties.get('portal_target', '')
        others = [t for t in self.editor.state.things if isinstance(t, Portal) and t is not thing]
        combo = ClickableComboBox()
        combo.addItem("(none)")
        for p in others:
            combo.addItem(p.properties.get('name', ''))
        if current:
            idx = combo.findText(current)
            if idx >= 0:
                combo.setCurrentIndex(idx)
            else:
                combo.addItem(current + " (missing)")
                combo.setCurrentIndex(combo.count() - 1)

        def on_changed(text):
            clean = text.replace(" (missing)", "")
            thing.properties['portal_target'] = '' if clean == '(none)' else clean
            # The portal now linked takes this one's active state.
            sync_group_to(thing, self.editor.state.things)
            self.editor.update_all_ui()

        combo.currentTextChanged.connect(on_changed)

        sel_btn = QPushButton("Select →")
        sel_btn.setMaximumWidth(70)
        sel_btn.setToolTip("Select the linked portal in the viewport")

        def on_select():
            tname = thing.properties.get('portal_target', '')
            for t in self.editor.state.things:
                if isinstance(t, Portal) and t.properties.get('name') == tname:
                    self.editor.set_selected_objects([t])
                    self.editor.update_all_ui()
                    break

        sel_btn.clicked.connect(on_select)
        form.addRow("Portal Target:", _hbox(combo, sel_btn, stretch=False))

    def _play_effect_explosion(self, thing):
        """The Effect panel's Play: a preview in the editor, Explode in Play."""
        view = getattr(self.editor, 'view_3d', None)
        logic = getattr(view, 'logic_thread', None) if view is not None else None
        if logic is None:
            return
        from engine.explosions import preview_explosion
        with logic._tick_lock:
            if getattr(view, 'play_mode', False) and logic.io_manager is not None:
                logic.io_manager._execute_input(
                    thing.properties.get('name', ''), 'Explode', '', 'editor',
                    target_id=thing.properties.get('id', ''))
            else:
                preview_explosion(thing, logic.session_runtime.effect_store,
                                  logic.game_state)
        view.update()

    def _linked_fire_spawner(self, thing):
        """The LogicSpawner *thing*'s OnExplode spawns from, or None."""
        from editor.things import LogicSpawner
        if _io_system is None:
            return None
        for conn in _io_system.get_connections(thing):
            if conn.output_name != 'OnExplode' or conn.input_name.lower() != 'spawn':
                continue
            for other in self.editor.state.things:
                if not isinstance(other, LogicSpawner):
                    continue
                props = other.properties
                if ((conn.target_id and props.get('id') == conn.target_id)
                        or (not conn.target_id and props.get('name') == conn.target_name)):
                    return other
        return None

    #: The fires an "Add fire spawner" spawner makes: how many, how far out,
    #: and what each is (a small FIRE with a little smoke and a warm light).
    FIRE_SPAWNER_COUNT = 4
    FIRE_SPAWNER_RADIUS = 96.0
    FIRE_SPAWNER_FIRE = {
        'effect_type': 'FIRE', 'width': 22.0, 'height': 32.0,
        'light_enabled': True, 'light_radius': 160.0, 'light_intensity': 1.2,
        'emitter': 'SMOKE', 'emitter_rate': 0.5,
    }

    def _explosion_volume_row(self, thing):
        """A 0..100 % slider for how loud *thing*'s explosion is. Every
        explosion plays its sound from where it is; 0 % is silent (and is
        how a map's old ``silent`` reads). Returns ``(widget, slider)``."""
        from engine.explosions import explosion_volume
        widget = QWidget()
        row = QHBoxLayout(widget)
        row.setContentsMargins(0, 0, 0, 0)
        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setValue(int(round(explosion_volume(thing.properties) * 100)))
        slider.setToolTip(
            "How loud its explosion is. The sound always plays from the "
            "explosion itself, panned and fading with distance; 0 % is silent.")
        label = QLabel("%d %%" % slider.value())
        label.setMinimumWidth(44)

        def changed(value):
            label.setText("%d %%" % value)
            self.update_object_prop('explosion_volume', value / 100.0)
            if thing.properties.get('type') == 'effect':
                # Kept in step for anything that still reads it.
                self.update_object_prop('silent', value == 0)

        slider.valueChanged.connect(changed)
        row.addWidget(slider, 1)
        row.addWidget(label)
        return widget, slider

    def _explosion_shake_row(self, thing):
        """A 0..100 % slider for how hard *thing*'s explosion shakes the
        screen at its centre (engine.explosions.explosion_shake). Returns
        ``(widget, slider)``."""
        from engine.explosions import explosion_shake
        widget = QWidget()
        row = QHBoxLayout(widget)
        row.setContentsMargins(0, 0, 0, 0)
        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setValue(int(round(explosion_shake(thing.properties) * 100)))
        slider.setToolTip(
            "How hard its explosion shakes the screen, felt in full at the "
            "explosion and fading with the player's distance from it; 0 % "
            "does not shake. Purely visual: aim and the world are unmoved.")
        label = QLabel("%d %%" % slider.value())
        label.setMinimumWidth(44)

        def changed(value):
            label.setText("%d %%" % value)
            self.update_object_prop('explosion_shake', value / 100.0)

        slider.valueChanged.connect(changed)
        row.addWidget(slider, 1)
        row.addWidget(label)
        return widget, slider

    def _leaves_flames_rows(self, form, thing, what):
        """The "Leaves flames behind" checkbox and, while it is ticked, the
        rows it brings: "Select fire spawner" and "Fires:". Ticked means a
        LogicSpawner is wired to *thing*'s OnExplode: ticking adds and wires
        one, unticking removes it and its connection. Returns a namespace
        (``check``, ``select_button``, ``combo``, ``refresh()``)."""
        check = QCheckBox("Leaves flames behind")
        check.setToolTip(
            "When %s explodes, fires are left burning around where it was: a "
            "LogicSpawner wired to its OnExplode output, added for you (and "
            "removed again when this is unticked)." % what)
        form.addRow("", check)
        select_button = QPushButton()
        select_button.setToolTip(
            "Select the LogicSpawner that scatters the fires, to adjust it "
            "like any entity.")
        form.addRow("", select_button)
        combo = self._explosion_fire_row(form, thing)

        def show(widget, visible):
            widget.setVisible(visible)
            label = form.labelForField(widget)
            if label is not None:
                label.setVisible(visible)

        def refresh():
            linked = self._linked_fire_spawner(thing)
            check.blockSignals(True)
            check.setChecked(linked is not None)
            check.blockSignals(False)
            if linked is not None:
                select_button.setText(
                    "Select fire spawner (%s)" % linked.properties.get('name', ''))
            show(select_button, linked is not None)
            show(combo, linked is not None)
            combo.refresh()

        def toggled(on):
            if on:
                self._add_fire_spawner(thing, select=False)
            else:
                self._remove_fire_spawner(thing)
            refresh()

        def select():
            linked = self._linked_fire_spawner(thing)
            if linked is not None:
                self.editor.set_selected_objects([linked])

        check.toggled.connect(toggled)
        select_button.clicked.connect(select)
        refresh()
        return SimpleNamespace(check=check, select_button=select_button,
                               combo=combo, refresh=refresh)

    def _remove_fire_spawner(self, thing):
        """Remove the LogicSpawner *thing*'s OnExplode spawns fires from, and
        the connection to it. Undoable. Returns whether there was one."""
        linked = self._linked_fire_spawner(thing)
        if linked is None:
            return False
        state = self.editor.state
        state.save_state()
        props = linked.properties
        for conn in list(_io_system.get_connections(thing)):
            if (conn.output_name == 'OnExplode' and conn.input_name.lower() == 'spawn'
                    and ((conn.target_id and conn.target_id == props.get('id'))
                         or (not conn.target_id
                             and conn.target_name == props.get('name')))):
                _io_system.remove_connection(thing, conn)
        if linked in state.things:
            state.things.remove(linked)
        if linked in state.selected_objects:
            self.editor.set_selected_objects(
                [o for o in state.selected_objects if o is not linked])
        state.mark_world_changed([thing])
        if hasattr(self.editor, 'update_all_ui'):
            self.editor.update_all_ui()
        return True

    def _explosion_fire_row(self, form, thing):
        """The "Fires:" chooser beside Add fire spawner: which of the five
        FIRE variants the explosion's spawner scatters. With a spawner wired
        it edits that spawner; before one is, the choice is what the next
        Add fire spawner makes. Returns the combo (``.refresh()`` re-reads)."""
        combo = _fire_variant_combo(
            None, tooltip="Which fire the explosion's fire spawner scatters.")
        form.addRow("Fires:", combo)
        chosen = self.__dict__.setdefault('_explosion_fire_choice', {})

        def refresh():
            linked = self._linked_fire_spawner(thing)
            if linked is not None:
                path = linked.properties.get('spawn_properties', {}).get('fire_texture')
            else:
                path = chosen.get(id(thing))
            combo.blockSignals(True)
            combo.setCurrentIndex(next(
                (i for i, (_, p) in enumerate(FIRE_VARIANTS) if p == path), 0))
            combo.blockSignals(False)

        def changed(index):
            path = combo.itemData(index)
            linked = self._linked_fire_spawner(thing)
            if linked is None:
                chosen[id(thing)] = path
                return
            spawn = dict(linked.properties.get('spawn_properties', {}))
            spawn['fire_texture'] = path
            linked.properties['spawn_properties'] = spawn
            self.editor.state.mark_world_changed([linked])

        combo.refresh = refresh
        combo.currentIndexChanged.connect(changed)
        refresh()
        return combo

    def _add_fire_spawner(self, thing, select=True):
        """Make (or, with *select*, select) a LogicSpawner that scatters fires
        around *thing* (an Effect, or an Explosive Prop) when it explodes:
        placed at it, wired to its OnExplode, spawning one batch partway into
        the explosion. Undoable like any placement."""
        from editor.things import LogicSpawner
        linked = self._linked_fire_spawner(thing)
        if linked is not None:
            if select:
                self.editor.set_selected_objects([linked])
            return linked
        state = self.editor.state
        state.save_state()
        base = (thing.properties.get('name') or 'explosion') + '_fires'
        taken = set(state.get_all_entity_names())
        name, n = base, 2
        while name in taken:
            name, n = '%s_%d' % (base, n), n + 1
        # The fires stand on what the explosion stands on. A FIRE (or ORB...)
        # Effect's position is the centre of its billboard; an EXPLOSION's,
        # and a Prop's, is its base. A spawned fire is placed by its centre.
        x, y, z = (float(v) for v in thing.pos)
        props = thing.properties
        if (props.get('type') == 'effect'
                and str(props.get('effect_type', 'FIRE')).upper() != 'EXPLOSION'):
            try:
                y -= float(props.get('height', 46.0)) * 0.5
            except (TypeError, ValueError):
                pass
        y += float(self.FIRE_SPAWNER_FIRE['height']) * 0.5
        spawner = LogicSpawner(pos=[x, y, z], properties={
            'name': name,
            'spawn_type': 'Effect',
            'spawn_count': self.FIRE_SPAWNER_COUNT,
            'spawn_radius': self.FIRE_SPAWNER_RADIUS,
            'max_spawn': self.FIRE_SPAWNER_COUNT,
            'spawn_properties': dict(
                self.FIRE_SPAWNER_FIRE,
                fire_texture=self.__dict__.get('_explosion_fire_choice', {}).get(
                    id(thing), FIRE_VARIANTS[0][1])),
        })
        state.things.append(spawner)
        try:
            lifetime = float(thing.properties.get('lifetime', 0.5))
        except (TypeError, ValueError):
            lifetime = 0.5
        _io_system.add_connection(thing, _io_system.OutputConnection(
            output_name='OnExplode', target_name=name, input_name='Spawn',
            delay=round(lifetime * 0.4, 2),
            target_id=spawner.properties.get('id', '')))
        state.mark_world_changed([spawner, thing])
        if hasattr(self.editor, 'update_all_ui'):
            self.editor.update_all_ui()
        if hasattr(self.editor, 'show_toast'):
            self.editor.show_toast(
                "Added fire spawner '%s': %d fires within %d u when this explodes"
                % (name, self.FIRE_SPAWNER_COUNT, int(self.FIRE_SPAWNER_RADIUS)))
        return spawner

    def _build_explosive_ui(self, form, thing):
        """The Explosive section of a Prop: off by default; on, damage sets it
        off (engine.explosions) -- the model goes and an EXPLOSION Effect is
        spawned where it was, carrying the Damage, Radius, Push and Volume set
        here, which explodes. The eye shows the radius in the 2D views."""
        from engine.explosions import EXPLOSIVE_DEFAULTS, wreck_of
        props = thing.properties

        def value(key):
            raw = props.get(key, EXPLOSIVE_DEFAULTS[key])
            try:
                return int(round(float(raw)))
            except (TypeError, ValueError):
                return int(EXPLOSIVE_DEFAULTS[key])

        explosive = bool(props.get('explosive', False))
        explosive_cb = _make_checkbox("Explodes", explosive, None,
                                      _Style.CHECKBOX)
        explosive_cb.setToolTip(
            "Shots, projectiles and other explosions damage it. Once it has "
            "taken its Health it explodes: the model is removed and, at that "
            "same moment, an EXPLOSION Effect is spawned where it was and goes "
            "off with the settings below -- everything within the Radius takes "
            "the Damage and is pushed away, other explosive props too, which "
            "may go off in turn.")
        form.addRow("", explosive_cb)

        # The Explosive section -- its heading and every row -- is only
        # there while Explodes is ticked.
        first_row = form.rowCount()
        form.addRow(self._section("Explosive"))
        health_spin = _make_spin(value('explosive_health'), 1, 9999,
                                 tooltip="Damage it takes, in total, before it explodes.")
        form.addRow("Health:", health_spin)
        damage_spin, radius_spin, radius_btn, force_spin = self._blast_rows(
            form, thing, EXPLOSIVE_DEFAULTS, "the prop's centre")
        volume_widget, volume_slider = self._explosion_volume_row(thing)
        form.addRow("Volume:", volume_widget)
        shake_widget, shake_slider = self._explosion_shake_row(thing)
        form.addRow("Shake:", shake_widget)
        haze_check = self._explosion_haze_row(form, thing)

        flames = self._leaves_flames_rows(form, thing, "this prop")
        wreck, wreck_sync = self._barrel_wreck_rows(form, thing)

        rows = (health_spin, damage_spin, radius_spin, radius_btn, force_spin,
                volume_slider, shake_slider, haze_check, flames.check,
                flames.select_button, flames.combo) + wreck
        section_rows = range(first_row, form.rowCount())

        def refresh():
            on = bool(thing.properties.get('explosive', False))
            for widget in rows:
                widget.setEnabled(on)
            for row in section_rows:
                self._set_form_row_visible(form, row, on)
            if on:
                flames.refresh()    # its fire rows only while it leaves flames
            wreck_sync(on)

        def on_explosive(checked):
            self.update_object_prop('explosive', bool(checked))
            if checked:
                # Write the settings out, so the map says what it does.
                for key in ('explosive_health', 'explosion_damage',
                            'explosion_radius', 'explosion_force',
                            'explosion_volume', 'explosion_shake',
                            'burn_time', 'fuse', 'husk_launch', 'husk_time',
                            'debris', 'scorch', 'impact_damage'):
                    thing.properties.setdefault(key, EXPLOSIVE_DEFAULTS[key])
                thing.properties.setdefault('wreck', wreck_of(thing.properties))
                thing.properties.pop('leaves_husk', None)
            refresh()
            self._repaint_viewport()

        explosive_cb.toggled.connect(on_explosive)
        health_spin.valueChanged.connect(
            lambda v: self.update_object_prop('explosive_health', int(v)))
        refresh()

    def _barrel_wreck_rows(self, form, thing):
        """What an explosive Prop does around its explosion
        (engine.explosions): what it leaves (pieces or a husk),
        its burn and fuse, a scorch mark, and being set off by hard knocks.
        Returns the widgets, to be enabled with the rest, and a function
        that greys out those the other settings make meaningless."""
        from engine.explosions import EXPLOSIVE_DEFAULTS, fuse_of, wreck_of
        props = thing.properties

        def number(key):
            try:
                return float(props.get(key, EXPLOSIVE_DEFAULTS[key]))
            except (TypeError, ValueError):
                return float(EXPLOSIVE_DEFAULTS[key])

        def flag(key):
            return bool(props.get(key, EXPLOSIVE_DEFAULTS[key]))

        wreck_names = {'pieces': "Pieces", 'husk': "Husk stays",
                       'launched': "Husk launched"}
        fuse_names = {'fixed': "Fixed", 'damage': "Damage speeds it up"}
        wreck_combo = _make_combo(list(wreck_names.values()),
                                  wreck_names[wreck_of(props)], tooltip=(
            "What is left after it explodes.\n"
            "Pieces: it breaks into shards and is gone.\n"
            "Husk stays: a burnt shell is knocked over and skids, a small hop at most.\n"
            "Husk launched: a burnt shell is thrown, as hard as Launch strength.\n"
            "A husk stays whole (no shards) and needs physics on."))
        form.addRow("Wreck:", wreck_combo)
        launch_spin = _make_spin(int(number('husk_launch')), 0, 2000, suffix=" u/s",
                                 step=20, tooltip=(
            "How hard a launched husk is thrown. It flies up only when it stood "
            "upright with room above; lying down it shoots along its length, "
            "and next to a wall it is thrown away from the wall."))
        form.addRow("Launch strength:", launch_spin)
        husk_spin = _make_spin(number('husk_time'), 0.0, 600.0, suffix=" s", decimals=1,
                               step=1.0, tooltip="How long the husk lies before it goes.")
        form.addRow("Husk time:", husk_spin)
        debris_spin = _make_spin(int(number('debris')), 0, 8, tooltip=(
            "Shards thrown out by the explosion. They tumble, settle and go "
            "after a few seconds. Only a barrel that breaks into Pieces throws "
            "them: a husk stays whole. Needs physics on."))
        form.addRow("Debris:", debris_spin)
        burn_spin = _make_spin(number('burn_time'), 0.0, 60.0, suffix=" s", decimals=1,
                               step=0.5, tooltip=(
                                   "How long it burns -- a fire on its top -- before it "
                                   "explodes. OnBurn fires as it catches. Once on fire it "
                                   "always explodes. 0: no burn, it explodes as soon as "
                                   "its health is gone."))
        form.addRow("Burn time:", burn_spin)
        fuse_combo = _make_combo(list(fuse_names.values()), fuse_names[fuse_of(props)],
                                 tooltip=(
            "When it catches fire.\n"
            "Damage speeds it up: it catches when nearly out of health (a quarter "
            "left); every further hit shortens the burn, and one hit bigger than "
            "its health explodes it at once.\n"
            "Fixed: it catches when its health is gone and burns the full Burn time.\n"
            "Needs a Burn time above 0."))
        form.addRow("Fuse:", fuse_combo)
        scorch_cb = _make_checkbox("Scorches the floor", flag('scorch'), None, _Style.CHECKBOX)
        scorch_cb.setToolTip("Leaves a burn mark on the floor where it stood, fading in time.")
        form.addRow("", scorch_cb)
        impact_cb = _make_checkbox("Hard knocks damage it", flag('impact_damage'), None,
                                   _Style.CHECKBOX)
        impact_cb.setToolTip(
            "A hard hit -- a long drop, or being hurled into a wall -- damages "
            "it by how hard it hit, and can set it off.")
        form.addRow("", impact_cb)

        def key_of(names, text):
            return next((k for k, v in names.items() if v == text), None)

        def sync(on=None):
            """Launch strength and Husk time only mean something for a husk,
            Debris only for Pieces, and the Fuse only with a Burn time."""
            if on is None:
                on = bool(thing.properties.get('explosive', False))
            wreck = wreck_of(thing.properties)
            launch_spin.setEnabled(on and wreck == 'launched')
            husk_spin.setEnabled(on and wreck != 'pieces')
            debris_spin.setEnabled(on and wreck == 'pieces')
            fuse_combo.setEnabled(on and burn_spin.value() > 0.0)

        def on_wreck(text):
            key = key_of(wreck_names, text)
            if key is not None:
                self.update_object_prop('wreck', key)
                thing.properties.pop('leaves_husk', None)
            sync()

        def on_fuse(text):
            key = key_of(fuse_names, text)
            if key is not None:
                self.update_object_prop('fuse', key)

        def on_burn(v):
            self.update_object_prop('burn_time', float(v))
            sync()

        wreck_combo.currentTextChanged.connect(on_wreck)
        fuse_combo.currentTextChanged.connect(on_fuse)
        burn_spin.valueChanged.connect(on_burn)
        launch_spin.valueChanged.connect(
            lambda v: self.update_object_prop('husk_launch', float(v)))
        husk_spin.valueChanged.connect(
            lambda v: self.update_object_prop('husk_time', float(v)))
        debris_spin.valueChanged.connect(
            lambda v: self.update_object_prop('debris', int(v)))
        scorch_cb.toggled.connect(lambda on: self.update_object_prop('scorch', bool(on)))
        impact_cb.toggled.connect(
            lambda on: self.update_object_prop('impact_damage', bool(on)))
        return (wreck_combo, launch_spin, husk_spin, debris_spin, burn_spin, fuse_combo,
                scorch_cb, impact_cb), sync

    def _explosion_haze_row(self, form, thing):
        """An explosive Prop's Heat haze checkbox: shimmering air where its
        explosion goes off."""
        check = _make_checkbox("Heat haze", bool(thing.properties.get('heat_haze', True)),
                               None, _Style.CHECKBOX)
        check.setToolTip(
            "The air over and around the fireball shimmers, bending what is "
            "seen through it, and settles as the fireball burns out.")
        check.toggled.connect(lambda on: self.update_object_prop('heat_haze', bool(on)))
        form.addRow("", check)
        return check

    def _blast_rows(self, form, thing, defaults, centre_name):
        """Damage, Radius (with the eye that shows it in the 2D views, dark
        orange, as a monster's sight is) and Push rows for *thing*'s
        explosion, bound to its explosion_damage / _radius / _force. For an
        Effect they are its own blast; for an explosive Prop, those of the
        Effect it spawns when it goes. Returns the four widgets."""
        props = thing.properties

        def value(key):
            try:
                return int(round(float(props.get(key, defaults[key]))))
            except (TypeError, ValueError):
                return int(defaults[key])

        damage_spin = _make_spin(value('explosion_damage'), 0, 9999,
                                 tooltip="Damage dealt to everything within the radius "
                                         "that the blast can see (walls stop it): the "
                                         "player, monsters, explosive props. 0: none.")
        form.addRow("Damage:", damage_spin)
        radius_spin = _make_spin(value('explosion_radius'), 0, 4096, suffix=" u",
                                 tooltip="How far the blast reaches, from %s." % centre_name)
        radius_btn = QToolButton()
        radius_btn.setIcon(load_icon("assets/ui/controls/eye.svg"))
        radius_btn.setCheckable(True)
        radius_btn.setToolTip("Show the blast radius in the 2D views")
        radius_btn.setChecked(getattr(self.editor, '_explosion_preview_thing', None) is thing)
        radius_btn.setStyleSheet("""
            QToolButton { background-color: #425f5d; color: white; border-radius: 0px; padding: 3px 8px; font-size: 14px; border: 1px solid #555; }
            QToolButton:checked { background-color: #B34700; border-color: #B34700; }
            QToolButton:hover { background-color: #5a7a82; }
        """)
        form.addRow("Radius:", _hbox(radius_spin, radius_btn, stretch=False))
        force_spin = _make_spin(value('explosion_force'), 0, 5000,
                                tooltip="How hard the blast pushes at its centre, falling to "
                                        "nothing at the radius. Monsters, the player and props "
                                        "with Physics on are shoved away; a prop with Physics "
                                        "off is never moved, nor is any when physics is off "
                                        "in Settings. 0: no push.")
        form.addRow("Push:", force_spin)

        def on_radius(v):
            self.update_object_prop('explosion_radius', float(v))
            if getattr(self.editor, '_explosion_preview_thing', None) is thing:
                self._repaint_viewport()

        def on_preview(checked):
            self.editor._explosion_preview_thing = thing if checked else None
            self._repaint_viewport()

        damage_spin.valueChanged.connect(
            lambda v: self.update_object_prop('explosion_damage', int(v)))
        radius_spin.valueChanged.connect(on_radius)
        radius_btn.toggled.connect(on_preview)
        force_spin.valueChanged.connect(
            lambda v: self.update_object_prop('explosion_force', float(v)))
        return damage_spin, radius_spin, radius_btn, force_spin

    def _build_collect_ui(self, form, thing):
        """Build the compact, human-facing Prop interaction editor.

        The serialized schema is deliberately richer than the inspector. A
        Prop is one world object with a handful of obvious behaviours; the
        editor should expose those behaviours and reveal the type-specific
        controls only when they matter.
        """
        self._prop_form = form
        self._prop_collection_form = form

        # Interaction -----------------------------------------------------
        form.addRow(self._section("Interaction"))

        carry_cb = _make_checkbox(
            "Carryable",
            bool(thing.properties.get('carry_enabled', False)),
            lambda checked: self.update_object_prop('carry_enabled', bool(checked)),
            _Style.CHECKBOX,
        )
        carry_cb.setToolTip(
            "Allow the player to carry and drop this Prop."
        )
        collectible_cb = _make_checkbox(
            "Collectible",
            bool(thing.properties.get('collect_enabled', False)),
            self.on_prop_collectible_toggled,
            _Style.CHECKBOX,
        )
        collectible_cb.setToolTip(
            "Let the player collect this Prop as a gameplay item."
        )

        # Carryable and Collectible are the two primary Prop interaction
        # switches; keep them together so the inspector reads as one compact
        # interaction row rather than two unrelated properties.
        form.addRow("", _hbox(carry_cb, collectible_cb, stretch=True, spacing=18))

        # Collection ------------------------------------------------------
        # Its heading too is shown only while the Prop is Collectible.
        header_row = form.rowCount()
        form.addRow(self._section("Collection"))

        collect_type = normalise_collect_type(thing.properties)

        type_values = (
            ('Health', 'health'),
            ('Ammo', 'ammo'),
            ('Item', 'item'),
            ('Key', 'key'),
        )
        type_labels = [label for label, _ in type_values]
        value_for_label = {label: value for label, value in type_values}

        type_combo = _make_combo(
            type_labels,
            next(
                (label for label, value in type_values if value == collect_type),
                'Health',
            ),
            self._on_prop_collect_kind_changed,
        )
        type_row = form.rowCount()
        form.addRow("Collect as:", type_combo)

        choices = item_choices(self.editor.state.item_definitions)
        item_label = dict((v, k) for k, v in choices)
        item_combo = _make_combo(
            [label for label, _ in choices],
            item_label.get(thing.properties.get('collect_item', 'gun1'), choices[0][0]),
            self._on_prop_item_changed,
        )
        item_combo.setToolTip(
            "The item this Prop gives. Redefine the custom items in Tools > Custom Items.")
        item_row = form.rowCount()
        form.addRow("Item:", item_combo)

        key_values = tuple(Prop.KEY_NAMES)
        key_labels = {
            'blue_key': 'Blue Key',
            'red_key': 'Red Key',
            'yellow_key': 'Yellow Key',
        }
        key_combo = _make_combo(
            [key_labels.get(v, v.replace('_', ' ').title()) for v in key_values],
            key_labels.get(
                thing.properties.get('collect_key_name', Prop.DEFAULT_KEY_NAME),
                'Blue Key',
            ),
            self._on_prop_key_changed,
        )
        key_row = form.rowCount()
        form.addRow("Key:", key_combo)

        activation = str(
            thing.properties.get('collect_activation', 'walk_over') or 'walk_over'
        )
        activation_combo = _make_combo(
            ['Walk over', 'Use'],
            'Walk over' if activation == 'walk_over' else 'Use',
            self._on_prop_collect_activation_changed,
        )
        activation_row = form.rowCount()
        form.addRow("Collect on:", activation_combo)

        value_label = QLabel("Amount:")
        value_spin = _make_spin(
            thing.properties.get('collect_value', 25),
            -99999,
            99999,
        )
        value_spin.editingFinished.connect(
            lambda w=value_spin: self.update_object_prop(
                'collect_value',
                w.value(),
            )
        )
        value_row = form.rowCount()
        form.addRow(value_label, value_spin)

        # The visual asset is normally a consequence of the collection type.
        # Health is the one kind that may wear a sprite of the author's own.
        sprite_label = QLabel("Sprite:")
        sprite_widget = QWidget(self.tab_widget)
        sprite_layout = QHBoxLayout(sprite_widget)
        sprite_layout.setContentsMargins(0, 0, 0, 0)
        sprite_path = QLineEdit(
            str(thing.properties.get('collect_custom_sprite', '')
                or thing.properties.get('sprite_path', ''))
        )
        sprite_path.setReadOnly(True)
        sprite_path.setPlaceholderText("Choose a custom sprite")
        sprite_button = QPushButton("Choose…")
        sprite_button.setFixedWidth(80)
        sprite_button.clicked.connect(self.on_collect_sprite_select)
        sprite_clear = QPushButton("Clear")
        sprite_clear.setFixedWidth(60)
        sprite_clear.clicked.connect(self.on_collect_sprite_clear)
        sprite_layout.addWidget(sprite_path)
        sprite_layout.addWidget(sprite_button)
        sprite_layout.addWidget(sprite_clear)
        sprite_row = form.rowCount()
        form.addRow(sprite_label, sprite_widget)

        respawn = bool(thing.properties.get('collect_respawns', False))
        respawn_widget = QWidget(self.tab_widget)
        respawn_layout = QHBoxLayout(respawn_widget)
        respawn_layout.setContentsMargins(0, 0, 0, 0)
        respawn_cb = _make_checkbox(
            "Respawn",
            respawn,
            self.on_respawn_toggled,
            _Style.CHECKBOX,
        )
        respawn_label = QLabel("after")
        respawn_spin = _make_spin(
            thing.properties.get('collect_respawn_time', 20.0),
            0.1,
            9999.0,
            suffix=" sec",
            decimals=1,
        )
        respawn_spin.editingFinished.connect(
            lambda: self.update_object_prop(
                'collect_respawn_time',
                respawn_spin.value(),
            )
        )
        respawn_layout.addWidget(respawn_cb)
        respawn_layout.addWidget(respawn_label)
        respawn_layout.addWidget(respawn_spin)
        respawn_layout.addStretch()
        respawn_row = form.rowCount()
        form.addRow("", respawn_widget)

        # Lit by world (engine.pickup_look): the pickup's sprite is shaded by
        # the lights around it rather than drawn full bright.
        lit_cb = _make_checkbox(
            "Lit by world",
            pickup_is_lit(thing.properties),
            self.on_collect_lit_toggled,
            _Style.CHECKBOX,
        )
        lit_cb.setToolTip(
            "Shade this pickup by the world's lighting, so it is dark in a\n"
            "dark place. Off: drawn full bright, whatever the light.")
        lit_row = form.rowCount()
        form.addRow("", lit_cb)

        self._prop_collectible_cb = collectible_cb
        self._prop_collect_type_combo = type_combo
        self._prop_collect_type_values = value_for_label
        self._prop_item_combo = item_combo
        self._prop_item_values = dict(choices)
        self._prop_key_combo = key_combo
        self._prop_key_values = {
            label: value for value, label in key_labels.items()
        }
        self._prop_activation_combo = activation_combo
        self._prop_value_label = value_label
        self._prop_value_spin = value_spin
        self._prop_sprite_path = sprite_path
        self._prop_sprite_label = sprite_label
        self._prop_sprite_widget = sprite_widget
        self._prop_respawn_cb = respawn_cb
        self._prop_respawn_label = respawn_label
        self._prop_respawn_spin = respawn_spin
        self._prop_lit_cb = lit_cb
        self._prop_collection_rows = {
            'header': header_row,
            'type': type_row,
            'item': item_row,
            'key': key_row,
            'activation': activation_row,
            'value': value_row,
            'sprite': sprite_row,
            'respawn': respawn_row,
            'lit': lit_row,
        }

        self._refresh_prop_collection_ui(thing)

    @staticmethod
    def _qt_object_alive(obj):
        """Whether a PyQt wrapper still has a live underlying C++ object."""
        if obj is None:
            return False
        try:
            return not sip.isdeleted(obj)
        except (RuntimeError, TypeError):
            return False

    def _set_form_row_visible(self, form, row, visible):
        """Show/hide a QFormLayout row without touching a deleted Qt object."""
        if not self._qt_object_alive(form):
            return False
        try:
            row_count = form.rowCount()
            if row < 0 or row >= row_count:
                return False
            # A section heading spans the row (QFormLayout.SpanningRole).
            for role in (QFormLayout.LabelRole, QFormLayout.FieldRole,
                         QFormLayout.SpanningRole):
                item = form.itemAt(row, role)
                if item is None:
                    continue
                widget = item.widget()
                if widget is not None and self._qt_object_alive(widget):
                    widget.setVisible(bool(visible))
            return True
        except RuntimeError:
            # A parked page can be deleted by Qt between the lifetime check
            # and the actual access (deleteLater / cache eviction). Treat the
            # stale callback as a no-op instead of allowing a Qt wrapper
            # RuntimeError to escape from a selection click.
            return False

    def _refresh_prop_collection_ui(self, thing):
        """Reconcile collection controls with the current Prop kind."""
        if not _is_physics_prop(thing):
            return      # a plain Prop has no collection controls

        enabled = bool(thing.properties.get('collect_enabled', False))
        kind = normalise_collect_type(thing.properties)

        rows = getattr(self, '_prop_collection_rows', {})
        form = self._find_prop_collection_form()
        if form is None:
            return

        for row in rows.values():
            self._set_form_row_visible(form, row, enabled)

        # The Collect as row is useful whenever collection is enabled. Type
        # specific controls then narrow down from there.
        self._set_form_row_visible(form, rows['type'], enabled)
        self._set_form_row_visible(form, rows['item'], enabled and kind == 'item')
        self._set_form_row_visible(form, rows['key'], enabled and kind == 'key')
        self._set_form_row_visible(
            form,
            rows['activation'],
            # An item says for itself how it is collected.
            enabled and kind not in ('health', 'ammo', 'item'),
        )
        self._set_form_row_visible(
            form,
            rows['value'],
            enabled and kind == 'health',
        )
        self._set_form_row_visible(
            form,
            rows['sprite'],
            enabled and kind == 'health',
        )
        self._set_form_row_visible(form, rows['respawn'], enabled)
        self._prop_value_label.setText("Amount:")

        self._prop_activation_combo.setCurrentText(
            'Walk over'
            if str(thing.properties.get('collect_activation', 'walk_over')).lower() == 'walk_over'
            else 'Use'
        )

        self._prop_respawn_cb.blockSignals(True)
        self._prop_respawn_cb.setChecked(
            bool(thing.properties.get('collect_respawns', False))
        )
        self._prop_respawn_cb.blockSignals(False)

        lit_cb = getattr(self, '_prop_lit_cb', None)
        if self._qt_object_alive(lit_cb):
            lit_cb.blockSignals(True)
            lit_cb.setChecked(pickup_is_lit(thing.properties))
            lit_cb.blockSignals(False)

        item_id = thing.properties.get('collect_item', 'gun1')
        labels = {value: label for label, value in self._prop_item_values.items()}
        self._prop_item_combo.blockSignals(True)
        self._prop_item_combo.setCurrentText(labels.get(item_id, item_id))
        self._prop_item_combo.blockSignals(False)

        key = thing.properties.get('collect_key_name', Prop.DEFAULT_KEY_NAME)
        key_label = {
            'blue_key': 'Blue Key',
            'red_key': 'Red Key',
            'yellow_key': 'Yellow Key',
        }.get(key, 'Blue Key')
        self._prop_key_combo.blockSignals(True)
        self._prop_key_combo.setCurrentText(key_label)
        self._prop_key_combo.blockSignals(False)

        # Automatic collection sprites should not look like manually editable
        # settings. Show their resolved asset in the read-only field only when
        # a sprite picker is actually relevant.
        custom_sprite = thing.properties.get('collect_custom_sprite', '')
        display_sprite = custom_sprite or thing.properties.get('sprite_path', '')
        self._prop_sprite_path.setText(display_sprite)

    def _find_prop_collection_form(self):
        """Find the live QFormLayout owning the current Prop collection controls."""
        form = getattr(self, '_prop_collection_form', None)
        if self._qt_object_alive(form):
            return form

        page = getattr(self, '_page', None)
        if page is None or not self._qt_object_alive(page):
            return None

        # Recover from the live page rather than trusting a cached layout
        # wrapper. The collection form always contains the user-facing
        # "Collect as:" label.
        for candidate in page.findChildren(QFormLayout):
            if not self._qt_object_alive(candidate):
                continue
            try:
                for row in range(candidate.rowCount()):
                    label_item = candidate.itemAt(row, QFormLayout.LabelRole)
                    label = label_item.widget() if label_item is not None else None
                    if (label is not None
                            and self._qt_object_alive(label)
                            and label.text() == "Collect as:"):
                        self._prop_collection_form = candidate
                        self._prop_form = candidate
                        return candidate
            except RuntimeError:
                continue
        return None

    def _refresh_prop_collection_appearance(self, thing):
        """Hide derived sprite-path controls when collection chooses the asset."""
        if not isinstance(thing, Prop):
            return
        form = getattr(self, '_prop_render_form', None)
        row = getattr(self, '_prop_sprite_path_row', None)
        if form is None or row is None:
            return
        render_mode = str(thing.properties.get('render_mode', 'billboard')).lower()
        kind = str(thing.properties.get('collect_type', 'health')).lower()
        derived = (
            bool(thing.properties.get('collect_enabled'))
            and kind in ('health', 'ammo', 'item', 'key')
        )
        self._set_form_row_visible(
            form,
            row,
            render_mode != 'model' and not derived,
        )

    @_collection_edit
    def on_prop_collectible_toggled(self, checked):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return
        checked = bool(checked)
        self.update_object_prop('collect_enabled', checked)
        if checked:
            kind = str(
                self.current_object.properties.get('collect_type', 'health') or 'health'
            ).lower()
            if kind == 'item':
                self._set_prop_item_sprite(
                    self.current_object.properties.get('collect_item', 'gun1')
                )
            elif kind == 'key':
                self._set_prop_key_sprite(
                    self.current_object.properties.get(
                        'collect_key_name',
                        Prop.DEFAULT_KEY_NAME,
                    )
                )
            elif kind == 'health':
                self.update_object_prop('collect_custom_sprite', '')
                self.update_object_prop('sprite_path', 'assets/sprites/health.png')
            elif kind == 'ammo':
                self.update_object_prop('collect_custom_sprite', '')
                self.update_object_prop('collect_activation', 'walk_over')
                self.update_object_prop('collect_value', 8)
                self.update_object_prop('sprite_path', 'assets/sprites/ammo.png')
        # A collectible is shown as its pickup's sprite; no longer one, it
        # is a model again. Through the Representation control, so its rows,
        # sprite and default model follow as when it is switched by hand.
        self._set_prop_representation('Sprite' if checked else 'Model')
        self._refresh_prop_collection_ui(self.current_object)

    def _set_prop_representation(self, label):
        """Switch the panel's Representation control to *label* ('Model'
        or 'Sprite'), which sets the Prop's ``render_mode`` and shows the
        rows that go with it. Nothing happens without the control."""
        combo = self._widgets.get('prop_render_mode_combo')
        if combo is None or not self._qt_object_alive(combo):
            return
        if combo.currentText() != label:
            combo.setCurrentText(label)

    def _on_prop_collect_kind_changed(self, label):
        value = getattr(self, '_prop_collect_type_values', {}).get(
            label,
            'health',
        )
        self.on_collect_type_changed(value)

    def _on_prop_collect_activation_changed(self, label):
        self.update_object_prop(
            'collect_activation',
            'walk_over' if str(label) == 'Walk over' else 'use',
        )

    def _on_prop_item_changed(self, label):
        item_id = self._prop_item_values.get(label)
        if item_id is not None:
            self.on_collect_item_changed(item_id)

    def _on_prop_key_changed(self, label):
        key = getattr(self, '_prop_key_values', {}).get(
            label,
            Prop.DEFAULT_KEY_NAME,
        )
        self.on_collect_key_name_changed(key)

    # -- PlayerStart / LevelChanger ------------------------------------------

    def _build_player_start_primary(self, form, thing):
        """The Primary flag: Play starts at the level's primary PlayerStart.

        Checking it makes this start primary and the previous one not; there
        is always exactly one while the level has starts, so the primary's own
        box cannot be cleared -- mark another start primary instead.
        """
        primary_cb = QCheckBox("Primary")
        primary_cb.setChecked(thing.primary)
        primary_cb.setEnabled(not thing.primary)
        primary_cb.setToolTip(
            "Play starts at the primary PlayerStart, as does a LevelChanger "
            "whose Destination Spawn is <Primary>. To move it, make another "
            "PlayerStart primary.")
        primary_cb.toggled.connect(
            lambda on: self._make_primary_start(thing) if on else None)
        form.addRow("Start:", primary_cb)
        self._widgets['player_start_primary'] = primary_cb

    def _build_player_start_weapon(self, form, thing):
        """Starting Weapon: what the player is given on spawning here (None
        unless set; a start from before the setting means None)."""
        from engine.logic_combat import STARTING_WEAPON_KEY, STARTING_WEAPONS
        combo = QComboBox()
        for value, label in STARTING_WEAPONS:
            combo.addItem(label, value)
        current = str(thing.properties.get(STARTING_WEAPON_KEY) or 'none').strip().lower()
        combo.setCurrentIndex(max(0, combo.findData(current)))
        combo.setToolTip(
            "The weapon the player is given, with its ammunition, on "
            "spawning at this PlayerStart.")
        combo.currentIndexChanged.connect(
            lambda _index: self.update_object_prop(STARTING_WEAPON_KEY, combo.currentData()))
        form.addRow("Starting Weapon:", combo)
        self._widgets['player_start_weapon'] = combo

    def _build_player_start_sky_image(self, form, thing):
        """Choose a built-in or project-owned panorama for the Primary start."""
        if self.editor.state.resolve_player_start() is not thing:
            return

        presets = (
            ("None", ""),
            ("Clouds", "assets/backgrounds/cloudy-sky-panorama.webp"),
            ("Space", "assets/backgrounds/void-panorama-q80.webp"),
        )
        preset_paths = {path for _label, path in presets}
        value = str(self.editor.sky_image_path_from_map() or "").strip()

        widget = QWidget()
        row = QHBoxLayout(widget)
        row.setContentsMargins(0, 0, 0, 0)
        sky_combo = QComboBox()
        sky_combo.setToolTip(
            "Background panorama used in the editor and Play mode. Choose "
            "Clouds or Space, or Browse for a custom 360-degree image."
        )
        for label, path in presets:
            sky_combo.addItem(label, path)
        if value and value not in preset_paths:
            sky_combo.addItem(f"Custom: {os.path.basename(value)}", value)

        sky_combo.setCurrentIndex(max(0, sky_combo.findData(value)))
        browse_button = QPushButton("Browse...")
        browse_button.setToolTip(
            "Import a custom panorama into assets/backgrounds/")
        clear_button = QPushButton("Clear")
        clear_button.setToolTip("Clear the selected custom panorama")
        clear_button.setEnabled(bool(value and value not in preset_paths))

        def show_sky_path(path):
            """Select *path*, adding/removing the custom entry as needed."""
            path = str(path or "").strip()
            sky_combo.blockSignals(True)
            if path and path not in preset_paths:
                index = sky_combo.findData(path)
                if index < 0:
                    sky_combo.addItem(f"Custom: {os.path.basename(path)}", path)
            else:
                for index in range(sky_combo.count() - 1, len(presets) - 1, -1):
                    sky_combo.removeItem(index)
            sky_combo.setCurrentIndex(max(0, sky_combo.findData(path)))
            clear_button.setEnabled(bool(path and path not in preset_paths))
            sky_combo.blockSignals(False)

        def on_sky_choice_changed(_index):
            path = sky_combo.currentData() or ""
            self.update_object_prop("sky_image", path)
            if path in preset_paths:
                show_sky_path(path)
            clear_button.setEnabled(bool(path and path not in preset_paths))

        def choose_sky_image():
            current = str(thing.properties.get("sky_image", "") or "")
            start_path = (
                current if os.path.isabs(current)
                else os.path.join(_project_root(), current) if current
                else os.path.join(_project_root(), "assets", "backgrounds")
            )
            if not os.path.isdir(start_path):
                start_path = os.path.dirname(start_path)
            if not os.path.isdir(start_path):
                start_path = _project_root()
            filepath, _ = get_open_asset_file(
                self,
                "Select Sky Image",
                start_path,
                "Image Files (*.png *.jpg *.jpeg *.bmp *.tga *.tif *.tiff *.webp)",
            )
            if not filepath:
                return
            try:
                if (not os.path.isfile(filepath)
                        and filepath.replace('\\', '/').startswith('assets/')):
                    # Packed in a mounted .fiopak: referenced where it is.
                    relative = filepath.replace('\\', '/')
                else:
                    relative = store_sky_image_in_project(filepath, _project_root())
            except OSError as exc:
                QMessageBox.warning(
                    self, "Sky Image", f"Could not import sky image:\n{exc}")
                return
            self.update_object_prop("sky_image", relative)
            show_sky_path(relative)

        def clear_sky_image():
            if not clear_button.isEnabled():
                return
            self.update_object_prop("sky_image", "")
            show_sky_path("")

        sky_combo.currentIndexChanged.connect(on_sky_choice_changed)
        browse_button.clicked.connect(choose_sky_image)
        clear_button.clicked.connect(clear_sky_image)
        row.addWidget(sky_combo, 1)
        row.addWidget(browse_button)
        row.addWidget(clear_button)
        form.addRow(QLabel("Sky image:"), widget)
        self._widgets["player_start_sky_image"] = sky_combo
        self._widgets["player_start_sky_image_browse"] = browse_button
        self._widgets["player_start_sky_image_clear"] = clear_button

    def _make_primary_start(self, thing):
        if self._populating or thing.primary:
            return
        sky_image = self.editor.sky_image_path_from_map()
        hd_sky = self.editor.hd_sky_properties_from_map()
        old_primary = self.editor.state.resolve_player_start()
        self.editor.save_state()
        self.editor.state.set_primary_player_start(thing)
        from editor.sky_cycle_panel import move_to_primary
        if move_to_primary(old_primary, thing):
            self.editor.state.mark_world_changed([old_primary, thing])
        self.editor.canonicalize_sky_image_ownership(sky_image)
        self.editor.canonicalize_hd_sky_ownership(hd_sky)
        self.editor.mark_as_modified()
        self.editor.update_all_ui()

    @staticmethod
    def destination_spawn_choices(target_map, current=''):
        """``[(label, value)]`` for a LevelChanger's Destination Spawn.

        ``<Primary>`` (stored as '') and the named PlayerStarts of *target_map*,
        read from the map file. A stored name the map does not have is kept,
        marked missing, so the panel never rewrites it.
        """
        choices = [("<Primary>", "")]
        path = LevelChanger.map_path(target_map)
        names = []
        if path is not None:
            try:
                with open(os.path.join(_project_root(), *path.split('/')),
                          encoding='utf-8') as handle:
                    names = start_rules.start_names(json.load(handle))
            except (OSError, ValueError):
                names = []
        choices += [(name, name) for name in names]
        if current and current not in names:
            choices.append((f"{current} (missing)", current))
        return choices

    def _build_destination_spawn(self, form, thing):
        combo = QComboBox()
        combo.setToolTip(
            "The PlayerStart the player arrives at in the target map: its "
            "primary start, or one by name.")
        self._widgets['destination_spawn'] = combo
        self._fill_destination_spawn(thing)
        combo.currentIndexChanged.connect(
            lambda _index: self._on_destination_spawn_changed(combo))
        form.addRow("Destination Spawn:", combo)

    def _fill_destination_spawn(self, thing):
        combo = self._widgets.get('destination_spawn')
        if combo is None:
            return
        current = str(thing.properties.get('destination_spawn') or '')
        combo.blockSignals(True)
        combo.clear()
        for label, value in self.destination_spawn_choices(
                thing.properties.get('target_map', ''), current):
            combo.addItem(label, value)
        combo.setCurrentIndex(max(0, combo.findData(current)))
        combo.blockSignals(False)

    def _on_destination_spawn_changed(self, combo):
        if self._populating or not isinstance(self.current_object, LevelChanger):
            return
        self.update_object_prop('destination_spawn', combo.currentData() or '')
        self.editor.mark_as_modified()

    def _iterate_thing_properties(self, form, thing, property_keys=None):
        """Add generic Thing properties to a form.

        When property_keys is supplied, only those explicitly selected
        properties are rendered. When it is None, the existing behaviour is
        preserved for entities that have not yet been migrated to explicit
        editor property classification.
        """

        from plugins.manager import get_manager
        manager = get_manager()
        entity_type = thing.properties.get('type')
        plugin_schema = (
            manager.property_schema_for(entity_type)
            if entity_type else None
        )
        plugin_owner = (
            manager.plugin_for_type(entity_type)
            if entity_type else None
        )
        if plugin_schema and plugin_owner is not None:
            _render_plugin_schema_rows(self, form, thing, plugin_schema)
            extra = manager.extra_fields_for(entity_type)
            if extra:
                _append_plugin_extra_fields(self, form, thing, extra)
            return
        _MONSTER_ONLY = {
            'awake',
            'damage',
            'health',
            'monster_type',
            'variant',
            'triggered',
            'wake_on_sight',
            'can_hear',
            'dead',
            'non_hostile',
            'portal_aware',
            'sight',
            'patrol',
            'patrol_target',
            'patrol_mode',
        }

        allowed_keys = (
            set(property_keys)
            if property_keys is not None
            else None
        )
        # Explicit property tuples define the intended UI order (for example,
        # a decal's Width and Height belong together). Keep alphabetical order
        # only for legacy/unclassified properties.
        property_items = (
            sorted(thing.properties.items())
            if property_keys is None
            else ((key, thing.properties[key]) for key in property_keys
                  if key in thing.properties)
        )

        for key, value in property_items:
            # Explicit property selection.
            if allowed_keys is not None and key not in allowed_keys:
                continue

            # Internal/common properties.
            if key in ('name', 'id', '_io_connections', 'type'):
                continue

            # Properties already handled by specialised widgets.
            if isinstance(thing, Light) and key in (
                'colour',
                'parent_mover',
                'parent_offset',
                'path_target',
                'path_speed',
                'path_start_on',
            ):
                continue

            if isinstance(thing, Prop) and key in (
                'model_path',
                'scale',
                'rotation',
            ):
                continue

            if isinstance(thing, Prop) and key in (
                'render_mode',
                'sprite_path',
                'sprite_size',
            ):
                continue

            # Prop exposes collision and dynamics through one Physics section.
            if isinstance(thing, Prop) and key in (
                'mass',
                'no_collision',
                'collision_size',
                'physics_enabled',
                'collision_shape',
            ):
                continue

            if isinstance(thing, Portal) and key in (
                'rotation',
                'portal_target',
                'parent_mover',
                'parent_offset',
                'parent_local_pos',
                'parent_local_yaw',
            ):
                continue

            # Monster-only properties should not appear on ordinary Things.
            if not isinstance(thing, Monster) and key in _MONSTER_ONLY:
                continue

            # Monster properties handled by the dedicated Monster UI.
            if isinstance(thing, Monster) and key in (
                'triggered',
                'wake_on_sight',
                'can_hear',
                'dead',
                'non_hostile',
                'portal_aware',
                'sight',
                'patrol',
                'patrol_target',
                'patrol_mode',
                'variant',
                'team',
            ):
                continue

            # PathNode properties handled by its dedicated group.
            if isinstance(thing, PathNode) and key in (
                'radius',
                'show_radius',
                'affects_type',
                'next_node',
                'wait_time',
                'speed',
                'patrol_speed',
            ):
                continue

            # LogicCamera properties handled by its dedicated group.
            if isinstance(thing, LogicCamera) and key in (
                'path_target',
                'speed',
                'fov_override',
                'look_ahead',
                'lookat_return_time',
            ):
                continue

            # Shake properties handled by its dedicated group.
            if isinstance(thing, Shake) and key in ('intensity', 'duration'):
                continue

            # LogicSpawner properties handled by its dedicated group.
            if isinstance(thing, LogicSpawner) and key in (
                'spawn_type',
                'target_node',
                'max_spawn',
                'spawn_properties',
                'spawn_count',
                'spawn_radius',
            ):
                continue

            # LogicState properties handled by its dedicated group.
            if isinstance(thing, LogicState) and key in (
                'store_name',
                'initial_data',
                '_runtime_data',
            ):
                continue

                # Angle gets the normal angle editor rather than a generic field.
            if key == 'angle':
                angle = float(value or 0.0)

                angle_combo = QComboBox()
                angle_combo.addItems([
                    '0°',
                    '45°',
                    '90°',
                    '135°',
                    '180°',
                    '225°',
                    '270°',
                    '315°',
                ])

                nearest = int(round(angle / 45.0)) % 8
                angle_combo.setCurrentIndex(nearest)

                def _set_angle(index, thing=thing, combo=angle_combo):
                    new_angle = float(index * 45)
                    self.update_object_prop('angle', new_angle)

                angle_combo.currentIndexChanged.connect(_set_angle)

                form.addRow(QLabel("Angle:"), angle_combo)
                self._widgets[f'{thing.properties.get("id", id(thing))}_angle'] = angle_combo
                continue

            # Monster type + its type-specific sprite variant.
            if isinstance(thing, Monster) and key == 'monster_type':
                self._build_monster_type_row(form, thing)
                continue

            # Light state.
            if isinstance(thing, (Light, LightVolume)) and key == 'state':
                cb = _make_checkbox(
                    "Enabled",
                    bool(value),
                    lambda checked: self.update_object_prop('state', checked),
                    _Style.CHECKBOX,
                )
                form.addRow("", cb)
                continue

            # A projected image (engine.light_cookies). Independent of Casts
            # Shadows: with both, the light's own shadow darkens the image
            # down to Cookie Shadow Floor rather than erasing it.
            if isinstance(thing, Light) and key == 'cookie_enabled':
                cb = _make_checkbox(
                    "Project Image (Cookie)", _truthy(value),
                    lambda checked: self.update_object_prop('cookie_enabled', checked),
                    _Style.CHECKBOX)
                cb.setToolTip(
                    "Project the Cookie Image onto everything around the light,\n"
                    "in every direction (a square, octahedral-mapped image).\n"
                    "Without Casts Shadows it lights through walls, as any\n"
                    "non-shadow light does.")
                self._widgets['light_cookie_enabled'] = cb
                form.addRow("", cb)
                continue

            if isinstance(thing, Light) and key == 'cookie_shadow_floor':
                spin = QDoubleSpinBox()
                spin.setRange(0.0, 1.0)
                spin.setSingleStep(0.05)
                spin.setDecimals(2)
                try:
                    spin.setValue(float(value))
                except (TypeError, ValueError):
                    spin.setValue(0.15)
                spin.setToolTip(
                    "How bright the projected image stays inside this light's\n"
                    "own shadow (needs Casts Shadows): 0 erases it, 1 ignores\n"
                    "the shadow. Other lights' shadows never affect it.")
                spin.valueChanged.connect(
                    lambda v: self.update_object_prop('cookie_shadow_floor', float(v)))
                self._widgets['light_cookie_shadow_floor'] = spin
                form.addRow(QLabel("Cookie Shadow Floor:"), spin)
                continue

            if isinstance(thing, Light) and key == 'cookie_texture':
                self.add_cookie_texture_widget(form, thing, str(value or ''))
                continue

            # Light shadow-map size: 0 is the renderer's ([Renderer]
            # shadow_map_size), shown as "Default".
            if isinstance(thing, (Light, LightVolume)) and key == 'shadow_map_size':
                spin = QSpinBox()
                spin.setRange(0, 4096)
                spin.setSingleStep(128)
                spin.setSpecialValueText("Default (settings)")
                try:
                    spin.setValue(max(0, int(float(value or 0))))
                except (TypeError, ValueError):
                    spin.setValue(0)
                spin.setToolTip(
                    "Shadow-map resolution per cube face for this light.\n"
                    "Default uses [Renderer] shadow_map_size in settings.ini.\n"
                    "Higher is sharper and costs 6 x size x size depth texels.")
                spin.valueChanged.connect(
                    lambda v: self.update_object_prop('shadow_map_size', v)
                )

                form.addRow(QLabel("Shadow Map Size:"), spin)
                continue

            # Light shadow filter: edge softness and acne bias.
            if isinstance(thing, (Light, LightVolume)) and key in ('shadow_softness', 'shadow_bias'):
                from engine.constants import SHADOW_BIAS_DEFAULT, SHADOW_SOFTNESS_DEFAULT
                softness = key == 'shadow_softness'
                default = SHADOW_SOFTNESS_DEFAULT if softness else SHADOW_BIAS_DEFAULT
                spin = QDoubleSpinBox()
                spin.setDecimals(2)
                spin.setRange(0.05, 16.0)
                spin.setSingleStep(0.25 if softness else 0.1)
                try:
                    spin.setValue(float(value) if float(value) > 0 else default)
                except (TypeError, ValueError):
                    spin.setValue(default)
                spin.setToolTip(
                    "Shadow edge softness: the blur radius in shadow-map pixels.\n"
                    "Lower is sharper (and shows the map's pixels); higher is softer.\n"
                    "Default %.2f." % SHADOW_SOFTNESS_DEFAULT
                    if softness else
                    "Multiplier on the shadow's depth bias.\n"
                    "Raise it if lit surfaces show speckled self-shadowing (acne);\n"
                    "lower it if thin objects near a surface lose their shadow.\n"
                    "Default %.2f." % SHADOW_BIAS_DEFAULT)
                spin.valueChanged.connect(
                    lambda v, k=key: self.update_object_prop(k, v)
                )
                form.addRow(QLabel("Shadow Softness:" if softness else "Shadow Bias:"), spin)
                continue

            # A light volume's box and light source: X, Y, Z fields.
            if isinstance(thing, LightVolume) and key in ('volume_size', 'source_offset'):
                current = (thing.get_volume_size() if key == 'volume_size'
                           else thing.get_source_offset())
                row, _inputs = self._vec3_row(
                    [round(v, 3) for v in current],
                    lambda v, k=key: self.update_object_prop(k, [float(c) for c in v]))
                row.setToolTip(
                    "The box that is lit: its width, height and depth, centred on\n"
                    "the entity's position." if key == 'volume_size' else
                    "Where the light (and its shadows) come from, relative to the\n"
                    "box's centre. It may be outside the box.")
                form.addRow(QLabel("Volume Size:" if key == 'volume_size' else "Light Source:"), row)
                continue

            # A light volume's falloff: Round or Flat (engine.light_volumes).
            if isinstance(thing, LightVolume) and key == 'falloff':
                from engine.light_volumes import FALLOFF_CHOICES, FALLOFFS, falloff_of
                names = [c.capitalize() for c in FALLOFF_CHOICES]
                code = falloff_of(thing.properties)
                current = next(n for n in names if FALLOFFS[n.lower()] == code)
                combo = _make_combo(
                    names, current,
                    lambda text: self.update_object_prop('falloff', text.strip().lower()),
                    tooltip="How the light spreads through the box.\n"
                            "Round: brightest at the centre, fading towards the corners.\n"
                            "Flat: even throughout the box.\n"
                            "Either way nothing outside the box is lit.")
                form.addRow(QLabel("Falloff:"), combo)
                self._widgets['light_volume_falloff_combo'] = combo
                continue

            # A portal's Shimmer: Off, Feather or Rim -- and, under it, the
            # colour the rim (and the outline) is drawn in.
            if isinstance(thing, Portal) and key in ('color', 'shimmer_pulse'):
                continue                            # with 'shimmer', below
            if isinstance(thing, Portal) and key == 'shimmer':
                self._build_portal_shimmer(form, thing)
                continue

            # Speaker sound file.
            if isinstance(thing, Speaker) and key == 'sound_file':
                self.add_sound_file_widget(
                    form, thing, 'sound_file', str(value or '')
                )
                continue

            # A decal's words, and the font they are drawn in (by name).
            if isinstance(thing, Decal) and key == 'text':
                edit = QLineEdit(str(value or ''))
                edit.setPlaceholderText(r"Words to paint on  (\n: new line)")
                edit.setToolTip(
                    "Painted over the decal's image, centred; with no image, alone.\n"
                    "Type \\n for a new line. IO: SetText, ClearText, SetFont, SetTextColor.")
                edit.editingFinished.connect(
                    lambda e=edit: e.text() != str(thing.properties.get('text') or '')
                    and self.update_object_prop('text', e.text()))
                form.addRow(QLabel("Text:"), edit)
                continue

            if isinstance(thing, Decal) and key == 'font':
                from engine import decal_text
                combo = _make_combo(
                    decal_text.font_names(), decal_text.font_name(value),
                    lambda text: self.update_object_prop('font', text),
                    tooltip="The font the decal's text is drawn in")
                form.addRow(QLabel("Font:"), combo)
                continue

            if isinstance(thing, Decal) and key == 'text_scale':
                from engine import decal_text
                slider, label = _make_slider(
                    self, decal_text.text_scale(value), 10, 100, fmt="{:.0%}",
                    callback=lambda v: self.update_object_prop('text_scale', v),
                    tooltip="How big the words are: 100% fills as much of the decal "
                            "as they can; smaller, to fit inside its image")
                self._widgets['decal_text_scale'] = slider
                form.addRow("Text Size:", _hbox(slider, label, stretch=False))
                continue

            if isinstance(thing, Decal) and key in ('text_offset_x', 'text_offset_y'):
                from engine import decal_text
                across = key == 'text_offset_x'
                slider, label = _make_slider(
                    self, decal_text.text_offset(value), -50, 50, fmt="{:+.0%}",
                    callback=lambda v, k=key: self.update_object_prop(k, v),
                    tooltip=("Move the words right (+) or left (-)" if across else
                             "Move the words up (+) or down (-)")
                            + ", by up to half the decal")
                self._widgets['decal_' + key] = slider
                form.addRow("Text Offset X:" if across else "Text Offset Y:",
                            _hbox(slider, label, stretch=False))
                continue

            if isinstance(thing, Decal) and key == 'tint':
                self._add_tint_widget(
                    form, thing, key='decal_tint_button',
                    tooltip="Multiplies the decal's colour. White leaves it as it is.")
                continue

            if isinstance(thing, Decal) and key == 'text_colour':
                from engine import decal_text
                combo = _make_combo(
                    list(decal_text.TEXT_COLOURS), decal_text.text_colour(value),
                    lambda text: self.update_object_prop('text_colour', text),
                    tooltip="Black lettering, or white (which brightens the surface)")
                form.addRow(QLabel("Text Colour:"), combo)
                continue

            # A decal that glows (engine.entity_table: _decal_light): the
            # same three controls a Glow brush and water have.
            if isinstance(thing, Decal) and key == 'emissive':
                self._add_emissive_rows(
                    form, thing.properties, 'decal',
                    "The decal glows like a screen: its whole face is equally bright,\n"
                    "and its face emits light into the room in the main colour of its\n"
                    "image (times its tint).\n"
                    "Light Intensity and Light Radius set how bright and how far.\n"
                    "Off, the decal is not a light and costs nothing extra.")
                continue
            if isinstance(thing, Decal) and key in ('emissive_intensity',
                                                     'emissive_radius'):
                continue                    # added with the checkbox, above

            # Logic gate type.
            if isinstance(thing, LogicGate) and key == 'logic_type':
                combo = QComboBox()
                combo.addItems([
                    'AND',
                    'OR',
                    'NOT',
                    'NAND',
                    'NOR',
                    'XOR',
                    'XNOR',
                ])

                current = str(value or 'AND').upper()
                index = combo.findText(current)
                if index >= 0:
                    combo.setCurrentIndex(index)

                combo.currentTextChanged.connect(
                    lambda text: self.update_object_prop(
                        'logic_type',
                        text,
                    )
                )

                form.addRow(QLabel("Logic Type:"), combo)
                continue

            # Legacy maps store show_radius as "True"/"False"; normalise so it
            # still gets its checkbox instead of falling through to a text field.
            if key == 'show_radius' and isinstance(thing, Light):
                value = thing.get_show_radius()

            # Generic booleans.
            if isinstance(value, bool):
                # Bound-method slots, the key carried on the checkbox: on the
                # Windows Qt suite (CPython 3.14, Qt 5.15.2) PyQt's dispatch to
                # the lambdas and partials here called them with garbage
                # arguments and then crashed (access violation).
                cb = _make_checkbox(
                    key.replace('_', ' ').title(), value, None, _Style.CHECKBOX)
                cb.setProperty(_BOOL_KEY_PROPERTY, key)
                cb.toggled.connect(self._bool_checkbox_toggled)
                if isinstance(thing, Portal) and key == 'show_rim':
                    # The outline is drawn in the Rim Colour: show it with it.
                    cb.toggled.connect(self._show_rim_toggled)
                form.addRow("", cb)
                continue

            # Generic integers.
            if isinstance(value, int) and not isinstance(value, bool):
                spin = QSpinBox()
                spin.setRange(-2147483648, 2147483647)
                spin.setValue(value)

                spin.valueChanged.connect(
                    lambda v, k=key: self.update_object_prop(k, v)
                )

                form.addRow(
                    QLabel(key.replace('_', ' ').title() + ":"),
                    spin,
                )
                continue

            # Generic floats.
            if isinstance(value, float):
                spin = QDoubleSpinBox()
                spin.setRange(-999999.0, 999999.0)
                spin.setDecimals(3)
                spin.setSingleStep(0.1)
                spin.setValue(value)

                spin.valueChanged.connect(
                    lambda v, k=key: self.update_object_prop(k, v)
                )

                form.addRow(
                    QLabel(key.replace('_', ' ').title() + ":"),
                    spin,
                )
                continue

            # Generic strings / everything else.
            edit = QLineEdit(str(value) if value is not None else '')
            edit.editingFinished.connect(
                lambda e=edit, k=key: self.update_object_prop(
                    k,
                    e.text(),
                )
            )

            form.addRow(
                QLabel(key.replace('_', ' ').title() + ":"),
                edit,
            )


        if entity_type:
            extra = manager.extra_fields_for(entity_type)
            if extra:
                _append_plugin_extra_fields(self, form, thing, extra)

    def _build_monster_type_row(self, form, thing):
        from engine.monster_constants import MONSTER_TYPES
        combo = _make_combo(MONSTER_TYPES, thing.properties.get('monster_type', 'human'))
        form.addRow("Monster Type:", combo)

        variant_combo = ClickableComboBox()
        variant_combo.setToolTip("Sprite variant — selects an alternate sprite subfolder.")
        self._widgets['monster_variant_combo'] = variant_combo

        def populate(mtype=None):
            if mtype is None:
                mtype = thing.properties.get('monster_type', 'human')
            variant_combo.blockSignals(True)
            variant_combo.clear()
            variant_combo.addItem('<None>')
            for v in MONSTER_VARIANTS.get(mtype, []):
                variant_combo.addItem(v)
            cur = thing.properties.get('variant', '<None>')
            idx = variant_combo.findText(cur)
            variant_combo.setCurrentIndex(idx if idx >= 0 else 0)
            variant_combo.blockSignals(False)

        populate()

        def on_variant(text):
            self.update_object_prop('variant', text)
            try:
                Monster.clear_sprite_cache()
            except Exception:
                pass
            self.editor.mark_as_modified()
            try:
                self.editor.view_3d.update()
            except Exception:
                pass

        def on_type_changed(new_type):
            self.update_object_prop('monster_type', new_type)
            from engine.monster_constants import MONSTER_SPRITE_SIZES
            default_w, default_h = MONSTER_SPRITE_SIZES.get(new_type, (128, 128))
            self.update_object_prop('sprite_width', default_w)
            self.update_object_prop('sprite_height', default_h)
            self.update_object_prop('variant', '<None>')
            populate(new_type)
            is_flying = new_type == 'flying'
            for k in ('projectile_sprite_label', 'projectile_sprite_path'):
                if k in self._widgets:
                    self._widgets[k].setVisible(is_flying)
            self.set_object(thing, force=True)

        combo.currentTextChanged.connect(on_type_changed)
        variant_combo.currentTextChanged.connect(on_variant)
        form.addRow("Variant:", variant_combo)


    def _build_pathnode_group(self, tab_layout, thing):
        for k, v in (('radius', 256.0), ('show_radius', False), ('affects_type', 'both'),
                     ('next_node', ''), ('wait_time', 0.0), ('speed', 1.0)):
            thing.properties.setdefault(k, v)

        group = QGroupBox("Path Node")
        _Style.apply(group, _Style.group_box("#26A69A", "#1a2f2d"))
        form = QFormLayout(group)
        form.setSpacing(6)
        form.setContentsMargins(8, 8, 8, 8)

        # Radius + show button
        radius_spin = _make_spin(thing.properties.get('radius', 256.0), 1.0, 99999.0,
                                 suffix=" u", decimals=1, step=16.0)
        show_btn = QToolButton()
        show_btn.setIcon(load_icon("assets/ui/controls/target.svg"))
        show_btn.setCheckable(True)
        show_btn.setChecked(bool(thing.properties.get('show_radius', False)))
        show_btn.setStyleSheet("""
            QToolButton { background-color: #425f5d; color: white; border-radius: 0px; padding: 3px 8px; font-size: 14px; border: 1px solid #555; }
            QToolButton:checked { background-color: #26A69A; border-color: #26A69A; }
            QToolButton:hover { background-color: #5a7a82; }
        """)
        form.addRow("Radius:", _hbox(radius_spin, show_btn, stretch=False))

        def _on_radius(v):
            thing.properties['radius'] = float(v)
            if getattr(self.editor, '_sight_preview_thing', None) is thing:
                self._repaint_viewport()

        def _on_show(checked):
            thing.properties['show_radius'] = bool(checked)
            self._repaint_viewport()

        radius_spin.valueChanged.connect(_on_radius)
        show_btn.toggled.connect(_on_show)

        # Affects type
        affects = _make_combo(PathNode.AFFECTS_TYPES,
                              str(thing.properties.get('affects_type', 'both')).lower(),
                              tooltip="Which monster types may use this node")
        form.addRow("Affects Type:", affects)

        # Next node
        my_name = thing.properties.get('name', '') or ''
        next_combo = ClickableComboBox()
        next_combo.addItem("(none)")
        for t in self.editor.state.things:
            if isinstance(t, PathNode):
                n = t.properties.get('name', '') or ''
                if n and n != my_name:
                    next_combo.addItem(n)
        current = thing.properties.get('next_node', '') or ''
        if current:
            idx = next_combo.findText(current)
            if idx >= 0:
                next_combo.setCurrentIndex(idx)
            else:
                next_combo.addItem(current + "  (missing)")
                next_combo.setCurrentIndex(next_combo.count() - 1)

        def _on_next(text):
            clean = (text or '').replace("  (missing)", "").strip()
            thing.properties['next_node'] = '' if clean == '(none)' else clean
            self._repaint_viewport()

        next_combo.currentTextChanged.connect(_on_next)
        form.addRow("Next Node:", next_combo)

        # Wait time
        wait = _make_spin(thing.properties.get('wait_time', 0.0), 0.0, 9999.0,
                          suffix=" sec", decimals=1, step=0.5,
                          tooltip="How long a monster pauses at this node")
        wait.valueChanged.connect(lambda v: thing.properties.update({'wait_time': float(v)}))
        form.addRow("Wait Time:", wait)

        # Speed
        speed = _make_spin(thing.properties.get('speed', 1.0), 0.01, 10.0,
                           suffix="×", decimals=2, step=0.25,
                           tooltip="Speed multiplier for entities heading toward this node")
        speed.valueChanged.connect(lambda v: thing.properties.update({'speed': float(v)}))
        form.addRow("Speed:", speed)

        tab_layout.addWidget(group)

    def _build_logic_camera_group(self, tab_layout, thing):
        group = QGroupBox("Cinematic Camera")
        _Style.apply(group, _Style.group_box("#42A5F5", "#1a2a3d"))
        form = QFormLayout(group)
        form.setSpacing(6)
        form.setContentsMargins(8, 8, 8, 8)

        # Cutscene file. This is the explicit JSON playback selector.
        cutscene = ClickableComboBox()
        cutscene.setEditable(True)
        cutscene.addItem("(none)")
        cutscene_files = []
        try:
            import glob
            cutscene_files = sorted(
                os.path.basename(path)
                for path in glob.glob(
                    os.path.join(self.editor.root_dir, "cutscenes", "*.json")
                )
            )
        except (AttributeError, TypeError, OSError):
            cutscene_files = []
        for filename in cutscene_files:
            cutscene.addItem(f"cutscenes/{filename}")

        current_cutscene = str(thing.properties.get('cutscene_file', '') or '').replace("\\", "/")
        if current_cutscene:
            idx = cutscene.findText(current_cutscene)
            if idx >= 0:
                cutscene.setCurrentIndex(idx)
            else:
                cutscene.setEditText(current_cutscene)

        def _on_cutscene(text):
            clean = text.strip()
            self.update_object_prop('cutscene_file', '' if clean == '(none)' else clean)

        cutscene.currentTextChanged.connect(_on_cutscene)
        cutscene.setToolTip(
            "Play this authored cutscene JSON. When set, it takes precedence over Path Target."
        )
        form.addRow("Cutscene File:", cutscene)

        # Path target
        combo = ClickableComboBox()
        combo.setEditable(True)
        combo.addItem("(none)")
        for t in self.editor.state.things:
            if isinstance(t, PathNode):
                n = t.properties.get('name', '')
                if n:
                    combo.addItem(n)
        current = thing.properties.get('path_target', '')
        if current:
            idx = combo.findText(current)
            if idx >= 0:
                combo.setCurrentIndex(idx)
            else:
                combo.setEditText(current)

        def _on_path(text):
            clean = text.strip()
            thing.properties['path_target'] = '' if clean == '(none)' else clean

        combo.currentTextChanged.connect(_on_path)
        form.addRow("Path Target:", combo)

        # Speed
        speed = _make_spin(thing.properties.get('speed', 200.0), 1.0, 9999.0,
                           suffix=" u/s", decimals=1, step=10.0)
        speed.valueChanged.connect(lambda v: thing.properties.update({'speed': float(v)}))
        form.addRow("Speed:", speed)

        # FOV
        fov = _make_spin(thing.properties.get('fov_override', 0.0), 0.0, 179.0,
                         suffix="°", decimals=1, step=5.0,
                         tooltip="Override FOV during sequence. 0 = use default.")
        fov.valueChanged.connect(lambda v: thing.properties.update({'fov_override': float(v)}))
        form.addRow("FOV Override:", fov)

        # Look ahead
        look = _make_checkbox("Look at next node", thing.properties.get('look_ahead', True),
                              lambda c: self.update_object_prop('look_ahead', bool(c)),
                              _Style.CHECKBOX)
        look.setToolTip("Camera smoothly faces the next PathNode")

        return_time = _make_spin(
            thing.properties.get('lookat_return_time', 5.0),
            0.0, 3600.0,
            suffix=" sec", decimals=1, step=0.5,
            tooltip="LookAt focus duration. 0 = remain focused forever."
        )
        return_time.valueChanged.connect(
            lambda v: self.update_object_prop('lookat_return_time', float(v))
        )

        form.addRow("", look)
        form.addRow("LookAt Return:", return_time)

        tab_layout.addWidget(group)

    def _build_shake_group(self, tab_layout, thing):
        """The Shake entity: how hard (a slider), how long, and a Test that
        shakes the 3D view. Purely visual: nothing in the world moves."""
        from engine.shake import SHAKE_DURATION_RANGE, shake_settings
        intensity, duration = shake_settings(thing.properties)
        group = QGroupBox("Shake")
        _Style.apply(group, _Style.group_box("#F08000"))
        form = QFormLayout(group)
        form.setSpacing(6)
        form.setContentsMargins(8, 8, 8, 8)

        row = QWidget()
        h = QHBoxLayout(row)
        h.setContentsMargins(0, 0, 0, 0)
        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setValue(int(round(intensity * 100)))
        slider.setToolTip("How hard it shakes the screen. Purely visual: the "
                          "view wobbles; the player, physics and the world do not move.")
        value_label = QLabel("%d %%" % slider.value())
        value_label.setMinimumWidth(44)

        def intensity_changed(value):
            value_label.setText("%d %%" % value)
            self.update_object_prop('intensity', value / 100.0)

        slider.valueChanged.connect(intensity_changed)
        h.addWidget(slider, 1)
        h.addWidget(value_label)
        form.addRow("Intensity:", row)

        duration_spin = _make_spin(duration, SHAKE_DURATION_RANGE[0], SHAKE_DURATION_RANGE[1],
                                   suffix=" s", decimals=2, step=0.1,
                                   tooltip="How long it lasts, dying away to nothing.")
        duration_spin.valueChanged.connect(
            lambda v: self.update_object_prop('duration', float(v)))
        form.addRow("Duration:", duration_spin)

        test = QPushButton("\u25B6 Test shake")
        test.setToolTip("Shake the 3D view now, as it will in a game.")
        test.clicked.connect(lambda: self._test_shake(thing))
        form.addRow("", test)
        tab_layout.addWidget(group)

    def _test_shake(self, thing):
        """The Shake panel's Test: shake the 3D view (in the editor too)."""
        from engine.shake import shake_settings
        view = getattr(self.editor, 'view_3d', None)
        logic = getattr(view, 'logic_thread', None) if view is not None else None
        if logic is None:
            return
        with logic._tick_lock:
            logic.shake_runtime.start(*shake_settings(thing.properties))
        view.update()

    def _build_spawner_group(self, tab_layout, thing):
        from editor.things import ENTITY_TYPES
        group = QGroupBox("Spawner")
        _Style.apply(group, _Style.group_box("#AB47BC", "#2a1a3d"))
        form = QFormLayout(group)
        form.setSpacing(6)
        form.setContentsMargins(8, 8, 8, 8)

        spawn_combo = _make_combo(sorted(ENTITY_TYPES.keys()),
                                  thing.properties.get('spawn_type', 'Monster'),
                                  lambda t: thing.properties.update({'spawn_type': t}),
                                  tooltip="Entity class to instantiate when Spawn is fired")
        form.addRow("Spawn Type:", spawn_combo)

        # Target node
        node_combo = ClickableComboBox()
        node_combo.setEditable(True)
        node_combo.addItem("(none)")
        for t in self.editor.state.things:
            if isinstance(t, PathNode):
                n = t.properties.get('name', '')
                if n:
                    node_combo.addItem(n)
        current = thing.properties.get('target_node', '')
        if current:
            idx = node_combo.findText(current)
            if idx >= 0:
                node_combo.setCurrentIndex(idx)
            else:
                node_combo.setEditText(current)

        def _on_node(text):
            clean = text.strip()
            thing.properties['target_node'] = '' if clean == '(none)' else clean

        node_combo.currentTextChanged.connect(_on_node)
        form.addRow("Target Node:", node_combo)

        max_spin = _make_spin(thing.properties.get('max_spawn', 0), 0, 9999,
                              tooltip="Maximum entities this spawner will create. 0 = unlimited.")
        max_spin.valueChanged.connect(lambda v: thing.properties.update({'max_spawn': int(v)}))
        form.addRow("Max Spawn:", max_spin)

        count_spin = _make_spin(int(thing.properties.get('spawn_count', 1) or 1), 1, 64,
                                tooltip="Entities made by each Spawn.")
        count_spin.valueChanged.connect(
            lambda v: thing.properties.update({'spawn_count': int(v)}))
        form.addRow("Per Spawn:", count_spin)
        radius_spin = _make_spin(int(float(thing.properties.get('spawn_radius', 0.0) or 0)), 0, 4096,
                                 suffix=" u",
                                 tooltip="Scatter each Spawn's entities this far around "
                                         "the spawn point. 0 = all on it.")
        radius_spin.valueChanged.connect(
            lambda v: thing.properties.update({'spawn_radius': float(v)}))
        form.addRow("Scatter:", radius_spin)

        spawned = thing.properties.setdefault('spawn_properties', {})
        spawner_fire = _fire_variant_combo(
            spawned.get('fire_texture'),
            tooltip="Which fire it spawns (when it spawns a FIRE Effect).")
        fire_row_label = QLabel("Fire:")
        form.addRow(fire_row_label, spawner_fire)

        def spawner_fire_changed(index):
            thing.properties.setdefault('spawn_properties', {})['fire_texture'] = (
                spawner_fire.itemData(index))
            self.editor.state.mark_world_changed([thing])

        def refresh_spawner_fire(*_args):
            props = thing.properties
            fire = (str(props.get('spawn_type', '')).lower() == 'effect'
                    and str(props.get('spawn_properties', {}).get(
                        'effect_type', 'FIRE')).upper() == 'FIRE')
            spawner_fire.setVisible(fire)
            fire_row_label.setVisible(fire)

        spawner_fire.currentIndexChanged.connect(spawner_fire_changed)
        spawn_combo.currentTextChanged.connect(refresh_spawner_fire)
        refresh_spawner_fire()

        tab_layout.addWidget(group)

        # Monster spawn settings (conditional)
        monster_group = QGroupBox("Monster Spawn Settings")
        _Style.apply(monster_group, _Style.group_box("#F08000"))
        mform = QFormLayout(monster_group)
        mform.setSpacing(6)
        mform.setContentsMargins(8, 8, 8, 8)

        spawn_props = thing.properties.setdefault('spawn_properties', {})

        mtype_combo = _make_combo(['human', 'flying'],
                                  spawn_props.get('monster_type', 'human'),
                                  lambda t: spawn_props.update({'monster_type': t}))
        mform.addRow("Monster Type:", mtype_combo)

        variant_combo = ClickableComboBox()
        variant_combo.setToolTip("Sprite variant")
        mform.addRow("Variant:", variant_combo)

        random_cb = _make_checkbox("Spawn random type & variant each time",
                                   spawn_props.get('random', False), None, _Style.CHECKBOX)
        mform.addRow(random_cb)

        def populate_variants(mtype=None):
            if mtype is None:
                mtype = spawn_props.get('monster_type', 'human')
            variant_combo.blockSignals(True)
            variant_combo.clear()
            variant_combo.addItem('<None>')
            for v in MONSTER_VARIANTS.get(mtype, []):
                variant_combo.addItem(v)
            cur = spawn_props.get('variant', '<None>')
            idx = variant_combo.findText(cur)
            variant_combo.setCurrentIndex(idx if idx >= 0 else 0)
            variant_combo.blockSignals(False)

        def on_mtype(text):
            if not random_cb.isChecked():
                spawn_props['monster_type'] = text
            populate_variants(text)

        def on_variant(text):
            if not random_cb.isChecked():
                spawn_props['variant'] = text

        def on_random(checked):
            spawn_props['random'] = checked
            mtype_combo.setEnabled(not checked)
            variant_combo.setEnabled(not checked)
            if checked:
                spawn_props.pop('monster_type', None)
                spawn_props.pop('variant', None)
            else:
                spawn_props['monster_type'] = mtype_combo.currentText()
                spawn_props['variant'] = variant_combo.currentText()

        mtype_combo.currentTextChanged.connect(on_mtype)
        variant_combo.currentTextChanged.connect(on_variant)
        random_cb.toggled.connect(on_random)
        on_random(random_cb.isChecked())
        populate_variants()

        def update_visibility():
            is_monster = spawn_combo.currentText() == 'Monster'
            monster_group.setVisible(is_monster)
            if not is_monster:
                for k in ('monster_type', 'variant', 'random'):
                    spawn_props.pop(k, None)
            thing.properties['spawn_properties'] = spawn_props
            self.editor.mark_as_modified()

        spawn_combo.currentTextChanged.connect(lambda _: update_visibility())
        update_visibility()
        tab_layout.addWidget(monster_group)


    # -- LogicState panel ---------------------------------------------------
    #
    # One table, one row per key, rather than the two disjoint lists this panel
    # used to show (designer defaults above, live values below).  A designer
    # asking "what is `door_unlocked` right now?" had to read both and work out
    # which one won; now the row says, in a State column:
    #
    #   default  - a designer default, not written during play
    #   set      - a live value that matches the default
    #   changed  - a live value that differs from the default
    #   runtime  - a live value with no designer default at all
    #
    # That last one matters: a key a map creates at run time (a counter, an
    # object-local flag) had no row in the old panel at all, so the values that
    # actually drive a level were the ones you could not see.

    #: Column order of the state table.
    _STATE_COLUMNS = ("Key", "Type", "Value", "State")

    _STATE_COLOURS = {
        'default': "#888888",
        'set':     "#88FF88",
        'changed': "#F08000",
        'runtime': "#88AAFF",
    }

    @staticmethod
    def _state_rows(thing):
        """One row per key, defaults and live values reconciled.

        Returns ``[(key, type name, display value, state), ...]`` sorted by key,
        so the table order is stable and two stores with the same contents look
        the same.
        """
        defaults = thing.properties.get('initial_data', {})
        if not isinstance(defaults, dict):
            defaults = {}
        live = getattr(thing, '_runtime_data', {}) or {}

        rows = []
        for key in sorted(set(defaults) | set(live), key=str):
            if key in live:
                value = live[key]
                if key not in defaults:
                    state = 'runtime'
                elif _sv.format_value(defaults[key]) == _sv.format_value(value):
                    state = 'set'
                else:
                    state = 'changed'
            else:
                value = defaults[key]
                state = 'default'
            rows.append((str(key), _sv.type_of(value),
                         _sv.format_value(value), state))
        return rows

    @staticmethod
    def _unused_state_key(existing):
        """An unused key name, so adding a row twice does not collide.

        The panel used to insert a literal ``new_key`` every time, and the
        second one silently replaced the first when the table was written back.
        """
        taken = set(existing)
        if 'new_key' not in taken:
            return 'new_key'
        index = 2
        while ('new_key_%d' % index) in taken:
            index += 1
        return 'new_key_%d' % index

    def _build_keyvalue_group(self, tab_layout, thing):
        """The LogicState editor: store name, capacity, and the value table."""
        # No group title and no "State:" caption above the table: the panel
        # already sits under the entity's own heading, and the table's Key /
        # Type / Value / State columns say what it is. Two more labels saying
        # the same thing cost a row of height each and add nothing.
        group = QGroupBox()
        _Style.apply(group, _Style.group_box("#26A69A", "#1a2f2d"))
        layout = QVBoxLayout(group)
        layout.setSpacing(6)
        layout.setContentsMargins(8, 8, 8, 8)

        refresh_btn = QPushButton("Refresh Live Values")
        refresh_btn.setIcon(load_icon("assets/ui/controls/refresh.svg"))
        refresh_btn.setStyleSheet("""
            QPushButton { background-color: #2a5a5a; color: white; border: 1px solid #26A69A;
                          border-radius: 0px; padding: 4px 8px; }
            QPushButton:hover { background-color: #3a7a7a; }
        """)
        refresh_btn.setToolTip("Reload values from runtime storage")
        refresh_btn.clicked.connect(lambda: self._refresh_keyvalue_group(thing))
        layout.addWidget(refresh_btn)

        # Store name — stores sharing a name are the same store, across levels.
        store_name = thing.properties.get('store_name', thing.properties.get('name', ''))
        name_row = QHBoxLayout()
        name_row.setSpacing(4)
        name_row.addWidget(QLabel("<b>Store:</b>"))
        name_edit = QLineEdit(str(store_name))
        name_edit.setToolTip("Stores that share a name share their values, across "
                             "level transitions and with plugins.")
        name_edit.setStyleSheet("QLineEdit { color: #88FF88; }")

        def _on_name():
            thing.properties['store_name'] = name_edit.text().strip()
        name_edit.editingFinished.connect(_on_name)
        name_row.addWidget(name_edit)
        layout.addLayout(name_row)

        cap = getattr(thing, 'capacity', getattr(thing, 'MAX_PAIRS', 25))
        cap_row = QHBoxLayout()
        cap_row.setSpacing(4)
        cap_row.addWidget(QLabel("<b>Capacity:</b>"))
        cap_spin = QSpinBox()
        cap_spin.setRange(1, 4096)
        cap_spin.setValue(int(cap))
        cap_spin.setToolTip("How many keys this store accepts before writes are "
                            "refused and OnStoreFull fires.")
        cap_spin.valueChanged.connect(
            lambda v: thing.properties.__setitem__('capacity', int(v)))
        cap_row.addWidget(cap_spin)
        cap_row.addStretch()
        layout.addLayout(cap_row)

        kv_table = QTableWidget(0, len(self._STATE_COLUMNS))
        kv_table.setHorizontalHeaderLabels(list(self._STATE_COLUMNS))
        kv_table.horizontalHeader().setStretchLastSection(True)
        kv_table.verticalHeader().setVisible(False)
        kv_table.setMaximumHeight(220)
        kv_table.setStyleSheet("""
            QTableWidget { background-color: #1e2b2a; alternate-background-color: #24322f;
                           color: #e0e0e0; gridline-color: #3a4a48; border: 1px solid #2f4340;
                           selection-background-color: #2a5a5a; selection-color: white; }
            QHeaderView::section { background-color: #223330; color: #9fded6;
                                   border: 0px; border-right: 1px solid #3a4a48; padding: 3px 6px; }
            QTableCornerButton::section { background-color: #223330; border: 0px; }
        """)
        kv_table.setAlternatingRowColors(True)
        kv_table.setShowGrid(True)

        initial_data = thing.properties.get('initial_data', {})
        if not isinstance(initial_data, dict):
            initial_data = {}
            thing.properties['initial_data'] = initial_data

        def _fill():
            """Draw the current rows.  Guarded so filling is not a user edit."""
            self._kv_loading = True
            kv_table.setRowCount(0)
            for r, (key, type_name, value, state) in enumerate(self._state_rows(thing)):
                kv_table.insertRow(r)
                kv_table.setItem(r, 0, QTableWidgetItem(key))

                # Type is derived from the value, never stored separately: a
                # second place to say what type a value is, is a second place
                # for it to be wrong.
                type_item = QTableWidgetItem(type_name)
                type_item.setFlags(type_item.flags() & ~Qt.ItemIsEditable)
                type_item.setForeground(QColor("#9fded6"))
                type_item.setToolTip(
                    "Inferred from the value. Write 5 for an integer, true for a "
                    "boolean, or name the type in an I/O parameter (key:string=007).")
                kv_table.setItem(r, 1, type_item)

                kv_table.setItem(r, 2, QTableWidgetItem(value))

                state_item = QTableWidgetItem(state)
                state_item.setFlags(state_item.flags() & ~Qt.ItemIsEditable)
                state_item.setForeground(QColor(self._STATE_COLOURS.get(state, "#888")))
                state_item.setToolTip({
                    'default': "A designer default. Nothing has written this during play.",
                    'set':     "Written during play, and equal to the designer default.",
                    'changed': "Written during play, and different from the designer default.",
                    'runtime': "Created during play. This key has no designer default.",
                }.get(state, ""))
                kv_table.setItem(r, 3, state_item)
            self._kv_loading = False
            self._update_kv_count(thing.properties.get('initial_data', {}), int(cap))

        def _write_back_kv(*_):
            """Table -> designer defaults.

            Only the defaults are authored here; live values belong to the
            running session and are shown, not edited, so a panel left open
            during play cannot quietly rewrite the world.
            """
            if getattr(self, '_kv_loading', False):
                return
            data = {}
            for r in range(kv_table.rowCount()):
                kcell = kv_table.item(r, 0)
                vcell = kv_table.item(r, 2)
                key = kcell.text().strip() if kcell else ""
                if not key:
                    continue
                data[key] = _sv.parse(vcell.text() if vcell else "")
            capacity = int(cap)
            if len(data) > capacity:
                for extra in list(data.keys())[capacity:]:
                    del data[extra]
                debug_log("Warning",
                          f"Logic state store is full ({capacity} keys); extra keys dropped.")
            thing.properties['initial_data'] = data
            self._update_kv_count(data, capacity)

        _fill()
        kv_table.itemChanged.connect(_write_back_kv)
        layout.addWidget(kv_table)
        self._widgets['kv_table'] = kv_table

        btn_row = QHBoxLayout()
        btn_row.setSpacing(4)
        add_btn = QPushButton("Add Key")
        add_btn.setIcon(load_icon("assets/ui/controls/plus.svg"))
        rem_btn = QPushButton("Remove Selected")
        rem_btn.setIcon(load_icon("assets/ui/controls/minus.svg"))
        for b in (add_btn, rem_btn):
            b.setStyleSheet("""
                QPushButton { background-color: #2a5a5a; color: white; border: 1px solid #26A69A;
                              border-radius: 0px; padding: 3px 8px; }
                QPushButton:hover { background-color: #3a7a7a; }
            """)

        def _add_pair(key=None, default="value"):
            """Append a designer-default row.

            With no *key* an unused name is generated.  A preset key (from a
            plugin's suggestions) passes its own key and default; if that key
            is already in the table, its value cell is selected instead of
            adding a duplicate.
            """
            capacity = int(cap)
            existing = [kv_table.item(r, 0).text() if kv_table.item(r, 0) else ""
                        for r in range(kv_table.rowCount())]
            if key is not None and str(key) in existing:
                kv_table.setCurrentCell(existing.index(str(key)), 2)
                return
            if kv_table.rowCount() >= capacity:
                debug_log("Warning", f"Logic state store is full ({capacity} keys).")
                return
            if key is None:
                key = self._unused_state_key(existing)
            value = _sv.parse(default) if isinstance(default, str) else default
            self._kv_loading = True
            r = kv_table.rowCount()
            kv_table.insertRow(r)
            kv_table.setItem(r, 0, QTableWidgetItem(str(key)))
            type_item = QTableWidgetItem(_sv.type_of(value))
            type_item.setFlags(type_item.flags() & ~Qt.ItemIsEditable)
            kv_table.setItem(r, 1, type_item)
            kv_table.setItem(r, 2, QTableWidgetItem(_sv.format_value(value)))
            state_item = QTableWidgetItem("default")
            state_item.setFlags(state_item.flags() & ~Qt.ItemIsEditable)
            kv_table.setItem(r, 3, state_item)
            self._kv_loading = False
            kv_table.setCurrentCell(r, 0)
            _write_back_kv()

        def _remove_selected():
            row = kv_table.currentRow()
            if row >= 0:
                kv_table.removeRow(row)
                _write_back_kv()

        add_btn.clicked.connect(lambda _checked=False: _add_pair())
        rem_btn.clicked.connect(_remove_selected)
        btn_row.addWidget(add_btn)
        btn_row.addWidget(rem_btn)
        btn_row.addStretch()
        layout.addLayout(btn_row)

        # Preset keys a plugin knows this store uses (API 1.5.0).
        suggestions = _kv_suggestions(thing)
        if suggestions:
            preset_row = QHBoxLayout()
            preset_row.setSpacing(4)
            preset_row.addWidget(QLabel("Preset key:"))
            preset_combo = ClickableComboBox()
            for label, key, default, tooltip in suggestions:
                preset_combo.addItem(label, (key, default))
                if tooltip:
                    preset_combo.setItemData(preset_combo.count() - 1, tooltip,
                                             Qt.ToolTipRole)
            preset_row.addWidget(preset_combo, 1)
            preset_btn = QPushButton("Insert")
            preset_btn.setToolTip("Add the chosen key with its default value")
            preset_btn.setStyleSheet(add_btn.styleSheet())

            def _insert_preset(_checked=False):
                data = preset_combo.currentData()
                if data:
                    _add_pair(data[0], data[1])

            preset_btn.clicked.connect(_insert_preset)
            preset_row.addWidget(preset_btn)
            layout.addLayout(preset_row)
            self._widgets['kv_preset_combo'] = preset_combo
            self._widgets['kv_preset_button'] = preset_btn

        self._kv_count_lbl = QLabel("")
        self._kv_count_lbl.setStyleSheet("QLabel { color: #888; font-size: 10px; }")
        layout.addWidget(self._kv_count_lbl)
        self._update_kv_count(initial_data, int(cap))

        tab_layout.addWidget(group)
        self._widgets['keyvalue_group'] = group

    def _update_kv_count(self, data, cap):
        """Update the '<n> / <cap> designer keys' hint under the state table."""
        lbl = getattr(self, '_kv_count_lbl', None)
        if lbl is not None:
            lbl.setText(f"<i>{len(data)} / {cap} designer keys</i>")

    def _refresh_keyvalue_group(self, thing):
        """Refresh the state display by rebuilding the property editor."""
        self.set_object(thing, force=True)

    def _build_monster_groups(self, tab_layout, thing):
        for k, v in (('sight', 512), ('triggered', False), ('wake_on_sight', True),
                     ('can_hear', False), ('dead', False), ('non_hostile', False),
                     ('portal_aware', False)):
            thing.properties.setdefault(k, v)

        # AI group
        ai_group = QGroupBox("AI")
        _Style.apply(ai_group, _Style.group_box("#F08000"))
        aform = QFormLayout(ai_group)
        aform.setSpacing(6)
        aform.setContentsMargins(8, 8, 8, 8)

        sight_spin = _make_spin(thing.properties.get('sight', 512), 0, 9999, suffix=" u")
        sight_spin.setToolTip(
            "Hearing range: how far away this monster hears gunfire and other\n"
            "noise (further while it is alerted). Sight is a fixed 1024 units.")
        sight_btn = QToolButton()
        sight_btn.setIcon(load_icon("assets/ui/controls/eye.svg"))
        sight_btn.setCheckable(True)
        sight_btn.setChecked(getattr(self.editor, '_sight_preview_thing', None) is thing)
        sight_btn.setStyleSheet("""
            QToolButton { background-color: #425f5d; color: white; border-radius: 0px; padding: 3px 8px; font-size: 14px; border: 1px solid #555; }
            QToolButton:checked { background-color: #F08000; border-color: #F08000; }
            QToolButton:hover { background-color: #5a7a82; }
        """)
        aform.addRow("Hearing range:", _hbox(sight_spin, sight_btn, stretch=False))

        def _on_sight(v):
            thing.properties['sight'] = v
            if getattr(self.editor, '_sight_preview_thing', None) is thing:
                self._repaint_viewport()

        def _on_preview(checked):
            self.editor._sight_preview_thing = thing if checked else None
            self._repaint_viewport()

        sight_spin.valueChanged.connect(_on_sight)
        sight_btn.toggled.connect(_on_preview)

        hear_cb = _make_checkbox("Can hear gunfire", thing.properties.get('can_hear', False),
                                 lambda c: self.update_object_prop('can_hear', c), _Style.CHECKBOX)
        aform.addRow("", hear_cb)

        # Team
        thing.properties.setdefault('team', '')
        team_combo = ClickableComboBox()
        team_combo.setEditable(True)
        team_combo.addItems(['(none)', '1', '2', '3', 'player'])
        cur = str(thing.properties.get('team', ''))
        if cur:
            idx = team_combo.findText(cur)
            if idx >= 0:
                team_combo.setCurrentIndex(idx)
            else:
                team_combo.addItem(cur)
                team_combo.setCurrentIndex(team_combo.count() - 1)
        team_combo.setToolTip("Monsters on DIFFERENT teams are enemies")
        team_combo.currentTextChanged.connect(
            lambda t: thing.properties.update({'team': '' if t.strip() == '(none)' else t.strip()}))
        aform.addRow("Team:", team_combo)

        # Projectile sprite (flying only)
        proj_lbl = QLabel("Projectile Sprite:")
        proj_widget = QWidget()
        proj_h = QHBoxLayout(proj_widget)
        proj_h.setContentsMargins(0, 0, 0, 0)
        proj_path = QLineEdit()
        proj_path.setReadOnly(True)
        proj_path.setPlaceholderText("Default: assets/sprites/projectile.png")
        cur_proj = thing.properties.get('projectile_sprite', '')
        if cur_proj:
            proj_path.setText(cur_proj)

        def pick_proj():
            start = os.path.join(os.getcwd(), 'assets', 'sprites', 'monsters')
            os.makedirs(start, exist_ok=True)
            fp, _ = get_open_asset_file(self, "Select Projectile Sprite", start,
                                                "Image Files (*.png *.jpg *.jpeg *.bmp *.tga)")
            if fp:
                rel = os.path.relpath(fp, os.getcwd()).replace('\\', '/')
                thing.properties['projectile_sprite'] = rel
                proj_path.setText(rel)
                self.editor.mark_as_modified()

        def clear_proj():
            thing.properties.pop('projectile_sprite', None)
            proj_path.setText('')
            self.editor.mark_as_modified()

        proj_btn = QPushButton("...")
        proj_btn.setFixedWidth(30)
        proj_btn.clicked.connect(pick_proj)
        proj_clear = QPushButton("✕")
        proj_clear.setFixedWidth(30)
        proj_clear.setToolTip("Clear custom projectile sprite")
        proj_clear.clicked.connect(clear_proj)
        proj_h.addWidget(proj_path)
        proj_h.addWidget(proj_btn)
        proj_h.addWidget(proj_clear)
        aform.addRow(proj_lbl, proj_widget)
        self._widgets['projectile_sprite_label'] = proj_lbl
        self._widgets['projectile_sprite_path'] = proj_path

        is_flying = thing.properties.get('monster_type', 'human') == 'flying'
        proj_lbl.setVisible(is_flying)
        proj_widget.setVisible(is_flying)

        # Patrol
        thing.properties.setdefault('patrol', False)
        thing.properties.setdefault('patrol_target', '')
        thing.properties.setdefault('patrol_mode', 'loop')

        patrol_cb = _make_checkbox("Patrol", thing.properties.get('patrol', False), None, _Style.CHECKBOX)
        patrol_cb.setToolTip("Monster walks toward selected PathNode when player is not in sight")
        aform.addRow("", patrol_cb)

        patrol_combo = ClickableComboBox()
        patrol_combo.addItem("(none)")
        mtype = str(thing.properties.get('monster_type', 'human')).lower()
        for t in self.editor.state.things:
            if isinstance(t, PathNode):
                n = t.properties.get('name', '') or ''
                if n and t.accepts_monster_type(mtype):
                    patrol_combo.addItem(n)
                elif n:
                    patrol_combo.addItem(f"{n}  (wants {t.get_affects_type()})")
                    item = patrol_combo.model().item(patrol_combo.count() - 1)
                    if item is not None:
                        item.setFlags(item.flags() & ~Qt.ItemIsEnabled)

        cur_patrol = thing.properties.get('patrol_target', '') or ''
        if cur_patrol:
            idx = patrol_combo.findText(cur_patrol)
            if idx >= 0:
                patrol_combo.setCurrentIndex(idx)
            else:
                patrol_combo.addItem(cur_patrol + "  (missing)")
                patrol_combo.setCurrentIndex(patrol_combo.count() - 1)

        patrol_lbl = QLabel("Target Node:")
        is_patrolling = bool(thing.properties.get('patrol', False))
        patrol_lbl.setVisible(is_patrolling)
        patrol_combo.setVisible(is_patrolling)

        def _on_patrol(checked):
            thing.properties['patrol'] = bool(checked)
            patrol_lbl.setVisible(checked)
            patrol_combo.setVisible(checked)
            if not checked:
                thing.properties['patrol_target'] = ''
                patrol_combo.setCurrentIndex(0)
            self.editor.mark_as_modified()

        def _on_patrol_target(text):
            clean = (text or '').replace("  (missing)", "")
            if "  (wants " in clean:
                clean = clean.split("  (wants ")[0]
            thing.properties['patrol_target'] = '' if clean == '(none)' else clean
            self.editor.mark_as_modified()

        patrol_cb.toggled.connect(_on_patrol)
        patrol_combo.currentTextChanged.connect(_on_patrol_target)

        mode_combo = _make_combo(['loop', 'ping_pong', 'once'],
                                 str(thing.properties.get('patrol_mode', 'loop')).lower(),
                                 lambda t: thing.properties.update({'patrol_mode': t}))
        mode_lbl = QLabel("Patrol Mode:")
        mode_lbl.setVisible(is_patrolling)
        mode_combo.setVisible(is_patrolling)

        def _on_mode(text):
            thing.properties['patrol_mode'] = text
            self.editor.mark_as_modified()

        mode_combo.currentTextChanged.connect(_on_mode)

        # Rebind patrol toggle to also show mode
        patrol_cb.toggled.disconnect()
        patrol_cb.toggled.connect(lambda c: (_on_patrol(c), mode_lbl.setVisible(c), mode_combo.setVisible(c)))

        aform.addRow(patrol_lbl, patrol_combo)
        aform.addRow(mode_lbl, mode_combo)

        tab_layout.addWidget(ai_group)

        # Flags
        flags_group = QGroupBox("Behaviour Flags")
        _Style.apply(flags_group, _Style.group_box("#F08000"))
        flay = QVBoxLayout(flags_group)
        flay.setSpacing(6)
        for prop_key, label_text, tooltip in (
            ('triggered', 'Trigger', 'Monster starts dormant — must be woken via I/O'),
            ('wake_on_sight', 'Wake when sees player', 'Auto-wakes when player enters sight range'),
            ('dead', 'Dead', 'Placed in dead/inactive state at level start'),
            ('non_hostile', 'Non-hostile',
             'Never chases or attacks the player: it patrols and\n'
             'investigates noises, as monsters do under notarget'),
            ('portal_aware', 'Portal awareness', 'Follows path nodes it sees through portals'),
        ):
            cb = _make_checkbox(label_text, thing.properties.get(prop_key, False),
                                lambda c, k=prop_key: self.update_object_prop(k, c), _Style.CHECKBOX)
            cb.setToolTip(tooltip)
            flay.addWidget(cb)
            self._widgets[f'monster_flag_{prop_key}'] = cb

        tab_layout.addWidget(flags_group)

        # Customise button
        cust_btn = QPushButton("Customise Sprites…")
        cust_btn.setIcon(load_icon("assets/ui/controls/palette.svg"))
        cust_btn.setFixedWidth(350)
        cust_btn.setToolTip("Assign custom idle / shoot / dead PNGs and billboard size")
        cust_btn.setStyleSheet("""
            QPushButton { background-color: #3c3f41; border: 1px solid #F08000; color: #F08000; padding: 6px; font-weight: bold; margin-top: 4px; }
            QPushButton:hover { background-color: #4b4d4d; }
            QPushButton:pressed { background-color: #2b2b2b; }
        """)

        def _open_customise():
            from editor.monster_customise_dialog import MonsterCustomiseDialog
            dlg = MonsterCustomiseDialog(thing, self)
            if dlg.exec_() == MonsterCustomiseDialog.Accepted:
                self.set_object(thing, force=True)
                try:
                    self.editor.view_3d.update()
                except Exception:
                    pass
                for attr in ('view_top', 'view_front', 'view_side', 'view_2d'):
                    widget = getattr(self.editor, attr, None)
                    if widget is not None:
                        try:
                            widget.update()
                        except Exception:
                            pass

        cust_btn.clicked.connect(_open_customise)
        tab_layout.addLayout(_hbox(cust_btn, stretch=False))

    # ────────────────────────────
    # Shared small helpers
    # ────────────────────────────
    def _pathnode_combo(self, current_value):
        combo = ClickableComboBox()
        combo.setEditable(True)
        combo.addItem("(none)")
        for t in self.editor.state.things:
            if isinstance(t, PathNode):
                n = t.properties.get('name', '')
                if n:
                    combo.addItem(n)
        if current_value:
            idx = combo.findText(current_value)
            if idx >= 0:
                combo.setCurrentIndex(idx)
            else:
                combo.setEditText(current_value)
        return combo

    def _vec3_row(self, values, callback, indent=0):
        w = QWidget()
        h = QHBoxLayout(w)
        h.setContentsMargins(indent, 0, 0, 4)
        h.setSpacing(4)
        inputs = []
        for i, v in enumerate(values):
            lbl = QLabel(("X:", "Y:", "Z:")[i])
            inp = QLineEdit(str(v))
            inp.setFixedWidth(50)
            h.addWidget(lbl)
            h.addWidget(inp)
            inputs.append(inp)

        def _update():
            try:
                callback([float(inp.text()) for inp in inputs])
            except ValueError:
                pass

        for inp in inputs:
            inp.editingFinished.connect(_update)
        h.addStretch()
        return w, inputs

    def _color_button(self, color_rgb, callback, size=(100, 28)):
        btn = QPushButton()
        btn.setFixedSize(*size)
        self._update_color_button(btn, color_rgb)
        btn.clicked.connect(callback)
        return btn

    def _update_color_button(self, btn, color_rgb):
        if isinstance(color_rgb, (list, tuple)) and len(color_rgb) >= 3:
            if any(c > 1.0 for c in color_rgb):
                r, g, b = int(color_rgb[0]), int(color_rgb[1]), int(color_rgb[2])
            else:
                r, g, b = int(color_rgb[0] * 255), int(color_rgb[1] * 255), int(color_rgb[2] * 255)
            btn.setStyleSheet(f"background-color: rgb({r}, {g}, {b}); border: 2px solid #555; border-radius: 0px;")

    def _preview_button(self, text, callback):
        btn = QPushButton(text)
        btn.setCheckable(True)
        btn.setStyleSheet("""
            QPushButton { background-color: #425F5D; color: white; border-radius: 0px; padding: 8px; font-weight: bold; }
            QPushButton:checked { background-color: #0056b3; }
            QPushButton:hover { background-color: #5a7a82; }
        """)
        btn.toggled.connect(callback)
        return btn

    def _pick_color(self, prop_name, button, default_color):
        if self.current_object is None:
            return
        current = self.current_object.get(prop_name, default_color)
        if any(c > 1.0 for c in current):
            qc = QColor(int(current[0]), int(current[1]), int(current[2]))
        else:
            qc = QColor(int(current[0] * 255), int(current[1] * 255), int(current[2] * 255))
        color = QColorDialog.getColor(qc, self, f"Choose {prop_name.replace('_', ' ').title()}")
        if color.isValid():
            new_color = [color.redF(), color.greenF(), color.blueF()]
            # Through the shared path, so a multi-selection takes it too.
            self.update_object_prop(prop_name, new_color)
            self._update_color_button(button, new_color)
            self.editor.update_all_ui()

    def _pick_brush_colour(self, button):
        """Pick the brush's one colour (MainWindow.set_brush_colour): its
        Brush Colour, its Glow Color and the Asset Browser's Tint alike."""
        brush = self.current_object
        if not isinstance(brush, dict):
            return
        current = self.editor.brush_colour(brush)
        color = QColorDialog.getColor(
            QColor(int(current[0] * 255), int(current[1] * 255), int(current[2] * 255)),
            self, "Choose Brush Colour")
        if color.isValid():
            rgb = [color.redF(), color.greenF(), color.blueF()]
            self.editor.save_state()
            self._update_color_button(button, rgb)
            # Every selected brush takes it (a group recoloured at once).
            selected = getattr(self.editor.state, 'selected_objects', None) or ()
            from engine import brush_kinds
            for other in selected:
                if other is not brush and isinstance(other, dict) \
                        and not brush_kinds.refusal(other, 'colour'):
                    other['colour'] = [float(c) for c in rgb]
                    other.pop('tint', None)
                    self.editor.state.mark_world_changed([other])
            self.editor.set_brush_colour(brush, rgb)

    def _reset_brush_colour(self, button):
        if not isinstance(self.current_object, dict):
            return
        default = [0.8, 0.8, 0.8]
        self._update_color_button(button, default)
        self.editor.set_brush_colour(self.current_object, default)

    def _repaint_viewport(self):
        for attr in ('gl_widget', 'viewport', 'canvas', 'render_widget', 'opengl_widget', 'view_3d'):
            widget = getattr(self.editor, attr, None)
            if widget is not None:
                widget.update()
                break
        for attr in ('view_top', 'view_front', 'view_side', 'view_2d'):
            widget = getattr(self.editor, attr, None)
            if widget is not None:
                widget.update()

    # ────────────────────────────
    # Event handlers
    # ────────────────────────────
    def on_shader_changed(self, shader_type):
        if self.current_object is None or self._populating:
            return
        
        # Normalize "none" variants to '<None>'
        if shader_type and shader_type.lower() in ('none', '<none>'):
            shader_type = '<None>'
        
        # A trigger or gravity volume has no shader; a prop_physics is never
        # water or fog (engine.brush_kinds).
        from engine import brush_kinds
        refused = brush_kinds.refusal(self.current_object, 'shader', shader_type)
        if refused:
            combo = self._widgets.get('shader_combo')
            if combo is not None:
                combo.blockSignals(True)
                combo.setCurrentText(self.current_object.get('shader') or '<None>')
                combo.blockSignals(False)
            self.editor.show_toast(refused, is_error=True)
            return

        self.current_object['shader'] = shader_type

        if shader_type == '<None>':
            # Convert back to a solid normal brush: clear all shader/fog state
            self.current_object['is_fog'] = False
            for key in brush_kinds.SHADER_KEYS:
                if key != 'glow_off':
                    self.current_object.pop(key, None)
        elif shader_type != 'Fog':
            self.current_object['is_fog'] = False

        # Initialize shader-specific defaults (existing code)
        if shader_type == 'Glass':
            if 'glass_color' not in self.current_object:
                self.current_object['glass_color'] = [0.9, 0.95, 1.0]
            if 'glass_opacity' not in self.current_object:
                self.current_object['glass_opacity'] = 0.3
            if 'glass_distortion' not in self.current_object:
                self.current_object['glass_distortion'] = 0.5
            if 'glass_refraction' not in self.current_object:
                self.current_object['glass_refraction'] = 1.5
            if 'glass_roughness' not in self.current_object:
                self.current_object['glass_roughness'] = 0.0
            if 'glass_fresnel' not in self.current_object:
                self.current_object['glass_fresnel'] = 0.5
        elif shader_type == 'Glow':
            self.current_object['glow_intensity'] = 10.0
        elif shader_type == 'Water':
            if 'water_opacity' not in self.current_object:
                self.current_object['water_opacity'] = 0.5
            if 'water_reflectivity' not in self.current_object:
                self.current_object['water_reflectivity'] = 0.65
            if 'water_tint' not in self.current_object:
                self.current_object['water_tint'] = [0.0, 0.4, 0.6]
            if 'water_wave_enabled' not in self.current_object:
                self.current_object['water_wave_enabled'] = True
            if 'water_wave_height' not in self.current_object:
                self.current_object['water_wave_height'] = 0.5
            if 'water_wave_spread' not in self.current_object:
                self.current_object['water_wave_spread'] = 1.0
            if 'water_distortion' not in self.current_object:
                self.current_object['water_distortion'] = 0.5
            if 'water_refraction' not in self.current_object:
                self.current_object['water_refraction'] = 1.333
            if 'water_roughness' not in self.current_object:
                self.current_object['water_roughness'] = 0.0
            if 'water_fresnel' not in self.current_object:
                self.current_object['water_fresnel'] = self.current_object.get('water_reflectivity', 0.65)
        elif shader_type == 'Fog':
            self.current_object['is_fog'] = True
            if 'fog_density' not in self.current_object:
                self.current_object['fog_density'] = 2.0
            if 'fog_color' not in self.current_object:
                self.current_object['fog_color'] = [0.5, 0.6, 0.7]

        if shader_type != '<None>':
            # A trigger was refused above: no stray flag is left either.
            self.current_object.pop('is_trigger', None)

        # Shader selection changes dense render classification/material state
        # (fog, water, glass, glow, trigger exclusion). Journal this exact
        # brush so the write-side RenderTable cold row is refreshed immediately.
        self.editor.state.mark_world_changed([self.current_object])

        # Defer refresh to avoid interrupting shader combo's own update cycle
        QTimer.singleShot(0, self._deferred_shader_refresh)

    def _deferred_shader_refresh(self):
        """Refresh property editor and jump to shader tab after shader change."""
        if self.current_object is None:
            return
        self.set_object(self.current_object, force=True)
        if hasattr(self, 'shader_tab_index') and self.shader_tab_index is not None:
            shader = self.current_object.get('shader', '<None>')
            if shader not in ('<None>', None, ''):
                self.tab_widget.setCurrentIndex(self.shader_tab_index)

    def on_trigger_changed(self, is_trigger):
        """Make the brush on the panel a trigger, or no longer one
        (engine.brush_kinds): unticked, its trigger settings go and its faces
        show the textures they had before."""
        from engine import brush_kinds
        brush = self.current_object
        if brush is None or bool(is_trigger) == bool(brush.get('is_trigger')):
            return
        if is_trigger and self._kind_refused('trigger', 'is_trigger_cb'):
            return
        if is_trigger:
            # A trigger is never drawn in play: no shader, colour or tint,
            # and every face the trigger texture.
            brush_kinds.make_trigger(brush)
        else:
            brush_kinds.unmake_trigger(brush)
        if hasattr(self, 'trigger_tab_index'):
            self.tab_widget.setTabVisible(self.trigger_tab_index, is_trigger)
            if is_trigger:
                self.tab_widget.setCurrentIndex(self.trigger_tab_index)
        self._sync_brush_kind_widgets(self.current_object)
        self._update_io_tab_presence()

        # Trigger state changes the render classification and face textures.
        self.editor.state.mark_world_changed([self.current_object])

        self.editor.update_views()
        self.editor.scene_hierarchy.refresh_list()

    def _second_mover_refused(self, key):
        """Refuse to make this brush a mover or a door when its group has
        one already: untick the box and say why."""
        from editor import brush_groups
        brush = self.current_object
        group = brush_groups.group_of(brush)
        if not group or brush_groups.is_mover(brush):
            return False
        others = [b for b in brush_groups.members(self.editor.state.brushes, group)
                  if b is not brush]
        if not any(brush_groups.is_mover(b) for b in others):
            return False
        box = self._widgets.get(key)
        if box is not None:
            box.blockSignals(True)
            box.setChecked(False)
            box.blockSignals(False)
        self.editor.show_toast(brush_groups.MAX_MOVERS_MESSAGE, is_error=True)
        return True

    def _kind_refused(self, kind, key):
        """Refuse to make the brush on the panel *kind* when a kind it is
        excludes it (engine.brush_kinds): untick the box and say why."""
        from engine import brush_kinds
        refused = brush_kinds.refusal(self.current_object, kind)
        if not refused:
            return False
        box = self._widgets.get(key)
        if box is not None:
            box.blockSignals(True)
            box.setChecked(False)
            box.blockSignals(False)
        self.editor.show_toast(refused, is_error=True)
        return True

    def _physics_refused(self, key):
        """Refuse to make a prop_physics (or gravity volume) brush a mover
        or door: untick the box and say why."""
        return self._kind_refused('mover', key)

    def _sync_brush_kind_widgets(self, brush, tabs=True):
        """Grey out the Brush Type controls a brush's kind excludes
        (engine.brush_kinds): a gravity volume's shader and behaviours, a
        trigger's shader, and every behaviour brush_kinds.refusal rules out
        beside the ones ticked (Light volume beside any other). A ticked box stays usable, so a
        kind can be undone."""
        if not isinstance(brush, dict):
            return
        from engine import brush_kinds
        volume = brush_kinds.is_gravity_volume(brush)
        # A clip or nodraw brush, like a trigger, has no shader or colour.
        trigger = bool(brush.get('is_trigger')) or brush_kinds.is_clip(brush)
        light_box = self._widgets.get('is_light_volume_cb')
        light = light_box is not None and light_box.isChecked()
        # A box is usable when it is ticked (so the kind can be undone) or
        # when brush_kinds would let the brush become that kind.
        for key, kind in (('is_trigger', 'trigger'), ('is_mover', 'mover'),
                          ('is_door', 'mover'), ('is_physics', 'physics'),
                          ('is_gravity_volume', 'gravity')):
            box = self._widgets.get(f'{key}_cb')
            if box is not None:
                box.setEnabled(bool(brush.get(key))
                               or not (light or brush_kinds.refusal(brush, kind)))
        if light_box is not None:
            light_box.setEnabled(light or not brush_kinds.refusal(brush, 'light_volume'))
        combo = self._widgets.get('shader_combo')
        if combo is not None:
            combo.setEnabled(not (volume or trigger))
        widget = getattr(self, 'tab_widget', None) if tabs else None
        if widget is None:
            return
        appearance = getattr(self, 'appearance_tab_index', None)
        if appearance is not None:
            widget.setTabVisible(appearance, not (volume or trigger))
        shader_tab = getattr(self, 'shader_tab_index', None)
        if shader_tab is not None and (volume or trigger):
            widget.setTabVisible(shader_tab, False)

    def on_light_volume_changed(self, is_light_volume):
        """Replace the brush on the panel with a LightVolume filling its box
        (the 2D view's Convert To > Light Volume), as one undo step. Refused
        while the brush is any other behaviour, or locked."""
        brush = self.current_object
        box = self._widgets.get('is_light_volume_cb')

        def untick():
            if box is not None:
                box.blockSignals(True)
                box.setChecked(False)
                box.blockSignals(False)

        if not is_light_volume or not isinstance(brush, dict):
            return
        if self._kind_refused('light_volume', 'is_light_volume_cb'):
            return
        self._sync_brush_kind_widgets(brush)
        view = getattr(self.editor, 'view_top', None)
        volume = (view.create_light_volume_from_brush(brush)
                  if view is not None else None)
        # The brush is gone (its page with it) or was refused: either way the
        # box is not a state a brush keeps.
        untick()
        if volume is None:
            self._sync_brush_kind_widgets(brush)
            return
        self.editor.update_views()

    def on_gravity_volume_changed(self, is_volume):
        """Make the brush on the panel a gravity volume, or a plain brush
        again (engine.gravity_volumes), as one undo step."""
        from engine import brush_kinds
        brush = self.current_object
        if brush is None or bool(is_volume) == brush_kinds.is_gravity_volume(brush):
            return
        if brush.get('lock'):
            # Either way: unmaking a locked volume would drop its settings.
            box = self._widgets.get('is_gravity_volume_cb')
            if box is not None:
                box.blockSignals(True)
                box.setChecked(brush_kinds.is_gravity_volume(brush))
                box.blockSignals(False)
            self.editor.show_toast("Cannot convert a locked brush", is_error=True)
            return
        if is_volume and self._kind_refused('gravity', 'is_gravity_volume_cb'):
            return
        if not self._populating:
            self._checkpoint_shared_edit('is_gravity_volume', [brush])
        if is_volume:
            brush_kinds.make_gravity_volume(brush)
            # Unmaking dropped the settings: a Gravity tab built before shows
            # the old values, not the defaults the volume now has.
            self._sync_gravity_widgets(brush)
        else:
            brush_kinds.unmake_gravity_volume(brush)
        self.editor.state.mark_world_changed([brush])
        if getattr(self, 'gravity_tab_index', None) is not None:
            self.tab_widget.setTabVisible(self.gravity_tab_index, bool(is_volume))
            if is_volume:
                self.tab_widget.setCurrentIndex(self.gravity_tab_index)
        self._sync_brush_kind_widgets(brush)
        self._update_io_tab_presence()
        self.editor.update_views()
        self.editor.scene_hierarchy.refresh_list()

    def on_physics_changed(self, is_physics):
        """Make the brush on the panel a prop_physics, or a plain brush again
        (:mod:`engine.physics.brush_body`), as one undo step."""
        from engine.physics import brush_body
        brush = self.current_object
        if brush is None or is_physics == brush_body.is_physics_brush(brush):
            return
        if is_physics and self._kind_refused('physics', 'is_physics_cb'):
            return
        if not self._populating:
            self._checkpoint_shared_edit('is_physics', [brush])
        if is_physics:
            brush_body.make(brush)
        else:
            brush_body.unmake(brush)
        self.editor.state.mark_world_changed([brush])
        if hasattr(self, 'physics_tab_index'):
            self.tab_widget.setTabVisible(self.physics_tab_index, is_physics)
            if is_physics:
                self.tab_widget.setCurrentIndex(self.physics_tab_index)
        self._sync_brush_kind_widgets(brush)
        self.editor.update_views()
        self.editor.scene_hierarchy.refresh_list()

    def _create_physics_tab(self, brush):
        """A prop_physics brush's settings: the prop_physics' own, its mass
        going with its size (:mod:`engine.physics.brush_body`)."""
        from engine.physics import brush_body
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        form = QFormLayout()
        form.setSpacing(4)

        def setting(key):
            return brush_body.setting(brush, key)

        def spin(key, lo, hi, decimals, step, tip):
            box = QDoubleSpinBox()
            box.setRange(lo, hi)
            box.setDecimals(decimals)
            box.setSingleStep(step)
            box.setValue(min(hi, max(lo, float(setting(key)))))
            box.setToolTip(tip)
            box.valueChanged.connect(lambda value: self.update_object_prop(key, float(value)))
            self._widgets[f'{key}_spin'] = box
            return box

        def check(key, label, tip):
            box = _make_checkbox(label, bool(setting(key)),
                                 lambda checked: self.update_object_prop(key, bool(checked)),
                                 _Style.CHECKBOX)
            box.setToolTip(tip)
            self._widgets[f'{key}_cb'] = box
            return box

        mass_spin = _kg_spin(brush_body.MIN_MASS, brush_body.mass(brush))
        mass_spin.setToolTip(
            "What the brush weighs, in kilograms. It goes with the brush's size: "
            "resize the brush and its mass follows (a 64-unit cube weighs "
            f"{_kg_text(brush_body.UNIT_MASS)}). Setting it here makes the brush that much denser "
            "or lighter, and it goes on following its size. From "
            f"{_kg_text(HEAVY_MASS)} the player cannot push it: it pushes the "
            "player, and crushes one it pins.")

        def on_mass(kg):
            if not self._populating:
                self._checkpoint_shared_edit('physics_density', [brush])
            brush_body.set_mass(brush, float(kg))
            self.editor.state.mark_world_changed([brush])
            density = self._widgets.get('physics_density_spin')
            if density is not None:
                blocked = density.blockSignals(True)
                density.setValue(float(brush['physics_density']))
                density.blockSignals(blocked)

        mass_spin.valueChanged.connect(on_mass)
        form.addRow("Mass:", mass_spin)
        self._widgets['physics_mass_spin'] = mass_spin

        density = spin('physics_density', 0.0, 10000.0, 3, 0.1,
                       "How heavy for its size: 1 is the standard (a 64-unit cube "
                       f"weighs {_kg_text(brush_body.UNIT_MASS)}). The mass above is this times "
                       "the brush's volume.")

        def on_density(value):
            mass = self._widgets.get('physics_mass_spin')
            if mass is not None:
                blocked = mass.blockSignals(True)
                mass.setValue(brush_body.mass(brush))
                mass.blockSignals(blocked)

        density.valueChanged.connect(on_density)
        form.addRow("Density:", density)

        shape_labels = {'mesh': 'Mesh', 'aabb': 'AABB'}
        shape_combo = _make_combo(
            list(shape_labels.values()),
            shape_labels.get(str(setting('physics_collision')).lower(), 'Mesh'),
            None,
            tooltip=("Mesh: the brush's own shape, clipped faces and all (an "
                     "unclipped brush is its box either way).\n"
                     "AABB: the box around the brush."))
        reverse = {label: value for value, label in shape_labels.items()}
        shape_combo.currentTextChanged.connect(
            lambda label: self.update_object_prop('physics_collision', reverse.get(label, 'mesh')))
        form.addRow("Collision Shape:", shape_combo)
        self._widgets['physics_collision_combo'] = shape_combo

        form.addRow("", check('physics_solid', "Solid",
                              "Collide with it: the player and other bodies cannot pass through."))
        form.addRow("", check('physics_gravity', "Gravity", "World gravity pulls it down."))
        form.addRow("Friction:", spin('physics_friction', 0.0, 1.0, 2, 0.05,
                                      "0 slides freely, 1 grips hard."))
        form.addRow("Bounciness:", spin('physics_bounciness', 0.0, 1.0, 2, 0.05,
                                        "Share of its speed it keeps when it hits something. "
                                        "Mass takes it away: from mass 10 it does not bounce."))
        form.addRow("Linear Damping:", spin('physics_linear_damping', 0.0, 100.0, 3, 0.01,
                                            "How fast its speed dies away."))
        form.addRow("Angular Damping:", spin('physics_angular_damping', 0.0, 100.0, 3, 0.01,
                                             "How fast its spin dies away."))
        form.addRow("", check('physics_rolls', "Rolls like a ball",
                              "Collides and rolls as the ball inside its box."))
        form.addRow("", check('physics_topples', "Falls over like a barrel",
                              "Knocked hard enough it goes over and lies on its side."))
        layout.addLayout(form)
        layout.addStretch()
        return w

    @staticmethod
    def _gravity_tab_values(brush):
        """What the Gravity tab's controls show for *brush*: the direction's
        label, the clamped numbers and the switches (a missing setting is
        its default)."""
        from engine import gravity_volumes as gv

        def setting(key):
            value = brush.get(key)
            return gv.DEFAULTS[key] if value is None else value

        def on(value):
            # Hand-edited maps may hold "false" or "0".
            if isinstance(value, str):
                return value.strip().lower() not in ('false', '0', 'no', 'off', '')
            return bool(value)

        def number(key, default):
            try:
                value = float(setting(key))
            except (TypeError, ValueError):
                return default
            return value if value == value else default

        down = gv.parse_direction(setting('gravity_direction')) or gv.DEFAULT_DOWN
        values = {
            'gravity_direction': gv.direction_name(down).capitalize(),
            'gravity_strength': min(gv.MAX_STRENGTH,
                                    max(0.0, number('gravity_strength', 1.0))),
            'gravity_blend_time': min(gv.MAX_BLEND_TIME,
                                      max(0.0, number('gravity_blend_time', 0.5))),
        }
        for key in ('gravity_enabled', 'gravity_reorient', 'gravity_affects_player',
                    'gravity_affects_monsters', 'gravity_affects_physics'):
            values[key] = on(setting(key))
        return values

    def _sync_gravity_widgets(self, brush):
        """Set a built Gravity tab's controls to *brush*'s settings, writing
        nothing back."""
        widgets = self._widgets
        if widgets.get('gravity_direction_combo') is None:
            return                                  # not built yet: built from the brush
        values = self._gravity_tab_values(brush)
        for key, value in values.items():
            for suffix, setter in (('_combo', 'setCurrentText'), ('_spin', 'setValue'),
                                   ('_cb', 'setChecked')):
                widget = widgets.get(key + suffix)
                if widget is None:
                    continue
                try:
                    widget.blockSignals(True)
                    getattr(widget, setter)(value)
                    widget.blockSignals(False)
                except RuntimeError:                # its C++ side is gone
                    pass

    def _create_gravity_tab(self, brush):
        """A gravity volume's settings (:mod:`engine.gravity_volumes`): which
        way gravity pulls inside it, how hard, whether it is on, how long a
        change takes, and whether the player turns to stand on the new floor.
        I/O changes them in play (Enable, SetGravity, SetStrength ...)."""
        from engine import gravity_volumes as gv
        w = QWidget()
        layout = QVBoxLayout(w)
        layout.setContentsMargins(8, 8, 8, 8)
        form = QFormLayout()
        form.setSpacing(4)
        values = self._gravity_tab_values(brush)

        labels = [name.capitalize() for name in gv.DIRECTION_NAMES]
        direction_combo = _make_combo(
            labels, values['gravity_direction'], None,
            tooltip=("The way things fall inside the volume. Down is the "
                     "world's own; Up stands the player on the ceiling; North, "
                     "South, East and West make that wall the floor."))
        direction_combo.currentTextChanged.connect(
            lambda label: self.update_object_prop('gravity_direction', label.lower()))
        form.addRow("Direction:", direction_combo)
        self._widgets['gravity_direction_combo'] = direction_combo

        strength = QDoubleSpinBox()
        strength.setRange(0.0, gv.MAX_STRENGTH)
        strength.setDecimals(2)
        strength.setSingleStep(0.1)
        strength.setSpecialValueText("0 (zero-g)")
        strength.setValue(values['gravity_strength'])
        strength.setToolTip(
            "How hard gravity pulls inside the volume, as a share of the "
            "world's: 1 is normal, 0.5 half, 0 is zero-g (everything floats, "
            "inside the volume only).")
        strength.valueChanged.connect(
            lambda value: self.update_object_prop('gravity_strength', float(value)))
        form.addRow("Strength:", strength)
        self._widgets['gravity_strength_spin'] = strength

        enabled = _make_checkbox(
            "Enabled", values['gravity_enabled'],
            lambda checked: self.update_object_prop('gravity_enabled', bool(checked)),
            _Style.CHECKBOX)
        enabled.setToolTip("Off, the volume does nothing until its Enable "
                           "(or Toggle) input turns it on.")
        form.addRow("", enabled)
        self._widgets['gravity_enabled_cb'] = enabled

        blend = QDoubleSpinBox()
        blend.setRange(0.0, gv.MAX_BLEND_TIME)
        blend.setDecimals(2)
        blend.setSingleStep(0.1)
        blend.setSuffix(" s")
        blend.setValue(values['gravity_blend_time'])
        blend.setToolTip("Seconds a change of direction or strength takes to "
                         "come in (and the player's turn to the new floor). "
                         "0 is at once.")
        blend.valueChanged.connect(
            lambda value: self.update_object_prop('gravity_blend_time', float(value)))
        form.addRow("Blend Time:", blend)
        self._widgets['gravity_blend_time_spin'] = blend

        reorient = _make_checkbox(
            "Turn the player to the new floor",
            values['gravity_reorient'],
            lambda checked: self.update_object_prop('gravity_reorient', bool(checked)),
            _Style.CHECKBOX)
        reorient.setToolTip("On, the player's view rolls so the way gravity "
                            "pulls is their down. Off, they fall that way "
                            "but keep the world's up.")
        form.addRow("", reorient)
        self._widgets['gravity_reorient_cb'] = reorient

        # Which movers it pulls: a volume can be for physics bodies only
        # (the player and monsters walk through it as through air).
        affects = QWidget()
        row = QHBoxLayout(affects)
        row.setContentsMargins(0, 0, 0, 0)
        for key, label, tip in (
                ('gravity_affects_player', "Player",
                 "The player falls (and turns) the volume's way."),
                ('gravity_affects_monsters', "Monsters",
                 "Monsters fall the volume's way."),
                ('gravity_affects_physics', "Physics",
                 "Physics props and physics brushes fall the volume's way.")):
            box = _make_checkbox(
                label, values[key],
                lambda checked, k=key: self.update_object_prop(k, bool(checked)),
                _Style.CHECKBOX)
            box.setToolTip(tip + " Off, it passes through as if the volume were not there.")
            row.addWidget(box)
            self._widgets[key + '_cb'] = box
        row.addStretch(1)
        form.addRow("Affects:", affects)

        layout.addLayout(form)
        # The volume's inputs are listed on its I/O tab, not repeated here.
        layout.addStretch()
        return w

    def on_mover_changed(self, is_mover):
        """Make the brush on the panel a mover (no longer a door), or no
        longer a mover: its mover settings go (engine.brush_kinds)."""
        from engine import brush_kinds
        brush = self.current_object
        if brush is None or bool(is_mover) == bool(brush.get('is_mover')):
            return
        if is_mover and self._physics_refused('is_mover_cb'):
            return
        if is_mover and self._second_mover_refused('is_mover_cb'):
            return
        if is_mover and self.current_object.get('is_door', False):
            brush_kinds.unmake_door(self.current_object)
            door_cb = self._widgets.get('is_door_cb')
            if door_cb:
                door_cb.blockSignals(True)
                door_cb.setChecked(False)
                door_cb.blockSignals(False)
            if hasattr(self, 'door_tab_index'):
                self.tab_widget.setTabVisible(self.door_tab_index, False)
        if is_mover:
            self.current_object['is_mover'] = True
            self.current_object.setdefault('speed', 64.0)
            self.current_object.setdefault('distance', 128.0)
            self.current_object.setdefault('direction', [0, 1, 0])
        else:
            brush_kinds.unmake_mover(self.current_object)
        self.editor.state.mark_world_changed([self.current_object])
        if hasattr(self, 'mover_tab_index'):
            self.tab_widget.setTabVisible(self.mover_tab_index, is_mover)
            if is_mover:
                self.tab_widget.setCurrentIndex(self.mover_tab_index)
        self._sync_brush_kind_widgets(self.current_object)
        self._update_io_tab_presence()
        self.editor.update_views()
        self.editor.scene_hierarchy.refresh_list()

    def on_door_changed(self, is_door):
        """Make the brush on the panel a door (no longer a mover), or no
        longer a door: its door settings go (engine.brush_kinds)."""
        from engine import brush_kinds
        brush = self.current_object
        if brush is None or bool(is_door) == bool(brush.get('is_door')):
            return
        if is_door and self._physics_refused('is_door_cb'):
            return
        if is_door and self._second_mover_refused('is_door_cb'):
            return
        if is_door and self.current_object.get('is_mover', False):
            brush_kinds.unmake_mover(self.current_object)
            mover_cb = self._widgets.get('is_mover_cb')
            if mover_cb:
                mover_cb.blockSignals(True)
                mover_cb.setChecked(False)
                mover_cb.blockSignals(False)
            if hasattr(self, 'mover_tab_index'):
                self.tab_widget.setTabVisible(self.mover_tab_index, False)
        if is_door:
            self.current_object['is_door'] = True
            self.current_object.setdefault('door_direction', 'up')
            self.current_object.setdefault('door_distance', 128.0)
            self.current_object.setdefault('door_lip', 8.0)
            self.current_object.setdefault('door_speed', 64.0)
        else:
            brush_kinds.unmake_door(self.current_object)
        self.editor.state.mark_world_changed([self.current_object])
        if hasattr(self, 'door_tab_index'):
            self.tab_widget.setTabVisible(self.door_tab_index, is_door)
            if is_door:
                self.tab_widget.setCurrentIndex(self.door_tab_index)
        self._sync_brush_kind_widgets(self.current_object)
        self._update_io_tab_presence()
        self.editor.update_views()
        self.editor.scene_hierarchy.refresh_list()

    def on_hurt_changed(self, is_hurt):
        if self.current_object is None:
            return
        self.current_object['hurt'] = is_hurt
        if is_hurt and 'hurt_amount' not in self.current_object:
            self.current_object['hurt_amount'] = 10
        if 'damage_spin' in self._widgets:
            self._widgets['damage_spin'].setEnabled(is_hurt)
        self.editor.update_all_ui()

    def on_door_needs_key_changed(self, needs_key):
        if self.current_object is None:
            return
        self.current_object['door_needs_key'] = needs_key
        if needs_key and not self.current_object.get('door_key_name'):
            self.current_object['door_key_name'] = Prop.DEFAULT_KEY_NAME
        for k in ('door_key_input', 'door_key_label'):
            if k in self._widgets:
                self._widgets[k].setVisible(needs_key)
        self._update_door_key_link(self.current_object)
        self.editor.update_all_ui()

    def _update_door_key_link(self, brush):
        link_lbl = self._widgets.get('door_key_link_label')
        sel_btn = self._widgets.get('door_key_select_btn')
        if not link_lbl:
            return
        if not brush or not brush.get('door_needs_key', False):
            link_lbl.setText("")
            link_lbl.setVisible(False)
            if sel_btn:
                sel_btn.setVisible(False)
            return

        collect_key_name = brush.get('door_key_name', '')
        if not collect_key_name:
            link_lbl.setText("Warning: No key name set")
            link_lbl.setStyleSheet("QLabel { color: #FF8800; padding: 4px; }")
            link_lbl.setVisible(True)
            if sel_btn:
                sel_btn.setVisible(False)
            return

        self._linked_key_collect = None
        for thing in self.editor.state.things:
            if isinstance(thing, Prop):
                if thing.properties.get('collect_type') == 'key' and thing.properties.get('collect_key_name') == collect_key_name:
                    self._linked_key_collect = thing
                    break

        if self._linked_key_collect:
            name = self._linked_key_collect.properties.get('name', 'unnamed')
            pos = self._linked_key_collect.pos
            pos_str = f"({pos[0]:.0f}, {pos[1]:.0f}, {pos[2]:.0f})" if pos else ""
            link_lbl.setText(f"Linked to: {name} {pos_str}")
            link_lbl.setStyleSheet("QLabel { color: #88FF88; padding: 4px; }")
            link_lbl.setVisible(True)
            if sel_btn:
                sel_btn.setVisible(True)
        else:
            link_lbl.setText(f"Warning: No key collection named '{collect_key_name}' found in map")
            link_lbl.setStyleSheet("QLabel { color: #FF4444; padding: 4px; }")
            link_lbl.setVisible(True)
            if sel_btn:
                sel_btn.setVisible(False)

    def _select_linked_key_collect(self):
        collect = getattr(self, '_linked_key_collect', None)
        if collect:
            self.editor.select_object(collect)

    def toggle_mover_preview(self, checked):
        if self.editor:
            btn = self._widgets.get('mover_preview_btn')
            if checked:
                if btn:
                    btn.setText("■ Stop Preview")
                self.editor.start_mover_preview(self.current_object)
            else:
                if btn:
                    btn.setText("▶ Preview Movement")
                self.editor.stop_mover_preview()

    def toggle_door_preview(self, checked):
        if self.editor:
            btn = self._widgets.get('door_preview_btn')
            if checked:
                if btn:
                    btn.setText("■ Stop Preview")
                self.editor.start_mover_preview(self.current_object)
            else:
                if btn:
                    btn.setText("▶ Preview Door")
                self.editor.stop_mover_preview()

    def toggle_rotate_preview(self, checked):
        """The Animation tab's Preview button: rotate the model in the 3D view."""
        if not self.editor:
            return
        btn = self._widgets.get('rotate_preview_btn')
        if checked:
            if btn:
                btn.setText("■ Stop Preview")
            if not self.editor.start_rotate_preview(self.current_object):
                self.editor.stop_rotate_preview()   # nothing to rotate: button up
        else:
            if btn:
                btn.setText("▶ Preview Rotate")
            self.editor.stop_rotate_preview()

    def on_collect_lit_toggled(self, state):
        """Lit by world: whether the pickup is shaded by the world's lights."""
        self.update_object_prop('collect_lit', bool(state))

    def on_respawn_toggled(self, state):
        collect_respawns = bool(state)
        self.update_object_prop('collect_respawns', collect_respawns)
        if hasattr(self, '_prop_respawn_label'):
            self._prop_respawn_label.setVisible(collect_respawns)
        if hasattr(self, '_prop_respawn_spin'):
            self._prop_respawn_spin.setVisible(collect_respawns)
    @_collection_edit
    def on_collect_key_name_changed(self, collect_key_name):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return
        self.update_object_prop('collect_enabled', True)
        self.update_object_prop('collect_key_name', collect_key_name)
        self.update_object_prop('collect_custom_sprite', '')
        self._set_prop_key_sprite(collect_key_name)
        self._refresh_prop_collection_ui(self.current_object)
        self._refresh_prop_collection_appearance(self.current_object)
        self.editor.view_3d.update()
        self.editor.mark_as_modified()

    def _set_prop_key_sprite(self, collect_key_name):
        self.update_object_prop(
            'sprite_path',
            Prop.get_key_sprite_path(collect_key_name),
        )

    @_collection_edit
    def on_collect_sprite_select(self):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return
        start = os.path.join(_project_root(), 'assets', 'sprites')
        os.makedirs(start, exist_ok=True)
        fp, _ = get_open_asset_file(
            self,
            "Select Sprite Image",
            start,
            "Image Files (*.png *.jpg *.jpeg *.bmp *.tga)",
        )
        if fp:
            rel = _normalise_project_asset_path(fp)
            if not rel:
                return
            self.update_object_prop('collect_enabled', True)
            self.update_object_prop('collect_custom_sprite', rel)
            self.update_object_prop('sprite_path', rel)
            if hasattr(self, '_prop_sprite_path'):
                self._prop_sprite_path.setText(rel)
            if hasattr(Prop, 'clear_sprite_cache'):
                Prop.clear_sprite_cache()
            self._refresh_prop_collection_ui(self.current_object)
            self._refresh_prop_collection_appearance(self.current_object)
            if self.editor.view_3d:
                self.editor.view_3d.update()
            self.editor.mark_as_modified()

    @_collection_edit
    def on_collect_sprite_clear(self):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return
        thing = self.current_object
        self.update_object_prop('collect_custom_sprite', '')
        kind = normalise_collect_type(thing.properties)
        if kind == 'item':
            self._set_prop_item_sprite(
                thing.properties.get('collect_item', 'gun1')
            )
        elif kind == 'key':
            self._set_prop_key_sprite(
                thing.properties.get(
                    'collect_key_name',
                    Prop.DEFAULT_KEY_NAME,
                )
            )
        elif kind == 'ammo':
            self.update_object_prop('sprite_path', 'assets/sprites/ammo.png')
        else:
            self.update_object_prop('sprite_path', 'assets/sprites/health.png')
        if hasattr(self, '_prop_sprite_path'):
            self._prop_sprite_path.setText(
                thing.properties.get('sprite_path', '')
            )
        if hasattr(Prop, 'clear_sprite_cache'):
            Prop.clear_sprite_cache()
        self._refresh_prop_collection_ui(thing)
        self._refresh_prop_collection_appearance(thing)
        if self.editor.view_3d:
            self.editor.view_3d.update()
        self.editor.mark_as_modified()

    @_collection_edit
    def on_collect_item_changed(self, item_id):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return
        self.update_object_prop('collect_item', item_id)
        self.update_object_prop('collect_custom_sprite', '')
        self._set_prop_item_sprite(item_id)
        self._refresh_prop_collection_ui(self.current_object)
        self._refresh_prop_collection_appearance(self.current_object)
        if hasattr(Prop, 'clear_sprite_cache'):
            Prop.clear_sprite_cache()
        if self.editor.view_3d:
            self.editor.view_3d.update()
        self.editor.mark_as_modified()

    def _set_prop_item_sprite(self, item_id):
        """Show the Prop as the item it gives: that item's world sprite."""
        if item_id not in ITEM_IDS:
            return
        sprite = self.editor.state.item_definitions.definition(item_id).get('world_sprite')
        if sprite:
            self.update_object_prop('sprite_path', sprite)

    @_collection_edit
    def on_collect_type_changed(self, collect_type):
        if self.current_object is None or not isinstance(self.current_object, Prop):
            return

        collect_type = str(collect_type or 'health').lower()
        if collect_type not in Prop.COLLECT_TYPES:
            collect_type = 'health'

        self.update_object_prop('collect_enabled', True)
        self.update_object_prop('collect_type', collect_type)

        if collect_type == 'health':
            self.update_object_prop('collect_custom_sprite', '')
            self.update_object_prop('collect_activation', 'walk_over')
            self.update_object_prop('sprite_path', 'assets/sprites/health.png')
        elif collect_type == 'item':
            self.update_object_prop('collect_custom_sprite', '')
            self.update_object_prop('collect_activation', 'walk_over')
            self._set_prop_item_sprite(
                self.current_object.properties.get('collect_item', 'gun1')
            )
        elif collect_type == 'key':
            self.update_object_prop('collect_custom_sprite', '')
            self._set_prop_key_sprite(
                self.current_object.properties.get(
                    'collect_key_name',
                    Prop.DEFAULT_KEY_NAME,
                )
            )
        elif collect_type == 'ammo':
            self.update_object_prop('collect_custom_sprite', '')
            self.update_object_prop('collect_activation', 'walk_over')
            self.update_object_prop('collect_value', 8)
            self.update_object_prop('sprite_path', 'assets/sprites/ammo.png')

        self._refresh_prop_collection_ui(self.current_object)
        self._refresh_prop_collection_appearance(self.current_object)
        if hasattr(Prop, 'clear_sprite_cache'):
            Prop.clear_sprite_cache()
        if self.editor.view_3d:
            self.editor.view_3d.update()
        self.editor.mark_as_modified()

    def _on_collision_size_changed(self, value, thing):
        """Handle collision size vector update."""
        # If all zeros, remove the property (use auto)
        if all(v == 0 for v in value):
            thing.properties.pop('collision_size', None)
        else:
            thing.properties['collision_size'] = list(value)
        self.editor.mark_as_modified()

    def add_model_path_widget(self, layout, thing):
        """Presets: the built-in models by name, and Browse... for any other.

        A model that brings settings with it (``engine.prop_entity``'s
        :func:`model_settings` -- the Ball, the numbered Ball, the Oil Barrel)
        applies them when chosen either way, and the panel is rebuilt to show
        them. Another model is listed by its file name.
        """
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)
        combo = QComboBox()
        combo.addItems(list(MODEL_PRESETS))
        current = thing.properties.get('model_path', '') or ''
        preset = model_preset_name(current) if current else 'Oil Barrel'
        if preset is None:
            combo.addItem(os.path.basename(current.replace('\\', '/')))
            combo.setCurrentIndex(combo.count() - 1)
        else:
            combo.setCurrentText(preset)
        combo.setToolTip(current or MODEL_PRESETS['Oil Barrel']['model_path'])
        btn = QPushButton("Browse...")
        btn.setToolTip("Load another model (.obj or .glb)")

        def choose(model_path):
            settings = model_settings(model_path) or {'model_path': model_path}
            settings['model_path'] = model_path
            for key, value in settings.items():
                self.update_object_prop(key, value)
            # Scale, physics and the rest may have changed with the model:
            # rebuild once this signal has returned.
            QTimer.singleShot(0, lambda: self.current_object is thing
                              and self.set_object(thing, force=True))

        def on_preset(index):
            name = combo.itemText(index)
            if name in MODEL_PRESETS:
                choose(MODEL_PRESETS[name]['model_path'])

        def browse():
            # Fio's own filesystem: models packed in a mounted .fiopak are
            # listed with the loose ones (the system dialog cannot see them).
            fp, _ = get_open_asset_file(
                self, "Select Model", "assets/models", "Model Files (*.obj *.glb)"
            )
            if fp:
                try:
                    rel = os.path.relpath(fp, "assets").replace("\\", "/")
                except Exception:
                    rel = fp
                if not rel.startswith(".."):
                    rel = os.path.join("assets", rel) if not rel.startswith("assets") else rel
                choose(rel.replace("\\", "/"))

        combo.activated.connect(on_preset)
        btn.clicked.connect(browse)
        h.addWidget(combo, 1)
        h.addWidget(btn)
        layout.addRow("Presets:", widget)
        self._widgets['prop_model_preset_combo'] = combo
        self._widgets['prop_model_browse_button'] = btn

        # The Oil Barrel's look, always the first row under the model: shown
        # for an Oil Barrel only (the oil drum models are reached this way and
        # not through the asset browser).
        variant_combo = QComboBox()
        variant_combo.addItems(list(OIL_BARREL_VARIANTS))
        variant_combo.setToolTip("Which Oil Barrel: the standard drum, or the grey one.")
        variant_combo.setCurrentText(oil_barrel_variant(current) or 'None')

        def on_variant(index):
            path = OIL_BARREL_VARIANTS.get(variant_combo.itemText(index))
            if path:
                # The same barrel in another finish: only the model changes.
                self.update_object_prop('model_path', path)
                combo.setToolTip(path)

        variant_combo.activated.connect(on_variant)
        layout.addRow("Variant:", variant_combo)
        self._widgets['prop_model_variant_combo'] = variant_combo
        self._prop_variant_combo = variant_combo
        return widget

    def add_vector3_widget(self, layout, thing, key):
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)
        val = thing.properties.get(key, [0, 0, 0])
        if not isinstance(val, list) or len(val) != 3:
            val = [0, 0, 0]
        inputs = []
        for i in range(3):
            le = QLineEdit(str(val[i]))
            le.setFixedWidth(50)

            def update_vec(text, idx=i):
                try:
                    number = float(text)
                except ValueError:
                    return
                vec = thing.properties.get(key, [0, 0, 0])
                vec = list(vec) if isinstance(vec, list) and len(vec) == 3 else [0, 0, 0]
                vec[idx] = number
                # Only this component changes on the rest of a multi-selection:
                # three props at different yaws keep their own yaw when one
                # axis is typed.
                self.update_object_prop(key, vec, component=idx)

            le.editingFinished.connect(lambda l=le, idx=i: update_vec(l.text(), idx))
            h.addWidget(le)
            inputs.append(le)
        layout.addRow(key.title() + ":", widget)

    def add_cookie_texture_widget(self, form_layout, thing, value):
        """The Light's projected image: a square picture from assets/."""
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)
        line_edit = QLineEdit(value)
        line_edit.setReadOnly(True)
        line_edit.setPlaceholderText("No image")
        line_edit.setToolTip(
            "A square image laid out as an octahedral map: its centre lands\n"
            "straight below the light, its edges on the walls, its corners\n"
            "on the ceiling. Image right is +X, image top is -Z.")
        button = QPushButton("Browse...")
        button.setFixedWidth(80)
        clear = QPushButton("Clear")
        clear.setFixedWidth(50)

        def open_dialog():
            from engine.asset_paths import project_asset_path
            root = _project_root()
            start = os.path.join(root, 'assets', 'textures', 'cookies')
            if not os.path.isdir(start):
                start = os.path.join(root, 'assets', 'textures')
            fp, _ = get_open_asset_file(
                self, "Select Cookie Image", start,
                "Images (*.png *.jpg *.jpeg *.bmp *.tga)")
            if not fp:
                return
            rel = _normalise_project_asset_path(fp)
            if project_asset_path(rel) is None:
                QMessageBox.warning(
                    self, "Cookie Image",
                    "Cookie images must be inside the project's assets folder.")
                return
            self.update_object_prop('cookie_texture', rel)
            line_edit.setText(rel)

        def clear_image():
            self.update_object_prop('cookie_texture', '')
            line_edit.setText('')

        button.clicked.connect(open_dialog)
        clear.clicked.connect(clear_image)
        h.addWidget(line_edit, 1)
        h.addWidget(button)
        h.addWidget(clear)
        self._widgets['light_cookie_texture'] = line_edit
        form_layout.addRow(QLabel("Cookie Image:"), widget)

    def add_sound_file_widget(self, form_layout, thing, key, value):
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)
        line_edit = QLineEdit(str(value))
        line_edit.setReadOnly(True)
        button = QPushButton("Browse...")
        button.setToolTip("Choose a sound from assets/sounds or assets/music\n"
                          "(or double-click one in the Asset Browser's Audio tab).")
        button.setFixedWidth(80)

        def open_dialog():
            from engine.speaker_audio import speaker_sound_path
            start = os.path.join(_project_root(), 'assets', 'sounds')
            os.makedirs(start, exist_ok=True)
            fp, _ = get_open_asset_file(
                self,
                "Select Sound File",
                start,
                "Sound Files (*.wav *.mp3 *.ogg)",
            )
            if fp:
                rel = _normalise_project_asset_path(fp)
                # Speakers play only from assets/sounds and assets/music.
                if speaker_sound_path(rel) != rel:
                    QMessageBox.warning(
                        self, "Sound File",
                        "Speakers play sounds from assets/sounds or assets/music only.\n"
                        "Move the file into one of those folders first.")
                    return
                self.update_object_prop(key, rel)
                line_edit.setText(rel)

        button.clicked.connect(open_dialog)
        h.addWidget(line_edit, 1)
        h.addWidget(button)

        form_layout.addRow(QLabel("Sound File:"), widget)

    def _build_portal_shimmer(self, form, thing):
        """A Portal's Shimmer combo (engine.entity_table.SHIMMER_CHOICES)
        and its Rim Colour, shown while it is used: Rim chosen, or the
        outline drawn."""
        from engine.entity_table import (SHIMMER_CHOICES, SHIMMER_CODES,
                                         SHIMMER_PULSE_DEFAULT, shimmer_of)
        names = [c.capitalize() for c in SHIMMER_CHOICES]
        code = shimmer_of(thing.properties)
        current = next(n for n in names if SHIMMER_CODES[n.lower()] == code)

        def chosen(text):
            self.update_object_prop('shimmer', text.strip().lower())
            self._show_portal_rim_colour(thing)

        combo = _make_combo(
            names, current, chosen,
            tooltip="Blends the portal's edges into what is around it.\n"
                    "Off: a hard edge.\n"
                    "Feather: the edges fade into the surroundings.\n"
                    "Rim: feathered, with a faint rim of the Rim Colour.")
        form.addRow(QLabel("Shimmer:"), combo)
        self._widgets['portal_shimmer_combo'] = combo
        pulse = _make_checkbox(
            "Pulse and flicker",
            bool(thing.properties.get('shimmer_pulse', SHIMMER_PULSE_DEFAULT)),
            lambda checked: self.update_object_prop('shimmer_pulse', checked),
            _Style.CHECKBOX)
        pulse.setToolTip("The feathered edge breathes slowly and flickers.")
        form.addRow("", pulse)
        self._widgets['portal_shimmer_pulse'] = pulse
        colour = self.add_color_picker_widget(
            form, thing, 'color', label="Rim Colour:",
            dialog_title="Choose Portal Rim Colour")
        self._widgets['portal_rim_colour'] = colour
        label = form.labelForField(colour)
        if label is not None:
            self._widgets['portal_rim_colour_label'] = label
        self._show_portal_rim_colour(thing)

    def _bool_checkbox_toggled(self, checked):
        """A generic boolean's checkbox toggled: its key is on the sender."""
        sender = self.sender()
        key = sender.property(_BOOL_KEY_PROPERTY) if sender is not None else None
        if key:
            self.update_object_prop(str(key), bool(checked))

    def _show_rim_toggled(self, _checked):
        """A Portal's Show Rim toggled: :meth:`_show_portal_rim_colour`."""
        if isinstance(self.current_object, Portal):
            self._show_portal_rim_colour(self.current_object)

    def _show_portal_rim_colour(self, thing):
        """Show a Portal's Rim Colour while it is used (Rim chosen, or the
        outline drawn: Show Rim) and its Pulse while Feather is chosen. Asked
        again when either the Shimmer or Show Rim changes."""
        widgets = self._widgets
        combo = widgets.get('portal_shimmer_combo')
        colour = widgets.get('portal_rim_colour')
        if combo is None or colour is None:
            return                                  # still being built
        name = combo.currentText().strip().lower()
        used = name == 'rim' or bool(thing.properties.get('show_rim'))
        colour.setVisible(used)
        label = widgets.get('portal_rim_colour_label')
        if label is not None:
            label.setVisible(used)
        pulse = widgets.get('portal_shimmer_pulse')
        if pulse is not None:
            pulse.setVisible(name == 'feather')

    def add_color_picker_widget(
            self, form_layout, thing, key,
            label="Colour:", dialog_title="Choose Light Colour"):
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)
        rgb = thing.properties.get(key) or [255, 255, 255]
        swatch = QPushButton()
        swatch.setFixedSize(200, 32)

        def update_swatch():
            rgb = thing.properties.get(key) or [255, 255, 255]
            swatch.setStyleSheet(f"background-color: rgb({rgb[0]}, {rgb[1]}, {rgb[2]});")

        def open_dialog():
            rgb = thing.properties.get(key) or [255, 255, 255]
            color = QColorDialog.getColor(QColor(*rgb), self, dialog_title)
            if color.isValid():
                self.update_object_prop(key, [color.red(), color.green(), color.blue()])
                update_swatch()

        swatch.clicked.connect(open_dialog)
        update_swatch()
        h.addWidget(swatch)
        form_layout.addRow(label, widget)
        return widget

    def _add_gui_screen_widget(self, form_layout, thing):
        """GUI Screen: for a Prop whose model has a ``tools/gui`` material
        (engine.gui_models), Edit GUI... opens the GUI Editor on it (one
        entry per screen of the model). No row for a model without one."""
        try:
            from engine import gui_models
            names = gui_models.screen_names(thing)
        except Exception:
            names = []
        if not names:
            return None
        from engine import gui_surface
        row = QWidget()
        layout = QHBoxLayout(row)
        layout.setContentsMargins(0, 0, 0, 0)
        combo = None
        if len(names) > 1:
            combo = QComboBox()
            combo.addItems(names)
            layout.addWidget(combo)
        has = [name for name in names if gui_surface.layout_for(thing, name) is not None]
        button = QPushButton('Edit GUI...')
        button.setToolTip('Lay out the GUI shown on the model\'s screen (its tools/gui '
                          'material). A screen with no GUI is dark in Play.')
        state = QLabel('GUI' if has else 'none (dark in Play)')

        def edit():
            name = combo.currentText() if combo is not None else names[0]
            from editor.gui_editor import open_gui_editor
            open_gui_editor(self.editor, thing, name)
            state.setText('GUI')

        button.clicked.connect(edit)
        layout.addWidget(button)
        layout.addWidget(state)
        layout.addStretch(1)
        form_layout.addRow('GUI Screen:', row)
        self._widgets['prop_gui_screen_button'] = button
        return row

    def _add_tint_widget(self, form_layout, thing, key='prop_tint_button',
                         tooltip="Multiplies the model's colour. White leaves it as it is."):
        """A Tint: a swatch that multiplies a model's -- or a decal's --
        colour.

        Stored as 0..1 floats; white (the default) leaves it as it is.
        """
        widget = QWidget()
        h = QHBoxLayout(widget)
        h.setContentsMargins(0, 0, 0, 0)

        def current():
            tint = thing.properties.get('tint') or [1.0, 1.0, 1.0]
            try:
                rgb = [float(tint[0]), float(tint[1]), float(tint[2])]
            except (TypeError, ValueError, IndexError):
                return [1.0, 1.0, 1.0]
            if any(c > 1.0 for c in rgb):
                rgb = [c / 255.0 for c in rgb]
            return rgb

        def set_tint(rgb):
            self.update_object_prop('tint', rgb)
            self._update_color_button(swatch, rgb)

        def pick():
            r, g, b = (int(round(c * 255)) for c in current())
            color = QColorDialog.getColor(QColor(r, g, b), self, "Choose Tint")
            if color.isValid():
                set_tint([color.redF(), color.greenF(), color.blueF()])

        swatch = self._color_button(current(), pick, size=(140, 28))
        swatch.setToolTip(tooltip)
        reset = QPushButton("Reset")
        reset.setToolTip("No tint (white)")
        reset.clicked.connect(lambda: set_tint([1.0, 1.0, 1.0]))
        h.addWidget(swatch)
        h.addWidget(reset)
        h.addStretch()
        form_layout.addRow("Tint:", widget)
        self._widgets[key] = swatch

    def _on_prop_sprite_size_changed(self, thing, index, value):
        size = thing.properties.get('sprite_size', [32.0, 32.0])
        if not isinstance(size, list) or len(size) < 2:
            size = [32.0, 32.0]
        else:
            size = list(size)
        size[index] = float(value)
        self.update_object_prop('sprite_size', size)

    def _set_water_high_quality(self, checked):
        """The water's High quality checkbox. Switching it on also places a
        reflection probe above the water's surface; switching it off deletes
        that probe -- only the one it made, never one the author placed. The
        flag and the probe are one undo step."""
        from editor.things import make_water_probe, water_probe_of
        brush = self.current_object
        checked = bool(checked)
        if not isinstance(brush, dict) or checked == water_high_quality(brush):
            self.update_object_prop('water_high_quality', checked)
            return
        self.editor.save_state()
        self.update_object_prop('water_high_quality', checked)
        things = self.editor.state.things
        probe = water_probe_of(brush, things)
        if checked and probe is None:
            things.append(make_water_probe(brush))
        elif not checked and probe is not None:
            things.remove(probe)
            selected = list(self.editor.state.selected_objects)
            if any(obj is probe for obj in selected):
                self.editor.set_selected_objects(
                    [obj for obj in selected if obj is not probe])
        else:
            return
        if hasattr(self.editor, 'scene_hierarchy'):
            self.editor.scene_hierarchy.refresh_list()
        self.editor.view_3d.update()
        for name in ('view_top', 'view_front', 'view_side'):
            if hasattr(self.editor, name):
                getattr(self.editor, name).update()

    #: Properties a multi-selection edit never copies to the other selected
    #: objects: what identifies or places each one (names must stay unique;
    #: there is one primary PlayerStart), its own I/O wiring, and the brush
    #: toggles that change what a brush *is* (a group may hold one mover).
    _PER_OBJECT_KEYS = frozenset({
        'name', 'id', 'pos', 'type', 'brush_group', '_io_connections',
        'io_connections', 'primary', 'creation_index', 'targetname',
    })

    def _shared_edit_targets(self, key):
        """The other selected objects an edit of *key* also applies to.

        A multi-selection (a whole group, say) is edited together: the panel
        shows the primary object, and a change made in it goes to every other
        selected object that has the same property -- brushes to brushes,
        entities to entities. Keys in :data:`_PER_OBJECT_KEYS`, a brush's
        ``is_*`` toggles and internal ``_`` keys stay per object.
        """
        primary = self.current_object
        selected = getattr(self.editor.state, 'selected_objects', None) or ()
        if len(selected) < 2 or primary is None or key in self._PER_OBJECT_KEYS \
                or str(key).startswith('_'):
            return []
        targets = []
        if isinstance(primary, dict):
            if str(key).startswith('is_'):
                return []
            for obj in selected:
                if obj is not primary and isinstance(obj, dict) and (
                        key in obj or self._defaulted_on(obj, key)):
                    targets.append(obj)
        elif isinstance(primary, Thing):
            for obj in selected:
                if obj is not primary and isinstance(obj, Thing) \
                        and key in obj.properties:
                    targets.append(obj)
        return targets

    @staticmethod
    def _defaulted_on(brush, key):
        """Whether *brush* has property *key* without storing it: a Glow
        brush glows until ``glow_off`` is written, so the key is absent from
        every one that has never been switched -- and the Glowing box must
        still reach them all."""
        return key == 'glow_off' and brush.get('shader') == 'Glow'

    @staticmethod
    def _set_prop(obj, key, value):
        """Store one property on a brush dict or a Thing (a float property
        stays a float)."""
        if isinstance(obj, dict):
            obj[key] = value
            return
        if key in obj.properties and type(obj.properties.get(key)) == float:
            try:
                value = float(value)
            except (ValueError, TypeError):
                value = 0.0
        obj.properties[key] = value
        if isinstance(obj, Portal) and key == 'angle':
            rot = obj.properties.get('rotation', [0.0, 0.0, 0.0])
            if isinstance(rot, list) and len(rot) > 0:
                rot[0] = float(value)

    #: Milliseconds without a further edit that end a multi-selection edit
    #: burst (see :meth:`_checkpoint_shared_edit`).
    SHARED_EDIT_IDLE_MS = 500

    def _checkpoint_shared_edit(self, key, objects):
        """One undo checkpoint for a run of edits of *key* on *objects*.

        Every valueChanged of a slider used to checkpoint the whole scene:
        60 ticks of one drag on a 20k-brush map took 3.4 s, and filled the
        undo stack with near-identical steps that pushed the user's real
        history off the bottom. The checkpoint is reused while the edits
        keep coming (:attr:`SHARED_EDIT_IDLE_MS`), to the same property of
        the same objects, and nothing else has checkpointed, undone or
        redone since (the newest undo entry is still the one taken here).
        Anything else starts a new step, so a single edit is still one.
        """
        stack = self.editor.state.undo_stack
        signature = (key, tuple(id(obj) for obj in objects))
        burst = self._shared_edit_burst
        if (burst is None or burst[0] != signature or not stack
                or stack[-1] is not burst[1]):
            self.editor.save_state()
            stack = self.editor.state.undo_stack
            burst = (signature, stack[-1] if stack else None)
        self._shared_edit_burst = burst
        self._shared_edit_idle.start()

    def _close_shared_edit_burst(self):
        """End the current multi-selection edit burst: the next edit
        checkpoints again."""
        self._shared_edit_burst = None

    def update_object_prop(self, key, value, component=None, checkpoint=True):
        """Set *key* to *value* on the object on the panel, and on every other
        selected object sharing the property (:meth:`_shared_edit_targets`).

        *component*: *value* is a list of which only that index was edited;
        the other selected objects get just that element, keeping the rest of
        their own list. *checkpoint* False: the caller has taken the undo
        step this edit belongs to.
        """
        if self.current_object is None:
            return
        if isinstance(self.current_object, Prop):
            if key == 'physics_enabled' or (
                    _is_physics_setting(key) and not _is_physics_prop(self.current_object)):
                # Whether a Prop has physics is what it is, not a setting: a
                # Prop never has, a prop_physics always has. A plain Prop is
                # scenery and is never carried, collected or blown up either,
                # so a preset bringing any of that (the Ball) leaves it be.
                return
        shared = self._shared_edit_targets(key)
        if _is_physics_setting(key) or self._collection_edits:
            # Selected with a prop_physics, a plain Prop stays scenery: it
            # takes no physics flag and no collection setting -- nor the
            # sprite a collection choice shows.
            shared = [obj for obj in shared
                      if not isinstance(obj, Prop) or _is_physics_prop(obj)]
        if checkpoint and not self._populating:
            # One undo step puts every object the edit reaches back -- one per
            # gesture, not one per valueChanged. An edit of a single object
            # is a step too: it used to take none, so Ctrl+Z either did
            # nothing or took the edit back together with whatever came
            # before it.
            self._checkpoint_shared_edit(key, [self.current_object] + shared)
        # A prop_physics' mass goes with its volume: what each was scaled
        # from, to rescale its mass once the new scale is in.
        scaled_from = ([(obj, copy.deepcopy(obj.properties.get('scale')))
                        for obj in [self.current_object] + shared
                        if isinstance(obj, Thing) and _is_physics_prop(obj)]
                       if key == 'scale' else [])
        if key == 'collision_shape' and _is_physics_prop(self.current_object):
            # A prop_physics always collides as its Simplified shape: a
            # preset or a multi-selected Prop's choice does not change it.
            value = PROP_PHYSICS_COLLISION_SHAPE
        if isinstance(self.current_object, dict):
            self.current_object[key] = value
        elif isinstance(self.current_object, Thing):
            if key in self.current_object.properties:
                prop_type = type(self.current_object.properties.get(key))
                if prop_type == float:
                    try:
                        value = float(value)
                    except (ValueError, TypeError):
                        value = 0.0
            self.current_object.properties[key] = value

        # The rest of a multi-selection gets the same value -- each its own
        # copy, so no two objects ever share one list or dict.
        for obj in shared:
            if component is not None:
                own = obj.get(key) if isinstance(obj, dict) else obj.properties.get(key)
                if not (isinstance(own, list) and isinstance(value, list)
                        and 0 <= component < min(len(own), len(value))):
                    continue
                own = list(own)
                own[component] = value[component]
                self._set_prop(obj, key, own)
                continue
            self._set_prop(obj, key, copy.deepcopy(value)
                           if isinstance(value, (list, dict)) else value)
            if key == 'collision_shape' and _is_physics_prop(obj):
                physics_collision_shape(obj.properties)

        for obj, old_scale in scaled_from:
            if rescale_mass(obj, old_scale) and obj is self.current_object:
                spin = self._widgets.get('prop_mass_spin')
                if spin is not None:
                    blocked = spin.blockSignals(True)
                    try:
                        spin.setValue(float(obj.properties['mass']))
                    finally:
                        spin.blockSignals(blocked)

        # Property edits are live scene mutations, not merely UI state.  The
        # dense render/entity projections cache their cold columns behind the
        # editor's world epoch, so journal this exact object immediately.
        self.editor.state.mark_world_changed([self.current_object] + shared)
        if isinstance(self.current_object, PlayerStart) and key == 'sky_image':
            # This is an explicit authoring action, so the selected value
            # (including an empty value) replaces any legacy copies.
            self.editor.canonicalize_sky_image_ownership(value)

        if key == 'name' and _io_system is not None:
            # A name is read by every *other* entity's panel — the "Targeted by"
            # list quotes it, and name-addressed connections resolve through it —
            # so a rename changes what those panels should show while changing
            # nothing they could notice on their own object.  The I/O revision
            # is the shared "something addressable moved" signal they already
            # fold into their cache key.
            _io_system.bump_io_revision()

        if isinstance(self.current_object, LevelChanger) and key == 'target_map':
            # The destination choices are the new map's PlayerStarts.
            self._fill_destination_spawn(self.current_object)

        if isinstance(self.current_object, Portal) and key in ('active', 'name'):
            # Linked portals share one active state: switching this one
            # switches its linked portals, and a rename that completes a link
            # brings the newly linked end to this portal's state.
            sync_group_to(self.current_object, self.editor.state.things)

        if isinstance(self.current_object, Portal) and key == 'angle':
            rot = self.current_object.properties.get('rotation', [0.0, 0.0, 0.0])
            if isinstance(rot, list) and len(rot) > 0:
                rot[0] = float(value)

        # Force redraw of 2D views when show_radius changes ==========
        if key == 'show_radius' and isinstance(self.current_object, Light):
            # The 2D views need a hard refresh to redraw the radius circle
            for v in ('view_top', 'view_front', 'view_side'):
                if hasattr(self.editor, v):
                    getattr(self.editor, v).update()

        if not self._populating:
            # Big World: a change to the settings entity (esp. "Fill world with
            # terrain") drives the editor terrain preview. Do it here, on the
            # main thread, so a terrain can be *generated* if the map has none —
            # the 2D paint path only re-applies an existing fill, never creates
            # GL state. Runs before the repaint below so the new terrain shows.
            if key in ('terrain_fill', 'terrain_infinite', 'enabled',
                       'terrain_stream_radius', 'collect_activation_radius') \
                    and getattr(self.current_object, 'TYPE', None) == 'bigworldsettings' \
                    and self.editor.sync_bigworld_terrain:
                self.editor.sync_bigworld_terrain(allow_create=True)
                # When fill (or infinite) is switched on, surface the Terrain
                # Editor so the generated ground can be sculpted / re-biomed.
                if key in ('terrain_fill', 'terrain_infinite') and bool(value) \
                        and self.editor.terrain is not None \
                        and self.editor._show_terrain_editor_panel:
                    self.editor._show_terrain_editor_panel()

            # Only repaint viewports — do NOT call update_all_ui() here.
            # update_all_ui() rebuilds the entire property editor via set_object(),
            # which destroys and recreates every widget (including whichever combo/spin
            # just fired the signal).  The deferred deleteLater() window causes Qt to
            # briefly re-show the combo dropdown before the widget is actually gone,
            # producing the flickering popup.
            self.editor.view_3d.update()
            for v in ('view_top', 'view_front', 'view_side'):
                if hasattr(self.editor, v):
                    getattr(self.editor, v).update()
            # Hierarchy only needs a refresh when the display name changes.
            if key == 'name' and hasattr(self.editor, 'scene_hierarchy'):
                self.editor.scene_hierarchy.refresh_list()
            # Mark the scene dirty so Ctrl+S knows there are unsaved changes.
            self.editor.mark_as_modified()
