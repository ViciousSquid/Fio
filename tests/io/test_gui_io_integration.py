"""GUIs on the I/O system as everything else is (engine.gui_surface,
engine.gui_bindings, editor.io_system).

* A GUI's presses reach any entity through ordinary connections, and a
  connection's parameter can carry the pressed row's text (``{value}``).
* I/O drives a GUI: PressElement, list rows, toggles.
* A LogicSpawner can be set up from a GUI: what it spawns, how many.
* A GUI reads any entity and the player, not only LogicState stores, and a
  plugin can add what it reads.
"""

import pytest

pytest.importorskip("PyQt5", reason="editor.things needs PyQt5")

from editor import io_system as io                          # noqa: E402
from editor.io_handlers import register_all_input_handlers  # noqa: E402
from editor.io_system import IOManager, OutputConnection    # noqa: E402
from editor.things import LogicSpawner, LogicState, Portal  # noqa: E402
from engine import gui_bindings                             # noqa: E402
from engine import gui_surface as gs                        # noqa: E402
from tests.helpers.worlds import box_brush, make_thing      # noqa: E402

pytestmark = pytest.mark.qt


class _Bench:
    """A real I/O manager and handlers over a few entities; ``logic`` is the
    bench itself, as the handlers need little of the engine."""

    def __init__(self, *entities):
        self.manager = IOManager()
        self.manager.set_logic_thread(self)
        self.io_manager = self.manager
        self.entities = list(entities)
        self.brushes = [e for e in entities if isinstance(e, dict)]
        self.things = [e for e in entities if not isinstance(e, dict)]
        self.editor_state = self
        self.gate_inputs = {}
        self.timer_states = {}
        self.manager.set_entity_finder(self.find)
        self.manager.set_entity_finder_by_id(lambda _id: None)
        register_all_input_handlers(self.manager)
        self.fired = []
        real = self.manager.fire_output

        def recording(entity, output, value=None, activator_entity=None):
            self.fired.append((output, value))
            return real(entity, output, value=value, activator_entity=activator_entity)

        self.manager.fire_output = recording

    def find(self, name):
        for entity in self.entities:
            props = entity if isinstance(entity, dict) else entity.properties
            if props.get('name') == name:
                return entity
        return None

    def wire(self, source, output, target, input_name, parameter=''):
        io.add_connection(source, OutputConnection(
            output_name=output, target_name=target, input_name=input_name,
            parameter=parameter))

    def send(self, target, input_name, parameter=''):
        self.manager._execute_input(target, input_name, parameter, 'test')


def _panel(*elements, name='Panel'):
    brush = box_brush(name, pos=(0, 0, 0), size=(8, 48, 64), id=name.lower())
    brush.setdefault('textures', {})['east'] = gs.GUI_TEXTURE
    layout = gs.new_layout([256, 256])
    layout['elements'].extend(elements)
    gs.set_layout(brush, 'east', layout)
    return brush, layout


@pytest.fixture(autouse=True)
def _clean():
    saved = dict(LogicState._persistent_registry)
    LogicState._persistent_registry.clear()
    yield
    LogicState._persistent_registry.clear()
    LogicState._persistent_registry.update(saved)
    gui_bindings.unbind_world()


# -- presses reach anything ------------------------------------------------------

def test_a_press_from_io_opens_a_portal_and_spawns(monkeypatch):
    panel, _layout = _panel(gs.new_element('button', 'Go', [0, 0, 64, 64]))
    a = make_thing(Portal, 'A', (0, 0, 0), portal_target='B', active=False)
    b = make_thing(Portal, 'B', (500, 0, 0), portal_target='A', active=False)
    spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), spawn_type='Prop')
    bench = _Bench(panel, a, b, spawner)
    spawned = []
    bench.session_runtime = type('S', (), {'add_session_thing': spawned.append})()
    bench.world_runtime = type('W', (), {'find_path_node_by_name': lambda self, n: None})()
    bench.wire(panel, 'OnGo', 'A', 'Enable')
    bench.wire(panel, 'OnGo', 'Spawner', 'Spawn')
    bench.send('Panel', 'PressElement', 'Go')
    assert ('OnGo', None) in bench.fired and ('OnGuiPress', 'Go') in bench.fired
    assert a.is_active()
    assert len(spawned) == 1


def test_a_list_row_reaches_a_store_through_value_in_the_parameter():
    rows = gs.new_element('list', 'Floors', [0, 0, 128, 128], items=['Lobby', 'Roof'])
    panel, layout = _panel(rows)
    store = LogicState(pos=[0, 0, 0], properties={'name': 'lift', 'store_name': 'lift'})
    bench = _Bench(panel, store)
    bench.wire(panel, 'OnFloorsSelect', 'lift', 'SetValue', 'chosen={value}')
    bench.send('Panel', 'PressElement', 'Floors,Roof')
    assert store.get_value('chosen') == 'Roof'
    assert layout['elements'][0]['selected'] == 1


def test_a_blank_parameter_still_takes_the_value_whole():
    rows = gs.new_element('list', 'Types', [0, 0, 128, 128], items=['Monster', 'Prop'])
    panel, _layout = _panel(rows)
    spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), spawn_type='Monster')
    bench = _Bench(panel, spawner)
    bench.wire(panel, 'OnTypesSelect', 'Spawner', 'SetSpawnType')
    bench.send('Panel', 'PressElement', 'Types,1')
    assert spawner.properties['spawn_type'] == 'Prop'


def test_a_greyed_out_button_pressed_from_io_fires_nothing():
    panel, _layout = _panel(gs.new_element('button', 'Go', [0, 0, 64, 64], enabled=False))
    bench = _Bench(panel)
    bench.send('Panel', 'PressElement', 'Go')
    assert bench.fired == []


# -- io drives the gui ---------------------------------------------------------------

def test_list_rows_toggles_and_the_whole_gui_from_io():
    rows = gs.new_element('list', 'Log', [0, 0, 128, 128], items=['a'], selected=0)
    text = gs.new_element('text', 'Banner', [0, 0, 128, 32])
    panel, layout = _panel(rows, text)
    bench = _Bench(panel)
    bench.send('Panel', 'SetListItems', 'Log,one|two => Page2| three ')
    assert rows['items'] == ['one', 'two => Page2', 'three']
    assert rows['selected'] == 0
    bench.send('Panel', 'AddListItem', 'Log,four')
    assert rows['items'][-1] == 'four'
    bench.send('Panel', 'ClearList', 'Log')
    assert rows['items'] == [] and rows['selected'] == -1
    bench.send('Panel', 'ToggleElement', 'Banner')
    assert text['visible'] is False
    bench.send('Panel', 'ToggleElement', 'Banner')
    assert text['visible'] is True
    bench.send('Panel', 'ToggleGui')
    assert layout['enabled'] is False
    bench.send('Panel', 'ToggleGui')
    assert layout['enabled'] is True


def test_the_new_inputs_and_outputs_are_offered():
    panel, _layout = _panel(gs.new_element('button', 'Go', [0, 0, 64, 64]))
    inputs = io.entity_input_names(panel)
    for name in ('PressElement', 'SetListItems', 'AddListItem', 'ClearList',
                 'ToggleElement', 'ToggleGui'):
        assert name in inputs
    assert 'OnGuiPress' in io.entity_output_names(panel)


# -- logic spawner set up from a gui -----------------------------------------------

def test_spawner_inputs_set_type_count_limit_and_reset():
    spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), spawn_type='Monster')
    bench = _Bench(spawner)
    bench.send('Spawner', 'SetSpawnType', 'prop')
    assert spawner.properties['spawn_type'] == 'Prop'
    bench.send('Spawner', 'SetSpawnType', 'NoSuchThing')
    assert spawner.properties['spawn_type'] == 'Prop'
    bench.send('Spawner', 'SetSpawnCount', '3')
    bench.send('Spawner', 'SetMaxSpawn', '5')
    assert spawner.properties['spawn_count'] == 3 and spawner.properties['max_spawn'] == 5
    bench.send('Spawner', 'SetSpawnCount', 'lots')
    assert spawner.properties['spawn_count'] == 3
    spawner.properties['_spawn_count'] = 5
    bench.send('Spawner', 'ResetCount')
    assert '_spawn_count' not in spawner.properties
    bench.send('Spawner', 'Toggle')
    assert spawner.properties.get('disabled') is True
    bench.send('Spawner', 'Toggle')
    assert spawner.properties.get('disabled') is False
    names = io.get_input_names('logic_spawner')
    for name in ('SetSpawnType', 'SetSpawnCount', 'SetMaxSpawn', 'ResetCount', 'Toggle'):
        assert name in names


# -- the gui reads the world ----------------------------------------------------------

def test_a_gui_reads_entities_by_name_and_a_store_wins_over_an_entity():
    a = make_thing(Portal, 'Exit', (0, 0, 0), portal_target='B', active=False)
    spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), max_spawn=3)
    spawner.properties['_spawn_count'] = 2
    door = box_brush('door', is_door=True)
    lookup = gs.store_lookup([a, spawner], [door])
    assert lookup('Exit', 'active') is False
    assert lookup('Exit', 'target') == 'B'
    assert lookup('Spawner', 'spawned') == 2
    assert lookup('Spawner', 'remaining') == 1
    assert lookup('Spawner', 'full') is False
    assert lookup('door', 'state') == 'closed'           # outside play: as authored
    assert lookup('Spawner', '_spawn_count') is gs.MISSING
    assert lookup('Nobody', 'active') is gs.MISSING
    assert gs.format_text('{Spawner.spawned}/{Spawner.max}', lookup) == '2/3'
    assert gs.condition_holds('!Exit.active', lookup)
    # A LogicState called Exit is what {Exit.key} reads.
    LogicState._persistent_registry['Exit'] = {'active': 'yes'}
    assert gs.store_lookup([a], [])('Exit', 'active') == 'yes'


def test_an_unlimited_spawner_has_no_remaining():
    spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), max_spawn=0)
    lookup = gs.store_lookup([spawner])
    assert lookup('Spawner', 'remaining') is gs.MISSING
    assert gs.condition_holds('!Spawner.full', lookup)


def test_the_player_is_read_in_play_only():
    lookup = gs.store_lookup()
    assert lookup('player', 'health') is gs.MISSING

    class _Runtime:
        player_health, player_max_health, player_armor = 75, 100, 10
        player_dead = False
        collected_keys = {'red', 'Blue'}
        player = None

    class _Logic:
        player_runtime = _Runtime()
        world_runtime = None

    gui_bindings.bind_world(_Logic())
    lookup = gs.store_lookup()
    assert lookup('player', 'health') == 75
    assert lookup('player', 'keys') == 'Blue, red'
    assert lookup('player', 'has_blue') is True
    assert gs.condition_holds('player.health < 80', lookup)


def test_a_plugin_source_and_entity_reader():
    gui_bindings.register_source('score', lambda key: {'kills': 7}.get(key))
    reader = lambda entity, key: 'beep' if key == 'sound' else None  # noqa: E731
    gui_bindings.register_entity_reader('logic_spawner', reader)
    try:
        spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0), max_spawn=3)
        lookup = gs.store_lookup([spawner])
        assert lookup('score', 'kills') == 7
        assert lookup('score', 'deaths') is gs.MISSING
        assert lookup('Spawner', 'sound') == 'beep'
        assert lookup('Spawner', 'max') == 3                  # Fio's own, still
        assert 'score' in gui_bindings.sources()
    finally:
        gui_bindings.unregister_source('score')
        gui_bindings.unregister_entity_reader('logic_spawner')
    assert gs.store_lookup()('score', 'kills') is gs.MISSING


def test_a_plugins_gui_source_is_read_only_while_it_is_enabled():
    from plugins.api import EditorAPI, FioPlugin

    class _Manager:
        enabled = True

        def is_enabled(self, plugin):
            return self.enabled

    manager = _Manager()
    api = EditorAPI(manager, FioPlugin())
    api.register_gui_source('arena', lambda key: 3 if key == 'round' else None)
    api.register_gui_entity_reader('logic_spawner', lambda entity, key: 'X')
    try:
        spawner = make_thing(LogicSpawner, 'Spawner', (0, 0, 0))
        assert gs.store_lookup([spawner])('arena', 'round') == 3
        assert gs.store_lookup([spawner])('Spawner', 'anything') == 'X'
        manager.enabled = False
        assert gs.store_lookup([spawner])('arena', 'round') is gs.MISSING
        assert gs.store_lookup([spawner])('Spawner', 'anything') is gs.MISSING
    finally:
        gui_bindings.unregister_source('arena')
        gui_bindings.unregister_entity_reader('logic_spawner')
