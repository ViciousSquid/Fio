"""The console's ``play`` and ``stop``: the Play / Stop button, typed."""

import pytest
from PyQt5.QtWidgets import QApplication

from editor.console_commands import ConsoleCommandHandler

pytestmark = pytest.mark.qt


@pytest.fixture
def console(main_window, monkeypatch):
    presses = []
    monkeypatch.setattr(main_window, 'enter_play_mode', lambda: presses.append('pressed'))
    return main_window, ConsoleCommandHandler(main_window), presses


def _run(commands, line, **kwargs):
    commands.handle_command(line, **kwargs)
    for _ in range(3):
        QApplication.processEvents()


@pytest.mark.parametrize("line", ["play", "PLAY", "Play", "  play  "])
def test_play_presses_the_play_button(console, line):
    _window, commands, presses = console
    _run(commands, line)
    assert presses == ['pressed']


@pytest.mark.parametrize("line", ["stop", "STOP"])
def test_stop_presses_the_stop_button_during_play(console, line):
    window, commands, presses = console
    window.view_3d.play_mode = True
    try:
        _run(commands, line)
    finally:
        window.view_3d.play_mode = False
    assert presses == ['pressed']


def test_stop_does_nothing_in_the_editor(console):
    _window, commands, presses = console
    _run(commands, "stop")
    assert presses == []


def test_play_does_nothing_during_play(console):
    window, commands, presses = console
    window.view_3d.play_mode = True
    try:
        _run(commands, "play")
    finally:
        window.view_3d.play_mode = False
    assert presses == []


def test_map_logic_cannot_run_them(console):
    window, commands, presses = console
    _run(commands, "play", from_map=True)
    window.view_3d.play_mode = True
    try:
        _run(commands, "stop", from_map=True)
    finally:
        window.view_3d.play_mode = False
    assert presses == []


def test_help_lists_them(console):
    _window, commands, _ = console
    listed = {name for _title, _intro, entries in commands.HELP_SECTIONS
              for names, _text in entries for name in names}
    assert {'play', 'stop'} <= listed


@pytest.fixture
def toggling(main_window, monkeypatch):
    """The Play button as it behaves: each press flips Play."""
    presses = []
    view = main_window.view_3d

    def press():
        presses.append('pressed')
        view.play_mode = not view.play_mode

    monkeypatch.setattr(main_window, 'enter_play_mode', press)
    yield main_window, ConsoleCommandHandler(main_window), presses
    view.play_mode = False


def test_two_play_commands_queued_together_start_play_once(toggling):
    window, commands, presses = toggling
    # Both dispatched before either takes effect (a busy UI thread, a key
    # bound to it pressed twice): the second must not stop the first's Play.
    commands.handle_command("play")
    commands.handle_command("play")
    for _ in range(3):
        QApplication.processEvents()
    assert presses == ['pressed']
    assert window.view_3d.play_mode is True


def test_two_stop_commands_queued_together_stop_play_once(toggling):
    window, commands, presses = toggling
    window.view_3d.play_mode = True
    commands.handle_command("stop")
    commands.handle_command("stop")
    for _ in range(3):
        QApplication.processEvents()
    assert presses == ['pressed']
    assert window.view_3d.play_mode is False


def test_stop_in_kiosk_mode_brings_the_editor_back(toggling, monkeypatch):
    window, commands, presses = toggling
    left = []
    monkeypatch.setattr(window, 'exit_kiosk_mode',
                        lambda **kwargs: left.append(kwargs))
    monkeypatch.setattr(window, 'is_kiosk_mode', True, raising=False)
    window.view_3d.play_mode = True
    _run(commands, "stop")
    # Kiosk mode hid the docks and menus for the Play: leaving it is what
    # restores them, not the bare Play button.
    assert left == [{'keep_play_mode': False, 'confirm': False}]
    assert presses == []
