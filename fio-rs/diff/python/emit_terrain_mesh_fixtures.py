"""Emit drawn-terrain fixtures for the Rust port (fio-sim/src/terrain/*).

What a renderer is handed for a map's terrain(s), for the cases of
``features.json`` (run emit_terrain_feature_fixtures.py first) that differ
in it, the shipped maps, and a few of this file's own for grass:

* per terrain: ``_layer_height_range``, the skirt and weld a frame
  publishes, the biome gradient's rows, which edge chunks have which walls,
  which chunks are pinned to the finest detail or lie in a hole;
* a few chunks' bordered height grids at each detail, Blocks meshes and
  grass blades (float32, base64);

and ``lod``: what ``TerrainTable.schedule`` asks for frame by frame along
camera paths, streaming and not, on a terrain wide enough for every detail.

    PYTHONHASHSEED=0 python fio-rs/diff/python/emit_terrain_mesh_fixtures.py

Writes ``fio-rs/diff/fixtures/terrain/mesh.json``. Run from the repository
root in the oracle's environment.
"""
import base64
import json
import os
import sys
import types

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
DIR = os.path.join(HERE, '..', 'fixtures', 'terrain')

CASES = ['BigWorld_streaming_test', 'Terrain_Test_medium', 'Terrain_Test_medium2',
         'Terrain_Test_small', 'Terrain_Test_small2', 'Topdown_example',
         'terrace smooth', 'terrace sharp', 'terrace blocks', 'terrace blocks scaled',
         'terrace tiny blocks', 'terrace sharp + sculpt + csg', 'sculpt tiles',
         'heightmap i16 replace + rect + gain', 'heightmap f32 blocks',
         'two apart', 'two welded', 'welded + sculpt + csg + gain',
         'three: blocks + off', 'four welded', 'overlapping', 'filled with a hole']


def b64(arr):
    import numpy as np
    return base64.b64encode(np.ascontiguousarray(arr, dtype='<f4').tobytes()).decode('ascii')


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    import numpy as np
    from engine import terrain_set, terrain_style
    from engine.renderer.core.terrain_gl import TerrainGL
    from engine.terrain import Terrain

    def build(records):
        return terrain_set.build_terrains(terrain_set.level_terrains(
            {'terrain_data': records[0], 'additional_terrains': records[1:]}), Terrain)

    def fill(terrains, extent):
        # The editor's fill, which remembers the authored bounds
        # (Terrain.editor_fill_world): the height range is theirs. (Rust's is
        # in Play too.)
        filled = terrains[0]
        filled._authored_bounds = (filled.min_chunk_x, filled.max_chunk_x,
                                   filled.min_chunk_z, filled.max_chunk_z)
        filled.set_world_extent(*extent, prune=False)
        if len(terrains) > 1:
            filled.set_holes([(x0, x1, z0, z1) for (x0, x1), (z0, z1) in
                              (o.get_terrain_bounds() for o in terrains[1:])])
            terrain_set.weld_terrains(terrains)

    averages = terrain_style.terrain_texture_averages()
    out = []

    def add(name, terrains, source):
        rows = []
        for t in terrains:
            table = t.table
            bounds = (t.min_chunk_x, t.max_chunk_x, t.min_chunk_z, t.max_chunk_z)
            # Not every chunk of a filled world: the authored ground's and
            # those round the holes.
            wide = (bounds[1] - bounds[0] + 1) * (bounds[3] - bounds[2] + 1) > 400
            cx, cz = np.meshgrid(np.arange(bounds[0], bounds[1] + 1),
                                 np.arange(bounds[2], bounds[3] + 1), indexing='ij')
            cx, cz = cx.ravel(), cz.ravel()
            slots = table.ensure_many(cx, cz, t.chunk_size, t.offset_x, t.offset_z)
            coords = table.coord[slots]
            pinned = t._joined_edge_slots(slots)
            in_hole = t._hole_chunks(coords[:, 0], coords[:, 1])
            skirt = t._published_skirt()
            sides = []
            if skirt is not None:
                box = tuple(skirt)
                sides = [[int(coords[i][0]), int(coords[i][1]), side] for i, side in
                         TerrainGL.edge_sides(table.world[slots], table.size[slots], box)]
            weld = t._published_weld()
            count, H, C, W, D = t.gradient_uniforms()
            row = {
                'range': [float(v) for v in t._layer_height_range()],
                'skirt': None if skirt is None else [float(v) for v in skirt[:7]],
                'strata': None if skirt is None else
                    [float(v) for v in TerrainGL.strata_levels(*skirt[4:7])]
                    + [float(TerrainGL.bed_thickness(skirt[4], skirt[6], skirt[7])),
                       float(TerrainGL.soil_scale(skirt[4], skirt[6]))],
                'weld': None if weld is None else {
                    'band': weld[0], 'reach': weld[5], 'waves': weld[4],
                    'rects': [look[0] for look in weld[2]],
                    'holes': [look[6] for look in weld[2]],
                    'own_holes': list(weld[3]),
                    'look_waves': [look[7] for look in weld[2]]},
                'grass_active': bool(t._grass_active()),
                'gradient': [int(count), b64(H), b64(C), b64(W), b64(D)],
                'sides': sides,
                'pinned': [c for c, hit in zip(coords.tolist(), pinned) if hit],
                'in_hole': [c for c, hit in zip(coords.tolist(), in_hole) if hit],
                'grids': [], 'blocks': [], 'grass': []}
            mid = ((bounds[0] + bounds[1]) // 2, (bounds[2] + bounds[3]) // 2)
            picks = [(bounds[0], bounds[2]), mid, (bounds[1], mid[1])]
            if wide:
                picks = [(0, 0), mid] + [tuple(c) for c in row['pinned'][:3]]
            if name == 'four welded' or name == 'two welded':
                picks += [tuple(c) for c in row['pinned'][:2]]
            for n, (x, z) in enumerate(dict.fromkeys(picks)):
                slot = int(table.ensure(x, z, t.chunk_size, t.offset_x, t.offset_z))
                if t.appearance.terrace_mode == 'blocks':
                    if n < 2:
                        # Vertices spread through the mesh, not a whole
                        # triangle at a time.
                        mesh = t._block_mesh(slot)
                        step = max(1, len(mesh) // 400) | 1
                        row['blocks'].append([x, z, len(mesh), step, b64(mesh[::step])])
                    continue
                for res in ((48, 32, 16, 8) if n == 1 and 'map' in source else (16,)):
                    row['grids'].append([x, z, res, b64(t._chunk_heights(slot, res))])
                if t._grass_active() and n < 3:
                    t._build_chunk(slot, 48)
                    blades = t._generate_grass_blades(slot)
                    # Evenly through a thick field, every blade's place kept.
                    step = max(1, len(blades) // 120)
                    row['grass'].append([x, z, len(blades), step, b64(blades[::step])])
            rows.append(row)
        out.append({'name': name, **source, 'terrains': rows})
        print('%-40s %s' % (name, ['%d/%d/%d' % (len(r['grids']), len(r['blocks']),
                                                len(r['grass'])) for r in rows]))

    with open(os.path.join(DIR, 'features.json'), encoding='utf-8') as handle:
        features = {c['name']: c for c in json.load(handle)['cases']}
    for name in CASES:
        case = features[name]
        if 'map' in case:
            with open(case['map'], encoding='utf-8') as handle:
                terrains = terrain_set.build_terrains(
                    terrain_set.level_terrains(json.load(handle)), Terrain)
            add(name, terrains, {'map': case['map']})
            continue
        terrains = build(case['records'])
        if case.get('extent'):
            fill(terrains, case['extent'])
        add(name, terrains, {'records': case['records'], 'extent': case.get('extent')})

    # -- Grass, under each kind of ground colour, and across a weld. ---------
    base = features['two welded']['records']

    def grass(name, looks, records=base[:1]):
        records = json.loads(json.dumps(records))
        for record, look in zip(records, looks):
            record.update({'grass_enabled': True, 'grass_density': 0.02, **look})
        add(name, build(records), {'records': records, 'extent': None})

    grass('grass textured', [{'use_textures': True}])
    grass('grass gradient', [{'use_textures': False}])
    grass('grass flat', [{'flat_mode': True}])
    grass('grass own colour', [{'grass_color_custom': True, 'grass_color': [0.3, 0.6, 0.1]}])
    grass('grass palette', [{'appearance': {'color_mode': 'palette'}}])
    grass('grass bands', [{'appearance': {
        'color_mode': 'bands', 'band_height': 14.0,
        'palette': [[0.1, 0.2, 0.3], [0.7, 0.4, 0.2], [0.5, 0.9, 0.4]]}}])
    grass('grass sharp terrace', [{'appearance': {'terrace_mode': 'sharp', 'terrace_step': 10.0},
                                   'grass_density': 0.1}])
    grass('grass across a weld', [
        {'use_textures': False},
        {'grass_density': 0.05, 'grass_height': 12.0, 'grass_color_custom': True,
         'grass_color': [0.2, 0.3, 0.9]}], base)
    grass('grass across a weld to none', [{'use_textures': False}, {'grass_enabled': False}], base)

    # -- What is asked for, frame by frame. -----------------------------------
    lod = []
    for name, streaming, records in (
            ('all resident', None, [{'seed': 3, 'chunk_size': 1024.0, 'min_chunk_x': -14,
                                     'max_chunk_x': 14, 'min_chunk_z': -6, 'max_chunk_z': 6}]),
            ('streamed', 3000.0, [{'seed': 3, 'chunk_size': 512.0, 'min_chunk_x': -30,
                                   'max_chunk_x': 30, 'min_chunk_z': -30, 'max_chunk_z': 30}]),
            ('streamed far', 9000.0, [{'seed': 3, 'chunk_size': 1024.0, 'min_chunk_x': -30,
                                       'max_chunk_x': 30, 'min_chunk_z': -12, 'max_chunk_z': 12}]),
            ('joined', None, [
                {'id': 'a', 'seed': 3, 'chunk_size': 1024.0, 'min_chunk_x': -12, 'max_chunk_x': 2,
                 'min_chunk_z': -3, 'max_chunk_z': 3},
                {'id': 'b', 'seed': 4, 'chunk_size': 1024.0, 'min_chunk_x': 3, 'max_chunk_x': 12,
                 'min_chunk_z': -3, 'max_chunk_z': 3}])):
        terrains = build(records)
        for t in terrains:
            t.BACKGROUND_BUILDS = False
            t.MAX_UPDATES_PER_FRAME = 10 ** 9
            t.UPDATE_BUDGET_MS = 1e9
            if streaming:
                t.set_streaming(True, streaming)
        path = ([(0.0, 0.0)] * 2 + [(400.0 * i, 130.0 * i) for i in range(30)]
                + [(12000.0, 3900.0)] * 14 + [(-9000.0, 100.0)] * 13)
        frames = []
        for x, z in path:
            asked = []
            for i, t in enumerate(terrains):
                def built(slot, res, t=t, i=i):
                    asked.append([i, *t.table.coord[slot].tolist(), res])
                    side = res + 3
                    t.table.store(slot, res, t.LOD_RESOLUTIONS.index(res),
                                  np.zeros((side, side), dtype=np.float32))
                t._build_chunk = built
                t.advance(types.SimpleNamespace(x=x, y=0.0, z=z), None)
            frames.append([x, z, [t.table.count for t in terrains], asked])
        lod.append({'name': name, 'stream': streaming, 'records': records, 'frames': frames})
        print(name, sum(len(f[3]) for f in frames), 'builds')

    path = os.path.join(DIR, 'mesh.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump({'averages': averages.tolist(), 'cases': out, 'lod': lod}, handle,
                  separators=(',', ':'))
        handle.write('\n')
    print('%d cases, %d bytes' % (len(out), os.path.getsize(path)))


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
