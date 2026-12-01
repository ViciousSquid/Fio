"""Debug > PLAY: the toolbar's Play / Stop button, in the menu."""

import pytest

pytestmark = pytest.mark.qt


def test_play_is_the_debug_menus_first_item(main_window):
    actions = main_window.debug_menu.actions()
    assert actions[0] is main_window.play_action
    assert actions[0].text() == 'PLAY'
    assert actions[1].isSeparator()


def test_it_does_what_the_play_button_does(main_window, monkeypatch):
    calls = []
    monkeypatch.setattr(main_window, 'enter_play_mode', lambda: calls.append('toggled'))
    main_window.play_action.trigger()
    assert calls == ['toggled']


def test_it_is_named_stop_while_a_play_is_running(main_window):
    window = main_window
    view = window.view_3d
    assert window.play_action.text() == 'PLAY'
    view.play_mode = True
    try:
        window.update_play_button_color()
        assert window.play_action.text() == 'STOP'
        assert window.play_button.text() == 'Stop'
    finally:
        view.play_mode = False
        window.update_play_button_color()
    assert window.play_action.text() == 'PLAY'
