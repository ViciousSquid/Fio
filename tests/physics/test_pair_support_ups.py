"""Two bodies under different gravity: which rests on which is read along
each one's own up, whichever of the two was registered first -- and the
solver's and separation's small-N loops agree with NumPy on it. Also the
lone-probe sweep (``seam=0``) answers the same both ways."""
import copy

import numpy as np
import pytest

from engine.physics import rigid
from engine.spatial_grid import SpatialGrid
from tests.physics.test_gravity_volume_bodies import (
    HALF, INNER, _crate, _row, _run, _volume, _world)


def _against_the_wall(east_first):
    """An east-pulled crate pressed against a zero-g crate that lies against
    the east wall: the zero-g one holds it up."""
    east = _volume('east', pos=(-20, 400, 0), size=(760, 800, 800))
    zero = _volume('east', strength=0.0, pos=(380, 400, 0), size=(40, 800, 800))
    world, field, grid = _world(east, zero)
    pulled, brush_a = _crate((338.0, 300.0, 0.0))
    floating, brush_b = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush_a, brush_b] if east_first else [brush_b, brush_a])
    world.wake(pulled, [200.0, 0.0, 0.0])
    world.wake(floating)
    return world, field, grid, pulled, floating


def _track(east_first, ticks=90):
    world, field, grid, pulled, floating = _against_the_wall(east_first)
    out = []
    for _ in range(ticks):
        _run(world, field, grid, 1)
        out.append(np.concatenate((world._rows.position[_row(world, pulled)],
                                   world._rows.position[_row(world, floating)])))
    return np.array(out)


def test_a_zero_g_crate_holds_up_an_east_pulled_one_in_either_registration_order():
    first, second = _track(True), _track(False)
    np.testing.assert_allclose(second, first, atol=1e-6)
    # The zero-g crate is held against the wall, not driven into it.
    assert first[-1, 3] == pytest.approx(INNER - HALF, abs=0.5)
    assert first[-1, 0] == pytest.approx(INNER - 3 * HALF, abs=0.5)


def test_the_stack_scale_follows_the_supported_bodys_own_up():
    # The normal points into a (the zero-g crate, east of b); b is pulled
    # east, so b rests on a: a is the lower and counts heavier.
    normal = np.array([[1.0, 0.0, 0.0]])
    has_b = np.array([True])
    up_a, up_b = np.zeros(3), np.array([-1.0, 0.0, 0.0])
    along = np.array([[normal[0] @ up_a, normal[0] @ up_b]])
    scale_a, scale_b = rigid._stacked(normal, has_b, along=along)
    assert scale_a[0] == rigid.STACK_SCALE and scale_b[0] == 1.0
    # One up for both (one column) reads as before.
    one = rigid._stacked(normal, has_b, along=along[:, 0])
    assert one[0][0] == 1.0 and one[1][0] == 1.0


@pytest.mark.parametrize('east_first', [True, False])
def test_the_solver_and_separation_loops_agree_with_numpy_on_each_bodys_up(
        east_first, monkeypatch):
    world, field, grid, pulled, floating = _against_the_wall(east_first)
    solve, separate, seen = rigid._solve, rigid._separate, []

    def solve_both(bodies, rotation, body, other, point, normal, along=None):
        twin = copy.deepcopy(bodies)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 0)
        vector = solve(twin, rotation, body, other, point, normal, along)
        monkeypatch.setattr(rigid, 'SOLVE_VECTOR_FROM', 1 << 30)
        loop = solve(bodies, rotation, body, other, point, normal, along)
        np.testing.assert_allclose(loop, vector, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.velocity, twin.velocity, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.spin, twin.spin, rtol=1e-9, atol=1e-9)
        if along is not None and (other >= 0).any():
            seen.append('solve')
        return loop

    def separate_both(bodies, rotation, body, other, point, normal, depth, along=None):
        twin = copy.deepcopy(bodies)
        monkeypatch.setattr(rigid, 'SEPARATE_VECTOR_FROM', 0)
        vector = separate(twin, rotation, body, other, point, normal, depth, along)
        monkeypatch.setattr(rigid, 'SEPARATE_VECTOR_FROM', 1 << 30)
        loop = separate(bodies, rotation, body, other, point, normal, depth, along)
        np.testing.assert_allclose(loop, vector, rtol=1e-9, atol=1e-9)
        np.testing.assert_allclose(bodies.position, twin.position, rtol=1e-12, atol=1e-9)
        np.testing.assert_allclose(bodies.orientation, twin.orientation, rtol=1e-9, atol=1e-12)
        if along is not None and (other >= 0).any():
            seen.append('separate')
        return loop

    monkeypatch.setattr(rigid, '_solve', solve_both)
    monkeypatch.setattr(rigid, '_separate', separate_both)
    _run(world, field, grid, 60)
    assert 'solve' in seen and 'separate' in seen


@pytest.mark.parametrize('seed', range(4))
def test_the_probe_sweep_loop_and_numpy_take_points_back_the_same(seed, monkeypatch):
    rng = np.random.default_rng(seed)
    boxes = [{'pos': [0.0, -50.0, 0.0], 'size': [4000.0, 100.0, 4000.0], 'is_trigger': False}]
    for _ in range(40):
        boxes.append({'pos': list(rng.uniform(-200.0, 200.0, 3) * [1.0, 0.3, 1.0] + [0, 40, 0]),
                      'size': list(rng.uniform(2.0, 80.0, 3)), 'is_trigger': False})
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(boxes)
    took = 0
    for _ in range(200):
        count = int(rng.integers(1, 12))
        before = rng.uniform(-220.0, 220.0, (count, 3)) * [1.0, 0.3, 1.0] + [0, 40, 0]
        points = before + rng.normal(0.0, 8.0, (count, 3))
        answers = []
        for crossover in (0, 1 << 30):
            monkeypatch.setattr(rigid, 'SWEEP_VECTOR_FROM', crossover)
            answers.append(rigid.sweep(grid, points, before, seam=0.0))
        np.testing.assert_allclose(answers[1], answers[0], rtol=1e-12, atol=1e-12)
        took += int((answers[0] < 1.0).sum())
    assert took > 20


def test_a_probe_ending_just_past_a_thin_wall_is_taken_back_to_it():
    """A body's sweep leaves a move ending under SEAM past a face to its
    contacts; a lone probe has none, so with seam=0 it is met."""
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([{'pos': [201.0, 400.0, 0.0], 'size': [2.0, 800.0, 1200.0],
                    'is_trigger': False}])
    before = np.array([[195.5, 400.0, 0.0]])
    after = before + [8.0, 0.0, 0.0]                     # 1.5 past its far face
    assert rigid.sweep(grid, after, before)[0] == 1.0
    share = rigid.sweep(grid, after, before, seam=0.0)[0]
    assert 195.5 + 8.0 * share == pytest.approx(200.0 + 2.0 * rigid.EDGE, abs=1e-9)


def test_under_opposite_pulls_each_of_a_touching_pair_waits_for_the_other_to_sleep():
    """A pulled down onto b, b pulled up onto a: each rests on the other,
    so neither sleeps while the other is still moving."""
    from types import SimpleNamespace
    bodies = SimpleNamespace(position=np.zeros((2, 3)), awake=np.array([True, True]),
                             moves=np.array([True, True]), fixed=np.array([False, False]))
    # The normal pushes body 0 (a, above) up off body 1 (b, below).
    contacts = rigid.Contacts(np.array([0]), np.array([1]), np.zeros((1, 3)),
                              np.array([[0.0, 1.0, 0.0]]), np.zeros(1))
    up = np.array([[0.0, 1.0, 0.0], [0.0, -1.0, 0.0]])
    for ready, other in ((0, 1), (1, 0)):
        kept = rigid._on_still(bodies, contacts, np.array([ready]), up)
        assert kept.size == 0, (ready, other)
    both = rigid._on_still(bodies, contacts, np.array([0, 1]), up)
    assert both.tolist() == [0, 1]
