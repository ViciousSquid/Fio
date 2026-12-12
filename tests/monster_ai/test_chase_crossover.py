"""One chasing monster: the batch and the per-monster step are the same tick.

Below ``MonsterAI.CHASE_ROWS_BELOW`` chasing rows -- and with no irregular
row this tick -- the dense pass hands the row to ``_update_monster`` instead
of batching it. The batch (``CHASE_ROWS_BELOW = 0``), the crossover and the
whole per-monster path must leave the same positions, flags, timers, damage
and projectiles, tick after tick.

The scenarios include a monster sliding along a wall: the per-monster path
used to write the blocked axis as well when it slid along x (a typo in three
places), stepping into the wall the batch slides along. That is what kept
the two paths apart on MonsterTest from tick 87.
"""

import math

import numpy as np
import pytest

from editor.editor_state import EditorState
from editor.things import Monster
from engine.player import Player
from engine.logic_thread import LogicThread
from engine.monster_ai import MonsterAI
from engine.spatial_grid import SpatialGrid
from engine.threaded_game_state import ThreadedGameState
from tests.helpers.worlds import box_brush, make_thing
from tests.monster_ai.test_dense_update import TICK, _snapshot

pytestmark = pytest.mark.qt

BATCH, CROSSOVER, PER_MONSTER = "batch", "crossover", "per-monster"


def _world(mode, monsters, walls=()):
    brushes = [box_brush("ground", (0, -16, 0), (8192, 32, 8192)), *walls]
    state = EditorState()
    state.brushes = brushes
    state.things = list(monsters)
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos.y = 0.0
    logic.player_runtime.player_health = 10 ** 9
    logic.player_runtime.player_max_health = 10 ** 9
    logic.world_runtime.build_entity_caches()
    ai = MonsterAI(logic)
    ai.DENSE_UPDATE = mode != PER_MONSTER
    if mode == BATCH:
        ai.CHASE_ROWS_BELOW = 0
    elif mode == CROSSOVER:
        # The diversion itself, whatever the shipped threshold: at the
        # shipped 1 no row is ever below it, and these tests would compare
        # the batch with itself.
        ai.CHASE_ROWS_BELOW = 2
    logic.monster_ai = ai
    grid = SpatialGrid()
    grid.populate(state.brushes)
    ai.set_spatial_grid(grid)
    return ai, logic


def _run(make_monsters, walls, ticks, player_path=None):
    worlds = {mode: _world(mode, make_monsters(), walls)
              for mode in (BATCH, CROSSOVER, PER_MONSTER)}
    history = []
    for tick in range(ticks):
        shots = {}
        for mode, (ai, logic) in worlds.items():
            if player_path is not None:
                x, z = player_path(tick)
                logic.player_runtime.player.pos.x = x
                logic.player_runtime.player.pos.z = z
            ai.update(TICK)
            shots[mode] = _snapshot(ai, logic)
        assert shots[CROSSOVER] == shots[BATCH], (tick, "crossover vs batch")
        assert shots[PER_MONSTER] == shots[BATCH], (tick, "per-monster vs batch")
        history.append(shots[BATCH])
    return worlds, history


def _one(kind="human", pos=(700.0, 96.0, 500.0), **props):
    return lambda: [make_thing(Monster, "hunter", pos, monster_type=kind,
                               awake=True, health=100, damage=7, **props)]


@pytest.mark.parametrize("kind", ["human", "flying"])
def test_a_lone_hunter_is_the_same_tick_either_way(kind):
    worlds, history = _run(_one(kind), (), 240,
                           player_path=lambda t: (40.0 * math.sin(t / 30.0), 3.0 * t))
    start, end = history[0][0][0][0], history[-1][0][0][0]
    assert start != end                                  # it moved
    ai, logic = worlds[CROSSOVER]
    assert (logic.player_runtime.player_health < 10 ** 9
            or len(logic.combat_runtime._monster_projectiles))       # and shot


def test_a_lone_hunter_slides_along_a_wall_the_same_way():
    # A wall across the straight line to the player: the full step is
    # blocked and the monster slides along it.
    walls = (box_brush("wall", (350.0, 64.0, 250.0), (32.0, 256.0, 900.0)),)
    worlds, history = _run(_one(pos=(700.0, 96.0, 500.0)), walls, 300)
    xs = [shot[0][0][0][0] for shot in history]
    zs = [shot[0][0][0][2] for shot in history]
    # It reached the wall and went no further in x while still moving in z.
    held = [i for i in range(1, len(xs)) if xs[i] == xs[i - 1] and zs[i] != zs[i - 1]]
    assert held, "the monster never slid along the wall"
    assert min(xs) > 350.0 + 16.0                        # never inside the wall


def test_the_per_monster_slide_does_not_step_into_the_wall():
    """The typo's own case: sliding along x must leave z where it was."""
    walls = (box_brush("wall", (0.0, 64.0, 380.0), (2000.0, 256.0, 32.0)),)
    ai, logic = _world(PER_MONSTER, _one(pos=(600.0, 96.0, 640.0))(), walls)
    monster = logic.world_runtime.monster_things[0]
    slid = 0
    for _ in range(200):
        before = tuple(monster.pos)
        ai.update(TICK)
        after = tuple(monster.pos)
        if after[0] != before[0] and after[2] == before[2]:
            slid += 1
        assert after[2] > 380.0 + 16.0, "stepped into the wall"
    assert slid > 10


def test_a_sleeper_beside_the_hunter_changes_nothing():
    def monsters():
        return _one()() + [make_thing(Monster, "sleeper", (2500.0, 96.0, 2500.0),
                                      monster_type="human", awake=False),
                           make_thing(Monster, "corpse", (-300.0, 96.0, -900.0),
                                      monster_type="human", dead=True),
                           make_thing(Monster, "ghost", (100.0, 96.0, -1500.0),
                                      monster_type="human", hidden=True)]
    _run(monsters, (), 180)


def test_two_hunters_are_still_batched():
    """The crossover is for one row: two keep the batch's order (every step
    before any shot), so the crossover and the batch are the same code."""
    def monsters():
        return [make_thing(Monster, "a", (700.0, 96.0, 500.0), monster_type="human",
                           awake=True, health=100, damage=7),
                make_thing(Monster, "b", (-600.0, 96.0, 300.0), monster_type="human",
                           awake=True, health=100, damage=7)]
    ai, logic = _world(CROSSOVER, monsters())
    ai.update(TICK)
    from engine import monster_table
    assert (ai.table.mode[:2] != monster_table.MODE_SCALAR).all()


def _same(a, b):
    """Equal, a NaN (a column's "none", such as no floor known) equal to a NaN."""
    a, b = np.asarray(a), np.asarray(b)
    if a.dtype.kind == 'f' and b.dtype.kind == 'f':
        return bool(np.array_equal(a, b, equal_nan=True))
    return bool((a == b).all())


def test_the_shipped_threshold_keeps_a_lone_hunters_table_columns_current():
    """Why the crossover ships switched off (``CHASE_ROWS_BELOW = 1``): the
    per-monster step moves the monster but does not write its MonsterTable
    row, so with the diversion on Debug Tables shows last tick's values.
    The shipped tick must leave every column as the batch leaves it."""
    from engine import monster_table

    def world(threshold):
        ai, logic = _world(BATCH, _one()())
        ai.CHASE_ROWS_BELOW = threshold
        return ai, logic

    assert MonsterAI.CHASE_ROWS_BELOW == 1
    shipped, batch, diverted = (world(MonsterAI.CHASE_ROWS_BELOW), world(0), world(2))
    stale = set()
    for _ in range(120):
        for ai, _logic in (shipped, batch, diverted):
            ai.update(TICK)
        for name, *_ in monster_table._COLUMNS:
            want = getattr(batch[0].table, name)[:1]
            assert _same(getattr(shipped[0].table, name)[:1], want), name
            if not _same(getattr(diverted[0].table, name)[:1], want):
                stale.add(name)
    # The diversion is what goes stale; if it ever stops doing so the
    # threshold can be raised again.
    assert stale, "the diverted row's columns now match: reconsider the threshold"
