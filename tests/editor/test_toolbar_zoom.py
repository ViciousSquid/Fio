"""Toolbar Zoom: the toolbar's icons swell under the cursor.

``[Display] ToolbarZoom`` (Settings > Display, the console's ``ToolbarZoom``)
draws the icon under the cursor larger and its neighbours a little less so,
inside the strip; the Play button keeps its size and its label swells. Off,
nothing of it runs and the toolbar is the plain strip.
"""

import pytest
from PyQt5.QtCore import QPoint, Qt
from PyQt5.QtWidgets import QApplication

from editor import toolbar_zoom
from editor.console_commands import ConsoleCommandHandler
from editor.toolbar_zoom import MAX_SCALE, MIN_REST_SCALE, magnified, swell

pytestmark = pytest.mark.qt


def _strip(count=14, size=34.0, gap=4.0, start=10.0):
    return [(start + i * (size + gap), size) for i in range(count)]


# -- the layout: arithmetic ----------------------------------------------------

def test_the_icon_under_the_cursor_is_the_largest_and_others_fall_away():
    items = _strip()
    cursor = items[6][0] + 17.0
    placed = magnified(items, cursor, items[0][0], items[-1][0] + 34.0 + 20.0)
    scales = [scale for _start, _size, scale in placed]
    assert scales.index(max(scales)) == 6
    assert scales[6] > 1.3
    assert scales[5] > scales[4] > scales[3] and scales[7] > scales[8] > scales[9]
    assert MIN_REST_SCALE <= min(scales) <= 1.0


def test_the_icons_stay_in_order_inside_the_strip_with_their_gaps():
    items = _strip()
    low, high = items[0][0], items[-1][0] + 34.0 + 12.0
    for cursor in [low, low + 3.0, 100.0, 233.0, 400.0, high - 13.0]:
        placed = magnified(items, cursor, low, high)
        assert placed[0][0] >= low - 1e-6
        assert placed[-1][0] + placed[-1][1] <= high + 1e-6
        for (a_start, a_size, _a), (b_start, _b_size, _b) in zip(placed, placed[1:]):
            assert b_start - (a_start + a_size) == pytest.approx(4.0)


def test_the_icon_under_the_cursor_is_drawn_under_the_cursor():
    items = _strip()
    low, high = items[0][0], items[-1][0] + 34.0 + 12.0
    for index in range(len(items)):
        for share in (0.05, 0.5, 0.95):
            cursor = items[index][0] + share * 34.0
            start, size, _scale = magnified(items, cursor, low, high)[index]
            assert start - 1e-6 <= cursor <= start + size + 1e-6


def test_a_strip_with_no_room_swells_less_rather_than_spilling():
    items = _strip(count=5)
    low, high = items[0][0], items[-1][0] + 34.0       # no slack at all
    placed = magnified(items, items[2][0] + 17.0, low, high)
    assert placed[0][0] >= low - 1e-6
    assert placed[-1][0] + placed[-1][1] <= high + 1e-6
    assert max(scale for _s, _z, scale in placed) < MAX_SCALE


def test_the_swell_eases_from_the_cursor_to_nothing():
    assert swell(0.0, 100.0) == pytest.approx(MAX_SCALE)
    assert swell(100.0, 100.0) == 1.0 and swell(500.0, 100.0) == 1.0
    assert 1.0 < swell(60.0, 100.0) < swell(20.0, 100.0) < MAX_SCALE
    assert magnified([], 10.0, 0.0, 100.0) == []


# -- in the editor --------------------------------------------------------------

def _settle():
    for _ in range(4):
        QApplication.processEvents()


def test_it_is_off_unless_the_setting_asks(main_window):
    zoom = main_window.toolbar_zoom
    assert zoom.enabled is toolbar_zoom.wanted(main_window.config)
    main_window.set_toolbar_zoom(False, save=False)
    button = zoom.buttons()[3]
    zoom._follow(button.geometry().center())
    assert zoom.layout() == [] and not zoom._overlay.isVisible()


def test_on_the_icon_under_the_cursor_swells_and_the_buttons_do_not_move(main_window):
    main_window.set_toolbar_zoom(True, save=False)
    zoom = main_window.toolbar_zoom
    buttons = zoom.buttons()
    assert len(buttons) > 8
    where = [b.geometry() for b in buttons]
    zoom._follow(buttons[5].geometry().center())
    _settle()
    assert zoom._overlay.isVisible()
    drawn = zoom.layout()
    scales = [scale for _button, _rect, scale in drawn]
    assert scales.index(max(scales)) == 5 and scales[5] > 1.3
    rect = drawn[5][1]
    centre = buttons[5].geometry().center()
    assert rect.contains(centre.x(), centre.y())
    assert rect.width() > buttons[5].width() and rect.height() > buttons[5].height()
    # The real buttons are where they were: nothing in the layout moved.
    assert [b.geometry() for b in buttons] == where


def test_the_cursor_leaving_the_toolbar_puts_it_back(main_window):
    main_window.set_toolbar_zoom(True, save=False)
    zoom = main_window.toolbar_zoom
    zoom._follow(zoom.buttons()[2].geometry().center())
    assert zoom._overlay.isVisible()
    zoom._follow(QPoint(-50, -50))
    assert not zoom._overlay.isVisible() and zoom.layout() == []


def test_play_keeps_its_size_and_its_label_swells(main_window):
    main_window.set_toolbar_zoom(True, save=False)
    zoom = main_window.toolbar_zoom
    play = main_window.play_button
    size = play.size()
    zoom._follow(play.geometry().center())
    _settle()
    assert play._label_scale == pytest.approx(toolbar_zoom.PLAY_LABEL_SCALE)
    assert play.size() == size
    assert max(scale for _b, _r, scale in zoom.layout()) < 1.3     # no icon swells much
    zoom._follow(zoom.buttons()[0].geometry().center())
    assert play._label_scale == 1.0
    main_window.set_toolbar_zoom(False, save=False)
    assert play._label_scale == 1.0


def test_switching_it_off_while_swollen_puts_everything_back(main_window):
    main_window.set_toolbar_zoom(True, save=False)
    zoom = main_window.toolbar_zoom
    zoom._follow(zoom.buttons()[4].geometry().center())
    main_window.set_toolbar_zoom(False, save=False)
    assert not zoom._overlay.isVisible() and zoom.layout() == []


def test_the_setting_is_kept(main_window):
    main_window.set_toolbar_zoom(True, save=False)
    assert main_window.config.getboolean('Display', 'ToolbarZoom') is True
    assert toolbar_zoom.wanted(main_window.config) is True
    main_window.set_toolbar_zoom(False, save=False)
    assert main_window.config.getboolean('Display', 'ToolbarZoom') is False


@pytest.mark.parametrize("line,expected", [
    ("ToolbarZoom on", True), ("toolbarzoom off", False), ("TOOLBARZOOM ON", True)])
def test_the_console_command_switches_it(main_window, monkeypatch, line, expected):
    monkeypatch.setattr(main_window, 'save_config', lambda: None)
    ConsoleCommandHandler(main_window).handle_command(line)
    assert main_window.toolbar_zoom.enabled is expected


def test_the_console_command_alone_switches_it_over(main_window, monkeypatch):
    monkeypatch.setattr(main_window, 'save_config', lambda: None)
    main_window.set_toolbar_zoom(False, save=False)
    commands = ConsoleCommandHandler(main_window)
    commands.handle_command("ToolbarZoom")
    assert main_window.toolbar_zoom.enabled is True
    commands.handle_command("ToolbarZoom")
    assert main_window.toolbar_zoom.enabled is False
    commands.handle_command("ToolbarZoom", from_map=True)       # not for map logic
    assert main_window.toolbar_zoom.enabled is False


def test_settings_has_the_checkbox(main_window):
    from editor.SettingsWindow import SettingsWindow
    main_window.set_toolbar_zoom(True, save=False)
    window = SettingsWindow(main_window.config, main_window)
    try:
        assert window.toolbar_zoom_checkbox is not None
        assert window.toolbar_zoom_checkbox.isChecked() is True
    finally:
        window.close()
        window.deleteLater()
