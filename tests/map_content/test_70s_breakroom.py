"""tools/make_70s_breakroom.py: every break-room model builds, parses,
references materials and pictures that exist, sits where its comment says,
has the size of the thing it is, keeps to its triangle budget and comes
out the same every time."""
import importlib.util
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]
CM = 0.5556

#: Expected height of each model in centimetres, +/- 12%.
HEIGHTS = {
    'Sofa_Lime_70s': 87.0, 'Sofa_Lime_70s_Throw': 88.0, 'Armchair_Lime_70s': 87.0,
    'Floral_Cushion': 41.0, 'Crochet_Throw_Folded': 11.5,
    'Coffee_Table_70s': 42.0, 'Coffee_Table_70s_Clutter': 51.0, 'Record_Rack_70s': 48.0,
    'Cafe_Table_70s': 72.0, 'Stacking_Chair_70s': 81.0, 'Stacking_Chair_70s_Brown': 81.0,
    'Stacking_Chair_70s_Avocado': 81.0,
    'Kitchenette_70s': 215.0, 'Fridge_70s': 140.0, 'Fridge_70s_Avocado': 140.0, 'Fridge_70s_Notes': 140.0,
    'Vending_Machine_70s': 180.0,
    'Radio_70s': 25.0, 'Biscuit_Tin': 10.0, 'Toaster_70s': 18.4, 'Wall_Phone_70s': 46.0,
    'Notice_Rota_Board': 60.0, 'Bin_Pedal_70s': 40.5, 'Water_Boiler_Urn': 52.6,
    'Bookcase_Walnut_Tall': 200.0, 'Bookcase_Walnut_Tall_Executive': 200.0,
    'Bookcase_Walnut_Tall_Office': 200.0, 'Bookcase_Walnut_Tall_Reading': 200.0,
    'Bookcase_Teak_Low': 80.0, 'Etagere_Chrome_Glass': 170.0, 'Cube_Shelves_Orange': 82.0,
    'Cube_Shelves_Orange_Empty': 82.0, 'Cube_Shelves_White': 120.0, 'Cube_Shelves_White_Empty': 120.0,
    'Books_Hardback_Row': 25.0, 'Books_Paperback_Row': 19.5, 'Ring_Binders_Row': 31.5,
    'Lever_Arch_Files_Row': 32.0, 'Box_Files_Row': 34.5, 'Magazine_Pile': 5.6, 'Books_Stack_Flat': 24.0,
}
#: Dressed pieces carry things on top, so they stand taller than the bare piece.
TALLER = {'Bookcase_Teak_Low_Filled': (80.0, 115.0), 'Etagere_Chrome_Glass_Dressed': (170.0, 200.0)}
BEANBAGS = ('Beanbag_Vinyl_Orange', 'Beanbag_Vinyl_Brown', 'Beanbag_Vinyl_Avocado', 'Beanbag_Cord_Mustard',
            'Beanbag_Cord_Brown', 'Beanbag_Cord_Avocado', 'Beanbag_Cord_Orange')
#: Pieces whose back is on the wall at z = 0.
WALL_BACKED = ('Kitchenette_70s', 'Wall_Phone_70s', 'Notice_Rota_Board', 'Bookcase_Walnut_Tall',
               'Bookcase_Walnut_Tall_Executive', 'Bookcase_Walnut_Tall_Office', 'Bookcase_Walnut_Tall_Reading',
               'Bookcase_Teak_Low', 'Bookcase_Teak_Low_Filled', 'Etagere_Chrome_Glass',
               'Etagere_Chrome_Glass_Dressed', 'Cube_Shelves_Orange', 'Cube_Shelves_Orange_Empty',
               'Cube_Shelves_White', 'Cube_Shelves_White_Empty')
#: Big pieces may use up to 60k triangles; everything else 10k.
LARGE = {'Sofa_Lime_70s', 'Sofa_Lime_70s_Throw', 'Armchair_Lime_70s', 'Kitchenette_70s', 'Vending_Machine_70s',
         'Coffee_Table_70s_Clutter', 'Bookcase_Walnut_Tall_Executive', 'Bookcase_Walnut_Tall_Office',
         'Bookcase_Walnut_Tall_Reading', 'Etagere_Chrome_Glass_Dressed'}


@pytest.fixture(scope='module')
def tool():
    spec = importlib.util.spec_from_file_location('make_70s_breakroom', ROOT / 'tools' / 'make_70s_breakroom.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def built(tool, tmp_path_factory):
    out = tmp_path_factory.mktemp('breakroom_70s')
    tool.build(str(out))
    return out


def _parse(path):
    verts, normals, uvs, faces, used = [], 0, 0, [], set()
    current = None
    for line in path.read_text().splitlines():
        if line.startswith('v '):
            verts.append([float(x) for x in line.split()[1:4]])
        elif line.startswith('vn '):
            normals += 1
        elif line.startswith('vt '):
            uvs += 1
        elif line.startswith('usemtl '):
            current = line.split()[1]
            used.add(current)
        elif line.startswith('f '):
            assert current is not None, 'a face before any usemtl'
            refs = [q.split('/') for q in line.split()[1:]]
            assert len(refs) == 3
            faces.append([(int(r[0]), int(r[1]) if r[1] else 0, int(r[2])) for r in refs])
    return np.array(verts), normals, uvs, faces, used


def _mtl(path):
    blocks = {}
    for block in path.read_text().split('newmtl ')[1:]:
        name, _, body = block.partition('\n')
        blocks[name.strip()] = body
    return blocks


def test_every_model_is_written(tool, built):
    names = {p.stem for p in built.glob('*.obj')}
    assert set(HEIGHTS) | set(TALLER) | set(BEANBAGS) <= names
    assert names == {n[:-4] for n in tool.MODELS}
    assert (built / tool.MTL).is_file()


def test_models_parse_and_have_their_size(tool, built):
    blocks = _mtl(built / tool.MTL)
    for path in sorted(built.glob('*.obj')):
        text = path.read_text()
        assert text.startswith('# '), path.name
        assert f'mtllib {tool.MTL}' in text
        verts, normals, uvs, faces, used = _parse(path)
        assert len(faces) > 40, path.name
        assert normals == len(verts)
        flat = np.array(faces)
        assert flat[..., 0].min() >= 1 and flat[..., 0].max() <= len(verts), path.name
        assert flat[..., 2].min() >= 1 and flat[..., 2].max() <= normals, path.name
        assert flat[..., 1].max() <= uvs, path.name
        assert np.isfinite(verts).all(), path.name
        assert used <= set(blocks), (path.name, used - set(blocks))
        budget = 60000 if path.stem in LARGE else 10000
        assert len(faces) <= budget, (path.name, len(faces))
        lo, hi = verts.min(axis=0) / CM, verts.max(axis=0) / CM
        assert abs(lo[1]) < 0.1, (path.name, lo[1])                 # stands on y 0
        if path.stem in BEANBAGS:
            assert 50.0 < hi[1] < 70.0 and 85.0 < hi[0] - lo[0] < 110.0, path.name
        elif path.stem in TALLER:
            low, high = TALLER[path.stem]
            assert low <= hi[1] <= high, (path.name, hi[1])
        else:
            want = HEIGHTS[path.stem]
            assert abs(hi[1] - want) <= 0.12 * want, (path.name, hi[1], want)


def test_pieces_sit_where_documented(built):
    for path in sorted(built.glob('*.obj')):
        verts = _parse(path)[0] / CM
        lo, hi = verts.min(axis=0), verts.max(axis=0)
        if path.stem in WALL_BACKED:
            assert abs(lo[2]) < 0.1, (path.name, lo[2])                # back on the wall
            assert abs(lo[0] + hi[0]) < 2.0, path.name                 # centred across
        else:
            assert abs(lo[0] + hi[0]) < 0.25 * (hi[0] - lo[0]) + 2.0, path.name
    # Stated widths: the sofa, the kitchenette, the shelving.
    for name, width in (('Sofa_Lime_70s', 170.0), ('Kitchenette_70s', 240.0), ('Bookcase_Walnut_Tall', 90.0),
                        ('Bookcase_Teak_Low', 150.0), ('Etagere_Chrome_Glass', 80.0),
                        ('Cube_Shelves_Orange', 114.0), ('Cube_Shelves_White', 76.0), ('Vending_Machine_70s', 84.0),
                        ('Coffee_Table_70s', 110.0), ('Notice_Rota_Board', 90.0)):
        verts = _parse(built / f'{name}.obj')[0] / CM
        size = verts.max(axis=0) - verts.min(axis=0)
        assert abs(size[0] - width) <= 3.0, (name, size[0], width)


def test_shelves_are_stocked(built):
    """The dressed shelves hold books and files (the spine picture), the bare
    ones hold none."""
    for name in ('Bookcase_Walnut_Tall_Executive', 'Bookcase_Walnut_Tall_Office', 'Bookcase_Walnut_Tall_Reading',
                 'Bookcase_Teak_Low_Filled', 'Etagere_Chrome_Glass_Dressed', 'Cube_Shelves_Orange',
                 'Cube_Shelves_White'):
        used = _parse(built / f'{name}.obj')[4]
        assert used & {'books', 'binder_pvc'}, name
    for name in ('Bookcase_Walnut_Tall', 'Bookcase_Teak_Low', 'Etagere_Chrome_Glass', 'Cube_Shelves_White_Empty'):
        used = _parse(built / f'{name}.obj')[4]
        assert not used & {'books', 'binder_pvc', 'magazine'}, name


def test_materials_and_pictures(tool, built):
    blocks = _mtl(built / tool.MTL)
    for name, body in blocks.items():
        assert 'Pr ' in body and 'Pm ' in body and 'Kd ' in body, name
        for line in body.splitlines():
            if line.startswith('map_Kd '):
                assert (built / line.split()[1]).is_file(), (name, line)
    assert 'Pm 1.000' in blocks['chrome']
    assert 'Ke ' in blocks['vending_header'] and 'Ke ' in blocks['vending_panel']
    for name in ('glass_jug', 'vending_glass', 'glass_smoked'):
        d = [float(line.split()[1]) for line in blocks[name].splitlines() if line.startswith('d ')]
        assert d and d[0] < 0.9, name


def test_textured_faces_have_uvs(tool, built):
    """Every face in a material with a picture carries texture coordinates."""
    blocks = _mtl(built / tool.MTL)
    textured = {n for n, body in blocks.items() if 'map_Kd ' in body}
    for path in sorted(built.glob('*.obj')):
        current = None
        for line in path.read_text().splitlines():
            if line.startswith('usemtl '):
                current = line.split()[1]
            elif line.startswith('f ') and current in textured:
                refs = [q.split('/') for q in line.split()[1:]]
                assert all(r[1] for r in refs), (path.name, current)


def test_pictures(tool):
    for name, maker in list(tool.MODEL_TEXTURES.items()) + list(tool.ROOM_TEXTURES.items()):
        img = maker()
        assert max(img.size) <= (1024 if name.startswith('wallpaper') else 512), name
        assert img.mode == 'RGB', name
    paper = np.asarray(tool.ROOM_TEXTURES['wallpaper_ovals.png'](), dtype=np.float64)
    assert paper.shape[:2] == (1024, 1024)
    # it tiles: the edges match their opposite edges about as well as neighbouring rows do
    seam = np.abs(paper[0] - paper[-1]).mean()
    inner = np.abs(paper[1] - paper[2]).mean()
    assert seam < inner * 3.0 + 4.0
    carpet = np.asarray(tool.ROOM_TEXTURES['carpet_maroon.png'](), dtype=np.float64)
    assert carpet.shape[:2] == (512, 512)
    r, g, b = carpet[..., 0].mean(), carpet[..., 1].mean(), carpet[..., 2].mean()
    assert r > g and r > b                                          # maroon


def test_deterministic(tool):
    names = ['Sofa_Lime_70s_Throw.obj', 'Bookcase_Walnut_Tall_Office.obj', 'Beanbag_Cord_Mustard.obj',
             'Notice_Rota_Board.obj']
    first = tool.files(names)
    second = tool.files(names)
    assert first == second
    assert tool.texture_file('book_spines.png') == tool.texture_file('book_spines.png')
