"""``savegame._jsonify`` builds the plain value the JSON round trip gives
without the text in between: a Big World cell commit compares a few thousand
records each crossing, and the round trip was most of it."""

import json

import numpy as np
import pytest

from engine.savegame import _jsonify, _jsonify_slow


def _same(a, b):
    return json.dumps(a, sort_keys=True) == json.dumps(b, sort_keys=True)


@pytest.mark.parametrize("value", [
    None, True, 3, 2.5, "text", [1, 2.0, "x"], (1, 2, 3),
    {"pos": [1.0, 2.0, 3.0], "props": {"a": [1, {"b": None}]}},
    {1: "int key", True: "bool key", None: "none key"},
    {"array": np.arange(4), "scalar": np.float32(1.5), "int": np.int64(7),
     "bool": np.bool_(True), "set": {3}, "inf": float("inf")},
])
def test_it_gives_what_the_round_trip_gives(value):
    assert _same(_jsonify(value), _jsonify_slow(value))


def test_a_vector_becomes_a_list():
    glm = pytest.importorskip("glm")
    assert _jsonify({"v": glm.vec3(1, 2, 3)}) == {"v": [1.0, 2.0, 3.0]}
