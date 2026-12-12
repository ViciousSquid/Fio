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
from engine.physics import soma as soma_module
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


def _ball(pos, r=25.0, **props):
    from engine.prop_entity import BALL_MODEL_PATH, prop_physics
    ball = prop_physics.for_model(BALL_MODEL_PATH, pos=list(pos), properties=props or None)
    return {'pos': [pos[0], pos[1] + r, pos[2]], 'size': [2.0 * r] * 3,
            '_physics_body': True, '_physics_entity': ball, '_collision_mode': 'aabb'}


WORLDS = {
    'resting': [_body((0.0, 0.0, 0.0))],
    'sliding': [_body((0.0, 0.0, 0.0), friction=0.3)],
    'stack': [_body((0.0, 40.0 * k, 0.0)) for k in range(4)],
    'pile': [_body((15.0 * (k % 3), 45.0 * (k // 3), 10.0 * k)) for k in range(6)],
    'rolling': [_body((0.0, 0.0, 0.0), rolls=True, bounciness=0.5)],
    'barrel': [_body((0.0, 0.0, 0.0), (45.0, 65.0, 45.0), topples=True,
                     model_path='assets/models/Oil_Drum.obj', render_mode='model')],
    # Balls met head-on, off-centre and set on one another, among boxes.
    'balls': [_ball((0.0, 0.0, 0.0)), _ball((60.0, 0.0, 20.0)), _ball((0.0, 50.0, 0.0)),
              _ball((-70.0, 0.0, 0.0), 15.0), _body((40.0, 0.0, -60.0))],
}

KICKS = {'sliding': [300.0, 0.0, 0.0], 'rolling': [250.0, 0.0, 120.0],
         'pile': [0.0, -200.0, 0.0], 'balls': [180.0, 0.0, -90.0]}


def _running(name):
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
    return world


@pytest.mark.parametrize('name', sorted(WORLDS))
def test_the_separation_loop_and_numpy_move_bodies_the_same(name, monkeypatch):
    world = _running(name)
    separate, compared = rigid._separate, []

    def both(bodies, rotation, body, other, point, normal, depth, along=None):
        twin = copy.deepcopy(bodies)
        monkeypatch.setattr(rigid, 'SEPARATE_VECTOR_FROM', 0)
        vector = separate(twin, rotation, body, other, point, normal, depth, along)
        monkeypatch.setattr(rigid, 'SEPARATE_VECTOR_FROM', 1 << 30)
        loop = separate(bodies, rotation, body, other, point, normal, depth, along)
        np.testing.assert_allclose(loop, vector, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.position, twin.position, rtol=1e-12, atol=1e-9)
        np.testing.assert_allclose(bodies.orientation, twin.orientation, rtol=1e-9, atol=1e-12)
        compared.append(len(body))
        return loop

    monkeypatch.setattr(rigid, '_separate', both)
    for _ in range(90):
        world.step(TICK)
    assert compared and max(compared) > 0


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

    def both(bodies, rotation, body, other, point, normal, along=None):
        twin = copy.deepcopy(bodies)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 0)
        vector = solve(twin, rotation, body, other, point, normal, along)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 1 << 30)
        loop = solve(bodies, rotation, body, other, point, normal, along)
        np.testing.assert_allclose(loop, vector, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.velocity, twin.velocity, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.spin, twin.spin, rtol=1e-9, atol=1e-9)
        compared.append(len(body))
        return loop

    monkeypatch.setattr(rigid, '_solve', both)
    for _ in range(90):
        world.step(TICK)
    assert compared and max(compared) > 0


def _random_turns(rng, count):
    q = rng.normal(size=(count, 4))
    return q / np.linalg.norm(q, axis=1, keepdims=True)


@pytest.mark.parametrize('seed', range(6))
def test_the_world_edges_loop_and_numpy_find_the_same_edges(seed, monkeypatch):
    rng = np.random.default_rng(seed)
    boxes = [_floor()]
    for _ in range(40):
        size = rng.uniform(10.0, 120.0, 3)
        boxes.append({'pos': list(rng.uniform(-300.0, 300.0, 3) * [1.0, 0.3, 1.0] + [0, 60, 0]),
                      'size': list(size), 'is_trigger': False})
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(boxes)
    count = 120
    kind = rng.integers(0, 3, count)
    half = rng.uniform(5.0, 50.0, (count, 3))
    half[kind == rigid.CYLINDER, 2] = half[kind == rigid.CYLINDER, 0]
    x = rng.uniform(-320.0, 320.0, (count, 3)) * [1.0, 0.3, 1.0] + [0, 60, 0]
    rotation = rigid.qmat(_random_turns(rng, count))
    met = 0
    for k in range(count):
        one = np.array([k])
        monkeypatch.setattr(rigid, 'EDGES_VECTOR_FROM', 0)
        vector = rigid._world_edges(grid, kind, half, x, rotation, one)
        monkeypatch.setattr(rigid, 'EDGES_VECTOR_FROM', 1 << 30)
        loop = rigid._world_edges(grid, kind, half, x, rotation, one)
        assert (vector is None) == (loop is None)
        if vector is None:
            continue
        met += 1
        np.testing.assert_array_equal(loop[0], vector[0])
        for got, want in zip(loop[1:], vector[1:]):
            np.testing.assert_allclose(got, want, rtol=1e-9, atol=1e-9)
    assert met > 5


@pytest.mark.parametrize('seed', range(6))
def test_the_world_contacts_loop_and_numpy_meet_the_same_faces(seed, monkeypatch):
    rng = np.random.default_rng(seed)
    boxes = [_floor()]
    for _ in range(30):
        boxes.append({'pos': list(rng.uniform(-150.0, 150.0, 3) * [1.0, 0.3, 1.0] + [0, 50, 0]),
                      'size': list(rng.uniform(10.0, 120.0, 3)), 'is_trigger': False})
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(boxes)
    met = 0
    for _ in range(200):
        count = int(rng.integers(1, 12))
        centre = rng.uniform(-160.0, 160.0, 3) * [1.0, 0.3, 1.0] + [0, 40, 0]
        points = centre + rng.uniform(-30.0, 30.0, (count, 3))
        before = points + rng.normal(0.0, 4.0, (count, 3))
        centres = np.tile(centre, (count, 1))
        for sides, middle in ((True, centres), (False, None)):
            monkeypatch.setattr(rigid, 'WORLD_VECTOR_FROM', 0)
            vector = rigid.world_contacts(grid, points, before, sides=sides, centres=middle)
            monkeypatch.setattr(rigid, 'WORLD_VECTOR_FROM', 1 << 30)
            loop = rigid.world_contacts(grid, points, before, sides=sides, centres=middle)
            np.testing.assert_array_equal(loop[0], vector[0])
            np.testing.assert_array_equal(loop[1], vector[1])
            if sides:
                for got, want in zip(loop[2], vector[2]):
                    np.testing.assert_array_equal(got, want)
            met += int((vector[0] > 0.0).sum())
    assert met > 100


def test_the_quaternion_loops_and_numpy_turn_bodies_the_same(monkeypatch):
    rng = np.random.default_rng(3)
    for count in range(1, 12):
        q = _random_turns(rng, count)
        spin = rng.normal(0.0, 5.0, (count, 3))
        spin[rng.random(count) < 0.3] = 0.0                  # some still
        answers = {}
        for name, crossover in (('vector', 0), ('loop', 1 << 30)):
            monkeypatch.setattr(rigid, 'QUAT_VECTOR_FROM', crossover)
            answers[name] = (rigid.qmat(q), rigid.turn(q, spin, 1.0 / 30.0),
                             rigid.turn(q, np.zeros_like(spin), 1.0 / 30.0))
        for got, want in zip(answers['loop'], answers['vector']):
            np.testing.assert_allclose(got, want, rtol=1e-12, atol=1e-14)


@pytest.mark.parametrize('seed', range(4))
def test_the_grid_finds_the_same_pairs_for_a_few_boxes_as_for_many(seed, monkeypatch):
    from engine.spatial_grid import _CellRows
    rng = np.random.default_rng(seed)
    boxes = [_floor()]
    for _ in range(300):
        boxes.append({'pos': list(rng.uniform(-1500.0, 1500.0, 3) * [1.0, 0.1, 1.0]),
                      'size': list(rng.uniform(10.0, 700.0, 3)), 'is_trigger': False})
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(boxes)
    for _ in range(300):
        count = int(rng.integers(1, 20))
        lo = rng.uniform(-1800.0, 1800.0, (count, 3))
        hi = lo + rng.uniform(0.0, 900.0, (count, 3)) * (rng.random((count, 1)) < 0.5)
        if rng.random() < 0.05:
            hi[0] += 20000.0                                  # too wide to walk
        answers = []
        for crossover in (0, 1 << 30):
            monkeypatch.setattr(SpatialGrid, 'BOX_PAIRS_VECTOR_FROM', crossover)
            monkeypatch.setattr(_CellRows, 'PAIRS_VECTOR_FROM', crossover)
            answers.append(grid.box_pairs(lo, hi)[:2])
        (q0, r0), (q1, r1) = answers
        np.testing.assert_array_equal(q1, q0)
        np.testing.assert_array_equal(r1, r0)
        assert q1.dtype == q0.dtype == np.int64 and r1.dtype == r0.dtype


@pytest.mark.parametrize('seed', range(6))
def test_the_sweep_loop_and_numpy_take_points_back_the_same(seed, monkeypatch):
    rng = np.random.default_rng(seed)
    boxes = [_floor()]
    for _ in range(40):
        size = rng.uniform(2.0, 80.0, 3)               # thin walls among them
        boxes.append({'pos': list(rng.uniform(-200.0, 200.0, 3) * [1.0, 0.3, 1.0] + [0, 40, 0]),
                      'size': list(size), 'is_trigger': False})
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(boxes)
    took = 0
    for _ in range(300):
        count = int(rng.integers(1, 12))
        before = rng.uniform(-220.0, 220.0, (count, 3)) * [1.0, 0.3, 1.0] + [0, 40, 0]
        points = before + rng.normal(0.0, 60.0, (count, 3))
        level = rng.random(count) < 0.2                   # some moves level
        points[level, 1] = before[level, 1]
        answers = []
        for crossover in (0, 1 << 30):
            monkeypatch.setattr(rigid, 'SWEEP_VECTOR_FROM', crossover)
            answers.append(rigid.sweep(grid, points, before))
        np.testing.assert_allclose(answers[1], answers[0], rtol=1e-12, atol=1e-12)
        took += int((answers[0] < 1.0).sum())
    assert took > 20


@pytest.mark.parametrize('name', sorted(WORLDS))
def test_the_sync_loop_and_numpy_place_bodies_the_same(name, monkeypatch):
    world = _running(name)
    for _ in range(8):
        world.step(world.FIXED_DT)
    rows = world._rows
    count = len(rows.position)
    rng = np.random.default_rng(len(name))
    rows.orientation[:] = _random_turns(rng, count)
    if count > 1:                                       # looking straight up
        rows.orientation[0] = (np.sqrt(0.5), np.sqrt(0.5), 0.0, 0.0)
    index = np.arange(count)
    placed = {}
    for label, crossover in (('vector', 0), ('loop', 1 << 30)):
        monkeypatch.setattr(soma_module, 'SYNC_VECTOR_FROM', crossover)
        for entity in world._entities:
            entity.properties['rotation'] = [999.0, 999.0, 999.0]
        world._sync(index)
        placed[label] = (np.array([list(e.pos) for e in world._entities]),
                         np.array([e.properties['rotation'] for e in world._entities]),
                         world._origin[index].copy())
    for got, want in zip(placed['loop'], placed['vector']):
        np.testing.assert_allclose(got, want, rtol=1e-9, atol=1e-9)


@pytest.mark.parametrize('seed', range(6))
def test_the_overlap_box_loop_and_numpy_meet_the_same(seed, monkeypatch):
    rng = np.random.default_rng(seed)
    count = 11
    kind = rng.choice([rigid.BOX, rigid.CYLINDER, rigid.SPHERE], count)
    half = rng.uniform(5.0, 60.0, (count, 3))
    position = rng.uniform(-80.0, 80.0, (count, 3))
    rotation = rigid.qmat(_random_turns(rng, count))
    rotation[:3] = np.eye(3)                    # square to the player's box: ties
    position[3] = 0.0                           # one at the box's very centre
    centre, box_half = np.zeros(3), np.array([16.0, 36.0, 16.0])
    answers = []
    for crossover in (0, 1 << 30):
        monkeypatch.setattr(rigid, 'OVERLAP_VECTOR_FROM', crossover)
        answers.append(rigid.overlap_box(kind, half, position, rotation, centre, box_half))
    np.testing.assert_allclose(answers[1][0], answers[0][0], rtol=1e-9, atol=1e-12)
    np.testing.assert_allclose(answers[1][1], answers[0][1], rtol=1e-9, atol=1e-6)
    assert (answers[0][1] > 0.0).any() and (answers[0][1] <= 0.0).any()


@pytest.mark.parametrize('name', sorted(WORLDS))
def test_the_player_overlap_loop_and_numpy_meet_the_same(name, monkeypatch):
    world = _running(name)
    for _ in range(8):
        world.step(world.FIXED_DT)
    rng = np.random.default_rng(len(name))
    found = np.arange(len(world._rows.position))
    extent = np.array([16.0, 36.0, 16.0])
    for _ in range(20):
        centre = world._rows.position[rng.integers(len(found))] + rng.uniform(-60, 60, 3)
        for pad in (0.0, (4.0, -1.0, 4.0)):
            answers = []
            for crossover in (0, 1 << 30):
                monkeypatch.setattr(soma_module, 'PLAYER_VECTOR_FROM', crossover)
                monkeypatch.setattr(rigid, 'OVERLAP_VECTOR_FROM', crossover)
                answers.append(world._overlap_player(found, centre, extent, pad))
            np.testing.assert_allclose(answers[1][0], answers[0][0], rtol=1e-9, atol=1e-12)
            np.testing.assert_allclose(answers[1][1], answers[0][1], rtol=1e-9, atol=1e-6)
