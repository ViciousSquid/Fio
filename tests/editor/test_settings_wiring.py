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
from types import SimpleNamespace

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


def test_the_3d_view_reads_its_settings():
    from engine.qt_game_view import QtGameView
    config = configparser.ConfigParser()
    view = SimpleNamespace()
    QtGameView.read_view_settings(view, config)
    assert (view.highlight_selection, view.click_select_3d, view.invert_mouse) == (
        True, False, False), "the defaults"
    config['Display'] = {'sync_selection': 'False', 'click_select_3d': 'True'}
    config['Controls'] = {'invert_mouse': 'True'}
    QtGameView.read_view_settings(view, config)
    assert (view.highlight_selection, view.click_select_3d, view.invert_mouse) == (
        False, True, True)


def test_invert_mouse_look_flips_the_vertical_movement():
    from engine.qt_game_view import QtGameView
    sent = []
    view = SimpleNamespace(
        invert_mouse=False,
        game_state=SimpleNamespace(set_mouse_delta=lambda dx, dy: sent.append((dx, dy))))
    QtGameView._look_delta(view, 3, 4)
    view.invert_mouse = True
    QtGameView._look_delta(view, 3, 4)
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
