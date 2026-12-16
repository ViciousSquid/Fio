"""Emit fixtures for ``engine.physics.rigid.step``'s Rust port (``rigid::step``).

    QT_QPA_PLATFORM=offscreen python fio-rs/diff/python/emit_rigid_step_fixtures.py [scene ...]

Each scene starts a Play session on one of the stepped-Soma maps
(``fio-rs/diff/maps/soma_*.json``, written by ``emit_soma_step_fixtures.py``,
or ``maps/gravity_test.json``), takes Soma's rows (``soma._rows``) and grid
as ``Soma._fixed_step`` hands them to ``rigid.step`` (``moves``, ``solid``,
``fixed``, ``friction``, ``damping`` set as it sets them), changes them as
the scene says (a pile of mixed shapes, a body thrown fast, a blast's
debris, bodies knocked awake, each body's own gravity, ...) and then calls
``rigid.step`` directly, tick after tick -- nothing of Soma's runs between
the calls. Recorded: every column of the rows before the first call (the
Rust test builds its rows from them; only the grid comes from the map), the
gravity vectors where a scene has them (each tick's, when they change),
and after each call a digest of the rows' state and of the returned
contacts (FNV-1a over the bits of every value, in order) with the contact
count; the full state every ``EVERY`` ticks and at the end (with
``RIGID_STEP_FULL=1``, for debugging, every tick's state and contacts; the
Rust test then names the first contact that differs; ``RIGID_STEP_OUT``
writes elsewhere).

Also ``numerics.json``: NumPy's ``exp``, ``arctan2``, ``arcsin`` and ``arccos`` on a
sample of arguments (``rigid::svml``).

Writes ``fio-rs/diff/fixtures/rigid_step/<scene>.json``; read by
``fio-rs/crates/fio-diff/tests/rigid_step.rs``.
"""
import os, sys, json, math, struct
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))
OUT = os.environ.get('RIGID_STEP_OUT') or os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'rigid_step')
MAPS = os.path.join('fio-rs', 'diff', 'maps')
EVERY = 10
FULL = os.environ.get('RIGID_STEP_FULL') == '1'

import numpy as np  # noqa: E402

MASK = (1 << 64) - 1


def fnv(values):
    """FNV-1a 64 over the little-endian bytes of each u64 in *values*."""
    h = 0xcbf29ce484222325
    for v in values:
        for _ in range(8):
            h ^= v & 0xff
            h = (h * 0x100000001b3) & MASK
            v >>= 8
    return h


def fbits(a):
    return np.ascontiguousarray(np.asarray(a, dtype=np.float64)).view(np.uint64).ravel().tolist()


def rows_digest(rows):
    out = []
    for i in range(len(rows.position)):
        out += fbits(rows.position[i]) + fbits(rows.orientation[i]) + fbits(rows.velocity[i])
        out += fbits(rows.spin[i]) + fbits([rows.still[i]]) + [int(bool(rows.awake[i]))]
    return '%016x' % fnv(out)


def contacts_digest(c):
    if c is None:
        return '%016x' % fnv([]), -1
    out = []
    for k in range(len(c.body)):
        out += [int(c.body[k]) & MASK, int(c.other[k]) & MASK]
        out += fbits(c.point[k]) + fbits(c.normal[k]) + fbits([c.speed[k], c.depth[k]])
    return '%016x' % fnv(out), len(c.body)


def state(rows):
    return {'x': rows.position.tolist(), 'q': rows.orientation.tolist(),
            'v': rows.velocity.tolist(), 'w': rows.spin.tolist(),
            'still': rows.still.tolist(), 'awake': rows.awake.tolist()}


COLUMNS = ('position', 'orientation', 'velocity', 'spin', 'still', 'awake', 'kind', 'half',
           'inv_mass', 'inv_moments', 'friction', 'restitution', 'falls', 'damping',
           'spin_damping', 'moves', 'solid', 'fixed', 'coarse', 'gravity')


def columns(rows):
    out = {}
    for name in COLUMNS:
        a = np.asarray(getattr(rows, name))
        if a.dtype == np.float64:
            # NaN (an unset gravity) is not JSON: null.
            out[name] = [None if isinstance(v, float) and math.isnan(v) else
                         ([None if math.isnan(x) else x for x in v] if isinstance(v, list) else v)
                         for v in a.tolist()]
        else:
            out[name] = a.tolist()
    return out


# -- scenes -------------------------------------------------------------------

def reshape(rows, rigid, i, kind, half=None):
    """Body *i* made a *kind* (its inertia from its mass, as registration)."""
    rows.kind[i] = kind
    if half is not None:
        rows.half[i] = half
    mass = 1.0 / rows.inv_mass[i]
    rows.inv_moments[i] = 1.0 / rigid.inertia(np.array([kind]), rows.half[i:i + 1], np.array([mass]))[0]


def mixed(rows, rigid):
    """Every body of the pile a box, a drum or a ball in turn, some turned
    and spun."""
    rng = np.random.default_rng(3)
    for i in range(len(rows.position)):
        kind = i % 3
        if kind == rigid.BOX:
            reshape(rows, rigid, i, kind, [18.0 + 3 * (i % 4), 14.0 + 2 * (i % 5), 20.0])
        elif kind == rigid.SPHERE:
            reshape(rows, rigid, i, kind, [16.0 + i % 3] * 3)
        rows.velocity[i] = rng.normal(size=3) * [60.0, 20.0, 60.0]
        rows.spin[i] = rng.normal(size=3) * 1.5
        q = rng.normal(size=4)
        if i % 4 == 1:
            rows.orientation[i] = q / np.linalg.norm(q)


def scene_pile_mixed(rows, rigid, ctx):
    mixed(rows, rigid)


def scene_thrown(rows, rigid, ctx):
    """soma_hold's map: the held drum thrown hard at the wall (substeps
    near bodies), a ball sent far faster still, and a box made a blast's
    debris (coarse) flung over the floor."""
    rows.velocity[0] = [2600.0, 300.0, 120.0]
    rows.spin[0] = [0.0, 0.0, -9.0]
    reshape(rows, rigid, 1, rigid.SPHERE, [12.0] * 3)
    rows.position[1] = [-300.0, 200.0, 150.0]
    rows.velocity[1] = [3200.0, -900.0, -400.0]
    reshape(rows, rigid, 2, rigid.BOX, [6.0, 2.0, 4.0])
    rows.coarse[2] = True
    rows.position[2] = [-150.0, 260.0, -300.0]
    rows.velocity[2] = [1800.0, 100.0, 2500.0]
    rows.spin[2] = [14.0, -3.0, 7.0]


def scene_coarse_far(rows, rigid, ctx):
    """Debris alone in the air, flying fast toward the floor: near no body
    it goes a whole step at once, caught by the sweep."""
    for i in range(len(rows.position)):
        reshape(rows, rigid, i, rigid.BOX, [3.0, 1.5, 2.0])
        rows.coarse[i] = True
        rows.position[i] = [-400.0 + 260.0 * i, 400.0 + 37.0 * i, 90.0 * i]
        rows.velocity[i] = [900.0 - 300.0 * i, -2200.0, 400.0]
        rows.spin[i] = [5.0, 2.0 * i, -3.0]


def scene_knock(rows, rigid, ctx):
    """The pile left to settle (most asleep), then one body sent into the
    others: knocks wake them."""
    for _ in range(150):
        rigid.step(rows, ctx['grid'], ctx['dt'], ctx['gravity'], sleep=True)
    i = int(np.argmax(rows.position[:, 1]))
    rows.awake[i] = True
    rows.still[i] = 0.0
    rows.velocity[i] = [-420.0, 260.0, 180.0]
    rows.spin[i] = [3.0, 1.0, -2.0]


def scene_own_gravity(rows, rigid, ctx):
    """The mixed pile under each body's own gravity: some pulled sideways
    into the pit's walls, one up, one in zero-g, the rest down."""
    mixed(rows, rigid)
    n = len(rows.position)
    g = np.tile([0.0, ctx['gravity'], 0.0], (n, 1))
    g[1] = [700.0, -200.0, 0.0]
    g[4] = [0.0, 0.0, -800.0]
    g[7] = [0.0, 0.4, 0.0]
    g[9] = [0.0, 600.0, 0.0]
    g[10] = [-500.0, -500.0, 100.0]
    ctx['gravity_vec'] = g


def scene_stack_fixed(rows, rigid, ctx):
    """The stack with its bottom drum fixed (held where it is) and nothing
    put to sleep."""
    rows.fixed[0] = True
    rows.velocity[2] = [40.0, 0.0, -25.0]
    ctx['sleep'] = False


def scene_gravity_volumes(rows, rigid, ctx):
    """gravity_test's bodies woken in its volumes, each asking its gravity
    every tick as Soma does."""
    rows.awake[:] = True
    rows.still[:] = 0.0
    ctx['ask_gravity'] = True


SCENES = [
    # name, map, ticks, setup
    ('drop', 'soma_drop', 120, None),
    ('stack', 'soma_stack', 200, None),
    ('topple', 'soma_topple', 200, None),
    ('roll', 'soma_roll', 240, None),
    ('barrel_side', 'soma_barrel_side', 160, None),
    ('pile', 'soma_pile', 200, None),
    ('pile_mixed', 'soma_pile', 200, scene_pile_mixed),
    ('thrown', 'soma_hold', 120, scene_thrown),
    ('coarse_far', 'soma_stack', 40, scene_coarse_far),
    ('knock', 'soma_pile', 120, scene_knock),
    ('own_gravity', 'soma_pile', 200, scene_own_gravity),
    ('stack_fixed', 'soma_stack', 120, scene_stack_fixed),
    ('gravity_volumes', 'maps/gravity_test.json', 200, scene_gravity_volumes),
]


def numerics():
    rng = np.random.default_rng(29)
    x = np.concatenate([rng.uniform(-1.0, 0.0, 1000), -rng.uniform(0.0, 3.0, 500) / 30.0,
                        rng.uniform(-50.0, 50.0, 500)])
    ang = rng.uniform(-np.pi, np.pi, 2000)
    r = rng.uniform(1e-3, 1.0, 2000)
    y2, x2 = r * np.sin(ang), r * np.cos(ang)
    y2[::50] = 0.0
    s = np.concatenate([rng.uniform(0.0, 0.04, 1000), rng.uniform(0.0, 1.0, 1000)])
    # Soma's _steer_held: the cosine of a held body's half turn to go, near
    # 1 mostly; and the edges (+-0, +-1, either side of +-1/2, denormals).
    edge = np.array([0.0, -0.0, 1.0, -1.0, 0.5, -0.5, np.nextafter(0.5, 0.0),
                     np.nextafter(0.5, 1.0), np.nextafter(-0.5, 0.0), np.nextafter(-0.5, -1.0),
                     np.nextafter(1.0, 0.0), np.nextafter(-1.0, 0.0), 5e-324, -5e-324,
                     np.finfo(np.float64).tiny, 1e-300, -1e-300])
    c = np.concatenate([rng.uniform(-1.0, 1.0, 1000), np.cos(rng.uniform(0.0, 1e-3, 500)),
                        1.0 - rng.uniform(0.0, 1e-9, 200), -1.0 + rng.uniform(0.0, 1e-9, 200),
                        rng.uniform(-1e-8, 1e-8, 100), edge])
    return {'exp': [x.tolist(), np.exp(x).tolist()],
            'arctan2': [y2.tolist(), x2.tolist(), np.arctan2(y2, x2).tolist()],
            'arcsin': [s.tolist(), np.arcsin(s).tolist()],
            'arccos': [c.tolist(), np.arccos(c).tolist()]}


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    from engine.physics import rigid
    from engine.physics.soma import TIER_DISTANT
    app = QApplication.instance() or QApplication([])
    os.makedirs(OUT, exist_ok=True)
    only = sys.argv[1:]
    if not only:
        with open(os.path.join(OUT, 'numerics.json'), 'w') as f:
            json.dump(numerics(), f)
    for name, level, ticks, setup in SCENES:
        if only and name not in only:
            continue
        path = level if level.endswith('.json') else os.path.join(MAPS, level + '.json')
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        soma._pack()
        rows = soma._rows
        # As Soma._fixed_step hands them over.
        held = soma._tier >= TIER_DISTANT
        live = soma._physics_enabled & ~soma._kinematic & ~soma._inactive & ~held
        rows.moves = live.copy()
        rows.solid = soma._solid & soma._physics_enabled & ~soma._inactive
        rows.fixed = soma._kinematic | held
        rows.friction = soma._friction * max(0.0, float(soma.friction_scale))
        rows.damping = soma._damping * max(0.0, float(soma.damping_scale))
        rows.meshes = None
        grid = soma.spatial_grid
        dt = soma.FIXED_DT * max(0.0, float(soma.time_scale))
        ctx = {'grid': grid, 'dt': dt, 'gravity': float(soma.gravity),
               'sleep': bool(soma.sleep_enabled), 'gravity_vec': None, 'ask_gravity': False}
        if setup is not None:
            setup(rows, rigid, ctx)
        doc = {'level': path, 'dt': dt, 'gravity': ctx['gravity'], 'sleep': ctx['sleep'],
               'every': 1 if FULL else EVERY, 'rows': columns(rows), 'ticks': []}
        g_last = None
        for t in range(ticks):
            gvec = ctx['gravity_vec']
            if ctx['ask_gravity']:
                field = soma._gravity_live()
                if field is not None:
                    ask = np.flatnonzero(rows.moves & rows.falls)
                    soma._ask_gravity(field, ask, dt)
                    gvec = soma._own_gravity()
            tick = {}
            if gvec is not None:
                g = np.asarray(gvec, dtype=np.float64).tolist()
                if g != g_last:
                    tick['gravity_vec'] = g
                    g_last = g
            elif g_last is not None:
                tick['gravity_vec'] = None
                g_last = None
            if gvec is None:
                c = rigid.step(rows, grid, dt, ctx['gravity'], sleep=ctx['sleep'])
            else:
                c = rigid.step(rows, grid, dt, ctx['gravity'], sleep=ctx['sleep'],
                               gravity_vec=np.asarray(gvec, dtype=np.float64))
            tick['rows'] = rows_digest(rows)
            tick['contacts'], tick['count'] = contacts_digest(c)
            if FULL or (t + 1) % EVERY == 0 or t + 1 == ticks:
                tick['state'] = state(rows)
            if FULL and c is not None:
                tick['c'] = {'body': c.body.tolist(), 'other': c.other.tolist(),
                             'point': c.point.tolist(), 'normal': c.normal.tolist(),
                             'speed': c.speed.tolist(), 'depth': c.depth.tolist()}
            doc['ticks'].append(tick)
        with open(os.path.join(OUT, name + '.json'), 'w') as f:
            json.dump(doc, f, separators=(',', ':'))
        counts = [t['count'] for t in doc['ticks']]
        print(name, len(rows.position), 'bodies; contacts max', max(counts),
              'awake at end', int(rows.awake.sum()), flush=True)
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
