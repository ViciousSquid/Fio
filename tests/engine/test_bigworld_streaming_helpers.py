"""Helpers that keep a Big World crossing smooth: the vertex-only OBJ read
collision bounds use, the per-frame model load budget, and gc_policy.keep.
"""

import gc
import os

import numpy as np
import pytest

pytestmark = pytest.mark.gl

from engine import gc_policy
from engine.obj_loader import OBJLoader, obj_vertices

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def _full(path):
    loader = OBJLoader()
    assert loader.load(str(path))
    return np.asarray(loader.vertices, dtype=np.float64).reshape(-1, 3)


@pytest.mark.parametrize("text", [
    "v 1 2 3\nv -4 5.5 6\nvn 0 1 0\nf 1 2 1\n",
    "# up: z\nv 1 2 3\nv 4 5 6\nf 1 2 1\n",                     # the up-axis tag
    "# scale: 2.5\r\nv 1 2 3\r\nv -1 0 9\r\nf 1 2 1\r\n",         # CRLF, scale tag
    "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 50\nf 1 2 3\n",            # tall in z
])
def test_the_vertex_read_matches_the_full_loader(tmp_path, text):
    path = tmp_path / "m.obj"
    path.write_bytes(text.encode())
    np.testing.assert_allclose(obj_vertices(str(path)), _full(path))


def test_shipped_models_read_the_same_both_ways():
    folder = os.path.join(ROOT, "assets", "models")
    paths = sorted(os.path.join(folder, n) for n in os.listdir(folder) if n.lower().endswith(".obj"))[:12]
    assert paths
    for path in paths:
        fast = obj_vertices(path)
        if fast is not None:
            np.testing.assert_allclose(fast, _full(path), err_msg=path)


def test_a_coordinate_that_does_not_parse_is_left_to_the_full_loader(tmp_path):
    path = tmp_path / "bad.obj"
    path.write_text("v 1 2 x\nv 0 0 0\n")
    assert obj_vertices(str(path)) is None


def test_keep_freezes_without_collecting(monkeypatch):
    calls = []
    monkeypatch.setattr(gc, "collect", lambda *a: calls.append("collect") or 0)
    monkeypatch.setattr(gc, "freeze", lambda: calls.append("freeze"))
    gc_policy.keep()
    assert calls == ["freeze"]


def test_the_model_load_budget_puts_off_loads_past_it(monkeypatch):
    from engine.renderer.core import resources

    class _Renderer(resources.ResourcesMixin):
        def __init__(self):
            self.loaded_models = {}

    renderer = _Renderer()
    clock = [0.0]
    monkeypatch.setattr(resources.time, "perf_counter", lambda: clock[0])

    def load(filename, original):
        clock[0] += 0.006                     # each file takes 6 ms
        model = object()
        renderer.loaded_models[filename] = model
        return model

    renderer._load_model_file = load
    renderer.begin_model_loads(0.008)
    got = [renderer.load_model("m%d.obj" % i) for i in range(4)]
    assert [g is not None for g in got] == [True, True, False, False]
    assert renderer.end_model_loads() == 2
    # Next frame: the cached ones come back free, and the rest load.
    renderer.begin_model_loads(0.008)
    assert renderer.load_model("m0.obj") is got[0]
    assert renderer.load_model("m2.obj") is not None
    renderer.end_model_loads()
    # No budget (the editor): everything loads.
    assert renderer.load_model("m3.obj") is not None
