"""tools/make_70s_models.py: every model builds, parses, references its
materials and vertices properly and has the size of the thing it is."""
import importlib.util
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]

#: Expected height of each model in Fio units (a player is 100), +/- 12%.
HEIGHTS = {
    'Task_Chair_70s': 49.0,          # ~88 cm to the top of the back
    'Shell_Lounge_Chair': 48.0,
    'Club_Chair_70s': 41.0,
    'Steel_Desk_70s': 41.1,          # 74 cm
    'Exec_Desk_70s': 41.1,
    'Lateral_Files_70s': 55.6,       # 100 cm
    'Partition_Panel_70s': 83.3,     # 150 cm
    'Partition_Corner_70s': 83.3,
    'Partition_Curved_70s': 83.3,
    'Partition_Glazed_70s': 83.3,
    'Workstation_70s': 83.3,
    'Terminal_70s': 22.8,
    'Water_Cooler_70s': 86.0,
    'Fire_Extinguisher': 33.6,       # ~60 cm
    'Overhead_Projector_70s': 46.0,
    'Projection_Screen_70s': 117.0,
    'Rotary_Phone_70s': 8.6,
    'Typewriter_70s': 23.0,
    'Tub_Swivel_Chair_70s': 44.4,    # ~80 cm
    'Boat_Table_70s': 40.0,          # 72 cm
    'Wall_Clock_70s': 16.7,          # 30 cm across, standing on its rim
    'Whiteboard_70s': 69.0,
    'Walnut_Cupboard_Wall_70s': 133.3,   # 240 cm
    'Waste_Bin_70s': 19.5,           # 33 cm, paper heaped over
    'Coat_Stand_70s': 99.0,          # 178 cm
    'Carafe_Tray_70s': 14.6,         # 26 cm
    # The halls (tools/office_1970s_halls.py).
    'Steel_Desk_70s_Grey': 41.2,
    'Rotary_Phone_70s_Black': 8.7,
    'Rotary_Phone_70s_Red': 8.7,
    'Rotary_Phone_70s_Cream': 8.7,
    'File_Bank_70s': 73.3,           # 132 cm, two banks back to back
    'Card_Index_Cabinet_70s': 57.8,
    'Card_File_Box_70s': 7.0,
    'Wire_Tray_70s': 5.6,
    'Phone_Cord_Drop_70s': 358.9,    # from the desk top to the ceiling
    'Comms_Console_70s': 72.8,
    'Processor_Cabinet_70s': 100.0,  # 180 cm
    'Register_Console_70s': 79.5,
    'I_Beam_Perforated': 34.4,
    'I_Beam_Perforated_1212': 34.4,
    'Rock_Face': 640.0,
    'Vault_Door_Round': 334.5,       # 6 m across in its frame
    'Alert_Beacon_70s': 13.9,
    'Alert_Beacon_70s_Off': 13.9,
    'Turnstile_70s': 57.9,
    'CCTV_Monitors_70s': 35.6,
    'Supervisor_Chair_70s': 72.8,    # a high-backed chair, 131 cm
    'Steel_Stair_70s': 244.4,        # 192 rise and its handrail
    'Gallery_Railing_272': 61.1,     # 110 cm
    'Gallery_Railing_200': 61.1,
    'Shelving_Binders_70s': 111.1,   # 200 cm
    'Fanfold_Stack_70s': 10.1,
    'Punch_Card_Tray_70s': 5.2,
    'Task_Chair_70s_Coat': 51.4,
    'Task_Chair_70s_Coat_Grey': 51.4,
    'Emergency_Light_70s': 8.0,
    'Fire_Bell_70s': 23.9,
    'Blackboard_70s': 70.0,          # 120 cm board on its ledge
    'Blackboard_70s_Section': 70.0,
}
FABRIC_VARIANTS = ('_Brown', '_Olive', '_Rust', '_Mustard')
#: Fittings that hang from the ceiling: their origin is the ceiling, their
#: top at y 0, and this is how far they hang.
HANGING = {'Downlight_70s': 10.1, 'Downlight_70s_Orange': 10.1,
           'Pendant_Dome_Black_70s': 170.0, 'Pendant_Dome_Black_70s_Off': 170.0,
           'Pendant_Dome_White_70s': 40.0,
           'Pipe_Run_Orange_70s': 17.8, 'Venetian_Blind_70s': 61.5}


@pytest.fixture(scope='module')
def tool():
    spec = importlib.util.spec_from_file_location('make_70s_models', ROOT / 'tools' / 'make_70s_models.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def built(tool, tmp_path_factory):
    out = tmp_path_factory.mktemp('models_70s')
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


def test_every_model_is_written(tool, built):
    names = {p.stem for p in built.glob('*.obj')}
    expected = set(HEIGHTS) | set(HANGING) | {f'Partition_{kind}_70s{v}' for kind in ('Panel', 'Corner')
                               for v in FABRIC_VARIANTS}
    assert expected <= names
    assert (built / tool.MTL).is_file()


def test_models_parse_and_have_their_size(tool, built):
    materials = _materials(built / tool.MTL)
    for path in sorted(built.glob('*.obj')):
        text = path.read_text()
        assert text.startswith('# '), path.name          # a one-line description
        assert f'mtllib {tool.MTL}' in text
        verts, normals, faces, used = _parse(path)
        assert len(faces) > 100, path.name
        assert normals == len(verts)
        idx = np.array([[v for v, _ in f] for f in faces])
        nidx = np.array([[n for _, n in f] for f in faces])
        assert idx.min() >= 1 and idx.max() <= len(verts), path.name
        assert nidx.min() >= 1 and nidx.max() <= normals, path.name
        assert np.isfinite(verts).all(), path.name
        assert used <= materials, (path.name, used - materials)
        lo, hi = verts.min(axis=0), verts.max(axis=0)
        assert len(faces) < 60000, path.name
        if path.stem in HANGING:
            assert abs(hi[1]) < 0.05, (path.name, hi[1])   # its top on the ceiling
            assert abs(-lo[1] - HANGING[path.stem]) <= 0.12 * HANGING[path.stem], (path.name, lo[1])
            continue
        assert lo[1] > -0.05, (path.name, lo[1])         # stands on the floor
        base = path.stem
        for suffix in FABRIC_VARIANTS:
            base = base.replace(suffix, '')
        want = HEIGHTS[base]
        assert abs(hi[1] - want) <= 0.12 * want, (path.name, hi[1], want)
        assert len(faces) < 60000, path.name


def test_pieces_face_and_sit_where_documented(built):
    # The fire extinguisher hangs with its back at z = 0, facing +Z.
    verts = _parse(built / 'Fire_Extinguisher.obj')[0]
    assert abs(verts[:, 2].min()) < 0.05 and verts[:, 2].max() > 8.0
    # So do the clock and the whiteboard.
    for name in ('Wall_Clock_70s', 'Whiteboard_70s'):
        verts = _parse(built / f'{name}.obj')[0]
        assert abs(verts[:, 2].min()) < 0.05, name
    # Desks and tables span their stated sizes.
    for name, (w, d) in (('Steel_Desk_70s', (152, 76)), ('Exec_Desk_70s', (170, 80)),
                         ('Boat_Table_70s', (130, 360)), ('Walnut_Cupboard_Wall_70s', (240, 60))):
        verts = _parse(built / f'{name}.obj')[0]
        size = verts.max(axis=0) - verts.min(axis=0)
        assert abs(size[0] - w * 0.5556) < 3.0 and abs(size[2] - d * 0.5556) < 3.0, (name, size)


def test_projector_lens_looks_forward(tool):
    lens = tool.lens_centre()
    assert lens[2] > 0.0 and 40.0 < lens[1] < 50.0


def test_materials_carry_pbr_values(tool, built):
    text = (built / tool.MTL).read_text()
    blocks = {b.split('\n', 1)[0].strip(): b for b in text.split('newmtl ')[1:]}
    for name in ('chrome', 'fabric_orange', 'ohp_stage', 'ohp_lens', 'screen_white', 'bottle_blue'):
        assert name in blocks
        assert 'Pr ' in blocks[name] and 'Pm ' in blocks[name]
    assert 'Pm 1.000' in blocks['chrome']
    assert 'd 0.6' in blocks['bottle_blue']


def test_texturable_faces_have_uvs(built):
    """The clock face, the whiteboard and the cupboard veneer carry texture
    coordinates, so a texture can be laid on them."""
    for name, material in (('Wall_Clock_70s', 'clock_face'), ('Whiteboard_70s', 'board_white'),
                           ('Walnut_Cupboard_Wall_70s', 'walnut_veneer')):
        lines = (built / f'{name}.obj').read_text().splitlines()
        uvs = sum(1 for line in lines if line.startswith('vt '))
        assert uvs > 0, name
        current, textured = None, 0
        for line in lines:
            if line.startswith('usemtl '):
                current = line.split()[1]
            elif line.startswith('f ') and current == material:
                refs = [q.split('/') for q in line.split()[1:]]
                assert all(r[1] and 1 <= int(r[1]) <= uvs for r in refs), (name, line)
                textured += 1
        assert textured, name
