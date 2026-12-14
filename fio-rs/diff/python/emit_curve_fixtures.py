"""Emit the curve collision meshes of shipped maps for fio-physics' tests.

    python fio-rs/diff/python/emit_curve_fixtures.py

Writes ``fio-rs/diff/fixtures/curves/collision.json``: for each solid curve
of each listed map, ``engine.patch_geometry.collision_triangles`` (float64,
written by ``repr``) -- what ``LogicCollision.build_curve_collision_brushes``
files as the curve's mesh proxy.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'curves'))
MAPS = ("maps/Portal_Test.json", "maps/Office_1970s_Halls_Test.json",
        "maps/Terrain_Test_medium.json", "maps/Terrain_Test_medium2.json",
        "maps/Terrain_Test_small.json", "maps/Terrain_Test_small2.json")


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from engine import patch_geometry
    out = {}
    for level in MAPS:
        with open(level, encoding='utf-8') as handle:
            data = json.load(handle)
        curves = []
        for index, brush in enumerate(data.get('brushes', [])):
            if not patch_geometry.is_curve(brush) or not patch_geometry.collides(brush):
                continue
            verts, normals = patch_geometry.collision_triangles(brush)
            curves.append({'brush': index, 'verts': verts.tolist(),
                           'normals': normals.tolist()})
        out[level] = curves
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'collision.json'), 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(out, handle, separators=(',', ':'))
        handle.write('\n')
    print({k: [len(c['verts']) for c in v] for k, v in out.items()})


if __name__ == '__main__':
    main()
