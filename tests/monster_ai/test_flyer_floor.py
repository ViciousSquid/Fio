"""A living flyer at ground level never sinks into the floor.

A monster's pos is the middle of its sprite; a flyer's wall test starts at
that middle, so nothing used to stop its lower half going under the floor
when it flew down at a target's feet, came out of a portal at floor level or
was shoved. Now its lowest point never goes below the floor under it
(MonsterAI._floor_clamp; the dense pass's batch), asked only for a flyer that
moved down, was carried or was shoved; under a gravity volume along the
volume's down (MonsterGravity.floor_clamp).
"""

from types import SimpleNamespace

import glm
import pytest

from engine.monster_ai import PORTAL_MOUTH_RISE

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
HALF = 80.0                    # half a flyer's 160-high sprite
PATHS = pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])


@PATHS
def test_a_flyer_chasing_a_target_at_floor_level_stops_on_the_floor(
        monster_factory, ai_world, flat_ground, dense):
    flyer = monster_factory("Flyer", (700.0, 400.0, 0.0), monster_type="flying",
                            damage=0)
    ai, logic = ai_world(brushes=flat_ground, things=[flyer], player_pos=(0.0, 0.0, 0.0))
    ai.DENSE_UPDATE = dense
    lowest = float("inf")
    for _ in range(int(12.0 / TICK)):
        ai.update(TICK)
        lowest = min(lowest, float(flyer.pos[1]) - HALF)
    assert lowest >= -1e-3, "its sprite's bottom went %.1f below the floor" % -lowest
    assert float(flyer.pos[1]) == pytest.approx(HALF, abs=1.0), "it is not down at floor level"
    assert ai.flyer_floor_checks > 0


@PATHS
def test_both_paths_end_a_flyer_in_the_same_place(monster_factory, ai_world, flat_ground,
                                                  dense):
    ends = {}
    for path in (True, False):
        flyer = monster_factory("Flyer", (700.0, 400.0, 150.0), monster_type="flying",
                                damage=0)
        ai, logic = ai_world(brushes=flat_ground, things=[flyer], player_pos=(0.0, 0.0, 0.0))
        ai.DENSE_UPDATE = path
        for _ in range(int(8.0 / TICK)):
            ai.update(TICK)
        ends[path] = tuple(float(v) for v in flyer.pos)
    assert ends[True] == pytest.approx(ends[False], abs=1e-3)


def test_a_flyer_high_in_the_air_pays_no_ground_query(monster_factory, ai_world, flat_ground):
    flyer = monster_factory("Flyer", (700.0, 600.0, 0.0), monster_type="flying", damage=0)
    ai, logic = ai_world(brushes=flat_ground, things=[flyer], player_pos=(0.0, 600.0, 0.0))
    for dense in (True, False):
        ai.DENSE_UPDATE = dense
        for _ in range(30):
            ai.update(TICK)
    assert ai.flyer_floor_checks == 0


def _carry(ai, monster, exit_at):
    """Through a stand-in portal pair whose exit puts the monster's middle
    at *exit_at*."""
    names = SimpleNamespace(properties={"name": "A"}), SimpleNamespace(properties={"name": "B"})
    sight = SimpleNamespace(
        carry=lambda k, centre, out: (exit_at[0], exit_at[1] + PORTAL_MOUTH_RISE, exit_at[2]),
        carry_dir=lambda k, d: d,
        portals=[names])
    ai._carry_monster(monster, sight, 0, tuple(monster.pos))


def test_a_flyer_carried_onto_a_floor_level_exit_ends_above_the_floor(
        monster_factory, ai_world, flat_ground):
    flyer = monster_factory("Flyer", (0.0, 300.0, 0.0), monster_type="flying")
    ai, logic = ai_world(brushes=flat_ground, things=[flyer], player_pos=(5000.0, 0.0, 0.0))
    ai.update(TICK)
    _carry(ai, flyer, (400.0, 20.0, 0.0))            # its middle 20 over the floor
    assert float(flyer.pos[1]) - HALF >= -1e-3
    assert float(flyer.pos[1]) == pytest.approx(HALF)
    assert flyer.pos[0] == pytest.approx(400.0)


def test_a_walker_carried_through_is_left_to_its_own_gravity(
        monster_factory, ai_world, flat_ground):
    walker = monster_factory("Walker", (0.0, 96.0, 0.0))
    ai, logic = ai_world(brushes=flat_ground, things=[walker], player_pos=(5000.0, 0.0, 0.0))
    ai.update(TICK)
    checks = ai.flyer_floor_checks
    _carry(ai, walker, (400.0, 20.0, 0.0))
    assert float(walker.pos[1]) == pytest.approx(20.0)
    assert ai.flyer_floor_checks == checks


def test_a_shoved_flyer_stays_out_of_a_raised_floor(monster_factory, ai_world, flat_ground):
    from tests.helpers.worlds import box_brush
    step = box_brush("dais", (400.0, 30.0, 0.0), (300.0, 60.0, 600.0))   # top at 60
    flyer = monster_factory("Flyer", (150.0, 100.0, 0.0), monster_type="flying")
    ai, logic = ai_world(brushes=list(flat_ground) + [step], things=[flyer],
                         player_pos=(5000.0, 0.0, 5000.0))
    ai.update(TICK)
    ai.knock_back(flyer, 1.0, 0.0, 1500.0)
    for _ in range(30):
        ai.update(TICK)
        if 250.0 <= flyer.pos[0] <= 550.0:
            assert float(flyer.pos[1]) - HALF >= 60.0 - 1e-3
    assert flyer.pos[0] > 250.0, "the shove did not carry it over the dais"


def test_under_a_sideways_gravity_the_floor_is_along_the_volumes_down(request):
    """East gravity: the east wall is this flyer's floor."""
    from editor.editor_state import EditorState
    from editor.things import Monster
    from engine.logic_thread import LogicThread
    from engine.monster_ai import MonsterAI
    from engine.player import Player
    from engine.spatial_grid import SpatialGrid
    from engine.threaded_game_state import ThreadedGameState
    from tests.helpers.worlds import box_brush, make_thing

    east, ceiling = 768.0, 768.0
    brushes = [
        box_brush("Floor", (0, -16, 0), (1600, 32, 1600)),
        box_brush("Ceiling", (0, ceiling + 16, 0), (1600, 32, 1600)),
        box_brush("WallE", (east + 16, ceiling / 2, 0), (32, ceiling, 1600)),
        box_brush("WallW", (-east - 16, ceiling / 2, 0), (32, ceiling, 1600)),
        box_brush("Chamber", (0, ceiling / 2, 0), (2 * east, ceiling, 2 * east),
                  is_gravity_volume=True, gravity_direction="east",
                  gravity_strength=1.0, gravity_blend_time=0.0),
    ]
    flyer = make_thing(Monster, "Flyer", (0.0, 300.0, 0.0), monster_type="flying",
                       sprite_height=2 * HALF, awake=True, health=100, non_hostile=True)
    state = EditorState()
    state.brushes, state.things = brushes, [flyer]
    logic = LogicThread(ThreadedGameState(), state)
    request.addfinalizer(logic.stop)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos = glm.vec3(5000.0, 50.0, 5000.0)
    logic.world_runtime.build_entity_caches()
    ai = MonsterAI(logic)
    logic.monster_ai = ai
    grid = SpatialGrid()
    grid.populate(brushes)
    ai.set_spatial_grid(grid)
    logic.session_runtime.spatial_grid = grid
    logic.gravity_runtime.update(0.0, grid)
    for _ in range(3):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)
    row = ai.table.row_of[id(flyer)]
    assert ai.table.g_active[row]
    _carry(ai, flyer, (east - 30.0, 300.0, 0.0))     # half into the east wall
    assert float(flyer.pos[0]) == pytest.approx(east - HALF)
    assert float(flyer.pos[1]) == pytest.approx(300.0)
