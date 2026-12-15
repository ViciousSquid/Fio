"""Emit fixtures for the world side of Soma's rigid-body contacts.

Per map, on the grid a Play session gives Soma (``soma.spatial_grid``),
``engine.physics.rigid``'s ``world_contacts`` (with and without
``centres``, ``sides``, ``centres_before``), ``sweep``, ``_world_ledges``,
``_world_edges`` (both its loop and its NumPy path), ``_tangent`` and
``_seconds`` on deterministic pseudo-random inputs: points on, under,
beside and between the map's brushes (seams, just under tops, corners,
fast moves through walls), and bodies set on and over them. Also a check
of the order NumPy sums small products in (``numerics``); the columns of
the angled brushes Play bakes to Mesh collision (``SpatialGrid.columns``
through ``engine.mesh_columns``); on a terrain map, the batch height query
(``get_heights_at_safe``: NumPy float32) of the map's terrain and of
variants of it (mountains, sculpt packed and not, cutters, a resized
rectangle, gain and bias); and Mesh bodies meeting others
(``_pair_contacts`` with ``meshes``, ``_mesh_meet``,
``Soma._standing_meshes``).

    QT_QPA_PLATFORM=offscreen python fio-rs/diff/python/emit_rigid_world_fixtures.py

Writes ``fio-rs/diff/fixtures/rigid_world/<map>.json``; read by
``fio-rs/crates/fio-diff/tests/rigid_world.rs``.
"""
import os, sys, json, math, random
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))
OUT = os.path.join(HERE, '..', 'fixtures', 'rigid_world')

MAPS = ['maps/_SHOWCASE.json', 'maps/Angled_Brush_Test.json', 'maps/Terrain_Test_small.json',
        'maps/Portal_Test.json', 'maps/physics_test.json', 'maps/Simple_Map_Test_Extended.json']


def _rot(q):
    w, x, y, z = q.tolist()
    import numpy as np
    return np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)],
                     [2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)],
                     [2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)]])


def numerics(np, rng):
    """Inputs and NumPy's answers for the small sums the port reproduces."""
    a = rng.normal(size=(64, 3)) * rng.uniform(0.01, 500.0, size=(64, 1))
    b = rng.normal(size=(64, 3)) * rng.uniform(0.01, 500.0, size=(64, 1))
    r = rng.normal(size=(64, 3, 3))
    # _world_planes' three matmuls (OpenBLAS rounds them by shape).
    planes = []
    for k in (1, 2, 3, 4, 6, 7, 9, 1, 6):
        local = rng.normal(size=(k, 4)) * rng.uniform(1.0, 300.0)
        normal, offset = local[:, :3], local[:, 3]
        fa, fp = rng.normal(size=3) * 200.0, rng.normal(size=3) * 500.0
        q = rng.normal(size=4)
        turn = None if len(planes) % 3 == 0 else _rot(q / np.linalg.norm(q))
        offset = offset - normal @ fa
        if turn is not None:
            normal = normal @ turn.T
        offset = offset + normal @ fp
        planes.append({'local': local.tolist(), 'a': fa.tolist(), 'p': fp.tolist(),
                       'r': None if turn is None else turn.tolist(),
                       'world': np.column_stack((normal, offset)).tolist()})
    return {'planes': planes, 'a': a.tolist(), 'b': b.tolist(), 'r': r.reshape(64, 9).tolist(),
            'dot': np.einsum('ij,ij->i', a, b).tolist(),
            'norm': np.linalg.norm(a, axis=1).tolist(),
            'r_v': np.einsum('nij,nj->ni', r, a).tolist(),
            'rt_v': np.einsum('nji,nj->ni', r, a).tolist(),
            'np_hypot': np.hypot(a[:, 0], a[:, 2]).tolist(),
            'py_hypot': [math.hypot(x, z) for x, z in zip(a[:, 0].tolist(), a[:, 2].tolist())]}


def baked_columns(np, grid, rows, r, lo, hi, rnd):
    """``SpatialGrid.columns`` of mesh-baked row *r* at points over and
    about its box, its vertices' corners and edges among them."""
    u = rnd.uniform
    brush = rows.brushes[r]
    pts = []
    tris = [t[0] for t in brush.get('_mesh_triangles') or ()]
    for _ in range(60):
        pts.append((u(lo[0] - 2, hi[0] + 2), u(lo[2] - 2, hi[2] + 2)))
    for tri in tris[:24]:
        a, b = tri[0], tri[1 + rnd.randrange(2)]
        t = rnd.random()
        pts.append((a[0] + (b[0] - a[0]) * t, a[2] + (b[2] - a[2]) * t))
        pts.append((a[0], a[2]))
    x = np.array([p[0] for p in pts])
    z = np.array([p[1] for p in pts])
    bottom, top = grid.columns(rows, np.full(len(x), r), x[:, None], z[:, None])
    nan = lambda v: None if math.isnan(v) else v
    return {'x': x.tolist(), 'z': z.tolist(), 'bottom': [nan(v) for v in bottom[:, 0].tolist()],
            'top': [nan(v) for v in top[:, 0].tolist()]}


def terrain_batch(np, terrain, rnd):
    """The batch height query of the session's terrain and of variants of
    its record, at points across and beyond each."""
    from engine.terrain import Terrain
    u = rnd.uniform
    base = {'seed': terrain.seed, 'custom_biome': terrain.biome.to_dict(),
            'min_chunk_x': terrain.min_chunk_x, 'max_chunk_x': terrain.max_chunk_x,
            'min_chunk_z': terrain.min_chunk_z, 'max_chunk_z': terrain.max_chunk_z,
            'chunk_size': terrain.chunk_size, 'offset_x': terrain.offset_x,
            'offset_y': terrain.offset_y, 'offset_z': terrain.offset_z}
    mountains = dict(base['custom_biome'], mountains_enabled=True, mountains_intensity=1.3,
                     mountains_sharpness=0.4, valleys_enabled=True, plateaus_enabled=True)
    sculpt = [[gx, gz, round(u(-40, 60), 3) + 0.1 * u(0, 1)]
              for gx in range(-12, 13, 2) for gz in range(-9, 14, 3)]
    variants = [
        ('session', None),
        ('mountains', dict(base, custom_biome=mountains, seed=77)),
        ('sculpt_dense', dict(base, sculpt_offsets=sculpt, sculpt_grid_resolution=8.0)),
        ('sculpt_sparse', dict(base, sculpt_offsets=sculpt + [[9000, 9000, 5.0]],
                               sculpt_grid_resolution=8.0)),
        ('cutters', dict(base, csg_subtractions=[[-200.0, -500.0, -150.0, 120.0, 90.5, 160.0],
                                                 [30.0, 20.0, 40.0, 400.0, 300.0, 220.0]])),
        ('resized', dict(base, height_rect=[-300.0, 250.0, -200.0, 310.0], height_gain=1.37,
                         height_bias=-12.25, mesh_scale=1.5, offset_x=33.5, offset_z=-17.25)),
    ]
    out = []
    for name, data in variants:
        if data is None:
            t, record = terrain, dict(base)
        else:
            t = Terrain()
            t.from_dict(data)
            record = data
        (x0, x1), (z0, z1) = t.get_terrain_bounds()
        xs, zs = [], []
        for _ in range(500):
            xs.append(u(x0 - 40, x1 + 40))
            zs.append(u(z0 - 40, z1 + 40))
        for _ in range(100):          # on sculpt cells and cutter faces
            xs.append(rnd.choice((-96.0, -8.0, 0.0, 30.0, 120.0, 400.0)) + rnd.choice((0.0, 1e-4, u(-4, 4))))
            zs.append(rnd.choice((-72.0, -150.0, 0.0, 40.0, 220.0)) + rnd.choice((0.0, 1e-4, u(-4, 4))))
        h = t.get_heights_at_safe(np.array(xs), np.array(zs))
        out.append({'name': name, 'record': record, 'x': xs, 'z': zs,
                    'heights': [None if math.isnan(v) else v for v in h.tolist()]})
    return out


def _model(np, rnd, half, shape):
    """A Mesh body's model inside its box ``half`` (its own frame): a ramp,
    a pyramid or a stepped block, as triangles."""
    hx, hy, hz = half
    if shape == 0:      # a ramp rising along +x
        v = [(-hx, -hy, -hz), (hx, -hy, -hz), (hx, -hy, hz), (-hx, -hy, hz),
             (hx, hy, -hz), (hx, hy, hz)]
        faces = [(0, 2, 1), (0, 3, 2), (0, 4, 5), (0, 5, 3), (1, 4, 0), (2, 5, 4), (2, 4, 1),
                 (3, 5, 2)]
    elif shape == 1:    # a pyramid
        v = [(-hx, -hy, -hz), (hx, -hy, -hz), (hx, -hy, hz), (-hx, -hy, hz), (0.0, hy, 0.0)]
        faces = [(0, 2, 1), (0, 3, 2), (0, 1, 4), (1, 2, 4), (2, 3, 4), (3, 0, 4)]
    else:               # a block with a lower step at -x
        m = rnd.uniform(-0.5, 0.5) * hx
        low = rnd.uniform(-0.6, 0.4) * hy
        v = [(-hx, -hy, -hz), (hx, -hy, -hz), (hx, -hy, hz), (-hx, -hy, hz),
             (-hx, low, -hz), (m, low, -hz), (m, low, hz), (-hx, low, hz),
             (m, hy, -hz), (hx, hy, -hz), (hx, hy, hz), (m, hy, hz)]
        faces = [(0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7), (8, 9, 10), (8, 10, 11),
                 (5, 8, 11), (5, 11, 6), (0, 1, 9), (0, 9, 4), (2, 3, 7), (2, 7, 10)]
    return [[v[i] for i in f] for f in faces]


def mesh_pairs(np, rnd):
    """Bodies meeting Mesh bodies: ``_pair_contacts`` with ``meshes`` as
    ``rigid._substep`` asks it, ``_mesh_meet`` on loose points, and which
    Mesh bodies stand (``Soma._standing_meshes``)."""
    import types
    from engine import mesh_columns
    from engine.physics import rigid
    from engine.physics.soma import Soma
    u = rnd.uniform
    cases = []
    for case in range(14):
        count = (2, 2, 3, 3, 4, 5, 6, 8, 2, 3, 4, 6, 10, 12)[case]
        kind, half, x, quat, models = [], [], [], [], []
        for i in range(count):
            mesh_body = i == 0 or rnd.random() < 0.45
            k = 0 if mesh_body and rnd.random() < 0.7 else rnd.choice((0, 0, 1, 2))
            if k == 2:
                r = u(4, 14)
                h = [r, r, r]
            elif k == 1:
                r = u(4, 14)
                h = [r, u(6, 20), r]
            else:
                h = [u(4, 24), u(4, 18), u(4, 24)]
            yaw = rnd.choice((0.0, u(-math.pi, math.pi)))
            tilt = rnd.choice((0.0, u(-0.1, 0.1), u(-0.3, 0.3)))
            qy = np.array([math.cos(yaw / 2), 0.0, math.sin(yaw / 2), 0.0])
            qx = np.array([math.cos(tilt / 2), math.sin(tilt / 2), 0.0, 0.0])
            q = rigid.qmul(qy, qx)
            q = q / math.sqrt(float(q @ q))
            if i == 0:
                c = [u(-5, 5), u(0, 5), u(-5, 5)]
            else:
                o = x[rnd.randrange(len(x))]
                c = [o[0] + u(-30, 30), o[1] + u(-12, 30), o[2] + u(-30, 30)]
            model = None
            if mesh_body:
                # Placed somewhat elsewhere and turned otherwise: the model
                # goes where the body goes.
                placed_q = rigid.qmul(q, np.array([math.cos(0.5 * u(-0.25, 0.25)), 0.0,
                                                   math.sin(0.5 * u(-0.25, 0.25)), 0.0]))
                placed_q = placed_q / math.sqrt(float(placed_q @ placed_q))
                placed = rigid.qmat(placed_q[None])[0]
                centre = np.array([u(-300, 300), u(-50, 50), u(-300, 300)])
                local = _model(np, rnd, h, rnd.randrange(3))
                tris = [[(centre + placed @ np.array(p)).tolist() for p in t] for t in local]
                models.append({'row': i, 'triangles': tris, 'centre': centre.tolist(),
                               'placed': placed.reshape(-1).tolist()})
                model = (mesh_columns.prepare(np.array(tris)), centre, placed)
            kind.append(k); half.append(h); x.append(c); quat.append(q.tolist())
            if model is not None:
                models[-1]['_prepared'] = model
        kind = np.array(kind); half = np.array(half, dtype=np.float64)
        x = np.array(x, dtype=np.float64); quat = np.array(quat)
        rotation = rigid.qmat(quat)
        # Soma._standing_meshes on a stand-in Soma.
        bodies = {}
        entities = []
        meshed = np.zeros(count, dtype=bool)
        for m in models:
            ent = object()
            entities.append(ent)
            bodies[id(ent)] = types.SimpleNamespace(_mesh=m['_prepared'][0],
                                                    _mesh_frame=(m['_prepared'][1],
                                                                 m['_prepared'][2]))
            meshed[m['row']] = True
        ents = [None] * count
        for m, ent in zip(models, entities):
            ents[m['row']] = ent
        fake = types.SimpleNamespace(_meshed=meshed, _rows=types.SimpleNamespace(
            kind=kind, orientation=quat), bodies=bodies, _entities=ents,
            MESH_TILT=Soma.MESH_TILT)
        meshes = Soma._standing_meshes(fake)
        # As _substep asks: the pairs of overlapping reach boxes.
        radius = np.linalg.norm(half, axis=1)
        a, b = rigid.body_pairs(x - radius[:, None], x + radius[:, None],
                                np.ones(count, bool), np.ones(count, bool))
        everyone = np.unique(np.concatenate((a, b))) if len(a) else np.arange(count)
        owner, local = rigid._points(kind, half, rotation, everyone)
        world = x[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
        cb, co, cp, cn, cd = rigid._pair_contacts(kind, half, x, rotation, owner, world, a, b,
                                                  meshes)
        # _mesh_meet on loose points about the standing ones.
        meet = None
        if meshes:
            rows_m = sorted(meshes)
            mo, mp = [], []
            for _ in range(rnd.choice((1, 2, 5, 30))):
                r = rnd.choice(rows_m)
                d = [u(-1, 1) * half[r][0], u(-1, 1) * half[r][1], u(-1, 1) * half[r][2]]
                mo.append(r)
                mp.append((x[r] + rotation[r] @ np.array(d)).tolist())
            ins, dep, nrm = rigid._mesh_meet(meshes, x, rotation, np.array(mo), np.array(mp))
            meet = {'owner': mo, 'points': mp, 'inside': ins.tolist(), 'depth': dep.tolist(),
                    'normal': nrm.tolist()}
        for m in models:
            m.pop('_prepared')
        cases.append({'kind': kind.tolist(), 'half': half.tolist(), 'x': x.tolist(),
                      'quat': quat.tolist(), 'rotation': rotation.reshape(count, 9).tolist(),
                      'models': models,
                      'standing': sorted(meshes) if meshes else [],
                      'a': a.tolist(), 'b': b.tolist(), 'owner': owner.tolist(),
                      'world': world.tolist(),
                      'contacts': [cb.tolist(), co.tolist(), cp.tolist(), cn.tolist(), cd.tolist()],
                      'meet': meet})
    return cases


def main():
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    from engine.physics import rigid
    app = QApplication.instance() or QApplication([])
    os.makedirs(OUT, exist_ok=True)
    calls = {'edges_small': 0}
    small = rigid._world_edges_small

    def counted(*args, **kw):
        calls['edges_small'] += 1
        return small(*args, **kw)
    rigid._world_edges_small = counted

    for level in sys.argv[1:]:
        seed = sum(map(ord, level))
        rnd = random.Random(seed)
        rng = np.random.default_rng(seed)
        session = FioTestSession(app, level, size=(160, 120))
        session.publish()
        session.start_play()
        grid = session.logic.session_runtime.physics_world.spatial_grid
        # Every terrain height asked for, so the port's arithmetic can be
        # checked on Python's heights (the batch query rounds through
        # float32 where the scalar one does not).
        heights_asked = {}
        terrain_heights = grid.terrain_heights

        def recording(x, z):
            h = terrain_heights(x, z)
            if h is not None:
                for xx, zz, hh in zip(np.ravel(x).tolist(), np.ravel(z).tolist(),
                                      np.ravel(h).tolist()):
                    hh = None if math.isnan(hh) else hh
                    if heights_asked.get((xx, zz), hh) != hh:
                        raise SystemExit('terrain height depends on the batch')
                    heights_asked[(xx, zz)] = hh
            return h
        grid.terrain_heights = recording
        big = 1.0e6
        q, row, rows = grid.box_pairs(np.array([[-big] * 3]), np.array([[big] * 3]))
        ids = sorted(set(row.tolist()))
        boxes = [(rows.lo[r].tolist(), rows.hi[r].tolist(), bool(rows.shaped[r]),
                  bool(rows.curves[r])) for r in ids]
        # The curves' triangles, to set points on and through their surfaces.
        curve_tris = [np.asarray(rows.brushes[r]['_mesh_arrays'][1], dtype=np.float64).reshape(-1, 3, 3)
                      for r in ids if rows.curves[r]]
        boxes = [b for b in boxes if max(b[1][i] - b[0][i] for i in range(3)) < 5000.0] or boxes
        terrain = grid.terrain
        from engine.spatial_grid import _world_planes
        from engine.brush_placement import collision_shape
        shaped = []
        crnd = random.Random(seed + 1)
        for r in ids:
            if not rows.shaped[r] or rows.curves[r]:
                continue
            brush = rows.brushes[r]
            # A clipped angled brush is baked to Mesh collision at Play
            # start: its columns are its triangles' (engine.mesh_columns).
            mesh = brush.get('_collision_mode') == 'mesh'
            shape = collision_shape(brush)
            if not mesh and (shape is None or not shape[0]):
                continue
            frame = shape[3] if shape else None
            shaped.append({
                'lo': rows.lo[r].tolist(), 'hi': rows.hi[r].tolist(), 'mesh': mesh,
                'columns': baked_columns(np, grid, rows, r, rows.lo[r].tolist(),
                                         rows.hi[r].tolist(), crnd) if mesh else None,
                'local': [list(map(float, p)) for p in shape[0]] if shape else [],
                'frame': None if frame is None else {
                    'a': [frame.ax, frame.ay, frame.az], 'p': [frame.px, frame.py, frame.pz],
                    'r': None if frame.r is None else list(map(float, np.ravel(frame.r)))},
                'world': [] if mesh else _world_planes(brush).tolist()})
        u = rnd.uniform

        def near_point():
            """A point about a brush: on or under its top, in a side, at a
            corner, under it; or on the terrain."""
            if terrain is not None and rnd.random() < 0.3:
                x, z = u(-600, 1400), u(-1200, 900)
                h = grid.terrain_heights(np.array([x]), np.array([z]))[0]
                if np.isfinite(h):
                    return [x, float(h) + u(-6.0, 1.0), z]
            if curve_tris and rnd.random() < 0.4:
                tris = rnd.choice(curve_tris)
                a, b, c = tris[rnd.randrange(len(tris))].tolist()
                v, w = rnd.random(), rnd.random()
                if v + w > 1.0:
                    v, w = 1.0 - v, 1.0 - w
                e1 = [b[i] - a[i] for i in range(3)]
                e2 = [c[i] - a[i] for i in range(3)]
                n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2],
                     e1[0] * e2[1] - e1[1] * e2[0]]
                ln = math.sqrt(sum(x * x for x in n)) or 1.0
                off = rnd.choice((u(-20.0, 0.5), u(-1.0, 1.0), u(-30.0, -18.0)))
                return [a[i] + e1[i] * v + e2[i] * w + n[i] / ln * off for i in range(3)]
            lo, hi, _shaped, curve = rnd.choice(boxes)
            pick = rnd.random()
            x, y, z = (u(lo[0] - 3, hi[0] + 3), u(lo[1] - 3, hi[1] + 3), u(lo[2] - 3, hi[2] + 3))
            if curve:
                y = u(lo[1] - 30, hi[1] + 30)
            elif pick < 0.35:
                y = hi[1] + rnd.choice((u(-6.0, 0.5), u(-0.1, 0.1), -rigid.SEAM - u(-0.2, 0.2)))
            elif pick < 0.55:
                k = rnd.choice((0, 2))
                face = rnd.choice((lo, hi))
                v = face[k] + (1 if face is lo else -1) * u(-1.0, 4.0)
                if k == 0:
                    x = v
                else:
                    z = v
            elif pick < 0.7:
                x = rnd.choice((lo[0], hi[0])) + u(-2, 2)
                z = rnd.choice((lo[2], hi[2])) + u(-2, 2)
                y = hi[1] + u(-3, 1)
            elif pick < 0.8:
                y = lo[1] - u(0.0, 2.5)
            # Snap a few onto exact faces and seams.
            if rnd.random() < 0.1:
                x = rnd.choice((lo[0], hi[0]))
            if rnd.random() < 0.1:
                y = hi[1]
            return [x, y, z]

        def before_of(p):
            kind = rnd.random()
            if kind < 0.3:
                return [p[0] + u(-1, 1), p[1] + u(0, 6), p[2] + u(-1, 1)]
            if kind < 0.5:
                return [p[0] + u(-8, 8), p[1] + u(-2, 2), p[2] + u(-8, 8)]
            if kind < 0.6:
                return [p[0], p[1] - u(0.5, 5), p[2]]
            if kind < 0.8:
                d = [u(-1, 1), u(-0.3, 0.3), u(-1, 1)]
                n = math.sqrt(sum(c * c for c in d)) or 1.0
                s = u(2, 90)
                return [p[i] - d[i] / n * s for i in range(3)]
            return list(p)

        def centre_of(p):
            return [p[0] + u(-25, 25), p[1] + u(-10, 30), p[2] + u(-25, 25)]

        doc = {'level': level, 'numerics': numerics(np, rng), 'shaped': shaped, 'contacts': [],
               'sweeps': [], 'bodies': []}
        # -- world_contacts --
        for case in range(8):
            n = (1, 2, 3, 6, 40, 200, 400, 400)[case]
            pts = np.array([near_point() for _ in range(n)])
            bef = np.array([before_of(p) for p in pts.tolist()])
            cen = np.array([centre_of(p) for p in pts.tolist()])
            cb = np.array([centre_of(p) for p in pts.tolist()])
            for mode in ('plain', 'centres', 'sides'):
                if mode == 'plain':
                    d, nn = rigid.world_contacts(grid, pts, bef)
                    sec = None
                elif mode == 'centres':
                    d, nn = rigid.world_contacts(grid, pts, bef, centres=cen)
                    sec = None
                else:
                    d, nn, sec = rigid.world_contacts(grid, pts, bef, sides=True, centres=cen,
                                                      centres_before=cb)
                doc['contacts'].append({
                    'mode': mode, 'points': pts.tolist(), 'before': bef.tolist(),
                    'centres': None if mode == 'plain' else cen.tolist(),
                    'centres_before': cb.tolist() if mode == 'sides' else None,
                    'depth': d.tolist(), 'normal': nn.tolist(),
                    'second': None if sec is None else sec[0].tolist(),
                    's_depth': None if sec is None else sec[1].tolist(),
                    's_normal': None if sec is None else sec[2].tolist()})
        # -- sweep --
        for case in range(10):
            n = (1, 3, 8, 20, 60, 200, 5, 12, 100, 300)[case]
            pts = np.array([near_point() for _ in range(n)])
            bef = []
            for p in pts.tolist():
                d = [u(-1, 1), u(-1, 1), u(-1, 1)]
                if rnd.random() < 0.5:
                    d[1] *= 0.1
                ln = math.sqrt(sum(c * c for c in d)) or 1.0
                s = rnd.choice((u(0, 1.2), u(1, 12), u(10, 120)))
                bef.append([p[i] - d[i] / ln * s for i in range(3)])
            bef = np.array(bef)
            for seam in (rigid.SEAM, 0.0):
                doc['sweeps'].append({'points': pts.tolist(), 'before': bef.tolist(), 'seam': seam,
                                      'times': rigid.sweep(grid, pts, bef, seam=seam).tolist()})
        # -- bodies: ledges, edges, tangent --
        for case in range(6):
            count = (1, 2, 4, 8, 16, 24)[case]
            kind, half, x, quat, xb = [], [], [], [], []
            for _ in range(count):
                k = rnd.choice((0, 0, 1, 2))
                if k == 0:
                    h = [u(3, 20), u(3, 20), u(3, 20)]
                elif k == 1:
                    r = u(4, 16)
                    h = [r, u(6, 24), r]
                else:
                    r = u(3, 14)
                    h = [r, r, r]
                lo, hi, _shaped, _curve = rnd.choice(boxes)
                place = rnd.random()
                if place < 0.5:      # on a top, over its edge
                    c = [rnd.choice((lo[0], hi[0])) + u(-h[0], h[0]), hi[1] + h[1] - u(0, 1.5),
                         u(lo[2], hi[2])]
                    if rnd.random() < 0.5:
                        c[0], c[2] = u(lo[0], hi[0]), rnd.choice((lo[2], hi[2])) + u(-h[2], h[2])
                elif place < 0.8:    # against a box's upright edge
                    c = [rnd.choice((lo[0], hi[0])) + u(-h[0], h[0]), u(lo[1], hi[1] + h[1]),
                         rnd.choice((lo[2], hi[2])) + u(-h[2], h[2])]
                else:                # anywhere near it
                    c = [u(lo[0] - 10, hi[0] + 10), u(lo[1] - 10, hi[1] + 10),
                         u(lo[2] - 10, hi[2] + 10)]
                yaw = rnd.choice((0.0, u(-math.pi, math.pi), math.pi / 2))
                tilt = rnd.choice((0.0, 0.0, u(-0.02, 0.02), u(-0.6, 0.6)))
                qy = [math.cos(yaw / 2), 0.0, math.sin(yaw / 2), 0.0]
                qx = [math.cos(tilt / 2), math.sin(tilt / 2), 0.0, 0.0]
                q = rigid.qmul(np.array(qy), np.array(qx)).tolist()
                ln = math.sqrt(sum(v * v for v in q))
                kind.append(k); half.append(h); x.append(c); quat.append([v / ln for v in q])
                xb.append([c[0] - u(-3, 3), c[1] + u(-1, 4), c[2] - u(-3, 3)])
            kind = np.array(kind); half = np.array(half); x = np.array(x); xb = np.array(xb)
            rotation = rigid.qmat(np.array(quat))
            rows_ = np.arange(count)
            owner, local = rigid._points(kind, half, rotation, rows_)
            world = x[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
            before = xb[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
            depth, normal, sec = rigid.world_contacts(grid, world, before, sides=True,
                                                      centres=x[owner], centres_before=xb[owner])
            ledge = rigid._world_ledges(grid, kind, x, owner, world, before, depth, normal)
            hit = np.flatnonzero(depth > 0.0)
            tp, td, tk = rigid._tangent(kind, half, x, rotation, owner[hit], local[hit], world[hit],
                                        normal[hit], depth[hit])
            edges = []
            for bodies_in in [np.array([i]) for i in range(count)] + [rows_]:
                before_calls = calls['edges_small']
                e = rigid._world_edges(grid, kind, half, x, rotation, bodies_in)
                edges.append({'bodies_in': bodies_in.tolist(),
                              'small': calls['edges_small'] > before_calls,
                              'result': None if e is None else [a.tolist() for a in e]})
            doc['bodies'].append({
                'kind': kind.tolist(), 'half': half.tolist(), 'x': x.tolist(),
                'x_before': xb.tolist(), 'rotation': rotation.reshape(-1, 9).tolist(),
                'owner': owner.tolist(), 'local': local.tolist(), 'world': world.tolist(),
                'before': before.tolist(), 'depth': depth.tolist(), 'normal': normal.tolist(),
                'second': sec[0].tolist(), 's_depth': sec[1].tolist(), 's_normal': sec[2].tolist(),
                'ledge': None if ledge is None else [a.tolist() for a in ledge],
                'hit': hit.tolist(),
                'tangent': [tp.tolist(), td.tolist(), tk.tolist()],
                'edges': edges})
        doc['terrain_heights'] = [[x_, z_, h_] for (x_, z_), h_ in heights_asked.items()]
        trnd = random.Random(seed + 2)
        doc['terrain_batch'] = terrain_batch(np, terrain, trnd) if terrain is not None else []
        doc['mesh_pairs'] = mesh_pairs(np, random.Random(seed + 3))
        name = os.path.splitext(os.path.basename(level))[0] + '.json'
        with open(os.path.join(OUT, name), 'w', encoding='utf-8', newline='\n') as f:
            json.dump(doc, f, allow_nan=False)
        touching = sum(int((np.array(c['depth']) > 0).sum()) for c in doc['contacts'])
        swept = sum(int((np.array(s['times']) < 1).sum()) for s in doc['sweeps'])
        ledges = sum(len(b['ledge'][0]) for b in doc['bodies'] if b['ledge'])
        edge_n = sum(len(e['result'][0]) for b in doc['bodies'] for e in b['edges'] if e['result'])
        vec = sum(1 for b in doc['bodies'] for e in b['edges'] if e['result'] and not e['small'])
        seconds = sum(len(c['second']) for c in doc['contacts'] if c['second'] is not None)
        mesh_contacts = sum(len(c['contacts'][0]) for c in doc['mesh_pairs'])
        print(level, 'mesh pair contacts', mesh_contacts, 'standing',
              sum(len(c['standing']) for c in doc['mesh_pairs']), flush=True)
        print(level, 'rows', len(boxes), 'terrain', terrain is not None, 'touching', touching,
              'seconds', seconds, 'swept', swept, 'ledges', ledges, 'edge contacts', edge_n,
              'numpy edge calls with result', vec, flush=True)


if len(sys.argv) < 2:
    # One process a map: a session's Qt state does not always survive the next.
    import subprocess
    for level in MAPS:
        subprocess.run([sys.executable, os.path.abspath(__file__), level], check=True)
    sys.exit(0)
main()
sys.stdout.flush()
os._exit(0)
