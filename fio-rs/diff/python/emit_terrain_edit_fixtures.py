"""Emit the Terrain Editor's fixtures for the Rust port
(``fio-sim/src/terrain/edit.rs``, ``sculpt.rs``, ``stamps.rs``).

Two files:

* ``crates/fio-sim/src/terrain/presets.json``: the tables the editor offers,
  read by the port itself -- every biome (``BIOMES``), its texture layers,
  every look (``PRESETS`` applied to a plain appearance), every palette, and
  the record of a new terrain (``Terrain(seed=42).to_dict()``);
* ``diff/fixtures/terrain/edit.json``: edits made to a record and what
  Python made of it, sculpt dabs and the cells they left, stamps and the
  paint they baked (from textures given here, so that no image is read).

    python fio-rs/diff/python/emit_terrain_edit_fixtures.py

Run from the repository root in the oracle's environment.
"""
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
PRESETS = os.path.join(HERE, '..', '..', 'crates', 'fio-sim', 'src', 'terrain', 'presets.json')
OUT = os.path.join(HERE, '..', 'fixtures', 'terrain', 'edit.json')
ID = '0123456789abcdef0123456789abcdef'


def plain(v):
    return json.loads(json.dumps(v))


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    import numpy as np
    from engine import terrain_set, terrain_style
    from engine.terrain import BIOMES, Terrain

    def fresh():
        t = Terrain(seed=42)
        t.id = ID
        return t

    looks = []
    for key, label in terrain_style.PRESET_LABELS.items():
        a = terrain_style.apply_preset(terrain_style.TerrainAppearance(), key)
        looks.append([key, label, a.to_dict()])
    presets = {
        'biomes': [[k, b.to_dict(), terrain_style.BIOME_LAYER_HEIGHTS.get(
            k, terrain_style.DEFAULT_LAYER_HEIGHTS)] for k, b in BIOMES.items()],
        'looks': looks,
        'palettes': [[k, terrain_style.PALETTE_LABELS[k], c]
                     for k, c in terrain_style.PALETTES.items()],
        'terrain': dict(fresh().to_dict(), id=''),
    }
    with open(PRESETS, 'w', encoding='utf-8') as f:
        json.dump(presets, f, separators=(',', ':'))
        f.write('\n')

    # -- edits of the record ------------------------------------------------
    t = fresh()
    edits = []

    def edit(op, *args):
        fn = {'biome': t.set_biome, 'look': t.apply_appearance_preset,
              'resize_palette': t.resize_palette,
              'palette_color': t.set_palette_color,
              'mesh_scale': t.set_mesh_scale}.get(op)
        if op == 'appearance':
            t.set_appearance(**args[0])
        elif op == 'grass':
            t.set_grass(t.grass_enabled, **args[0])
        elif op == 'biome_value':
            setattr(t.biome, args[0], args[1])
        else:
            fn(*args)
        edits.append({'op': op, 'args': plain(args), 'record': plain(t.to_dict())})

    edit('biome', 'desert_mesas')
    edit('appearance', {'layer_blend': 0.12, 'slope_rock': 0.4})
    edit('appearance', {'layer_heights': [0.6, 0.2, 0.4]})
    edit('appearance', {'terrace_mode': 'smooth', 'terrace_step': 500.0})
    edit('appearance', {'strata_layers': 200})
    edit('look', 'retro_tiles')
    edit('appearance', {'strata': False})
    edit('appearance', {'light_steps': 5})
    edit('palette_color', 2, [0.1, 1.5, -0.2])
    edit('resize_palette', 8)
    edit('resize_palette', 1)
    edit('look', 'voxel_blocks')
    edit('appearance', {'palette': 'custom'})
    edit('appearance', {'fixed_lighting': True})
    edit('look', 'canyon_strata')
    edit('biome_value', 'hills_scale', 0.012)
    edit('biome_value', 'mountains_enabled', True)
    edit('grass', {'density': 9.0})
    edit('grass', {'height': 1000.0})
    edit('grass', {'color': [0.2, 0.9, 3.0]})
    edit('biome', 'alpine_forest')
    edit('grass', {'tip_color': [0.9, 0.9, 0.1]})
    edit('grass', {'height_range': [0.8, 0.2]})
    edit('grass', {'color': 'ground', 'tip_color': 'auto', 'height_range': 'auto'})
    edit('mesh_scale', 4.0)

    # -- sculpt ---------------------------------------------------------------
    t = fresh()
    dabs = [('raise', 10.0, -7.5, 32.0, 20.0), ('raise', 40.3, 3.1, 4.0, 200.0),
            ('lower', -30.0, -7.5, 25.6, 13.0), ('smooth', 12.0, 0.0, 64.0, 1.0),
            ('smooth', 30.0, 0.0, 20.0, 0.35), ('flatten', 0.0, 0.0, 40.0, 0.9),
            ('raise', -500.0, 480.0, 256.0, 1.0), ('flatten', -500.0, 480.0, 90.0, 1.0)]
    sculpt = []
    for tool, x, z, r, s in dabs:
        if tool in ('raise', 'lower'):
            t.apply_sculpt_at(x, z, r, s if tool == 'raise' else -s)
        elif tool == 'smooth':
            t.smooth_sculpt_at(x, z, r, s)
        else:
            t.flatten_sculpt_at(x, z, r, s)
        cells = sorted(t.sculpt_offsets.items())
        sculpt.append({'tool': tool, 'at': [x, z], 'radius': r, 'strength': s,
                       'cells': len(cells),
                       'sum': math.fsum(v for _, v in cells),
                       'some': [[k[0], k[1], v] for k, v in cells[::97]]})
    sculpted = {'dabs': sculpt, 'tiles': t.to_dict()['sculpt_tiles']}

    # -- stamps -----------------------------------------------------------------
    def image(w, h, alpha):
        y, x = np.mgrid[0:h, 0:w]
        img = np.zeros((h, w, 4), np.uint8)
        img[..., 0] = 255 * x // max(w - 1, 1)
        img[..., 1] = 255 * y // max(h - 1, 1)
        img[..., 2] = 40 + 60 * ((x // 8 + y // 8) % 2)
        img[..., 3] = 255 if not alpha else 90 + 160 * ((x // 16) % 2)
        return img

    images = {'a.png': image(64, 64, False), 'b.png': image(48, 20, True)}

    def painted(chunk, stamps, offset=(0.0, 0.0)):
        t = fresh()
        t.set_mesh_scale(chunk / 256.0)
        t.offset_x, t.offset_z = offset
        t._paint_image_cache.update(images)
        for i, (tex, x, z, r, f, o, a, tiled) in enumerate(stamps):
            s = t.make_paint_stamp(x, z, r, tex, f, o, a, f'{i:032x}', tiled)
            t.paint_stamps.append(s)
            t._invalidate_stamp_index()
            t._bake_stamp(s, None, None)
        return t

    def paint_of(t):
        return [[e['coord'], e['data']] for e in t._serialize_texture_paint()]

    cases = []
    for name, chunk, offset, stamps in [
        ('plain', 256, (0.0, 0.0), [('a.png', 30.0, 20.0, 24.0, 0.25, 1.0, 0.0, True)]),
        ('hard edge over a chunk edge', 256, (0.0, 0.0),
         [('a.png', 0.5, 10.0, 20.0, 0.0, 1.0, 0.0, True)]),
        ('translucent, overlapping', 256, (0.0, 0.0),
         [('a.png', 30.0, 20.0, 24.0, 0.5, 0.6, 0.0, True),
          ('b.png', 40.0, 28.0, 20.0, 0.25, 0.8, 0.0, True)]),
        ('turned', 256, (0.0, 0.0), [('b.png', 60.0, 60.0, 30.0, 0.25, 1.0, 0.7, True)]),
        ('one copy', 256, (0.0, 0.0), [('b.png', 60.0, 60.0, 30.0, 0.25, 1.0, 0.0, False),
                                       ('a.png', 90.0, 60.0, 30.0, 0.1, 0.9, 1.1, False)]),
        ('a bigger, moved chunk', 512, (13.0, -7.25),
         [('a.png', 30.0, 20.0, 60.0, 0.25, 1.0, 0.0, True)]),
    ]:
        t = painted(chunk, stamps, offset)
        case = {'name': name, 'chunk_size': chunk, 'offset': list(offset),
                'stamps': [dict(s) for s in t.paint_stamps], 'paint': paint_of(t)}
        t.move_paint_stamps([t.paint_stamps[0]['id']], 7.0, -12.5)
        case['moved'] = paint_of(t)
        cases.append(case)

    # -- places -------------------------------------------------------------
    fits = []
    for lo, hi in [((0, 0, 0), (700, 64, 300)), ((-900.5, -32, 10), (-380, 200, 700)),
                   ((0, 16, 0), (8, 24, 8)), ((0, 0, 0), (384, 64, 640))]:
        t = fresh()
        size = t.fit_to_box(lo, hi)
        fits.append({'lo': lo, 'hi': hi, 'size': size, 'record': plain(t.to_dict())})
    snaps = []
    b = fresh()
    for ox, oz in [(1290.0, 0.0), (1250.0, 25.0), (1330.0, 0.0), (-1300.0, -31.0)]:
        a = fresh()
        a.offset_x, a.offset_z = ox, oz
        snaps.append({'offset': [ox, oz], 'by': terrain_set.snap_offset(a, [b, a])})

    # -- the 2D views' handles ------------------------------------------------
    t = fresh()
    t.set_bounds(-1, 1, -1, 0)
    t.apply_sculpt_at(-250.0, 20.0, 60.0, 30.0)
    t.apply_sculpt_at(500.0, -200.0, 80.0, -12.0)
    t.apply_sculpt_at(500.0, 250.0, 90.0, 9.0)
    resizes = [{'record': plain(t.to_dict())}]
    for op, *args in [('chunks', 1, 0, 0, 0), ('chunks', 0, 2, 0, 1), ('scale', 1.75, -20.0),
                      ('chunks', -1, 0, 1, -1), ('raise', 24.0), ('chunks', 0, -9, 0, 0),
                      ('chunks', 1, 1, 1, 1), ('chunks', 0, 0, -20, 0), ('scale', 0.5, 4.0),
                      ('chunks', 0, 0, 0, 0)]:
        did = (t.resize_chunks(*args) if op == 'chunks' else
               t.scale_heights(*args) if op == 'scale' else t.raise_heights(*args))
        cells = sorted(t.sculpt_offsets.items())
        rec = plain(t.to_dict())
        rec.pop('sculpt_tiles', None)
        resizes.append({'op': op, 'args': args, 'did': bool(did), 'record': rec,
                        'cells': len(cells), 'sum': math.fsum(v for _, v in cells),
                        'some': [[k[0], k[1], v] for k, v in cells[::131]]})

    out = {'edits': edits, 'sculpt': sculpted,
           'images': [[k, v.shape[1], v.shape[0], v.reshape(-1).tolist()]
                      for k, v in images.items()],
           'stamps': cases, 'fits': fits, 'snaps': snaps, 'resizes': resizes}
    with open(OUT, 'w', encoding='utf-8') as f:
        json.dump(out, f, separators=(',', ':'))
        f.write('\n')


if __name__ == '__main__':
    main()
