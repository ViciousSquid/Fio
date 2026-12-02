"""``phys_mode``: the Physics setting from the console -- Off, Soma Basic or
Soma Advanced -- saved as the Settings dropdown saves it."""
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
    for mode in ('off', 'basic', 'advanced'):
        handler.handle_command(f"phys_mode {mode}")
        assert physics_mode_from(window.config) == mode
        assert window.config.getboolean('Settings', 'physics') is (mode != 'off')
    handler.handle_command("phys_mode")
    assert 'Soma Advanced' in logged[-1][1]
    handler.handle_command("phys_mode turbo")
    assert logged[-1][0] == "Warning"
    assert physics_mode_from(window.config) == 'advanced'


def test_phys_mode_changes_a_running_somas_mode_at_once(console):
    from engine.physics.soma import Soma
    from engine.spatial_grid import SpatialGrid
    handler, window, logged = console
    session = window.view_3d.logic_thread.session_runtime
    world = Soma(SpatialGrid())
    session.physics_world = world
    try:
        handler.handle_command("phys_mode advanced")
        assert world.mode == 'advanced' and session.physics_mode == 'advanced'
        handler.handle_command("phys_mode basic")
        assert world.mode == 'basic' and '(now)' in logged[-1][1]
        handler.handle_command("phys_mode off")             # from the next Play
        assert world.mode == 'basic' and 'next Play' in logged[-1][1]
    finally:
        session.physics_world = None


def test_phys_mode_is_the_users_alone(console):
    handler, _window, _logged = console
    assert 'phys_mode' in handler.USER_ONLY_COMMANDS
