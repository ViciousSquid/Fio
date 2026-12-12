"""``debugsounds [on|off]``: each player noise drawn on the floor as far as
monsters can hear it, cut by walls (engine.sound_debug). Off by default, and
nothing about it is computed while off."""

import numpy as np
import pytest

pytest.importorskip("PyQt5")

from editor.debug_console import get_debug_logger                  # noqa: E402
from editor.things import PlayerStart                              # noqa: E402
from tests.helpers.worlds import box_brush, level_data, make_thing, room  # noqa: E402

pytestmark = pytest.mark.qt


def _level():
    pillar = box_brush("pillar", (0.0, 128.0, 300.0), (128.0, 256.0, 128.0))
    return level_data(brushes=room(size=2000.0, height=300.0) + [pillar],
                      things=[make_thing(PlayerStart, "spawn", (0.0, 50.0, -300.0), angle=0.0)])


def test_the_command_switches_the_overlay_and_help_lists_it(main_window):
    view, handler = main_window.view_3d, main_window.console_handler
    assert view.show_sound_debug is False and view.sound_debug is None
    handler.handle_command("debugsounds")
    assert view.show_sound_debug is True
    handler.handle_command("debugsounds")
    assert view.show_sound_debug is False
    handler.handle_command("debugsounds on")
    assert view.show_sound_debug is True
    handler.handle_command("debugsounds off")
    assert view.show_sound_debug is False
    handler.handle_command("debugsounds maybe")
    assert view.show_sound_debug is False

    logger = get_debug_logger()
    logger.clear_buffer()
    handler.handle_command("help")
    (_, text), = logger.get_buffer()
    assert '<b style="color:orange;">debugsounds</b> [on|off]' in text


class _CountingRays:
    def __init__(self, grid):
        self.real = grid.ray_hit_distances
        self.calls = 0

    def __call__(self, origin, dirs, reach, doors=True):
        self.calls += 1
        return self.real(origin, dirs, reach, doors=doors)


def _shoot(session):
    combat = session.logic.combat_runtime
    combat.active_weapon = "gun2"
    combat.player_ammo = 3
    before = len(combat._gunfire_events)
    for _ in range(30):
        session.step(1, shoot=True)
        if len(combat._gunfire_events) > before:
            return combat._gunfire_events[-1]
    raise AssertionError("the shot made no noise")


def test_off_nothing_is_computed_for_real_gunfire(fio_session, monkeypatch):
    session = fio_session(_level())
    session.start_play()
    grid = session.logic.session_runtime.spatial_grid
    rays = _CountingRays(grid)
    monkeypatch.setattr(grid, "ray_hit_distances", rays)
    _shoot(session)
    session.step(5)
    assert session.view.sound_debug is None
    assert rays.calls == 0


@pytest.mark.gl
def test_on_each_noise_is_computed_once_and_drawn(fio_session, monkeypatch):
    session = fio_session(_level(), size=(320, 180))
    session.start_play()
    view = session.view
    grid = session.logic.session_runtime.spatial_grid
    rays = _CountingRays(grid)
    monkeypatch.setattr(grid, "ray_hit_distances", rays)
    player = session.logic.player_runtime.player
    player.pitch = -0.6                     # the floor in front

    _shoot(session)
    session.publish()
    off = session.paint()
    assert rays.calls == 0 and view.sound_debug is None

    session.window.console_handler.handle_command("debugsounds on")
    on = session.paint()
    session.paint()
    session.paint()
    assert rays.calls == 1, "one polygon per noise, not one per frame"
    assert len(view.sound_debug.events) == 1
    warmer = on[..., 0].astype(int) - off[..., 0].astype(int)
    assert (warmer > 10).sum() > 500, "the orange disc is drawn"

    session.window.console_handler.handle_command("debugsounds off")
    assert view.sound_debug is None
    session.paint()
    assert rays.calls == 1
    np.testing.assert_array_equal(session.paint(), off)
