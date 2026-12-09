from engine.asset_qt import load_icon
import os
from PyQt5.QtWidgets import (
    QMainWindow, QWidget, QHBoxLayout, QStatusBar, QToolBar,
    QLabel, QSpinBox, QComboBox, QAction, QMessageBox, QFrame,
    QDockWidget, QTabWidget, QPushButton, QActionGroup,
    QApplication, QSizePolicy, QInputDialog, QMenu,
    QStyle, QStyleOptionButton, QShortcut
)
from PyQt5.QtCore import Qt, QSize, QByteArray, QRect
from PyQt5.QtGui import QIcon, QKeySequence, QPainter

from editor.view_2d import View2D
from engine.qt_game_view import QtGameView
from engine.view_distance import (
    DEFAULT_VIEW_DISTANCE, MAX_VIEW_DISTANCE, MIN_VIEW_DISTANCE)
from editor.property_editor import PropertyEditor
from editor.scene_hierarchy import SceneHierarchy
from editor.asset_browser import THUMBNAIL_SIZES, AssetBrowser
from editor.hierarchy_dock import SceneHierarchyDock
from editor.debug_console import DebugConsole

import math

def snug_width(box):
    """Fix *box*'s width to what its content needs: a spin box's widest value
    (its maximum) beside its arrows, a dropdown's longest option beside its
    arrow. The bottom bar's boxes were several times wider than "16"."""
    from PyQt5.QtWidgets import QAbstractSpinBox, QComboBox
    metrics = box.fontMetrics()
    if isinstance(box, QComboBox):
        # The longest option, its padding and the drop-down arrow (Qt's own
        # size hint reserves far more than the editor stylesheet uses).
        box.ensurePolished()
        widest = max((metrics.horizontalAdvance(box.itemText(i))
                      for i in range(box.count())), default=0)
        width = widest + 62
    elif isinstance(box, QAbstractSpinBox):
        text = box.textFromValue(box.maximum()) if hasattr(box, 'textFromValue') \
            else str(box.maximum())
        width = metrics.horizontalAdvance(text + box.suffix()) + 38   # arrows (20) + padding
    else:
        return
    box.setFixedWidth(int(width))
    box.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)


class PowerOfTwoSpinBox(QSpinBox):
    """SpinBox that only allows power-of-2 values (2, 4, 8, 16, 32 …)."""

    def stepBy(self, steps):
        val = self.value()
        if steps > 0:
            new_val = val * 2
        else:
            new_val = val // 2
        new_val = max(self.minimum(), min(self.maximum(), new_val))
        self.setValue(new_val)

    def textFromValue(self, value):
        return str(self._nearest_pow2(value))

    def valueFromText(self, text):
        try:
            return self._nearest_pow2(int(text))
        except ValueError:
            return self.value()

    @staticmethod
    def _nearest_pow2(n):
        if n <= 0:
            return 1
        return int(2 ** round(math.log2(n)))

class RotatablePlayButton(QPushButton):
    """Play button that rotates its complete presentation for a vertical toolbar."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self._vertical = False
        #: How much larger than itself the label (icon and text) is drawn:
        #: 1 normally; more under the cursor when the toolbar behaves like
        #: the macOS Dock (editor/toolbar_zoom.py). The button keeps its size.
        self._label_scale = 1.0

    def set_label_scale(self, scale):
        scale = float(scale)
        if scale != self._label_scale:
            self._label_scale = scale
            self.update()

    def set_vertical(self, vertical):
        vertical = bool(vertical)
        if self._vertical != vertical:
            self._vertical = vertical
            self.setProperty("_vertical", vertical)
            self.update()

    def paintEvent(self, event):
        if not self._vertical and self._label_scale == 1.0:
            super().paintEvent(event)
            return

        painter = QPainter(self)
        painter.setRenderHint(QPainter.SmoothPixmapTransform, True)
        painter.setRenderHint(QPainter.TextAntialiasing, True)
        option = QStyleOptionButton()
        self.initStyleOption(option)
        if self._vertical:
            # Draw the normal QPushButton in a transposed coordinate system.
            # This rotates both icon and label instead of forcing a 250px-wide
            # horizontal button into a narrow right-hand toolbar.
            painter.translate(self.width(), 0)
            painter.rotate(90)
            option.rect = QRect(0, 0, self.height(), self.width())
        if self._label_scale == 1.0:
            self.style().drawControl(QStyle.CE_PushButton, option, painter, self)
        else:
            # The button as it is, and its label larger about its middle.
            self.style().drawControl(QStyle.CE_PushButtonBevel, option, painter, self)
            centre = option.rect.center()
            painter.translate(centre)
            painter.scale(self._label_scale, self._label_scale)
            painter.translate(-centre)
            self.style().drawControl(QStyle.CE_PushButtonLabel, option, painter, self)
        painter.end()


#: Toolbar icon edge and Play button length, by Settings > Large Toolbar
#: Buttons (``[Display] big_toolbar_buttons``).
# Small: 24 * 1.10 = 26.4, rounded to a whole Qt logical pixel.
# Both modes remain upper bounds in the adaptive toolbar fit.
TOOLBAR_ICON_SIZES = {True: 40, False: 26}
PLAY_BUTTON_LENGTHS = {True: 250, False: 110}


def toolbar_metrics(config):
    """``(icon size, Play button length)`` for the current setting."""
    big = config.getboolean('Display', 'big_toolbar_buttons', fallback=False)
    return TOOLBAR_ICON_SIZES[big], PLAY_BUTTON_LENGTHS[big]


def fit_toolbar_metrics(config, available, buttons, separators, vertical=True,
                        spacing=4, margin=2, handle=8, separator_extent=8):
    """Fit *every* tool and Play into one toolbar row/column.

    Large buttons are an upper bound, not a promise of 45-pixel icons on a
    small screen. Reserve the Play button and Qt's own inter-item spacing
    before dividing the remaining height between ordinary tool buttons.
    The extra slack covers the frame and style-specific layout rounding.
    """
    preferred_icon, preferred_play = toolbar_metrics(config)
    buttons = max(1, int(buttons))
    separators = max(0, int(separators))
    # Every button and separator has a gap after it (conservative by one).
    overhead = (buttons + separators + 1) * max(0, spacing)
    overhead += 2 * max(0, margin) + max(0, handle)
    overhead += separators * max(0, separator_extent) + 24
    budget = max(0, int(available) - overhead)
    button_padding = 8 if vertical else 4
    # Keep Play tall enough for its rotated icon and label on short screens.
    play_floor = 80 if vertical else 90
    icon = max(1, min(preferred_icon, (budget - play_floor) // buttons - button_padding))
    play_length = max(32, min(preferred_play, budget - buttons * (icon + button_padding)))
    return icon, play_length


#: Bumped whenever the default dock arrangement changes.  A layout saved by
#: an older version is dropped once, so a new default actually reaches an
#: install that has been opened before -- settings.ini stores the layout on
#: every close, and restoreState() would otherwise win forever.
LAYOUT_VERSION = 4



def _log(message: str):
    try:
        from editor.debug_console import debug_log
        debug_log("Plugins", message)
    except Exception:
        print(f"[Plugins] {message}")


def _plugin_menu_name(plugin):
    """Return the human-readable name used for a plugin's editor menu."""
    name = str(getattr(plugin, "name", "") or "")
    return name[:1].upper() + name[1:] if name else name


def _disabled_from_config(MainWindow):
    """Read the persisted set of disabled plugin names from settings.ini."""
    cfg = getattr(MainWindow, "config", None)
    if cfg is None:
        return set()
    try:
        raw = cfg.get("Plugins", "disabled", fallback="")
    except Exception:
        raw = ""
    return {n.strip().lower() for n in raw.split(",") if n.strip()}


def _persist_disabled(MainWindow):
    """Write the current disabled-plugin set back to settings.ini."""
    from plugins.manager import get_manager
    cfg = getattr(MainWindow, "config", None)
    if cfg is None:
        return
    mgr = get_manager()
    disabled = sorted(mgr.plugin_package_name(p).lower()
                      for p in mgr.plugins if not mgr.is_enabled(p))
    try:
        if not cfg.has_section("Plugins"):
            cfg.add_section("Plugins")
        cfg.set("Plugins", "disabled", ", ".join(disabled))
        if hasattr(MainWindow, "save_config"):
            MainWindow.save_config()
    except Exception as exc:
        _log(f"could not persist plugin toggle: {exc}")


def _build_filter_menu(MainWindow, menu):
    """The Filter menu (GtkRadiant style): one checkable entry per kind of
    object, ticked while it shows, and Show All. See engine.view_filters."""
    from engine.view_filters import FILTERS
    MainWindow.filter_menu = menu
    MainWindow.filter_actions = {}
    for key, label in FILTERS:
        action = QAction(label.replace('&', '&&'), MainWindow, checkable=True)
        action.setChecked(True)
        action.toggled.connect(
            lambda shown, key=key: MainWindow.set_view_filter(key, shown))
        menu.addAction(action)
        MainWindow.filter_actions[key] = action
    menu.addSeparator()
    menu.addAction(QAction('Show All', MainWindow,
                           triggered=MainWindow.show_all_view_filters))


def _build_plugins_menu(MainWindow):
    from PyQt5.QtWidgets import QMessageBox
    from plugins.manager import get_manager

    mgr = get_manager()

    # Apply any persisted enable/disable choices before drawing the menu.
    # Through set_enabled, not the attribute: the manager caches which plugins
    # tick and dispatch keyed on its enabled generation, and a plugin is told
    # (on_enabled_changed) so it can release what it holds.
    persisted_off = _disabled_from_config(MainWindow)
    for plugin in mgr.plugins:
        if mgr.plugin_package_name(plugin).lower() in persisted_off or \
                plugin.name.lower() in persisted_off:
            mgr.set_enabled(plugin, False)

    menubar = MainWindow.menuBar()

    # Insert Plugins immediately before Help
    help_action = None
    for action in menubar.actions():
        if action.text().replace("&", "") == "Help":
            help_action = action
            break

    # Drop a previously built menu, so a rebuild never leaves two "Plugins"
    # entries in the menu bar.
    for action in list(menubar.actions()):
        if action.text().replace("&", "") == "Plugins":
            menubar.removeAction(action)

    menu = QMenu("Plugins", menubar)
    if help_action:
        menubar.insertMenu(help_action, menu)
    else:
        menubar.addMenu(menu)

    if not mgr.plugins:
        act = menu.addAction("No plugins loaded")
        act.setEnabled(False)
        return

    # (plugin, "Enabled" toggle, plugin-owned actions) per submenu, re-read
    # from the live enabled state every time the menu opens. The menu is built
    # once at startup, but a plugin's state changes after that without the
    # menu being involved -- above all a level that auto-enables its plugin
    # (Big World for a map with a BigWorldSettings entity). Without the
    # refresh the toggle kept showing that plugin as off while it ran.
    rows = []

    def _sync_with_live_state():
        for plugin, toggle, actions in rows:
            on = mgr.is_enabled(plugin)
            if toggle.isChecked() != on:
                # Reflect the state; do not fire _toggle_plugin, which would
                # persist it and turn an auto-enable into a manual one.
                toggle.blockSignals(True)
                toggle.setChecked(on)
                toggle.blockSignals(False)
            for act in actions:
                act.setVisible(on)
                act.setEnabled(on)

    menu.aboutToShow.connect(_sync_with_live_state)

    for plugin in mgr.plugins:
        sub = menu.addMenu(_plugin_menu_name(plugin))

        # Plugin-owned actions sit at the very top, and are hidden outright
        # while that plugin is off rather than shown greyed out.
        # _run_plugin_menu_action refuses to call them without their plugin, so
        # a visible one is an offer the editor cannot honour -- Tidy's "Load
        # Demo map" looked available and silently did nothing.
        plugin_actions = []
        enabled = mgr.is_enabled(plugin)
        for label, callback, tooltip in [
            (label, callback, tooltip)
            for pl, label, callback, tooltip in mgr.menu_actions()
            if pl is plugin
        ]:
            act = sub.addAction(label)
            if tooltip:
                act.setToolTip(tooltip)
            act.triggered.connect(
                lambda _checked=False, p=plugin, cb=callback:
                _run_plugin_menu_action(MainWindow, p, cb))
            plugin_actions.append(act)
        if plugin_actions:
            # The separator belongs to the group: with the actions hidden it
            # would otherwise sit above "Enabled" on its own.
            plugin_actions.append(sub.addSeparator())
        for act in plugin_actions:
            act.setVisible(enabled)
            act.setEnabled(enabled)

        # Enable/disable toggle (checked = on).
        toggle = sub.addAction("Enabled")
        toggle.setCheckable(True)
        toggle.setChecked(mgr.is_enabled(plugin))
        toggle.toggled.connect(
            lambda checked, p=plugin, acts=plugin_actions:
            _toggle_plugin(MainWindow, p, checked, acts))
        rows.append((plugin, toggle, plugin_actions))
        sub.addSeparator()

        # Placement entries for this plugin's entities.
        entries = [(label, cls) for pl, label, cls in mgr.menu_entries()
                   if pl is plugin]
        if entries:
            place_hdr = sub.addAction("Add entity (at origin):")
            place_hdr.setEnabled(False)
            for label, cls in entries:
                act = sub.addAction(f"   {label}")
                act.triggered.connect(
                    lambda _checked=False, c=cls, l=label, p=plugin:
                    _place_plugin_entity(MainWindow, p, c, l))
            sub.addSeparator()

        about = sub.addAction("About…")
        about.triggered.connect(
            lambda _checked=False, p=plugin:
            QMessageBox.information(
                MainWindow, f"{_plugin_menu_name(p)} v{p.version}",
                f"{p.description or '(no description)'}\n\n"
                f"Version: {p.version}\n"
                f"Category: {p.category}\n"
                f"Place its entities from here or the 2D view's right-click "
                f"menu under Plugins ▸ {_plugin_menu_name(p)}."))



def _run_plugin_menu_action(MainWindow, plugin, callback):
    """Invoke a plugin-owned editor menu action safely."""
    if not getattr(plugin, "enabled", False):
        return
    try:
        callback(MainWindow)
    except Exception as exc:
        _log(f"plugin menu action failed for '{plugin.name}': {exc}")


#: Where the Plugins menu's "Add entity (at origin)" entries place an entity.
PLUGIN_MENU_PLACE_POS = (0.0, 40.0, 0.0)


def _place_plugin_entity(MainWindow, plugin, cls, label):
    """Place a plugin entity at the origin from the Plugins menu.

    Placement is owned by View2D (enabled check, singleton refusal, entity
    wizard, undo checkpoint and selection), so the menu goes through the same
    path as the 2D view's right-click menu rather than duplicating it.
    """
    try:
        MainWindow.view_top._place_plugin_entity(
            plugin, cls, label, list(PLUGIN_MENU_PLACE_POS))
    except Exception as exc:
        _log(f"menu placement failed for '{label}': {exc}")


def _toggle_plugin(MainWindow, plugin, enabled, menu_actions=None):
    from plugins.manager import get_manager
    get_manager().set_enabled(plugin, enabled)
    for action in menu_actions or ():
        try:
            action.setVisible(bool(enabled))
            action.setEnabled(bool(enabled))
        except Exception:
            pass
    _persist_disabled(MainWindow)
    if hasattr(MainWindow, "show_toast"):
        state = "enabled" if enabled else "disabled"
        MainWindow.show_toast(f"Plugin '{plugin.name}' {state}"
                              + ("" if enabled else " (restart to fully unload)"))


def _build_curve_menu(MainWindow, menu):
    """GtkRadiant's Curve menu, on Fio's curves (editor/curve_commands.py).
    Ctrl+I and Ctrl+T are the Select menu's keys, which invert and thicken
    when only curves are selected; they are shown here as text only."""
    from engine import patch_tools

    def add(target, label, slot, shortcut=None, tip=None):
        action = QAction(label, MainWindow)
        if shortcut:
            action.setShortcut(QKeySequence(shortcut))
        if tip:
            action.setToolTip(tip)
        action.triggered.connect(lambda _checked=False: slot())
        target.addAction(action)
        return action

    add(menu, 'Curves Panel...', MainWindow.open_curves_panel)
    menu.addSeparator()
    for keys in (('cylinder', 'dense_cylinder', 'very_dense_cylinder',
                  'square_cylinder'),
                 ('endcap', 'bevel', 'square_endcap', 'square_bevel'),
                 ('cone', 'sphere', 'dome', 'arch', 'curved_wall')):
        for kind in keys:
            add(menu, patch_tools.SHAPES[kind][0],
                lambda k=kind: MainWindow.create_curve(k),
                tip='Fills the selected brush and replaces it '
                    '(or goes ahead of the camera)')
        menu.addSeparator()
    add(menu, 'Simple Patch Mesh...', MainWindow.create_simple_patch_mesh)
    menu.addSeparator()
    insert = menu.addMenu('Insert')
    add(insert, 'Insert (2) Columns', lambda: MainWindow.resize_selected_curves(cols=1, at=0),
        'Ctrl+Shift+Num++')
    add(insert, 'Add (2) Columns', lambda: MainWindow.resize_selected_curves(cols=1))
    add(insert, 'Insert (2) Rows', lambda: MainWindow.resize_selected_curves(rows=1, at=0),
        'Ctrl+Num++')
    add(insert, 'Add (2) Rows', lambda: MainWindow.resize_selected_curves(rows=1))
    delete = menu.addMenu('Delete')
    add(delete, 'First (2) Columns', lambda: MainWindow.resize_selected_curves(cols=-1, at=0))
    add(delete, 'Last (2) Columns', lambda: MainWindow.resize_selected_curves(cols=-1),
        'Ctrl+Shift+Num+-')
    add(delete, 'First (2) Rows', lambda: MainWindow.resize_selected_curves(rows=-1, at=0))
    add(delete, 'Last (2) Rows', lambda: MainWindow.resize_selected_curves(rows=-1),
        'Ctrl+Num+-')
    menu.addSeparator()
    add(menu, 'Invert\tCtrl+I', MainWindow.invert_selected_curves)
    matrix = menu.addMenu('Matrix')
    add(matrix, 'Transpose', MainWindow.transpose_selected_curves, 'Ctrl+Shift+M')
    redisperse = matrix.addMenu('Redisperse')
    add(redisperse, 'Rows', lambda: MainWindow.redisperse_selected_curves('rows'), 'Ctrl+E')
    add(redisperse, 'Columns', lambda: MainWindow.redisperse_selected_curves('columns'))
    add(redisperse, 'Rows (Intermediate)',
        lambda: MainWindow.redisperse_selected_curves('intermediate_rows'))
    add(redisperse, 'Columns (Intermediate)',
        lambda: MainWindow.redisperse_selected_curves('intermediate_columns'))
    add(matrix, 'Space Columns Evenly',
        lambda: MainWindow.space_selected_curves_evenly('columns'))
    add(matrix, 'Space Rows Evenly',
        lambda: MainWindow.space_selected_curves_evenly('rows'))
    menu.addSeparator()
    add(menu, 'Cap Selection', MainWindow.cap_selected_curve, 'Shift+C')
    add(menu, 'Cap Texture (flat)', MainWindow.toggle_cap_texture, 'Ctrl+Shift+N')
    # Shift+6 itself is taken in MainWindow.eventFilter (layouts report it
    # as '^' or as 6), so the menu only names it.
    add(menu, 'Match Corner Texture\tShift+6', MainWindow.match_selected_curves_to_corner,
        tip="Give the selected bevel the texture of the corner it sits in, "
            "its scale and alignment continued from wall to wall")
    add(menu, 'Thicken...\tCtrl+T', MainWindow.thicken_selected_curve)
    add(menu, 'Bend Mode', MainWindow.begin_bend, 'B')


class Ui_MainWindow(object):
    def setupUi(self, MainWindow):
        MainWindow.setObjectName("MainWindow")
        
        # --- 1. Initialize Views and Editors ---
        MainWindow.view_3d = QtGameView(MainWindow)
        MainWindow.view_3d.show_triggers_as_solid = True 
        
        MainWindow.view_top = View2D(MainWindow, MainWindow, "top")
        MainWindow.view_side = View2D(MainWindow, MainWindow, "side")
        MainWindow.view_front = View2D(MainWindow, MainWindow, "front")
        MainWindow.property_editor = PropertyEditor(MainWindow)
        MainWindow.scene_hierarchy = SceneHierarchy(MainWindow)

        # --- 2. Docking Configuration ---
        MainWindow.setDockOptions(QMainWindow.AnimatedDocks | QMainWindow.AllowNestedDocks | QMainWindow.AllowTabbedDocks)
        MainWindow.setTabPosition(Qt.AllDockWidgetAreas, QTabWidget.North)
        MainWindow.setCorner(Qt.BottomLeftCorner, Qt.LeftDockWidgetArea)
        MainWindow.setCorner(Qt.BottomRightCorner, Qt.RightDockWidgetArea)

        # Scene Hierarchy Dock (Left): a narrower hierarchy with an arrow that
        # folds it into a left edge strip.
        MainWindow.scene_hierarchy_dock = SceneHierarchyDock(MainWindow.scene_hierarchy, MainWindow)
        MainWindow.scene_hierarchy_dock.setAllowedAreas(Qt.AllDockWidgetAreas)
        MainWindow.addDockWidget(Qt.LeftDockWidgetArea, MainWindow.scene_hierarchy_dock)
        # Logical pixels: useful on Retina displays too, and freely resizable.
        MainWindow.resizeDocks([MainWindow.scene_hierarchy_dock],
                               [SceneHierarchyDock.DEFAULT_WIDTH], Qt.Horizontal)

        # 3D View Dock (Center/Right)
        MainWindow.view_3d_dock = QDockWidget("3D View", MainWindow)
        MainWindow.view_3d_dock.setObjectName("View3DDock")
        MainWindow.view_3d_dock.setWidget(MainWindow.view_3d)
        MainWindow.view_3d_dock.setAllowedAreas(Qt.AllDockWidgetAreas)
        MainWindow.addDockWidget(Qt.RightDockWidgetArea, MainWindow.view_3d_dock)

        # 2D Views Dock (Right, Tabbed)
        MainWindow.right_dock = QDockWidget("2D Views", MainWindow)
        MainWindow.right_dock.setObjectName("2DViewsDock")
        MainWindow.right_dock.setMinimumWidth(470)  # its three 150px view tabs
        MainWindow.right_tabs = QTabWidget()
        MainWindow.right_tabs.addTab(MainWindow.view_top, "Top (XZ)")
        MainWindow.right_tabs.addTab(MainWindow.view_side, "Side (YZ)")
        MainWindow.right_tabs.addTab(MainWindow.view_front, "Front (XY)")
        MainWindow.right_dock.setWidget(MainWindow.right_tabs)
        MainWindow.right_dock.setAllowedAreas(Qt.AllDockWidgetAreas)
        MainWindow.addDockWidget(Qt.RightDockWidgetArea, MainWindow.right_dock)
        
        # Properties Dock (Right, Bottom) — tabbed with Debug Console
        MainWindow.debug_console = DebugConsole.get_instance(MainWindow)

        MainWindow.properties_tab_widget = QTabWidget()
        MainWindow.properties_tab_widget.setObjectName("PropertiesConsoleTabs")
        MainWindow.properties_tab_widget.tabBar().setObjectName("PropertiesConsoleTabBar")
        MainWindow.properties_tab_widget.addTab(MainWindow.property_editor, "Properties")
        MainWindow.properties_tab_widget.addTab(MainWindow.debug_console, "Debug Console")
        MainWindow.properties_tab_widget.setStyleSheet("""
            QTabWidget#PropertiesConsoleTabs::tab-bar { alignment: left; }
            QTabBar#PropertiesConsoleTabBar::tab:selected { background: #F08000; color: white; }
            QTabBar#PropertiesConsoleTabBar::tab { background: #2b2b2b; color: #ccc; padding: 6px 12px; border: 1px solid #222; }
            QTabBar#PropertiesConsoleTabBar::tab:hover { background: #5a7a82; }
        """)

        MainWindow.properties_dock = QDockWidget(" ", MainWindow)
        MainWindow.properties_dock.setObjectName("PropertiesDock")
        MainWindow.properties_dock.setWidget(MainWindow.properties_tab_widget)
        MainWindow.properties_dock.setAllowedAreas(Qt.AllDockWidgetAreas)
        toggle_action = MainWindow.properties_dock.toggleViewAction()
        toggle_action.setText("Properties/Console")
        # P shows or hides the Property editor's dock from anywhere, docks
        # and floating windows included; a text field still takes a typed
        # "p" (it claims printable keys first).
        toggle_action.setShortcut('P')
        toggle_action.setShortcutContext(Qt.ApplicationShortcut)
        toggle_action.setToolTip('Show or hide the Property editor (P)')
        MainWindow.addDockWidget(Qt.RightDockWidgetArea, MainWindow.properties_dock)

        # --- 3. Layout Adjustments ---
        MainWindow.splitDockWidget(MainWindow.view_3d_dock, MainWindow.right_dock, Qt.Horizontal)
        MainWindow.splitDockWidget(MainWindow.right_dock, MainWindow.properties_dock, Qt.Vertical)

        # 3D view and 2D views share the width equally.  resizeDocks reads
        # these as proportions rather than pixels, so the split holds at any
        # window size.
        MainWindow.resizeDocks([MainWindow.view_3d_dock, MainWindow.right_dock],
                               [50, 50], Qt.Horizontal)
        MainWindow.resizeDocks([MainWindow.right_dock, MainWindow.properties_dock], [600, 300], Qt.Vertical)

        # Tab Styling
        MainWindow.right_tabs.setStyleSheet("""
            QTabBar::tab:selected { background: #F08000; color: white; }
            QTabBar::tab { background: #2b2b2b; color: #ccc; height: 35px; min-width: 150px; padding: 0px; border: 1px solid #222; }
            QTabBar::tab:hover { background: #5a7a82; }
            QTabBar::scroller { width: 0px; }
        """)

        ## --- 4. Asset Browser Dock ---
        MainWindow.asset_browser_dock = QDockWidget("Asset Browser", MainWindow)
        MainWindow.asset_browser_dock.setObjectName("AssetBrowserDock") # Added object name for state saving
        texture_path = os.path.join(MainWindow.root_dir, "assets", "textures")
        
        MainWindow.asset_browser = AssetBrowser(texture_path, editor=MainWindow)
        MainWindow.asset_browser.main_window = MainWindow

        MainWindow.asset_browser_dock.setWidget(MainWindow.asset_browser)
        
        # CHANGED: Allow docking and set initial visibility
        MainWindow.asset_browser_dock.setAllowedAreas(Qt.AllDockWidgetAreas)
        MainWindow.asset_browser_dock.setFloating(False)
        MainWindow.asset_browser_dock.setVisible(True)

        # CHANGED: Dock logic to match screenshot (Under 3D View)
        # We add it to the Right area first (same as others) then split the 3D view vertically
        MainWindow.addDockWidget(Qt.RightDockWidgetArea, MainWindow.asset_browser_dock)
        MainWindow.splitDockWidget(MainWindow.view_3d_dock, MainWindow.asset_browser_dock, Qt.Vertical)

        # REMOVED: The manual floating window resize/center logic
        
        # Two thirds 3D view, one third browser: level with the 2D views and
        # Properties/Console split beside it.
        MainWindow.resizeDocks([MainWindow.view_3d_dock, MainWindow.asset_browser_dock], [600, 300], Qt.Vertical)

        # --- 5. Actions Definition ---
        # DEFINED BEFORE create_toolbars so it can be used there
        self.action_asset_browser = QAction(MainWindow)
        self.action_asset_browser.setObjectName("action_asset_browser")
        self.action_asset_browser.setIcon(load_icon("assets/browser.png"))
        self.action_asset_browser.setText("Asset Browser")
        self.action_asset_browser.setToolTip("Toggle Asset Browser")
        
        # --- 6. Menus and Toolbars ---
        self.create_menu_bar(MainWindow)
        self.create_toolbars(MainWindow)  # Creates Play button
        self.create_tool_toolbar(MainWindow)  # Right-hand tool strip: tools + Play last
        self.create_status_bar(MainWindow)
        # Apply widths after every dock exists, so the hierarchy starts at its
        # default rather than expanding to its maximum while docks are added.
        MainWindow.resizeDocks([MainWindow.scene_hierarchy_dock],
                               [SceneHierarchyDock.DEFAULT_WIDTH], Qt.Horizontal)
        MainWindow.resizeDocks([MainWindow.view_3d_dock, MainWindow.right_dock],
                               [50, 50], Qt.Horizontal)

    def create_menu_bar(self, MainWindow):
        menubar = MainWindow.menuBar()
        # Only style the menu-bar titles here. QMenu item styling belongs
        # exclusively to the application stylesheet: applying both local and
        # global rules to popups can leave stale selection paint on macOS.
        menubar.setStyleSheet("""
            QMenuBar::item:selected {
                background-color: #F08000;
            }
        """)
        
        MainWindow.file_menu = menubar.addMenu('File')
        edit_menu = menubar.addMenu('Edit')
        select_menu = menubar.addMenu('Select')
        view_menu = menubar.addMenu('View')
        _build_filter_menu(MainWindow, menubar.addMenu('Filter'))
        MainWindow.curve_menu = menubar.addMenu('Curve')
        MainWindow.tools_menu = menubar.addMenu('Tools')
        MainWindow.debug_menu = menubar.addMenu('Debug')
        help_menu = menubar.addMenu('Help')
        _build_plugins_menu(MainWindow)

        MainWindow.file_menu.addAction(QAction('New Map', MainWindow, shortcut='Ctrl+N', triggered=MainWindow.new_map))
        MainWindow.file_menu.addAction(QAction('&Open...', MainWindow, shortcut='Ctrl+O', triggered=MainWindow.load_level))
        MainWindow.recent_menu = MainWindow.file_menu.addMenu('Recent')
        MainWindow.file_menu.addSeparator()
        
        MainWindow.file_menu.addAction(QAction('&Save', MainWindow, shortcut='Ctrl+S', triggered=MainWindow.save_level))
        # Save As's dialog offers indented or minified JSON as file types.
        # No shortcut: Ctrl+Shift+S is View > Save Layout's.
        MainWindow.file_menu.addAction(QAction('Save &As...', MainWindow, triggered=MainWindow.save_level_as))
        MainWindow.file_menu.addSeparator()
        MainWindow.file_menu.addAction(QAction('Settings...', MainWindow, triggered=MainWindow.show_settings_dialog))
        MainWindow.file_menu.addSeparator()
        MainWindow.file_menu.addAction(QAction('Exit', MainWindow, shortcut='Ctrl+Q', triggered=MainWindow.close))

        MainWindow.undo_action = QAction(load_icon("assets/b_undo.png"), 'Undo', MainWindow)
        MainWindow.undo_action.setShortcut('Ctrl+Z')
        MainWindow.undo_action.setObjectName('undo_action')
        MainWindow.undo_action.setToolTip("Undo last action")
        MainWindow.undo_action.triggered.connect(MainWindow.undo)
        edit_menu.addAction(MainWindow.undo_action)
        
        MainWindow.redo_action = QAction(load_icon("assets/b_redo.png"), 'Redo', MainWindow)
        MainWindow.redo_action.setShortcut('Ctrl+Y')
        MainWindow.redo_action.setObjectName('redo_action')
        MainWindow.redo_action.setToolTip("Redo last action")
        MainWindow.redo_action.triggered.connect(MainWindow.redo)
        edit_menu.addAction(MainWindow.redo_action)

        MainWindow.copy_action = QAction('Copy', MainWindow)
        MainWindow.copy_action.setShortcut('Ctrl+C')
        MainWindow.copy_action.setToolTip('Copy the selected brush or objects')
        MainWindow.copy_action.triggered.connect(MainWindow.copy_selection)
        edit_menu.addAction(MainWindow.copy_action)

        MainWindow.paste_action = QAction('Paste', MainWindow)
        MainWindow.paste_action.setShortcut('Ctrl+V')
        MainWindow.paste_action.setToolTip('Paste the copied brush or objects')
        MainWindow.paste_action.triggered.connect(MainWindow.paste_selection)
        edit_menu.addAction(MainWindow.paste_action)

        edit_menu.addSeparator()
        edit_menu.addAction(QAction('Hide Selected', MainWindow, shortcut='H', triggered=MainWindow.hide_selected_brush))
        edit_menu.addAction(QAction('Unhide All', MainWindow, shortcut='Shift+H', triggered=MainWindow.unhide_all_brushes))

        edit_menu.addSeparator()
        colours_action = QAction('Colours…', MainWindow)
        colours_action.setToolTip("Customise the grid's colours and the floating windows' "
                                  "(SysMon, the pause menu)")
        colours_action.triggered.connect(MainWindow.open_colours_dialog)
        edit_menu.addAction(colours_action)
        MainWindow.colours_action = colours_action

        # --- Select menu: component modes + Radiant-style area selections ---
        MainWindow.component_mode_actions = {}
        component_group = QActionGroup(MainWindow)
        component_group.setExclusive(True)
        for mode, label, shortcut in (
                ('object', 'Object Mode', 'Shift+O'),
                ('vertex', 'Vertex Mode', 'Shift+V'),
                ('edge', 'Edge Mode', 'Shift+E'),
                ('face', 'Face Mode (geometry)', 'Shift+F')):
            action = QAction(label, MainWindow, checkable=True)
            action.setChecked(mode == 'object')
            action.setShortcut(shortcut)
            action.triggered.connect(
                lambda _checked, m=mode: MainWindow.set_component_mode(m))
            component_group.addAction(action)
            select_menu.addAction(action)
            MainWindow.component_mode_actions[mode] = action

        select_menu.addSeparator()
        MainWindow.surface_inspector_action = QAction(
            'Surface Inspector…', MainWindow)
        # T is the primary key; Shift+S is kept as Radiant's own binding.
        MainWindow.surface_inspector_action.setShortcuts(
            [QKeySequence('T'), QKeySequence('Shift+S')])
        # T must work from every editor child, including OpenGL views and
        # docked/floating panels.  WindowShortcut is the correct scope for a
        # MainWindow action; WidgetWithChildrenShortcut is too narrow once
        # focus moves through Qt's dock/toolbar hierarchy.
        MainWindow.surface_inspector_action.setShortcutContext(
            Qt.WindowShortcut)
        MainWindow.surface_inspector_action.setToolTip(
            'Texture the hovered face, or the selected brush (T)')
        MainWindow.surface_inspector_action.triggered.connect(
            MainWindow.toggle_surface_inspector)
        select_menu.addAction(MainWindow.surface_inspector_action)

        _build_curve_menu(MainWindow, MainWindow.curve_menu)

        select_menu.addSeparator()
        cycle_action = QAction('Cycle Tool / Component Mode', MainWindow, shortcut='Q')
        cycle_action.setToolTip('Step Select -> Brush -> Vertex -> Edge -> Face')
        cycle_action.triggered.connect(MainWindow.cycle_component_mode)
        select_menu.addAction(cycle_action)

        select_menu.addSeparator()
        for label, slot, shortcut, tip in (
                ('Select Touching', MainWindow.select_touching_or_thicken, 'Ctrl+T',
                 'Select everything whose bounds touch the selected brush '
                 '(with only curves selected: Thicken)'),
                ('Select Inside', MainWindow.select_inside_or_invert, 'Ctrl+I',
                 'Select everything wholly inside the selected brush '
                 '(the brush is consumed; with only curves selected: Invert)'),
                ('Select Partial Tall', MainWindow.select_partial_tall,
                 'Ctrl+Shift+T',
                 'Select everything crossing the brush\'s column in the active '
                 '2D view, at any depth'),
                ('Select Complete Tall', MainWindow.select_complete_tall,
                 'Ctrl+Shift+I',
                 'Select everything wholly within the brush\'s column in the '
                 'active 2D view')):
            action = QAction(label, MainWindow, shortcut=shortcut)
            action.setToolTip(tip)
            action.triggered.connect(slot)
            select_menu.addAction(action)

        view_menu.addActions([
            MainWindow.scene_hierarchy_dock.toggleViewAction(),
            MainWindow.view_3d_dock.toggleViewAction(), 
            MainWindow.right_dock.toggleViewAction(), 
            MainWindow.properties_dock.toggleViewAction()
        ])
        
        view_menu.addSeparator()

        # Draw the editor's 3D view as HD_High draws Play, so the
        # PlayerStart's HD Sky can be tuned in place. Only with HD_High.
        MainWindow.action_hd_preview = QAction('HD preview', MainWindow)
        MainWindow.action_hd_preview.setCheckable(True)
        MainWindow.action_hd_preview.setChecked(True)
        MainWindow.action_hd_preview.setToolTip(
            'With the HD_High renderer (Settings > Display > Renderer): draw the '
            'editor\'s 3D view in HD. Play mode is always drawn in HD.')
        MainWindow.action_hd_preview.triggered.connect(MainWindow.set_hd_preview)
        view_menu.addAction(MainWindow.action_hd_preview)

        def sync_hd_preview():
            renderer = getattr(MainWindow.view_3d, 'renderer', None)
            available = bool(getattr(renderer, 'hd', False))
            MainWindow.action_hd_preview.setEnabled(available)
            MainWindow.action_hd_preview.setChecked(
                available and bool(MainWindow.view_3d.hd_preview))
        view_menu.aboutToShow.connect(sync_hd_preview)

        view_menu.addSeparator()
        
        view_menu.addAction(self.action_asset_browser)

        # The same choices as right-clicking blank space in the Asset Browser.
        thumbnail_menu = view_menu.addMenu('Thumbnail Size')
        thumbnail_group = QActionGroup(thumbnail_menu)
        MainWindow.thumbnail_size_actions = {}
        for name in THUMBNAIL_SIZES:
            action = thumbnail_menu.addAction(name.capitalize())
            action.setCheckable(True)
            thumbnail_group.addAction(action)
            action.triggered.connect(
                lambda _checked, name=name: MainWindow.asset_browser.set_thumbnail_size(name))
            MainWindow.thumbnail_size_actions[name] = action

        def sync_thumbnail_menu():
            for name, action in MainWindow.thumbnail_size_actions.items():
                action.setChecked(name == MainWindow.asset_browser.thumbnail_size)
        thumbnail_menu.aboutToShow.connect(sync_thumbnail_menu)
        sync_thumbnail_menu()

        MainWindow.surface_inspector_view_action = QAction(
            'Surface Inspector (T)', MainWindow)
        MainWindow.surface_inspector_view_action.setToolTip(
            'Show or hide the Surface Inspector (T)')
        MainWindow.surface_inspector_view_action.triggered.connect(
            MainWindow.toggle_surface_inspector)
        view_menu.addAction(MainWindow.surface_inspector_view_action)

        MainWindow.visgroups_view_action = QAction(
            'Visgroups / Cordon', MainWindow, checkable=True)
        MainWindow.visgroups_view_action.setToolTip(
            'Show or hide the Visgroups & Cordon window (also the eye on the toolbar)')
        MainWindow.visgroups_view_action.triggered.connect(
            MainWindow.set_visgroups_window_visible)
        view_menu.addAction(MainWindow.visgroups_view_action)

        MainWindow.connection_links_action = QAction(
            'Connection Links', MainWindow, checkable=True)
        MainWindow.connection_links_action.setChecked(
            getattr(MainWindow, 'show_logic_links', True))
        MainWindow.connection_links_action.setToolTip(
            'Show I/O connection links in the editor views (F1)')
        MainWindow.connection_links_action.triggered.connect(
            MainWindow.set_connection_links_enabled)
        view_menu.addAction(MainWindow.connection_links_action)

        MainWindow.show_whole_world_action = QAction(
            'Show whole world', MainWindow, checkable=True)
        MainWindow.show_whole_world_action.setChecked(
            MainWindow.config.getboolean('Display', 'show_whole_world', fallback=True))
        MainWindow.show_whole_world_action.setToolTip(
            "Big World maps: load every editor cell. Clear to stream cells "
            "around the 3D camera.")
        MainWindow.show_whole_world_action.triggered.connect(
            MainWindow.set_show_whole_world)
        view_menu.addAction(MainWindow.show_whole_world_action)

        view_menu.addSeparator()
        MainWindow.save_layout_action = QAction("Save Layout", MainWindow)
        MainWindow.save_layout_action.setShortcut(QKeySequence(
            MainWindow.config.get('Controls', 'save_layout', fallback='Ctrl+Shift+S')))
        MainWindow.save_layout_action.triggered.connect(MainWindow.save_layout)
        view_menu.addAction(MainWindow.save_layout_action)
        
        MainWindow.restore_layout_action = QAction("Restore Layout", MainWindow)
        MainWindow.restore_layout_action.triggered.connect(MainWindow.restore_layout)
        view_menu.addAction(MainWindow.restore_layout_action)
        
        MainWindow.reset_layout_action = QAction("Reset Layout", MainWindow)
        MainWindow.reset_layout_action.triggered.connect(MainWindow.reset_layout)
        view_menu.addAction(MainWindow.reset_layout_action)

        # --- Debug Menu Actions ---

        # PLAY, first in the menu: what the toolbar's Play / Stop button
        # does, and named STOP while a Play is running
        # (MainWindow.update_play_button_color). F5 stays the button's.
        MainWindow.play_action = QAction('PLAY', MainWindow)
        MainWindow.play_action.setToolTip(
            "Drop in and play, or stop the Play that is running (F5)")
        MainWindow.play_action.triggered.connect(
            lambda _checked=False: MainWindow.enter_play_mode())
        MainWindow.debug_menu.addAction(MainWindow.play_action)
        MainWindow.debug_menu.addSeparator()

        MainWindow.system_monitor_action = QAction(
            'Sysmon (F3)', MainWindow, checkable=True)
        MainWindow.system_monitor_action.setShortcut('F3')
        MainWindow.system_monitor_action.setChecked(
            MainWindow.view_3d.sysmon.is_active())
        MainWindow.system_monitor_action.triggered.connect(
            MainWindow.toggle_system_monitor)
        MainWindow.debug_menu.addAction(MainWindow.system_monitor_action)

        MainWindow.position_action = QAction('Position (Ctrl+P)', MainWindow)
        MainWindow.position_action.setShortcut('Ctrl+P')
        # Anywhere in the application, docks and floating windows included; a
        # text field still takes a typed "p" (it claims printable keys first).
        MainWindow.position_action.setShortcutContext(Qt.ApplicationShortcut)
        MainWindow.position_action.setToolTip(
            'Open the live camera-position window (Ctrl+P, or the console\'s pos)')
        MainWindow.position_action.triggered.connect(
            MainWindow.view_3d.show_pos_window)
        MainWindow.debug_menu.addAction(MainWindow.position_action)

        # --- Tools Menu Actions ---

        autocaulk_action = QAction("Autocaulk", MainWindow)
        autocaulk_action.setToolTip("Apply nodraw to all invisible brush faces")
        autocaulk_action.triggered.connect(MainWindow.autocaulk)
        MainWindow.tools_menu.addAction(autocaulk_action)

        MainWindow.cutscene_wizard_action = QAction('Cutscenes...', MainWindow)
        MainWindow.cutscene_wizard_action.setShortcut('Ctrl+Shift+C')
        MainWindow.cutscene_wizard_action.setToolTip('Author a camera-and-actor cutscene from the 3D view')
        MainWindow.cutscene_wizard_action.triggered.connect(MainWindow.open_cutscene_wizard)
        MainWindow.tools_menu.addAction(MainWindow.cutscene_wizard_action)

        MainWindow.logic_graph_action = QAction('Logic Graph Editor…', MainWindow)
        MainWindow.logic_graph_action.setShortcut('Ctrl+L')
        MainWindow.logic_graph_action.setToolTip('Open the visual I/O node graph editor')
        MainWindow.logic_graph_action.triggered.connect(MainWindow.open_logic_graph)

        MainWindow.logic_wizard_action = QAction('Logic Wizard…', MainWindow)
        MainWindow.logic_wizard_action.setShortcut('Ctrl+Shift+W')
        MainWindow.logic_wizard_action.setToolTip('Guided setup for common I/O scenarios')
        MainWindow.logic_wizard_action.triggered.connect(MainWindow.open_logic_wizard)

        MainWindow.project_overview_action = QAction('Project Overview…', MainWindow)
        MainWindow.project_overview_action.setToolTip(
            'What this map contains: brushes, movers, lights, monsters, '
            'connections, and when it was created and last saved')
        MainWindow.project_overview_action.triggered.connect(
            MainWindow.open_project_overview)

        MainWindow.validate_action = QAction('Validate All Connections…', MainWindow)
        MainWindow.validate_action.setToolTip(
            'Check every connection for a missing target, or an input or output '
            'the entity type does not have')
        MainWindow.validate_action.triggered.connect(MainWindow.validate_io_connections)

        MainWindow.terrain_action = QAction('Terrain Generator…', MainWindow)
        MainWindow.terrain_action.setToolTip('Open the terrain editor (low‑poly terrain generator)')
        MainWindow.terrain_action.triggered.connect(MainWindow.open_terrain_editor)

        MainWindow.procedural_action = QAction('Procedural Map Generator…', MainWindow)
        MainWindow.procedural_action.triggered.connect(MainWindow.show_procedural_map_generator)
        
        MainWindow.item_editor_action = QAction('Custom Items…', MainWindow)
        MainWindow.item_editor_action.setToolTip(
            'Define the two custom item slots: weapons or pickups, with their sprites')
        MainWindow.item_editor_action.triggered.connect(MainWindow.open_item_editor)
        MainWindow.tools_menu.addAction(MainWindow.item_editor_action)
        MainWindow.tools_menu.addAction(MainWindow.logic_graph_action)
        MainWindow.tools_menu.addAction(MainWindow.logic_wizard_action)
        # How the open map's textures get their material maps under HD_High.
        MainWindow.hd_readiness_action = QAction('HD Readiness Report...', MainWindow)
        MainWindow.hd_readiness_action.setToolTip(
            'List each texture the open map uses and where its HD material maps '
            'come from: hand-made, generated and committed, or generated at load.')

        def _show_hd_readiness():
            from editor.hd_readiness import show_report
            show_report(MainWindow)
        MainWindow.hd_readiness_action.triggered.connect(_show_hd_readiness)
        MainWindow.tools_menu.addAction(MainWindow.hd_readiness_action)
        MainWindow.tools_menu.addSeparator()
        MainWindow.tools_menu.addAction(MainWindow.terrain_action)
        MainWindow.tools_menu.addAction(MainWindow.procedural_action)
        MainWindow.decal_tool_action = QAction('Decal Tool', MainWindow, checkable=True)
        MainWindow.decal_tool_action.setToolTip(
            'Place decals from textures/decals on any surface in the 3D view; '
            'Shift-click to select, drag or nudge them (as terrain stamps)')
        MainWindow.decal_tool_action.triggered.connect(MainWindow.toggle_decal_tool)
        MainWindow.tools_menu.addAction(MainWindow.decal_tool_action)
        MainWindow.tools_menu.addSeparator()

        # Debug Tables is deliberately lazy: importing/constructing the
        # numerical instrument happens only after the user asks for it.
        MainWindow.debug_tables_action = QAction("Debug Tables", MainWindow)
        MainWindow.debug_tables_action.setToolTip(
            "Live RenderTable / EntityTable numerical instrument panel")
        def _open_debug_tables():
            from tools.debug_tables import show_debug_tables
            show_debug_tables(MainWindow)
        MainWindow.debug_tables_action.triggered.connect(_open_debug_tables)
        MainWindow.debug_menu.addAction(MainWindow.project_overview_action)
        MainWindow.debug_menu.addAction(MainWindow.validate_action)
        MainWindow.debug_menu.addSeparator()
        MainWindow.debug_menu.addAction(MainWindow.debug_tables_action)

        view_menu.addSeparator()
        toggle_triggers_action = QAction('Opaque Triggers', MainWindow, checkable=True)
        toggle_triggers_action.setChecked(MainWindow.view_3d.show_triggers_as_solid)
        toggle_triggers_action.triggered.connect(MainWindow.toggle_trigger_display)
        view_menu.addAction(toggle_triggers_action)

        modern_action = QAction('Modern (Shaders)', MainWindow, checkable=True, checked=True)
        immediate_action = QAction('Immediate (Legacy)', MainWindow, checkable=True)
        modern_action.triggered.connect(lambda: MainWindow.set_render_mode("Modern (Shaders)"))
        immediate_action.triggered.connect(lambda: MainWindow.set_render_mode("Immediate (Legacy)"))

        keys_action = QAction('Keys...', MainWindow, triggered=MainWindow.show_shortcuts_window)
        keys_action.setToolTip("List every keyboard shortcut, including your own bindings")
        help_menu.addAction(keys_action)
        help_menu.addAction(QAction('About', MainWindow, triggered=MainWindow.show_about))

    def create_toolbars(self, MainWindow):
        icon_size_val, _length = toolbar_metrics(MainWindow.config)

        MainWindow.play_button = RotatablePlayButton(
            load_icon("assets/b_test.png"), "Play", MainWindow)
        MainWindow.play_button.setIconSize(QSize(icon_size_val, icon_size_val))
        MainWindow.play_button.setToolTip("Drop in and play (F5)")
        MainWindow.play_button.setShortcut("f5")
        MainWindow.play_button.clicked.connect(MainWindow.enter_play_mode)

        current_font = MainWindow.play_button.font()
        # Keep enlarged editor text inside the fixed toolbar button too.
        # The stylesheet supplies the Play action's bold emphasis.
        MainWindow.play_button.setFont(current_font)
        MainWindow.play_button.setStyleSheet("""
            QPushButton {
                background-color: #22b14c;
                color: white;
                font-weight: bold;
                border: 1px solid #1a8f3d;
                border-radius: 0px;
                padding: 5px 15px;
                min-width: 0px;
            }
            QPushButton:hover {
                background-color: #28d157;
            }
            QPushButton:pressed {
                background-color: #1a8f3d;
            }
        """)

    def create_tool_toolbar(self, MainWindow):
        """One tool strip, down the right edge by default (it can be dragged
        to the top or bottom): all editing tools, then Play."""
        tool_toolbar = QToolBar("Tools")
        tool_toolbar.setObjectName("ToolToolbar")
        tool_toolbar.setMovable(True)
        tool_toolbar.setFloatable(True)
        tool_toolbar.setAllowedAreas(
            Qt.TopToolBarArea | Qt.BottomToolBarArea | Qt.RightToolBarArea)
        tool_toolbar.setOrientation(Qt.Vertical)
        MainWindow.addToolBar(Qt.RightToolBarArea, tool_toolbar)
        # Kept so Settings > Editor > Tooltips can reach its buttons.
        MainWindow.tool_toolbar = tool_toolbar
        # A toolbar resize can change available room without a window resize
        # (orientation, docking, macOS window geometry, status bar changes).
        tool_toolbar.installEventFilter(MainWindow)

        icon_size_val, play_length = toolbar_metrics(MainWindow.config)
        # Read back by MainWindow.apply_toolbar_button_size when the setting
        # changes, so a resize needs no restart.
        MainWindow._toolbar_icon_size = icon_size_val
        MainWindow._play_button_length = play_length

        #: The strip under a toggle button when it is off.
        strip_off_color = "#555"

        def make_btn(icon, tip, on_click=None, checkable=False, checked=False,
                     shortcut=None, styled=False, bottom_color=None,
                     toggle_strip=False):
            """One toolbar button.

            ``toggle_strip`` makes the strip underneath the state, rather than
            an outline around the whole button: grey when off, the group's
            colour when on.  It is what the base-tool group and the grid switch
            use, so a lit strip there means one thing -- this is the tool that
            is active.  A plain ``bottom_color`` with no ``toggle_strip`` keeps
            the strip permanently on, which is what groups the non-checkable
            action buttons by colour.
            """
            b = QPushButton()
            b.setProperty("toolbar_icon_button", True)
            b.setIcon(load_icon(icon))
            b.setIconSize(QSize(icon_size_val, icon_size_val))
            
            # Width: icon + 2px left/right borders + 2px padding
            # Height: icon + 1px top border + 3px bottom border + 4px bottom padding
            b.setFixedSize(icon_size_val + 4, icon_size_val + 8)
            b.setToolTip(tip)
            
            if checkable:
                b.setCheckable(True)
                b.setChecked(checked)
            if shortcut:
                b.setShortcut(shortcut)
            # A toolbar button never takes the keyboard focus from a click or
            # its shortcut: a checkable one fired by its shortcut would (Qt),
            # taking it from the 3D view mid-flight -- Shift+A, run and
            # strafe left, ending mouse look. One with no shortcut (Room,
            # Hollow, Subtract) has no other keyboard path, so Tab still
            # reaches it (TabFocus: never by a click, nor by a shortcut).
            b.setFocusPolicy(Qt.NoFocus if shortcut else Qt.TabFocus)
                
            # Hovering lights the button in its group's strip colour, so the
            # highlight says which group the button belongs to.
            hover_color = bottom_color or "#3a3a3a"
            if toggle_strip and bottom_color:
                b.setStyleSheet(f"""
                    QPushButton {{
                        min-width: 0px;
                        background-color: #111111;
                        border: 1px solid #333;
                        border-bottom: 3px solid {strip_off_color};
                        padding: 0px;
                        padding-bottom: 4px;
                    }}
                    QPushButton:hover {{
                        background-color: {hover_color};
                    }}
                    QPushButton:checked {{
                        background-color: #2b2b2b;
                        border: 1px solid #333;
                        border-bottom: 3px solid {bottom_color};
                    }}
                    QPushButton:checked:hover {{
                        background-color: {hover_color};
                    }}
                """)
            elif styled or bottom_color:
                border_bottom = f"border-bottom: 3px solid {bottom_color};" if bottom_color else "border-bottom: 1px solid #333;"
                
                b.setStyleSheet(f"""
                    QPushButton {{
                        min-width: 0px;
                        background-color: #111111; 
                        border: 1px solid #333;
                        {border_bottom}
                        padding: 0px;
                        padding-bottom: 4px;
                    }}
                    QPushButton:hover {{
                        background-color: {hover_color};
                    }}
                    QPushButton:checked {{
                        background-color: #2b2b2b;
                        border: 1px solid #F08000;
                        {border_bottom}
                    }}
                    QPushButton:checked:hover {{
                        background-color: {hover_color};
                    }}
                """)
                
            if on_click is not None:
                if checkable:
                    b.toggled.connect(on_click)
                else:
                    b.clicked.connect(on_click)
            tool_toolbar.addWidget(b)
            return b

        # --- Base tools: Select + Box (Orange Strip) ---
        group_1_color = "#F08000" 
        # Shift+S belongs to the Surface Inspector (Radiant's binding, and what
        # a mapper reaches for far more often); the Select tool takes Shift+A.
        MainWindow.select_tool_btn = make_btn(
            "assets/select.png",
            "Select tool (1 or Shift+A)\n"
            "Drag a box to marquee-select; click empty space to deselect",
            on_click=lambda: MainWindow.set_tool_mode('select'),
            checkable=True, checked=MainWindow.tool_mode == 'select',
            shortcut="Shift+A", bottom_color=group_1_color,
            toggle_strip=True)

        MainWindow.brush_tool_btn = make_btn(
            "assets/box.png",
            "Brush tool (2 or Shift+B)\n"
            "Drag in a 2D view to create geometry\n"
            "(Shift+click selects a brush)",
            on_click=lambda: MainWindow.set_tool_mode('brush'),
            checkable=True, checked=MainWindow.tool_mode == 'brush',
            shortcut="Shift+B", bottom_color=group_1_color,
            toggle_strip=True)

        # --- Component modes: drag the brush itself, not just move it ---
        # Checkable and mutually exclusive with each other; unchecking the
        # active one drops back to object mode, so the strip reads as
        # "object / vertex / edge / face" the way Radiant's does.
        def component_mode_toggle(mode):
            def _on_toggle(checked):
                MainWindow.set_component_mode(mode if checked else 'object')
            return _on_toggle

        MainWindow.vertex_mode_btn = make_btn(
            "assets/comp_vertex.png",
            "Vertex mode (3 or Shift+V)\n"
            "Drag a corner of the selected brush",
            on_click=component_mode_toggle('vertex'),
            checkable=True, bottom_color=group_1_color, toggle_strip=True)
        MainWindow.edge_mode_btn = make_btn(
            "assets/comp_edge.png",
            "Edge mode (4 or Shift+E)\n"
            "Drag an edge of the selected brush",
            on_click=component_mode_toggle('edge'),
            checkable=True, bottom_color=group_1_color, toggle_strip=True)
        MainWindow.face_mode_btn = make_btn(
            "assets/comp_face.png",
            "Face mode (5 or Shift+F)\n"
            "Drag a face to move its plane; Ctrl-drag shears it",
            on_click=component_mode_toggle('face'),
            checkable=True, bottom_color=group_1_color, toggle_strip=True)

        tool_toolbar.addSeparator()

        # --- Editing actions (Green Strip) ---
        group_2_color = "#22b14c"
        make_btn("assets/room.png", "Room (Hollow + Lights)",
                 on_click=MainWindow.create_room_from_brush, bottom_color=group_2_color)
        make_btn("assets/hollow.png", "Hollow",
                 on_click=MainWindow.hollow_selected_brush, bottom_color=group_2_color)
        make_btn("assets/clone.png", "Clone",
                 on_click=MainWindow.clone_selected_object, bottom_color=group_2_color)

        # The Rotate tool has no toolbar button; Shift+R still switches it
        # on and off (hold and drag in a 2D view to spin the selection), and
        # a toast says which.
        MainWindow.rotate_shortcut = QShortcut(QKeySequence("Shift+R"), MainWindow)
        # Named, so Help > Keys lists it (shortcuts._from_qshortcuts): with
        # the toolbar button gone this key is the only way into rotate mode.
        MainWindow.rotate_shortcut.setObjectName("Rotate mode on / off")
        MainWindow.rotate_shortcut.activated.connect(
            lambda: MainWindow.set_rotate_mode(not MainWindow.rotate_mode))

        make_btn("assets/subtract.png", "Subtract",
                 on_click=MainWindow.perform_subtraction, bottom_color=group_2_color)
        MainWindow.scissor_btn = make_btn(
            "assets/scissor.png",
            "Scissor / Clip (X)\n"
            "Click two points, Enter cuts and keeps one side\n"
            "Shift+Enter splits the brush in two, keeping both",
            on_click=MainWindow.toggle_clip_mode,
            checkable=True, shortcut="X", bottom_color=group_2_color)

        # --- Procedural / View actions (Blue Strip) ---
        group_3_color = "#00A2E8"

        tool_toolbar.addSeparator()

        terrain_menu = QMenu(MainWindow)
        terrain_menu.addAction(MainWindow.terrain_action)
        terrain_menu.addAction(MainWindow.procedural_action)
        MainWindow.cutscenes_btn = make_btn(
            "assets/sprites/logic_camera.png", "Cutscenes",
            on_click=MainWindow.open_cutscene_wizard, checkable=True,
            checked=False, bottom_color=group_3_color, toggle_strip=True)
        MainWindow.cutscenes_btn.setChecked(False)
        MainWindow.cutscenes_btn.clicked.connect(
            lambda: MainWindow.cutscenes_btn.setChecked(
                getattr(MainWindow, "_cutscene_wizard_active", False)))

        terrain_btn = make_btn("assets/terrain.png", "Procedural Tools", bottom_color=group_3_color)
        terrain_btn.clicked.connect(lambda: terrain_menu.popup(
            terrain_btn.mapToGlobal(terrain_btn.rect().bottomLeft())))

        MainWindow.curves_btn = make_btn(
            "assets/curves.png", "Curves\nMake and edit curved surfaces (patches)",
            on_click=MainWindow.open_curves_panel, bottom_color=group_3_color)


        MainWindow.visgroups_btn = make_btn(
            "assets/eye.png", "Visgroups & Cordon",
            on_click=MainWindow.set_visgroups_window_visible,
            checkable=True, checked=False, bottom_color=group_3_color,
            toggle_strip=True)

        MainWindow.grid_btn = make_btn(
            "assets/b_grid.png", "Toggle 3D Grid (G)",
            on_click=MainWindow.toggle_grid,
            checkable=True, checked=True, bottom_color=group_3_color,
            toggle_strip=True)

        tool_toolbar.addSeparator()
        tool_toolbar.addWidget(MainWindow.play_button)

        def sync_play_button_orientation(orientation):
            vertical = orientation == Qt.Vertical
            # The real MainWindow uses RotatablePlayButton. Keep the toolbar
            # builder tolerant of lightweight test/fake windows too.
            if hasattr(MainWindow.play_button, "set_vertical"):
                MainWindow.play_button.set_vertical(vertical)
            icon = MainWindow._toolbar_icon_size
            length = MainWindow._play_button_length
            if vertical:
                MainWindow.play_button.setFixedSize(icon + 16, length)
            else:
                MainWindow.play_button.setFixedSize(length, icon + 16)

        MainWindow._sync_play_button = sync_play_button_orientation
        tool_toolbar.orientationChanged.connect(sync_play_button_orientation)
        tool_toolbar.orientationChanged.connect(
            lambda _orientation: MainWindow.apply_toolbar_button_size())
        tool_toolbar.topLevelChanged.connect(
            lambda _floating: MainWindow.apply_toolbar_button_size())
        sync_play_button_orientation(tool_toolbar.orientation())
        # Set the initial fit before Qt records the default dock arrangement.
        MainWindow.apply_toolbar_button_size()

        # Capture this exact arrangement once.  View > Reset Layout restores
        # this Qt state instead of trying to reconstruct a nested dock tree
        # after the user has moved/floated panels around.
        # The tool strip as a Dock, when [Display] ToolbarZoom asks.
        from editor.toolbar_zoom import ToolbarZoom, wanted as zoom_wanted
        MainWindow.toolbar_zoom = ToolbarZoom(
            MainWindow, MainWindow.tool_toolbar, MainWindow.play_button)
        MainWindow.toolbar_zoom.set_enabled(zoom_wanted(MainWindow.config))

        # A floating panel docks only while Shift is held, so it stays where
        # it is put (editor/dock_floating.py).
        from editor.dock_floating import FloatingDockGuard
        MainWindow._floating_dock_guard = FloatingDockGuard(MainWindow)
        MainWindow._default_layout_state = QByteArray(
            MainWindow.saveState(LAYOUT_VERSION))

    def create_status_bar(self, MainWindow):
        status_bar = QStatusBar()
        MainWindow.setStatusBar(status_bar)
        bottom_widget = QWidget()
        bottom_layout = QHBoxLayout(bottom_widget)
        bottom_layout.setContentsMargins(10, 2, 10, 2)
        # The gap between one label-and-box group and the next.
        BAR_GAP = 8
        
        MainWindow.grid_size_spinbox = PowerOfTwoSpinBox()
        MainWindow.grid_size_spinbox.setRange(2, 128)
        MainWindow.grid_size_spinbox.setValue(16)
        MainWindow.grid_size_spinbox.valueChanged.connect(MainWindow.set_grid_size)
        
        MainWindow.world_size_spinbox = PowerOfTwoSpinBox()
        MainWindow.world_size_spinbox.setRange(512, 16384)
        MainWindow.world_size_spinbox.setValue(1024)
        MainWindow.world_size_spinbox.valueChanged.connect(MainWindow.set_world_size)
        
        # The snap step is not on the bar (the [ and ] keys change it); the
        # box stays, hidden, as the one place the step is kept.
        MainWindow.grid_size_spinbox.setParent(bottom_widget)
        MainWindow.grid_size_spinbox.hide()

        bottom_layout.addSpacing(BAR_GAP)
        bottom_layout.addWidget(QLabel("Grid Size:"))
        bottom_layout.addWidget(MainWindow.world_size_spinbox)
        
        # 2. Mid-aligned Controls
        MainWindow.display_mode_combobox = QComboBox()
        MainWindow.display_mode_combobox.addItems(["Wireframe", "Solid Lit", "Textured", "Overlay"])
        MainWindow.display_mode_combobox.setCurrentText("Textured")
        MainWindow.display_mode_combobox.currentTextChanged.connect(MainWindow.set_brush_display_mode)
        
        bottom_layout.addSpacing(BAR_GAP)
        bottom_layout.addWidget(QLabel("Cull Dist:"))
        MainWindow.cull_dist_spinbox = QSpinBox()
        # Range mirrors engine.view_distance's supported span so the spinbox
        # and the r_viewdistance console command cannot disagree about what is
        # settable.
        MainWindow.cull_dist_spinbox.setRange(int(MIN_VIEW_DISTANCE), int(MAX_VIEW_DISTANCE))
        MainWindow.cull_dist_spinbox.setValue(int(DEFAULT_VIEW_DISTANCE))
        MainWindow.cull_dist_spinbox.setSingleStep(250)
        MainWindow.cull_dist_spinbox.setToolTip(
            "Maximum render distance. Nothing is drawn beyond it, and the fog "
            "fades geometry out before the clip so there is no pop-out.\n"
            "Updates live. Console: r_viewdistance / cullfogdist / "
            "cullfogdistance / r_fogdistance / r_fogdensity / r_fogcolor.")
        MainWindow.cull_dist_spinbox.valueChanged.connect(MainWindow.set_cull_distance)
        bottom_layout.addWidget(MainWindow.cull_dist_spinbox)

        bottom_layout.addSpacing(BAR_GAP)
        bottom_layout.addWidget(QLabel("Display:"))
        bottom_layout.addWidget(MainWindow.display_mode_combobox)

        # Camera mode (native): First Person vs Overhead (top-down).
        MainWindow.camera_mode_combobox = QComboBox()
        MainWindow.camera_mode_combobox.addItems(["First Person", "Overhead"])
        MainWindow.camera_mode_combobox.setCurrentText("First Person")
        MainWindow.camera_mode_combobox.setToolTip(
            "Play-mode camera. 'Overhead' is a top-down view (GTA 1 / Alien Swarm style).")
        MainWindow.camera_mode_combobox.currentTextChanged.connect(MainWindow.set_camera_mode)

        bottom_layout.addSpacing(BAR_GAP)
        bottom_layout.addWidget(QLabel("Cam:"))
        bottom_layout.addWidget(MainWindow.camera_mode_combobox)

        # The renderer: the same [Renderer] renderer setting as Settings >
        # Display > Renderer, so the two always show one choice.
        # Every registered renderer: Classic, HD_High and any added later
        # (editor/renderer_choice.py), listed again each time it opens.
        from editor.renderer_choice import RendererComboBox
        MainWindow.renderer_combobox = RendererComboBox(on_refilled=snug_width)
        MainWindow.renderer_combobox.setToolTip(
            "The renderer (also Settings > Display > Renderer). Classic is Fio's "
            "original renderer; HD_High is physically based (sun, sky, HDR);\n"
            "any other renderer added to Fio is listed here too.\n"
            "Changes at once; a renderer that cannot start or draw leaves the "
            "current one drawing.\nLow-power Mode always draws with Classic.")
        MainWindow.renderer_combobox.currentIndexChanged.connect(
            MainWindow.set_renderer_from_bar)
        bottom_layout.addSpacing(BAR_GAP)
        bottom_layout.addWidget(QLabel("Renderer:"))
        bottom_layout.addWidget(MainWindow.renderer_combobox)
        MainWindow.sync_renderer_combobox()

        # Snug: each box as wide as its widest value (a spin box) or option
        # (a dropdown) needs, rather than whatever the layout hands it.
        for box in (MainWindow.world_size_spinbox,
                    MainWindow.cull_dist_spinbox, MainWindow.display_mode_combobox,
                    MainWindow.camera_mode_combobox, MainWindow.renderer_combobox):
            snug_width(box)

        # --- EXPANDING NOTIFICATION AREA (FAR RIGHT) ---
        # Add a small buffer spacing before the label
        bottom_layout.addSpacing(20)
 
        self.notification_label = QLabel("")
        self.notification_label.setAlignment(Qt.AlignCenter)
        
        # CRITICAL: This allows the label to expand and fill all available space
        self.notification_label.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        
        # Set a very large maximum width so it isn't capped
        self.notification_label.setMaximumWidth(16777215) 
        
        self.notification_label.setStyleSheet("""
            QLabel {
                background-color: transparent; /* Becomes yellow/red via main_window logic */
                color: black;
                font-weight: bold;
                border-radius: 0px;
                padding: 2px 10px;
                font-size: 14px;
            }
        """)
        bottom_layout.addWidget(self.notification_label)
        
        status_bar.addPermanentWidget(bottom_widget, 1)
