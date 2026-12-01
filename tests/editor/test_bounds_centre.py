"""The selection's centre: the loop and the arrays give the same bits.

``component_edit.bounds_centre`` folds each object's bounds in turn below
``BOUNDS_CENTRE_VECTOR_FROM`` objects and gathers them into arrays from
there. The centre is the pivot a rotation spins about and where the gizmo
stands, so the two must agree to the bit -- signed zeros and NaNs included.
"""

import struct
import time

import numpy as np
import pytest

from editor import component_edit


class _Thing:
    def __init__(self, pos):
        self.pos = pos


def _bits(values):
    return struct.pack("<3d", *values)


def _objects(rng, count, zeros=False, nan=False):
    out = []
    for _ in range(count):
        pos = rng.normal(0.0, 500.0, 3)
        size = np.abs(rng.normal(0.0, 200.0, 3))
        if zeros:
            pos = rng.choice([0.0, -0.0, 16.0, -16.0], 3)
            size = rng.choice([0.0, 32.0], 3)
        if nan and rng.random() < 0.2:
            pos[int(rng.integers(0, 3))] = np.nan
        kind = int(rng.integers(0, 5))
        if kind == 0:
            out.append(_Thing([float(v) for v in pos]))
        elif kind == 1:
            out.append(_Thing(np.asarray(pos, dtype=np.float32)))
        elif kind == 2:
            out.append({"pos": [int(v) for v in np.nan_to_num(pos)],
                        "size": [int(v) for v in size]})
        elif kind == 3:
            out.append({"pos": tuple(float(v) for v in pos)})       # no size
        else:
            out.append({"pos": [float(v) for v in pos], "size": [float(v) for v in size]})
    return out


@pytest.mark.parametrize("seed", range(60))
def test_the_loop_and_the_arrays_give_the_same_centre(seed):
    rng = np.random.default_rng(seed)
    count = int(rng.integers(1, 80))
    objects = _objects(rng, count, zeros=seed % 3 == 0, nan=seed % 4 == 0)
    loop = component_edit.bounds_centre_loop(objects)
    vector = component_edit.bounds_centre_vector(objects)
    assert _bits(vector) == _bits(loop)
    assert _bits(component_edit.bounds_centre(objects)) == _bits(loop)


def test_signed_zeros_fold_as_the_loop_folds_them():
    for pattern in ([0.0, -0.0], [-0.0, 0.0], [-0.0, -0.0, 0.0], [0.0, 0.0, -0.0]):
        objects = [_Thing([z, z, z]) for z in pattern] * 5
        assert (_bits(component_edit.bounds_centre_vector(objects))
                == _bits(component_edit.bounds_centre_loop(objects)))
        brushes = [{"pos": [z, z, z], "size": [0.0, 0.0, 0.0]} for z in pattern] * 5
        assert (_bits(component_edit.bounds_centre_vector(brushes))
                == _bits(component_edit.bounds_centre_loop(brushes)))


def test_a_position_that_is_not_three_numbers_fails_as_it_did():
    objects = [{"pos": [0, 0, 0], "size": [1, 1, 1]}] * 20 + [{"pos": [1, 2], "size": [1, 1, 1]}]
    with pytest.raises(ValueError):
        component_edit.bounds_centre(objects)
    with pytest.raises(ValueError):
        component_edit.bounds_centre_loop(objects)


@pytest.mark.benchmark
def test_bounds_centre_crossover_benchmark():
    rng = np.random.default_rng(0)
    print()
    for count in (1, 2, 4, 8, 16, 64, 512, 3604):
        objects = _objects(rng, count)
        timings = []
        for function in (component_edit.bounds_centre_loop,
                         component_edit.bounds_centre_vector):
            best = float("inf")
            for _ in range(7):
                started = time.perf_counter()
                for _ in range(max(1, 2000 // count)):
                    function(objects)
                best = min(best, (time.perf_counter() - started) / max(1, 2000 // count))
            timings.append(best * 1e6)
        print("%5d objects: loop %9.1f us   arrays %9.1f us" % (count, *timings))
    assert component_edit.BOUNDS_CENTRE_VECTOR_FROM >= 4
