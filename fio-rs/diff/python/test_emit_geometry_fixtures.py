"""Emit brush-geometry fixtures for fio-geometry's differential test.

Run from the Python Fio repository root:

    pytest fio-rs/diff/python/test_emit_geometry_fixtures.py -q

Writes ``fio-rs/diff/fixtures/geometry/*.json``: for every angled brush of
every shipped map (its planes exactly as stored) and a set of synthetic
plane sets, the Python engine's

* ``compute_windings`` (corners, face rings, normals),
* ``ConvexGeometry`` outputs (validity, bounds, shape_box, edges,
  silhouettes, collision planes),
* ``face_uv_projection`` of every face,
* ``clip_planes`` results for a few cuts through the solid,
* ``rotate_planes`` / ``scale_planes`` / ``translate_planes`` results,
* ``convex_hull_planes`` of the solid's own corners.

``crates/fio-geometry/tests/fixtures.rs`` recomputes each with the Rust
implementation and compares (topology exactly, floats to a stated
tolerance). Every input is stored in the fixture, so the Rust side never
re-derives one.
"""

import glob
import json
import math
import os

import numpy as np

from engine import brush_geometry as bg

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'geometry'))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))

CUT_NORMALS = ((1.0, 1.0, 0.0), (0.3, 1.0, 0.2), (-1.0, 0.5, 0.25))
ROTATION = (37.0, (0.3, 1.0, -0.6), (12.0, -4.0, 5.0))
SCALE = ((3.0, 0.5, 1.25), (10.0, 0.0, -4.0))
DELTA = (137.5, -42.25, 918.0)


def _f(x):
    return float(x)


def _vec(v):
    return [float(v[0]), float(v[1]), float(v[2])]


def _jsonable(value):
    """Plane dicts and friends as plain JSON (NumPy scalars to floats)."""
    if isinstance(value, dict):
        return {str(k): _jsonable(v) for k, v in value.items()}
    if isinstance(value, (list, tuple, np.ndarray)):
        return [_jsonable(v) for v in value]
    if isinstance(value, (bool, np.bool_)):
        return bool(value)
    if isinstance(value, (int, np.integer)):
        return int(value)
    if isinstance(value, (float, np.floating)):
        return float(value)
    return value


def _case(name, planes):
    planes = [dict(p) for p in planes]
    verts, faces = bg.compute_windings(planes)
    convex = bg.ConvexGeometry(planes)
    lo, hi = convex.bounds
    case = {
        'name': name,
        'planes': _jsonable(planes),
        'verts': [_vec(v) for v in verts],
        'faces': [{'plane': int(f['plane']), 'indices': [int(i) for i in f['indices']],
                   'normal': _vec(f['normal'])} for f in faces],
        'is_valid': bool(convex.is_valid),
        'bounds': [_vec(lo), _vec(hi)],
        'shape_box': [float(x) for x in convex.shape_box],
        'edges': [[int(a), int(b)] for a, b in convex.edges],
        'silhouettes': {'%d,%d' % axes: [[float(x), float(y)] for x, y in convex.silhouette(*axes)]
                        for axes in ((0, 2), (0, 1), (1, 2))},
        'collision_planes': [[float(x) for x in p] for p in convex.collision_shape()[0]],
    }
    uv = []
    for face in convex.faces:
        ring = convex.verts[face['indices']]
        us, vs, (u0, eu), (v0, ev) = bg.face_uv_projection(ring, face)
        uv.append({'us': [float(x) for x in us], 'vs': [float(x) for x in vs],
                   'u0': float(u0), 'eu': float(eu), 'v0': float(v0), 'ev': float(ev)})
    case['uv'] = uv
    clips = []
    if convex.is_valid:
        centre = convex.verts.mean(axis=0)
        for normal in CUT_NORMALS:
            n = np.asarray(normal, dtype=np.float64)
            n = n / np.linalg.norm(n)
            d = float(n @ centre)
            for keep_positive in (False, True):
                result = bg.clip_planes(planes, [float(x) for x in n], d, keep_positive=keep_positive)
                clipped = bg.ConvexGeometry(result)
                clips.append({'normal': _vec(n), 'd': d, 'keep_positive': keep_positive,
                              'planes': _jsonable(result),
                              'verts': [_vec(v) for v in clipped.verts],
                              'faces': [[int(f['plane'])] + [int(i) for i in f['indices']]
                                        for f in clipped.faces]})
    case['clips'] = clips
    angle, axis, pivot = ROTATION
    case['rotated'] = _jsonable(bg.rotate_planes(planes, angle, axis, pivot))
    case['scaled'] = _jsonable(bg.scale_planes(planes, SCALE[0], SCALE[1]))
    case['translated'] = _jsonable(bg.translate_planes(planes, DELTA))
    case['plane_json'] = [bg._plane_to_json(p) for p in planes]
    if convex.is_valid and len(convex.verts) <= bg.MAX_HULL_POINTS:
        case['hull'] = _jsonable(bg.convex_hull_planes(convex.verts))
    return case


def _synthetic():
    box = lambda pos, size: bg.box_planes(pos, size)          # noqa: E731
    clipped = bg.clip_planes(box((0, 0, 0), (64, 64, 64)),
                             np.array([1.0, 1.0, 0.0]) / math.sqrt(2), 20.0)
    wedge_n = np.array([0.0, 1.0, 0.06])
    wedge_n = wedge_n / np.linalg.norm(wedge_n)
    slab_n = np.array([0.0, 1.0, 1e-3])
    slab_n = slab_n / np.linalg.norm(slab_n)
    slab = bg.clip_planes(bg.clip_planes(box((0, 0, 0), (256, 256, 256)), slab_n, 10.0), -slab_n, 9.0)
    cases = [
        ('box', box((0, 0, 0), (64, 64, 64))),
        ('box_offcentre', box((300, -120, 75), (128, 16, 48))),
        ('tetrahedron', [bg.make_plane((-1, 0, 0), (0, 0, 0)), bg.make_plane((0, -1, 0), (0, 0, 0)),
                         bg.make_plane((0, 0, -1), (0, 0, 0)), bg.make_plane((1, 1, 1), (64, 0, 0))]),
        ('clipped_once', clipped),
        ('clipped_twice', bg.clip_planes(clipped, np.array([0.0, 1.0, 1.0]) / math.sqrt(2), 18.0)),
        ('acute_wedge', bg.clip_planes(box((0, 0, 0), (512, 64, 512)), wedge_n, 2.0)),
        ('tiny', box((0, 0, 0), (0.05, 0.05, 0.05))),
        ('huge', box((0, 0, 0), (16384, 16384, 16384))),
        ('thin_slab', box((0, 0, 0), (2048, 1.0, 2048))),
        ('near_parallel_slab', slab),
        ('rotated', bg.rotate_planes(box((0, 0, 0), (64, 64, 64)), 37.0, (0.0, 1.0, 0.0), (0, 0, 0))),
        ('rotated_offaxis', bg.rotate_planes(box((0, 0, 0), (96, 32, 64)), 23.0,
                                             (0.3, 1.0, -0.6), (12, 0, 5))),
        ('scaled', bg.scale_planes(box((0, 0, 0), (64, 64, 64)), (3.0, 0.5, 1.25), (10.0, 0.0, -4.0))),
        ('empty', []),
        ('single', [bg.make_plane((0, 1, 0), (0, 0, 0))]),
    ]
    rng = np.random.default_rng(20261211)
    for k in range(16):
        radius = float(rng.uniform(8.0, 400.0))
        planes = list(box((0, 0, 0), (radius * 4,) * 3))
        for _ in range(int(rng.integers(3, 10))):
            n = rng.normal(size=3)
            n = n / np.linalg.norm(n)
            planes.append(bg.make_plane(n, n * radius))
        cases.append(('random_%d' % k, planes))
    return cases


def _write(name, cases):
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), 'w', encoding='utf-8') as handle:
        json.dump({'generator': 'fio-rs/diff/python/test_emit_geometry_fixtures.py',
                   'cases': cases}, handle)


def test_emit_shipped_angled_brushes():
    written = 0
    for path in sorted(glob.glob(os.path.join(REPO, 'maps', '*.json'))):
        with open(path, encoding='utf-8') as handle:
            level = json.load(handle)
        cases = []
        for index, brush in enumerate(level.get('brushes') or []):
            if not isinstance(brush, dict) or not bg.brush_has_geometry(brush):
                continue
            cases.append(_case('%s#%d:%s' % (os.path.basename(path), index, brush.get('id')),
                               brush['geometry']['planes']))
        if cases:
            _write('map_' + os.path.splitext(os.path.basename(path))[0] + '.json', cases)
            written += len(cases)
    assert written > 0


def test_emit_synthetic_cases():
    _write('synthetic.json', [_case(name, planes) for name, planes in _synthetic()])
