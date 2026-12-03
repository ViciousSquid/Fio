"""The Physics setting (Settings > Play Modes > Physics): Off, Soma Basic or
Soma Advanced.

Off, a play session has no physics engine at all: none is created, Soma is
not loaded -- and is unloaded if an earlier session had it -- and a
prop_physics is the scenery it otherwise is. The engine runs without one.
Soma Basic and Soma Advanced are one engine, Soma, in its two modes.
"""
import pathlib
import subprocess
import sys

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]

SESSION = '''
import sys
from editor.editor_state import EditorState
from engine.logic_thread import LogicThread
from engine.prop_entity import Prop
from engine.threaded_game_state import ThreadedGameState

state = EditorState()
state.brushes = [{'pos': [0.0, -50.0, 0.0], 'size': [2000.0, 100.0, 2000.0]}]
state.things = [Prop(pos=[0.0, 200.0, 0.0], properties={
    'physics_enabled': True, 'no_collision': False,
    'model_path': 'assets/models/Oil_Drum.obj', 'collision_shape': 'aabb'})]
logic = LogicThread(ThreadedGameState(), state)
session = logic.session_runtime
out = []
for enabled in %(sequence)r:
    session.physics_enabled = enabled
    session.apply_play_mode(True)
    for _ in range(5):
        logic._step_frame(logic.TICK_DURATION) if hasattr(logic, '_step_frame') else None
    out.append((session.physics_world is not None,
                'engine.physics.soma' in sys.modules,
                len(logic.collision_runtime._physics_body_brushes)))
    session.apply_play_mode(False)
logic.stop()
print(out)
'''


def _sessions(*sequence):
    pytest.importorskip("PyQt5", reason="a play session needs the real LogicThread")
    out = subprocess.run([sys.executable, '-c', SESSION % {'sequence': sequence}],
                         cwd=ROOT, capture_output=True, text=True,
                         env={**__import__('os').environ, 'QT_QPA_PLATFORM': 'offscreen'})
    assert out.returncode == 0, out.stderr[-2000:]
    return eval(out.stdout.strip().splitlines()[-1])


@pytest.mark.qt
def test_with_physics_off_soma_is_never_loaded():
    (has_engine, loaded, bodies), = _sessions(False)
    assert has_engine is False
    assert loaded is False                      # not even imported
    assert bodies == 0                          # a physics Prop is scenery


@pytest.mark.qt
def test_with_physics_on_a_session_runs_soma():
    (has_engine, loaded, bodies), = _sessions(True)
    assert has_engine is True and loaded is True
    assert bodies == 1


@pytest.mark.qt
def test_switching_physics_off_unloads_soma_and_on_loads_it_again():
    on, off, on_again = _sessions(True, False, True)
    assert on == (True, True, 1)
    assert off == (False, False, 0)             # unloaded, not merely unused
    assert on_again == (True, True, 1)


def test_unloading_leaves_the_boundary_and_reloads_on_demand():
    # In a process of its own: unloading swaps the class other tests hold.
    code = (
        "import sys\n"
        "from engine.physics import create_physics, unload_physics\n"
        "from engine.spatial_grid import SpatialGrid\n"
        "first = create_physics(SpatialGrid())\n"
        "assert 'engine.physics.soma' in sys.modules\n"
        "assert unload_physics() == ['engine.physics.soma']\n"
        "assert 'engine.physics.soma' not in sys.modules\n"
        "assert 'engine.physics.api' in sys.modules\n"
        "again = create_physics(SpatialGrid())\n"
        "assert type(again).__name__ == 'Soma' and type(again) is not type(first)\n"
        "print('ok')\n")
    out = subprocess.run([sys.executable, '-c', code], cwd=ROOT,
                         capture_output=True, text=True)
    assert out.returncode == 0 and out.stdout.strip() == 'ok', out.stderr[-2000:]


def test_unloading_leaves_no_soma_name_on_the_physics_package():
    """After unload_physics nothing on engine.physics still points at Soma
    (not the submodule, not a class), so no stale name pins it while another
    physics is selected. In a process of its own, as above."""
    code = (
        "import sys\n"
        "import engine.physics as boundary\n"
        "from engine.physics import create_physics, unload_physics\n"
        "from engine.spatial_grid import SpatialGrid\n"
        "create_physics(SpatialGrid())\n"
        "assert 'soma' in vars(boundary)\n"
        "unload_physics()\n"
        "left = [n for n in ('soma', 'Soma', 'PhysicsWorld', 'PhysicsBody')\n"
        "        if n in vars(boundary)]\n"
        "assert not left, left\n"
        "print('ok')\n")
    out = subprocess.run([sys.executable, '-c', code], cwd=ROOT,
                         capture_output=True, text=True)
    assert out.returncode == 0 and out.stdout.strip() == 'ok', out.stderr[-2000:]


# -- the Physics setting: Off, Soma Basic, Soma Advanced -----------------------

MODES = '''
import sys
from editor.editor_state import EditorState
from engine.logic_thread import LogicThread
from engine.prop_entity import Prop
from engine.threaded_game_state import ThreadedGameState

state = EditorState()
state.brushes = [{'pos': [0.0, -50.0, 0.0], 'size': [2000.0, 100.0, 2000.0]}]
state.things = [Prop(pos=[0.0, 200.0, 0.0], properties={
    'physics_enabled': True, 'no_collision': False,
    'model_path': 'assets/models/Oil_Drum.obj', 'collision_shape': 'aabb'})]
logic = LogicThread(ThreadedGameState(), state)
session = logic.session_runtime
out = []
for mode in %(sequence)r:
    session.physics_mode = mode
    session.apply_play_mode(True)
    world = session.physics_world
    out.append((type(world).__name__ if world is not None else None,
                getattr(world, 'mode', None),
                'engine.physics.soma' in sys.modules,
                len(logic.collision_runtime._physics_body_brushes)))
    session.apply_play_mode(False)
logic.stop()
print(out)
'''


def _modes(*sequence):
    pytest.importorskip("PyQt5", reason="a play session needs the real LogicThread")
    out = subprocess.run([sys.executable, '-c', MODES % {'sequence': sequence}],
                         cwd=ROOT, capture_output=True, text=True,
                         env={**__import__('os').environ, 'QT_QPA_PLATFORM': 'offscreen'})
    assert out.returncode == 0, out.stderr[-2000:]
    return eval(out.stdout.strip().splitlines()[-1])


@pytest.mark.qt
def test_the_physics_setting_runs_soma_in_its_mode_or_no_physics_at_all():
    """Soma Basic and Soma Advanced are one engine, Soma, in two modes."""
    basic, advanced, off, advanced_again = _modes('basic', 'advanced', 'off', 'advanced')
    assert basic == ('Soma', 'basic', True, 1)
    assert advanced == ('Soma', 'advanced', True, 1)
    assert off == (None, None, False, 0)        # nothing loaded, nothing simulated
    assert advanced_again == ('Soma', 'advanced', True, 1)


def _config(**settings):
    import configparser
    config = configparser.ConfigParser()
    config['Settings'] = {k: str(v) for k, v in settings.items()}
    return config


def test_the_physics_setting_is_read_from_the_dropdown_or_the_old_switch():
    from engine.physics import DEFAULT_PHYSICS_MODE, physics_mode_from
    assert physics_mode_from(_config(physics_mode='basic')) == 'basic'
    assert physics_mode_from(_config(physics_mode='Soma Advanced')) == 'advanced'
    assert physics_mode_from(_config(physics_mode='off', physics=True)) == 'off'
    # The old switch turned off by something that knows only it: off.
    assert physics_mode_from(_config(physics_mode='advanced', physics=False)) == 'off'
    # A settings file from before the dropdown: on is Soma Advanced.
    assert physics_mode_from(_config(physics=True)) == 'advanced'
    assert physics_mode_from(_config(physics=False)) == 'off'
    assert physics_mode_from(_config()) == DEFAULT_PHYSICS_MODE == 'advanced'
    assert physics_mode_from(_config(physics_mode='nonsense')) == 'advanced'


def test_low_power_hardware_defaults_to_soma_basic():
    from engine.physics import physics_mode_from
    assert physics_mode_from(_config(), low_power=True) == 'basic'
    assert physics_mode_from(_config(physics=True), low_power=True) == 'basic'
    # What the user chose stands.
    assert physics_mode_from(_config(physics_mode='advanced'), low_power=True) == 'advanced'


def test_the_mode_crosses_the_contract_only_where_a_physics_has_modes():
    from engine.physics import NO_PHYSICS, apply_physics_mode
    from engine.physics.soma import Soma
    from engine.spatial_grid import SpatialGrid
    soma = Soma(SpatialGrid())
    assert soma.mode == 'basic'
    assert apply_physics_mode(soma, 'advanced') and soma.mode == 'advanced'
    assert apply_physics_mode(soma, 'basic') and soma.mode == 'basic'

    class Plain:                                # a physics without modes
        pass
    plain = Plain()
    assert apply_physics_mode(plain, 'advanced') is False
    assert not hasattr(plain, 'mode')
    assert apply_physics_mode(NO_PHYSICS, 'advanced') is False


def test_the_old_switch_on_a_session_keeps_the_engine_chosen():
    pytest.importorskip("PyQt5")
    from engine.logic_session import LogicSession
    session = LogicSession(logic=None)
    assert session.physics_mode == 'advanced' and session.physics_enabled
    session.physics_mode = 'basic'
    session.physics_enabled = True                  # still Soma Basic
    assert session.physics_mode == 'basic'
    session.physics_enabled = False
    assert session.physics_mode == 'off' and not session.physics_enabled
    session.physics_enabled = True                  # back on: the default
    assert session.physics_mode == 'advanced'


@pytest.mark.qt
def test_the_settings_window_offers_off_soma_basic_and_soma_advanced(qt_app):
    import configparser
    from editor.SettingsWindow import SettingsWindow
    config = configparser.ConfigParser()
    config.read_string('[Settings]\nphysics = False\n')
    window = SettingsWindow(config)
    combo = window.physics_combo
    assert [combo.itemText(i) for i in range(combo.count())] == [
        'Off', 'Soma Basic', 'Soma Advanced']
    assert combo.currentData() == 'off'             # the old switch, read
    combo.setCurrentIndex(combo.findData('basic'))
    window._save_settings()
    assert config.get('Settings', 'physics_mode') == 'basic'
    assert config.getboolean('Settings', 'physics') is True
