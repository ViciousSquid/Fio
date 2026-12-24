"""Emit terrain height fixtures for the Rust port (fio-sim/src/terrain.rs).

Per case: a ``terrain_data`` record (or the shipped ``map`` it is read from), the bounds after an optional
``set_world_extent``, and what ``Terrain.get_height_at_safe`` answers at a
spread of points with no chunk built (the height function -- what a
head-less session's collision reads).  Also NumPy's legacy permutation
tables (``PerlinNoise(seed).perm[:256]``) for a few seeds.

    python fio-rs/diff/python/emit_terrain_fixtures.py

Writes ``fio-rs/diff/fixtures/terrain/heights.json``.  Run from the
repository root in the oracle's environment.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(HERE, '..', 'fixtures', 'terrain', 'heights.json')


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from engine.terrain import BIOMES, PerlinNoise, Terrain
    out = {'perm': {}, 'cases': []}
    for seed in (0, 1, 42, 1042, 2042, 123456789, 4294965295):
        out['perm'][str(seed)] = [int(v) for v in PerlinNoise(seed).perm[:256]]
    with open(os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'maps', 'BigWorld_streaming_test.json'), encoding='utf-8') as handle:
        shipped = json.load(handle)['terrain_data']
    cases = [('BigWorld_streaming_test', shipped, None),
             ('BigWorld_streaming_test filled', shipped, (-1.0e7, -1.0e7, 1.0e7, 1.0e7)),
             ('defaults', {}, None)]
    for index, key in enumerate(sorted(BIOMES)):
        cases.append(('preset ' + key, {'biome': key, 'seed': 7 + index}, (-4096.0, -4096.0, 4096.0, 4096.0)))
    cases.append(('custom all features', {
        'seed': 99, 'chunk_size': 128.0, 'offset_x': 37.5, 'offset_z': -12.25, 'offset_y': 20.0,
        'min_chunk_x': -40, 'max_chunk_x': 40, 'min_chunk_z': -40, 'max_chunk_z': 40,
        'height_gain': 1.5, 'height_bias': -30.0,
        'custom_biome': {'name': 'x', 'base_height': 5.0, 'height_scale': 320, 'hills_scale': 0.006,
                         'hills_intensity': 0.9, 'mountains_enabled': True, 'mountains_scale': 0.004,
                         'mountains_intensity': 1.3, 'mountains_sharpness': 0.4, 'valleys_enabled': 1,
                         'valleys_scale': 0.0035, 'valleys_depth': 0.3, 'plateaus_enabled': True,
                         'plateaus_scale': 0.0045, 'plateaus_intensity': 0.8, 'plateaus_flatness': 0.75},
        'sculpt_grid_resolution': 8.0,
        'sculpt_offsets': [[0, 0, 12.5], [1, 0, -3.0], [0, 1, 7.25], [-5, 9, 40.0], [30, -30, -18.0]],
        'csg_subtractions': [[-200.0, -1000.0, -200.0, -100.0, 1000.0, -100.0], [300, 90, 300, 400, 10, 380]],
    }, None))
    cases.append(('resized', {'seed': 5, 'biome': 'gentle_meadow', 'height_rect': [-300.0, 300.0, -200.0, 500.0],
                              'mesh_scale': 2.0, 'min_chunk_x': -8, 'max_chunk_x': 8,
                              'min_chunk_z': -8, 'max_chunk_z': 8}, None))
    cases.append(('off', {'enabled': False}, None))
    cases.append(('bad fields', {'seed': 'x', 'chunk_size': -4, 'solid': 0, 'min_chunk_x': 3, 'max_chunk_x': 1,
                                 'custom_biome': {'height_scale': 'tall', 'hills_scale': 0.01}}, None))
    rng = random.Random(20260101)
    for name, data, extent in cases:
        terrain = Terrain()
        terrain.from_dict(json.loads(json.dumps(data)))
        if extent is not None:
            terrain.set_world_extent(*extent, prune=False)
        points = [(0.0, 0.0), (-1.5555557012557983, 0.0), (0.5, -0.5), (255.99, 256.0), (-767.9, 767.9),
                  (768.0, 768.0), (768.0001, 0.0), (-150.0, -150.0), (350.0, 340.0), (-299.0, 499.0),
                  (1e6, -1e6)]
        for _ in range(60):
            span = rng.choice((8.0, 300.0, 1500.0, 9000.0))
            points.append((rng.uniform(-span, span), rng.uniform(-span, span)))
        heights = [terrain.get_height_at_safe(x, z) for x, z in points]
        out['cases'].append({
            'name': name, 'extent': extent,
            # The shipped map's own record is read from the map, not copied.
            **({'map': 'fio-rs/diff/fixtures/maps/BigWorld_streaming_test.json'} if data is shipped else {'terrain_data': data}),
            'solid': bool(terrain.is_solid()),
            'bounds': [terrain.min_chunk_x, terrain.max_chunk_x, terrain.min_chunk_z, terrain.max_chunk_z],
            'points': [[x, z] for x, z in points],
            'heights': [None if h is None else float(h) for h in heights],
        })
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(out, handle, separators=(',', ':'))
        handle.write('\n')
    print('%d cases, %d bytes' % (len(out['cases']), os.path.getsize(OUT)))


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
