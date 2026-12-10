"""F11 switches to the next renderer -- Classic, HD_High, any other
registered -- round to the first, always as the bottom bar's Renderer box
shows it (MainWindow.cycle_renderer)."""

import pytest

pytestmark = pytest.mark.qt

from PyQt5.QtCore import Qt
from PyQt5.QtGui import QKeyEvent
from PyQt5.QtCore import QEvent

from engine import hd_graphics


@pytest.fixture
def switching(main_window, monkeypatch):
    view = main_window.view_3d
    mode_now = [hd_graphics.REGISTRY_NAME[hd_graphics.CLASSIC]]
    monkeypatch.setattr(type(view), 'renderer_mode', property(lambda self: mode_now[0]))

    def switch(mode):
        mode_now[0] = mode
        return True

    monkeypatch.setattr(view, 'switch_renderer', switch)
    monkeypatch.setattr(view, 'renderer', type('R', (), {'lowpower_mode': False})(),
                        raising=False)
    main_window.config.set('Renderer', 'renderer', hd_graphics.CLASSIC) \
        if main_window.config.has_section('Renderer') else (
            main_window.config.add_section('Renderer'),
            main_window.config.set('Renderer', 'renderer', hd_graphics.CLASSIC))
    monkeypatch.setattr(main_window, 'save_config', lambda *a, **k: None)
    monkeypatch.setattr(main_window, 'CYCLE_RENDERER_GAP', 0.0)
    main_window.sync_renderer_combobox()
    return main_window, mode_now


def _names(box):
    return [box.itemData(i) for i in range(box.count())]


def test_f11_goes_round_every_renderer_in_the_box_and_back(switching):
    window, mode_now = switching
    box = window.renderer_combobox
    names = _names(box)
    assert len(names) >= 2
    start = box.currentIndex()
    seen = []
    for step in range(len(names)):
        window.cycle_renderer()
        expected = names[(start + step + 1) % len(names)]
        assert box.currentData() == expected
        assert window.config.get('Renderer', 'renderer') == expected
        assert mode_now[0] == hd_graphics.registry_name(expected)
        seen.append(expected)
    assert seen[-1] == names[start], "round to where it began"


def test_a_renderer_that_cannot_start_leaves_the_box_with_the_one_drawing(switching, monkeypatch):
    window, mode_now = switching
    monkeypatch.setattr(window.view_3d, 'switch_renderer', lambda mode: False)
    window.cycle_renderer()
    assert window.renderer_combobox.currentData() == hd_graphics.display_name(mode_now[0])
    assert window.config.get('Renderer', 'renderer') == hd_graphics.display_name(mode_now[0])


@pytest.mark.parametrize("where", ["main_window", "view_3d", "view_2d"])
def test_f11_reaches_it_wherever_the_keyboard_is(main_window, monkeypatch, where):
    calls = []
    monkeypatch.setattr(main_window, 'cycle_renderer', lambda: calls.append(1))
    target = {"main_window": main_window, "view_3d": main_window.view_3d,
              "view_2d": main_window.view_top}[where]
    if target is None:
        pytest.skip("no 2D view")
    target.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_F11, Qt.NoModifier))
    assert calls == [1]


def test_presses_closer_than_half_a_second_are_ignored(switching, monkeypatch):
    import editor.main_window as mw
    window, mode_now = switching
    monkeypatch.setattr(window, 'CYCLE_RENDERER_GAP', 0.5)
    clock = [1000.0]
    monkeypatch.setattr(mw.time, 'monotonic', lambda: clock[0])
    box = window.renderer_combobox
    first = box.currentData()
    assert window.cycle_renderer() is not None
    second = box.currentData()
    assert second != first
    for dt in (0.0, 0.1, 0.49):
        clock[0] = 1000.0 + dt
        assert window.cycle_renderer() is None, "within the gap: ignored"
        assert box.currentData() == second
    clock[0] = 1000.5
    assert window.cycle_renderer() is not None
    assert box.currentData() != second
