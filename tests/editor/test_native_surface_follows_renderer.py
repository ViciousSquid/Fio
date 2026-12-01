"""Enabling HD_High turns [Kiosk] native_surface on; leaving it turns it off."""

import pytest

from editor.console_commands import ConsoleCommandHandler
from engine import hd_graphics

pytestmark = pytest.mark.qt


def test_the_settings_box_follows_the_renderer_choice(main_window):
    from editor.SettingsWindow import SettingsWindow
    window = SettingsWindow(main_window.config, main_window)
    try:
        combo, box = window.renderer_combo, window.native_surface_checkbox
        combo.setCurrentIndex(combo.findData(hd_graphics.HD_HIGH_NAME))
        assert box.isChecked() is True
        combo.setCurrentIndex(combo.findData(hd_graphics.CLASSIC))
        assert box.isChecked() is False
        # The box stays the author's to change after the renderer is chosen.
        combo.setCurrentIndex(combo.findData(hd_graphics.HD_HIGH_NAME))
        box.setChecked(False)
        assert combo.currentData() == hd_graphics.HD_HIGH_NAME
        assert box.isChecked() is False
    finally:
        window.close()
        window.deleteLater()


@pytest.mark.parametrize('target, expected', [
    (hd_graphics.REGISTRY_NAME[hd_graphics.HD_HIGH_NAME], True),
    (hd_graphics.REGISTRY_NAME[hd_graphics.CLASSIC], False)])
def test_the_console_switch_sets_it(main_window, monkeypatch, target, expected):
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
    assert asked == [expected]


def test_switching_to_the_renderer_already_in_use_changes_nothing(main_window, monkeypatch):
    view = main_window.view_3d
    monkeypatch.setattr(view, 'switch_renderer', lambda mode: True)
    asked = []
    monkeypatch.setattr(main_window, 'set_kiosk_native_surface', asked.append)
    ConsoleCommandHandler(main_window).handle_command("r_renderer %s" % view.renderer_mode)
    assert asked == []
