"""Emit curve tessellations, seams and tool results for fio-geometry's tests.

    python fio-rs/diff/python/emit_curve_tool_fixtures.py

Writes ``fio-rs/diff/fixtures/curves/tools.json``: a list of cases, each an
operation of ``engine/patch_geometry.py``, ``patch_tools.py``,
``patch_seams.py`` or ``patch_corner_tex.py`` with its input and what Python
gave (``error``: the sentence it refused with). Numbers have 13 significant
digits; ``crates/fio-geometry/tests/patch_tools.rs`` replays them.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'curves'))


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    import numpy as np
    from engine import brush_geometry, patch_corner_tex, patch_geometry as pg, patch_seams, patch_tools as pt

    cases = []

    def plain(v):
        if isinstance(v, dict):
            return {str(k): plain(x) for k, x in v.items()
                    if not str(k).startswith('_') and k != 'id'}
        if isinstance(v, np.ndarray):
            return plain(v.tolist())
        if isinstance(v, (list, tuple)):
            return [plain(x) for x in v]
        if isinstance(v, (bool, np.bool_)):
            return bool(v)
        if isinstance(v, (float, np.floating)):
            return float(f'{float(v):.13g}') + 0.0
        if isinstance(v, np.integer):
            return int(v)
        return v

    def case(op, args, run):
        """*args* is written before *run*, which may change them."""
        entry = {'op': op, **plain(args)}
        try:
            entry['out'] = plain(run())
        except pt.PatchError as e:
            entry['error'] = str(e)
        cases.append(entry)

    rng = np.random.default_rng(20261222)

    def bumpy(h, w):
        """An irregular grid: nothing about it is special."""
        x, z = np.meshgrid(np.linspace(-90, 110, w), np.linspace(80, -70, h))
        g = np.stack([x, 20 * np.sin(x / 40) + 9 * np.cos(z / 30), z], axis=-1)
        return np.round((g + rng.uniform(-6, 6, g.shape)) * 8) / 8

    def curve(g, **kw):
        return pt.new_curve(np.asarray(g, float), texture='rock.png', **kw)

    lo, hi = np.array([-48.0, 16.0, 8.0]), np.array([80.0, 208.0, 104.0])
    shapes = {k: pt.shape_curve(k, lo, hi, width=5, height=3) for k in pt.SHAPES}
    grids = {'bumpy_5x3': bumpy(5, 3), 'bumpy_3x7': bumpy(3, 7), 'bumpy_7x5': bumpy(7, 5)}

    # Shapes and presets.
    for k in pt.SHAPES:
        for size in ((3, 3), (7, 5)) if k == 'mesh' else ((3, 3),):
            case('shape', {'kind': k, 'lo': lo, 'hi': hi, 'width': size[0], 'height': size[1]},
                 lambda: pt.shape_curve(k, lo, hi, texture='rock.png', width=size[0], height=size[1]))
    case('shape', {'kind': 'mesh', 'lo': lo, 'hi': hi, 'width': 4, 'height': 3},
         lambda: pt.shape_curve('mesh', lo, hi, width=4, height=3))
    for k in pg.PRESETS:
        case('preset', {'kind': k, 'base': [32.0, -16.0, 5.5]},
             lambda: pg.make_curve(k, (32.0, -16.0, 5.5), texture='rock.png'))
        box = {'pos': [10.0, 40.0, -20.0], 'size': [64.0, 80.0, 48.0],
               'textures': {'south': 'brick.png', 'top': 'grass.png'}}
        case('from_brush', {'kind': k, 'brush': box}, lambda: pg.curve_from_brush(k, box))

    # What is drawn.
    drawn = [(k, shapes[k]) for k in ('cylinder', 'dome', 'cone', 'bevel', 'arch', 'sphere')]
    drawn += [(k, curve(g)) for k, g in grids.items()]
    for name, c in drawn:
        for sub, inverted, flat in (([3, 2], False, False), ([2, 4], True, False),
                                    ([1, 3], False, True), ([2, 2], True, True)):
            b = dict(c)
            b['patch'] = dict(c['patch'], subdivisions=sub, inverted=inverted, cap_texture=flat)
            b.pop('_patch_mesh', None)

            def run():
                m = pg.tessellate(b['patch'])
                return {'positions': m.positions, 'normals': m.normals, 'uvs': m.uvs,
                        'indices': m.indices, 'rows': m.rows, 'cols': m.cols, 'extent': m.extent}
            case('mesh', {'brush': b}, run)
        case('wire', {'brush': c}, lambda: pg.wire_grid(c))
        case('cage', {'brush': c}, lambda: pg.cage_lines(c['patch']))
        rays = []
        for _ in range(24):
            o = rng.uniform(-260, 260, 3)
            d = rng.uniform(-60, 60, 3) - o
            rays.append((np.round(o, 3), np.round(d / np.linalg.norm(d), 6)))
        case('rays', {'brush': c, 'rays': rays},
             lambda: [pg.ray_hit(c, o, d) for o, d in rays])

    # Sections added and removed.
    for name, g in list(grids.items()) + [('line31', bumpy(3, 31)), ('tall31', bumpy(31, 3))]:
        block = pg.make_patch(g)
        for rows, cols in ((1, 0), (0, 1), (-1, 0), (0, -1), (1, -1)):
            for at in (None, 0, 1, 99):
                def run():
                    r = pg.resize_grid(block, rows, cols, at)
                    return None if r is None else pg.grid(r)
                case('resize', {'grid': pg.grid(block), 'rows': rows, 'cols': cols, 'at': at}, run)

    # The tools.
    tooled = {k: pg.world_points(shapes[k]) for k in shapes} | grids
    for name, g in tooled.items():
        case('normals', {'grid': g, 'inverted': False}, lambda: pt.control_normals(g))
        case('normals', {'grid': g, 'inverted': True}, lambda: pt.control_normals(g, True))
        case('facing', {'grid': g}, lambda: pt.mean_facing(g))
        case('transpose', {'grid': g}, lambda: pt.transpose(g))
        for which in pt.EVEN_SPACING:
            case('even', {'grid': g, 'which': which}, lambda: pt.space_evenly(g, which))
        for mode in pt.REDISPERSE:
            case('redisperse', {'grid': g, 'mode': mode}, lambda: pt.redisperse(g, mode))
        for inverted in (False, True):
            c = curve(g, inverted=inverted, solid=True, subdivisions=[6, 5])
            c['tint'] = [0.5, 0.25, 1.0]
            for kind in (None,) + pt.CAP_KINDS:
                case('cap', {'brush': c, 'kind': kind}, lambda: pt.cap(c, kind))
            case('thicken', {'brush': c, 'amount': 8.0, 'seams': True}, lambda: pt.thicken(c, 8.0))
        case('thicken', {'brush': c, 'amount': -3.5, 'seams': False},
             lambda: pt.thicken(c, -3.5, False))
        case('axes', {'grid': g}, lambda: pt.bend_axes(g))
        for line, index, pivot, upper, angle, axis in (
                ('row', 1, 1, True, 30.0, (0, 0, 1)), ('column', 1, 2, False, -75.0, (1, 2, 0)),
                ('row', 9, 0, True, 10.0, (0, 1, 0))):
            case('bend', {'grid': g, 'line': line, 'index': index, 'pivot': pivot, 'upper': upper,
                          'angle': angle, 'axis': axis},
                 lambda: pt.bend(g, line, index, pivot, upper, angle, axis))
        centre = (g.reshape(-1, 3).min(axis=0) + g.reshape(-1, 3).max(axis=0)) / 2
        for axis in ((0.0, 0.0, 1.0), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)):
            case('frame', {'grid': g, 'axis': axis}, lambda: pt.bend_frame(g, axis))
            for off, angle in (((100.0, 10.0, 130.0), 90.0), ((-150.0, 0.0, 0.0), -35.0),
                               ((0.0, -140.0, 60.0), 180.0), ((60.0, 90.0, -70.0), 15.0)):
                at = centre + np.array(off)
                case('wrap', {'grid': g, 'axis': axis, 'centre': at, 'angle': angle},
                     lambda: pt.wrap_bend(g, axis, at, angle))
    pipe = pt.unit_shape('cylinder') * (16.0, 64.0, 16.0)
    for angle in (0.0, 7.0, 45.0, 90.0, 180.0, 270.0, 359.0, -90.0, -200.0):
        for r in (20.0, 64.0, 200.0):
            for g in (pipe, np.swapaxes(pipe, 0, 1)):
                case('wrap', {'grid': g, 'axis': (0.0, 0.0, 1.0), 'centre': (r, 20.0, 0.0), 'angle': angle},
                     lambda: pt.wrap_bend(g, (0.0, 0.0, 1.0), (r, 20.0, 0.0), angle))
    case('wrap', {'grid': pipe, 'axis': (0.0, 0.0, 1.0), 'centre': (0.0, 20.0, 0.0), 'angle': 10.0},
         lambda: pt.wrap_bend(pipe, (0.0, 0.0, 1.0), (0.0, 20.0, 0.0), 10.0))

    # Where curves touch.
    def moved(g, by):
        return np.asarray(g) + np.asarray(by, float)
    cyl = pg.world_points(shapes['cylinder'])
    height = np.array([0.0, hi[1] - lo[1], 0.0])
    b5 = grids['bumpy_5x3']
    fold = b5.copy()
    fold[1:, :, 1] += np.linspace(40, 200, 4)[:, None]
    scenes = {
        'stacked': [curve(cyl, subdivisions=[3, 2]), curve(moved(cyl, height), subdivisions=[5, 1])],
        'chain': [curve(moved(cyl, height * k), subdivisions=[s, 2]) for k, s in enumerate((2, 6, 3))],
        'capped': [curve(cyl)] + pt.cap(curve(cyl)),
        'thick': [curve(b5, subdivisions=[2, 3])] + pt.thicken(curve(b5, subdivisions=[4, 2]), 8.0),
        'transposed': [curve(b5, subdivisions=[2, 3]),
                       curve(pt.transpose(b5[::-1] * (1, 1, -1) + (0, 0, 2 * 80.0)), subdivisions=[4, 2])],
        'split': [curve(b5[:3], subdivisions=[2, 2]), curve(b5[2:], subdivisions=[3, 4]),
                  curve(pt.transpose(b5[2:])[:, ::-1], subdivisions=[3, 1], inverted=True)],
        'crease': [curve(b5), curve(np.concatenate([b5[:1], fold[1:]])[:3])],
        'apart': [curve(cyl), curve(moved(cyl, (500, 0, 0)))],
        'mixed': [{'pos': [0.0] * 3, 'size': [8.0] * 3}, curve(b5[:3]), curve(b5[2:])],
    }
    for name, brushes in scenes.items():
        for b in brushes:
            if pg.is_curve(b):
                b.pop('_patch_mesh', None)
        case('edges', {'name': name, 'brushes': brushes}, lambda: patch_seams.shared_edges(brushes))

        def run():
            seams = patch_seams.find_seams(brushes)
            out = []
            for i, b in enumerate(brushes):
                s = seams.get(i)
                if s is None:
                    out.append(None)
                    continue
                m = pg.tessellate(b['patch'], *pg.seam_overrides(s))
                out.append({'sub': s[:2], 'edge': np.frombuffer(s[2], dtype=np.int64),
                            'normals': m.normals})
            return out
        case('seams', {'name': name, 'brushes': brushes}, run)

    # A Bevel in a corner.
    sizes = {'wall.png': (256.0, 128.0), 'odd.png': (100.0, 60.0)}
    patch_corner_tex._SIZE_CACHE.update(sizes)

    def room(cut, **face):
        wa = {'pos': [-8.0, 64.0, 100.0], 'size': [16.0, 128.0, 232.0], 'operation': 'add'}
        wb = {'pos': [100.0, 64.0, -8.0], 'size': [200.0, 128.0, 16.0], 'operation': 'add'}
        for b in (wa, wb):
            b['textures'] = {t: 'wall.png' for t in ('north', 'south', 'east', 'west', 'top', 'down')}
            if cut:
                brush_geometry.box_to_geometry(b)
                for p in b['geometry']['planes']:
                    p['uv_natural'] = True
                    p.update(face)
            else:
                b.update(face)
        # From the wall x = 0 round the corner to the wall z = 0.
        g = np.array([[(0, y, 64), (0, y, 0), (64, y, 0)] for y in (0, 64, 128)], float)
        return g, [wa, wb]
    for cut in (False, True):
        for face in ({}, {'uv_shift': [0.25, 0.4], 'uv_scale': [2.0, 1.5], 'uv_natural': False},
                     {'uv_angle': 30.0}, {'texture': 'odd.png'}, {'texture': 'caulk.png'}):
            if not cut and face:
                tags = ('north', 'south', 'east', 'west', 'top', 'down')
                dicts = {'texture': 'textures', 'uv_shift': 'texture_shifts', 'uv_scale': 'texture_scales',
                         'uv_angle': 'texture_angles', 'uv_natural': 'texture_natural'}
                from engine import brush_faces
                g, walls = room(False)
                for b in walls:
                    for t in tags:
                        brush_faces.set_face_material(b, t, **face)
            else:
                g, walls = room(cut, **face)
            for flip in (False, True):
                c = curve(g[:, ::-1] if flip else g, inverted=flip)
                case('corner', {'brush': c, 'walls': walls, 'sizes': sizes},
                     lambda: patch_corner_tex.corner_mapping(c, walls))
    g, walls = room(True)
    walls[1]['geometry']['planes'][0]['texture'] = 'odd.png'
    for p in walls[1]['geometry']['planes']:
        p['texture'] = 'odd.png'
    c = curve(g)
    case('corner', {'brush': c, 'walls': walls, 'sizes': sizes},
         lambda: patch_corner_tex.corner_mapping(c, walls))
    c = curve(moved(g, (40, 0, 40)))
    case('corner', {'brush': c, 'walls': room(True)[1], 'sizes': sizes},
         lambda: patch_corner_tex.corner_mapping(c, room(True)[1]))

    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'tools.json'), 'w', encoding='utf-8', newline='\n') as handle:
        handle.write('[\n' + ',\n'.join(json.dumps(c, separators=(',', ':')) for c in cases) + '\n]\n')
    from collections import Counter
    print(dict(Counter(c['op'] for c in cases)), 'errors',
          sum('error' in c for c in cases), 'corners',
          sum(c['op'] == 'corner' and c['out'] is not None for c in cases))


if __name__ == '__main__':
    main()
