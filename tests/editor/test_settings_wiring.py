"""Every Settings checkbox does what it says, and stays as it was left.

* Autosave (Editor tab) is loaded from and saved to ``[Editor]
  autosave_enabled`` / ``autosave_interval``, the keys MainWindow's
  autosave timer reads.
* Highlight selected brushes, Click to select in 3D and Invert Mouse Look
  are read by the 3D view (``read_view_settings``).
* Show connection lines is the I/O links' state: F1 and the menu change it,
  and it is remembered.
* Show Caulk and Selection Transparency, which changed nothing, are gone.
"""

import configparser
import os
import sys

import pytest

sys.path.insert(0, os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..")))

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

pytestmark = pytest.mark.qt


def _dialog(config):
    from editor.SettingsWindow import SettingsWindow
    return SettingsWindow(config)


def test_autosave_is_loaded_and_saved_under_editor(qt_app):
    config = configparser.ConfigParser()
    config['Editor'] = {'autosave_enabled': 'False', 'autosave_interval': '25'}
    dialog = _dialog(config)
    try:
        assert not dialog.autosave_checkbox.isChecked()
        assert dialog.autosave_interval_spin.value() == 25
        dialog.autosave_checkbox.setChecked(True)
        dialog.autosave_interval_spin.setValue(7)
        dialog._save_settings()
    finally:
        dialog.deleteLater()
    assert config.getboolean('Editor', 'autosave_enabled') is True
    assert config.getint('Editor', 'autosave_interval') == 7


def test_the_settings_that_changed_nothing_are_gone(qt_app):
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    try:
        assert not hasattr(dialog, 'show_caulk_checkbox')
        assert not hasattr(dialog, 'selection_transparency_slider')
        dialog._save_settings()
    finally:
        dialog.deleteLater()
    assert not config.has_option('Display', 'show_caulk')
    assert not config.has_option('Display', 'selection_transparency')


def test_the_3d_view_reads_its_settings(main_window):
    view = main_window.view_3d
    config = configparser.ConfigParser()
    view.read_view_settings(config)
    assert (view.highlight_selection, view.click_select_3d, view.invert_mouse) == (
        True, False, False), "the defaults"
    config['Display'] = {'sync_selection': 'False', 'click_select_3d': 'True'}
    config['Controls'] = {'invert_mouse': 'True'}
    view.read_view_settings(config)
    assert (view.highlight_selection, view.click_select_3d, view.invert_mouse) == (
        False, True, True)


def test_invert_mouse_look_flips_the_vertical_movement(main_window):
    view = main_window.view_3d
    sent = []
    view.game_state.consume_mouse_delta()
    view.invert_mouse = False
    view._look_delta(3, 4)
    sent.append(view.game_state.consume_mouse_delta())
    view.invert_mouse = True
    view._look_delta(3, 4)
    sent.append(view.game_state.consume_mouse_delta())
    assert sent == [(3.0, 4.0), (3.0, -4.0)]


def test_connection_lines_follow_the_setting_and_f1_is_remembered(main_window):
    window = main_window
    window.config.set('Display', 'show_connections', 'True') if window.config.has_section(
        'Display') else window.config.read_dict({'Display': {'show_connections': 'True'}})
    saved = []
    window.save_config = lambda: saved.append(True)
    window.set_connection_links_enabled(False)
    assert window.show_logic_links is False
    assert window.config.get('Display', 'show_connections') == 'False'
    assert saved, "F1's choice is written to settings.ini"
    window.set_connection_links_enabled(True)
    assert window.config.get('Display', 'show_connections') == 'True'


def test_click_to_select_lets_a_plain_click_select_in_3d(main_window, monkeypatch):
    from PyQt5.QtCore import QPoint, Qt
    from PyQt5.QtTest import QTest

    window = main_window
    view = window.view_3d
    brush = {'id': 'b', 'name': 'b', 'pos': [0, 0, 0], 'size': [64, 64, 64]}
    window.state.brushes.append(brush)
    picking = view.picking

    def pick_object(mx, my, cycle=False):
        picking.last_pick_distance = 100.0
        return brush

    monkeypatch.setattr(picking, 'get_object_at_3d', pick_object)
    monkeypatch.setattr(picking, 'terrain_pick_distance', lambda mx, my: None)
    gizmo_presses = []
    monkeypatch.setattr(view.gizmo, 'press',
                        lambda x, y: gizmo_presses.append((x, y)) and False)

    view.click_select_3d = False
    QTest.mouseClick(view, Qt.LeftButton, Qt.NoModifier, QPoint(20, 20))
    assert window.primary_selection() is not brush, "off: a plain click does not select"

    view.click_select_3d = True
    QTest.mouseClick(view, Qt.LeftButton, Qt.NoModifier, QPoint(20, 20))
    assert window.primary_selection() is brush
    assert gizmo_presses, "the gizmo is offered the press first"

    window.set_selected_objects([])
    monkeypatch.setattr(view.gizmo, 'press', lambda x, y: True)   # on a handle
    QTest.mouseClick(view, Qt.LeftButton, Qt.NoModifier, QPoint(20, 20))
    assert window.primary_selection() is not brush, "a press on the gizmo drags it"


def test_every_tab_title_is_shown_in_full_whatever_the_font(qt_app):
    # macOS draws the tab titles larger than Linux: the window grows to the
    # whole tab bar rather than eliding them ("Edi...", "Displ...").
    from PyQt5.QtCore import Qt
    from PyQt5.QtGui import QFont
    dialog = _dialog(configparser.ConfigParser())
    try:
        font = QFont(dialog.font())
        font.setPointSize(max(font.pointSize(), 1) * 2)
        dialog.tabs.tabBar().setFont(font)
        dialog.show()
        qt_app.processEvents()
        bar = dialog.tabs.tabBar()
        assert dialog.tabs.elideMode() == Qt.ElideNone
        assert dialog.width() >= bar.sizeHint().width()
        metrics = bar.fontMetrics()
        for i in range(bar.count()):
            assert bar.tabRect(i).width() >= metrics.horizontalAdvance(bar.tabText(i)), bar.tabText(i)
    finally:
        dialog.close()
        dialog.deleteLater()


def _tab_of(dialog, widget):
    from PyQt5.QtWidgets import QWidget
    for i in range(dialog.tabs.count()):
        page = dialog.tabs.widget(i)
        if page is widget or page.isAncestorOf(widget):
            return dialog.tabs.tabText(i)
    return None


def test_advanced_graphics_live_on_their_own_tab_reached_from_display(qt_app):
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    try:
        assert dialog.tabs.tabText(dialog.tabs.count() - 1) == "Advanced"
        for widget in (dialog.anisotropy_combo, dialog.vsync_checkbox, dialog.kiosk_mode_combo,
                       dialog.kiosk_res_w, dialog.kiosk_res_h, dialog.renderer_combo,
                       dialog.lowpower_mode_checkbox, dialog.shadows_enabled_checkbox,
                       dialog.lowpower_detected_label):
            assert _tab_of(dialog, widget) == "Advanced", widget
        # Nothing of it is left on Display or Play Modes.
        assert _tab_of(dialog, dialog.advanced_graphics_button) == "Display"
        dialog.tabs.setCurrentIndex(0)
        dialog.advanced_graphics_button.click()
        assert dialog.tabs.currentWidget() is dialog.advanced_tab
        labels = [dialog.anisotropy_combo.itemText(i) for i in range(dialog.anisotropy_combo.count())]
        assert labels == ["Default (Classic 2x, HD_High 8x)", "2x", "4x", "8x", "16x"], \
            "2x is the least: no Off"
        assert dialog.anisotropy_combo.currentData() == 0, "Default unless set"
    finally:
        dialog.deleteLater()


def test_anisotropy_is_saved_and_read_back(qt_app):
    from engine.texture_filtering import read_anisotropy
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    try:
        dialog.anisotropy_combo.setCurrentIndex(dialog.anisotropy_combo.findData(4))
        dialog._save_settings()
    finally:
        dialog.deleteLater()
    assert config.get('Renderer', 'anisotropy') == '4'
    assert read_anisotropy(config) == 4
    again = _dialog(config)
    try:
        assert again.anisotropy_combo.currentData() == 4
    finally:
        again.deleteLater()


@pytest.mark.parametrize("stored, expected", [
    (None, 0), ("0", 0), ("1", 2), ("2", 2), ("8", 8), ("12", 8), ("64", 16), ("x", 0)])
def test_read_anisotropy(stored, expected):
    from engine.texture_filtering import read_anisotropy
    config = configparser.ConfigParser()
    if stored is not None:
        config['Renderer'] = {'anisotropy': stored}
    assert read_anisotropy(config) == expected


@pytest.mark.parametrize("answers, changed", [
    (("no", "no"), []),
    (("yes", "no"), ["Low-power Mode"]),
    (("no", "yes"), ["Dynamic Shadows"]),
    (("yes", "yes"), ["Low-power Mode", "Dynamic Shadows"]),
])
def test_auto_detect_asks_yes_or_no_for_each_setting(qt_app, monkeypatch, answers, changed):
    from PyQt5.QtWidgets import QMessageBox
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    asked = []
    try:
        monkeypatch.setattr(dialog, '_detect_lowpower_platform',
                            lambda: (True, "Raspberry Pi 4"))
        dialog.lowpower_mode_checkbox.setChecked(False)
        dialog.shadows_enabled_checkbox.setChecked(True)
        replies = iter(answers)

        def question(parent, title, text, buttons, default):
            asked.append(text)
            assert default == QMessageBox.No, "No unless the user says yes"
            return QMessageBox.Yes if next(replies) == "yes" else QMessageBox.No
        monkeypatch.setattr(QMessageBox, 'question', staticmethod(question))
        assert dialog._auto_detect_renderer_settings() == changed
        assert len(asked) == 2, "one question per setting"
        assert all("Raspberry Pi 4" in text for text in asked)
        assert "Low-power Mode ON" in asked[0] and "Dynamic Shadows OFF" in asked[1]
        assert dialog.lowpower_mode_checkbox.isChecked() is ("Low-power Mode" in changed)
        assert dialog.shadows_enabled_checkbox.isChecked() is ("Dynamic Shadows" not in changed)
    finally:
        dialog.deleteLater()


def test_auto_detect_asks_only_about_settings_that_differ(qt_app, monkeypatch):
    from PyQt5.QtWidgets import QMessageBox
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    asked = []
    try:
        monkeypatch.setattr(dialog, '_detect_lowpower_platform',
                            lambda: (True, "Raspberry Pi 4"))
        dialog.lowpower_mode_checkbox.setChecked(True)      # already suits
        dialog.shadows_enabled_checkbox.setChecked(True)
        monkeypatch.setattr(QMessageBox, 'question', staticmethod(
            lambda parent, title, text, *a: asked.append(text) or QMessageBox.Yes))
        assert dialog._auto_detect_renderer_settings() == ["Dynamic Shadows"]
        assert len(asked) == 1 and "Dynamic Shadows" in asked[0]
    finally:
        dialog.deleteLater()


def test_auto_detect_asks_nothing_when_the_settings_already_suit(qt_app, monkeypatch):
    from PyQt5.QtWidgets import QMessageBox
    config = configparser.ConfigParser()
    dialog = _dialog(config)
    try:
        monkeypatch.setattr(dialog, '_detect_lowpower_platform', lambda: (False, "Desktop GPU"))
        dialog.lowpower_mode_checkbox.setChecked(False)
        dialog.shadows_enabled_checkbox.setChecked(True)
        told = []
        monkeypatch.setattr(QMessageBox, 'question', staticmethod(
            lambda *a, **k: pytest.fail("nothing to ask")))
        monkeypatch.setattr(QMessageBox, 'information', staticmethod(
            lambda parent, title, text: told.append(text)))
        assert dialog._auto_detect_renderer_settings() == []
        assert told and "nothing to change" in told[0]
    finally:
        dialog.deleteLater()
