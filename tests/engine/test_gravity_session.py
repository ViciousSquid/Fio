"""Gravity volumes in a real play session (engine.logic_session, savegame,
logic_player, logic_combat): spawn I/O finds the volumes playing, a save
carries their live settings back, split-screen Player 2 takes their gravity,
and a shot leaves from the eye the view is drawn from while it rolls."""

import glm
import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor import io_system as io                         # noqa: E402
from editor.editor_state import EditorState                # noqa: E402
from editor.io_system import OutputConnection              # noqa: E402
from editor.things import PlayerStart                      # noqa: E402
from engine import savegame                                # noqa: E402
from engine.gravity_frame import frame_for, view_basis     # noqa: E402
from engine.gravity_volumes import DIRECTIONS              # noqa: E402
from engine.logic_thread import LogicThread                # noqa: E402
from engine.player import Player                           # noqa: E402
from engine.threaded_game_state import ThreadedGameState   # noqa: E402
from tests.helpers.worlds import box_brush, make_thing     # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

MAP = "gravity_session.json"
TICK = 1.0 / 60.0


def _room(**volume):
    volume.setdefault("gravity_direction", "down")
    volume.setdefault("gravity_blend_time", 0.0)
    return [
        box_brush("Floor", (0, -16, 0), (1200, 32, 1200)),
        box_brush("Ceiling", (0, 516, 0), (1200, 32, 1200)),
        box_brush("WallE", (516, 250, 0), (32, 500, 1200)),
        box_brush("WallW", (-516, 250, 0), (32, 500, 1200)),
        box_brush("Chamber", (0, 250, 0), (1000, 500, 1000),
                  is_gravity_volume=True, **volume),
    ]


@pytest.fixture
def session(monkeypatch):
    """``build(brushes, things, before_play=None) -> (state, logic, fired)``:
    in play mode, with every output fired recorded as ``(name, output)``."""
    made = []

    def build(brushes, things=(), before_play=None):
        state = EditorState()
        state.brushes = list(brushes)
        state.things = [make_thing(PlayerStart, "spawn", (0, 64, 0)), *things]
        logic = LogicThread(ThreadedGameState(), state)
        made.append(logic)
        logic.player_runtime.player = Player(0.0, 0.0)
        fired = []
        real = logic.io_manager.fire_output

        def record(entity, output, *args, **kwargs):
            name = (entity.get("name") if isinstance(entity, dict)
                    else entity.properties.get("name"))
            fired.append((name, output))
            return real(entity, output, *args, **kwargs)

        monkeypatch.setattr(logic.io_manager, "fire_output", record)
        if before_play is not None:
            before_play(state)
        logic.session_runtime.apply_play_mode(True)
        logic.session_runtime.stop_monster_ai()
        return state, logic, fired

    yield build
    for logic in made:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()


def _chamber(state):
    return next(b for b in state.brushes if b.get("is_gravity_volume"))


# -- spawn I/O runs on the live volumes ----------------------------------------------

def test_a_spawn_disable_runs_the_live_input_and_fires_on_disabled(session):
    brushes = _room()
    chamber = brushes[-1]

    def wire(state):
        spawn = state.things[0]
        io.add_connection(spawn, OutputConnection(
            output_name="OnPlayerSpawn", target_name="Chamber", input_name="Disable",
            target_id=chamber["id"]))

    state, logic, fired = session(brushes, before_play=wire)
    assert ("spawn", "OnPlayerSpawn") in fired
    assert ("Chamber", "OnDisabled") in fired
    volume = logic.gravity_runtime.volume_of(chamber)
    assert volume is not None and not volume.enabled
    # And Stop puts back what the designer authored.
    logic.session_runtime.apply_play_mode(False)
    assert "gravity_enabled" not in chamber or chamber["gravity_enabled"] is True


def test_a_spawn_set_gravity_blends_and_fires_on_gravity_changed(session):
    brushes = _room(gravity_blend_time=0.5)
    chamber = brushes[-1]

    def wire(state):
        io.add_connection(state.things[0], OutputConnection(
            output_name="OnPlayerSpawn", target_name="Chamber", input_name="SetGravity",
            parameter="up", target_id=chamber["id"]))

    state, logic, fired = session(brushes, before_play=wire)
    assert ("Chamber", "OnGravityChanged") in fired
    volume = logic.gravity_runtime.volume_of(chamber)
    assert volume.blending and volume.down == DIRECTIONS["down"]
    for _ in range(40):
        logic.gravity_runtime.update(TICK)
    assert volume.down == DIRECTIONS["up"] and not volume.blending


# -- a save carries the volumes' live settings ---------------------------------------

def test_a_full_save_restores_the_volumes_strength_before_they_are_rebuilt(session):
    state, logic, _fired = session(_room())
    chamber = _chamber(state)
    gravity = logic.gravity_runtime
    assert gravity.handle_input(chamber, "SetStrength", "0")
    snapshot = savegame.build_snapshot(logic, map_name=MAP)

    assert gravity.handle_input(chamber, "SetStrength", "1")
    assert gravity.handle_input(chamber, "SetGravity", "east")
    savegame.restore_auto(logic, snapshot, current_map_name=MAP)

    volume = gravity.volume_of(chamber)
    assert chamber["gravity_strength"] == 0.0
    assert volume.strength == 0.0 and volume.scale == 0.0
    assert volume.down == DIRECTIONS["down"]


def test_a_delta_save_records_and_restores_a_changed_volume(session):
    state, logic, _fired = session(_room())
    chamber = _chamber(state)
    gravity = logic.gravity_runtime
    base_level = state.get_level_data()
    gravity.handle_input(chamber, "Disable")
    gravity.handle_input(chamber, "SetStrength", "0.25")
    snapshot = savegame.build_snapshot(logic, map_name=MAP,
                                       save_mode=savegame.SAVE_MODE_DELTA,
                                       base_level=base_level)
    assert any(b.get("id") == chamber["id"]
               for b in snapshot["delta"]["level"]["brushes"])

    gravity.handle_input(chamber, "Enable")
    gravity.handle_input(chamber, "SetStrength", "1")
    savegame.restore_auto(logic, snapshot, current_map_name=MAP, base_level=base_level)

    volume = gravity.volume_of(chamber)
    assert not volume.enabled and volume.strength == 0.25


def test_a_quickload_puts_an_unchanged_volume_back_to_the_base_map(session):
    state, logic, _fired = session(_room())
    chamber = _chamber(state)
    gravity = logic.gravity_runtime
    base_level = state.get_level_data()
    snapshot = savegame.build_snapshot(logic, map_name=MAP,
                                       save_mode=savegame.SAVE_MODE_DELTA,
                                       base_level=base_level)
    gravity.handle_input(chamber, "SetStrength", "3")       # after the save
    savegame.restore_delta(logic, snapshot, base_level=base_level)
    assert gravity.volume_of(chamber).strength == 1.0


def test_a_save_without_gravity_fields_leaves_the_volume_as_it_is(session):
    """Saves from before the fields were recorded (a delta brush record holds
    only what it records): nothing is reset to a default."""
    state, logic, _fired = session(_room(gravity_strength=2.0))
    chamber = _chamber(state)
    savegame._overlay_entities(logic, {"brushes": [{"id": chamber["id"]}]}, complete=True)
    assert chamber["gravity_strength"] == 2.0
    assert chamber["gravity_direction"] == "down"


# -- split-screen Player 2 ------------------------------------------------------------

def test_player_two_takes_the_volumes_gravity_and_frame(session):
    state, logic, fired = session(_room(gravity_direction="up"))
    runtime = logic.player_runtime
    runtime.player2 = Player(0.0, 100.0)
    p2 = runtime.player2
    p2.pos = glm.vec3(0.0, 250.0, 100.0)
    fired.clear()
    for _ in range(240):
        logic.gravity_runtime.update(TICK)
        runtime.update_player2(TICK)
    assert p2.gravity_frame is frame_for(DIRECTIONS["up"])
    assert p2.on_ground
    assert p2.pos.y == pytest.approx(500.0 - p2.height / 2.0, abs=0.5)
    # The player outputs are the primary player's.
    assert ("Chamber", "OnPlayerEnter") not in fired


def test_player_two_outside_every_volume_keeps_its_own_path(session, monkeypatch):
    from engine import gravity_frame
    state, logic, _fired = session(_room(gravity_affects_player=False))
    runtime = logic.player_runtime
    runtime.player2 = Player(0.0, 100.0)
    calls = []
    monkeypatch.setattr(gravity_frame, "step_player",
                        lambda *a, **k: calls.append("framed"))
    for _ in range(5):
        logic.gravity_runtime.update(TICK)
        runtime.update_player2(TICK)
    assert calls == []


# -- a shot while the view rolls back to the world -------------------------------------

def test_a_shot_leaves_from_the_displayed_eye_while_the_view_rolls_back(session):
    state, logic, _fired = session(_room())
    player = logic.player_runtime.player
    player.pos = glm.vec3(0.0, 40.0, 0.0)
    player.angle, player.pitch = 0.0, 0.0
    player.gravity_frame = None
    player.view_up = (0.6, 0.8, 0.0)                 # still rolling round
    player._gravity_roll = [(1.0, 0.0, 0.0), 0.5]
    origin, direction = logic.combat_runtime._aim()
    eye, forward, _up = view_basis(player)
    assert tuple(origin) == pytest.approx(tuple(eye))
    assert tuple(direction) == pytest.approx(tuple(glm.normalize(forward)))
