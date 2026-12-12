"""tools/office_1970s_halls.py: the halls build; every texture and model they
use is in the packs; the entrance doorways and the test map's PlayerStart
are clear; names and ids are unique; I/O reaches real things."""
import copy
import importlib.util
import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / 'tools'
sys.path.insert(0, str(TOOLS))


def _load(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def built():
    rooms = _load('make_office_floor')
    halls = _load('office_1970s_halls')
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    things = rooms.Things(prop, light)
    origin = (100.0, 16.0, -50.0)
    brushes = halls.build(things, origin)
    return halls, origin, brushes, things.out, halls.LAST


@pytest.fixture(scope='module')
def members():
    pack = _load('make_office_pack')
    names = set()
    for path in ('assets/1970s.fiopak', 'assets/models_plants.fiopak', 'assets/editor_tools.fiopak',
                 'assets/models_1970s_halls.fiopak'):
        held = pack._read_pack(str(ROOT / path))
        names |= set(held.keys() if isinstance(held, dict) else (m[0] for m in held))
    return names


def _box(b):
    lo = [b['pos'][i] - b['size'][i] / 2.0 for i in range(3)]
    hi = [b['pos'][i] + b['size'][i] / 2.0 for i in range(3)]
    return lo, hi


def _overlaps(lo, hi, qlo, qhi):
    return all(lo[i] < qhi[i] - 1e-6 and hi[i] > qlo[i] + 1e-6 for i in range(3))


def test_builds_with_hundreds_of_terminals(built):
    halls, origin, brushes, things, k = built
    assert len(brushes) > 1500
    assert k.terminals >= 250
    chairs = [t for t in things if t['type'] == 'prop_physics' and 'Chair' in t['properties']['model_path']]
    assert len(chairs) >= 250
    assert all(t['properties']['mass'] > 5.0 for t in chairs)


def test_textures_and_models_exist(built, members):
    halls, origin, brushes, things, k = built
    textures = {t for b in brushes for t in b['textures'].values()}
    missing = []
    for t in textures:
        if t in ('default.png', 'caulk.jpg'):
            continue
        if ('assets/textures/' + t) not in members:
            missing.append(t)
    assert not missing, missing
    models = {t['properties']['model_path'] for t in things if t['properties'].get('model_path')}
    assert models
    assert not [m for m in models if m not in members], [m for m in models if m not in members]
    for b in brushes:
        for layout in b.get('gui_faces', {}).values():
            if layout.get('background'):
                assert 'assets/textures/' + layout['background'] in members


def test_entrances_are_clear(built):
    halls, origin, brushes, things, k = built
    ox, oy, oz = origin
    hw = halls.DOOR_W / 2.0
    for y0, h in ((0.0, halls.DOOR_H), (halls.MEZZANINE, halls.MEZZ_DOOR_H)):
        lo = (ox - hw, oy + y0 + 0.5, oz - 8.0)
        hi = (ox + hw, oy + y0 + h, oz + 60.0)
        for b in brushes:
            blo, bhi = _box(b)
            assert not _overlaps(blo, bhi, lo, hi), b['name']
        for t in things:
            p = t['pos']
            if t['type'] in ('light', 'light_volume'):
                continue
            assert not (lo[0] - 20 < p[0] < hi[0] + 20 and lo[1] <= p[1] < hi[1] and lo[2] - 20 < p[2] < hi[2] + 20), \
                t['properties']['name']


def test_names_and_ids_unique(built):
    halls, origin, brushes, things, k = built
    ids = [b['id'] for b in brushes] + [t['properties']['id'] for t in things]
    assert len(ids) == len(set(ids))
    names = [b['name'] for b in brushes] + [t['properties']['name'] for t in things]
    assert len(names) == len(set(names))


def test_io_reaches_real_things(built):
    halls, origin, brushes, things, k = built
    by_id = {b['id']: b for b in brushes}
    by_id.update({t['properties']['id']: t for t in things})
    wired = [c for src in brushes + things for c in src.get('io_connections', [])]
    assert len(wired) > 100
    for c in wired:
        assert c['target_id'] in by_id, c
    outputs = {c['output'] for c in wired}
    assert {'OnInitiate', 'OnShutters', 'OnAlert', 'OnLightsOn', 'OnLightsOff'} <= outputs
    doors = [b for b in brushes if b.get('is_door')]
    assert len(doors) == 2


def test_test_map_start_is_clear(tmp_path):
    tool = _load('make_office_1970s_halls_test')
    out = tmp_path / 'halls.json'
    tool.build(str(out))
    data = json.loads(out.read_text())
    start = next(t for t in data['things'] if t['type'] == 'playerstart')
    x, y, z = start['pos']
    lo, hi = (x - 20.0, y - 50.0, z - 20.0), (x + 20.0, y + 50.0, z + 20.0)
    for b in data['brushes']:
        blo, bhi = _box(b)
        assert not _overlaps(blo, bhi, lo, hi), b['name']
    assert start['properties']['sky_image']
    ids = [b['id'] for b in data['brushes']] + [t['properties']['id'] for t in data['things']
                                                 if 'id' in t['properties']]
    assert len(ids) == len(set(ids))
    assert copy.deepcopy(data)['mass_unit'] == 'kg'
