"""The Deathmatch plugin's small-N crossovers (tests/performance/test_small_n_invariant.py).

* ``plugins/deathmatch/fuzzy.py: FUZZY_VECTOR_FROM`` -- the bots' fuzzy
  inference: a rule loop for a few bots, NumPy from this many;
* ``plugins/deathmatch/moving_navigation.py: NavigationWorld.NEAR_VECTOR_FROM``
  -- the walk/surface tests read every static brush on a small map, and a
  NumPy box prefilter of the brushes near the segment from this many.

Both paths must answer the same (the agreement tests run in the normal
tier). The timings are observations, never pass/fail::

    python -m pytest tests/performance/test_deathmatch_crossovers.py --run-benchmarks -s -q
"""
import json
import time
from pathlib import Path

import numpy as np
import pytest

from plugins.deathmatch import fuzzy

ROOT = Path(__file__).resolve().parents[2]


def _rows(n, seed=3):
    rng = np.random.default_rng(seed)
    rows = [fuzzy.row(health=float(rng.uniform(0, 1)), enemy_seen=float(rng.choice([0, 0.5, 1])),
                      enemy_dist=float(rng.uniform(0, 2000)), supply=float(rng.integers(0, 2)),
                      ctf=1.0, flag_taken=float(rng.integers(0, 2)),
                      carrier_dist=float(rng.uniform(0, 2500)), heard=float(rng.integers(0, 2)))
            for _ in range(n)]
    return rows, rng.integers(0, 3, n).tolist()


def test_fuzzy_loop_and_numpy_choose_the_same_either_side_of_the_crossover():
    for n in (1, fuzzy.FUZZY_VECTOR_FROM - 1, fuzzy.FUZZY_VECTOR_FROM, 16):
        rows, skills = _rows(n, seed=n)
        loop, batch = fuzzy.evaluate_rows(rows, skills), fuzzy.evaluate_batch(rows, skills)
        assert [d.goal for d in loop] == [d.goal for d in batch]
        for a, b in zip(loop, batch):
            assert a.desires == pytest.approx(b.desires, abs=1e-12)
            assert a.aggression == pytest.approx(b.aggression, abs=1e-12)


def _world(name):
    """A real LogicThread on a bundled large arena and its NavigationWorld."""
    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState
    from plugins.deathmatch.moving_navigation import NavigationWorld
    state = EditorState()
    state.load_from_data(json.loads((ROOT / "plugins" / "deathmatch" / name).read_text()))
    logic = LogicThread(ThreadedGameState(), state)
    logic.collision_runtime.refresh_collision_brushes_cache()
    return logic, NavigationWorld(logic)


def _segments(state, count=200, seed=5):
    nodes = [t.pos for t in state.things if type(t).__name__ == "DeathmatchNode"]
    rng = np.random.default_rng(seed)
    pairs = []
    for _ in range(count):
        a, b = rng.choice(len(nodes), 2, replace=False)
        pairs.append((tuple(map(float, nodes[a])), tuple(map(float, nodes[b]))))
    return pairs


@pytest.mark.qt
def test_near_prefilter_walks_and_surfaces_the_same_as_the_whole_list():
    logic, world = _world("Fortress_Arena.json")
    try:
        assert len(world.brushes(static=True)) >= world.NEAR_VECTOR_FROM
        pairs = _segments(logic.editor_state)
        prefiltered = [(world.walkable(a, b), world.clear(a, b), world.surfaces(a)) for a, b in pairs]
        world.NEAR_VECTOR_FROM = 10 ** 9            # the whole list, always
        world._walks.clear()
        whole = [(world.walkable(a, b), world.clear(a, b), world.surfaces(a)) for a, b in pairs]
        assert prefiltered == whole
        assert any(w for w, _c, _s in whole) and not all(w for w, _c, _s in whole)
    finally:
        logic.stop()


def _best(fn, repeats=7):
    best = float("inf")
    for _ in range(repeats):
        start = time.perf_counter()
        fn()
        best = min(best, time.perf_counter() - start)
    return best


@pytest.mark.benchmark
@pytest.mark.slow
def test_fuzzy_crossover_benchmark():
    print()
    for n in (1, 2, 3, 4, 8, 16, 32):
        rows, skills = _rows(n)
        loop = _best(lambda: fuzzy.evaluate_rows(rows, skills)) * 1e6
        batch = _best(lambda: fuzzy.evaluate_batch(rows, skills)) * 1e6
        print(f"fuzzy n={n:3d}: loop {loop:8.1f} us   numpy {batch:8.1f} us")


@pytest.mark.benchmark
@pytest.mark.slow
@pytest.mark.qt
def test_near_crossover_benchmark():
    print()
    for name in ("Deathmatch_Arena.json", "CTF_Arena.json", "Space_Arena.json", "Fortress_Arena.json"):
        logic, world = _world(name)
        try:
            pairs = _segments(logic.editor_state, 100)
            count = len(world.brushes(static=True))

            def run():
                world._walks.clear()
                for a, b in pairs:
                    world.walkable(a, b)
            world.NEAR_VECTOR_FROM = 0
            prefilter = _best(run, 3) / len(pairs) * 1e6
            world.NEAR_VECTOR_FROM = 10 ** 9
            whole = _best(run, 3) / len(pairs) * 1e6
            print(f"{name:24s} {count:4d} brushes: prefilter {prefilter:8.1f} us   list {whole:8.1f} us")
        finally:
            logic.stop()
