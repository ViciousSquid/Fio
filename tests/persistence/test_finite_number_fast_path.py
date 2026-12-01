"""``level_validation.finite_number`` answers plain floats and ints without
the ``numbers.Real`` instance check; every value gets the answer it got."""

import glob
import json
import math
import numbers
import os

import numpy as np

from engine.level_validation import finite_number
from tests.helpers.paths import REPO_ROOT


def _reference(value):
    if isinstance(value, bool) or not isinstance(value, numbers.Real):
        return False
    return math.isfinite(value)


def _values(node):
    if isinstance(node, dict):
        for value in node.values():
            yield from _values(value)
    elif isinstance(node, list):
        for value in node:
            yield from _values(value)
    else:
        yield node


def test_every_value_of_every_stock_map_gets_the_same_answer():
    seen = 0
    for path in glob.glob(os.path.join(REPO_ROOT, "maps", "*.json")):
        with open(path) as handle:
            for value in _values(json.load(handle)):
                assert finite_number(value) is _reference(value)
                seen += 1
    assert seen > 10000


def test_the_odd_ones_get_the_same_answer():
    class Float(float):
        pass

    class Int(int):
        pass

    for value in (True, False, 0, -3, 2 ** 70, 1.5, -0.0, float("nan"), float("inf"),
                  -float("inf"), "1", None, [1], np.float32(2.0), np.float64("nan"),
                  np.int64(4), np.bool_(True), Float(1.0), Float("inf"), Int(3), 1 + 0j):
        assert finite_number(value) is _reference(value), repr(value)


def test_an_int_no_float_can_hold_fails_as_it_did():
    for function in (finite_number, _reference):
        try:
            function(10 ** 400)
        except OverflowError:
            continue
        raise AssertionError("expected OverflowError")
