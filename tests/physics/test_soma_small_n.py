"""Soma's small-N loops answer as its NumPy paths do.

Below ``rigid.SOLVE_VECTOR_FROM`` contacts the solver is a Python loop
(tests/performance/test_small_n_invariant.py: small N stays a loop). Here
every solve of some real worlds -- a box resting, one sliding, a stack, a
pile, a ball rolling, a barrel going over -- is run both ways from the same
state, and the velocities, spins and closing speeds must agree.
"""

import copy

import numpy as np
import pytest

from engine.physics import rigid
from engine.physics.soma import Soma
from engine.prop_entity import Prop
from engine.spatial_grid import SpatialGrid

TICK = 1.0 / 60.0


def _floor():
    return {'pos': [0.0, -50.0, 0.0], 'size': [4000.0, 100.0, 4000.0], 'is_trigger': False}


def _body(pos, size=(40.0, 40.0, 40.0), **props):
    settings = {'physics_enabled': True, 'no_collision': False,
                'rotation': [0.0, 0.0, 0.0]}
    settings.update(props)
    prop = Prop(pos=list(pos), properties=settings)
    return {'pos': [pos[0], pos[1] + size[1] * 0.5, pos[2]], 'size': list(size),
            '_physics_body': True, '_physics_entity': prop}


WORLDS = {
    'resting': [_body((0.0, 0.0, 0.0))],
    'sliding': [_body((0.0, 0.0, 0.0), friction=0.3)],
    'stack': [_body((0.0, 40.0 * k, 0.0)) for k in range(4)],
    'pile': [_body((15.0 * (k % 3), 45.0 * (k // 3), 10.0 * k)) for k in range(6)],
    'rolling': [_body((0.0, 0.0, 0.0), rolls=True, bounciness=0.5)],
    'barrel': [_body((0.0, 0.0, 0.0), (45.0, 65.0, 45.0), topples=True,
                     model_path='assets/models/Oil_Drum.obj', render_mode='model')],
}

KICKS = {'sliding': [300.0, 0.0, 0.0], 'rolling': [250.0, 0.0, 120.0],
         'pile': [0.0, -200.0, 0.0]}


@pytest.mark.parametrize('name', sorted(WORLDS))
def test_the_solver_loop_and_numpy_give_the_same_impulses(name, monkeypatch):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([_floor()])
    world = Soma(grid)
    brushes = copy.deepcopy(WORLDS[name])
    world.rebuild(brushes)
    world.sleep_enabled = False
    for brush in brushes:
        world.wake(brush['_physics_entity'], KICKS.get(name))
    if name == 'barrel':
        world.topple(brushes[0]['_physics_entity'], (1.0, 0.0, 0.0))

    solve, compared = rigid._solve, []

    def both(bodies, rotation, body, other, point, normal):
        twin = copy.deepcopy(bodies)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 0)
        vector = solve(twin, rotation, body, other, point, normal)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 1 << 30)
        loop = solve(bodies, rotation, body, other, point, normal)
        np.testing.assert_allclose(loop, vector, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.velocity, twin.velocity, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.spin, twin.spin, rtol=1e-9, atol=1e-9)
        compared.append(len(body))
        return loop

    monkeypatch.setattr(rigid, '_solve', both)
    for _ in range(90):
        world.step(TICK)
    assert compared and max(compared) > 0
