from engine.asset_qt import load_pixmap
from PyQt5.QtWidgets import (
    QDialog, QCheckBox, QVBoxLayout, QDialogButtonBox, QGroupBox, QHBoxLayout,
    QLabel, QSpinBox, QPushButton, QTabWidget, QWidget, QFormLayout, QSlider,
    QMessageBox, QComboBox, QGridLayout, QToolButton, QButtonGroup
)
from PyQt5.QtCore import Qt, QSize
from engine import hd_graphics
from PyQt5.QtGui import QIcon, QPixmap
import sys
import os

from engine import shaders
from editor.ui_scale import UI_SCALE_CHOICES, parse_ui_scale, read_ui_scale_setting
from engine.pickup_look import (
    PICKUP_STYLES, PickupLook, normalize_pickup_style, pickup_look_from,
    store_pickup_look,
)
from engine.glasses import (
    DEFAULT_GLASSES, GLASSES_STYLES, glasses_path, normalize_glasses,
)

#: Settings > Editor > Tooltips: label -> (Property Editor, Toolbar) shown,
#: kept as [Editor] property_editor_tooltips and toolbar_tooltips.
TOOLTIP_CHOICES = (
    ("Property Editor", (True, False)),
    ("Toolbar", (False, True)),
    ("Both", (True, True)),
    ("None", (False, False)),
)


class TwoColumns(QGridLayout):
    """Checkboxes two to a row, the second column starting halfway, so
    every box's columns line up. A layout, or addWide, takes a whole row."""

    def __init__(self):
        super().__init__()
        self.setColumnStretch(0, 1)
        self.setColumnStretch(1, 1)
        self._next = 0

    def addWidget(self, widget, *args):
        if args:
            return super().addWidget(widget, *args)
        row, column = divmod(self._next, 2)
        self._next += 1
        super().addWidget(widget, row, column)

    def addLayout(self, layout, *args):
        if args:
            return super().addLayout(layout, *args)
        super().addLayout(layout, self._wide_row(), 0, 1, 2)

    def addWide(self, widget):
        super().addWidget(widget, self._wide_row(), 0, 1, 2)

    def _wide_row(self):
        self._next += self._next % 2
        row = self._next // 2
        self._next += 2
        return row


class SettingsWindow(QDialog):
    """
    A dialog window for editing application settings, built with PyQt5.
    """
    def _fit_tab_titles(self):
        """Make the window wide enough for the whole tab bar."""
        # A style change (the stylesheet, on show) puts the style's elide
        # mode back: set it each time.
        self.tabs.setElideMode(Qt.ElideNone)
        self.tabs.setUsesScrollButtons(False)
        bar = self.tabs.tabBar()
        bar.ensurePolished()
        wanted = bar.sizeHint().width()
        margins = self.layout.contentsMargins()
        wanted += margins.left() + margins.right() + 16
        self.setMinimumWidth(max(600, wanted))

    def showEvent(self, event):
        # The stylesheet (and so each tab's padding) is final once shown.
        self._fit_tab_titles()
        super().showEvent(event)

    def __init__(self, config, parent=None):
        super().__init__(parent)
        self.setWindowTitle("Settings")
        self.setMinimumWidth(600)
        self.config = config
        self.main_window = parent

        self.layout = QVBoxLayout(self)
        self.tabs = QTabWidget()
        self.layout.addWidget(self.tabs)
        
        self._create_editor_tab()
        self._create_display_tab()
        self._create_play_modes_tab()
        self._create_controls_tab()
        self._create_appearance_tab()
        self._create_advanced_tab()
        # Every tab title in full: never elided, and the window at least as
        # wide as the tab bar wants (the app stylesheet pads the tabs).
        self.tabs.tabBar().setExpanding(False)
        self._fit_tab_titles()

        button_layout = QHBoxLayout()
        
        self.restart_button = QPushButton("Apply && Restart")
        self.restart_button.setToolTip("Save settings and restart the application")
        self.restart_button.clicked.connect(self._apply_and_restart)
        self.restart_button.setStyleSheet("""
            QPushButton {
                background-color: #425f5d;
                color: white;
                font-weight: bold;
                padding: 8px 16px;
                border: 1px solid #333;
                border-radius: 0px;
            }
            QPushButton:hover {
                background-color: #4A6B73;
                border: 1px solid #555;
            }
            QPushButton:pressed {
                background-color: #3a5250;
            }
        """)
        button_layout.addWidget(self.restart_button)
        
        button_layout.addStretch()
        
        button_box = QDialogButtonBox(QDialogButtonBox.Ok | QDialogButtonBox.Cancel)
        button_box.accepted.connect(self.accept)
        button_box.rejected.connect(self.reject)
        button_layout.addWidget(button_box)
        
        self.layout.addLayout(button_layout)
        
        self.load_settings()
        self._apply_stylesheet()

    def _create_editor_tab(self):
        widget = QWidget()
        layout = QVBoxLayout(widget)
        self.tabs.addTab(widget, "Editor")
        
        autosave_group = QGroupBox("Autosave")
        autosave_layout = QHBoxLayout()
        
        self.autosave_checkbox = QCheckBox("Enable Autosave")
        autosave_layout.addWidget(self.autosave_checkbox)
        
        autosave_layout.addWidget(QLabel("Interval (min):"))
        self.autosave_interval_spin = QSpinBox()
        self.autosave_interval_spin.setRange(5, 60)
        self.autosave_interval_spin.setValue(10)
        autosave_layout.addWidget(self.autosave_interval_spin)
        
        autosave_group.setLayout(autosave_layout)
        layout.addWidget(autosave_group)

        view_3d_group = QGroupBox("3D View")
        view_3d_layout = TwoColumns()
        
        self.sync_selection_checkbox = QCheckBox("Highlight selected brushes")
        self.sync_selection_checkbox.setToolTip(
            "Tint the selected brush and outline it in yellow in the 3D view.\n"
            "Off: the selection shows only by its transform gizmo.")
        view_3d_layout.addWidget(self.sync_selection_checkbox)
        
        self.click_select_3d_checkbox = QCheckBox("Click to select in 3D view")
        self.click_select_3d_checkbox.setToolTip(
            "Select brushes and things with a plain left click in the 3D view.\n"
            "Off: Shift+click selects (Shift+Alt+click cycles through what is behind).")
        view_3d_layout.addWidget(self.click_select_3d_checkbox)

        self.hide_hidden_lights_checkbox = QCheckBox("Hidden lights give no light")
        self.hide_hidden_lights_checkbox.setToolTip(
            "When enabled, a light hidden with H stops lighting the 3D view until\n"
            "it is shown again (Shift+H). Off: a hidden light still lights the\n"
            "editor, as before. In Play a hidden light never lights.")
        view_3d_layout.addWidget(self.hide_hidden_lights_checkbox)

        self.place_camera_at_player_start_checkbox = QCheckBox("Focus Player_Start on load")
        self.place_camera_at_player_start_checkbox.setToolTip(
            "When enabled, loading a map moves the 3D editor camera to the Player Start location\n"
            "and centers the 2D views on it. This helps preview the map from the player's perspective."
        )
        view_3d_layout.addWidget(self.place_camera_at_player_start_checkbox)

        # [Display] ToolOpacity: clip, trigger and gravity brushes are always
        # see-through while editing (engine.tool_textures.opacity).
        tool_opacity_layout = QHBoxLayout()
        tool_opacity_label = QLabel("Tool Brush Opacity:")
        tool_opacity_label.setToolTip(
            "How opaque clip, trigger and gravity brushes are drawn in the 3D\n"
            "view while editing, in every display mode. They are never drawn in Play.")
        tool_opacity_layout.addWidget(tool_opacity_label)
        self.tool_opacity_slider = QSlider(Qt.Horizontal)
        self.tool_opacity_slider.setRange(0, 100)
        self.tool_opacity_slider.setValue(30)
        self.tool_opacity_slider.setTickPosition(QSlider.TicksBelow)
        self.tool_opacity_slider.setTickInterval(10)
        tool_opacity_layout.addWidget(self.tool_opacity_slider)
        self.tool_opacity_label = QLabel("30%")
        self.tool_opacity_slider.valueChanged.connect(
            lambda v: self.tool_opacity_label.setText(f"{v}%"))
        tool_opacity_layout.addWidget(self.tool_opacity_label)
        view_3d_layout.addLayout(tool_opacity_layout)
        
        view_3d_group.setLayout(view_3d_layout)
        layout.addWidget(view_3d_group)

        browser_group = QGroupBox("Asset Browser")
        browser_layout = QVBoxLayout()
        self.show_pack_textures_checkbox = QCheckBox(".fiopak textures on Home")
        self.show_pack_textures_checkbox.setToolTip(
            "List textures from .fiopak packs on the Textures tab's home view too.\n"
            "Off: pick a pack in the folder panel to see its textures.")
        browser_layout.addWidget(self.show_pack_textures_checkbox)
        browser_group.setLayout(browser_layout)

        # Tooltips beside the Asset Browser: one row for both boxes.
        tooltips_group = QGroupBox("Tooltips")
        tooltips_layout = QHBoxLayout()
        self.tooltips_combo = QComboBox()
        for label, _shown in TOOLTIP_CHOICES:
            self.tooltips_combo.addItem(label)
        self.tooltips_combo.setToolTip("Where tooltips show.")
        tooltips_layout.addWidget(self.tooltips_combo)
        tooltips_group.setLayout(tooltips_layout)

        browser_row = QHBoxLayout()
        browser_row.addWidget(browser_group, 1)     # halves, as TwoColumns
        browser_row.addWidget(tooltips_group, 1)
        layout.addLayout(browser_row)
        
        view_2d_group = QGroupBox("2D Views")
        view_2d_layout = TwoColumns()
        
        self.show_connections_checkbox = QCheckBox("Show connection lines")
        self.show_connections_checkbox.setToolTip(
            "Draw I/O connection lines between entities in the 2D and 3D views.\n"
            "F1 (or View > Connection Links) switches them while you work, and\n"
            "Fio remembers the choice.")
        view_2d_layout.addWidget(self.show_connections_checkbox)
        
        self.locked_not_selectable_checkbox = QCheckBox("Locked items not selectable")
        view_2d_layout.addWidget(self.locked_not_selectable_checkbox)
        
        view_2d_group.setLayout(view_2d_layout)
        layout.addWidget(view_2d_group)

        cache_group = QGroupBox("Cache")
        cache_group.setObjectName("cacheGroup")    # its own border colour
        cache_layout = QHBoxLayout()
        self.cache_size_label = QLabel()
        cache_layout.addWidget(self.cache_size_label)
        cache_layout.addStretch()
        from editor.cache_housekeeping import DEFAULT_LIMIT_MB, LIMIT_RANGE_MB
        cache_layout.addWidget(QLabel("Max size:"))
        self.cache_limit_spin = QSpinBox()
        self.cache_limit_spin.setRange(*LIMIT_RANGE_MB)
        self.cache_limit_spin.setSingleStep(256)
        self.cache_limit_spin.setSuffix(" MB")
        self.cache_limit_spin.setValue(DEFAULT_LIMIT_MB)
        self.cache_limit_spin.setToolTip(
            "Past this, the least recently used cache files are deleted.")
        cache_layout.addWidget(self.cache_limit_spin)
        self.clear_cache_button = QPushButton("Clear Cache")
        self.clear_cache_button.setToolTip(
            "Delete cached thumbnails, material maps and model collision.\n"
            "They are made again when needed.")

        self.clear_cache_button.clicked.connect(self._clear_cache)
        cache_layout.addWidget(self.clear_cache_button)
        cache_group.setLayout(cache_layout)
        layout.addWidget(cache_group)
        self._show_cache_size()

        layout.addStretch()

    def _show_cache_size(self):
        from editor.cache_housekeeping import disk_cache_bytes, size_text
        self.cache_size_label.setText(f"On disk: {size_text(disk_cache_bytes())}")

    def _clear_cache(self):
        from editor.cache_housekeeping import clear_caches, size_text
        freed = clear_caches()
        self.cache_size_label.setText(f"Cleared {size_text(freed)}")

    def _create_display_tab(self):
        tab = QWidget()
        layout = QVBoxLayout(tab)
        checks = TwoColumns()
        layout.addLayout(checks)
        
        self.show_fps_checkbox = QCheckBox("Show FPS Counter")
        checks.addWidget(self.show_fps_checkbox)
        
        self.always_show_sysmon_checkbox = QCheckBox("Always Show System Monitor (F3)")
        checks.addWidget(self.always_show_sysmon_checkbox)
        
        self.always_show_io_debug_checkbox = QCheckBox("Always Show IO Debug Console")
        self.always_show_io_debug_checkbox.setToolTip("If enabled, the debug console will open automatically when the app starts.")
        checks.addWidget(self.always_show_io_debug_checkbox)
        

        font_layout = QHBoxLayout()
        font_layout.addWidget(QLabel("UI Font Size:"))
        self.font_size_spinbox = QSpinBox()
        self.font_size_spinbox.setRange(8, 24)
        font_layout.addWidget(self.font_size_spinbox)
        font_layout.addSpacing(16)
        layout.addLayout(font_layout)

        scale_layout = font_layout          # one row: font size, then scale
        scale_layout.addWidget(QLabel("UI Scale:"))
        self.ui_scale_combo = QComboBox()
        self.ui_scale_combo.addItem("Auto", "auto")
        for percent in UI_SCALE_CHOICES:
            self.ui_scale_combo.addItem(f"{percent}%", str(percent))
        self.ui_scale_combo.setToolTip(
            "Size of toolbar buttons, panels and other controls; text keeps "
            "the UI Font Size (restart required). Auto is 100%, except on "
            "macOS where controls shrink to suit the screen.")
        scale_layout.addWidget(self.ui_scale_combo)
        scale_layout.addStretch(1)
        
        self.dpi_scaling_checkbox = QCheckBox("Enable High DPI Scaling")
        checks.addWidget(self.dpi_scaling_checkbox)

        self.big_toolbar_buttons_checkbox = QCheckBox("Large Toolbar Buttons")
        checks.addWidget(self.big_toolbar_buttons_checkbox)

        
        conn_group = QGroupBox("Connection Visualization")
        conn_layout = QVBoxLayout()
        
        self.animate_connections_checkbox = QCheckBox("Animate Connection Lines (Moving Arrows)")
        conn_layout.addWidget(self.animate_connections_checkbox)
        
        conn_group.setLayout(conn_layout)
        layout.addWidget(conn_group)
        

        layout.addStretch()
        # The very bottom: the Advanced tab (anisotropy, V-Sync, window
        # mode, resolution, the renderer Fio starts with, its performance).
        advanced_button = QPushButton("Advanced Graphics Settings...")
        advanced_button.setToolTip(
            "Anisotropy, V-Sync, window mode, resolution, the renderer Fio\n"
            "starts with, low-power mode and dynamic shadows")
        advanced_button.clicked.connect(self.show_advanced_tab)
        layout.addWidget(advanced_button)
        self.advanced_graphics_button = advanced_button
        self.tabs.addTab(tab, "Display")
    
    def _detect_lowpower_platform(self):
        """``(wants_low_power_shaders, reason)`` for this machine.

        The rule lives in :mod:`engine.shaders`, alongside the shader variants
        it chooses between — this window and the renderer used to detect it
        separately and could disagree about the same machine.
        """
        from engine.shaders import detect_low_power_arm
        return detect_low_power_arm()
    
    def _update_lowpower_detection_label(self):
        is_low_power, reason = self._detect_lowpower_platform()
        if is_low_power:
            self.lowpower_detected_label.setText(f"⚠️ {reason} - optimizations recommended")
            self.lowpower_detected_label.setStyleSheet("color: #FFA500;")
        else:
            self.lowpower_detected_label.setText(f"✓ {reason}")
            self.lowpower_detected_label.setStyleSheet("color: #90EE90;")
    
    def _auto_detect_settings_for(self, is_low_power):
        """(checkbox, suggested value, setting, why) Auto-Detect suggests."""
        if is_low_power:
            return [
                (self.lowpower_mode_checkbox, True, "Low-power Mode",
                 "a smaller light budget, for low-power hardware"),
                (self.shadows_enabled_checkbox, False, "Dynamic Shadows",
                 "shadow maps cost the most on low-power hardware"),
            ]
        return [
            (self.lowpower_mode_checkbox, False, "Low-power Mode",
             "the full light budget"),
            (self.shadows_enabled_checkbox, True, "Dynamic Shadows",
             "this hardware can afford shadow maps"),
        ]

    def _auto_detect_renderer_settings(self):
        """Detect the hardware and offer each setting that suits it, one
        Yes/No at a time: a setting changes only when the user says yes to
        it. Returns the names of the settings changed."""
        is_low_power, reason = self._detect_lowpower_platform()
        offers = [o for o in self._auto_detect_settings_for(is_low_power)
                  if o[0].isChecked() != o[1]]
        title = "Auto-Detect Best Settings"
        if not offers:
            QMessageBox.information(
                self, title,
                f"Detected: {reason}\n\nThe current settings already suit it; "
                "nothing to change.")
            return []
        changed = []
        for index, (checkbox, value, name, why) in enumerate(offers, 1):
            now = "ON" if checkbox.isChecked() else "OFF"
            then = "ON" if value else "OFF"
            answer = QMessageBox.question(
                self, f"{title} ({index} of {len(offers)})",
                f"Detected: {reason}\n\n"
                f"Suggested: {name} {then} (now {now})\n"
                f"Why: {why}.\n\n"
                f"Turn {name} {then}?",
                QMessageBox.Yes | QMessageBox.No, QMessageBox.No)
            if answer == QMessageBox.Yes:
                checkbox.setChecked(value)
                changed.append(name)
        return changed

    def _create_advanced_tab(self):
        """Advanced graphics: texture filtering, the window Play's kiosk mode
        uses (also the pause menu's Options > Video) and its resolution, and
        the renderer Fio starts with."""
        widget = QWidget()
        layout = QVBoxLayout(widget)
        self.advanced_tab = widget
        self.tabs.addTab(widget, "Advanced")

        filtering_group = QGroupBox("Texture Filtering")
        filtering_form = QFormLayout()
        from engine.texture_filtering import ANISOTROPY_CHOICES
        self.anisotropy_combo = QComboBox()
        for value, label in ANISOTROPY_CHOICES:
            self.anisotropy_combo.addItem(label, value)
        self.anisotropy_combo.setToolTip(
            "Anisotropic filtering keeps floors and long walls sharp when seen\n"
            "at a grazing angle. Higher looks better and costs a little more;\n"
            "the graphics driver's own limit still applies. Default: 2x on\n"
            "Classic, 8x on HD_High. Classic uses at most 4x. Applies at once.")
        filtering_form.addRow("Anisotropy:", self.anisotropy_combo)
        filtering_group.setLayout(filtering_form)
        layout.addWidget(filtering_group)

        # V-Sync and Native Surface side by side, no box of their own.
        sync_row = QHBoxLayout()
        self.vsync_checkbox = QCheckBox("Enable V-Sync")
        self.vsync_checkbox.setToolTip(
            "Wait for the display before showing each frame: no tearing, and\n"
            "the frame rate is held to the display's refresh rate.")
        sync_row.addWidget(self.vsync_checkbox)
        self.native_surface_checkbox = QCheckBox("Native Surface")
        self.native_surface_checkbox.setToolTip(
            "Fullscreen Play draws straight to its own window: less copying.")
        sync_row.addWidget(self.native_surface_checkbox)
        sync_row.addStretch()
        layout.addLayout(sync_row)

        # Also the pause menu's Options > Video.
        mode_group = QGroupBox("Window Mode (Fullscreen Mode F1)")
        mode_layout = QFormLayout()
        self.kiosk_mode_combo = QComboBox()
        self.kiosk_mode_combo.addItems(["Fullscreen", "Borderless", "Windowed"])
        mode_layout.addRow("Display Mode:", self.kiosk_mode_combo)
        mode_group.setLayout(mode_layout)
        layout.addWidget(mode_group)

        self.res_group = QGroupBox("Resolution (Windowed Only)")
        res_layout = QFormLayout()
        self.kiosk_res_w = QSpinBox()
        self.kiosk_res_w.setRange(640, 7680)
        self.kiosk_res_h = QSpinBox()
        self.kiosk_res_h.setRange(480, 4320)
        res_layout.addRow("Width:", self.kiosk_res_w)
        res_layout.addRow("Height:", self.kiosk_res_h)
        self.res_group.setLayout(res_layout)
        layout.addWidget(self.res_group)
        self.kiosk_mode_combo.currentTextChanged.connect(self._toggle_resolution_visibility)
        self._toggle_resolution_visibility()

        renderer_group = QGroupBox("Renderer")
        renderer_form = QFormLayout()
        from editor.renderer_choice import RendererComboBox
        self.renderer_combo = RendererComboBox(labelled=True)
        self.renderer_combo.setToolTip(
            "The renderer Fio starts with (also the bottom bar's Renderer box).\n"
            "Classic is Fio's forward renderer, for low-power targets too.\n"
            "HD_High is a separate, physically based renderer: a sun with shadows,\n"
            "sky light, material maps and HDR post-processing, set per map on the\n"
            "primary PlayerStart (HD Sky).\n"
            "Any other renderer added to Fio is listed here too.\n\n"
            "The change applies at once: Fio swaps renderers while running, and a\n"
            "renderer that cannot start or draw leaves the current one drawing.\n"
            "Low-power Mode always uses Classic.")
        renderer_form.addRow("Default renderer:", self.renderer_combo)
        renderer_group.setLayout(renderer_form)
        layout.addWidget(renderer_group)

        layout.addWidget(self._build_renderer_performance_group())
        layout.addStretch()

    def _build_renderer_performance_group(self):
        """Renderer Performance (the bottom of the Advanced tab): low-power
        detection and mode, dynamic shadows, auto-detect."""
        renderer_group = QGroupBox("Renderer Performance")
        renderer_layout = TwoColumns()
        
        self.lowpower_detected_label = QLabel()
        self._update_lowpower_detection_label()
        renderer_layout.addWide(self.lowpower_detected_label)
        
        self.lowpower_mode_checkbox = QCheckBox("Low-power Mode (reduced shaders)")
        self.lowpower_mode_checkbox.setToolTip(
            "Use the low-power lighting shaders: cheaper per fragment, and a\n"
            "smaller dynamic-light budget (%d lights instead of %d).\n"
            "Recommended for low-power ARM devices (Surface Pro X/9, handhelds)\n"
            "and x64 emulation. Leave off on desktops and Apple Silicon."
            % (shaders.MAX_LIGHTS_ARM, shaders.MAX_LIGHTS)
        )
        renderer_layout.addWidget(self.lowpower_mode_checkbox)
        
        self.shadows_enabled_checkbox = QCheckBox("Enable Dynamic Shadows")
        self.shadows_enabled_checkbox.setToolTip(
            "Enable depth cube-map shadows from lights with 'casts_shadows' enabled.\n"
            "Disable for better performance on slower devices."
        )
        renderer_layout.addWidget(self.shadows_enabled_checkbox)

        auto_detect_btn = QPushButton("Auto-Detect Best Settings")
        auto_detect_btn.clicked.connect(self._auto_detect_renderer_settings)
        renderer_layout.addWide(auto_detect_btn)
        
        renderer_group.setLayout(renderer_layout)
        return renderer_group

    def show_advanced_tab(self):
        """Display > Advanced Graphics Settings: go to the Advanced tab."""
        self.tabs.setCurrentWidget(self.advanced_tab)

    def _create_play_modes_tab(self):
        widget = QWidget()
        layout = QVBoxLayout(widget)
        self.tabs.addTab(widget, "Play Modes")
        
        gameplay_group = QGroupBox("Gameplay")
        gameplay_layout = TwoColumns()
        
        from engine.physics import PHYSICS_MODES, PHYSICS_MODE_LABELS
        physics_row = QHBoxLayout()
        physics_row.addWidget(QLabel("Physics:"))
        self.physics_combo = QComboBox()
        for mode in PHYSICS_MODES:
            self.physics_combo.addItem(PHYSICS_MODE_LABELS[mode], mode)
        self.physics_combo.setToolTip(
            "Physics for Play. Takes effect the next time Play starts.\n\n"
            "Off: the player is not held by gravity or walls, and no physics "
            "engine is loaded at all; physics Props are ordinary scenery.\n"
            "Soma: Fio's physics: reliable body-on-body collision, momentum "
            "and settling, at 30 Hz.")
        physics_row.addWidget(self.physics_combo)
        physics_row.addSpacing(16)
        gameplay_layout.addLayout(physics_row)
        
        self.show_hud_checkbox = QCheckBox("Show HUD (health, etc.)")
        gameplay_layout.addWidget(self.show_hud_checkbox)

        # Gore: how much blood an actor throws when shot (projected decals
        # on the world behind and under it). Off draws and traces nothing.
        from engine.logic_combat import LogicCombat
        gore_row = physics_row             # one row: Physics, then Gore
        gore_row.addWidget(QLabel("Gore:"))
        self.gore_combo = QComboBox()
        self.gore_combo.addItems(list(LogicCombat.GORE_NAMES))
        self.gore_combo.setToolTip(
            "Blood thrown when an actor is shot. Off: none. Normal: a little "
            "for the pistol, a lot for the shotgun. Heavy and Verhoeven: more "
            "of it, and bigger.")
        gore_row.addWidget(self.gore_combo)
        gore_row.addStretch(1)


        self.restore_world_checkbox = QCheckBox("Restore the world when leaving Play")
        self.restore_world_checkbox.setToolTip(
            "When on, Stop puts every brush and entity back exactly as it was "
            "when Play started: anything killed, hidden, moved or collected "
            "during the session is undone.\n"
            "When off, the editor keeps showing what happened in play "
            "(dead monsters, killed or hidden objects) until the next Play."
        )
        gameplay_layout.addWidget(self.restore_world_checkbox)

        gameplay_group.setLayout(gameplay_layout)
        layout.addWidget(gameplay_group)

        save_group = QGroupBox("Play-session Save Mode")
        save_form = QFormLayout()
        self.save_mode_combo = QComboBox()
        # userData carries the value persisted to settings.ini.
        self.save_mode_combo.addItem("Full", "full")
        self.save_mode_combo.addItem("Delta", "delta")
        self.save_mode_combo.addItem("Both", "both")
        self.save_mode_combo.setToolTip(
            "How save / quicksave writes a play session:\n"
            "• Full — Complete, self-contained save. Largest file size.\n"
            "• Delta — Saves only changes from the original level. Smallest file\n"
            "   size but requires the base map to load.\n"
            "• Both — Saves a compact delta plus a complete fallback snapshot."
        )
        save_form.addRow("Default save mode:", self.save_mode_combo)
        self.save_mode_desc = QLabel()
        self.save_mode_desc.setWordWrap(True)
        self.save_mode_desc.setStyleSheet("color: #9fb7b5;")
        save_form.addRow(self.save_mode_desc)
        self.save_mode_combo.currentIndexChanged.connect(self._update_save_mode_desc)
        save_group.setLayout(save_form)
        layout.addWidget(save_group)
        
        # Also the pause menu's Options > Sound and Music.
        # Music is what plays from assets/music; everything else is sound.
        audio_group = QGroupBox("Audio")
        audio_layout = QFormLayout()
        self.sound_volume_slider, sound_row = self._volume_slider()
        self.music_volume_slider, music_row = self._volume_slider()
        audio_layout.addRow("Sound volume:", sound_row)
        audio_layout.addRow("Music volume:", music_row)
        audio_group.setLayout(audio_layout)
        layout.addWidget(audio_group)

        self.launch_in_editor_checkbox = QCheckBox("Launch packages in editor mode")
        self.launch_in_editor_checkbox.setToolTip(
            "When enabled, opening a .fiopak loads the map in the editor\n"
            "instead of launching kiosk mode."
        )
        layout.addWidget(self.launch_in_editor_checkbox)

        layout.addStretch()

    _SAVE_MODE_DESCS = {
        "full": "Complete, self-contained save. Largest file size.",
        "delta": ("Saves only changes from the original level. Smallest file "
                  "size but requires the base map."),
        "both": "Saves a compact delta plus a complete fallback snapshot.",
    }

    def _update_save_mode_desc(self):
        mode = self.save_mode_combo.currentData() or "full"
        self.save_mode_desc.setText(self._SAVE_MODE_DESCS.get(mode, ""))

    @staticmethod
    def _volume_slider():
        """A 0-100 slider with its percentage beside it, and their row."""
        slider = QSlider(Qt.Horizontal)
        slider.setRange(0, 100)
        slider.setSingleStep(5)
        label = QLabel()
        slider.valueChanged.connect(lambda v: label.setText(f"{v}%"))
        row = QHBoxLayout()
        row.addWidget(slider)
        row.addWidget(label)
        slider.label = label
        return slider, row

    def _toggle_resolution_visibility(self):
        mode = self.kiosk_mode_combo.currentText()
        self.res_group.setVisible(mode == "Windowed")

    def _create_controls_tab(self):
        widget = QWidget()
        layout = QVBoxLayout(widget)
        self.tabs.addTab(widget, "Mouse")
        
        mouse_group = QGroupBox("Mouse")
        mouse_layout = TwoColumns()
        
        self.invert_mouse_checkbox = QCheckBox("Invert Mouse Look")
        self.invert_mouse_checkbox.setToolTip(
            "Moving the mouse forward looks down, in Play and in editor mouse look.")
        mouse_layout.addWidget(self.invert_mouse_checkbox)
        
        self.middle_click_drag_checkbox = QCheckBox("Middle Click to Drag in 2D Views")
        mouse_layout.addWidget(self.middle_click_drag_checkbox)
        
        mouse_group.setLayout(mouse_layout)
        layout.addWidget(mouse_group)
        
        layout.addStretch()

    def _create_split_screen_group(self):
        """Appearance > Player 2 (Split-Screen), at the bottom."""
        p2_group = QGroupBox("Player 2 (Split‑Screen)")
        p2_layout = QVBoxLayout()
        
        # Turn sensitivity
        sens_layout = QHBoxLayout()
        sens_layout.addWidget(QLabel("Turn Sensitivity:"))
        self.p2_turn_sensitivity_spin = QSpinBox()
        self.p2_turn_sensitivity_spin.setRange(30, 500)
        self.p2_turn_sensitivity_spin.setSuffix(" °/s")
        self.p2_turn_sensitivity_spin.setValue(10)
        self.p2_turn_sensitivity_spin.setToolTip(
            "How many degrees per second Player 2 turns when pressing Left/Right or using the gamepad right stick."
        )
        sens_layout.addWidget(self.p2_turn_sensitivity_spin)
        sens_layout.addStretch(1)
        p2_layout.addLayout(sens_layout)
        
        p2_group.setLayout(p2_layout)
        return p2_group

    def _create_appearance_tab(self):
        """Appearance tab: player 1's glasses, pickups, player 2 (split-screen)."""
        widget = QWidget()
        layout = QVBoxLayout(widget)
        self.tabs.addTab(widget, "Appearance")

        group = QGroupBox("Glasses (Player 1)")
        group_layout = QVBoxLayout()
        self.show_glasses_checkbox = QCheckBox("Show glasses")
        self.show_glasses_checkbox.setToolTip(
            "Show the player's glasses representation in play mode, "
            "including split-screen and portal views."
        )
        group_layout.addWidget(self.show_glasses_checkbox)
        note = QLabel(
            "Choose the glasses other players see you as - in split-screen\n"
            "and reflected in portals. Player 2 always wears the classic pair."
        )
        note.setStyleSheet("color: #9fb7b5;")
        group_layout.addWidget(note)

        grid = QGridLayout()
        grid.setSpacing(6)
        self.glasses_buttons = QButtonGroup(self)
        self.glasses_buttons.setExclusive(True)
        self._glasses_button_for = {}
        columns = 6                    # all in one row
        for index, (style, label, _fname) in enumerate(GLASSES_STYLES):
            button = QToolButton()
            button.setCheckable(True)
            button.setToolTip(label)
            button.setIcon(QIcon(load_pixmap(glasses_path(style))))
            button.setIconSize(QSize(72, 31))
            button.setToolButtonStyle(Qt.ToolButtonIconOnly)
            button.setMinimumSize(84, 44)
            button.setProperty('glasses_style', style)
            button.setStyleSheet("""
                QToolButton {
                    background-color: #d8e2e1;
                    color: #1e2b2a;
                    border: 2px solid #555;
                    border-radius: 0px;
                    padding: 3px;
                }
                QToolButton:hover { border: 2px solid #4A6B73; }
                QToolButton:checked { border: 3px solid #F08000; }
            """)
            self.glasses_buttons.addButton(button, index)
            self._glasses_button_for[style] = button
            grid.addWidget(button, index // columns, index % columns)
        group_layout.addLayout(grid)
        group.setLayout(group_layout)
        layout.addWidget(group)

        layout.addWidget(self._create_pickup_group())
        layout.addWidget(self._create_split_screen_group())

        layout.addStretch()

    def _create_pickup_group(self):
        """Appearance > Pickups: how the weapon pickups look
        (engine.pickup_look)."""
        group = QGroupBox("Pickups")
        group_layout = QVBoxLayout()
        note = QLabel(
            "How weapon pickups look in the world. Flat without Rotates is\n"
            "the classic look.")
        note.setStyleSheet("color: #9fb7b5;")
        group_layout.addWidget(note)

        row = QHBoxLayout()
        row.addWidget(QLabel("Pickup style:"))
        self.pickup_style_combo = QComboBox()
        for name, label in PICKUP_STYLES:
            self.pickup_style_combo.addItem(label, name)
        self.pickup_style_combo.setToolTip(
            "Neon: square glowing tiles.\n"
            "Flat: the round badges.")
        row.addWidget(self.pickup_style_combo)
        row.addSpacing(16)

        self.pickup_rotates_checkbox = QCheckBox("Rotates")
        self.pickup_rotates_checkbox.setToolTip(
            "Weapon pickups spin about their vertical axis during Play.")
        row.addWidget(self.pickup_rotates_checkbox)
        row.addStretch()
        group_layout.addLayout(row)

        group.setLayout(group_layout)
        return group

    def _set_pickup_look(self, look):
        index = self.pickup_style_combo.findData(normalize_pickup_style(look.style))
        self.pickup_style_combo.setCurrentIndex(max(0, index))
        self.pickup_rotates_checkbox.setChecked(bool(look.rotates))

    def selected_pickup_look(self):
        """The pickup look currently chosen on the Appearance tab."""
        return PickupLook(
            normalize_pickup_style(self.pickup_style_combo.currentData()),
            self.pickup_rotates_checkbox.isChecked())

    def _set_glasses(self, style):
        button = self._glasses_button_for.get(normalize_glasses(style))
        if button is not None:
            button.setChecked(True)

    def selected_glasses(self):
        """The glasses style currently picked on the Appearance tab."""
        button = self.glasses_buttons.checkedButton()
        if button is None:
            return DEFAULT_GLASSES
        return normalize_glasses(button.property('glasses_style'))

    def _apply_stylesheet(self):
        self.setStyleSheet("""
            QCheckBox::indicator:checked {
                background-color: #F08000;
                border: 1px solid #333;
            }
            QCheckBox::indicator:unchecked {
                background-color: #425f5d;
                border: 1px solid #333;
            }
            QCheckBox::indicator {
                width: 22px;
                height: 22px;
            }
            QCheckBox::indicator:hover {
                border: 1px solid #555;
            }
            QCheckBox::indicator:checked:hover {
                background-color: #FF8C00;
            }
            QCheckBox::indicator:unchecked:hover {
                background-color: #4A6B73;
            }
            QGroupBox {
                font-weight: bold;
                border: 1px solid #555;
                border-radius: 0px;
                margin-top: 8px;
                padding-top: 8px;
            }
            QGroupBox::title {
                subcontrol-origin: margin;
                left: 10px;
                padding: 0 5px;
            }
            /* Clearing deletes files: a border unlike any other box's, as
               clear on the dark theme as on the light one. */
            QGroupBox#cacheGroup {
                border-color: #C8503C;
            }
            /* The tab shown: orange, as the 2D view tabs are (editor/ui.py). */
            QTabBar::tab:selected {
                background: #F08000;
                color: white;
            }
        """)

    def load_settings(self):
        self.autosave_checkbox.setChecked(
            self.config.getboolean('Editor', 'autosave_enabled', fallback=True))
        self.autosave_interval_spin.setValue(max(5, min(60, self.config.getint(
            'Editor', 'autosave_interval', fallback=10))))
        from editor.cache_housekeeping import limit_mb
        self.cache_limit_spin.setValue(limit_mb(self.config))
        self.sync_selection_checkbox.setChecked(self.config.getboolean('Display', 'sync_selection', fallback=True))
        self.click_select_3d_checkbox.setChecked(self.config.getboolean('Display', 'click_select_3d', fallback=False))
        self.hide_hidden_lights_checkbox.setChecked(
            self.config.getboolean('Display', 'hide_hidden_lights', fallback=False))
        from engine import tool_textures
        tool_percent = int(round(tool_textures.opacity(self.config) * 100))
        self.tool_opacity_slider.setValue(tool_percent)
        self.tool_opacity_label.setText(f"{tool_percent}%")
        self.show_connections_checkbox.setChecked(self.config.getboolean('Display', 'show_connections', fallback=True))
        self.locked_not_selectable_checkbox.setChecked(self.config.getboolean('Display', 'locked_not_selectable_2d', fallback=True))
        
        shown = (self.config.getboolean('Editor', 'property_editor_tooltips', fallback=True),
                 self.config.getboolean('Editor', 'toolbar_tooltips', fallback=True))
        # By position: Qt does not find tuples as item data.
        self.tooltips_combo.setCurrentIndex(
            [choice for _label, choice in TOOLTIP_CHOICES].index(shown))

        self.show_fps_checkbox.setChecked(self.config.getboolean('Display', 'show_fps', fallback=True))
        self.always_show_sysmon_checkbox.setChecked(self.config.getboolean('Display', 'always_show_sysmon', fallback=False))
        self.always_show_io_debug_checkbox.setChecked(self.config.getboolean('Display', 'always_show_io_debug', fallback=True))
        self.font_size_spinbox.setValue(self.config.getint('Display', 'font_size', fallback=10))
        ui_scale = parse_ui_scale(read_ui_scale_setting(self.config))
        ui_scale_key = 'auto' if ui_scale is None else str(ui_scale)
        if self.ui_scale_combo.findData(ui_scale_key) < 0:
            # A hand-edited percentage that is not one of the presets.
            self.ui_scale_combo.addItem(f"{ui_scale}%", ui_scale_key)
        self.ui_scale_combo.setCurrentIndex(self.ui_scale_combo.findData(ui_scale_key))
        self.vsync_checkbox.setChecked(self.config.getboolean('Display', 'vsync', fallback=False))
        self.dpi_scaling_checkbox.setChecked(self.config.getboolean('Display', 'high_dpi_scaling', fallback=False))
        self.big_toolbar_buttons_checkbox.setChecked(self.config.getboolean('Display', 'big_toolbar_buttons', fallback=False))
        self.animate_connections_checkbox.setChecked(self.config.getboolean('Display', 'animate_connections', fallback=False))
        
        is_low_power, _ = self._detect_lowpower_platform()
        # Defaults follow the hardware. The setting used to default to True on
        # every machine, which put desktops on the low-power shaders.
        default_lowpower_mode = is_low_power
        default_shadows = not is_low_power
        self.lowpower_mode_checkbox.setChecked(self.config.getboolean('Renderer', 'lowpower_mode', fallback=default_lowpower_mode))
        self.shadows_enabled_checkbox.setChecked(self.config.getboolean('Renderer', 'shadows_enabled', fallback=default_shadows))
        from engine import hd_graphics
        self.renderer_combo.setCurrentIndex(max(0, self.renderer_combo.findData(
            hd_graphics.renderer_from(self.config))))

        from engine.physics import physics_mode_from
        self.physics_combo.setCurrentIndex(max(0, self.physics_combo.findData(
            physics_mode_from(self.config))))
        from editor.main_window import gore_level_from
        self.gore_combo.setCurrentIndex(gore_level_from(self.config))
        self.restore_world_checkbox.setChecked(
            self.config.getboolean('Settings', 'restore_world_on_stop', fallback=False))
        self.show_hud_checkbox.setChecked(self.config.getboolean('Display', 'show_hud', fallback=True))
        self.show_glasses_checkbox.setChecked(
            self.config.getboolean('Display', 'show_glasses', fallback=True)
        )
        self._set_glasses(self.config.get(
            'Appearance', 'glasses', fallback=DEFAULT_GLASSES))
        self._set_pickup_look(pickup_look_from(self.config))

        save_mode = str(self.config.get('Settings', 'save_mode', fallback='full')).strip().lower()
        idx = self.save_mode_combo.findData(save_mode)
        self.save_mode_combo.setCurrentIndex(idx if idx >= 0 else 0)
        self._update_save_mode_desc()

        self.invert_mouse_checkbox.setChecked(self.config.getboolean('Controls', 'invert_mouse', fallback=False))
        self.middle_click_drag_checkbox.setChecked(self.config.getboolean('Controls', 'middle_click_drag', fallback=False))

        self.place_camera_at_player_start_checkbox.setChecked(
        self.config.getboolean('Display', 'place_camera_at_player_start', fallback=True)
        )
        
        self.p2_turn_sensitivity_spin.setValue(
            self.config.getint('Controls', 'p2_turn_sensitivity', fallback=10)
        )
        
        for key, slider in (('sound_volume', self.sound_volume_slider),
                            ('music_volume', self.music_volume_slider)):
            try:
                volume = self.config.getint('Audio', key, fallback=100)
            except ValueError:
                volume = 100
            slider.setValue(max(0, min(100, volume)))
            slider.label.setText(f"{slider.value()}%")

        from engine.texture_filtering import read_anisotropy
        self.anisotropy_combo.setCurrentIndex(max(0, self.anisotropy_combo.findData(
            read_anisotropy(self.config))))
        k_mode = self.config.get('Kiosk', 'window_mode', fallback='Fullscreen')
        idx = self.kiosk_mode_combo.findText(k_mode)
        if idx >= 0:
            self.kiosk_mode_combo.setCurrentIndex(idx)
        self.kiosk_res_w.setValue(self.config.getint('Kiosk', 'res_width', fallback=1280))
        self.kiosk_res_h.setValue(self.config.getint('Kiosk', 'res_height', fallback=720))
        self.native_surface_checkbox.setChecked(
            self.config.getboolean('Kiosk', 'native_surface', fallback=True))
        self.launch_in_editor_checkbox.setChecked(
            self.config.getboolean('Kiosk', 'launch_in_editor', fallback=False)
        )
        self.show_pack_textures_checkbox.setChecked(not self.config.getboolean(
            'AssetBrowser', 'HideFiopakTextures', fallback=True))

    def accept(self):
        self._save_settings()
        super().accept()

    def change_key(self, control_name):
        pass

    def keyPressEvent(self, event):
        super().keyPressEvent(event)

    def _confirm_restart(self):
        """Settle unsaved work before a restart; False means "do not restart".

        The restart replaces the process, so this is the only prompt the user
        gets. It is the editor's own Save / Discard / Cancel, after leaving
        Play so that "Save" writes the authored map.
        """
        window = self.main_window
        if not window:
            return True
        view = getattr(window, 'view_3d', None)
        if view is not None and getattr(view, 'play_mode', False):
            window._exit_play_mode()
        return bool(window.check_unsaved_changes())

    def _apply_and_restart(self):
        if not self._confirm_restart():
            return

        self._save_settings()
        
        if self.main_window and hasattr(self.main_window, 'save_config'):
            # A restart re-reads settings.ini: if it could not be written the
            # new settings would be silently dropped (save_config has said so).
            if self.main_window.save_config() is False:
                return
        
        self._restart_application()

    def _save_settings(self):
        if not self.config.has_section('Display'): 
            self.config.add_section('Display')
        if not self.config.has_section('Editor'):
            self.config.add_section('Editor')
        self.config.set('Editor', 'autosave_enabled', str(self.autosave_checkbox.isChecked()))
        self.config.set('Editor', 'autosave_interval', str(self.autosave_interval_spin.value()))
        from editor import cache_housekeeping
        self.config.set('Editor', cache_housekeeping.LIMIT_KEY, str(self.cache_limit_spin.value()))
        cache_housekeeping.prune_in_background(self.cache_limit_spin.value())
        
        self.config.set('Display', 'sync_selection', str(self.sync_selection_checkbox.isChecked()))
        self.config.set('Display', 'click_select_3d', str(self.click_select_3d_checkbox.isChecked()))
        self.config.set('Display', 'hide_hidden_lights',
                        str(self.hide_hidden_lights_checkbox.isChecked()))
        from engine import tool_textures
        self.config.set('Display', tool_textures.OPACITY_KEY, str(self.tool_opacity_slider.value()))
        self.config.set('Display', 'show_connections', str(self.show_connections_checkbox.isChecked()))
        self.config.set('Display', 'locked_not_selectable_2d', str(self.locked_not_selectable_checkbox.isChecked()))
        
        self.config.set('Display', 'show_fps', str(self.show_fps_checkbox.isChecked()))
        self.config.set('Display', 'always_show_sysmon', str(self.always_show_sysmon_checkbox.isChecked()))
        self.config.set('Display', 'always_show_io_debug', str(self.always_show_io_debug_checkbox.isChecked()))
        self.config.set('Display', 'font_size', str(self.font_size_spinbox.value()))
        self.config.set('Display', 'ui_scale', self.ui_scale_combo.currentData())
        self.config.set('Display', 'vsync', str(self.vsync_checkbox.isChecked()))
        self.config.set('Display', 'high_dpi_scaling', str(self.dpi_scaling_checkbox.isChecked()))
        self.config.set('Display', 'big_toolbar_buttons', str(self.big_toolbar_buttons_checkbox.isChecked()))
        # Toolbar Zoom is gone: drop its old key so it stops lingering.
        if self.config.has_option('Display', 'ToolbarZoom'):
            self.config.remove_option('Display', 'ToolbarZoom')
        self.config.set('Display', 'animate_connections', str(self.animate_connections_checkbox.isChecked()))
        
        if not self.config.has_section('Editor'):
            self.config.add_section('Editor')
        property_editor, toolbar = TOOLTIP_CHOICES[self.tooltips_combo.currentIndex()][1]
        self.config.set('Editor', 'property_editor_tooltips', str(property_editor))
        self.config.set('Editor', 'toolbar_tooltips', str(toolbar))

        if not self.config.has_section('Renderer'): 
            self.config.add_section('Renderer')
        self.config.set('Renderer', 'lowpower_mode', str(self.lowpower_mode_checkbox.isChecked()))
        self.config.set('Renderer', 'shadows_enabled', str(self.shadows_enabled_checkbox.isChecked()))
        self.config.set('Renderer', 'renderer',
                        self.renderer_combo.currentData() or hd_graphics.DEFAULT_RENDERER)
        self.config.set('Renderer', 'anisotropy', str(self.anisotropy_combo.currentData()))
        # Water quality is per water brush now; drop the old global key.
        self.config.remove_option('Renderer', 'water_quality')
        
        self.config.set('Display', 'show_hud', str(self.show_hud_checkbox.isChecked()))
        self.config.set('Display', 'show_glasses', str(self.show_glasses_checkbox.isChecked()))

        if not self.config.has_section('Appearance'):
            self.config.add_section('Appearance')
        self.config.set('Appearance', 'glasses', self.selected_glasses())
        store_pickup_look(self.config, self.selected_pickup_look())
        
        if not self.config.has_section('Settings'):
            self.config.add_section('Settings')
        from engine.physics import DEFAULT_PHYSICS_MODE
        physics_mode = self.physics_combo.currentData() or DEFAULT_PHYSICS_MODE
        self.config.set('Settings', 'physics_mode', str(physics_mode))
        # The old switch too, for a Fio that reads only that.
        self.config.set('Settings', 'physics', str(physics_mode != 'off'))
        self.config.set('Settings', 'gore', str(self.gore_combo.currentIndex()))
        self.config.set('Settings', 'restore_world_on_stop',
                        str(self.restore_world_checkbox.isChecked()))
        self.config.set('Settings', 'save_mode',
                        self.save_mode_combo.currentData() or 'full')

        if not self.config.has_section('Controls'): 
            self.config.add_section('Controls')
        self.config.set('Controls', 'invert_mouse', str(self.invert_mouse_checkbox.isChecked()))
        self.config.set('Controls', 'middle_click_drag', str(self.middle_click_drag_checkbox.isChecked()))
        self.config.set('Controls', 'p2_turn_sensitivity', str(self.p2_turn_sensitivity_spin.value()))
        
        if not self.config.has_section('Audio'):
            self.config.add_section('Audio')
        self.config.set('Audio', 'sound_volume', str(self.sound_volume_slider.value()))
        self.config.set('Audio', 'music_volume', str(self.music_volume_slider.value()))

        if not self.config.has_section('Kiosk'):
            self.config.add_section('Kiosk')
        self.config.set('Kiosk', 'window_mode', self.kiosk_mode_combo.currentText())
        self.config.set('Kiosk', 'res_width', str(self.kiosk_res_w.value()))
        self.config.set('Kiosk', 'res_height', str(self.kiosk_res_h.value()))
        self.config.set('Kiosk', 'native_surface',
                        str(self.native_surface_checkbox.isChecked()))
        self.config.set('Kiosk', 'launch_in_editor',
                        str(self.launch_in_editor_checkbox.isChecked()))
        if not self.config.has_section('AssetBrowser'):
            self.config.add_section('AssetBrowser')
        self.config.set('AssetBrowser', 'HideFiopakTextures',
                        str(not self.show_pack_textures_checkbox.isChecked()))

        self.config.set('Display', 'place_camera_at_player_start',
                str(self.place_camera_at_player_start_checkbox.isChecked()))

    def _restart_application(self):
        """Close the editor through its normal shutdown, then start it again.

        Unsaved work has already been settled by :meth:`_confirm_restart`, so
        the close does not prompt again, but it still runs the usual teardown
        (layout saved, logic thread stopped). The new process is started with
        an argument list -- no shell, and no ``os.execl`` that splits a path
        containing spaces on Windows -- and only once the close went through.
        """
        import subprocess
        from PyQt5.QtWidgets import QApplication

        frozen = getattr(sys, 'frozen', False) or "__compiled__" in globals()
        if frozen:
            command = [sys.executable] + sys.argv[1:]
        else:
            command = [sys.executable, os.path.abspath(sys.argv[0])] + sys.argv[1:]

        window = self.main_window
        if window is not None:
            window._quit_without_prompt = True
            try:
                closed = window.close()
            except Exception:
                closed = False
            if not closed:
                window._quit_without_prompt = False
                return
        try:
            subprocess.Popen(command, cwd=os.getcwd())
        except OSError as error:
            print(f"Restart failed: {error}")
        QApplication.quit()