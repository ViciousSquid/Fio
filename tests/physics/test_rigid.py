"""The rigid-body dynamics (:mod:`engine.physics.rigid`) on their own: arrays
in, arrays out, over a grid with one floor."""
import math
from types import SimpleNamespace

import numpy as np
import pytest

from engine.physics import rigid
from engine.physics.rigid import BOX, CYLINDER, SPHERE
from engine.spatial_grid import SpatialGrid

DT = 1.0 / 30.0
GRAVITY = -800.0
BARREL = (23.0, 33.0, 23.0)


def _floor_grid(*extra):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([{'pos': [0.0, -50.0, 0.0], 'size': [4000.0, 100.0, 4000.0],
                    'is_trigger': False}, *extra])
    return grid


def _bodies(*specs):
    n = len(specs)
    kind = np.array([s['kind'] for s in specs])
    half = np.array([s['half'] for s in specs], dtype=float)
    mass = np.array([s.get('mass', 20.0) for s in specs])       # kg: the standard body
    q = np.array([s.get('q', (1.0, 0.0, 0.0, 0.0)) for s in specs], dtype=float)
    return SimpleNamespace(
        kind=kind, half=half,
        position=np.array([s['pos'] for s in specs], dtype=float),
        orientation=q / np.linalg.norm(q, axis=1, keepdims=True),
        velocity=np.array([s.get('v', (0.0, 0.0, 0.0)) for s in specs], dtype=float),
        spin=np.array([s.get('w', (0.0, 0.0, 0.0)) for s in specs], dtype=float),
        inv_mass=1.0 / mass, inv_moments=1.0 / rigid.inertia(kind, half, mass),
        friction=np.array([s.get('friction', 0.55) for s in specs]),
        restitution=np.array([s.get('e', 0.0) for s in specs]),
        falls=np.ones(n, bool), damping=np.full(n, 0.08),
        spin_damping=np.full(n, rigid.ANGULAR_DAMPING),
        moves=np.ones(n, bool), solid=np.ones(n, bool), fixed=np.zeros(n, bool),
        awake=np.ones(n, bool), still=np.zeros(n))


def _run(bodies, grid, seconds):
    for _ in range(int(round(seconds / DT))):
        rigid.step(bodies, grid, DT, GRAVITY)


def _tilt(q):
    up = rigid.qmat(q[None])[0][:, 1]
    return math.degrees(math.acos(min(1.0, abs(up[1]))))


def _about_z(degrees):
    a = math.radians(degrees) / 2.0
    return (math.cos(a), 0.0, 0.0, math.sin(a))


def test_a_box_falls_lands_level_and_sleeps():
    b = _bodies(dict(kind=BOX, half=(20, 20, 20), pos=(0, 100, 0)))
    _run(b, _floor_grid(), 2.0)
    assert b.position[0, 1] == pytest.approx(20.0, abs=0.05)
    assert _tilt(b.orientation[0]) < 0.5
    assert not b.awake[0]


def test_a_tilted_box_falls_flat():
    b = _bodies(dict(kind=BOX, half=(20, 20, 20), pos=(0, 40, 0), q=_about_z(20)))
    _run(b, _floor_grid(), 3.0)
    assert _tilt(b.orientation[0]) < 0.5
    assert b.position[0, 1] == pytest.approx(20.0, abs=0.05)


def test_an_upright_barrel_dropped_stays_upright():
    b = _bodies(dict(kind=CYLINDER, half=BARREL, pos=(0, 60, 0)))
    _run(b, _floor_grid(), 2.0)
    assert _tilt(b.orientation[0]) < 0.5
    assert b.position[0, 1] == pytest.approx(33.0, abs=0.05)
    assert not b.awake[0]


def test_friction_stops_a_slide_where_it_should():
    """At friction 0.55 and 800 gravity a slide at 170 stops in about
    170² / (2 · 0.55 · 800) = 33 units, without tipping."""
    b = _bodies(dict(kind=BOX, half=BARREL, pos=(0, 33, 0), v=(170, 0, 0)))
    tilt = 0.0
    for _ in range(45):
        rigid.step(b, _floor_grid(), DT, GRAVITY)
        tilt = max(tilt, _tilt(b.orientation[0]))
    assert 28.0 < b.position[0, 0] < 42.0
    assert tilt < 1.0


def test_a_barrel_on_its_side_rolls_on_a_circle():
    lying = (math.cos(math.pi / 4), 0.0, 0.0, math.sin(math.pi / 4))
    b = _bodies(dict(kind=CYLINDER, half=BARREL, pos=(0, 23, 0), q=lying, v=(0, 0, 250)))
    heights = []
    for _ in range(60):
        rigid.step(b, _floor_grid(), DT, GRAVITY)
        heights.append(b.position[0, 1])
    assert b.position[0, 2] > 100.0                       # it rolled on
    assert max(heights) - min(heights) < 2.0              # on a circle, not a polygon
    assert abs(b.spin[0, 0]) > 0.1                        # turning about its length


def test_a_ball_rolls():
    b = _bodies(dict(kind=SPHERE, half=(25, 25, 25), pos=(0, 25, 0), v=(200, 0, 0)))
    grid = _floor_grid()
    _run(b, grid, 1.0)
    assert b.position[0, 0] > 100.0
    assert b.position[0, 1] == pytest.approx(25.0, abs=1.0)
    assert b.spin[0, 2] < 0.0                             # rolling, toward +x
    # Rolling resistance brings it to a stop within a few seconds, a few
    # hundred units on: it does not roll until the spin damping takes it.
    _run(b, grid, 3.0)
    assert b.position[0, 0] < 400.0
    assert not b.awake[0]


def test_a_stack_holds_and_sleeps():
    b = _bodies(*[dict(kind=BOX, half=(20, 20, 20), pos=(0, 19.6 + 40 * k, 0))
                  for k in range(4)])
    _run(b, _floor_grid(), 4.0)
    assert np.allclose(b.position[:, 1], [20, 60, 100, 140], atol=0.1)
    assert np.allclose(b.position[:, 0], 0.0, atol=0.1)
    assert not b.awake.any()


def test_a_barrel_shaped_box_pushed_high_tips_and_pushed_low_slides():
    def push(height):
        b = _bodies(dict(kind=BOX, half=BARREL, pos=(0, 33, 0)))
        rigid.step(b, _floor_grid(), DT, GRAVITY)
        arm = np.array([-23.0, height - 33.0, 0.0])
        impulse = np.array([3000.0, 0.0, 0.0])                  # 150 units/s on 20 kg
        b.velocity[0] += impulse * b.inv_mass[0]
        b.spin[0] += np.cross(arm, impulse) * b.inv_moments[0]     # unturned
        b.awake[0] = True
        _run(b, _floor_grid(), 1.5)
        return _tilt(b.orientation[0]), b.position[0, 0]
    tilt, x = push(62.0)
    assert tilt > 80.0                                    # over on its side
    tilt, x = push(4.0)
    assert tilt < 1.0 and x > 20.0                        # slid, upright


def test_bodies_meet_without_passing_through():
    b = _bodies(dict(kind=BOX, half=(20, 20, 20), pos=(0, 20, 0), v=(400, 0, 0)),
                dict(kind=BOX, half=(20, 20, 20), pos=(100, 20, 0)))
    for _ in range(30):
        rigid.step(b, _floor_grid(), DT, GRAVITY)
        assert b.position[1, 0] - b.position[0, 0] > 40.0 - 2 * rigid.SLOP - 0.5
    assert b.position[1, 0] > 100.0                       # it was knocked on


def test_a_fast_body_does_not_cross_a_thin_wall():
    wall = {'pos': [200.0, 50.0, 0.0], 'size': [8.0, 100.0, 400.0], 'is_trigger': False}
    b = _bodies(dict(kind=BOX, half=(10, 10, 10), pos=(0, 10, 0), v=(3000, 0, 0)))
    _run(b, _floor_grid(wall), 1.0)
    assert b.position[0, 0] < 196.0


def test_the_fixed_and_still_are_not_moved():
    b = _bodies(dict(kind=BOX, half=(20, 20, 20), pos=(0, 200, 0)))
    b.fixed[0] = True
    b.moves[0] = False
    _run(b, _floor_grid(), 1.0)
    assert b.position[0, 1] == 200.0


def test_overlap_box():
    normal, depth = rigid.overlap_box(
        np.array([BOX]), np.array([[10.0, 10.0, 10.0]]), np.array([[15.0, 0.0, 0.0]]),
        rigid.qmat(np.array([[1.0, 0.0, 0.0, 0.0]])),
        np.array([0.0, 0.0, 0.0]), np.array([10.0, 10.0, 10.0]))
    assert depth[0] == pytest.approx(5.0)
    assert abs(normal[0, 0]) == pytest.approx(1.0)


def test_a_heavier_ball_rolls_further_from_the_same_speed():
    """Rolling resistance slows a ball by the square root of its mass: from
    the same roll, a heavy ball goes further than a light one."""
    def roll(mass):
        b = _bodies(dict(kind=SPHERE, half=(25, 25, 25), pos=(0, 25, 0), v=(200, 0, 0),
                         mass=mass))
        _run(b, _floor_grid(), 12.0)
        assert not b.awake[0]
        return b.position[0, 0]
    light, middle, heavy = roll(10.0), roll(40.0), roll(160.0)
    assert light < middle < heavy
    assert heavy > 2.0 * light
