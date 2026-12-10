"""A PlayerStart's Starting Weapon: the spawn awards it as Play begins.

``none`` (the default, and what a start from an old map without the key
means) leaves the player unarmed; ``gun1``/``gun2``/``gun3`` -- the pistol,
the shotgun, the rocket launcher -- are in hand at once with their ammunition.
"""

import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState               # noqa: E402
from editor.things import PlayerStart                     # noqa: E402
from engine.logic_thread import LogicThread               # noqa: E402
from engine.player import Player                          # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing    # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


@pytest.fixture
def play():
    made = []

    def _play(*starts, spawn_start=None):
        state = EditorState()
        state.brushes = [box_brush("floor", (0, -16, 0), (4096, 32, 4096))]
        state.things = list(starts)
        logic = LogicThread(ThreadedGameState(), state)
        made.append(logic)
        logic.player_runtime.player = Player(0.0, 0.0)
        logic.session_runtime.apply_play_mode(True, spawn_start=spawn_start)
        logic.session_runtime.stop_monster_ai()
        return logic.combat_runtime

    yield _play
    for logic in made:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()


def _start(name="spawn", **props):
    return make_thing(PlayerStart, name, (0, 64, 0), **props)


def test_an_old_start_without_the_key_spawns_unarmed(play):
    start = _start()
    start.properties.pop("starting_weapon", None)
    combat = play(start)
    assert (combat.active_weapon, combat.weapons) == (None, set())


def test_none_spawns_unarmed(play):
    combat = play(_start(starting_weapon="none"))
    assert (combat.active_weapon, combat.weapons) == (None, set())


@pytest.mark.parametrize("item_id", ["gun1", "gun2", "gun3"])
def test_each_gun_is_awarded_in_hand_with_its_ammunition(play, item_id):
    combat = play(_start(starting_weapon=item_id))
    assert combat.active_weapon == item_id and combat.weapons == {item_id}
    assert not combat.switching, "in hand at once, not raised"
    ammo = combat.items.resolve(item_id).weapon.ammo
    assert combat.player_ammo == (ammo or 0)


def test_the_start_spawned_at_awards_not_the_primary(play):
    primary = _start("Main", starting_weapon="gun1")
    side = _start("Side", starting_weapon="gun3")
    combat = play(primary, side, spawn_start=side)
    assert combat.active_weapon == "gun3"


def test_an_unknown_value_awards_nothing(play):
    combat = play(_start(starting_weapon="bfg"))
    assert combat.active_weapon is None


def test_leaving_and_reentering_play_awards_it_again(play):
    combat = play(_start(starting_weapon="gun2"))
    logic = combat.logic
    logic.session_runtime.apply_play_mode(False)
    assert combat.active_weapon is None
    logic.session_runtime.apply_play_mode(True)
    assert combat.active_weapon == "gun2"
