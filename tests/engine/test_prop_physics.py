"""prop_physics: the one thing in a Fio world the physics simulates.

A Prop is scenery: a model (or billboard) that collides -- Off, AABB or Mesh
-- and does nothing else. prop_physics is everything else: the Prop that is
simulated, carried, collected or explodes -- a Prop in every other way,
saved as ``prop_physics``. These pin the
separation, the maps that were migrated to it, and that the I/O system treats
the two alike: every input, output, handler and check a Prop has, a
prop_physics has too, so no map's logic breaks.
"""
import json
import pathlib
import subprocess
import sys

import pytest

from engine.prop_entity import (PHYSICS_ONLY_FLAGS, PROP_PHYSICS_TYPE, PROP_TYPE,
                                PROP_TYPES, Prop, prop_physics, is_physics_prop,
                                is_prop_type, set_physics)

ROOT = pathlib.Path(__file__).resolve().parents[2]


# -- the two classes -------------------------------------------------------------

def test_a_prop_never_has_physics():
    prop = Prop(pos=[0, 0, 0], properties={'physics_enabled': False})
    assert type(prop) is Prop
    assert prop.properties['type'] == PROP_TYPE
    assert 'physics_enabled' not in prop.properties      # scenery: no physics at all
    assert not is_physics_prop(prop)


def test_a_prop_physics_always_has_physics_and_is_a_prop():
    body = prop_physics(pos=[0, 0, 0], properties={'physics_enabled': False})
    assert isinstance(body, Prop) and type(body) is prop_physics
    assert body.properties['type'] == PROP_PHYSICS_TYPE
    assert body.properties['physics_enabled'] is True
    assert is_physics_prop(body)


def test_a_new_prop_physics_starts_as_a_solid_carryable_falling_box():
    body = prop_physics(pos=[0, 0, 0])
    p = body.properties
    assert p['no_collision'] is False and p['gravity'] is True
    assert p['collision_shape'] == 'simple'             # a cheap clip model
    assert p['carry_enabled'] is True
    assert p['render_mode'] == 'model' and p['model_path']


def test_a_new_prop_is_scenery_with_mesh_collision():
    prop = Prop(pos=[0, 0, 0])
    p = prop.properties
    assert type(prop) is Prop
    assert p['no_collision'] is False and p['collision_shape'] == 'mesh'
    assert not any(key in p for key in PHYSICS_ONLY_FLAGS)


@pytest.mark.parametrize('flag', ['carry_enabled', 'collect_enabled', 'explosive'])
def test_a_prop_that_carries_collects_or_explodes_is_a_prop_physics(flag):
    """A plain Prop is scenery: a record asking for any of these -- an older
    map, a spawner, a plugin -- is a prop_physics, keeping what it says. One
    that collides with nothing keeps still (walls and floors are for solid
    bodies), and a solid one keeps its gravity."""
    loose = Prop(pos=[0, 0, 0], properties={flag: True, 'no_collision': True,
                                            'gravity': True, 'carry_enabled': False}
                 if flag != 'carry_enabled' else {flag: True, 'no_collision': True})
    assert type(loose) is prop_physics and loose.properties[flag] is True
    assert loose.properties['physics_enabled'] is True
    assert loose.properties['gravity'] is False
    assert loose.properties['no_collision'] is True
    solid = Prop(pos=[0, 0, 0], properties={flag: True, 'no_collision': False,
                                            'gravity': True})
    assert type(solid) is prop_physics and solid.properties['gravity'] is True


def test_a_collectible_does_not_become_carryable_as_a_prop_physics():
    pickup = Prop(pos=[0, 0, 0], properties={'collect_enabled': True})
    assert type(pickup) is prop_physics
    assert pickup.properties['carry_enabled'] is False


def test_set_physics_turns_one_into_the_other_in_place():
    prop = Prop(pos=[1, 2, 3], properties={'name': 'crate', 'no_collision': True})
    same = prop
    assert set_physics(prop, True)
    assert prop is same and type(prop) is prop_physics
    assert prop.properties['type'] == PROP_PHYSICS_TYPE
    assert prop.properties['physics_enabled'] is True
    assert prop.properties['no_collision'] is True       # Solid as authored
    prop.properties['carry_enabled'] = True
    assert set_physics(prop, False)
    assert type(prop) is Prop and prop.properties['type'] == PROP_TYPE
    assert 'physics_enabled' not in prop.properties
    assert 'carry_enabled' not in prop.properties        # scenery again
    assert not set_physics(prop, False)                  # already a Prop
    assert not set_physics(object(), True)               # not a Prop at all


def test_type_tokens():
    assert PROP_TYPES == {'prop', 'prop_physics'}
    assert is_prop_type('prop') and is_prop_type('prop_physics')
    assert not is_prop_type('monster') and not is_prop_type(None)


def test_a_prop_record_with_physics_from_outside_the_repo_still_loads_as_one():
    """Every map in the repo saves prop_physics (below); a map that does not
    -- someone's own, not yet run through tools/migrate_prop_physics.py --
    still plays: a Prop with physics is a prop_physics."""
    body = Prop(pos=[0, 0, 0], properties={'type': 'prop', 'physics_enabled': True})
    assert type(body) is prop_physics


# -- saving and loading ----------------------------------------------------------

@pytest.mark.qt
def test_a_prop_physics_saves_and_loads_as_one_and_undo_keeps_it():
    pytest.importorskip("PyQt5")
    from editor.things import ENTITY_CATEGORIES, ENTITY_TYPES, Thing
    body = prop_physics(pos=[5, 0, 5], properties={'name': 'crate', 'mass': 3.0})
    record = body.to_dict()
    assert record['type'] == 'prop_physics'
    again = Thing.from_dict(json.loads(json.dumps(record)))
    assert type(again) is prop_physics
    assert again.properties['mass'] == 3.0 and again.properties['name'] == 'crate'
    prop = Thing.from_dict(Prop(pos=[0, 0, 0]).to_dict())
    assert type(prop) is Prop
    assert ENTITY_TYPES['prop_physics'] is prop_physics
    assert 'prop_physics' in ENTITY_CATEGORIES['Gameplay']


def test_the_player_and_plugin_loaders_know_prop_physics():
    code = (
        "from plugins.entitybase import Thing\n"
        "import engine.prop_entity as pe\n"
        "body = Thing.from_dict({'type': 'prop_physics', 'pos': [0, 0, 0],\n"
        "                        'properties': {'type': 'prop_physics'}})\n"
        "assert type(body).__name__ == 'prop_physics', type(body)\n"
        "prop = Thing.from_dict({'type': 'prop', 'pos': [0, 0, 0], 'properties': {}})\n"
        "assert type(prop).__name__ == 'Prop', type(prop)\n"
        "print('ok')\n")
    # The player tier: no PyQt5, so engine.prop_entity builds on the fallback.
    out = subprocess.run([sys.executable, '-c',
                          "import sys; sys.modules['PyQt5'] = None\n" + code],
                         cwd=ROOT, capture_output=True, text=True)
    assert out.returncode == 0 and out.stdout.strip() == 'ok', out.stderr[-2000:]


def test_a_prop_made_scenery_does_not_get_its_carrying_back_on_a_collection_reset():
    """A collected body puts its carry setting by, for resetting the
    collection to restore. Made a plain Prop, it has none to restore."""
    body = prop_physics(pos=[0, 0, 0], properties={
        'carry_enabled': True, 'collect_enabled': True, 'collect_collected': True})
    assert body.properties['carry_enabled'] is False      # collected: not carried
    set_physics(body, False)
    body.properties['collect_collected'] = True
    body.reset_collection()
    assert type(body) is Prop and 'carry_enabled' not in body.properties


def test_a_collected_prop_physics_still_gets_its_carrying_back_on_a_reset():
    body = prop_physics(pos=[0, 0, 0], properties={
        'carry_enabled': True, 'collect_enabled': True, 'collect_collected': True})
    body.reset_collection()
    assert body.properties['carry_enabled'] is True


def test_a_prop_physics_made_as_one_gets_a_prop_physics_defaults():
    """Made as a prop_physics -- carrying or not -- it is a solid, falling box,
    whatever it does not say; only a Prop record that carries, collects or
    explodes is read as that Prop was (see the test above it)."""
    for props in ({'carry_enabled': True}, {'collect_enabled': True},
                  {'explosive': True}, {}):
        body = prop_physics(pos=[0, 0, 0], properties=dict(props))
        p = body.properties
        assert p['no_collision'] is False and p['gravity'] is True, props
        assert p['collision_shape'] == 'simple', props
    adopted = Prop(pos=[0, 0, 0], properties={'carry_enabled': True})
    assert type(adopted) is prop_physics
    assert adopted.properties['no_collision'] is True         # as the Prop said
    assert adopted.properties['gravity'] is False
    assert not hasattr(adopted, '_adopted_prop_record')


def test_only_a_prop_physics_becomes_a_physics_body():
    """The collision runtime makes bodies of prop_physics alone: a Prop whose
    physics_enabled is written behind its back is still scenery."""
    import inspect
    from engine import logic_collision
    source = inspect.getsource(logic_collision)
    assert "props.get('type') == 'prop_physics'" in source


# -- the maps --------------------------------------------------------------------

def test_every_map_in_the_repo_saves_its_physics_props_as_prop_physics():
    out = subprocess.run([sys.executable, 'tools/migrate_prop_physics.py', '--check'],
                         cwd=ROOT, capture_output=True, text=True)
    assert out.returncode == 0, out.stdout + out.stderr


def test_the_showcase_has_its_physics_props_and_its_scenery():
    data = json.loads((ROOT / 'maps' / '_SHOWCASE.json').read_text(encoding='utf-8'))
    kinds = [t['type'] for t in data['things'] if t['type'] in PROP_TYPES]
    assert kinds.count('prop_physics') == 13 and kinds.count('prop') == 3
    for record in data['things']:
        if record['type'] == 'prop':
            assert not any(record['properties'].get(key) for key in PHYSICS_ONLY_FLAGS)


def test_the_migration_rewrites_only_what_makes_a_prop_physics(tmp_path):
    sys.path.insert(0, str(ROOT / 'tools'))
    try:
        import migrate_prop_physics as tool
    finally:
        sys.path.pop(0)
    data = {'version': 3, 'brushes': [], 'things': [
        {'type': 'prop', 'pos': [0, 0, 0], 'properties': {'type': 'prop', 'physics_enabled': True}},
        {'type': 'prop', 'pos': [1, 0, 0], 'properties': {'type': 'prop', 'carry_enabled': True,
                                                          'no_collision': False}},
        {'type': 'prop', 'pos': [2, 0, 0], 'properties': {'type': 'prop', 'collect_enabled': True,
                                                          'no_collision': True}},
        {'type': 'prop', 'pos': [3, 0, 0], 'properties': {'type': 'prop', 'carry_enabled': False}},
        {'type': 'logic_spawner', 'pos': [4, 0, 0], 'properties': {
            'type': 'logic_spawner', 'spawn_type': 'Prop',
            'spawn_properties': {'collect_enabled': True}}},
    ]}
    for layout in ({'separators': (',', ':')}, {'indent': 4}):
        path = tmp_path / 'map.json'
        path.write_text(json.dumps(data, **layout))
        assert tool.migrate_file(str(path), check=True) == 5
        assert tool.migrate_file(str(path)) == 5
        text = path.read_text()
        migrated = json.loads(text)
        assert [t['type'] for t in migrated['things']] == [
            'prop_physics', 'prop_physics', 'prop_physics', 'prop', 'logic_spawner']
        assert migrated['things'][0]['properties']['type'] == 'prop_physics'
        assert migrated['things'][4]['properties']['spawn_type'] == 'prop_physics'
        expected = json.loads(json.dumps(data))
        for index in (0, 1, 2):
            expected['things'][index]['type'] = 'prop_physics'
            expected['things'][index]['properties']['type'] = 'prop_physics'
        # Simulated now: the solid carryable keeps its gravity (the default);
        # the pickup that collides with nothing keeps still.
        expected['things'][1]['properties']['physics_enabled'] = True
        expected['things'][2]['properties']['gravity'] = False
        expected['things'][2]['properties']['physics_enabled'] = True
        expected['things'][4]['properties']['spawn_type'] = 'prop_physics'
        # And so does the pickup the spawner makes.
        expected['things'][4]['properties']['spawn_properties'].update(
            gravity=False, physics_enabled=True)
        # The scenery keeps no physics setting, not even one switched off.
        del expected['things'][3]['properties']['carry_enabled']
        assert text == json.dumps(expected, **layout)       # same layout
        assert tool.migrate_file(str(path)) == 0             # and only once


def test_the_migration_strips_what_the_engine_calls_physics_from_scenery(tmp_path):
    """A plain Prop record loses every physics setting -- the same ones the
    engine drops when it loads one -- and keeps the rest; so does what a
    spawner spawns as a Prop. A prop_physics keeps them all."""
    from engine.explosions import EXPLOSIVE_DEFAULTS
    from engine.prop_entity import PHYSICS_SETTING_DEFAULTS, is_physics_setting
    tool = _migration_tool()
    for key in list(PHYSICS_SETTING_DEFAULTS) + list(EXPLOSIVE_DEFAULTS) + [
            'physics_enabled', 'bounciness', 'rolls', 'topples']:
        assert tool.is_physics_setting(key) and is_physics_setting(key), key
    for key in ('no_collision', 'collision_shape', 'collision_size', 'model_path',
                'scale', 'rotation', 'name', 'render_mode'):
        assert not tool.is_physics_setting(key) and not is_physics_setting(key), key
    scenery = {'type': 'prop', 'pos': [0, 0, 0], 'properties': {
        'type': 'prop', 'model_path': 'chair.obj', 'no_collision': False,
        'mass': 2.0, 'gravity': False, 'carry_enabled': False, 'physics_enabled': False,
        'collect_type': 'item', 'drop_velocity': 0.0, 'topples': False}}
    assert tool.migrate_record(scenery)
    assert scenery['type'] == 'prop' and scenery['properties'] == {
        'type': 'prop', 'model_path': 'chair.obj', 'no_collision': False}
    assert not tool.migrate_record(scenery)                  # only once
    spawner = {'type': 'logic_spawner', 'pos': [0, 0, 0], 'properties': {
        'spawn_type': 'Prop', 'spawn_properties': {'mass': 3.0, 'model_path': 'x.obj'}}}
    assert tool.migrate_record(spawner)
    assert spawner['properties']['spawn_properties'] == {'model_path': 'x.obj'}
    body = {'type': 'prop_physics', 'pos': [0, 0, 0], 'properties': {
        'type': 'prop_physics', 'physics_enabled': True, 'mass': 2.0}}
    assert not tool.migrate_record(body) and body['properties']['mass'] == 2.0


def _migration_tool():
    sys.path.insert(0, str(ROOT / 'tools'))
    try:
        import migrate_prop_physics as tool
    finally:
        sys.path.pop(0)
    return tool


def test_a_migrated_model_record_keeps_what_it_was_read_as():
    """A pre-Prop model record is solid, and collides as a box, unless it
    says otherwise; a prop_physics record is read with a prop_physics's
    defaults. The migration writes what the model was read as before its
    type changes, so a solid model does not lose its collision."""
    from engine.prop_entity import LEGACY_MODEL_DEFAULTS, legacy_model_properties
    tool = _migration_tool()
    assert tool.LEGACY_MODEL_DEFAULTS == LEGACY_MODEL_DEFAULTS
    record = {'type': 'model', 'pos': [0, 0, 0],
              'properties': {'model_path': 'Oil_Drum.obj', 'carry_enabled': True}}
    # Read as every loader reads a model record (legacy_model_properties)...
    before = Prop(pos=[0, 0, 0],
                  properties=legacy_model_properties(record['properties']))
    assert tool.migrate_record(record)
    assert record['type'] == 'prop_physics'
    props = record['properties']
    assert props['no_collision'] is False and props['collision_shape'] == 'aabb'
    assert props.get('gravity', True) is True          # solid: it still falls
    # ... and as a prop_physics record is read.
    after = prop_physics(pos=[0, 0, 0], properties=dict(props))
    assert type(after) is prop_physics
    for key in ('no_collision', 'collision_shape', 'render_mode', 'carry_enabled'):
        assert after.properties[key] == before.properties[key], key
    # A record that names its type only in its properties is read the same.
    nested = {'pos': [0, 0, 0], 'properties': {
        'type': 'model', 'model_path': 'Oil_Drum.obj', 'carry_enabled': True}}
    assert tool.migrate_record(nested)
    assert nested['type'] == 'prop_physics'
    assert nested['properties']['no_collision'] is False
    assert nested['properties']['collision_shape'] == 'aabb'
    assert nested['properties'].get('gravity', True) is True
    # A model that said it collides with nothing keeps still, as before.
    loose = {'type': 'model', 'pos': [0, 0, 0],
             'properties': {'collect_enabled': True, 'no_collision': True}}
    assert tool.migrate_record(loose)
    assert loose['properties']['no_collision'] is True
    assert loose['properties']['gravity'] is False


# -- the I/O system: a prop_physics is a Prop ----------------------------------------

@pytest.fixture
def io():
    pytest.importorskip("PyQt5", reason="editor.io_system needs the editor tier")
    from editor import io_system
    return io_system


@pytest.mark.qt
def test_a_prop_physics_has_every_input_and_output_a_prop_has(io):
    assert io.io_type('prop_physics') == 'prop' and io.io_type('monster') == 'monster'
    assert io.is_registered_type('prop_physics')
    assert ([d.name for d in io.get_inputs('prop_physics')]
            == [d.name for d in io.get_inputs('prop')])
    assert ([d.name for d in io.get_outputs('prop_physics')]
            == [d.name for d in io.get_outputs('prop')])
    assert io.declared_outputs('prop_physics') == io.declared_outputs('prop')
    for name in ('OnRest', 'OnCarried', 'OnDropped', 'OnExplode'):
        assert name.lower() in io.declared_outputs('prop_physics')


@pytest.mark.qt
def test_the_io_type_of_a_prop_physics_is_prop_everywhere_it_is_asked(io):
    body = prop_physics(pos=[0, 0, 0])
    assert io.get_entity_type_for_io(body) == 'prop'


@pytest.mark.qt
def test_inputs_reach_a_prop_physics_through_the_props_handlers():
    pytest.importorskip("PyQt5")
    from editor.editor_state import EditorState
    from editor.io_system import OutputConnection, add_connection
    from editor.things import LogicRelay
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState
    from tests.helpers.worlds import make_thing

    state = EditorState()
    relay = make_thing(LogicRelay, 'relay')
    body = make_thing(prop_physics, 'crate', (0, 0, 0))
    plain = make_thing(Prop, 'sign', (100, 0, 0), render_mode='model',
                       model_path=Prop.DEFAULT_MODEL_PATH)
    state.things = [relay, body, plain]
    logic = LogicThread(ThreadedGameState(), state)
    try:
        logic.world_runtime.build_entity_caches()
        manager = logic.io_manager
        for target in ('crate', 'sign'):
            add_connection(relay, OutputConnection(
                output_name='OnTrigger', target_name=target, input_name='Hide'))
        manager.fire_output(relay, 'OnTrigger')
        manager.update(0.0)
        assert body.properties.get('hidden') is True     # Prop's own Hide handler
        assert plain.properties.get('hidden') is True
        # And every Prop input has its handler for a prop_physics too.
        handlers = manager._input_handlers
        from editor.io_system import get_inputs
        for definition in get_inputs('prop'):
            key = (manager._get_entity_type(body), definition.name.lower())
            assert key[0] == 'prop'
            assert key in handlers or ('prop', definition.name.lower()) in handlers \
                or definition.name.lower() in {'hide', 'show', 'togglevisibility'}
    finally:
        logic.stop()


@pytest.mark.qt
def test_connections_to_and_from_a_prop_physics_validate_as_a_props_do(io):
    from editor.io_system import OutputConnection, validate_connection
    from tests.helpers.worlds import make_thing
    body = make_thing(prop_physics, 'crate')
    plain = make_thing(Prop, 'sign')
    for source, target in ((body, plain), (plain, body), (body, body)):
        good = OutputConnection(output_name='OnRest', target_name='x', input_name='Wake')
        bad = OutputConnection(output_name='OnRest', target_name='x', input_name='Fly')
        assert not validate_connection(good, source, target)
        assert validate_connection(bad, source, target)


def test_plugin_fields_for_props_are_on_prop_physics_too():
    from plugins.manager import PluginManager
    assert PluginManager._field_type('prop_physics') == 'prop'
    assert PluginManager._field_type('prop_physics') == 'prop'
    assert PluginManager._field_type('monster') == 'monster'


def test_a_migrated_spawner_spawns_what_it_spawned_before():
    """A spawner of a Prop that carries, collects or explodes made a Prop the
    loader read as a prop_physics; migrated, it makes a prop_physics, so its
    spawn_properties are written down first: the pickup that kept still and
    collided with nothing still does, and a solid one still falls."""
    tool = _migration_tool()
    for extra in ({'collect_enabled': True},
                  {'collect_enabled': True, 'no_collision': True},
                  {'carry_enabled': True, 'no_collision': False},
                  {'explosive': True, 'physics_enabled': True, 'gravity': True}):
        before = Prop(pos=[0, 0, 0], properties=dict(extra))
        record = {'type': 'LogicSpawner', 'pos': [0, 0, 0], 'properties': {
            'spawn_type': 'Prop', 'spawn_properties': dict(extra)}}
        assert tool.migrate_record(record), extra
        assert record['properties']['spawn_type'] == 'prop_physics'
        after = prop_physics(pos=[0, 0, 0],
                             properties=dict(record['properties']['spawn_properties']))
        for key in ('no_collision', 'gravity', 'physics_enabled', 'collision_shape'):
            assert after.properties[key] == before.properties[key], (extra, key)
        assert not tool.migrate_record(record)                  # only once


def test_scaling_a_prop_physics_scales_its_mass_with_its_volume():
    from engine.prop_entity import rescale_mass, scaled_mass
    body = prop_physics(pos=[0, 0, 0], properties={'mass': 40.0, 'scale': [1.0, 1.0, 1.0]})
    body.properties['scale'] = [2.0, 2.0, 2.0]
    assert rescale_mass(body, [1.0, 1.0, 1.0])
    assert body.properties['mass'] == pytest.approx(320.0)       # twice the size, 8x
    body.properties['scale'] = [2.0, 1.0, 2.0]                   # one axis halved
    assert rescale_mass(body, [2.0, 2.0, 2.0])
    assert body.properties['mass'] == pytest.approx(160.0)
    assert scaled_mass(60.0, 1.0, [0.5, 0.5, 0.5]) == pytest.approx(7.5)
    assert scaled_mass(60.0, [1, 1, 1], None) == 60.0              # not a scale: as it was


def test_scaling_a_plain_prop_leaves_its_mass_alone():
    from engine.prop_entity import rescale_mass
    scenery = Prop(pos=[0, 0, 0], properties={'mass': 2.0, 'scale': [2.0, 2.0, 2.0]})
    assert not rescale_mass(scenery, [1.0, 1.0, 1.0])
    assert 'mass' not in scenery.properties              # scenery has none


def test_only_a_prop_physics_has_a_mass():
    """A plain Prop has collision and no physics, so no mass: one loaded from
    a map saved with a mass loses it, and turning physics off drops it."""
    assert prop_physics(pos=[0, 0, 0]).properties['mass'] == 20.0     # kg
    assert 'mass' not in Prop(pos=[0, 0, 0]).properties
    old = Prop(pos=[0, 0, 0], properties={'type': 'prop', 'mass': 3.0})
    assert type(old) is Prop and 'mass' not in old.properties
    body = prop_physics(pos=[0, 0, 0], properties={'mass': 4.0})
    set_physics(body, False)
    assert 'mass' not in body.properties
    set_physics(body, True)
    assert body.properties['mass'] == 20.0


def test_convert_prop_makes_a_ball_a_rolling_body_and_back_to_scenery():
    """The editor's Convert To: a Ball made a prop_physics rolls and bounces
    as its preset says; made a Prop again it has none of it, so its record
    loads back as a Prop."""
    from engine.prop_entity import BALL_MODEL_PATH, convert_prop, is_physics_setting
    ball = Prop.for_model(BALL_MODEL_PATH, pos=[0, 0, 0])
    assert type(ball) is Prop and 'rolls' not in ball.properties
    assert not convert_prop(ball, False)                  # already a Prop
    assert convert_prop(ball, True) and type(ball) is prop_physics
    assert ball.properties['rolls'] is True and ball.properties['bounciness'] == 0.5
    assert ball.properties['carry_enabled'] is True
    assert not convert_prop(ball, True)                   # already one
    assert convert_prop(ball, False) and type(ball) is Prop
    assert not [k for k in ball.properties if is_physics_setting(k)]
    again = Prop(pos=[0, 0, 0], properties=json.loads(json.dumps(ball.properties)))
    assert type(again) is Prop
    assert not convert_prop(object(), True)
