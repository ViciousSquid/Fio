"""Runtime caches on brush dicts never reach an undo checkpoint or a save.

The engine caches derived data on the brush dicts it reads -- convex
geometry, collision boxes, a Mesh model's prepared columns (NumPy arrays).
Every one must be stripped before a brush is serialised: one that is not
stopped every undo checkpoint with ``TypeError: Object of type ndarray is not
JSON serializable`` (a brush carrying ``_mesh_columns`` did, on a drag in the
2D view).
"""
import json
import pathlib
import re

import numpy as np
import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]

#: A write of a private key into a brush-like dict: ``brush['_x'] = ...``.
_WRITE = re.compile(r"\b(?:brush|proxy|record|brushes\[-1\])\[['\"](_[a-z_]+)['\"]\]\s*=(?!=)")
#: Private keys that are serialised on purpose, by their own path.
_PERSISTED = {'_io_connections'}


def _written_keys():
    keys = {}
    for folder in ('engine', 'editor'):
        for path in (ROOT / folder).rglob('*.py'):
            for match in _WRITE.finditer(path.read_text(encoding='utf-8', errors='replace')):
                keys.setdefault(match.group(1), path.relative_to(ROOT).as_posix())
    return keys


def test_every_runtime_key_written_onto_a_brush_is_stripped_before_saving():
    pytest.importorskip("PyQt5", reason="editor.editor_state needs the editor tier")
    from editor.editor_state import _RENDERER_PRIVATE_KEYS
    written = _written_keys()
    assert written, "the scan found no writes: the pattern is out of date"
    missing = {key: where for key, where in written.items()
               if key not in _RENDERER_PRIVATE_KEYS and key not in _PERSISTED}
    assert not missing, (
        "runtime keys written onto brushes but not stripped before undo/save "
        "(add them to engine.brush_geometry.GEO_RUNTIME_KEYS): %r" % missing)


def test_a_brush_carrying_mesh_columns_can_still_be_undone_and_saved():
    pytest.importorskip("PyQt5", reason="editor.editor_state needs the editor tier")
    from editor.editor_state import EditorState
    state = EditorState()
    brush = {'pos': [0.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0], 'id': 'b1'}
    brush['_mesh_columns'] = (np.zeros((3, 3)),)
    brush['_mesh_columns_turned'] = (object(), np.zeros(2))
    brush['_mesh_arrays'] = (np.zeros(3), np.zeros(3), np.zeros(3))
    brush['_triangle_bounds'] = (np.zeros(3), np.zeros(3), np.zeros(3))
    brush['_turned_mesh'] = (object(), np.zeros(3))
    brush['_world_planes'] = np.zeros((6, 4))
    state.brushes = [brush]
    state.save_state()                              # raised TypeError before
    snapshot = json.loads(state.snapshot())
    saved = snapshot['brushes'][0]
    assert saved['id'] == 'b1'
    assert not any(key.startswith('_mesh') or key in (
        '_triangle_bounds', '_turned_mesh', '_world_planes') for key in saved)
    state.undo()                                    # and it comes back
    assert state.brushes and state.brushes[0]['id'] == 'b1'
