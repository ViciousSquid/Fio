"""[Kiosk] native_surface is on by default and is its own setting: choosing a
renderer -- in Settings, on the bottom bar or with ``r_renderer`` -- leaves it
as it is. Native presentation skips Qt's composition copy whichever renderer
draws, and matters most where a frame has the fewest passes (Classic)."""

import pytest

from editor.console_commands import ConsoleCommandHandler
from engine import hd_graphics

pytestmark = pytest.mark.qt


def _unsaid(config):
    """*config* without a [Kiosk] native_surface value."""
    if config.has_section('Kiosk'):
        config.remove_option('Kiosk', 'native_surface')


def test_on_when_the_settings_do_not_say(main_window):
    _unsaid(main_window.config)
    assert main_window.kiosk_native_surface_enabled() is True


def test_the_settings_box_does_not_follow_the_renderer(main_window):
    from editor.SettingsWindow import SettingsWindow
    _unsaid(main_window.config)
    window = SettingsWindow(main_window.config, main_window)
    try:
        combo, box = window.renderer_combo, window.native_surface_checkbox
        assert box.isChecked() is True
        for name in (hd_graphics.CLASSIC, hd_graphics.HD_HIGH_NAME, hd_graphics.CLASSIC):
            combo.setCurrentIndex(combo.findData(name))
            assert box.isChecked() is True
        box.setChecked(False)
        combo.setCurrentIndex(combo.findData(hd_graphics.HD_HIGH_NAME))
        assert box.isChecked() is False
    finally:
        window.close()
        window.deleteLater()


@pytest.mark.parametrize('target', sorted(hd_graphics.REGISTRY_NAME.values()))
def test_the_console_switch_leaves_it(main_window, monkeypatch, target):
    view = main_window.view_3d
    other = next(name for name in hd_graphics.REGISTRY_NAME.values() if name != target)
    # renderer_mode is a read-only property of the view: stand in for it.
    mode_now = [other]
    monkeypatch.setattr(type(view), 'renderer_mode',
                        property(lambda self: mode_now[0]))

    def switch(mode):
        mode_now[0] = mode
        return True

    monkeypatch.setattr(view, 'switch_renderer', switch)
    asked = []
    monkeypatch.setattr(main_window, 'set_kiosk_native_surface', asked.append)
    ConsoleCommandHandler(main_window).handle_command("r_renderer %s" % target)
    assert mode_now == [target]
    assert asked == []


def test_the_bar_and_a_fallback_leave_it(main_window, monkeypatch):
    monkeypatch.setattr(main_window, 'apply_renderer_setting', lambda: True)
    asked = []
    monkeypatch.setattr(main_window, 'set_kiosk_native_surface', asked.append)
    box = main_window.renderer_combobox
    for name in ("HD_High", "Classic"):
        box.setCurrentIndex(box.findData(name))
        assert main_window.config.get('Renderer', 'renderer') == name
    main_window.renderer_fell_back(
        hd_graphics.REGISTRY_NAME[hd_graphics.HD_HIGH_NAME],
        hd_graphics.REGISTRY_NAME[hd_graphics.CLASSIC])
    assert main_window.config.get('Renderer', 'renderer') == hd_graphics.CLASSIC
    assert asked == []


def test_the_box_sits_beside_vsync_on_the_advanced_tab(main_window):
    from PyQt5.QtWidgets import QGroupBox
    from editor.SettingsWindow import SettingsWindow
    _unsaid(main_window.config)
    window = SettingsWindow(main_window.config, main_window)
    try:
        box, vsync = window.native_surface_checkbox, window.vsync_checkbox
        assert box.isChecked() is True
        assert box.text() == "Native Surface"
        assert window.advanced_tab.isAncestorOf(box)
        assert box.parentWidget() is vsync.parentWidget() is window.advanced_tab
        row = next(window.advanced_tab.layout().itemAt(i).layout()
                   for i in range(window.advanced_tab.layout().count())
                   if window.advanced_tab.layout().itemAt(i).layout() is not None
                   and window.advanced_tab.layout().itemAt(i).layout().indexOf(box) >= 0)
        assert row.indexOf(vsync) >= 0
        titles = [g.title() for g in window.findChildren(QGroupBox)]
        assert "Frame Pacing" not in titles
    finally:
        window.close()
        window.deleteLater()
