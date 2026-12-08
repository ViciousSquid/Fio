"""A locked door says nothing to a player standing beside it, unless it also
takes a key: a lift's shaft door, opened only by I/O, shows no "Locked"."""

import glm
import pytest

pytest.importorskip("PyQt5", reason="the logic thread pulls in editor.things")

pytestmark = pytest.mark.qt

from editor.editor_state import EditorState                       # noqa: E402
from engine.logic_thread import LogicThread                        # noqa: E402
from engine.player import Player                                    # noqa: E402
from engine.threaded_game_state import ThreadedGameState            # noqa: E402
from tests.helpers.worlds import box_brush                         # noqa: E402


def _beside(request, **door):
    state = EditorState()
    state.brushes = [box_brush('gate', (0.0, 88.0, 0.0), (128.0, 176.0, 8.0),
                               is_door=True, **door)]
    logic = LogicThread(ThreadedGameState(), state)
    request.addfinalizer(logic.stop)
    logic.session_runtime.play_mode = True
    logic.world_runtime.build_entity_caches()
    logic.mover_runtime._init_doors()
    logic.player_runtime.player = Player(0.0, -40.0, 0.0)
    logic.player_runtime.player.pos = glm.vec3(0.0, 50.0, -40.0)
    return logic


@pytest.mark.parametrize('use', [False, True])
def test_a_locked_door_shows_nothing(request, use):
    logic = _beside(request, door_locked=True)
    fired = []
    real = logic.io_manager.fire_output
    logic.io_manager.fire_output = lambda e, o, *a, **k: (fired.append(o), real(e, o, *a, **k))
    logic.interaction_runtime.handle(use)
    assert logic.interaction_runtime.current_hud_message == ''
    # Using it still tells the map (a locked rattle, say).
    assert fired == (['OnLockedUse'] if use else [])


def test_a_locked_door_that_takes_a_key_says_it_is_locked(request):
    logic = _beside(request, door_locked=True, door_needs_key=True, door_key_name='red')
    logic.interaction_runtime.handle(False)
    assert logic.interaction_runtime.current_hud_message == 'Locked'


def test_a_door_that_needs_a_key_says_so(request):
    logic = _beside(request, door_needs_key=True, door_key_name='red')
    logic.interaction_runtime.handle(False)
    assert logic.interaction_runtime.current_hud_message == 'Need'
    assert logic.interaction_runtime.current_hud_key_name == 'red'
