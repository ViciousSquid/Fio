"""A monster falling in a gravity volume before it has any AI state (asleep,
or a triggered ambush) keeps its fall across a save (engine.savegame,
engine.monster_gravity). Built on the production LogicThread, spatial grid,
gravity runtime and MonsterAI, as tests/engine/test_monster_gravity does."""

import glm
import pytest

pytest.importorskip("PyQt5", reason="editor.things (Monster) needs PyQt5")

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Monster  # noqa: E402
from engine import savegame  # noqa: E402
from engine.logic_thread import LogicThread  # noqa: E402
from engine.monster_ai import MonsterAI  # noqa: E402
from engine.player import Player  # noqa: E402
from engine.spatial_grid import SpatialGrid  # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
HALF = 96.0


@pytest.fixture
def world(request):
    state = EditorState()
    state.brushes = [
        box_brush("Floor", (0, -16, 0), (1600, 32, 1600)),
        box_brush("Ceiling", (0, 784, 0), (1600, 32, 1600)),
        box_brush("Chamber", (0, 384, 0), (1536, 768, 1536),
                  is_gravity_volume=True, gravity_direction="up",
                  gravity_strength=1.0, gravity_blend_time=0.0),
    ]
    ambush = make_thing(Monster, "Ambush", (0, HALF, 300), awake=False,
                        triggered=True, monster_type="human",
                        sprite_height=2 * HALF, health=100, non_hostile=True)
    state.things = [ambush]
    logic = LogicThread(ThreadedGameState(), state)
    request.addfinalizer(logic.stop)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos = glm.vec3(0.0, 50.0, -700.0)
    logic.world_runtime.build_entity_caches()
    ai = MonsterAI(logic)
    logic.monster_ai = ai
    grid = SpatialGrid()
    grid.populate(state.brushes)
    ai.set_spatial_grid(grid)
    logic.session_runtime.spatial_grid = grid
    logic.gravity_runtime.update(0.0, grid)
    return ai, logic, grid, ambush


def _run(ai, logic, grid, seconds):
    for _ in range(int(round(seconds / TICK))):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)


def test_a_sleeping_monsters_fall_is_saved_and_resumed(world):
    ai, logic, grid, ambush = world
    _run(ai, logic, grid, 0.3)                      # falling up, still asleep
    assert id(ambush) not in ai.monster_states
    falling = ai.gravity.saved_velocity(ambush)
    assert falling is not None and falling[1] > 0.0

    snapshot = savegame.build_snapshot(logic)
    sid = ambush.properties["id"]
    record = snapshot["runtime"]["monster_states"][sid]
    assert record["gravity_vel"] == pytest.approx(falling)

    # The fall resumes from the saved velocity, not from rest.
    savegame._restore_runtime_and_players(logic, snapshot)
    row = ai.table.row_of[id(ambush)]
    assert not ai.table.g_active[row]
    _run(ai, logic, grid, TICK)
    assert ai.table.g_active[row]
    assert float(ai.table.g_vel[row, 1]) >= falling[1]
    # Still asleep, and the record reads as any other when it wakes.
    assert not ambush.properties.get("awake")
    ambush.properties["awake"] = True
    _run(ai, logic, grid, 2 * TICK)
