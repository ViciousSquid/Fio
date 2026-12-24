"""Emit terrain-in-Play fixtures for the Rust port (fio-sim/src/terrain*).

What collision asks of a map's terrain(s) in a head-less Play session
(no chunk built, so the height function): for every shipped map with
terrain, and for records that use each feature the shipped maps do not
(heightmap blobs, sculpt tiles, every terrace mode, several terrains --
apart, welded, overlapping, filled over a Big World with holes), per point

* ``scalar``: ``world_runtime.terrain.get_height_at_safe(x, z)`` (the
  player's query), ``None`` off the terrain;
* ``batch``: ``get_heights_at_safe(xs, zs)`` (physics bodies' query,
  ``SpatialGrid.terrain_heights``), NaN (``None`` here) off the terrain;

and per case ``kill_low``: what ``LogicPlayer.kill_height`` takes from the
terrain (``_layer_height_range()[0]`` when it is solid, else ``None``).

    python fio-rs/diff/python/emit_terrain_feature_fixtures.py

Writes ``fio-rs/diff/fixtures/terrain/features.json``. Run from the
repository root in the oracle's environment.
"""
import base64
import io
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(HERE, '..', 'fixtures', 'terrain', 'features.json')

SHIPPED = ['BigWorld_streaming_test', 'Terrain_Test_medium', 'Terrain_Test_medium2',
           'Terrain_Test_small', 'Terrain_Test_small2', 'Topdown_example']


def _blob(arr):
    import numpy as np
    buf = io.BytesIO()
    np.save(buf, arr)
    return base64.b64encode(buf.getvalue()).decode('ascii')


def _num(v):
    return None if v is None or (isinstance(v, float) and math.isnan(v)) else float(v)


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    import numpy as np
    from engine.terrain import Terrain
    from engine import terrain_set

    def build(records):
        return terrain_set.build_terrains(terrain_set.level_terrains(
            {'terrain_data': records[0], 'additional_terrains': records[1:]}
            if len(records) > 1 else {'terrain_data': records[0]}), Terrain)

    def fill(terrains, extent):
        """plugins/bigworld/runtime.py ``_setup_terrain`` (terrain_fill)."""
        filled = terrains[0]
        filled.set_world_extent(*extent, prune=False)
        if len(terrains) > 1:
            holes = []
            for other in terrains[1:]:
                (x0, x1), (z0, z1) = other.get_terrain_bounds()
                holes.append((x0, x1, z0, z1))
            filled.set_holes(holes)
            terrain_set.weld_terrains(terrains)

    rng = random.Random(20261221)

    def points_for(terrains, extra=()):
        pts = list(extra)
        for t in terrains:
            (x0, x1), (z0, z1) = t.get_terrain_bounds()
            # Not the whole of a filled world: around the authored ground.
            if x1 - x0 > 20000:
                x0, x1, z0, z1 = -3000.0, 3000.0, -3000.0, 3000.0
            w, d = x1 - x0, z1 - z0
            for i in range(17):
                for k in range(17):
                    pts.append((x0 - 0.02 * w + 1.04 * w * i / 16.0,
                                z0 - 0.02 * d + 1.04 * d * k / 16.0))
            for _ in range(120):
                pts.append((rng.uniform(x0 - 0.05 * w, x1 + 0.05 * w),
                            rng.uniform(z0 - 0.05 * d, z1 + 0.05 * d)))
            # Edges and corners exactly, and just either side of them.
            for x in (x0, x1):
                for dz in (0.0, 1e-3, -1e-3, 0.3):
                    pts.append((x + dz, rng.uniform(z0, z1)))
            for z in (z0, z1):
                for dx in (0.0, 1e-3, -1e-3, 0.3):
                    pts.append((rng.uniform(x0, x1), z + dx))
        return [(float(x), float(z)) for x, z in pts]

    cases = []

    def add(name, terrains, pts, source):
        coll = terrain_set.collision_terrain(terrains)
        scalar = [coll.get_height_at_safe(x, z) for x, z in pts]
        batch = coll.get_heights_at_safe(np.array([p[0] for p in pts]),
                                         np.array([p[1] for p in pts]))
        kill = None
        if coll.is_solid():
            kill = float(coll._layer_height_range()[0])
        welded = [len(t._weld_members) for t in terrains]
        cases.append({
            'name': name, **source,
            'bounds': [[t.min_chunk_x, t.max_chunk_x, t.min_chunk_z, t.max_chunk_z] for t in terrains],
            'holes': [[list(h) for h in t._holes] for t in terrains],
            'welded': welded,
            'solid': bool(coll.is_solid()),
            'kill_low': kill,
            'points': [[x, z] for x, z in pts],
            'scalar': [_num(h) for h in scalar],
            'batch': [_num(h) for h in batch.tolist()],
        })
        print('%-40s %5d points, welded %s, kill %s' % (name, len(pts), welded, kill))

    # -- The shipped maps --------------------------------------------------
    for name in SHIPPED:
        path = 'maps/%s.json' % name
        if not os.path.exists(os.path.join(REPO, path)):      # kept for these recordings alone
            path = 'fio-rs/diff/fixtures/maps/%s.json' % name
        with open(path, encoding='utf-8') as handle:
            level = json.load(handle)
        terrains = terrain_set.build_terrains(terrain_set.level_terrains(level), Terrain)
        add(name, terrains, points_for(terrains), {'map': path})

    # -- Synthetic records, one feature at a time ----------------------------
    flat_biome = {'name': 'flatish', 'base_height': 10.0, 'height_scale': 120.0,
                  'hills_scale': 0.004, 'hills_intensity': 0.9, 'valleys_enabled': True,
                  'valleys_scale': 0.003, 'valleys_depth': 0.25}

    def rec(**kw):
        base = {'seed': 7, 'chunk_size': 256.0, 'min_chunk_x': -1, 'max_chunk_x': 1,
                'min_chunk_z': -1, 'max_chunk_z': 1, 'custom_biome': dict(flat_biome)}
        base.update(kw)
        return base

    def single(name, record, extra_pts=()):
        record = json.loads(json.dumps(record))
        terrains = build([record])
        add(name, terrains, points_for(terrains, extra_pts), {'records': [record]})

    # Terraces.
    for mode, look in (
            ('smooth', {'terrace_mode': 'smooth', 'terrace_step': 9.0, 'terrace_ramp': 0.4}),
            ('sharp', {'terrace_mode': 'sharp', 'terrace_step': 10.0, 'terrace_ramp': 0.05}),
            ('blocks', {'terrace_mode': 'blocks', 'terrace_step': 8.0, 'block_size': 16.0}),
            ('blocks scaled', {'terrace_mode': 'blocks', 'terrace_step': 6.5, 'block_size': 24.0}),
            ('unknown mode', {'terrace_mode': 'stairs', 'terrace_step': 10.0}),
            ('clamped', {'terrace_mode': 'sharp', 'terrace_step': 1000, 'terrace_ramp': 0}),
            ('strings', {'terrace_mode': 'smooth', 'terrace_step': '15', 'terrace_ramp': 'x',
                         'block_size': None}),
            ('tiny blocks', {'terrace_mode': 'blocks', 'terrace_step': 0.5, 'block_size': 1}),
    ):
        extra = {}
        if mode == 'blocks scaled':
            extra = {'mesh_scale': 1.5, 'offset_x': 13.25, 'offset_z': -7.5, 'height_gain': 1.3}
        single('terrace ' + mode, rec(appearance=look, **extra))
    single('terrace sharp + sculpt + csg', rec(
        appearance={'terrace_mode': 'sharp', 'terrace_step': 12.0, 'terrace_ramp': 0.3},
        sculpt_offsets=[[0, 0, 25.0], [1, 0, 12.0], [5, 5, -30.0]],
        csg_subtractions=[[-100, -50, -100, 0, 400, 0]]))

    # Sculpt saved as tiles (as every map since tiles is saved).
    t = Terrain()
    t.from_dict(rec(seed=11, sculpt_grid_resolution=6.0))
    r = random.Random(5)
    t.sculpt_offsets = {(r.randint(-60, 60), r.randint(-60, 60)): r.uniform(-40, 40) for _ in range(900)}
    for gx in range(-80, 80):
        t.sculpt_offsets[(gx, 3)] = gx * 0.25
    t._touch_sculpt()
    tiled = t.to_dict()
    assert 'sculpt_tiles' in tiled and 'sculpt_offsets' not in tiled
    single('sculpt tiles', tiled)
    # Tiles over legacy triples (the tiles win), a damaged tile, a sparse
    # sculpt too wide to pack densely.
    mixed = json.loads(json.dumps(tiled))
    mixed['sculpt_offsets'] = [[0, 3, 99.0], [1000, 1000, 5.0], [-2, -2, 17.5]]
    mixed['sculpt_tiles'] = mixed['sculpt_tiles'] + [{'tile': [9, 9], 'data': '!!!'}, {'tile': [1.0, 2], 'data': 'eJw='}]
    single('sculpt tiles + legacy + damaged', mixed)
    t2 = Terrain()
    t2.from_dict(rec(seed=12, sculpt_grid_resolution=4.0))
    t2.sculpt_offsets = {(0, 0): 30.0, (1, 0): 20.0, (5000, -5000): 3.0, (-5000, 4999): 1.0,
                         (-3, 2): -12.5}
    t2._touch_sculpt()
    single('sculpt tiles sparse', t2.to_dict())

    # Heightmaps (a blob of each dtype class; additive and replace).
    r = np.random.RandomState(3)
    hm32 = r.rand(37, 53).astype(np.float32)
    hm64 = r.rand(20, 11)
    hm8 = (r.rand(16, 16) * 255).astype(np.uint8)
    hmi16 = (r.rand(9, 30) * 2000 - 1000).astype(np.int16)
    single('heightmap f32 additive', rec(heightmap_blob=_blob(hm32), heightmap_strength=80.0))
    single('heightmap f64 replace', rec(heightmap_blob=_blob(hm64), heightmap_strength=150.0,
                                        heightmap_blend='replace'))
    single('heightmap u8 additive + sculpt', rec(
        heightmap_blob=_blob(hm8), heightmap_strength=0.25,
        sculpt_offsets=[[0, 0, 25.0], [1, 1, -12.0], [-4, 2, 8.0]]))
    single('heightmap i16 replace + rect + gain', rec(
        heightmap_blob=_blob(hmi16), heightmap_strength=0.05, heightmap_blend='replace',
        height_rect=[-300.0, 200.0, -250.0, 300.0], height_gain=1.25, height_bias=-7.5,
        mesh_scale=1.5, csg_subtractions=[[0, -1000, 0, 200, 1000, 200]]))
    single('heightmap f32 replace + terrace', rec(
        heightmap_blob=_blob(hm32), heightmap_strength=60.0, heightmap_blend='replace',
        sculpt_offsets=[[2, 2, 10.0]],
        appearance={'terrace_mode': 'smooth', 'terrace_step': 7.0, 'terrace_ramp': 0.5}))
    single('heightmap f32 blocks', rec(
        heightmap_blob=_blob(hm32), heightmap_strength=60.0,
        appearance={'terrace_mode': 'blocks', 'terrace_step': 5.0, 'block_size': 12.0}))
    single('heightmap unreadable', rec(heightmap_blob='not base64 at all!', heightmap_strength=60.0))
    single('heightmap 1-D', rec(heightmap_blob=_blob(np.arange(5, dtype=np.float32))))

    # -- Several terrains ----------------------------------------------------
    def several(name, records, extent=None, extra_pts=()):
        records = json.loads(json.dumps(records))
        terrains = build(records)
        if extent is not None:
            fill(terrains, extent)
        add(name, terrains, points_for(terrains, extra_pts),
            {'records': records, 'extent': extent})

    a = rec(id='a' * 32, seed=3)
    b = rec(id='bbbb', seed=4, offset_x=1000.0, biome='desert_mesas', custom_biome=None)
    b.pop('custom_biome')
    several('two apart', [a, b])
    # Touching along x = 512 (a: -256..512, c: 512..1280), welded.
    c = rec(id='terrain-c', seed=9, offset_x=768.0, blend_width=1.5,
            custom_biome={'name': 'hills', 'base_height': 60.0, 'height_scale': 300.0,
                          'hills_scale': 0.006, 'hills_intensity': 1.1,
                          'mountains_enabled': True, 'mountains_scale': 0.004})
    join = [(512.0 + dx, z) for dx in (-300, -120, -40, -5, -1e-4, 0.0, 1e-4, 3, 40, 150, 300)
            for z in (-250.0, -200.0, -10.0, 0.0, 77.7, 250.0, 511.0)]
    several('two welded', [a, c], extra_pts=join)
    a_sculpt = dict(a, sculpt_offsets=[[90, 0, 40.0], [95, 3, -20.0], [96, -10, 15.0]],
                    height_gain=0.8, csg_subtractions=[[300, -100, -50, 420, 1000, 50]])
    several('welded + sculpt + csg + gain', [a_sculpt, c], extra_pts=join)
    # An L of three, one built as blocks (welded to none), one switched off.
    d = rec(id='dd', seed=10, offset_z=768.0, appearance={'terrace_mode': 'blocks'})
    e = rec(id='ee', seed=11, offset_x=768.0, offset_z=768.0, enabled=False)
    several('three: blocks + off', [a, c, d, e], extra_pts=join)
    f = rec(id='ff', seed=12, offset_z=896.0, mesh_scale=2.0, chunk_size=128.0,
            min_chunk_x=-3, max_chunk_x=2, min_chunk_z=-3, max_chunk_z=2)
    several('four welded', [a, c, f, dict(e, enabled=True)], extra_pts=join)
    # Overlapping: the first wins where both are.
    g = rec(id='gg', seed=13, offset_x=200.0, offset_z=150.0, solid=False)
    several('overlapping', [a, g])
    several('first not solid', [dict(a, solid=False), b])
    # Filled over a Big World: the first over the world, the others holes
    # in it, welded to it along their edges.
    h = rec(id='hh', seed=14, offset_x=2000.0, offset_z=-500.0, min_chunk_x=0, max_chunk_x=1,
            min_chunk_z=0, max_chunk_z=0)
    hole = [(x, z) for x in (1990.0, 2000.0, 2001.0, 2100.0, 2500.0, 2511.9, 2512.0, 2530.0)
            for z in (-510.0, -500.0, -499.0, -400.0, -244.0, -243.9, -230.0)]
    several('filled with a hole', [a, h], extent=(-4096.0, -4096.0, 4096.0, 4096.0),
            extra_pts=hole)
    several('filled alone', [a], extent=(-2000.0, -1500.0, 2600.0, 3000.0))

    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump({'cases': cases}, handle, separators=(',', ':'))
        handle.write('\n')
    print('%d cases, %d bytes' % (len(cases), os.path.getsize(OUT)))


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
