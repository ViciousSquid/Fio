"""Opt-in: what one AI tick costs batched and stepped per monster.

    python -m pytest tests/performance/test_monster_chase_crossover_benchmark.py \\
        --run-benchmarks -s -q

Best microseconds per ``MonsterAI.update`` for 1, 2, 4, 8, 16 and 64 chasing
monsters: the batch (``CHASE_ROWS_BELOW = 0``), the shipped crossover and the
whole per-monster path. Timings are observations, never thresholds; that the
paths compute the same tick is tests/monster_ai/test_chase_crossover.py.
"""

import math
import time

import pytest

from editor.things import Monster
from engine.monster_ai import MonsterAI
from tests.helpers.worlds import make_thing
from tests.monster_ai.test_chase_crossover import BATCH, CROSSOVER, PER_MONSTER, _world
from tests.monster_ai.test_dense_update import TICK

pytestmark = [pytest.mark.benchmark, pytest.mark.slow, pytest.mark.qt]


def _monsters(count):
    return [make_thing(Monster, "m%d" % i,
                       (900.0 * math.cos(i * 2.4), 96.0, 900.0 * math.sin(i * 2.4)),
                       monster_type="human", awake=True, health=100, damage=1)
            for i in range(count)]


def test_monster_chase_crossover_benchmark():
    print()
    for count in (1, 2, 4, 8, 16, 64):
        timings = []
        for mode in (BATCH, CROSSOVER, PER_MONSTER):
            ai, _logic = _world(mode, _monsters(count))
            for _ in range(20):
                ai.update(TICK)
            best = float("inf")
            for _ in range(7):
                started = time.perf_counter()
                for _ in range(40):
                    ai.update(TICK)
                best = min(best, (time.perf_counter() - started) / 40)
            timings.append(best * 1e6)
        print("%3d chasing: batch %8.1f us   crossover %8.1f us   per-monster %8.1f us"
              % (count, *timings))
    assert MonsterAI.CHASE_ROWS_BELOW >= 1
