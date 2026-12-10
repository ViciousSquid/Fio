"""The sky cycle in a real Play session: the logic thread runs it, a paused
game stops it, the render state carries its frame, a save brings it back
and leaving Play puts the lights back as authored."""

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState                # noqa: E402
from editor.things import Light, LightVolume, PlayerStart  # noqa: E402
from engine import savegame                                # noqa: E402
from engine.logic_thread import LogicThread                # noqa: E402
from engine.player import Player                           # noqa: E402
from engine.threaded_game_state import ThreadedGameState   # noqa: E402
from tests.helpers.worlds import box_brush, make_thing     # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

MAP = "sky_cycle_session.json"
TICK = 1.0 / 60.0
DAY = "assets/backgrounds/city_day_panorama.webp"
EVENING = "assets/backgrounds/city_evening_panorama.webp"
CYCLE = {
    "stage_seconds": 10,
    "ease": "linear",
    "keyframes": [
        {"name": "Day", "sky_image": DAY, "hd": {"hd_exposure": 0.0},
         "lights": [{"match": "Daylight*", "colour": [236, 243, 255], "intensity": 1.0},
                    {"match": "Lamp", "intensity": 1.0}]},
        {"name": "Evening", "sky_image": EVENING, "hd": {"hd_exposure": -1.0},
         "lights": [{"match": "Daylight*", "colour": [120, 140, 220], "intensity": 0.0},
                    {"match": "Lamp", "intensity": 2.0}]},
    ],
}


@pytest.fixture
def play():
    state = EditorState()
    state.brushes = [box_brush("floor", (0, -16, 0), (2048, 32, 2048))]
    state.things = [
        make_thing(PlayerStart, "spawn", (0, 64, 0), primary=True, sky_image=DAY,
                   sky_cycle=CYCLE),
        make_thing(LightVolume, "Daylight_0", (0, 100, 0), colour=[236, 243, 255],
                   intensity=1.0),
        make_thing(Light, "Lamp", (0, 100, 100), colour=[255, 236, 214], intensity=0.5),
    ]
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos.y = 40.0
    logic.session_runtime.apply_play_mode(True)
    logic.session_runtime.stop_monster_ai()
    yield state, logic
    logic.session_runtime.apply_play_mode(False)
    logic.stop()


def _ticks(logic, seconds):
    for _ in range(int(round(seconds / TICK))):
        logic._tick_play_mode(TICK)


def _light(state, name):
    return next(t for t in state.things if t.properties.get("name") == name)


def test_play_runs_the_cycle_in_real_time(play):
    state, logic = play
    cycle = logic.sky_cycle_runtime
    assert cycle.active and cycle.frame.sky == DAY
    _ticks(logic, 5.0)
    assert cycle.clock == pytest.approx(5.0, abs=0.05)
    assert cycle.frame.next_sky == EVENING and cycle.frame.blend == pytest.approx(0.5, abs=0.02)
    assert _light(state, "Lamp").properties["intensity"] == pytest.approx(0.75, abs=0.02)
    assert _light(state, "Daylight_0").properties["intensity"] == pytest.approx(0.5, abs=0.02)


def test_a_paused_game_stops_the_cycle(play):
    _state, logic = play
    _ticks(logic, 1.0)
    before = logic.sky_cycle_runtime.clock
    logic.session_runtime.set_world_paused("menu", True)
    _ticks(logic, 2.0)
    assert logic.sky_cycle_runtime.clock == before
    logic.session_runtime.set_world_paused("menu", False)
    _ticks(logic, 1.0)
    assert logic.sky_cycle_runtime.clock == pytest.approx(before + 1.0, abs=0.05)


def test_the_render_state_carries_the_frame_in_play(play):
    _state, logic = play
    _ticks(logic, 2.0)
    logic.render_runtime.prepare_render_state()
    frame = logic.game_state.get_write_state().sky_cycle
    assert frame is logic.sky_cycle_runtime.frame
    assert frame.hd_sky["sky"] == "panorama"
    assert frame.hd_sky["exposure"] == pytest.approx(-0.2, abs=0.02)


def test_a_save_brings_the_time_of_day_back(play):
    state, logic = play
    _ticks(logic, 7.0)
    snapshot = savegame.build_snapshot(logic, map_name=MAP)
    assert snapshot["runtime"]["sky_cycle"]["clock"] == pytest.approx(7.0, abs=0.05)
    lamp = _light(state, "Lamp").properties["intensity"]

    logic.sky_cycle_runtime.seek(1.0)
    savegame.restore_auto(logic, snapshot, current_map_name=MAP)
    assert logic.sky_cycle_runtime.clock == pytest.approx(7.0, abs=0.05)
    assert _light(state, "Lamp").properties["intensity"] == pytest.approx(lamp, abs=0.01)


def test_leaving_play_puts_the_lights_back(play):
    state, logic = play
    _ticks(logic, 9.0)
    logic.session_runtime.apply_play_mode(False)
    assert _light(state, "Lamp").properties["intensity"] == 0.5
    assert _light(state, "Daylight_0").properties["colour"] == [236, 243, 255]
    assert not logic.sky_cycle_runtime.active
