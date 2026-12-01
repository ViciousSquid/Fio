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
        modes = (BATCH, CROSSOVER, PER_MONSTER)
        # The worlds first, each warmed up; then the modes take turns within
        # a sample and the order rotates between samples, so no mode is
        # always the one measured first or last. Every world has run the
        # same number of ticks when corresponding samples are taken.
        worlds = {mode: _world(mode, _monsters(count))[0] for mode in modes}
        for ai in worlds.values():
            for _ in range(20):
                ai.update(TICK)
        best = {mode: float("inf") for mode in modes}
        for sample in range(7):
            turn = sample % len(modes)
            for mode in modes[turn:] + modes[:turn]:
                ai = worlds[mode]
                started = time.perf_counter()
                for _ in range(40):
                    ai.update(TICK)
                best[mode] = min(best[mode], (time.perf_counter() - started) / 40)
        print("%3d chasing: batch %8.1f us   crossover %8.1f us   per-monster %8.1f us"
              % (count, *(best[mode] * 1e6 for mode in modes)))
    assert MonsterAI.CHASE_ROWS_BELOW >= 1
