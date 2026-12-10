"""tools/make_70s_plants.py: every plant builds, parses, references the
shared 1970s materials, stands on the floor at its height, keeps to its
triangle budget and comes out the same every time."""
import importlib.util
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]

#: Expected height of each plant in Fio units (a player is 100), +/- 12%.
HEIGHTS = {
    'Rubber_Plant': 76.4,            # ~137 cm
    'Rubber_Plant_Tall': 106.9,      # ~192 cm
    'Snake_Plant': 52.7,
    'Spider_Plant_Hanging': 71.1,    # tassel to ring
    'Spider_Plant_Desk': 11.5,
    'Yucca_Cane': 100.4,
    'Dracaena_Marginata': 97.8,
    'Kentia_Palm': 86.1,
    'Kentia_Palm_Tall': 119.9,
    'Parlour_Palm': 23.0,
    'Swiss_Cheese_Plant': 75.0,
    'Boston_Fern': 67.4,
    'Umbrella_Tree': 100.2,
    'Pothos_Trailing': 15.3,
    'Cactus_Desk': 16.6,
    'Succulent_Bowl': 11.9,
    'Aspidistra': 39.8,
    'Weeping_Fig_Small': 69.9,
    'Planter_Trough_Long': 68.4,
    'Planter_Trough_Tall': 98.0,
}


@pytest.fixture(scope='module')
def tool():
    spec = importlib.util.spec_from_file_location('make_70s_plants', ROOT / 'tools' / 'make_70s_plants.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def built(tool, tmp_path_factory):
    out = tmp_path_factory.mktemp('plants_70s')
    tool.build(str(out))
    return out


def _materials(path):
    return {line.split()[1] for line in path.read_text().splitlines() if line.startswith('newmtl ')}


def _parse(path):
    verts, normals, faces, used = [], 0, [], set()
    current = None
    for line in path.read_text().splitlines():
        if line.startswith('v '):
            verts.append([float(x) for x in line.split()[1:4]])
        elif line.startswith('vn '):
            normals += 1
        elif line.startswith('usemtl '):
            current = line.split()[1]
            used.add(current)
        elif line.startswith('f '):
            assert current is not None, 'a face before any usemtl'
            refs = [q.split('/') for q in line.split()[1:]]
            assert len(refs) == 3
            faces.append([(int(r[0]), int(r[2])) for r in refs])
    return np.array(verts), normals, faces, used


def _face_materials(path):
    out, current = [], None
    for line in path.read_text().splitlines():
        if line.startswith('usemtl '):
            current = line.split()[1]
        elif line.startswith('f '):
            out.append(current)
    return out


def test_every_plant_is_written(tool, built):
    names = {p.stem for p in (built / 'plants').glob('*.obj')}
    assert names == set(HEIGHTS)
    assert len(names) >= 18
    assert {name[:-4] for name in tool.PLANTS} == set(HEIGHTS)
    # The shared library sits one folder up, as in the pack.
    assert (built / tool.MTL).is_file()


def test_plants_parse_stand_and_have_their_size(tool, built):
    materials = _materials(built / tool.MTL)
    for path in sorted((built / 'plants').glob('*.obj')):
        text = path.read_text()
        assert text.startswith('# '), path.name
        assert f'mtllib ../{tool.MTL}' in text
        verts, normals, faces, used = _parse(path)
        assert len(faces) > 1000, path.name
        assert normals == len(verts)
        idx = np.array([[v for v, _ in f] for f in faces])
        nidx = np.array([[n for _, n in f] for f in faces])
        assert idx.min() >= 1 and idx.max() <= len(verts), path.name
        assert nidx.min() >= 1 and nidx.max() <= normals, path.name
        assert np.isfinite(verts).all(), path.name
        assert used <= materials, (path.name, used - materials)
        assert 'soil' in used, path.name                   # every pot is filled
        lo, hi = verts.min(axis=0), verts.max(axis=0)
        assert abs(lo[1]) < 0.05, (path.name, lo[1])       # stands on y 0
        want = HEIGHTS[path.stem]
        assert abs(hi[1] - want) <= 0.12 * want, (path.name, hi[1], want)
        # Centred: the soil (the pot's opening) is round the origin.
        soil = verts[sorted({v - 1 for f, m in zip(faces, _face_materials(path)) if m == 'soil' for v, _ in f})]
        assert np.abs((soil.min(axis=0) + soil.max(axis=0))[[0, 2]] / 2.0).max() < 1.0, path.name
        assert np.abs(verts[:, [0, 2]]).max() < 80.0, path.name   # under 1.45 m from the axis
        assert len(faces) < 60000, path.name


def test_pack_layout_resolves_the_shared_library(tool):
    from engine.asset_paths import companion_path
    assert tool.FOLDER == 'assets/models/1970s/plants/'
    mtl = companion_path(tool.FOLDER + 'Rubber_Plant.obj', '../' + tool.MTL)
    assert Path(mtl).as_posix() == 'assets/models/1970s/' + tool.MTL


def test_new_materials_are_in_the_shared_library(tool, built):
    materials = _materials(built / tool.MTL)
    for name in ('terracotta', 'ceramic_brown', 'ceramic_olive', 'ceramic_mustard', 'wicker', 'macrame_cord',
                 'moss', 'leaf_yellow', 'leaf_red', 'cactus_green', 'copper'):
        assert name in materials, name


def test_hanging_plant_hangs_from_its_ring(built):
    verts = _parse(built / 'plants' / 'Spider_Plant_Hanging.obj')[0]
    top = verts[verts[:, 1] > verts[:, 1].max() - 2.0]
    assert np.abs(top[:, [0, 2]]).max() < 3.0       # the ring is over the axis


def test_trough_runs_along_x(built):
    verts = _parse(built / 'plants' / 'Planter_Trough_Long.obj')[0]
    box = verts[verts[:, 1] < 5.0]
    size = box.max(axis=0) - box.min(axis=0)
    assert abs(size[0] - 150 * 0.5556) < 2.0 and abs(size[2] - 40 * 0.5556) < 2.0, size


def test_plants_are_deterministic(tool):
    names = ['Rubber_Plant.obj', 'Pothos_Trailing.obj', 'Weeping_Fig_Small.obj']
    assert tool.files(names) == tool.files(names)
