"""Soma is core engine code: a play session creates one directly over its
spatial grid, and it shares the game's rules with the rest of the engine.
"""
import pathlib

import pytest

from engine import physics
from engine.physics import Soma

ROOT = pathlib.Path(__file__).resolve().parents[2]


def test_the_physics_package_is_soma():
    assert physics.Soma is Soma
    assert physics.PhysicsBody.__module__ == 'engine.physics.soma'
    for gone in ('api', 'registry', 'bookkeeping'):
        assert not (ROOT / 'engine' / 'physics' / f'{gone}.py').exists()
    for gone in ('register_physics', 'select_physics', 'create_physics',
                 'unload_physics', 'Physics', 'Body', 'PHYSICS_CONTRACT_VERSION'):
        assert not hasattr(physics, gone), gone


@pytest.mark.parametrize('bounciness, mass', [
    (0.5, 20.0), (0.8, 110.0), (1.0, 200.0), (0.3, 4.0), (1.2, 60.0), (-1.0, 40.0)])
def test_soma_bounces_by_the_games_restitution(bounciness, mass):
    assert float(Soma.restitution(bounciness, mass)) == pytest.approx(
        physics.restitution(bounciness, mass), abs=1e-6)


def test_soma_uses_the_games_rules():
    assert Soma.PLAYER_MASS == physics.PLAYER_MASS == 85.0
    assert Soma.HEAVY_MASS == physics.HEAVY_MASS == 200.0
    assert Soma.STANDARD_MASS == physics.STANDARD_MASS == 20.0
    assert Soma.BOUNCE_MASS == physics.rules.BOUNCE_MASS
    assert Soma.MIN_MASS == physics.rules.MIN_MASS
    assert Soma.CRUSH_DAMAGE == physics.CRUSH_DAMAGE
    assert physics.world_gravity() == -physics.SV_GRAVITY


def test_soma_keeps_no_copy_of_the_world():
    """The spatial grid is the single source of truth: Soma names no brush
    list, cell bucket or mover table of its own."""
    source = (ROOT / 'engine' / 'physics' / 'soma.py').read_text(encoding='utf-8')
    assert 'mover_table' not in source
    assert 'engine.constants' not in source and 'from ..constants' not in source
    assert '.cells' not in source
    assert 'world_bounds' not in source


@pytest.mark.qt
def test_a_play_session_runs_soma_over_its_grid():
    pytest.importorskip("PyQt5", reason="a play session needs the real LogicThread")
    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState

    state = EditorState()
    state.brushes = [{'pos': [0.0, -50.0, 0.0], 'size': [2000.0, 100.0, 2000.0]}]
    state.things = []
    logic = LogicThread(ThreadedGameState(), state)
    try:
        logic.session_runtime.apply_play_mode(True)
        world = logic.session_runtime.physics_world
        assert type(world) is Soma
        assert world.spatial_grid is logic.session_runtime.spatial_grid
    finally:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()
