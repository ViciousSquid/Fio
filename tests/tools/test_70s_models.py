"""tools/make_70s_models.py: every model builds, parses, references its
materials and vertices properly and has the size of the thing it is."""
import importlib.util
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]

#: Expected height of each model in Fio units (a player is 100), +/- 12%.
HEIGHTS = {
    'Blackboard_70s': 70.5,
    'Blackboard_70s_Small': 53.8,
    'Blackboard_70s_Tally': 59.3,
    'Filing_Cabinet_70s_Open': 73.3,
    'Filing_Cabinet_70s_Open_B': 73.3,
    'Filing_Cabinet_70s_5D_Open': 88.9,
    'Filing_Bank_70s_Open': 88.9,
    'Filing_Bank_70s_Open_B': 88.9,
    'Archive_Box_70s': 14.4,
    'Archive_Box_70s_Stack': 43.3,
    'Archive_Box_70s_Stack_Mug': 48.7,
    'Archive_Box_70s_Tipped': 22.4,
    'Box_File_70s': 19.4,
    'Box_Files_70s_Row': 20.0,
    'Waiting_Chairs_70s': 47.5,
    'Flip_Chart_70s': 100.3,
    'Desk_Lamp_70s': 30.1,
    'Desk_Lamp_70s_On': 30.1,
    'Mop_Bucket_70s': 77.8,
    'Wall_Clock_70s_T0': 16.7,
    'Wall_Clock_70s_T1': 16.7,
    'Wall_Clock_70s_T2': 16.7,
    'Wall_Clock_70s_T3': 16.7,
    'Wall_Clock_70s_T4': 16.7,
    'Wall_Clock_70s_T5': 16.7,
    'Wall_Clock_70s_Fallen': 5.8,
    'Leaning_Frame_70s': 44.0,
    'Leaning_Mirror_70s': 44.0,
    'Partition_Leaning_70s': 86.4,
    'Emergency_Light_70s': 5.6,
    'Thermostat_70s': 6.7,
    'Umbrella_Stand_70s': 55.0,
    'Coat_Hooks_70s': 61.1,
    'Kettle_Tray_70s': 11.7,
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
    # the whole floor (tools/make_office_1970s.py)
    'Reception_Desk_70s': 42.2,      # 76 cm
    'Cube_Lounge_Chair_70s': 40.0,
    'Cube_Lounge_Chair_70s_Orange': 40.0,
    'Filing_Wall_70s': 61.1,         # 110 cm
    'Lift_Doors_70s': 140.6,         # the indicator over a 215 cm opening
    'Exit_Sign_70s': 10.6,
    'Pigeonholes_70s': 55.6,         # 100 cm
    'Franking_Machine_70s': 15.1,
    'Guillotine_70s': 22.4,          # the arm raised
    'Radio_70s': 28.2,               # the aerial up
    'Door_Casing_70s': 121.1,        # 210 cm and the architrave
    'Fire_Door_Pair_70s': 150.0,     # 270 cm with its transom
    'Rolling_Stacks_70s': 125.6,     # 225 cm
    'Rolling_Stacks_70s_B': 125.6,
    'Bookcase_70s': 100.0,           # 180 cm
    'Bookcase_70s_B': 100.0,
    'Side_Chair_70s': 44.8,
    'Side_Chair_70s_Brown': 44.8,
    'Bench_70s': 24.4,
    'Bird_Sculpture_70s': 37.4,
    'Photo_Frame_70s': 10.0,
    'Photo_Frame_70s_B': 10.0,
    'In_Tray_70s': 8.3,
    'Adding_Machine_70s': 12.8,
    'Desk_Kit_70s': 4.4,
    'Desk_Kit_70s_B': 8.3,
    'Rolodex_70s': 10.0,
    'Fire_Bell_70s': 9.9,
    'Fire_Call_Point_70s': 5.0,
    'Coat_Stand_70s_Coat': 99.0,
    'Exec_Chair_70s': 66.5,
    'Smoked_Glass_Table_70s': 22.2,  # 40 cm
    'Filing_Cabinet_70s': 73.3,      # 132 cm
    'Filing_Bank_70s': 73.3,
    'Clerk_Desk_70s': 41.2,
    'Card_File_70s': 8.3,
    'Louvre_Vent_70s': 16.7,         # 30 cm
    'Computer_Cabinet_70s': 100.6,   # 180 cm
    'Computer_Cabinet_70s_Scope': 100.6,
    'Tape_Drive_70s': 100.6,
    'Monitor_Bank_70s': 40.0,
    'Keycard_Reader_70s': 8.3,       # 15 cm
    'Blast_Door_70s': 131.1,         # 236 cm
    'Red_Lamp_70s': 10.0,            # 18 cm
    'Pneumatic_Station_70s': 166.7,  # its tubes 300 cm up
    'Key_Phone_70s': 7.6,
    'Radiator_70s': 40.0,            # 72 cm on its pipes
    'Binder_Shelf_70s': 28.6,
    'Binder_Shelf_70s_B': 28.8,
}
FABRIC_VARIANTS = ('_Brown', '_Olive', '_Rust', '_Mustard')
#: Fittings that hang from the ceiling: their origin is the ceiling, their
#: top at y 0, and this is how far they hang.
HANGING = {'Panel_Light_70s': 6.4, 'Panel_Light_70s_Off': 6.4, 'Panel_Light_70s_Long': 6.4,
           'Panel_Light_70s_Long_Off': 6.4, 'Smoke_Detector_70s': 2.6, 'Sprinkler_70s': 3.5,
           'Downlight_70s': 10.1, 'Downlight_70s_Orange': 10.1,
           'Venetian_Blind_70s': 118.8, 'Venetian_Blind_70s_Shut': 117.4,     # 200 cm and the bottom rail
           'Venetian_Blind_70s_Half': 70.2, 'Venetian_Blind_70s_Up': 60.2,    # the tilt wand's length
           'Exit_Sign_70s_Hanging': 27.2, 'Fluorescent_Wrap_70s': 6.3, 'Fluorescent_Wrap_70s_Off': 6.3,
           'Troffer_70s': 4.6, 'Troffer_70s_Off': 4.6, 'Dome_Pendant_70s': 73.3, 'Dome_Pendant_70s_White': 34.4,
           'Phone_Drop_70s': 111.1, 'I_Beam_70s': 20.0, 'Pipe_Run_70s': 27.8, 'Duct_Run_70s': 35.0,
           'Vent_Unit_70s': 50.0}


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
