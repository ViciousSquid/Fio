"""Human type monsters and doors (engine.monster_doors).

A wall across z = 0 with a doorway 256 wide (x -128..128) filled by a door:
sound goes through the door, shut or open, and not through the wall; a
human type monster that hears something behind the door opens it (asking
the logic thread, which owns door state), waits for it, walks through,
remembers it, and on its way home goes back through it -- opening it again
once it has shut. A locked door stays shut and the monster gives up as it
always did; a flyer never opens a door. Doors are found through the spatial
grid near the monster only, and a monster that is not walking does no door
work at all.

The monster AI runs under ``MonsterAI.update`` with an explicit delta
against the production LogicThread and SpatialGrid
(tests/monster_ai/conftest.py); the doors run under the production
LogicMovers, two 60 Hz door ticks to each 30 Hz AI tick, as in play.
"""

import math

import glm
import pytest

from engine import savegame
from engine.monster_constants import (DOOR_TRAIL_MAX, DOOR_WAIT_SECONDS,
                                      INVESTIGATE_MAX_SECONDS, MONSTER_SIGHT_RANGE,
                                      MONSTER_OPENS_DOORS, monster_opens_doors)
from engine.mover_table import CLOSED, OPEN
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
HOME = (0.0, 96.0, -450.0)
NOISE = (0.0, 96.0, 450.0)
FAR_PLAYER = (-4000.0, 0.0, 0.0)
PATHS = pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])

WALLS = [box_brush("wall_w", (-1064.0, 100.0, 0.0), (1872.0, 200.0, 32.0)),
         box_brush("wall_e", (1064.0, 100.0, 0.0), (1872.0, 200.0, 32.0))]


def _door(**props):
    props.setdefault("door_direction", "up")
    props.setdefault("door_distance", 240.0)
    props.setdefault("door_speed", 240.0)
    props.setdefault("open_time", 1.0)
    return box_brush("door", (0.0, 100.0, 0.0), (256.0, 200.0, 8.0), is_door=True, **props)


def _world(ai_world, monster_factory, flat_ground, dense=True, door=None, things=(),
           extra=(), pos=HOME, **props):
    props.setdefault("can_hear", True)
    props.setdefault("sight", float(MONSTER_SIGHT_RANGE))
    props.setdefault("angle", 0.0)
    guard = monster_factory("Guard", pos, **props)
    door = _door() if door is None else door
    ai, logic = ai_world(brushes=list(flat_ground) + WALLS + [door] + list(extra),
                         things=[guard] + list(things), player_pos=FAR_PLAYER)
    logic.world_runtime.build_entity_caches()
    logic.mover_runtime._init_movers()
    logic.mover_runtime._init_doors()
    ai.DENSE_UPDATE = dense
    _tick(ai, logic)
    return ai, logic, guard, door


def _tick(ai, logic):
    """One AI tick and the two logic door ticks it spans."""
    logic.mover_runtime._update_doors(TICK / 2.0)
    logic.mover_runtime._update_doors(TICK / 2.0)
    ai.update(TICK)


def _run(ai, logic, seconds):
    for _ in range(int(round(seconds / TICK))):
        _tick(ai, logic)


def _run_until(ai, logic, condition, seconds, what):
    for _ in range(int(round(seconds / TICK))):
        _tick(ai, logic)
        if condition():
            return
    raise AssertionError("not within %.1f s: %s" % (seconds, what))


def _code(logic, door):
    doors = logic.mover_runtime._movers().doors
    return int(doors.code[doors.row_of_obj[id(door)]])


def _noise(logic, pos=NOISE):
    logic.combat_runtime._emit_noise_event(pos, source="gunfire", loudness=1.0)


def _st(ai, monster):
    return ai.monster_states.get(id(monster), {})


def _inv(ai, monster):
    return _st(ai, monster).get("investigation")


def _flat(a, b):
    return math.hypot(a[0] - b[0], a[2] - b[2])


# ---------------------------------------------------------------------------
# Who opens doors
# ---------------------------------------------------------------------------

def test_human_types_open_doors_and_flyers_do_not():
    assert MONSTER_OPENS_DOORS == {"human": True, "flying": False}
    assert monster_opens_doors({}) is True                 # 'human' is the default
    assert monster_opens_doors({"monster_type": "human"}) is True
    assert monster_opens_doors({"monster_type": "flying"}) is False
    assert monster_opens_doors({"monster_type": "slime"}) is False


# ---------------------------------------------------------------------------
# Sound goes through doors, not walls
# ---------------------------------------------------------------------------

@PATHS
def test_a_noise_behind_a_closed_door_is_heard(monster_factory, ai_world, flat_ground,
                                              dense):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense)
    assert _code(logic, door) == CLOSED
    _noise(logic)
    _tick(ai, logic)
    assert (_inv(ai, guard) or {}).get("phase") == "alert"


@PATHS
def test_a_noise_behind_the_wall_beside_the_door_is_not(monster_factory, ai_world,
                                                       flat_ground, dense):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense,
                                    pos=(-700.0, 96.0, -300.0))
    tests = ai.alerts.sound_line_tests
    _noise(logic, (-700.0, 96.0, 300.0))
    _run(ai, logic, 0.5)
    assert _inv(ai, guard) is None
    assert ai.alerts.sound_line_tests == tests + 1      # still once per noise


def test_the_grid_line_of_sound_passes_doors_and_not_walls(monster_factory, ai_world,
                                                          flat_ground):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground)
    grid = ai._grid
    through_door = (glm.vec3(0.0, 100.0, -300.0), glm.vec3(0.0, 100.0, 300.0))
    through_wall = (glm.vec3(-700.0, 100.0, -300.0), glm.vec3(-700.0, 100.0, 300.0))
    assert not grid.has_line_of_sight(*through_door)
    assert grid.has_line_of_sound(*through_door)
    assert not grid.has_line_of_sound(*through_wall)
    north = [(0.0, 0.0, 1.0)]
    assert grid.ray_hit_distances((0.0, 100.0, -300.0), north, 1000.0)[0] < 300.0
    assert grid.sound_hit_distances((0.0, 100.0, -300.0), north, 1000.0)[0] == 1000.0


# ---------------------------------------------------------------------------
# Opening the door, going through, coming back
# ---------------------------------------------------------------------------

def _through_and_back(ai, logic, guard, door):
    _noise(logic)
    _tick(ai, logic)
    assert (_inv(ai, guard) or {}).get("phase") == "alert"
    # It walks to the door, which it opens, then on through it.
    _run_until(ai, logic, lambda: _code(logic, door) != CLOSED, 6.0, "open the door")
    assert guard.pos[2] < 0.0, "the door opened before the monster reached it"
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 10.0, "go through the door")
    trail = _st(ai, guard).get("door_trail")
    assert trail and len(trail) == 1 and trail[0]["side"] == -1
    assert trail[0]["back"][2] < 0.0 < trail[0]["past"][2]
    # It looks around there, gives up and goes home: the door has shut.
    _run_until(ai, logic, lambda: (_inv(ai, guard) or {}).get("phase") == "return",
               INVESTIGATE_MAX_SECONDS, "give up")
    assert _code(logic, door) == CLOSED, "the door should have shut behind it"
    opened_again = []
    _run_until(ai, logic, lambda: (opened_again.append(_code(logic, door))
                                   or guard.pos[2] < -150.0), 15.0, "come back through")
    assert OPEN in opened_again
    assert not _st(ai, guard).get("door_trail"), "the door it came back through is forgotten"
    _run_until(ai, logic, lambda: _inv(ai, guard) is None, 10.0, "get home")
    assert _flat(guard.pos, HOME) < 30.0


@PATHS
def test_it_opens_a_door_to_investigate_and_comes_back_through_it(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense)
    _through_and_back(ai, logic, guard, door)
    assert ai.doors.requests > 0


def test_a_swinging_door_is_opened_away_from_the_monster(monster_factory, ai_world,
                                                         flat_ground):
    from engine import brush_placement
    door = _door(door_mode="swing", door_hinge="min", door_speed=400.0)
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, door=door)
    _noise(logic)
    _run_until(ai, logic, lambda: _code(logic, door) == OPEN, 8.0, "open the door")
    # Opened away from the monster (south of it): the leaf lies north.
    cz = brush_placement.world_box(door)[2]
    assert cz > 50.0
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 10.0, "go through the door")


@PATHS
def test_it_waits_at_the_door_without_counting_it_as_stuck(monster_factory, ai_world,
                                                         flat_ground, dense):
    slow = _door(door_speed=60.0)                    # four seconds to open
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense,
                                    door=slow)
    _noise(logic)
    _run_until(ai, logic, lambda: ai.doors.waiting(_st(ai, guard)), 8.0, "wait at it")
    at = list(guard.pos)
    _run(ai, logic, 2.0)                             # longer than the stuck time
    assert _flat(guard.pos, at) < 1.0, "it walked while it waited"
    assert _inv(ai, guard)["phase"] == "investigate"
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 10.0, "go through the door")


@PATHS
def test_a_locked_door_stays_shut_and_it_gives_up_as_before(monster_factory, ai_world,
                                                          flat_ground, dense):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense,
                                    door=_door(door_locked=True))
    _noise(logic)
    phases = set()
    _run_until(ai, logic, lambda: (phases.add((_inv(ai, guard) or {}).get("phase"))
                                   or (_inv(ai, guard) or {}).get("phase") == "return"),
               INVESTIGATE_MAX_SECONDS, "give up")
    assert "look" in phases, "it should have looked around where it got stuck"
    assert _code(logic, door) == CLOSED
    assert guard.pos[2] < 0.0
    assert ai.doors.requests == 0
    assert not logic.mover_runtime.monster_door_requests


@PATHS
def test_a_flyer_never_opens_a_door(monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, dense,
                                    monster_type="flying")
    _noise(logic)
    _run(ai, logic, 8.0)
    assert _inv(ai, guard) is not None, "it heard the noise through the door"
    assert _code(logic, door) == CLOSED
    assert ai.doors.queries == 0 and ai.doors.requests == 0
    assert guard.pos[2] < 0.0


def test_the_logic_thread_drops_a_request_for_a_door_locked_since(
        monster_factory, ai_world, flat_ground):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground)
    runtime = logic.mover_runtime
    index = next(i for i, b in runtime.doors if b is door)
    door["door_locked"] = True
    runtime.request_monster_open(index, door, (0.0, 96.0, -200.0))
    runtime._update_doors(TICK)
    assert _code(logic, door) == CLOSED and not runtime.monster_door_requests
    door["door_locked"] = False
    runtime.request_monster_open(index, door, (0.0, 96.0, -200.0))
    runtime._update_doors(TICK)
    assert _code(logic, door) != CLOSED


# ---------------------------------------------------------------------------
# A patrol goes back through the door before it carries on
# ---------------------------------------------------------------------------

def test_a_patrolling_monster_comes_back_through_the_door_to_its_route(
        monster_factory, ai_world, flat_ground, path_node_factory):
    nodes = [path_node_factory("n0", (-400.0, 64.0, -450.0), next_node="n1"),
             path_node_factory("n1", (400.0, 64.0, -450.0), next_node="n0")]
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, things=nodes,
                                    patrol=True, patrol_target="n0")
    logic.world_runtime.build_entity_caches()
    _run(ai, logic, 0.5)
    _noise(logic)
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 15.0, "go through the door")
    assert _st(ai, guard).get("door_trail")
    _run_until(ai, logic, lambda: (_inv(ai, guard) or {}).get("phase") == "return",
               INVESTIGATE_MAX_SECONDS, "give up")
    assert _inv(ai, guard)["patrol"] is True
    _run_until(ai, logic, lambda: _inv(ai, guard) is None, 20.0, "back on its side")
    assert guard.pos[2] < -100.0, "it resumed its patrol in or beyond the doorway"
    assert not _st(ai, guard).get("door_trail")
    before = list(guard.pos)
    _run(ai, logic, 1.5)
    assert _flat(guard.pos, before) > 50.0, "it is not patrolling"


# ---------------------------------------------------------------------------
# The trail: bounded, popped on the way back, kept by a savegame
# ---------------------------------------------------------------------------

def test_the_trail_is_capped_and_crossing_back_pops_it(monster_factory, ai_world,
                                                     flat_ground):
    from engine.monster_doors import Doorway
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground)
    way = Doorway(door, 1, [0.0, 100.0, 0.0], [128.0, 100.0, 4.0])
    st = {"investigation": {"phase": "investigate"}}
    doors = ai.doors
    for _ in range(DOOR_TRAIL_MAX + 3):
        doors._crossed(st, st["investigation"], way, -1, (0.0, 96.0, 110.0))
    assert len(st["door_trail"]) == DOOR_TRAIL_MAX
    doors._crossed(st, st["investigation"], way, 1, (0.0, 96.0, -110.0))
    assert len(st["door_trail"]) == DOOR_TRAIL_MAX - 1
    # Walking home it remembers nothing new.
    st = {"investigation": {"phase": "return"}}
    doors._crossed(st, st["investigation"], way, -1, (0.0, 96.0, 110.0))
    assert "door_trail" not in st


def test_a_savegame_keeps_the_way_back(monster_factory, ai_world, flat_ground):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground)
    _noise(logic)
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 15.0, "go through the door")
    trail = [dict(r) for r in _st(ai, guard)["door_trail"]]
    snapshot = savegame.build_snapshot(logic)
    import json
    json.dumps(snapshot)                             # plain data
    ai.monster_states = {}
    savegame._restore_runtime_and_players(logic, snapshot)
    assert _st(ai, guard)["door_trail"] == trail


# ---------------------------------------------------------------------------
# Cost: the grid, near doors only; nothing when not walking
# ---------------------------------------------------------------------------

def test_an_idle_monster_does_no_door_work(monster_factory, ai_world, flat_ground):
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground,
                                    pos=(0.0, 96.0, -150.0))
    _run(ai, logic, 2.0)
    assert ai.doors.queries == 0 and ai.doors.candidates == 0 and ai.doors.requests == 0


def test_doors_are_found_through_the_grid_near_the_monster_only(
        monster_factory, ai_world, flat_ground, monkeypatch):
    # Forty more doors, far off in a row: never candidates for this walk.
    far = [box_brush("far_%d" % i, (3000.0 + 600.0 * (i % 8), 100.0, 3000.0 + 600.0 * (i // 8)),
                     (256.0, 200.0, 8.0), is_door=True) for i in range(40)]
    ai, logic, guard, door = _world(ai_world, monster_factory, flat_ground, extra=far)
    asked = []
    real = ai._grid.doors_near
    monkeypatch.setattr(ai._grid, "doors_near",
                        lambda *a: asked.append(a) or real(*a))
    _noise(logic)
    _run_until(ai, logic, lambda: guard.pos[2] > 150.0, 15.0, "go through the door")
    assert asked and ai.doors.queries == len(asked)
    assert ai.doors.candidates <= ai.doors.queries      # the one door near, at most
    # Each query covers its walk's stretch ahead: a box a few hundred units wide.
    for lo_x, lo_z, hi_x, hi_z in asked:
        assert hi_x - lo_x < 400.0 and hi_z - lo_z < 400.0


def test_a_map_without_doors_asks_the_grid_nothing(monster_factory, ai_world, flat_ground):
    guard = monster_factory("Guard", HOME, can_hear=True, angle=0.0,
                            sight=float(MONSTER_SIGHT_RANGE))
    ai, logic = ai_world(brushes=list(flat_ground), things=[guard], player_pos=FAR_PLAYER)
    logic.combat_runtime._emit_noise_event(NOISE, source="gunfire", loudness=1.0)
    for _ in range(int(4.0 / TICK)):
        ai.update(TICK)
    assert guard.pos[2] > HOME[2] + 50.0, "it should be walking to the noise"
    assert ai.doors.queries == 0
