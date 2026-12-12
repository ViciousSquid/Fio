"""The weapon goes down while a screen has the cursor or a body is carried
(Doom 3 style), and comes back up once neither is so; a click on a screen is
the screen's, armed or not.

Drives the real ``LogicThread`` over a small world, as test_item_runtime does.
"""

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState               # noqa: E402
from editor.things import PlayerStart                     # noqa: E402
from engine.logic_combat import SWITCH_TIME               # noqa: E402
from engine.logic_thread import LogicThread               # noqa: E402
from engine.player import Player                          # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing    # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

TICK = 1.0 / 60.0


@pytest.fixture
def logic():
    state = EditorState()
    state.brushes = [box_brush("floor", (0, -16, 0), (4096, 32, 4096))]
    state.things = [make_thing(PlayerStart, "spawn", (0, 64, 0))]
    made = LogicThread(ThreadedGameState(), state)
    made.player_runtime.player = Player(0.0, 0.0)
    made.session_runtime.apply_play_mode(True)
    made.session_runtime.stop_monster_ai()
    player = made.player_runtime.player
    player.pos.x, player.pos.y, player.pos.z = 0.0, 40.0, 0.0
    combat = made.combat_runtime
    combat.give_weapon(combat.items.resolve("gun1"))
    yield made
    made.session_runtime.apply_play_mode(False)
    made.stop()


def _run(logic, seconds, focus=None, held=None):
    """Play ticks with the screen focus and the carried body pinned."""
    gui = logic.gui_runtime
    real_tick = gui.tick

    def tick(use_pressed=False):
        gui.focus = focus
        return False

    gui.tick = tick
    logic.prop_runtime.held = held
    try:
        for _ in range(int(round(seconds / TICK))):
            logic._tick_play_mode(TICK)
    finally:
        gui.tick = real_tick


FOCUS = ({"name": "screen"}, "north", None, 0.5, 0.5, None)


def test_the_weapon_lowers_for_a_focused_screen_and_comes_back_up(logic):
    combat = logic.combat_runtime
    assert combat.shown_weapon() == ("gun1", 0.0)
    _run(logic, SWITCH_TIME, focus=FOCUS)
    assert combat.shown_weapon() == ("gun1", 1.0)
    assert not combat.shot_ready(1e9), "a lowered weapon does not fire"
    _run(logic, SWITCH_TIME / 10.0)
    assert 0.0 < combat.shown_weapon()[1] < 1.0, "it rises, not snaps"
    _run(logic, SWITCH_TIME)
    assert combat.shown_weapon() == ("gun1", 0.0)
    assert combat.shot_ready(1e9)


def test_carrying_a_body_lowers_the_weapon_and_dropping_it_raises_it(logic):
    combat = logic.combat_runtime
    logic.prop_runtime.tick = lambda *args, **kwargs: None   # no real body to carry
    _run(logic, SWITCH_TIME, held=object())
    assert combat.shown_weapon()[1] == 1.0
    _run(logic, SWITCH_TIME, held=None)
    assert combat.shown_weapon()[1] == 0.0


def test_a_shot_aimed_at_a_screen_presses_it_and_fires_nothing(logic):
    pressed = []
    logic.gui_runtime.press = lambda: pressed.append(True) or True
    logic.combat_runtime._handle_shooting = lambda: pytest.fail("the weapon fired")
    logic.game_state.queue_shot()
    _run(logic, TICK, focus=FOCUS)
    assert pressed == [True]
