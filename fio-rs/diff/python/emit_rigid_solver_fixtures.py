"""Emit function-level fixtures for the rigid-body solver's Rust port.

    python fio-rs/diff/python/emit_rigid_solver_fixtures.py

Writes ``fio-rs/diff/fixtures/rigid_solver/*.json``, read by
``fio-rs/crates/fio-diff/tests/rigid_solver.rs``. Each file holds cases of
one or a few functions of ``engine/physics/rigid.py``: the inputs (bodies'
rows, contacts, a grid's brushes), which of Python's two paths ran (the
scalar ``*_small`` loop or NumPy, forced through the ``*_VECTOR_FROM``
thresholds), and every array the function wrote. Bodies and contacts are
deterministic pseudo-random scenes: boxes, cylinders and balls on a floor,
stacked, side by side, overlapping, meeting; awake, asleep and fixed.

The script also checks the facts the port relies on and stops if this
machine's NumPy disagrees: the einsum / norm / matmul summation orders, and
the table of ``np.power(n, 0.75)`` values (``solve.rs``' ``NUMPY_POW_075``).
"""
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO)
sys.path.insert(0, REPO)

import numpy as np  # noqa: E402
from types import SimpleNamespace  # noqa: E402

from engine.physics import rigid  # noqa: E402
from engine.physics.rigid import BOX, CYLINDER, SPHERE  # noqa: E402
from engine.spatial_grid import SpatialGrid  # noqa: E402

OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'rigid_solver')
DT = 1.0 / 30.0

# -- the numerics the port assumes ------------------------------------------


def check_numerics():
    rng = np.random.default_rng(11)
    a, b = rng.normal(size=(500, 3)), rng.normal(size=(500, 3))
    got = np.einsum('ij,ij->i', a, b)
    want = [((x[0] * y[0] + x[2] * y[2]) + x[1] * y[1]) for x, y in zip(a.tolist(), b.tolist())]
    assert got.tolist() == want, 'einsum contiguous order'
    r = rng.normal(size=(500, 3, 3))
    got = np.einsum('nji,nj->ni', r, a)
    want = [[((0.0 + m[0][i] * v[0]) + m[1][i] * v[1]) + m[2][i] * v[2] for i in range(3)]
            for m, v in zip(r.tolist(), a.tolist())]
    assert got.tolist() == want, 'einsum strided order'
    got = np.linalg.norm(a, axis=1)
    assert got.tolist() == [math.sqrt(x * x + y * y + z * z) for x, y, z in a.tolist()], 'norm'
    around = np.stack((np.cos(np.arange(16) * np.pi / 8.0), np.sin(np.arange(16) * np.pi / 8.0)), 1)
    for m in (1, 3):
        rel = rng.normal(size=(m, 2)) * 30
        got = (rel @ around.T).tolist()
        for i in range(m):
            for j in range(16):
                r0, r1 = rel[i].tolist()
                a0, a1 = around[j].tolist()
                want = math.fma(r0, a0, r1 * a1) if m == 1 else math.fma(r1, a1, r0 * a0)
                assert got[i][j] == want, 'matmul order'
    # The power table solve.rs carries.
    table = {}
    counts = np.arange(1, 1025)
    p = np.maximum(counts, 1) ** rigid.SHARE_POWER
    for c, v in zip(counts.tolist(), p.tolist()):
        if v != math.pow(float(c), rigid.SHARE_POWER):
            table[c] = v
    src = open(os.path.join(REPO, 'fio-rs', 'crates', 'fio-physics', 'src', 'rigid', 'solve.rs')).read()
    import struct
    for c, v in table.items():
        bits = struct.unpack('<Q', struct.pack('<d', v))[0]
        assert '(%d, 0x%016x)' % (c, bits) in src, 'NUMPY_POW_075 lacks %d' % c
    return len(table)


# -- scenes ------------------------------------------------------------------

BRUSHES = [
    {'pos': [0.0, -50.0, 0.0], 'size': [4000.0, 100.0, 4000.0]},      # the floor
    {'pos': [900.0, 20.0, 900.0], 'size': [200.0, 40.0, 200.0]},      # a step, away
]


def grid_of(brushes):
    g = SpatialGrid(cell_size=512.0)
    g.populate([dict(b, is_trigger=False) for b in brushes])
    return g


def quat_about(axis, degrees):
    axis = np.asarray(axis, float)
    axis = axis / np.linalg.norm(axis)
    h = math.radians(degrees) * 0.5
    return [math.cos(h)] + (axis * math.sin(h)).tolist()


def rand_q(rng, tilt):
    """A turn about y (any) then a tilt of up to *tilt* degrees."""
    yaw = quat_about([0, 1, 0], float(rng.uniform(0, 360)))
    lean = quat_about(rng.normal(size=3), float(rng.uniform(0, tilt)))
    q = rigid.qmul(np.array(lean), np.array(yaw))
    return (q / np.linalg.norm(q)).tolist()


def make_bodies(specs):
    n = len(specs)
    kind = np.array([s['kind'] for s in specs], dtype=np.int64)
    half = np.array([s['half'] for s in specs], dtype=float)
    mass = np.array([s.get('mass', 20.0) for s in specs], dtype=float)
    return SimpleNamespace(
        kind=kind, half=half,
        position=np.array([s['pos'] for s in specs], dtype=float),
        orientation=np.array([s.get('q', (1.0, 0.0, 0.0, 0.0)) for s in specs], dtype=float),
        velocity=np.array([s.get('v', (0.0, 0.0, 0.0)) for s in specs], dtype=float),
        spin=np.array([s.get('w', (0.0, 0.0, 0.0)) for s in specs], dtype=float),
        inv_mass=1.0 / mass, inv_moments=1.0 / rigid.inertia(kind, half, mass),
        friction=np.array([s.get('friction', 0.55) for s in specs], dtype=float),
        restitution=np.array([s.get('e', 0.0) for s in specs], dtype=float),
        falls=np.array([s.get('falls', True) for s in specs], dtype=bool),
        damping=np.full(n, 0.08), spin_damping=np.full(n, rigid.ANGULAR_DAMPING),
        moves=np.array([s.get('moves', True) for s in specs], dtype=bool),
        solid=np.array([s.get('solid', True) for s in specs], dtype=bool),
        fixed=np.array([s.get('fixed', False) for s in specs], dtype=bool),
        awake=np.array([s.get('awake', True) for s in specs], dtype=bool),
        still=np.array([s.get('still', 0.0) for s in specs], dtype=float),
        coarse=np.zeros(n, dtype=bool), meshes=None)


def copy_bodies(b):
    return SimpleNamespace(**{k: (v.copy() if isinstance(v, np.ndarray) else v)
                              for k, v in vars(b).items()})


COLUMNS = ('kind', 'half', 'position', 'orientation', 'velocity', 'spin', 'inv_mass',
           'inv_moments', 'friction', 'restitution', 'falls', 'damping', 'spin_damping',
           'moves', 'solid', 'fixed', 'awake', 'still', 'coarse')


def dump_bodies(b):
    return {k: getattr(b, k).tolist() for k in COLUMNS}


SHAPES = {BOX: lambda rng: [float(rng.uniform(8, 24)), float(rng.uniform(8, 24)), float(rng.uniform(8, 24))],
          CYLINDER: lambda rng: [23.0, float(rng.uniform(15, 33)), 23.0],
          SPHERE: lambda rng: [float(rng.uniform(6, 14))] * 3}


def scene(rng, n, tilt=6.0, speed=40.0, spread=None, kinds=(BOX, BOX, CYLINDER, SPHERE),
          sleepy=0.2, fixed=0.1, mixed=True):
    """*n* bodies in piles: each on the floor (a little into it), or on
    the one before (a little into it), or beside it, touching."""
    specs = []
    spread = spread or 60.0 * math.sqrt(n)
    for i in range(n):
        k = kinds[int(rng.integers(len(kinds)))]
        h = SHAPES[k](rng)
        q = rand_q(rng, tilt) if k != SPHERE else rand_q(rng, 180.0)
        if k == CYLINDER and rng.uniform() < 0.4:            # on its side
            q = rigid.qmul(np.array(quat_about([1, 0, 0], 90.0 + float(rng.uniform(-tilt, tilt)))),
                           np.array(q)).tolist()
        place = rng.uniform()
        if specs and place < 0.35:                            # on the one before
            p = specs[-1]
            top = p['pos'][1] + max(p['half'])
            pos = [p['pos'][0] + float(rng.uniform(-6, 6)), top + max(h) - float(rng.uniform(0.1, 1.5)),
                   p['pos'][2] + float(rng.uniform(-6, 6))]
        elif specs and place < 0.6:                           # beside it
            p = specs[-1]
            gap = max(p['half']) + max(h) - float(rng.uniform(0.1, 2.0))
            ang = float(rng.uniform(0, 2 * math.pi))
            pos = [p['pos'][0] + gap * math.cos(ang), p['pos'][1] + float(rng.uniform(-3, 3)),
                   p['pos'][2] + gap * math.sin(ang)]
        else:
            low = min(h) if k != SPHERE else h[0]
            pos = [float(rng.uniform(-spread, spread)), low - float(rng.uniform(-0.5, 1.5)),
                   float(rng.uniform(-spread, spread))]
        spec = dict(kind=k, half=h, pos=pos, q=q,
                    v=(rng.normal(size=3) * speed).tolist(),
                    w=(rng.normal(size=3) * 2.0).tolist(),
                    mass=float(rng.uniform(5, 60)), friction=float(rng.uniform(0.2, 0.9)),
                    e=float(rng.choice([0.0, 0.0, 0.3, 0.6])))
        if mixed:
            r = rng.uniform()
            if r < sleepy:
                spec.update(awake=False, v=[0.0] * 3, w=[0.0] * 3)
            elif r < sleepy + fixed:
                spec.update(fixed=True)
            elif r < sleepy + fixed + 0.05:
                spec.update(moves=False)
        specs.append(spec)
    return specs


def contacts_of(b, grid, h=DT, up=None):
    """What a substep finds: the bodies' points in the world, then body
    pairs (their contacts, balls turned the way they met)."""
    rot = rigid.qmat(b.orientation)
    rows = np.flatnonzero(b.solid)
    owner, local = rigid._points(b.kind, b.half, rot, rows, up)
    world = b.position[owner] + np.einsum('nij,nj->ni', rot[owner], local)
    before = world - b.velocity[owner] * h
    depth, normal = rigid.world_contacts(grid, world, before, centres=b.position[owner])
    hit = np.flatnonzero(depth > 0.0)
    body = [owner[hit]]
    other = [np.full(len(hit), -1)]
    point = [world[hit]]
    nrm = [normal[hit]]
    dep = [depth[hit]]
    radius = np.linalg.norm(b.half, axis=1)
    a, bb = rigid.body_pairs(b.position - radius[:, None], b.position + radius[:, None],
                             b.solid & b.awake, b.solid)
    if len(a):
        everyone = np.unique(np.concatenate((a, bb)))
        o_all, l_all = rigid._points(b.kind, b.half, rot, everyone, up)
        w_all = b.position[o_all] + np.einsum('nij,nj->ni', rot[o_all], l_all)
        cb, co, cp, cn, cd = rigid._pair_contacts(b.kind, b.half, b.position, rot, o_all, w_all, a, bb)
        cn = rigid._balls_met(b.kind, b.half, b.position, b.velocity, cb, co, cn, h, up)
        body.append(cb)
        other.append(co)
        point.append(cp)
        nrm.append(cn)
        dep.append(cd)
    return (np.concatenate(body), np.concatenate(other), np.concatenate(point),
            np.concatenate(nrm), np.concatenate(dep))


def dump_contacts(c):
    body, other, point, normal, depth = c
    return {'body': body.tolist(), 'other': other.tolist(), 'point': point.tolist(),
            'normal': normal.tolist(), 'depth': depth.tolist()}


class Forced:
    """Set a module threshold for a while (which path runs)."""

    def __init__(self, **values):
        self.values = values

    def __enter__(self):
        self.old = {k: getattr(rigid, k) for k in self.values}
        for k, v in self.values.items():
            setattr(rigid, k, v)

    def __exit__(self, *exc):
        for k, v in self.old.items():
            setattr(rigid, k, v)


class ArcsinWatch:
    """Wrap rigid's ``np`` so ``np.arcsin`` notes whether NumPy's answer
    is libm's (``math.asin``) for every argument."""

    def __init__(self):
        self.differs = 0
        self.calls = 0

    def __enter__(self):
        watch = self

        class Proxy:
            def __getattr__(self, name):
                return getattr(np, name)

            @staticmethod
            def arcsin(x):
                out = np.arcsin(x)
                watch.calls += 1
                for xi, oi in zip(np.ravel(x).tolist(), np.ravel(out).tolist()):
                    if math.asin(xi) != oi:
                        watch.differs += 1
                return out

        self.old = rigid.np
        rigid.np = Proxy()
        return self

    def __exit__(self, *exc):
        rigid.np = self.old


class SidesWatch:
    """Note whether ``world_contacts(..., sides=True)`` found any side
    contact (the Rust port has none yet)."""

    def __init__(self):
        self.seconds = 0

    def __enter__(self):
        watch, real = self, rigid.world_contacts

        def wrapped(*args, **kw):
            out = real(*args, **kw)
            if kw.get('sides'):
                watch.seconds += len(out[2][0])
            return out

        self.real = real
        rigid.world_contacts = wrapped
        return self

    def __exit__(self, *exc):
        rigid.world_contacts = self.real


def write(name, doc):
    path = os.path.join(OUT, name)
    with open(path, 'w') as f:
        json.dump(doc, f, separators=(',', ':'))
    print(name, os.path.getsize(path), 'bytes')


# -- the fixtures ---------------------------------------------------------------

def emit_turn(rng):
    cases = []
    for n, dt in ((3, DT), (7, 1.0), (30, DT / 4), (40, 1.0), (5, 0.0), (200, DT)):
        q = np.array([rand_q(rng, 180.0) for _ in range(n)])
        spin = rng.normal(size=(n, 3)) * rng.choice([0.0, 0.01, 3.0, 40.0], size=(n, 1))
        for vector in (False, True):
            with Forced(QUAT_VECTOR_FROM=0 if vector else 10 ** 9):
                out = rigid.turn(q.copy(), spin, dt)
            cases.append({'q': q.tolist(), 'spin': spin.tolist(), 'dt': dt, 'vector': vector,
                          'out': np.asarray(out).tolist()})
    write('turn.json', {'cases': cases})


def emit_pairs(rng):
    cases = []
    for n, frac in ((30, 0.1), (30, 0.8), (60, 0.05), (12, 1.0), (40, 0.3)):
        c = rng.uniform(-200, 200, size=(n, 3))
        r = rng.uniform(5, 40, size=(n, 1)) * rng.choice([1.0, 1.0, 1.0, 8.0], size=(n, 1))
        lo, hi = c - r, c + r
        lo[:3, 0] = lo[3, 0]                               # equal starts
        cand = rng.uniform(size=n) < frac
        others = rng.uniform(size=n) < 0.9
        a, b = rigid.body_pairs(lo, hi, cand, others)
        cases.append({'lo': lo.tolist(), 'hi': hi.tolist(), 'candidates': cand.tolist(),
                      'others': others.tolist(), 'a': a.tolist(), 'b': b.tolist()})
    write('body_pairs.json', {'cases': cases})


LEDGES = [0, 0]   # ledge edges bisected, crossed-edge contacts made


def count_ledges():
    real_ledge, real_support = rigid._ledge, rigid._support

    def ledge(test, n):
        LEDGES[0] += n
        return real_ledge(test, n)

    def support(kind, half, position, rotation, n):
        LEDGES[1] += len(kind)
        return real_support(kind, half, position, rotation, n)

    rigid._ledge, rigid._support = ledge, support
    return real_ledge, real_support


def emit_pair_contacts(rng, grid):
    real = count_ledges()
    scenes, axes, supports, overlaps = [], [], [], []
    for n, tilt in ((6, 4.0), (12, 10.0), (20, 25.0), (16, 0.0), (10, 90.0)):
        b = make_bodies(scene(rng, n, tilt=tilt, mixed=False))
        rot = rigid.qmat(b.orientation)
        radius = np.linalg.norm(b.half, axis=1)
        a, bb = rigid.body_pairs(b.position - radius[:, None], b.position + radius[:, None],
                                 np.ones(n, bool), np.ones(n, bool))
        everyone = np.unique(np.concatenate((a, bb))) if len(a) else np.empty(0, np.int64)
        o_all, l_all = rigid._points(b.kind, b.half, rot, everyone)
        w_all = b.position[o_all] + np.einsum('nij,nj->ni', rot[o_all], l_all)
        out = rigid._pair_contacts(b.kind, b.half, b.position, rot, o_all, w_all, a, bb)
        normal, depth = rigid._pair_axis(b.kind, b.half, b.position, rot, a, bb) if len(a) else \
            (np.empty((0, 3)), np.empty(0))
        doc = {'bodies': dump_bodies(b), 'owner': o_all.tolist(), 'world': w_all.tolist(),
               'a': a.tolist(), 'b': bb.tolist(), 'contacts': dump_contacts(out),
               'axis_normal': normal.tolist(), 'axis_depth': depth.tolist()}
        # balls_met over those contacts: one substep for all, one each, an up each.
        v = b.velocity
        h_each = rng.choice([DT, DT / 2, DT / 4], size=n)
        ups = rng.normal(size=(n, 3)) * 0.1 + np.array([0.0, 1.0, 0.0])
        ups /= np.linalg.norm(ups, axis=1, keepdims=True)
        doc['balls'] = {
            'h_each': h_each.tolist(), 'up': ups.tolist(),
            'one': rigid._balls_met(b.kind, b.half, b.position, v, out[0], out[1], out[2 + 1], DT).tolist(),
            'each': rigid._balls_met(b.kind, b.half, b.position, v, out[0], out[1], out[3], h_each).tolist(),
            'up_one': rigid._balls_met(b.kind, b.half, b.position, v, out[0], out[1], out[3], DT, ups).tolist(),
        }
        scenes.append(doc)
        # Supports along random directions.
        dirs = rng.normal(size=(n, 3))
        dirs /= np.linalg.norm(dirs, axis=1, keepdims=True)
        dirs[0] = [0.0, 1.0, 0.0]
        supports.append({'bodies': dump_bodies(b), 'n': dirs.tolist(),
                         'out': rigid._support(b.kind, b.half, b.position, rot, dirs).tolist()})
        # The player's box against the bodies, both paths.
        centre = (b.position.mean(axis=0) + rng.normal(size=3) * 10).tolist()
        box_half = [16.0, 36.0, 16.0]
        for small in (True, False):
            with Forced(OVERLAP_VECTOR_FROM=10 ** 9 if small else 0):
                nn, dd = rigid.overlap_box(b.kind, b.half, b.position, rot, np.array(centre), box_half)
            overlaps.append({'bodies': dump_bodies(b), 'centre': centre, 'box_half': box_half,
                             'small': small, 'normal': nn.tolist(), 'depth': dd.tolist()})
    # A box half over another's edge (ledges); two boxes edge across edge
    # (neither's corner in the other: a crossed-edge contact).
    for specs, a, bb in (
            ([dict(kind=BOX, half=[10.0] * 3, pos=[0.0, 10.0, 0.0]),
              dict(kind=BOX, half=[10.0] * 3, pos=[14.0, 29.5, 1.0], q=quat_about([0, 1, 0], 3.0)),
              dict(kind=CYLINDER, half=[23.0, 20.0, 23.0], pos=[100.0, 20.0, 0.0]),
              dict(kind=BOX, half=[12.0, 8.0, 12.0], pos=[118.0, 47.6, 0.0])],
             [0, 2], [1, 3]),
            ([dict(kind=BOX, half=[10.0] * 3, pos=[0.0, 10.0, 0.0], q=quat_about([0, 0, 1], 45.0)),
              dict(kind=BOX, half=[10.0] * 3, pos=[0.0, 38.0, 0.0], q=quat_about([1, 0, 0], 45.0))],
             [0], [1])):
        b = make_bodies(specs)
        rot = rigid.qmat(b.orientation)
        a, bb = np.array(a), np.array(bb)
        everyone = np.unique(np.concatenate((a, bb)))
        o_all, l_all = rigid._points(b.kind, b.half, rot, everyone)
        w_all = b.position[o_all] + np.einsum('nij,nj->ni', rot[o_all], l_all)
        ledges0 = LEDGES[0]
        out = rigid._pair_contacts(b.kind, b.half, b.position, rot, o_all, w_all, a, bb)
        print('special pair scene:', len(out[0]), 'contacts,', LEDGES[0] - ledges0, 'ledge edges')
        n = len(specs)
        normal, depth = rigid._pair_axis(b.kind, b.half, b.position, rot, a, bb)
        scenes.append({'bodies': dump_bodies(b), 'owner': o_all.tolist(), 'world': w_all.tolist(),
                       'a': a.tolist(), 'b': bb.tolist(), 'contacts': dump_contacts(out),
                       'axis_normal': normal.tolist(), 'axis_depth': depth.tolist(),
                       'balls': {'h_each': [DT] * n, 'up': np.tile([0.0, 1.0, 0.0], (n, 1)).tolist(),
                                 'one': out[3].tolist(), 'each': out[3].tolist(), 'up_one': out[3].tolist()}})
    # Balls meeting head on and dead on top of each other.
    specs = [dict(kind=SPHERE, half=[10.0] * 3, pos=[0.0, 10.0, 0.0], v=[50.0, 0.0, 3.0]),
             dict(kind=SPHERE, half=[10.0] * 3, pos=[19.0, 10.5, 2.0], v=[-50.0, 0.0, 0.0]),
             dict(kind=SPHERE, half=[8.0] * 3, pos=[0.0, 27.5, 0.0]),
             dict(kind=SPHERE, half=[8.0] * 3, pos=[-300.0, 8.0, 5.0]),
             dict(kind=SPHERE, half=[8.0] * 3, pos=[-300.0, 23.5, 5.0])]
    b = make_bodies(specs)
    rot = rigid.qmat(b.orientation)
    a, bb = np.array([0, 0, 3]), np.array([1, 2, 4])
    o_all, l_all = rigid._points(b.kind, b.half, rot, np.arange(5))
    w_all = b.position[o_all] + np.einsum('nij,nj->ni', rot[o_all], l_all)
    out = rigid._pair_contacts(b.kind, b.half, b.position, rot, o_all, w_all, a, bb)
    ups = np.tile([0.0, 1.0, 0.0], (5, 1))
    scenes.append({'bodies': dump_bodies(b), 'owner': o_all.tolist(), 'world': w_all.tolist(),
                   'a': a.tolist(), 'b': bb.tolist(), 'contacts': dump_contacts(out),
                   'axis_normal': rigid._pair_axis(b.kind, b.half, b.position, rot, a, bb)[0].tolist(),
                   'axis_depth': rigid._pair_axis(b.kind, b.half, b.position, rot, a, bb)[1].tolist(),
                   'balls': {'h_each': [DT] * 5, 'up': ups.tolist(),
                             'one': rigid._balls_met(b.kind, b.half, b.position, b.velocity, out[0], out[1], out[3], DT).tolist(),
                             'each': rigid._balls_met(b.kind, b.half, b.position, b.velocity, out[0], out[1], out[3], np.full(5, DT)).tolist(),
                             'up_one': rigid._balls_met(b.kind, b.half, b.position, b.velocity, out[0], out[1], out[3], DT, ups).tolist()}})
    rigid._ledge, rigid._support = real
    print('pair contacts: %d ledge edges bisected, %d crossed-edge supports' % (LEDGES[0], LEDGES[1]))
    write('pair_contacts.json', {'scenes': scenes, 'supports': supports, 'overlaps': overlaps})


def along_of(c, ups, mode):
    body, other, _p, normal, _d = c
    if mode == 'none':
        return None
    own = np.einsum('ij,ij->i', normal, ups[body])
    if mode == 'one':
        return own
    return np.stack((own, np.einsum('ij,ij->i', normal, ups[np.where(other >= 0, other, body)])), axis=1)


def emit_solve(rng, grid):
    solves, separates, closings = [], [], []
    plans = [(3, 'none'), (6, 'none'), (10, 'one'), (14, 'two'), (30, 'none'), (40, 'two'),
             (5, 'none'), (24, 'none')]
    for k, (n, mode) in enumerate(plans):
        kinds = (BOX,) if k == 6 else (BOX, BOX, CYLINDER, SPHERE)
        specs = scene(rng, n, kinds=kinds, tilt=8.0, speed=60.0 if k % 2 else 15.0)
        if k == 0:                                     # world contacts only
            for s in specs:
                s['pos'][0] += 400.0 * specs.index(s)
        if k == 7:                                     # fast: bounces
            for s in specs:
                s['v'] = [0.0, -300.0, 0.0]
                s['e'] = 0.5
        b = make_bodies(specs)
        c = contacts_of(b, grid)
        if not len(c[0]):
            continue
        ups = rng.normal(size=(n, 3)) * 0.2 + np.array([0.0, 1.0, 0.0])
        ups /= np.linalg.norm(ups, axis=1, keepdims=True)
        along = along_of(c, ups, mode)
        rot = rigid.qmat(b.orientation)
        closings.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c),
                         'out': rigid._closing(b, c[0], c[1], c[2], c[3]).tolist()})
        for vector in (False, True):
            bb = copy_bodies(b)
            with Forced(SOLVE_VECTOR_FROM=0 if vector else 10 ** 9):
                speed = rigid._solve(bb, rot, c[0], c[1], c[2], c[3], along)
            solves.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'vector': vector,
                           'along': None if along is None else along.tolist(),
                           'velocity': bb.velocity.tolist(), 'spin': bb.spin.tolist(),
                           'speed': np.asarray(speed).tolist()})
            bb = copy_bodies(b)
            with Forced(SEPARATE_VECTOR_FROM=0 if vector else 10 ** 9):
                left = rigid._separate(bb, rot, c[0], c[1], c[2], c[3], c[4], along)
            separates.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'vector': vector,
                              'along': None if along is None else along.tolist(),
                              'position': bb.position.tolist(), 'orientation': bb.orientation.tolist(),
                              'left': np.asarray(left).tolist()})
        print('solve scene', n, 'bodies', len(c[0]), 'contacts', int((c[1] >= 0).sum()), 'between bodies')
    # Counts where NumPy's power is not libm's (10, 26 contacts on a body).
    specs = [dict(kind=BOX, half=[12.0, 10.0, 14.0], pos=[0.0, 9.0, 0.0], q=rand_q(rng, 3.0),
                  v=[3.0, -20.0, 1.0], w=[0.2, 0.1, -0.3]),
             dict(kind=BOX, half=[10.0] * 3, pos=[200.0, 8.0, 0.0], q=rand_q(rng, 3.0),
                  v=[-5.0, -70.0, 2.0], w=[0.0, 0.5, 0.0])]
    b = make_bodies(specs)
    body = np.array([0] * 26 + [1] * 10)
    other = np.full(36, -1)
    point = b.position[body] + rng.uniform(-9, 9, size=(36, 3)) - np.array([0.0, 8.0, 0.0])
    normal = rng.normal(size=(36, 3)) * 0.1 + np.array([0.0, 1.0, 0.0])
    normal /= np.linalg.norm(normal, axis=1, keepdims=True)
    depth = rng.uniform(0.2, 3.0, size=36)
    c = (body, other, point, normal, depth)
    rot = rigid.qmat(b.orientation)
    for vector in (False, True):
        bb = copy_bodies(b)
        with Forced(SOLVE_VECTOR_FROM=0 if vector else 10 ** 9):
            speed = rigid._solve(bb, rot, body, other, point, normal)
        solves.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'vector': vector,
                       'along': None, 'velocity': bb.velocity.tolist(), 'spin': bb.spin.tolist(),
                       'speed': np.asarray(speed).tolist()})
        bb = copy_bodies(b)
        with Forced(SEPARATE_VECTOR_FROM=0 if vector else 10 ** 9):
            left = rigid._separate(bb, rot, body, other, point, normal, depth)
        separates.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'vector': vector,
                          'along': None, 'position': bb.position.tolist(),
                          'orientation': bb.orientation.tolist(), 'left': np.asarray(left).tolist()})
    write('solve.json', {'solve': solves, 'separate': separates, 'closing': closings})


def emit_roll(rng, grid):
    cases = []
    for n in (6, 14, 30):
        specs = scene(rng, n, kinds=(CYLINDER, SPHERE, SPHERE, BOX), tilt=3.0, speed=30.0)
        for s in specs:
            if s['kind'] != BOX and rng.uniform() < 0.6:   # rolling: spin to match
                v = s['v']
                r = s['half'][1] if s['kind'] == SPHERE else s['half'][0]
                s['v'] = [v[0], 0.0, v[2]]
                s['w'] = [v[2] / r, float(rng.normal()) * 0.1, -v[0] / r]
        b = make_bodies(specs)
        c = contacts_of(b, grid)
        contacts = SimpleNamespace(body=c[0], other=c[1], point=c[2], normal=c[3],
                                   speed=np.zeros(len(c[0])), depth=c[4])
        g = rng.normal(size=(n, 3)) * 100 + np.array([0.0, -800.0, 0.0])
        g[0] = [0.0, -0.3, 0.2]                          # zero-g
        up, pull = rigid._ups(g)
        b1 = copy_bodies(b)
        rigid._roll_resist(b1, contacts, 800.0 * rigid.ROLLING_RESISTANCE * DT)
        b2 = copy_bodies(b)
        rigid._roll_resist_up(b2, contacts, pull * (rigid.ROLLING_RESISTANCE * DT), up)
        t1, t2 = rigid._across(up)
        rolls = rigid._rolls_on(b, np.arange(n), up)
        cases.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'gravity': g.tolist(),
                      'up': up.tolist(), 'pull': pull.tolist(), 't1': t1.tolist(), 't2': t2.tolist(),
                      'rolls_on': rolls.tolist(),
                      'resist': {'velocity': b1.velocity.tolist(), 'spin': b1.spin.tolist()},
                      'resist_up': {'velocity': b2.velocity.tolist(), 'spin': b2.spin.tolist()}})
    write('roll.json', {'cases': cases})


def emit_rest(rng, grid):
    rests, settles, stills, balances = [], [], [], []
    asin_differs = 0
    for k, n in enumerate((4, 8, 12, 20, 6, 16)):
        specs = scene(rng, n, tilt=1.5 if k % 2 == 0 else 4.0, speed=2.0, sleepy=0.3, fixed=0.05)
        for s in specs:
            s['w'] = (np.array(s['w']) * 0.05).tolist()
            s['still'] = float(rng.choice([0.0, 0.2, 0.24, 0.3]))
            if rng.uniform() < 0.1:
                s['falls'] = False
        b = make_bodies(specs)
        c = contacts_of(b, grid)
        contacts = SimpleNamespace(body=c[0], other=c[1], point=c[2], normal=c[3],
                                   speed=np.zeros(len(c[0])), depth=c[4])
        rows = np.flatnonzero(b.moves & b.awake & ~b.fixed)
        own = k >= 4
        up = pull = None
        if own:
            g = rng.normal(size=(n, 3)) * 20 + np.array([0.0, -800.0, 0.0])
            g[-1] = [0.0, 0.0, 0.0]
            up, pull = rigid._ups(g)
        bb = copy_bodies(b)
        with ArcsinWatch() as aw, SidesWatch() as sw:
            rigid._rest(bb, rows, contacts, DT, grid, up, pull)
        asin_differs += aw.differs
        assert sw.seconds == 0, 'a side contact: the Rust settle has none yet'
        rests.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'rows': rows.tolist(),
                      'up': None if up is None else up.tolist(),
                      'pull': None if pull is None else pull.tolist(),
                      'asin_differs': aw.differs,
                      'out': dump_bodies(bb)})
        # _on_still alone: every awake body asked to sleep.
        sleep = rows.copy()
        stills.append({'bodies': dump_bodies(b), 'contacts': dump_contacts(c), 'sleep': sleep.tolist(),
                       'up': None if up is None else up.tolist(),
                       'out': rigid._on_still(b, contacts, sleep, up).tolist()})
        # _balanced over the floor contacts.
        under = c[3][:, 1] > 0.5
        for body, point in ((c[0][under], c[2][under]), (c[0][under][:1], c[2][under][:1])):
            balances.append({'bodies': dump_bodies(b), 'body': body.tolist(), 'point': point.tolist(),
                             'up': None if up is None else up.tolist(),
                             'out': rigid._balanced(b, body, point, up).tolist()})
        # settle on its own: every body of the scene going to sleep.
        bs = copy_bodies(b)
        bs.awake[rows] = False
        with ArcsinWatch() as aw, SidesWatch() as sw:
            rigid.settle(bs, grid, rows, up)
        assert sw.seconds == 0, 'a side contact: the Rust settle has none yet'
        asin_differs += aw.differs
        settles.append({'bodies': dump_bodies(b), 'rows': rows.tolist(), 'asleep': True,
                        'up': None if up is None else up.tolist(), 'asin_differs': aw.differs,
                        'position': bs.position.tolist(), 'orientation': bs.orientation.tolist()})
    print('arcsin last-bit differences met:', asin_differs)
    write('rest.json', {'brushes': BRUSHES, 'rest': rests, 'settle': settles, 'on_still': stills,
                        'balanced': balances})


def main():
    os.makedirs(OUT, exist_ok=True)
    print('np.power(n, 0.75) entries not libm under 1025:', check_numerics())
    rng = np.random.default_rng(20261215)
    grid = grid_of(BRUSHES)
    emit_turn(rng)
    emit_pairs(rng)
    emit_pair_contacts(rng, grid)
    emit_solve(rng, grid)
    emit_roll(rng, grid)
    emit_rest(rng, grid)


if __name__ == '__main__':
    main()
