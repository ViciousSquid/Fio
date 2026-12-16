"""Emit the collision-mesh fixtures: every shipped model's collision
geometry as Python reads, simplifies, places and saves it.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_collision_fixtures.py [--dump <model>]

For each model under `assets/models/` (loose or in a `.fiopak`), through
the real `engine.logic_collision.LogicCollision` (no Qt):

* `mesh`: `_model_file_mesh` -- `(vertices, triangles)` in the model's space;
* `simple_collision`: the source ('file', 'generated', 'unusable', 'none')
  and the candidate `SimpleMesh` (`engine.collision_simplify.simplify`, or
  the collision file's `pieces_mesh`): its arrays, boxes, buried share and
  pieces and feature edges (the preview's outline);
* `placed`: `compute_model_collision_mesh` at two Prop transforms, of the
  model's own triangles and of the simplified mesh (corners and normals);
* `hull`: `engine.collision_file.pieces_mesh` of the candidate's pieces;
* `saved`: the text `save_pieces` writes for them.

Arrays are compared by SHA-256 of their little-endian bytes (float64 /
int64), scalars exactly. The collision files shipped beside models
(`*.collision.json`) are also read whole, made into piece brushes at a
turned Prop and taken back (`pieces`).

`--dump <model>` writes that model's arrays in full to the scratch file
named by `FIO_DUMP` (default /tmp/collision_dump.json) for debugging.

Writes `fio-rs/diff/fixtures/collision/models.json`; read by
`fio-rs/crates/fio-diff/tests/collision.rs`.
"""
import hashlib, json, os, sys, types
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO)

import numpy as np

OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'collision')

#: Prop transforms the placed meshes are built at: (pos, rotation, scale).
TRANSFORMS = [
    ([100.5, -3.25, 7.0], [12.5, 37.0, -8.0], [1.25, 0.8, 1.1]),
    ([-64.0, 16.0, 300.0], [0.0, 90.0, 0.0], [1.0, 1.0, 1.0]),
]


def sha(a, dtype):
    return hashlib.sha256(np.ascontiguousarray(np.asarray(a), dtype=dtype).tobytes()).hexdigest()


def f8(a):
    return sha(a, '<f8')


def i8(a):
    return sha(a, '<i8')


def models():
    from engine.asset_archives import pack_assets
    found = set()
    for paths in pack_assets('assets/models/').values():
        found.update(p for p in paths if p.lower().endswith(('.obj', '.glb')))
    for top, _dirs, files in os.walk(os.path.join('assets', 'models')):
        for f in files:
            if f.lower().endswith(('.obj', '.glb')):
                found.add(os.path.join(top, f).replace('\\', '/'))
    return sorted(p[len('assets/models/'):] for p in found)


def simple_record(mesh):
    if mesh is None:
        return None
    pieces = np.concatenate([np.asarray(p, dtype=np.float64).reshape(-1, 3) for p in mesh.pieces]) \
        if mesh.pieces else np.zeros((0, 3))
    return {
        'nv': len(mesh.vertices), 'nt': len(mesh.triangles),
        'v': f8(mesh.vertices), 't': i8(mesh.triangles),
        'boxes': mesh.boxes, 'buried': float(mesh.buried),
        'pieces': [len(p) for p in mesh.pieces], 'p': f8(pieces),
        'fe': i8(mesh.feature_edges()),
    }


def placed_record(lc, rel, mesh=None):
    out = []
    for pos, rot, scale in TRANSFORMS:
        lc._built_mesh = None
        tris = lc.compute_model_collision_mesh(rel, pos, scale, rot, mesh=mesh)
        if tris is None:
            out.append(None)
            continue
        _list, corners, normals = lc._built_mesh
        bounds = lc.compute_mesh_bounds(tris)
        out.append({'n': len(corners), 'c': f8(corners), 'nrm': f8(normals),
                    'bounds': [list(bounds[0]), list(bounds[1])]})
    return out


def model_record(lc, rel):
    from engine import collision_file as cf
    rec = {'path': rel}
    m = lc._model_file_mesh(rel)
    rec['mesh'] = None if m is None else {
        'nv': len(m[0]), 'nt': len(m[1]), 'v': f8(m[0]), 't': i8(m[1])}
    mesh, source, cand = lc.simple_collision(rel)
    rec['source'] = source
    rec['used'] = mesh is not None
    rec['cand'] = simple_record(cand)
    rec['placed'] = placed_record(lc, rel) if m is not None else None
    rec['placed_simple'] = placed_record(lc, rel, mesh=cand) if cand is not None else None
    if cand is not None and cand.pieces:
        hull = cf.pieces_mesh(cand.pieces)
        rec['hull'] = simple_record(hull)
        rec['saved'] = saved_text(rel, cand.pieces)
    return rec


def saved_text(rel, pieces):
    from engine import collision_file as cf
    import tempfile
    record = {
        'version': cf.VERSION,
        'model': os.path.basename(cf.resolved_model_path(rel)),
        'pieces': [{'points': [[round(float(v), 4) for v in point] for point in piece]}
                   for piece in pieces],
    }
    # What save_pieces writes (json.dump with indent=1).
    text = json.dumps(record, indent=1)
    return hashlib.sha256(text.encode('utf-8')).hexdigest()


class FakeThing:
    def __init__(self, pos, rotation, scale, pid):
        self.pos = list(pos)
        self.properties = {'rotation': list(rotation), 'scale': scale, 'id': pid}


def file_records(lc):
    """The collision files shipped beside models: read, made into brushes
    at Props (turned and not), taken back."""
    from engine import collision_file as cf
    out = []
    for top, _dirs, files in os.walk(os.path.join('assets', 'models')):
        for f in sorted(files):
            if not f.endswith(cf.SUFFIX):
                continue
            rel = os.path.join(top, f).replace('\\', '/')[len('assets/models/'):]
            model = rel[:-len(cf.SUFFIX)] + '.obj'
            pieces = cf.load_pieces(model)
            rec = {'model': model, 'collision_path': cf.collision_path(model),
                   'pieces': None if pieces is None else [p.tolist() for p in pieces]}
            if pieces:
                mesh = cf.pieces_mesh(pieces)
                rec['mesh'] = {'v': mesh.vertices.tolist(), 't': mesh.triangles.tolist(),
                               'pieces': [p.tolist() for p in mesh.pieces]}
                props = []
                for k, (pos, rot, scale) in enumerate(TRANSFORMS + [([5.0, 0.0, -2.0], [0, 0, 0], 2.0)]):
                    thing = FakeThing(pos, rot, scale, 'prop-%d' % k)
                    brushes = []
                    for n, piece in enumerate(pieces, 1):
                        b = cf.piece_brush(cf.to_world(piece, thing), thing, name='chair collision %d' % n)
                        brushes.append(b)
                    back = cf.brushes_to_pieces([b for b in brushes if b is not None], thing)
                    props.append({'pos': pos, 'rotation': rot, 'scale': scale, 'id': 'prop-%d' % k,
                                  'brushes': [strip(b) for b in brushes],
                                  'back': [p.tolist() for p in back]})
                rec['props'] = props
            out.append(rec)
    return out


def strip(brush):
    """A piece brush as saved (no private keys)."""
    if brush is None:
        return None
    return {k: v for k, v in brush.items() if not str(k).startswith('_')}


def main():
    from engine.asset_archives import prepare_asset_archives
    from engine.logic_collision import LogicCollision
    prepare_asset_archives(REPO)
    lc = LogicCollision(types.SimpleNamespace(package=None))
    if '--dump' in sys.argv:
        rel = sys.argv[sys.argv.index('--dump') + 1]
        m = lc._model_file_mesh(rel)
        mesh, source, cand = lc.simple_collision(rel)
        dump = {'v': m[0].tolist(), 't': m[1].tolist(), 'source': source}
        if cand is not None:
            dump['cand'] = {'v': cand.vertices.tolist(), 't': cand.triangles.tolist(),
                            'pieces': [np.asarray(p).tolist() for p in cand.pieces],
                            'boxes': cand.boxes, 'buried': cand.buried}
        with open(os.environ.get('FIO_DUMP', '/tmp/collision_dump.json'), 'w') as f:
            json.dump(dump, f)
        return
    os.makedirs(OUT, exist_ok=True)
    recs = []
    for rel in models():
        recs.append(model_record(lc, rel))
    doc = {'transforms': TRANSFORMS, 'models': recs, 'files': file_records(lc)}
    with open(os.path.join(OUT, 'models.json'), 'w') as f:
        json.dump(doc, f, indent=0)
    counts = {}
    for r in recs:
        counts[r['source']] = counts.get(r['source'], 0) + 1
    print(len(recs), 'models', counts)


main()
sys.stdout.flush()
os._exit(0)
