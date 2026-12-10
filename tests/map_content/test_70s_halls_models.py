"""tools/make_70s_halls_models.py: the 1970s office halls' own models and
pictures. Every model builds, parses, names the halls' own material library
(in assets/models_1970s_halls.fiopak with the pictures it maps), is its
size, keeps to its triangle budget, comes out the same every time and has a
name of its own (none shadows a model of the building's 1970s pack); the
pack holds every model, picture and texture the halls name."""
import importlib.util
import zipfile
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]
PACK = ROOT / 'assets' / 'models_1970s_halls.fiopak'

#: Expected height (y extent) of each model in Fio units, +/- 5%.
HEIGHTS = {
    'Alert_Beacon_70s': 13.9, 'Alert_Beacon_70s_Off': 13.9, 'Blackboard_Ops_70s': 70.0,
    'Blackboard_Section_70s': 70.0, 'CCTV_Monitors_70s': 35.6, 'Card_File_Box_70s': 7.0,
    'Card_Index_Cabinet_70s': 57.8, 'Comms_Console_70s': 72.8, 'Fanfold_Stack_70s': 10.1,
    'File_Bank_70s': 73.3, 'Gallery_Railing_200': 61.1, 'Gallery_Railing_272': 61.1,
    'I_Beam_Perforated': 33.9, 'I_Beam_Perforated_1212': 33.9, 'Pendant_Dome_Black_70s': 170.0,
    'Pendant_Dome_Black_70s_Off': 170.0, 'Pendant_Dome_White_70s': 40.0, 'Phone_Cord_Drop_70s': 358.9,
    'Pipe_Run_Orange_70s': 17.8, 'Processor_Cabinet_70s': 100.0, 'Punch_Card_Tray_70s': 5.2,
    'Register_Console_70s': 79.5, 'Rock_Face': 640.0, 'Rotary_Phone_70s_Black': 8.7,
    'Rotary_Phone_70s_Cream': 8.7, 'Rotary_Phone_70s_Red': 8.7, 'Shelving_Binders_70s': 111.1,
    'Steel_Desk_70s_Grey': 41.2, 'Steel_Stair_70s': 244.4, 'Supervisor_Chair_70s': 72.8,
    'Task_Chair_70s_Coat': 51.4, 'Task_Chair_70s_Coat_Grey': 51.4, 'Turnstile_70s': 57.9,
    'Vault_Door_Round': 334.5, 'Wire_Tray_70s': 5.6,
}
#: Hung from y 0 downward.
HANGING = {'Pendant_Dome_Black_70s', 'Pendant_Dome_Black_70s_Off', 'Pendant_Dome_White_70s',
           'Pipe_Run_Orange_70s'}


def _load(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / 'tools' / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def tool():
    return _load('make_70s_halls_models')


@pytest.fixture(scope='module')
def made(tool):
    return tool.model_files()


def _verts(text):
    return np.array([[float(x) for x in line.split()[1:4]] for line in text.splitlines()
                     if line.startswith('v ')])


def test_every_model_is_made_with_its_library_and_pictures(tool, made):
    objs = {name[:-4] for name in made if name.endswith('.obj')}
    assert objs == set(HEIGHTS) == {name[:-4] for name in tool.MODELS}
    assert tool.MTL in made
    for picture in tool.PICTURES:
        assert made[picture][:8] == b'\x89PNG\r\n\x1a\n', picture
        assert f'map_Kd {picture}' in made[tool.MTL].decode()


def test_models_parse_and_have_their_size(tool, made):
    mtl = made[tool.MTL].decode()
    defined = {line.split()[1] for line in mtl.splitlines() if line.startswith('newmtl ')}
    for name, want in HEIGHTS.items():
        text = made[name + '.obj'].decode()
        assert f'mtllib {tool.MTL}' in text, name
        used = {line.split()[1] for line in text.splitlines() if line.startswith('usemtl ')}
        assert used and used <= defined, (name, used - defined)
        v = _verts(text)
        faces = sum(1 for line in text.splitlines() if line.startswith('f '))
        assert np.isfinite(v).all() and 0 < faces < 60000, name
        lo, hi = v.min(axis=0), v.max(axis=0)
        if name in HANGING:
            assert abs(hi[1]) < 0.05 and abs(-lo[1] - want) <= 0.05 * want, (name, lo[1])
        else:
            assert abs(lo[1]) < 0.05 and abs(hi[1] - want) <= 0.05 * want, (name, lo[1], hi[1])


def test_names_are_the_halls_own():
    with zipfile.ZipFile(ROOT / 'assets' / '1970s.fiopak') as pack:
        building = {Path(n).stem for n in pack.namelist() if n.endswith('.obj')}
    assert not set(HEIGHTS) & building


def test_lit_beacons_and_consoles_glow(made, tool):
    mtl = made[tool.MTL].decode()
    for material in ('beacon_lamp', 'bulb_lit', 'lamp_green', 'crt_amber_trace'):
        block = mtl.split(f'newmtl {material}\n', 1)[1].split('newmtl', 1)[0]
        assert 'Ke ' in block, material


def test_the_pack_holds_the_models_and_textures():
    tool = _load('make_70s_halls_models')
    with zipfile.ZipFile(PACK) as pack:
        names = set(pack.namelist())
    for model in HEIGHTS:
        assert tool.FOLDER + model + '.obj' in names, model
    assert tool.FOLDER + tool.MTL in names
    for picture in tool.PICTURES:
        assert tool.FOLDER + picture in names
    from engine import material_maps
    for texture in tool.TEXTURES:
        stem = texture[:-4]
        members = [texture, stem + '.mat.json']
        if material_maps.is_surface_texture('1970s_halls/' + texture):   # (not sign_section_E: "_E" is a map's)
            members += [stem + '_n.webp', stem + '_m.webp']
        for member in members:
            assert tool.TEXTURE_FOLDER + member in names, member


def test_the_halls_name_the_pack_as_it_is():
    halls = _load('office_1970s_halls')
    tool = _load('make_70s_halls_models')
    assert halls.HALLS_MODELS == {name[:-4] for name in tool.MODELS}
    assert {name + '.png' for name in halls.HALLS_TEXTURES} == set(tool.TEXTURES)
    assert halls.tex('terrazzo_dark') == '1970s_halls/terrazzo_dark.png'
    assert halls.tex('walnut_panel') == '1970s/walnut_panel.png'
    assert halls.model_path('Vault_Door_Round.obj') == '1970s_halls/Vault_Door_Round.obj'
    assert halls.model_path('Terminal_70s.obj') == '1970s/Terminal_70s.obj'


def test_models_are_deterministic(tool):
    names = ['Rock_Face.obj', 'Shelving_Binders_70s.obj', 'Fanfold_Stack_70s.obj']
    assert tool.model_files(names) == tool.model_files(names)
