"""The Surface Inspector's and the Decal tool's arithmetic, as Python does it.

Runs ``editor.face_texture`` on box, angled and curved brushes (get, fit,
natural, axial, flip, match grid, turn), ``MainWindow.autocaulk`` on a small
stack of brushes, and ``editor.decal_tool`` / ``editor.decal_handles`` on
decals thrown every way, and writes what each gave to
``diff/fixtures/face_texture/cases.json``;
``fio-editor/tests/face_texture.rs`` replays it.

Run from the repository root:
    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen python3 \
        fio-rs/diff/python/emit_face_texture_fixtures.py
"""
import copy
import json
import os
import random
import sys
from types import SimpleNamespace

ROOT = os.path.normpath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)

from editor import decal_handles, decal_tool, face_texture as ft  # noqa: E402
from editor.main_window import MainWindow  # noqa: E402
from editor.things import Decal  # noqa: E402
from engine import brush_faces, brush_geometry as bg, patch_geometry  # noqa: E402

SIZES = [(128, 128), (512, 256), (64, 100)]


def plain(brush):
    return {k: v for k, v in copy.deepcopy(brush).items()
            if k not in bg.GEO_RUNTIME_KEYS and not k.startswith('_')}


def brushes(rng):
    box = {'id': 'box', 'pos': [8.0, 16.0, -32.0], 'size': [256.0, 96.0, 48.0],
           'textures': {t: 'Dev/512.jpg' for t in bg.FACE_TAGS}}
    touched = copy.deepcopy(box)
    touched.update(id='touched', uv_scale={'east': [2.5, -1.25], 'top': [1, 3]},
                   uv_shift={'east': [0.3, -0.77]}, uv_angle={'east': 33.0, 'top': 350.0},
                   uv_natural={'top': True, 'north': True})
    touched['textures']['down'] = 'tools/nodraw.jpg'
    turned = copy.deepcopy(touched)
    turned['id'] = 'turned'
    bg.rotate_brush(turned, 30.0, [0.0, 1.0, 0.0])
    bg.rotate_brush(turned, 17.0, [1.0, 0.0, 0.0])
    return [box, touched, turned]


def face_cases(rng):
    out = []
    for brush in brushes(rng):
        for face in ft.face_keys(brush):
            for size in SIZES[:2] if face in ('east', 'top') else SIZES[2:]:
                def after(change):
                    work = copy.deepcopy(brush)
                    change(work)
                    return plain(work)
                steps = {'shift': (0.125, 0.25), 'scale': (0.5, 0.0), 'angle': 45.0}
                t = ft.get_transform(brush, face, size)
                out.append({
                    'brush': plain(brush), 'face': face, 'texture_size': list(size),
                    'extent': list(ft.face_extent(brush, face)),
                    'get': {**t, 'shift': list(t['shift']), 'scale': list(t['scale'])},
                    'fit': after(lambda b: ft.apply_fit(b, face, (2.0, 1.5))),
                    'natural': after(lambda b: ft.apply_natural(b, face, size)),
                    'axial': after(lambda b: ft.apply_axial(b, face, size)),
                    'flip': after(lambda b: ft.flip(b, face, horizontal=True)),
                    'grid': after(lambda b: ft.match_grid(b, face, steps)),
                    'turn': after(lambda b: MainWindow._bump_face_angle(
                        SimpleNamespace(), b, face, -90.0)),
                })
    return out


def caulk_case(rng):
    level = [
        {'id': 'floor', 'pos': [0, 0, 0], 'size': [256, 16, 256]},
        {'id': 'wall', 'pos': [0, 72, 0], 'size': [16, 128, 256]},
        {'id': 'crate', 'pos': [24, 24, 0], 'size': [32, 32, 32], 'colour': [1, 0, 0]},
        {'id': 'door', 'pos': [0, 72, 136], 'size': [16, 128, 16], 'is_door': True},
        {'id': 'trigger', 'pos': [0, 0, 200], 'size': [64, 64, 64], 'is_trigger': True},
        {'id': 'buried', 'pos': [0, 0, 0], 'size': [8, 8, 8], 'colour': [0, 1, 0]},
    ]
    for i in range(40):
        level.append({'id': f'r{i}', 'pos': [rng.randrange(-20, 21) * 32 for _ in range(3)],
                      'size': [rng.choice((32, 64, 160, 700)) for _ in range(3)]})
    for b in level:
        b['textures'] = {t: 'Dev/512.jpg' for t in bg.FACE_TAGS}
    before = [plain(b) for b in level]
    said = []
    window = SimpleNamespace(
        save_state=lambda: None, update_views=lambda: None,
        show_toast=lambda text, **kw: said.append(text),
        state=SimpleNamespace(brushes=level, mark_lighting_dirty=lambda b: None,
                              mark_world_changed=lambda b: None))
    window._is_face_occluded = lambda *a: MainWindow._is_face_occluded(window, *a)
    window.settle_clip_brushes = lambda b, quiet=False: MainWindow.settle_clip_brushes(
        window, b, quiet)
    MainWindow.autocaulk(window)
    return {'before': before, 'after': [plain(b) for b in level], 'toast': said[-1]}


def decal_cases(rng):
    out = []
    normals = [(0, 1, 0), (0, -1, 0), (1, 0, 0), (0, 0, 1), (-1, 0, 0), (0, 0, -1),
               (0.6, 0.0, 0.8), (0.3, 0.8, -0.2), (0.1, -0.95, 0.4)]
    for i, normal in enumerate(normals):
        yaw, pitch = decal_tool.orientation_from_normal(normal)
        for roll in (0.0, 90.0, 25.0):
            decal = Decal(pos=[13.0 + i, 40.5, -7.25], properties={
                'texture': 'Signage.png', 'width': 120.0, 'height': 50.0, 'depth': 32.0,
                'yaw': yaw, 'pitch': pitch, 'roll': roll})
            views = []
            for i1, i2 in ((0, 2), (0, 1), (2, 1)):
                found = decal_handles.handles(decal, i1, i2)
                drags = []
                for key, sign, at in found:
                    cursor = (at[0] + 37.3, at[1] - 21.9)
                    for grid, aspect in ((None, True), (16, True), (16, False)):
                        got = decal_handles.resize(decal, key, sign, cursor, i1, i2,
                                                   grid=grid, keep_aspect=aspect)
                        drags.append({'key': key, 'sign': sign, 'cursor': list(cursor),
                                      'grid': grid, 'aspect': aspect, 'pos': got[0],
                                      'width': got[1], 'height': got[2]})
                views.append({'axes': [i1, i2],
                              'outline': [list(p) for p in decal_handles.outline(decal, i1, i2)],
                              'handles': [[k, s, list(p)] for k, s, p in found],
                              'drags': drags})
            out.append({'normal': list(normal), 'yaw': yaw, 'pitch': pitch,
                        'pos': decal.pos, 'roll': roll,
                        'throw': list(decal.throw_direction()), 'views': views})
    return out


def main():
    rng = random.Random(7)
    out = {'faces': face_cases(rng), 'caulk': caulk_case(rng), 'decals': decal_cases(rng)}
    folder = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'face_texture')
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, 'cases.json')
    with open(path, 'w') as f:
        json.dump(out, f)
    print(path, os.path.getsize(path))


if __name__ == '__main__':
    main()
