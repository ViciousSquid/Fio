"""``phys_mode``: the Physics setting from the console -- Off or Soma --
saved as the Settings dropdown saves it."""
import pytest

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

import editor.console_commands as console_commands  # noqa: E402
from editor.console_commands import ConsoleCommandHandler  # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def console(main_window, monkeypatch):
    logged = []
    monkeypatch.setattr(console_commands, "debug_log",
                        lambda level, message: logged.append((level, message)))
    monkeypatch.setattr(main_window, "save_config", lambda *a, **k: None)
    return ConsoleCommandHandler(main_window), main_window, logged


def test_phys_mode_saves_the_setting(console):
    from engine.physics import physics_mode_from
    handler, window, logged = console
    for mode in ('off', 'soma'):
        handler.handle_command(f"phys_mode {mode}")
        assert physics_mode_from(window.config) == mode
        assert window.config.getboolean('Settings', 'physics') is (mode != 'off')
        assert 'next Play' in logged[-1][1]
    handler.handle_command("phys_mode")
    assert 'Soma' in logged[-1][1]
    handler.handle_command("phys_mode turbo")
    assert logged[-1][0] == "Warning"
    assert physics_mode_from(window.config) == 'soma'


def test_phys_mode_is_the_users_alone(console):
    handler, _window, _logged = console
    assert 'phys_mode' in handler.USER_ONLY_COMMANDS
