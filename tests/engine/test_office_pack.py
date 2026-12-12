"""The shipped model packs (tools/make_office_pack.py):
assets/models_office.fiopak, the office furniture, chairs, keyboards and
computer equipment, and assets/models_IBM360.fiopak, the IBM
System/360-era machines."""

import os
import subprocess
import sys
import zipfile
import zlib

import pytest

from tests.helpers.paths import REPO_ROOT, repo_path

PACK = repo_path('assets', 'models_office.fiopak')
IBM_PACK = repo_path('assets', 'models_IBM360.fiopak')

OBJS = ('Retro_Office_Desk', 'Retro_Chocolate_Swivel_Chair', 'Retro_Office_Filing_Cabinet',
        'Retro_Dining_Chair_Cream', 'Retro_Dining_Chair_Orange', 'Retro_Simple_Dining_Table',
        'Retro_CRT_Monitor', 'Retro_CRT_Keyboard',
        'Flat_Panel_Monitor', 'Info_Kiosk', 'IBM_1052_IO_Printer_Keyboard', 'IBM_1052_Desktop',
        'tape_reel_rack')
IBM_OBJS = ('ibm360/ibm360_mainframe_cabinet', 'ibm360/ibm360_peripheral_control_cabinet',
        'ibm360/ibm360_magnetic_tape_drive', 'ibm360/ibm360_line_printer',
        'ibm360/ibm360_card_reader', 'ibm360/ibm360_disk_storage_unit',
        'ibm360/ibm360_operator_console', 'ibm360/ibm360_control_console')
#: Models made in centimetres load at the player's scale (100 units, 1.8 m):
#: tools/make_office_pack.SCALES, written into each as ``# fio:scale=``.
CM = 0.5556

GLBS = ('reel_mainframe_tall', 'reel_mainframe_wide',
        'tape_reel_blue', 'tape_reel_cream', 'tape_reel_orange')


def _names(path=PACK):
    with zipfile.ZipFile(path) as pack:
        return pack.namelist()


def test_the_pack_replaces_the_old_packs_and_loose_files():
    assert not os.path.exists(repo_path('assets', 'models_furniture.fiopak'))
    assert not os.path.exists(repo_path('assets', 'models_reel2reel.fiopak'))
    for name in OBJS + IBM_OBJS:
        assert not os.path.exists(repo_path('assets', 'models', name + '.obj')), name


def test_every_member_is_at_its_project_path():
    names = set(_names())
    assert all(name.startswith('assets/models/') for name in names)
    assert {'assets/models/%s.obj' % n for n in OBJS} <= names
    assert {'assets/models/%s.glb' % n for n in GLBS} <= names
    assert not any(name.startswith('assets/models/ibm360/') for name in names)


def test_the_ibm_pack_holds_every_system_360_machine():
    names = set(_names(IBM_PACK))
    assert names == {'assets/models/%s.obj' % n for n in IBM_OBJS} | {
        'assets/models/ibm360/ibm_system360.mtl', 'assets/models/ibm360/README.md',
        'assets/models/ibm360/ibm360_control_console.mtl'}


@pytest.mark.parametrize('name', OBJS + IBM_OBJS)
def test_each_model_loads_through_the_asset_reader(name):
    from engine.asset_archives import asset_archive_name, prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    path = 'assets/models/%s.obj' % name
    assert asset_archive_name(path) == ('models_IBM360.fiopak' if name.startswith('ibm360/')
                                        else 'models_office.fiopak')
    loader = OBJLoader()
    assert loader.load(path)
    assert loader.vertices
    # Its materials came from the MTL in the pack, not the fallback grey.
    assert loader.materials


def test_the_rubber_plant_moved_to_the_plants_pack():
    from engine.asset_archives import asset_archive_name, prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    path = 'assets/models/plants/Retro_Rubber_Plant.obj'
    assert asset_archive_name(path) == 'models_plants.fiopak'
    loader = OBJLoader()
    assert loader.load(path)
    assert loader.materials
    assert 'assets/models/Retro_Rubber_Plant.obj' not in _names()


def test_the_crt_keyboard_keys_are_laid_out_under_their_legends():
    """Its 102 key caps were all stacked at the middle, under 102 legends
    laid out across the board: each now sits under its own legend."""
    from engine.asset_archives import prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    loader = OBJLoader()
    assert loader.load('assets/models/Retro_CRT_Keyboard.obj')
    corners, materials = loader._faces.triangles()
    names = loader._faces.material_names
    def xs(material):
        index = names.index(material)
        return [loader.vertices[c[0]][0] for tri, m in zip(corners, materials)
                if m == index for c in tri]
    keys = xs('key_alpha') + xs('key_function') + xs('key_modifier')
    legends = xs('key_legend')
    assert max(keys) - min(keys) > 30.0 * CM
    assert min(keys) < min(legends) and max(legends) < max(keys)
    # No empty strip in front of the keys: the key well ends as close to
    # the front row as to the back one.
    depths = [loader.vertices[c[0]][2] for tri, mat in zip(corners, materials)
              if names[mat] == 'keywell' for c in tri]
    key_z = [loader.vertices[c[0]][2] for tri, mat in zip(corners, materials)
             if names[mat].startswith('key_') for c in tri]
    assert (max(depths) - max(key_z)) < 1.5 * (min(key_z) - min(depths))


def test_the_desktop_1052_stands_on_the_desk_without_its_pedestal(tmp_path):
    from engine.asset_archives import prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    floor, desk = OBJLoader(), OBJLoader()
    assert floor.load('assets/models/IBM_1052_IO_Printer_Keyboard.obj')
    assert desk.load('assets/models/IBM_1052_Desktop.obj')
    floor_y = [v[1] for v in floor.vertices]
    desk_y = [v[1] for v in desk.vertices]
    assert min(desk_y) == pytest.approx(0.0, abs=1e-6)
    # About 57 lower: the pedestal's height, less the feet.
    assert max(floor_y) - max(desk_y) == pytest.approx(57.0 * CM, abs=0.01)
    assert set(desk.materials) == set(floor.materials)
    # The pack holds what the tool writes.
    subprocess.run([sys.executable, repo_path('tools', 'make_ibm1052_desktop.py'), str(tmp_path)],
                   check=True, cwd=REPO_ROOT, capture_output=True)
    with zipfile.ZipFile(PACK) as pack:
        assert (tmp_path / 'IBM_1052_Desktop.obj').read_bytes() == \
            pack.read('assets/models/IBM_1052_Desktop.obj')


@pytest.mark.parametrize('tool, pack, folder, name', (
    ('make_ibm360_console.py', IBM_PACK, 'ibm360/', 'ibm360_control_console'),
    ('make_reel_rack.py', PACK, '', 'tape_reel_rack')))
def test_the_built_models_are_the_ones_their_tools_write(tmp_path, tool, pack, folder, name):
    subprocess.run([sys.executable, repo_path('tools', tool), str(tmp_path)],
                   check=True, cwd=REPO_ROOT, capture_output=True)
    with zipfile.ZipFile(pack) as archive:
        for ext in ('.obj', '.mtl'):
            assert (tmp_path / (name + ext)).read_bytes() == \
                archive.read('assets/models/' + folder + name + ext)


def test_the_control_console_faces_front_with_its_panel_laid_out_from_the_left():
    """Front -Z like the other machines; the power section is on the left as
    you face it, which is +x."""
    from engine.asset_archives import prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    loader = OBJLoader()
    assert loader.load('assets/models/ibm360/ibm360_control_console.obj')
    xs = [v[0] for v in loader.vertices]
    ys = [v[1] for v in loader.vertices]
    zs = [v[2] for v in loader.vertices]
    assert min(ys) == pytest.approx(0.0, abs=1e-6)
    s = CM              # a 183 cm console (make_office_pack.SCALES)
    assert 180.0 * s < max(ys) < 190.0 * s and 160.0 * s < max(xs) - min(xs) < 175.0 * s
    assert loader.materials['lamp_on'].get('hd_emissive')
    corners, materials = loader._faces.triangles()
    names = loader._faces.material_names
    def centre(material):
        index = names.index(material)
        pts = [loader.vertices[c[0]] for tri, mat in zip(corners, materials) if mat == index
               for c in tri]
        return [sum(p[k] for p in pts) / len(pts) for k in range(3)]
    # The panel leans back: its lamps are in front of the base's middle.
    assert centre('lamp_on')[2] < 0.0
    # The power and marginal-check section, the one with red lamps among
    # amber ones low on the panel, is on the left seen from the front.
    index = names.index('lamp_red_on')
    low = [loader.vertices[c[0]] for tri, mat in zip(corners, materials) if mat == index
           for c in tri if loader.vertices[c[0]][1] < 130.0 * s]
    assert low and sum(p[0] for p in low) / len(low) > 30.0 * s
    # No wheels and no name plate: it stands on its base.
    assert 'sign' not in loader.materials and 'steel' not in loader.materials


def test_the_reel_rack_is_mostly_cream_reels():
    from engine.asset_archives import prepare_asset_archives
    from engine.obj_loader import OBJLoader
    prepare_asset_archives(REPO_ROOT)
    loader = OBJLoader()
    assert loader.load('assets/models/tape_reel_rack.obj')
    corners, materials = loader._faces.triangles()
    names = loader._faces.material_names
    count = {name: sum(1 for m in materials if names[m] == name)
             for name in ('reel_cream', 'reel_orange', 'reel_blue')}
    assert count['reel_cream'] > 3 * (count['reel_orange'] + count['reel_blue'])
    assert count['reel_orange'] and count['reel_blue']


def test_the_operator_console_is_the_original_file():
    """It arrived with a damaged stream; tools/make_ibm360_models.py writes
    it again byte for byte (the CRC-32 and size the uploaded zip recorded),
    with its scale to the player (``# fio:scale=``) added."""
    with zipfile.ZipFile(IBM_PACK) as pack:
        data = pack.read('assets/models/ibm360/ibm360_operator_console.obj')
    assert b'\n# fio:scale=0.5556\n' in data
    data = data.replace(b'# fio:scale=0.5556\n', b'', 1)
    assert (zlib.crc32(data), len(data)) == (0xeb29857d, 12834)


def test_the_repaired_ibm_models_are_the_ones_the_tool_writes(tmp_path):
    subprocess.run([sys.executable, repo_path('tools', 'make_ibm360_models.py'), str(tmp_path)],
                   check=True, cwd=REPO_ROOT, capture_output=True)
    with zipfile.ZipFile(IBM_PACK) as pack:
        for path in sorted(tmp_path.iterdir()):
            assert path.read_bytes() == pack.read('assets/models/ibm360/' + path.name)


@pytest.mark.parametrize('shipped', (PACK, IBM_PACK))
def test_rebuilding_a_pack_changes_nothing(tmp_path, shipped):
    sys.path.insert(0, repo_path('tools'))
    try:
        import make_office_pack
    finally:
        sys.path.remove(repo_path('tools'))
    copy = tmp_path / os.path.basename(shipped)
    make_office_pack.write(make_office_pack.current(shipped), str(copy))
    # Deflate streams are not byte-stable across zlib versions. The archive
    # contract is the member inventory and exact member payloads.
    assert make_office_pack.current(str(copy)) == make_office_pack.current(shipped)
