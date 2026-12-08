"""Brush kinds that exclude each other (engine/brush_kinds.py), and a gravity
volume as every non-editor system sees it: mended at load, its I/O type and
handlers, invisible in play, never solid, its own view filter."""
from types import SimpleNamespace

import numpy as np
import pytest

from engine import brush_kinds as kinds
from engine import gravity_volumes as gv
from engine import render_table as rt
from engine.physics import brush_body
from tests.helpers.worlds import box_brush


def _volume(name='vol', **props):
    brush = box_brush(name, (0.0, 128.0, 0.0), (256.0, 256.0, 256.0), **props)
    kinds.make_gravity_volume(brush)
    return brush


# -- refusals ---------------------------------------------------------------

@pytest.mark.parametrize('props', [
    {'is_trigger': True}, {'is_mover': True}, {'is_door': True},
    {'is_physics': True}, {'shader': 'Water'}, {'is_water': True},
    {'shader': 'Fog'}, {'is_fog': True},
    {'textures': {'top': 'water_blue.png'}},
])
def test_a_logic_physics_water_or_fog_brush_cannot_be_a_gravity_volume(props):
    assert kinds.refusal(box_brush('b', **props), 'gravity') == kinds.NOT_GRAVITY


def test_a_plain_glass_or_coloured_brush_can_be_a_gravity_volume():
    for props in ({}, {'shader': 'Glass'}, {'shader': 'Glow'}, {'colour': [1, 0, 0]}):
        assert kinds.refusal(box_brush('b', **props), 'gravity') is None


@pytest.mark.parametrize('props', [
    {'is_trigger': True}, {'is_mover': True}, {'is_door': True},
    {'shader': 'Water'}, {'is_fog': True}, {'is_gravity_volume': True},
])
def test_a_physics_brush_is_never_a_trigger_mover_door_water_fog_or_volume(props):
    assert kinds.refusal(box_brush('b', **props), 'physics') == kinds.NOT_PHYSICS


def test_a_physics_brush_refuses_the_water_and_fog_shaders_only():
    crate = box_brush('crate', is_physics=True)
    assert kinds.refusal(crate, 'shader', 'Water') == kinds.NOT_WATER_FOG
    assert kinds.refusal(crate, 'shader', 'Fog') == kinds.NOT_WATER_FOG
    assert kinds.refusal(crate, 'shader', 'Glass') is None
    assert kinds.refusal(crate, 'trigger') == kinds.NOT_TRIGGER
    assert kinds.refusal(crate, 'mover') == kinds.NOT_MOVER


@pytest.mark.parametrize('props', [
    {'shader': 'Water'}, {'is_water': True}, {'is_fog': True}, {'shader': 'Fog'},
    {'is_physics': True}, {'is_gravity_volume': True},
])
def test_water_fog_physics_and_volumes_cannot_be_triggers(props):
    assert kinds.refusal(box_brush('b', **props), 'trigger') == kinds.NOT_TRIGGER


def test_a_trigger_or_volume_has_no_shader_and_no_colour():
    for brush in (box_brush('t', is_trigger=True), _volume()):
        for shader in ('Glass', 'Glow', 'Water', 'Fog'):
            assert kinds.refusal(brush, 'shader', shader)
        assert kinds.refusal(brush, 'shader', '<None>') is None
        assert kinds.refusal(brush, 'colour') == kinds.NOT_COLOUR
    assert kinds.refusal(box_brush('plain'), 'colour') is None


def test_a_volume_cannot_be_a_mover_or_door():
    assert kinds.refusal(_volume(), 'mover') == kinds.NOT_MOVER


# -- making a volume ----------------------------------------------------------

def test_making_a_volume_writes_its_defaults_and_strips_its_look():
    brush = box_brush('b', shader='Glass', glass_color=[1, 1, 1], glass_opacity=0.3,
                      colour=[1, 0, 0], tint=[0, 1, 0], glow_intensity=4.0,
                      textures={'top': 'water_a.png', 'north': 'bricks.png'})
    kinds.make_gravity_volume(brush)
    assert brush[gv.FLAG] is True
    for key, value in gv.DEFAULTS.items():
        assert brush[key] == value
    for key in ('shader', 'glass_color', 'glass_opacity', 'colour', 'tint',
                'glow_intensity', 'is_fog', 'is_water'):
        assert key not in brush
    # Every face shows the gravity texture (never water); its own come back.
    assert set(brush['textures'].values()) == {kinds.GRAVITY_TEXTURE}
    kinds.unmake_gravity_volume(brush)
    assert gv.FLAG not in brush and not any(k in brush for k in gv.DEFAULTS)
    assert brush['textures']['north'] == 'bricks.png'
    assert brush['textures']['top'] == 'water_a.png'


def test_making_a_volume_keeps_settings_it_had():
    brush = box_brush('b', gravity_direction='up', gravity_strength=0.0)
    kinds.make_gravity_volume(brush)
    assert brush['gravity_direction'] == 'up' and brush['gravity_strength'] == 0.0


# -- mending a map at load ----------------------------------------------------

def test_sanitise_leaves_plain_and_valid_brushes_alone():
    for brush in (box_brush('plain', colour=[1, 0, 0], shader='Glass'),
                  box_brush('trig', is_trigger=True, is_mover=True),
                  box_brush('crate', is_physics=True, shader='Glass'),
                  _volume()):
        before = dict(brush)
        assert kinds.sanitise(brush) == []
        assert brush == before


def test_sanitise_a_volume_drops_every_other_kind_and_its_look():
    brush = box_brush('v', is_gravity_volume=True, is_trigger=True, is_mover=True,
                      is_door=True, is_physics=True, physics_density=2.0,
                      shader='Fog', is_fog=True, fog_density=2.0, colour=[1, 0, 0])
    dropped = kinds.sanitise(brush)
    assert {'trigger', 'mover', 'door', 'prop_physics', 'fog', 'colour'} <= set(dropped)
    for key in ('is_trigger', 'is_mover', 'is_door', 'is_physics', 'physics_density',
                'shader', 'is_fog', 'fog_density', 'colour'):
        assert key not in brush
    assert brush[gv.FLAG]
    assert kinds.conflicts(brush) == []


def test_sanitise_a_physics_brush_drops_logic_water_and_fog():
    brush = box_brush('c', is_physics=True, is_trigger=True, is_door=True,
                      shader='Water', water_opacity=0.5)
    assert set(kinds.sanitise(brush)) == {'trigger', 'door', 'water'}
    assert brush_body.is_physics_brush(brush)
    assert not any(k in brush for k in ('is_trigger', 'is_door', 'shader', 'water_opacity'))


def test_a_physics_brush_water_by_its_textures_stops_being_physics():
    brush = box_brush('c', is_physics=True, physics_density=1.0,
                      textures={'top': 'water_deep.png'})
    assert kinds.sanitise(brush) == ['water']
    assert not brush_body.is_physics_brush(brush) and 'physics_density' not in brush
    assert brush['textures']['top'] == 'water_deep.png'


def test_sanitise_a_volume_dewaters_a_redundant_plane_too():
    """A redundant plane has no face (face_keys omits it) but its water
    texture still made the brush water: sanitise said water was dropped,
    the volume stayed water and Play skipped it."""
    from engine import brush_faces, brush_geometry as bg
    from engine.constants import is_water_brush
    brush = box_brush('v', is_gravity_volume=True)
    bg.box_to_geometry(brush)
    planes = brush['geometry']['planes']
    planes.append({'n': [1.0, 0.0, 0.0], 'd': 64.0, 'texture': 'water_deep.png'})
    planes[2]['texture'] = 'water_top.png'
    assert len(brush_faces.face_keys(brush)) == 6         # the extra plane is no face
    assert bg.get_convex(brush) is not None
    assert kinds.sanitise(brush) == ['water']
    assert not is_water_brush(brush) and kinds.playable(brush)
    assert len(planes) == 7 and planes[6]['d'] == 64.0      # indices kept
    assert planes[6]['texture'] == planes[2]['texture'] == kinds.VOLUME_TEXTURE
    assert bg.get_convex(brush).is_valid                    # the cache rebuilt


def test_sanitise_a_trigger_drops_water_fog_shader_and_colour():
    brush = box_brush('t', is_trigger=True, shader='Glass', glass_opacity=0.2,
                      colour=[0, 1, 0], tint=[1, 1, 1])
    assert set(kinds.sanitise(brush)) == {'shader Glass', 'colour'}
    assert brush['is_trigger']
    assert not any(k in brush for k in ('shader', 'glass_opacity', 'colour', 'tint'))
    water = box_brush('w', is_trigger=True, is_water=True)
    assert kinds.sanitise(water) == ['water']
    assert 'is_water' not in water and water['is_trigger']


@pytest.mark.qt
def test_loading_mends_a_copy_and_leaves_the_map_data_alone():
    pytest.importorskip('PyQt5')
    from editor.editor_state import EditorState
    record = dict(box_brush('vol', is_gravity_volume=True, is_trigger=True))
    record['textures'] = {'top': 'water_a.png'}
    EditorState().load_from_data({'brushes': [record], 'things': []}, save_undo=False)
    assert record['textures'] == {'top': 'water_a.png'} and record['is_trigger']


@pytest.mark.qt
def test_a_map_with_conflicting_kinds_loads_mended_with_a_warning(capsys):
    pytest.importorskip('PyQt5')
    from editor.editor_state import EditorState
    state = EditorState()
    state.load_from_data({'brushes': [
        dict(box_brush('vol', is_gravity_volume=True, is_trigger=True, colour=[1, 0, 0])),
        dict(box_brush('crate', is_physics=True, is_mover=True)),
        dict(box_brush('trig', is_trigger=True, is_fog=True)),
        dict(box_brush('wall')),
    ], 'things': []}, save_undo=False)
    by_name = {b['name']: b for b in state.brushes}
    assert len(by_name) == 4                                 # never refused
    assert by_name['vol'][gv.FLAG] and 'is_trigger' not in by_name['vol']
    assert 'colour' not in by_name['vol']
    assert by_name['crate']['is_physics'] and 'is_mover' not in by_name['crate']
    assert by_name['trig']['is_trigger'] and 'is_fog' not in by_name['trig']
    out = capsys.readouterr().out
    assert "brush 'vol'" in out and "brush 'crate'" in out and "brush 'trig'" in out
    assert "brush 'wall'" not in out


def test_playable_skips_conflicts_play_cannot_resolve():
    assert kinds.playable(_volume())
    assert kinds.playable(box_brush('crate', is_physics=True))
    assert kinds.playable(box_brush('plain'))
    assert not kinds.playable(dict(_volume(), is_trigger=True))
    assert not kinds.playable(dict(_volume(), is_physics=True))
    assert not kinds.playable(box_brush('crate', is_physics=True, is_door=True))
    assert not kinds.playable(box_brush('crate', is_physics=True, shader='Water'))
    # A stray colour is only ignored.
    assert kinds.playable(dict(_volume(), colour=[1, 0, 0]))


@pytest.mark.qt
def test_play_start_leaves_a_conflicting_physics_brush_scenery(fio_session):
    pytest.importorskip('PyQt5')
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    spots = {'good': (200.0, 64.0, 0.0), 't': (-200.0, 64.0, 0.0),
             'd': (0.0, 64.0, 200.0), 'w': (0.0, 64.0, -200.0), 'v': (300.0, 64.0, 300.0)}
    session = fio_session(level_data(
        brushes=room() + [box_brush(name, at, (64.0, 64.0, 64.0), is_physics=True)
                          for name, at in spots.items()],
        things=[make_thing(PlayerStart, 'start', (0, 8, 0))]))
    # Loading mends a conflict; one made after it (an edit, a script) is
    # met at play start, where the brush is left scenery.
    by_name = {b['name']: b for b in session.state.brushes}
    by_name['t']['is_trigger'] = True
    by_name['d']['is_door'] = True
    by_name['w']['shader'] = 'Water'
    by_name['v']['is_gravity_volume'] = True
    session.start_play()
    bodies = {b['name'] for b in session.state.brushes if b.get('_physics_body')}
    assert bodies == {'good'}


# -- I/O ----------------------------------------------------------------------

def test_a_volume_has_the_gravity_io_type_and_its_declared_io():
    from editor.io_system import (IOManager, get_entity_type_for_io, get_input_names,
                                  get_output_names, register_default_io)
    register_default_io()
    volume = _volume()
    assert get_entity_type_for_io(volume) == 'gravity'
    assert IOManager()._get_entity_type(volume) == 'gravity'
    assert set(get_input_names('gravity')) == {
        'Enable', 'Disable', 'Toggle', 'SetGravity', 'FlipGravity', 'SetStrength',
        'SetBlendTime'}
    assert set(get_output_names('gravity')) == {
        'OnEnabled', 'OnDisabled', 'OnGravityChanged', 'OnPlayerEnter', 'OnPlayerLeave'}


def test_every_gravity_input_has_a_handler():
    from editor.io_handlers import register_all_input_handlers
    from editor.io_system import IOManager, audit_io_coverage, register_default_io
    register_default_io()
    mgr = IOManager()
    register_all_input_handlers(mgr)
    audit = audit_io_coverage(mgr)
    assert not [e for e in audit['unimplemented_inputs'] if e[0] == 'gravity']
    assert not [e for e in audit['unknown_types'] if e[0] == 'gravity']


def _handler(name):
    from editor.io_handlers import register_all_input_handlers
    from editor.io_system import IOManager
    mgr = IOManager()
    register_all_input_handlers(mgr)
    return mgr._input_handlers[('gravity', name)]


def test_without_a_runtime_the_handlers_edit_the_brush():
    volume = _volume()
    _handler('setgravity')(volume, 'east', None)
    assert volume['gravity_direction'] == 'east'
    _handler('flipgravity')(volume, '', None)
    assert volume['gravity_direction'] == 'west'
    _handler('setstrength')(volume, '0', None)
    assert volume['gravity_strength'] == 0.0
    _handler('setblendtime')(volume, '2.5', None)
    assert volume['gravity_blend_time'] == 2.5
    _handler('disable')(volume, '', None)
    assert volume['gravity_enabled'] is False
    _handler('toggle')(volume, '', None)
    assert volume['gravity_enabled'] is True
    _handler('setstrength')(volume, 'nan', None)               # refused: kept finite
    assert np.isfinite(volume['gravity_strength'])


@pytest.mark.qt
def test_with_a_runtime_the_handlers_go_to_it(fio_session):
    pytest.importorskip('PyQt5')
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    session = fio_session(level_data(
        brushes=room() + [_volume()],
        things=[make_thing(PlayerStart, 'start', (0, 8, 0))])).start_play()
    session.step(1)
    logic = session.logic
    volume = next(b for b in session.state.brushes if b.get(gv.FLAG))
    runtime = logic.gravity_runtime
    (held,) = runtime.volumes
    _handler('setgravity')(volume, 'up', logic)
    assert held._target_down == (0.0, 1.0, 0.0)           # the runtime took it
    assert volume['gravity_direction'] == 'up'            # written back: a save keeps it
    _handler('disable')(volume, '', logic)
    assert not held.enabled
    _handler('enable')(volume, '', logic)
    assert held.enabled


# -- drawing and solidity ---------------------------------------------------

def test_a_volume_is_classed_as_a_trigger_so_it_is_hidden_in_play():
    bits = rt._brush_class_bits(_volume())
    assert bits & rt.CLASS_TRIGGER and bits & rt.CLASS_GRAVITY
    assert not bits & rt.CLASS_SHADOW_CASTER
    assert not bits & (rt.CLASS_WATER | rt.CLASS_FOG | rt.CLASS_GLASS | rt.CLASS_GLOW)
    plain = rt._brush_class_bits(box_brush('plain'))
    assert not plain & rt.CLASS_GRAVITY


def test_a_volume_is_drawn_while_editing_and_not_in_play():
    from engine.renderer.core.visibility import VisibilityMixin
    table = rt.RenderTable()
    volume, wall = _volume(), box_brush('wall', (512.0, 0.0, 0.0))
    table.sync([volume, wall], 1)
    slots = np.arange(table.count, dtype=np.int32)
    vslot = table.slot_of_id[volume['id']]
    editing = VisibilityMixin._classify_brush_slots(None, table, slots, {'play_mode': False})
    playing = VisibilityMixin._classify_brush_slots(None, table, slots, {'play_mode': True})
    assert vslot in editing['transparent'].tolist()
    assert vslot not in editing['opaque'].tolist()
    for group in playing.values():
        assert vslot not in group.tolist()


@pytest.mark.qt
@pytest.mark.parametrize('tier', ['forward', 'hd_high'])
def test_the_3d_editor_draws_a_volume_translucent_purple(tier):
    pytest.importorskip('OpenGL')
    import importlib
    instancing = importlib.import_module(f'engine.renderer.{tier}.instancing')
    colour = instancing._OVERRIDE_COLOURS[instancing._GRAVITY_ROW]
    assert colour[2] > colour[1] and colour[0] > colour[1]     # purple, not cyan


def test_a_volume_is_never_solid():
    from engine.constants import is_solid_world_brush
    from engine.logic_collision import LogicCollision
    from engine.logic_combat import LogicCombat
    volume = _volume()
    assert not is_solid_world_brush(volume)
    assert not LogicCombat._blocks_hitscan(volume)
    assert not LogicCollision(SimpleNamespace()).angled_brush_is_solid(volume)
    assert is_solid_world_brush(box_brush('wall'))


def test_the_spatial_grid_files_a_volume_apart_and_skips_a_conflicting_one():
    from engine.spatial_grid import SpatialGrid
    volume = _volume('vol')
    clash = dict(_volume('clash'), id='clash-id', is_mover=True)
    wall = box_brush('wall', (512.0, 0.0, 0.0))
    grid = SpatialGrid()
    grid.populate([volume, clash, wall])
    assert grid.gravity_volumes == [volume]
    assert wall in grid._all_solid
    assert volume not in grid._all_solid and clash not in grid._all_solid


def test_volumes_have_their_own_view_filter():
    from engine.view_filters import KEYS, ViewFilters, brush_group
    assert 'gravity' in KEYS
    volume, trigger = _volume(), box_brush('t', is_trigger=True)
    assert brush_group(rt._brush_class_bits(volume)) == 'gravity'
    assert brush_group(rt._brush_class_bits(trigger)) == 'triggers'
    filters = ViewFilters()
    filters.set_shown('gravity', False)
    assert filters.hides_brush(volume) and not filters.hides_brush(trigger)
    table = rt.RenderTable()
    table.sync([volume, trigger], 1)
    rows = filters.hidden_brush_rows(table.class_bits[:table.count])
    assert rows[table.slot_of_id[volume['id']]]
    assert not rows[table.slot_of_id[trigger['id']]]
