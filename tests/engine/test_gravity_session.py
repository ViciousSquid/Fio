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


# -- review follow-ups -------------------------------------------------------------------

def test_the_monster_ai_never_reads_the_players_frame_coordinates(session):
    """The framed tick holds the player's position in its frame's coordinates
    until it carries it back; the monster AI thread reads it under the
    monster lock, so it must only ever see the world's."""
    import threading
    state, logic, _fired = session(_room(gravity_direction="east"))
    runtime = logic.player_runtime
    player = runtime.player
    player.pos = glm.vec3(300.0, 100.0, 0.0)
    for _ in range(60):
        logic.gravity_runtime.update(TICK)
        runtime.update_primary(TICK, set(), 0.0, 0.0)
    assert player.gravity_frame is frame_for(DIRECTIONS["east"])
    lock = logic.session_runtime.monster_lock
    seen = []

    def ai_reads():
        with lock:
            seen.append(tuple(player.pos))

    reader = threading.Thread(target=ai_reads)
    original = player.update

    def mid_tick(*args, **kwargs):
        reader.start()
        reader.join(0.2)                    # the AI thread's turn, mid-tick
        return original(*args, **kwargs)

    player.update = mid_tick
    runtime.update_primary(TICK, set(), 0.0, 0.0)
    reader.join(5.0)
    assert seen == [pytest.approx(tuple(player.pos), abs=1e-3)]


def test_a_camera_tween_starts_from_the_view_in_the_gravity_frame(session):
    """Standing on the east wall, a First Person -> Overhead tween begins
    where the first-person view was, not at the world-up eye and yaw."""
    state, logic, _fired = session(_room(gravity_direction="east"))
    runtime = logic.player_runtime
    player = runtime.player
    player.pos = glm.vec3(300.0, 100.0, 0.0)
    for _ in range(120):
        logic.gravity_runtime.update(TICK)
        runtime.update_primary(TICK, set(), 0.0, 0.0)
    assert player.gravity_frame is frame_for(DIRECTIONS["east"])
    logic.camera.set_camera_mode("First Person")
    logic.render_runtime.prepare_render_state()
    before = glm.mat4(logic.game_state.get_write_state().camera_view_matrix)
    logic.camera.start_camera_transition("Overhead", duration=1.0)
    logic.render_runtime.prepare_render_state()
    at_start = logic.game_state.get_write_state().camera_view_matrix
    for col in range(4):
        assert tuple(at_start[col]) == pytest.approx(tuple(before[col]), abs=1e-3)


def test_a_delta_quickload_resets_a_gravity_key_the_record_did_not_carry(session):
    """A volume only hidden at the save (its delta record carries no gravity
    strength): a strength set after the save goes back to the default on a
    quickload, not kept as play left it."""
    state, logic, _fired = session(_room())
    chamber = _chamber(state)
    gravity = logic.gravity_runtime
    base_level = state.get_level_data()
    chamber["hidden"] = True
    snapshot = savegame.build_snapshot(logic, map_name=MAP,
                                       save_mode=savegame.SAVE_MODE_DELTA,
                                       base_level=base_level)
    record = next(b for b in snapshot["delta"]["level"]["brushes"]
                  if b.get("id") == chamber["id"])
    assert "gravity_strength" not in record
    gravity.handle_input(chamber, "SetStrength", "3")       # after the save
    savegame.restore_delta(logic, snapshot, base_level=base_level)
    assert "gravity_strength" not in chamber
    assert gravity.volume_of(chamber).strength == 1.0


def test_a_legacy_partial_delta_record_keeps_what_it_omits(session):
    """A delta record from before the flag was written says nothing about
    the gravity keys it lacks: they stay as they are."""
    state, logic, _fired = session(_room(gravity_strength=2.0))
    chamber = _chamber(state)
    savegame._overlay_entities(
        logic, {"brushes": [{"id": chamber["id"], "hidden": True}]}, complete=True)
    assert chamber["gravity_strength"] == 2.0


def test_a_camera_tween_from_an_opposite_view_turns_without_a_flip(session):
    """On the east wall the first-person view can point (near) opposite the
    overhead view: the tween turns through between them, a frame at a time,
    rather than holding one end and flipping half a turn at the midpoint."""
    import math
    state, logic, _fired = session(_room(gravity_direction="east"))
    runtime = logic.player_runtime
    player = runtime.player
    player.pos = glm.vec3(300.0, 100.0, 0.0)
    for _ in range(120):
        logic.gravity_runtime.update(TICK)
        runtime.update_primary(TICK, set(), 0.0, 0.0)
    player.angle = math.pi / 2
    player.pitch = 0.0
    logic.camera.set_camera_mode("First Person")
    camera = logic.camera
    first = camera.transition_endpoint(False, player, player.pos, player.angle,
                                       player.pitch, player.camera_height)[1]
    over = camera.transition_endpoint(True, player, player.pos, player.angle,
                                      player.pitch, player.camera_height)[1]
    assert glm.dot(glm.normalize(first), glm.normalize(over)) < -0.9
    camera.start_camera_transition("Overhead", duration=1.0)
    forwards = []
    for step in range(21):
        camera.camera_transition["elapsed"] = step / 20.0
        logic.render_runtime.prepare_render_state()
        view = logic.game_state.get_write_state().camera_view_matrix
        # The view looks down its -z: the forward is minus its third row.
        forwards.append(glm.normalize(-glm.vec3(view[0][2], view[1][2], view[2][2])))
    assert glm.dot(forwards[0], glm.normalize(first)) > 0.999
    assert glm.dot(forwards[-1], glm.normalize(over)) > 0.999
    # Half way it looks across both ends, not along either.
    middle = forwards[10]
    assert abs(glm.dot(middle, glm.normalize(first))) < 0.5
    assert abs(glm.dot(middle, glm.normalize(over))) < 0.5
    # No frame turns more than a few times its even share.
    for one, two in zip(forwards, forwards[1:]):
        turn = math.degrees(math.acos(max(-1.0, min(1.0, glm.dot(one, two)))))
        assert turn < 30.0


def test_a_camera_tween_keeps_its_arc_when_the_player_turns_mid_way(session):
    """Facing (near) opposite the overhead view, a turn of the head across
    the point where the two ends are half a turn apart mid-tween keeps the
    camera on the arc it started on: the view moves by about the turn, not
    by a jump to the other way round."""
    import math
    state, logic, _fired = session(_room())
    runtime = logic.player_runtime
    player = runtime.player
    player.pos = glm.vec3(0.0, 0.0, 0.0)
    player.angle = -0.001
    player.pitch = 0.0
    camera = logic.camera
    camera.set_camera_mode("First Person")
    camera.start_camera_transition("Overhead", duration=1.0)

    def forward_at(elapsed, yaw):
        player.angle = yaw
        camera.camera_transition["elapsed"] = elapsed
        logic.render_runtime.prepare_render_state()
        view = logic.game_state.get_write_state().camera_view_matrix
        return glm.normalize(-glm.vec3(view[0][2], view[1][2], view[2][2]))

    forwards = [forward_at(step / 100.0, -0.001) for step in range(31)]
    forwards.append(forward_at(0.32, 0.001))
    forwards += [forward_at(step / 100.0, 0.001) for step in range(33, 101)]
    for one, two in zip(forwards, forwards[1:]):
        turn = math.degrees(math.acos(max(-1.0, min(1.0, glm.dot(one, two)))))
        assert turn < 10.0
    assert forwards[-1].y == pytest.approx(-1.0, abs=1e-3)


def test_a_camera_tween_stays_smooth_when_its_ends_come_to_agree(session):
    """In north gravity, turning the head half a turn during a tween to the
    overhead view brings both ends to the same orientation (looking down,
    up -Z) by a path that leaves their tracked quaternions opposite in
    sign: the camera still moves a frame at a time, never a sudden flip."""
    import math
    state, logic, _fired = session(
        [*_room(gravity_direction="north"),
         box_brush("WallN", (0, 250, 516), (1200, 500, 32))])
    runtime = logic.player_runtime
    player = runtime.player
    player.pos = glm.vec3(0.0, 100.0, 300.0)
    for _ in range(120):
        logic.gravity_runtime.update(TICK)
        runtime.update_primary(TICK, set(), 0.0, 0.0)
    assert player.gravity_frame is frame_for(DIRECTIONS["north"])
    player.angle = 0.0
    player.pitch = 0.0
    camera = logic.camera
    camera.set_camera_mode("First Person")
    camera.start_camera_transition("Overhead", duration=1.0)
    rest = player.pos
    views = []
    for step in range(61):
        elapsed = step / 60.0
        player.pos = glm.vec3(rest)
        player.angle = math.pi * min(1.0, elapsed / 0.5)
        player.pitch = 0.0
        if camera.camera_transition is None:
            break
        camera.camera_transition["elapsed"] = elapsed
        logic.render_runtime.prepare_render_state()
        view = logic.game_state.get_write_state().camera_view_matrix
        forward = glm.normalize(-glm.vec3(view[0][2], view[1][2], view[2][2]))
        up = glm.normalize(glm.vec3(view[0][1], view[1][1], view[2][1]))
        views.append((forward, up))
    assert len(views) == 61
    for (f1, u1), (f2, u2) in zip(views, views[1:]):
        for one, two in ((f1, f2), (u1, u2)):
            turn = math.degrees(math.acos(max(-1.0, min(1.0, glm.dot(one, two)))))
            assert turn < 10.0
    assert views[-1][0].y == pytest.approx(-1.0, abs=1e-3)
    assert views[-1][1].z == pytest.approx(-1.0, abs=1e-3)
