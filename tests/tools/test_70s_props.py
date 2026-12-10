"""tools/make_70s_props.py: every desk prop and photocopier builds, parses,
references materials its MTL defines, rests on y 0, has the size of the
thing it is, stays inside its triangle budget and comes out the same each
time."""
import importlib.util
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]
CM = 0.5556

#: Expected height of each model in centimetres, +/- 15%.
HEIGHTS = {
    'Mug_Stoneware_Drip': 9.2, 'Mug_Burnt_Orange': 9.5, 'Mug_Mustard_Stained': 9.0, 'Mug_Avocado_Milky': 9.6,
    'Mug_Cream_Stripes': 9.4, 'Mug_Flower_Band': 9.4, 'Mug_Diner_Tall': 11.2, 'Mug_Smoked_Glass': 9.6,
    'Mug_Enamel_Camp': 8.0, 'Mug_On_Saucer': 9.4, 'Cup_And_Saucer': 6.9, 'Coffee_Tray_Set': 25.3,
    'Coffee_Ring_Stain': 0.014,
    'Clipboard_Hardboard': 3.4, 'Clipboard_Carbon_Set': 3.4, 'Clipboard_Pencil': 3.4,
    'Clipboard_Plastic_Orange': 3.4, 'Clipboard_Aluminium': 3.2, 'Clipboard_Hanging': 34.0,
    'Ashtray_Glass_Amber': 4.3, 'Ashtray_Glass_Clear': 4.3, 'Ashtray_Brass_Bowl': 3.0,
    'Ashtray_Copper_Hammered': 2.9, 'Ashtray_Melamine_Orange': 3.4, 'Ashtray_Ceramic_Square': 3.7,
    'Ashtray_Spinner': 9.0, 'Ashtray_Beanbag': 6.5, 'Ashtray_Pedestal_Chrome': 61.6,
    'Ashtray_Pedestal_Sand': 62.0, 'Cigarette_Pack': 9.5, 'Matchbox': 1.65,
    'Copier_Console': 105.0, 'Copier_Console_Open': 157.0, 'Copier_Console_Out_Of_Order': 105.0,
    'Copier_Desktop_Stand': 97.0, 'Paper_Reams': 25.0, 'Ream_Wrapper': 1.6, 'Spoiled_Copies': 7.3,
}
#: Footprint (x, z) in centimetres, +/- 15%, for the ones with a stated size.
FOOTPRINTS = {
    'Mug_Burnt_Orange': (11.0, 8.2),        # 8 cm across, the handle reaching to +X
    'Clipboard_Hardboard': (23.0, 33.9),    # 23 x 32 board, the clip's tab past its top
    'Ashtray_Glass_Amber': (17.7, 15.0),    # 15 cm, a cigarette over the rim
    'Ashtray_Pedestal_Chrome': (30.0, 30.0),
    'Copier_Console': (165.0, 69.0),        # 110 x 68 body, cassette and output bin out to the sides
}
#: Triangle budgets: small props, sets and floor pieces, photocopiers.
SETS = {'Coffee_Tray_Set', 'Cup_And_Saucer', 'Mug_On_Saucer'}
FLOOR = {'Ashtray_Pedestal_Chrome', 'Ashtray_Pedestal_Sand'}


def _budget(name):
    if name.startswith('Copier_'):
        return 25000
    if name in FLOOR:
        return 20000
    if name in SETS:
        return 16000
    return 8000


@pytest.fixture(scope='module')
def tool():
    spec = importlib.util.spec_from_file_location('make_70s_props', ROOT / 'tools' / 'make_70s_props.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def built(tool, tmp_path_factory):
    out = tmp_path_factory.mktemp('props_70s')
    tool.build(str(out))
    return out


def _mtl(path):
    blocks = {}
    for block in path.read_text().split('newmtl ')[1:]:
        lines = block.strip().splitlines()
        blocks[lines[0].strip()] = lines[1:]
    return blocks


def _parse(path):
    verts, normals, uvs, faces, used = [], 0, 0, [], set()
    current = None
    textured = {}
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
            faces.append([(int(r[0]), int(r[2])) for r in refs])
            if all(r[1] for r in refs):
                assert all(1 <= int(r[1]) for r in refs)
                textured[current] = textured.get(current, 0) + 1
    return np.array(verts), normals, uvs, faces, used, textured


def test_every_model_and_texture_is_written(tool, built):
    names = {p.stem for p in built.glob('*.obj')}
    assert names == set(HEIGHTS)
    assert len(names) >= 24
    assert (built / tool.MTL).is_file()
    for texture in tool.TEXTURES:
        data = (built / texture).read_bytes()
        assert data[:8] == b'\x89PNG\r\n\x1a\n', texture
    kinds = {n.split('_')[0] for n in names}
    assert {'Mug', 'Clipboard', 'Ashtray', 'Copier'} <= kinds
    assert sum(n.startswith('Mug') for n in names) >= 8
    assert sum(n.startswith('Clipboard') for n in names) >= 5
    assert sum(n.startswith('Ashtray') for n in names) >= 8


def test_models_parse_rest_on_the_floor_and_have_their_size(tool, built):
    materials = _mtl(built / tool.MTL)
    for path in sorted(built.glob('*.obj')):
        text = path.read_text()
        assert text.startswith('# '), path.name
        assert f'mtllib {tool.MTL}' in text
        assert '# fio:up=y' in text
        verts, normals, uvs, faces, used, _ = _parse(path)
        assert len(faces) > 100, path.name
        assert normals == len(verts)
        idx = np.array([[v for v, _ in f] for f in faces])
        assert idx.min() >= 1 and idx.max() <= len(verts), path.name
        assert np.isfinite(verts).all(), path.name
        assert used <= set(materials), (path.name, used - set(materials))
        lo, hi = verts.min(axis=0), verts.max(axis=0)
        assert abs(lo[1]) < 0.03, (path.name, lo[1])                 # resting on y 0
        want = HEIGHTS[path.stem] * CM
        assert abs(hi[1] - want) <= 0.15 * want, (path.name, hi[1] / CM, HEIGHTS[path.stem])
        if path.stem != 'Clipboard_Hanging':                           # centred on x and z
            centre = (lo + hi) / 2.0
            assert abs(centre[0]) < 0.3 * (hi[0] - lo[0]) and abs(centre[2]) < 0.3 * (hi[2] - lo[2]), path.name
        assert len(faces) < _budget(path.stem), (path.name, len(faces))


def test_footprints(built):
    for name, (w, d) in FOOTPRINTS.items():
        verts = _parse(built / f'{name}.obj')[0]
        size = (verts.max(axis=0) - verts.min(axis=0)) / CM
        assert abs(size[0] - w) <= 0.15 * w and abs(size[2] - d) <= 0.15 * d, (name, size)


def test_orientation_conventions(built):
    # Mug handles reach out to +X.
    for name in ('Mug_Burnt_Orange', 'Mug_Diner_Tall', 'Mug_Enamel_Camp'):
        verts = _parse(built / f'{name}.obj')[0]
        assert verts[:, 0].max() > -verts[:, 0].min() + 1.0, name
    # A clipboard's clip (and its tab) is at -Z: the board reaches further that way.
    verts = _parse(built / 'Clipboard_Hardboard.obj')[0]
    assert -verts[:, 2].min() > verts[:, 2].max() + 0.5
    # The hanging clipboard has its back at z = 0 and faces +Z.
    verts = _parse(built / 'Clipboard_Hanging.obj')[0]
    assert abs(verts[:, 2].min()) < 0.03 and verts[:, 2].max() > 1.0
    # The open copier's lid stands far above the closed one's.
    closed = _parse(built / 'Copier_Console.obj')[0][:, 1].max()
    opened = _parse(built / 'Copier_Console_Open.obj')[0][:, 1].max()
    assert opened > closed + 20.0


def test_materials_carry_pbr_values_and_textures(tool, built):
    blocks = _mtl(built / tool.MTL)
    for name, lines in blocks.items():
        keys = {line.split()[0] for line in lines if line.strip()}
        assert {'Kd', 'Pr', 'Pm', 'd'} <= keys, name
    maps = {name: next(line.split()[1] for line in lines if line.startswith('map_Kd'))
            for name, lines in blocks.items() if any(line.startswith('map_Kd') for line in lines)}
    assert set(maps.values()) == set(tool.TEXTURES)
    assert all('/' not in m and '\\' not in m for m in maps.values())        # beside the MTL
    assert 'Pm 1.000' in blocks['chrome']
    assert any(line.startswith('Ke ') for line in blocks['ember'])
    assert any(line.startswith('Ke ') for line in blocks['lamp_red'])
    assert any(line.startswith('d 0.') for line in blocks['glass_amber'])


def test_textured_faces_have_uvs(tool, built):
    textured_materials = {n for n, spec in tool.PROP_MATERIALS.items()
                          if len(spec) > 5 and any(x.startswith('map_Kd') for x in spec[5])}
    for path in sorted(built.glob('*.obj')):
        _, _, uvs, faces, used, textured = _parse(path)
        for material in used & textured_materials:
            assert textured.get(material), (path.name, material)
            assert uvs > 0


def test_pieces_people_asked_for(built):
    """Coffee, the lit cigarette's glow, the copier's lamps and the note."""
    def used(name):
        return _parse(built / f'{name}.obj')[4]
    assert 'coffee' in used('Mug_Stoneware_Drip')
    assert 'coffee_milky' in used('Mug_Avocado_Milky')
    assert 'coffee_stain_dry' in used('Mug_Mustard_Stained')
    assert 'coffee' not in used('Mug_Burnt_Orange')
    assert {'ember', 'ash_grey', 'cork_tipping'} <= used('Ashtray_Glass_Amber')
    assert 'carbon_paper' in used('Clipboard_Carbon_Set')
    assert 'pencil_yellow' in used('Clipboard_Pencil')
    assert {'lamp_green', 'lamp_amber', 'platen_glass'} <= used('Copier_Console')
    assert {'note_out_of_order', 'lamp_red'} <= used('Copier_Console_Out_Of_Order')
    assert 'lamp_red' not in used('Copier_Console')
    assert 'copy_spoiled' in used('Spoiled_Copies')


def test_deterministic(tool):
    names = ['Ashtray_Ceramic_Square.obj', 'Clipboard_Carbon_Set.obj']
    first = tool.files(names)
    second = tool.files(names)
    assert first == second


def test_no_brands_or_model_numbers(tool, built):
    text = (ROOT / 'tools' / 'make_70s_props.py').read_text().lower()
    for word in ('xerox', 'marlboro', 'pyrex', 'bic ', 'zippo', 'kodak', 'ibm', 'savin', 'canon', 'minolta'):
        assert word not in text, word
