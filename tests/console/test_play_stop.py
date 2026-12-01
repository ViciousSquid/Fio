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
