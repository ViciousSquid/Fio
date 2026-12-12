"""GUI screens on models (engine.gui_models): a Prop whose OBJ model has a
``tools/gui`` material holds a GUI for it, as a brush holds one for a face."""

import os
import subprocess
import sys
import zipfile

import glm
import numpy as np
import pytest

from engine import gui_bindings, gui_models
from engine import gui_surface as gs
from engine import gui_surface_gl
from tests.helpers.paths import REPO_ROOT, repo_path

#: The monitors were modelled in centimetres and load at the player's scale
#: (their ``# fio:scale=``); the kiosk was made at the player's height.
CM = 0.5556

MODELS = {
    # model: (screen width / height, size of the screen in units)
    'Retro_CRT_Monitor.obj': (4 / 3, (30.0 * CM, 22.5 * CM)),
    'Flat_Panel_Monitor.obj': (16 / 9, (53.2 * CM, 29.925 * CM)),
    'Info_Kiosk.obj': (9 / 16, (34.0, 60.44)),
}


class _Prop:
    """A Prop as the GUI code sees it: a position and properties."""

    def __init__(self, model, pos=(0.0, 0.0, 0.0), **props):
        self.pos = list(pos)
        self.properties = {'type': 'prop', 'render_mode': 'model', 'model_path': model,
                           'rotation': [0.0, 0.0, 0.0], 'scale': [1.0, 1.0, 1.0],
                           'name': props.pop('name', 'Screen_Prop'),
                           'id': props.pop('id', 'prop-1'), **props}


@pytest.fixture(autouse=True)
def _fresh_models():
    gui_models.forget()
    yield
    gui_models.forget()


# --- The models ---------------------------------------------------------------

@pytest.mark.parametrize('model', sorted(MODELS))
def test_each_model_has_one_flat_screen_the_right_shape(model):
    screens = gui_models.screens(model)
    assert list(screens) == ['screen']
    frame = gs.face_frame(_Prop(model), 'screen')
    aspect, (width, height) = MODELS[model]
    assert frame.width == pytest.approx(width, rel=0.01)
    assert frame.height == pytest.approx(height, rel=0.01)
    assert frame.width / frame.height == pytest.approx(aspect, rel=0.01)
    # It faces the front (+Z; the kiosk's leans back a little) and reads
    # upright from there: GUI (0, 0) at the top left.
    assert frame.normal[2] > 0.95
    assert np.allclose(frame.right / frame.width, (1.0, 0.0, 0.0), atol=1e-6)
    assert (frame.down / frame.height)[1] < -0.95
    assert sorted(map(tuple, frame.uv.round(6).tolist())) == [
        (0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)]


def test_the_kiosk_is_the_players_height_its_screen_at_eye_level():
    from engine.obj_loader import OBJLoader
    loader = OBJLoader()
    assert loader.load(repo_path('assets', 'models', 'Info_Kiosk.obj'))
    heights = [v[1] for v in loader.vertices]
    assert min(heights) == 0.0 and 100.0 <= max(heights) <= 102.0
    frame = gs.face_frame(_Prop('Info_Kiosk.obj'), 'screen')
    centre = frame.point(0.5, 0.5)
    assert 55.0 <= centre[1] <= 75.0


def test_the_screen_material_is_the_gui_texture_and_white():
    from engine.obj_loader import OBJLoader
    for model in MODELS:
        loader = OBJLoader()
        assert loader.load(repo_path('assets', 'models', model))
        screen = loader.materials['screen']
        assert gs.is_gui_texture(screen['texture'])
        assert tuple(screen['color']) == (1.0, 1.0, 1.0)


def test_the_flat_panel_is_the_one_the_tool_writes(tmp_path):
    subprocess.run([sys.executable, repo_path('tools', 'make_gui_screen_models.py'),
                    str(tmp_path)], check=True, cwd=REPO_ROOT, capture_output=True)
    # Only the flat panel: the CRT and the kiosk are hand-made now.
    assert sorted(p.name for p in tmp_path.iterdir()) == [
        'Flat_Panel_Monitor.mtl', 'Flat_Panel_Monitor.obj']
    # The same bytes as ship in the office pack.
    with zipfile.ZipFile(repo_path('assets', 'models_office.fiopak')) as pack:
        for ext in ('.obj', '.mtl'):
            name = 'Flat_Panel_Monitor' + ext
            assert (tmp_path / name).read_bytes() == pack.read('assets/models/' + name)


def test_a_model_without_a_gui_material_has_no_screen():
    prop = _Prop('Oil_Drum.obj')
    assert gui_models.screens('Oil_Drum.obj') == {}
    assert gui_models.screen_names(prop) == []
    assert gs.face_texture(prop, 'anything') == ''
    assert gs.face_frame(prop, 'anything') is None


def test_a_material_named_after_the_gui_texture_is_a_screen_too(tmp_path):
    obj = tmp_path / 'sign.obj'
    obj.write_text('v 0 0 0\nv 10 0 0\nv 10 5 0\nv 0 5 0\n'
                   'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                   'usemtl tools/gui\nf 1/1 2/2 3/3 4/4\n', encoding='utf-8')
    screens = gui_models.read_screens(str(obj))
    assert list(screens) == ['tools/gui']
    assert np.allclose(screens['tools/gui'].normal, (0.0, 0.0, 1.0))


_QUAD = ('v 0 0 0\nv 10 0 0\nv 10 5 0\nv 0 5 0\n'
         'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n')


def _library(tmp_path):
    (tmp_path / 'shared.mtl').write_text(
        'newmtl Wood\nKd 0.5 0.3 0.1\nmap_Kd wood.png\n'
        'newmtl Screen\nKd 1 1 1\nmap_Kd ../textures/tools/gui.png\n', encoding='utf-8')


def test_a_model_using_no_screen_material_of_a_shared_library_is_not_read_whole(tmp_path, monkeypatch):
    # The 1970s office's models share libraries that hold a terminal's screen
    # material: one using only wood is known to have no screen from its
    # material names, without parsing it (seconds over a map's models).
    _library(tmp_path)
    desk = tmp_path / 'desk.obj'
    desk.write_text('mtllib shared.mtl\n' + _QUAD + 'usemtl Wood\nf 1/1 2/2 3/3 4/4\n',
                    encoding='utf-8')
    gui_models._LIBRARY_SCREENS.clear()
    assert gui_models.may_have_screens(str(desk)) is False
    import engine.obj_loader as obj_loader
    monkeypatch.setattr(obj_loader.OBJLoader, 'load',
                        lambda *_a: pytest.fail('read whole'))
    assert gui_models.read_screens(str(desk)) == {}


def test_a_model_using_a_shared_librarys_screen_material_still_has_its_screen(tmp_path):
    _library(tmp_path)
    terminal = tmp_path / 'terminal.obj'
    terminal.write_text('mtllib shared.mtl\n' + _QUAD + 'usemtl Screen\nf 1/1 2/2 3/3 4/4\n',
                        encoding='utf-8')
    gui_models._LIBRARY_SCREENS.clear()
    assert gui_models.may_have_screens(str(terminal)) is True
    assert list(gui_models.read_screens(str(terminal))) == ['Screen']


@pytest.mark.parametrize("head", ["", "mtllib missing.mtl\n"])
def test_a_model_whose_materials_cannot_be_told_is_read_whole(tmp_path, head):
    obj = tmp_path / 'plain.obj'
    obj.write_text(head + _QUAD + 'usemtl Wood\nf 1/1 2/2 3/3 4/4\n', encoding='utf-8')
    assert gui_models.may_have_screens(str(obj)) is True


def test_every_shipped_model_has_the_screens_a_whole_read_finds(monkeypatch):
    import glob
    models = sorted(glob.glob(repo_path('assets', 'models', '**', '*.obj'), recursive=True))
    if not models:
        pytest.skip('no loose models')
    real = gui_models.may_have_screens
    for path in models:
        monkeypatch.setattr(gui_models, 'may_have_screens', lambda _p: True)
        whole = sorted(gui_models.read_screens(path))
        monkeypatch.setattr(gui_models, 'may_have_screens', real)
        assert sorted(gui_models.read_screens(path)) == whole, path


def test_a_sprite_prop_shows_no_screen():
    prop = _Prop('Flat_Panel_Monitor.obj', render_mode='billboard')
    assert gui_models.screen_names(prop) == []


# --- Placement ----------------------------------------------------------------

def test_the_screen_moves_turns_and_scales_with_the_prop():
    prop = _Prop('Flat_Panel_Monitor.obj', pos=(100.0, 40.0, 120.0))
    before = gs.face_frame(prop, 'screen')
    assert np.allclose(before.origin, (100.0 - 26.6 * CM, 40.0 + 46.125 * CM, 120.0 + 1.0 * CM))
    prop.properties['rotation'] = [0.0, 180.0, 0.0]
    turned = gs.face_frame(prop, 'screen')
    assert np.allclose(turned.normal, (0.0, 0.0, -1.0), atol=1e-6)
    # Seen from its new front the GUI still reads left to right.
    assert np.allclose(turned.right / turned.width, (-1.0, 0.0, 0.0), atol=1e-6)
    prop.properties['scale'] = [2.0, 2.0, 2.0]
    assert gs.face_frame(prop, 'screen').width == pytest.approx(2 * before.width)
    prop.properties['rotation'] = [0.0, 90.0, 0.0]
    assert np.allclose(gs.face_frame(prop, 'screen').normal, (1.0, 0.0, 0.0), atol=1e-6)


def test_a_quarter_turned_gui_lies_across_the_screen():
    prop = _Prop('Flat_Panel_Monitor.obj')
    frame = gs.face_frame(prop, 'screen', {'rotation': 90})
    assert frame.width == pytest.approx(29.925 * CM)
    assert frame.height == pytest.approx(53.2 * CM)
    assert np.allclose(frame.normal, (0.0, 0.0, 1.0))


def test_a_ray_at_the_screen_meets_it_from_the_front_only():
    prop = _Prop('Retro_CRT_Monitor.obj', pos=(0.0, 40.0, 0.0))
    frame = gs.face_frame(prop, 'screen')
    centre = frame.point(0.5, 0.5)
    hit = frame.ray_uv(centre + np.array((0.0, 0.0, 50.0)), np.array((0.0, 0.0, -1.0)))
    assert hit is not None and hit[1] == pytest.approx(0.5) and hit[2] == pytest.approx(0.5)
    assert frame.ray_uv(centre - np.array((0.0, 0.0, 50.0)), np.array((0.0, 0.0, 1.0))) is None


# --- A Prop holds GUIs as a brush does -----------------------------------------

def _gui_prop(**props):
    prop = _Prop('Flat_Panel_Monitor.obj', **props)
    layout = gs.new_layout([640, 360])
    layout['elements'].append(gs.new_element('button', 'Lights', [10, 10, 200, 80]))
    layout['elements'].append(gs.new_element('text', 'Status', [10, 100, 300, 40]))
    gs.set_layout(prop, 'screen', layout)
    return prop, layout


def test_a_prop_keeps_its_gui_in_its_properties():
    prop, layout = _gui_prop()
    assert prop.properties[gs.LAYOUTS_KEY] == {'screen': layout}
    assert gs.is_thing(prop) and gs.carries_layouts(prop) and gs.has_gui(prop)
    assert gs.gui_faces(prop) == [('screen', layout)]
    assert gs.carrier_id(prop) == 'prop-1' and gs.carrier_name(prop) == 'Screen_Prop'
    # A GUI for a material the model has no screen of is kept, not shown.
    gs.set_layout(prop, 'nothing', gs.new_layout())
    assert [key for key, _ in gs.gui_faces(prop)] == ['screen']
    gs.set_layout(prop, 'nothing', None)
    gs.set_layout(prop, 'screen', None)
    assert gs.LAYOUTS_KEY not in prop.properties and not gs.has_gui(prop)


def test_gui_inputs_and_outputs_reach_a_prop_through_io():
    from editor.io_system import entity_inputs, entity_outputs, _gui_entity_input
    prop, layout = _gui_prop()
    assert 'OnLights' in [io.name for io in entity_outputs(prop)]
    assert 'SetGuiText' in [io.name for io in entity_inputs(prop)]
    assert _gui_entity_input(prop, 'setguitext', 'Status,ONLINE', None)
    assert gs.find_element(layout, 'Status')['text'] == 'ONLINE'
    assert _gui_entity_input(prop, 'guioff', '', None)
    assert layout['enabled'] is False
    assert gs.press_named(prop, 'Lights') == [('OnLights', None), ('OnGuiPress', 'Lights')]


def test_another_gui_reads_whether_a_props_screen_is_on_and_its_page():
    prop, layout = _gui_prop()
    layout['pages'] = ['Home', 'Help']
    assert gui_bindings.entity_value(prop, 'gui_on') is True
    assert gui_bindings.entity_value(prop, 'gui_page') == 'Home'
    gs.apply_input(prop, 'setguipage', 'Help')
    gs.apply_input(prop, 'guioff', '')
    assert gui_bindings.entity_value(prop, 'gui_on') is False
    assert gui_bindings.entity_value(prop, 'gui_page') == 'Help'
    assert gui_bindings.entity_value(_Prop('Oil_Drum.obj'), 'gui_on') is gs.MISSING


def test_a_save_keeps_a_props_screen_as_play_left_it():
    prop, layout = _gui_prop()
    gs.apply_input(prop, 'setguitext', 'Status,SAVED')
    state = gs.runtime_state(prop.properties[gs.LAYOUTS_KEY])
    gs.apply_input(prop, 'setguitext', 'Status,LATER')
    assert gs.restore_runtime_state(prop, state)
    assert gs.find_element(layout, 'Status')['text'] == 'SAVED'


# --- Drawing ------------------------------------------------------------------

def test_play_draws_a_screen_with_no_gui_dark_and_the_editor_leaves_it():
    shown, layout = _gui_prop(pos=(-100.0, 0.0, 0.0))
    spare = _Prop('Flat_Panel_Monitor.obj', pos=(100.0, 0.0, 0.0), id='prop-2')
    eye = (0.0, 30.0, 200.0)
    played = gui_surface_gl.collect([], eye, [shown, spare], dark=True)
    assert [(f.brush, f.layout is layout) for f in played] == [(shown, True), (spare, False)]
    dark = played[1].layout
    assert dark['enabled'] is False                      # baked as a dark screen
    assert played[1].key == ('prop-2', 'screen')
    edited = gui_surface_gl.collect([], eye, [shown, spare], dark=False)
    assert [f.brush for f in edited] == [shown]
    # Nothing is drawn of a screen seen from behind.
    assert gui_surface_gl.collect([], (0.0, 30.0, -200.0), [shown, spare], dark=True) == []


def test_only_props_with_screens_are_looked_at_by_the_pass():
    from engine import play_passes
    panel = _Prop('Flat_Panel_Monitor.obj')
    drum = _Prop('Oil_Drum.obj')

    class Light:
        properties = {'type': 'light'}
        pos = [0, 0, 0]

    assert play_passes.model_screens([drum, panel, Light()]) == [panel]
    assert play_passes.model_screens(()) == ()


# --- Aiming in play -------------------------------------------------------------

class _Bag:
    pass


class _Rows:
    """Collision rows the ray meets, nearest first."""

    def __init__(self, hits):
        self.brushes = [brush for brush, _ in hits]
        self._dists = [dist for _, dist in hits]

    def ray_hits(self, _origin, _direction, _distance):
        return np.arange(len(self.brushes)), np.asarray(self._dists, dtype=float)


def _played(prop, rows=None):
    from engine.logic_gui import LogicGui
    fired = []
    logic = _Bag()
    logic.editor_state = _Bag()
    logic.editor_state.brushes = []
    logic.editor_state.things = [prop]
    logic.combat_runtime = _Bag()
    logic.combat_runtime._blocks_hitscan = lambda brush: True
    logic.collision_runtime = _Bag()
    logic.collision_runtime.collision_rows = lambda: rows
    logic.io_manager = _Bag()
    logic.io_manager.fire_output = (
        lambda entity, name, value=None, activator_entity=None: fired.append((entity, name, value)))
    logic.player_runtime = _Bag()
    logic.player_runtime.player = None
    frame = gs.face_frame(prop, 'screen', gs.layout_for(prop, 'screen'))
    point = frame.point(110 / 640, 50 / 360)              # the Lights button
    eye = point + frame.normal * 40
    logic.combat_runtime._aim = lambda: (glm.vec3(*eye), glm.normalize(glm.vec3(*(point - eye))))
    return LogicGui(logic), fired


def test_use_on_a_props_screen_fires_its_button_on_the_prop():
    prop, _layout = _gui_prop()
    gui, fired = _played(prop)
    assert gui.brushes() == [prop]
    assert gui.tick(use_pressed=True) is True
    assert [(e is prop, name) for e, name, _ in fired] == [
        (True, 'OnGuiFocus'), (True, 'OnLights'), (True, 'OnGuiPress')]
    assert gui.published_focus()[0] == ('prop-1', 'screen')


def test_the_props_own_collision_does_not_hide_its_screen_but_a_wall_does():
    prop, _layout = _gui_prop()
    own = {'pos': [0, 17, 0], 'size': [31, 26, 9], '_model_collision': True,
           '_physics_entity': prop}
    gui, _fired = _played(prop, _Rows([(own, 5.0)]))
    assert gui.find_focus() is not None
    wall = {'pos': [0, 30, 20], 'size': [100, 100, 4], 'id': 'wall'}
    gui, _fired = _played(prop, _Rows([(own, 5.0), (wall, 10.0)]))
    assert gui.find_focus() is None
