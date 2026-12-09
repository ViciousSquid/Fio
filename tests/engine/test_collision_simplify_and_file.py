"""Simplified model collision (engine.collision_simplify) and a model's
collision file (engine.collision_file): NumPy only.

* A detailed model simplifies to fewer triangles that enclose it; a model
  already as simple as a box is left alone.
* Pieces round-trip through the collision file, and a broken file reads as
  none.
* A piece becomes a clip brush where the Prop is, and back into the model's
  space, through any turn and scale.
"""

import json
import math

import numpy as np
import pytest

from engine import brush_faces as bf
from engine import collision_file as cf
from engine import collision_simplify as cs


def _box(lo, hi):
    lo, hi = np.asarray(lo, float), np.asarray(hi, float)
    verts = np.array([[hi[0] if b & 4 else lo[0], hi[1] if b & 2 else lo[1],
                       hi[2] if b & 1 else lo[2]] for b in range(8)])
    quads = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    tris = [t for a, b, c, d in quads for t in ((a, b, c), (a, c, d))]
    return verts, np.array(tris)


def _table(rings=24):
    """A table: a top and four legs, each leg a many-sided cylinder -- far
    more triangles than the boxes that hold it."""
    verts, tris = [], []

    def add(v, t):
        base = sum(len(x) for x in verts)
        verts.append(np.asarray(v, float))
        tris.append(np.asarray(t) + base)

    add(*_box((-60, 70, -40), (60, 76, 40)))
    for cx in (-50, 50):
        for cz in (-30, 30):
            ring = [(cx + 4 * math.cos(2 * math.pi * k / rings), y,
                     cz + 4 * math.sin(2 * math.pi * k / rings))
                    for y in (0, 70) for k in range(rings)]
            t = []
            for k in range(rings):
                a, b = k, (k + 1) % rings
                t += [(a, b, b + rings), (a, b + rings, a + rings)]
            add(ring, t)
    return np.concatenate(verts), np.concatenate(tris)


def test_a_detailed_model_simplifies_to_fewer_triangles_that_enclose_it():
    verts, tris = _table()
    mesh = cs.simplify(verts, tris)
    assert mesh is not None
    assert 0 < len(mesh.triangles) < len(tris)
    assert mesh.pieces and mesh.boxes >= 1
    lo, hi = mesh.vertices.min(axis=0), mesh.vertices.max(axis=0)
    model_lo, model_hi = verts.min(axis=0), verts.max(axis=0)
    span = model_hi - model_lo
    assert np.all(lo <= model_lo + 0.1 * span) and np.all(hi >= model_hi - 0.1 * span)
    assert mesh.usable                       # nothing walkable buried under it


def test_a_box_model_has_nothing_simpler():
    verts, tris = _box((0, 0, 0), (64, 64, 64))
    assert cs.simplify(verts, tris) is None
    assert cs.simplify(np.zeros((0, 3)), np.zeros((0, 3), int)) is None


def test_the_default_shape_follows_the_setting():
    was = cs.SIMPLIFIED_BY_DEFAULT
    try:
        cs.set_default(False)
        assert cs.default_shape() == 'mesh'
        cs.set_default(True)
        assert cs.default_shape() == 'simple'
    finally:
        cs.set_default(was)


# -- the collision file ------------------------------------------------------------

@pytest.fixture
def file_at(tmp_path, monkeypatch):
    target = tmp_path / 'thing.collision.json'
    monkeypatch.setattr(cf, 'collision_path', lambda _model: str(target))
    from engine import asset_archives
    monkeypatch.setattr(asset_archives, 'asset_bytes',
                        lambda p: open(p, 'rb').read() if p == str(target) and target.exists()
                        else None)
    return target


def test_pieces_round_trip_through_the_file(file_at):
    pieces = [_box((0, 0, 0), (10, 20, 30))[0], _box((-5, 0, -5), (5, 2, 5))[0]]
    cf.save_pieces('thing.obj', pieces)
    record = json.loads(file_at.read_text())
    assert record['version'] == cf.VERSION and len(record['pieces']) == 2
    loaded = cf.load_pieces('thing.obj')
    assert len(loaded) == 2
    for a, b in zip(loaded, pieces):
        assert np.allclose(a, b)
    mesh = cf.pieces_mesh(loaded)
    assert len(mesh.triangles) == 24 and len(mesh.pieces) == 2


def test_a_broken_file_reads_as_none(file_at, capsys):
    file_at.write_text('{"pieces": [{"points": "nonsense"}]')
    assert cf.load_pieces('thing.obj') is None
    file_at.write_text(json.dumps({'pieces': [{'points': [[0, 0, 0], [1, 0, 0], [0, 1, 0]]}]}))
    assert cf.load_pieces('thing.obj') is None          # three points enclose nothing


def test_the_file_sits_beside_the_model():
    assert cf.collision_path('some/where/catwalk.obj').endswith('some/where/catwalk.collision.json')


# -- pieces as brushes --------------------------------------------------------------

class _Prop:
    def __init__(self, pos, rotation, scale):
        self.pos = list(pos)
        self.properties = {'id': 'p-1', 'rotation': list(rotation), 'scale': scale}


@pytest.mark.parametrize('rotation, scale', [
    ((0, 0, 0), 1.0), ((0, 30, 0), 1.0), ((10, 45, 0), [2.0, 1.0, 0.5])])
def test_a_piece_is_a_clip_brush_where_the_prop_is_and_comes_back(rotation, scale):
    thing = _Prop((100, 0, -40), rotation, scale)
    local = _box((-10, 0, -5), (10, 30, 5))[0]
    world = cf.to_world(local, thing)
    brush = cf.piece_brush(world, thing)
    assert brush is not None
    assert bf.is_clip(brush) and cf.is_piece(brush, thing)
    [back] = cf.brushes_to_pieces([brush], thing)
    assert len(back) == 8
    distance = np.linalg.norm(back[:, None, :] - local[None, :, :], axis=2)
    assert distance.min(axis=1).max() < 1e-3


def test_flat_points_make_no_piece():
    thing = _Prop((0, 0, 0), (0, 0, 0), 1.0)
    flat = [[0, 0, 0], [10, 0, 0], [0, 0, 10], [10, 0, 10]]
    assert cf.piece_brush(flat, thing) is None
