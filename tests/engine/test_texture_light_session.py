"""A light following an animated texture's colour in a real Play session:
the published frame carries the light's colour and the clock the textures
are animated by, for the same moment; a pause stops both; a save brings
them back; leaving Play puts the light back."""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState                # noqa: E402
from editor.things import Light, PlayerStart               # noqa: E402
from engine import savegame                                # noqa: E402
from engine import texture_light as tl                     # noqa: E402
from engine.logic_thread import LogicThread                # noqa: E402
from engine.player import Player                           # noqa: E402
from engine.threaded_game_state import ThreadedGameState   # noqa: E402
from tests.helpers.worlds import box_brush, make_thing     # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

MAP = "texture_light_session.json"
TICK = 1.0 / 60.0
LED = "led_smoke.gif"


@pytest.fixture
def play():
    state = EditorState()
    state.brushes = [box_brush("floor", (0, -16, 0), (2048, 32, 2048))]
    state.things = [
        make_thing(PlayerStart, "spawn", (0, 64, 0), primary=True),
        make_thing(Light, "Screen", (0, 100, 0), colour=[255, 255, 255], intensity=1.0,
                   colour_from_texture=LED, colour_region=[0.25, 0.0, 0.5, 1.0],
                   colour_gain=3.0),
    ]
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos.y = 40.0
    logic.session_runtime.apply_play_mode(True)
    logic.session_runtime.stop_monster_ai()
    yield state, logic
    logic.session_runtime.apply_play_mode(False)
    logic.stop()


def _ticks(logic, n):
    for _ in range(n):
        logic._tick_play_mode(TICK)


def _screen(state):
    return next(t for t in state.things if t.properties.get("name") == "Screen")


def _published(logic, thing):
    logic.render_runtime.prepare_render_state()
    state = logic.game_state.get_write_state()
    table = state.entity_table
    slot = table._slot_of_obj[id(thing)]
    return state.texture_clock, np.asarray(table.light_color[slot]) * 255.0


def test_the_published_light_and_clock_are_of_the_same_frame(play):
    state, logic = play
    frames = tl.frame_colours(LED, (0.25, 0.0, 0.5, 1.0))
    seen = set()
    for _ in range(30):
        _ticks(logic, 7)
        clock, colour = _published(logic, _screen(state))
        assert clock == pytest.approx(logic.texture_light_runtime.clock)
        expected = tl.tinted(frames.colour_at(clock), (255, 255, 255), 3.0)
        assert colour == pytest.approx(expected, abs=0.6)
        seen.add(frames.index_at(clock))
    assert len(seen) > 10, "the light did not move through the frames"


def test_a_paused_game_holds_the_clock_and_the_colour(play):
    state, logic = play
    _ticks(logic, 20)
    clock = logic.texture_light_runtime.clock
    colour = list(_screen(state).properties["colour"])
    logic.session_runtime.set_world_paused("menu", True)
    _ticks(logic, 60)
    assert logic.texture_light_runtime.clock == clock
    assert _screen(state).properties["colour"] == colour
    logic.session_runtime.set_world_paused("menu", False)
    _ticks(logic, 6)
    assert logic.texture_light_runtime.clock == pytest.approx(clock + 0.1)


def test_a_save_brings_back_the_clock_and_the_lights_own_colour(play):
    state, logic = play
    _ticks(logic, 100)
    snapshot = savegame.build_snapshot(logic, map_name=MAP)
    saved = snapshot["runtime"]["texture_lights"]
    assert saved["clock"] == pytest.approx(100 * TICK)
    assert saved["lights"][_screen(state).properties["id"]]["authored"] == [255, 255, 255]
    colour = list(_screen(state).properties["colour"])

    _ticks(logic, 50)
    savegame.restore_auto(logic, snapshot, current_map_name=MAP)
    assert logic.texture_light_runtime.clock == pytest.approx(100 * TICK)
    assert _screen(state).properties["colour"] == colour
    logic.session_runtime.apply_play_mode(False)
    assert _screen(state).properties["colour"] == [255, 255, 255]


def test_outside_play_no_clock_is_published(play):
    state, logic = play
    logic.session_runtime.apply_play_mode(False)
    clock, colour = _published(logic, _screen(state))
    assert clock is None
    assert colour == pytest.approx([255, 255, 255])
