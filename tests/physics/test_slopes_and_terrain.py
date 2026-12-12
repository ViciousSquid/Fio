"""Soma on ground that is not a box top: angled brushes and the terrain.

An angled brush is filed in the spatial grid by its box, but a body does not
stand on the box: it stands on the surface, and the grid is what says where
that is (``SpatialGrid.columns``, ``SpatialGrid.terrain_heights``). A slope
is a plane: a body comes to lie flat on it, slides down it where it is
steeper than the body's friction, is turned up it when slid into its foot,
and is thrown back by one too steep to ride up.
"""
import numpy as np
import pytest

from engine.physics import rigid
from engine.physics.soma import Soma
from engine.spatial_grid import SpatialGrid
from engine.terrain import Terrain
from tests.helpers.runtime import drive, release
from tests.helpers.worlds import angled_brush, box_brush
from tests.physics.test_dynamic_bodies import DRUM_SIZE, _drum_brush, _prop, _run

WIDTH = DRUM_SIZE[0]
HALF_HEIGHT = DRUM_SIZE[1] * 0.5
SLIDES = {'friction': 0.0, 'linear_damping': 0.0}
#: Where a drum's leading support point is, ahead of its centre.
REACH = 0.75 * WIDTH * 0.5


def _floor():
    return box_brush('floor', (0, -50, 0), (4000, 100, 4000))


def _ramp(rise, **props):
    """A wedge 400 square: its top climbs along +x from 0 at x = -200, *rise*
    up for every unit across, to ``400 * rise`` at x = 200."""
    top = 400.0 * rise
    normal = np.array([-rise, 1.0, 0.0])
    offset = float(normal @ np.array([-200.0, 0.0, 0.0]) / np.linalg.norm(normal))
    return angled_brush('ramp', pos=(0, top / 2.0, 0), size=(400, top, 400),
                        clip_normal=tuple(normal), clip_offset=offset, **props)


def _surface(x, rise):
    return rise * (x + 200.0)


def _above_slope(body, rise):
    """How far *body*'s centre is from a ramp's sloping face, along its
    normal (negative: under it)."""
    x, y, _z = body.centre
    return (y - _surface(x, rise)) / np.hypot(rise, 1.0)


def _own_up(body):
    return rigid.qmat(np.array([body.orientation]))[0][:, 1]


def _slope_up(rise):
    return np.array([-rise, 1.0, 0.0]) / np.hypot(rise, 1.0)


def _corners(body):
    """The corners of *body*'s box, where it is and as it is turned."""
    half = np.array(body.half_extents)
    signs = np.array([(a, b, c) for a in (-1, 1) for b in (-1, 1) for c in (-1, 1)])
    turn = rigid.qmat(np.array([body.orientation]))[0]
    return np.array(body.centre) + (signs * half) @ turn.T


def _on_slope(x, rise, lift=0.0, **props):
    """A drum turned to lie flat on a ramp's face, its centre over *x*, *lift*
    clear of it: ``(prop, body brush)``."""
    normal = _slope_up(rise)
    plane = np.array([x, _surface(x, rise), 0.0])
    centre = plane + normal * (HALF_HEIGHT + lift)
    prop = _prop(tuple(plane + normal * lift),
                 rotation=[0.0, 0.0, float(np.degrees(np.arctan(rise)))], **props)
    brush = {'pos': centre.tolist(), 'size': list(DRUM_SIZE), '_physics_body': True,
             '_physics_entity': prop, '_collision_mode': 'aabb'}
    return prop, brush


def _world(*brushes, terrain=None):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(list(brushes))
    grid.set_terrain(terrain)
    return Soma(grid), grid


def _drop(world, prop, frames=400):
    world.rebuild([_drum_brush(prop)])
    world.wake(prop)
    _run(world, frames)


# -- the grid's answers -------------------------------------------------------

def test_the_grid_gives_an_angled_brushs_true_surface_not_its_box():
    _world_, grid = _world(_floor(), _ramp(0.5))
    rows = grid._rows_now()
    assert rows.shaped.tolist() == [False, True]
    x = np.array([[-150.0, 0.0, 150.0, 250.0]])
    bottom, top = grid.columns(rows, np.array([1]), x, np.zeros_like(x))
    assert top[0, :3] == pytest.approx([25.0, 100.0, 175.0])   # the slope
    assert rows.hi[1, 1] == pytest.approx(200.0)               # the box it is filed by
    assert bottom[0, :3] == pytest.approx([0.0, 0.0, 0.0])
    assert np.isnan(top[0, 3]) and np.isnan(bottom[0, 3])      # past its end


def test_a_boxs_column_is_its_box():
    _world_, grid = _world(_floor())
    rows = grid._rows_now()
    x = np.array([[0.0, 1999.0, 2001.0]])
    bottom, top = grid.columns(rows, np.array([0]), x, np.zeros_like(x))
    assert top[0, :2].tolist() == [0.0, 0.0] and bottom[0, :2].tolist() == [-100.0, -100.0]
    assert np.isnan(top[0, 2])


def test_a_turned_brushs_column_follows_it():
    """A mover turning is not its box either, and the grid reads it where it
    is now: a slab tipped 45 degrees about z has a sloping top."""
    slab = box_brush('slab', (0, 200, 0), (200, 20, 200), is_mover=True)
    _world_, grid = _world(_floor(), slab)
    rows = grid._rows_now()
    x = np.array([[-50.0, 0.0, 50.0]])
    flat = grid.columns(rows, np.array([1]), x, np.zeros_like(x))[1]
    assert flat[0].tolist() == [210.0, 210.0, 210.0]
    try:
        drive(slab, spin=((0.0, 0.0, 1.0), 45.0))
        rows = grid._rows_now()
        tipped = grid.columns(rows, np.array([1]), x, np.zeros_like(x))[1][0]
        assert tipped[2] - tipped[0] == pytest.approx(100.0, abs=1e-6)   # rises 1 in 1
    finally:
        release(slab)


def test_a_world_without_terrain_has_no_terrain_heights():
    _world_, grid = _world(_floor())
    assert grid.terrain is None
    assert grid.terrain_heights([0.0], [0.0]) is None

    terrain = Terrain(seed=42)
    terrain.enabled, terrain.solid = True, False               # drawn, not solid
    grid.set_terrain(lambda: terrain)
    assert grid.terrain_heights([0.0], [0.0]) is None
    terrain.solid = True                                       # read live
    assert grid.terrain_heights([0.0], [0.0])[0] == terrain.get_height_at_safe(0.0, 0.0)


# -- angled brushes -----------------------------------------------------------

def test_a_body_rests_on_the_slope_not_on_the_box_around_it():
    """Let go just over a slope its friction holds it on (0.55 on 0.5), a
    body comes to lie on the slope -- far below the wedge's box top -- and
    stays where it was let go. (Set down upright, a body this tall tips over
    on landing even on a gentler slope, as it should: falling onto its face
    turns it fast enough to carry it over its lower edge.)"""
    world, _grid = _world(_floor(), _ramp(0.5))
    prop, brush = _on_slope(0.0, 0.5, lift=2.0)
    world.rebuild([brush])
    world.wake(prop)
    _run(world, 400)

    body = world.get_body(prop)
    assert body.awake is False
    # Flat on it, to within the solver's slop across its foot.
    assert _own_up(body) == pytest.approx(_slope_up(0.5), abs=Soma.PENETRATION_SLOP / WIDTH)
    assert _above_slope(body, 0.5) == pytest.approx(HALF_HEIGHT, abs=Soma.PENETRATION_SLOP)
    assert body.centre[0] == pytest.approx(0.0, abs=WIDTH * 0.5)         # where it was set


def test_a_body_slides_where_the_slope_is_steeper_than_its_friction():
    """tan > mu slides; tan <= mu holds. Friction 0.4 on a slope of 0.5."""
    world, _grid = _world(_floor(), _ramp(0.5))
    prop, brush = _on_slope(0.0, 0.5, lift=2.0, friction=0.4, linear_damping=0.0)
    world.rebuild([brush])
    world.wake(prop)
    _run(world, 900)

    body = world.get_body(prop)
    assert body.centre[0] < -200.0 - WIDTH * 0.5               # off the foot of it
    assert body.awake is False                                 # where friction stops it
    assert min(_corners(body)[:, 1]) == pytest.approx(0.0, abs=1e-3)   # on the floor


def test_a_rolling_body_rolls_down_a_gentle_slope():
    world, _grid = _world(_floor(), _ramp(0.2))
    ball = _prop((0.0, 300.0, 0.0), rolls=True)                # default friction
    _drop(world, ball, frames=900)

    body = world.get_body(ball)
    radius = max(body.half_extents)
    assert body.centre[0] < -200.0 - 2.0 * radius              # out on the floor
    assert body.centre[1] == pytest.approx(radius, abs=1e-3)
    assert body.awake is False


def test_a_body_going_downhill_stays_on_the_ground():
    """Followed down, not dropped down a step at a time: flat on the slope
    every step, so friction and rest apply as they do on the flat."""
    world, _grid = _world(_floor(), _ramp(0.5))
    prop = _prop((150.0, _surface(150.0 + WIDTH * 0.5, 0.5) + 2.0, 0.0), **SLIDES)
    world.rebuild([_drum_brush(prop)])
    world.wake(prop)
    body = world.get_body(prop)
    _run(world, 40)                                            # down onto it
    assert _own_up(body) == pytest.approx(_slope_up(0.5), abs=1e-3)
    airborne = 0
    while body.centre[0] > -150.0:
        world.step(1.0 / 60.0)
        airborne += not body.grounded
        assert _above_slope(body, 0.5) == pytest.approx(HALF_HEIGHT,
                                                        abs=2.0 * Soma.PENETRATION_SLOP)
    assert airborne == 0
    assert body.velocity[1] < 0.0                              # going down it


def test_a_body_slid_into_a_walkable_slope_is_turned_up_it():
    """Slid into its foot, a body is not stopped by it as by a wall: it is
    turned onto it and rides up it, flat on it, slowing as it climbs."""
    world, _grid = _world(_floor(), _ramp(0.5))
    prop = _prop((-400.0, 0.0, 0.0), **SLIDES)
    world.rebuild([_drum_brush(prop)])
    world.step(1.0 / 60.0)
    world.wake(prop, [300.0, 0.0, 0.0])
    body = world.get_body(prop)
    highest, on_it = 0.0, 0
    for _ in range(90):
        world.step(1.0 / 60.0)
        # Never into it: its centre stays over the sloping face.
        assert _above_slope(body, 0.5) > HALF_HEIGHT * 0.5
        if _own_up(body) @ _slope_up(0.5) > 0.9999:
            on_it += 1
            assert _above_slope(body, 0.5) == pytest.approx(
                HALF_HEIGHT, abs=2.0 * Soma.PENETRATION_SLOP)
        highest = max(highest, body.centre[1])

    assert on_it > 20                                          # flat on it a while
    assert highest > HALF_HEIGHT + 30.0                        # up the slope
    assert body.velocity[0] < 300.0                            # gravity against it


def test_a_slope_too_steep_to_ride_up_throws_a_body_back():
    """Slid into a slope of 2 (63 degrees): it rises only as far as the speed
    along the slope carries it, and comes back down to its foot."""
    world, _grid = _world(_floor(), _ramp(2.0))
    prop = _prop((-400.0, 0.0, 0.0), **SLIDES)
    world.rebuild([_drum_brush(prop)])
    world.step(1.0 / 60.0)
    world.wake(prop, [300.0, 0.0, 0.0])
    body = world.get_body(prop)
    highest = 0.0
    for _ in range(120):
        world.step(1.0 / 60.0)
        highest = max(highest, body.centre[1])

    along = 300.0 / np.hypot(2.0, 1.0)                        # speed left along it
    assert highest - HALF_HEIGHT <= along ** 2 / (2.0 * abs(world.gravity)) + 2.0
    assert body.centre[0] + WIDTH * 0.5 < -200.0               # back off its foot
    assert body.velocity[0] < 0.0
    assert body.centre[1] == pytest.approx(HALF_HEIGHT, abs=2.0 * Soma.PENETRATION_SLOP)


def test_a_body_passes_under_an_angled_brush_overhead():
    """Its box reaches the floor; its solid does not."""
    arch = _ramp(0.5)
    arch['pos'] = [0.0, arch['pos'][1] + 300.0, 0.0]           # lifted clear
    world, _grid = _world(_floor(), arch)
    prop = _prop((-400.0, 0.0, 0.0), **SLIDES)
    world.rebuild([_drum_brush(prop)])
    world.step(1.0 / 60.0)
    world.wake(prop, [300.0, 0.0, 0.0])
    _run(world, 180)

    assert prop.pos[0] > 300.0
    assert prop.pos[1] == pytest.approx(0.0, abs=2.0 * Soma.PENETRATION_SLOP)   # on the floor
    assert world.get_body(prop).velocity[0] == pytest.approx(300.0)


def test_a_body_overhanging_a_ledge_is_not_pushed_off_it():
    """Ground under one side and a drop under the other is an edge, not a
    slope -- even with something angled near enough to ask the question."""
    world, _grid = _world(_floor(), box_brush('step', (0, 50, 600), (200, 100, 200)),
                          angled_brush('near', pos=(60, 300, 600), size=(100, 100, 100)))
    prop = _prop((96.0, 101.0, 600.0), **SLIDES)       # set on it, overhanging the edge
    _drop(world, prop)

    assert prop.pos[1] == pytest.approx(100.0, abs=1e-3)       # on the step
    assert prop.pos[0] == pytest.approx(96.0, abs=0.05)         # and still there
    assert prop.properties['rotation'] == pytest.approx([0.0, 0.0, 0.0], abs=1e-6)


def test_a_body_stood_on_a_slope_in_the_map_is_not_floating_at_play_start():
    world, _grid = _world(_floor(), _ramp(0.5))
    prop = _prop((0.0, _surface(REACH, 0.5), 0.0))
    rested = []
    world.rebuild([_drum_brush(prop)])
    world.set_rest_callback(prop, rested.append)
    _run(world, 30)

    assert world.get_body(prop).awake is False
    assert rested == []


# -- the terrain --------------------------------------------------------------

@pytest.fixture
def terrain():
    terrain = Terrain(seed=42)
    terrain.enabled = terrain.solid = True
    return terrain


def test_a_body_lands_on_the_terrain(terrain):
    world, _grid = _world(box_brush('far', (9000, 0, 9000), (10, 10, 10)), terrain=terrain)
    prop = _prop((100.0, 900.0, 200.0), friction=1.0)
    _drop(world, prop, frames=900)

    # However it came down, it rests on the ground there: its corners on it
    # or over it, none in it.
    body = world.get_body(prop)
    above = [y - terrain.get_height_at_safe(x, z) for x, y, z in _corners(body)]
    assert min(above) == pytest.approx(0.0, abs=0.05)
    assert sorted(above)[2] < 1.0                              # on three of them, at least
    assert body.awake is False


def test_a_body_falls_through_terrain_that_is_not_solid(terrain):
    terrain.solid = False
    world, _grid = _world(box_brush('far', (9000, 0, 9000), (10, 10, 10)), terrain=terrain)
    prop = _prop((100.0, 900.0, 200.0))
    _drop(world, prop, frames=300)

    assert prop.pos[1] < terrain.get_height_at_safe(100.0, 200.0) - 500.0


def test_a_rolling_body_rolls_downhill_on_the_terrain(terrain):
    world, _grid = _world(box_brush('far', (9000, 0, 9000), (10, 10, 10)), terrain=terrain)
    ball = _prop((100.0, 900.0, 200.0), rolls=True)
    world.rebuild([_drum_brush(ball)])
    world.wake(ball)
    body = world.get_body(ball)
    radius = max(body.half_extents)
    while not body.grounded:
        world.step(1.0 / 60.0)
    touched_down = list(body.centre)
    lowest = touched_down[1]
    for _ in range(900):
        world.step(1.0 / 60.0)
        x, y, z = body.centre
        lowest = min(lowest, y)
        # Never into it (on a slope the ground under its centre is further
        # off than its radius).
        assert y - radius >= terrain.get_height_at_safe(x, z) - 2.0 * Soma.PENETRATION_SLOP

    moved = np.hypot(body.centre[0] - touched_down[0], body.centre[2] - touched_down[2])
    assert moved > 5.0                                         # it rolled
    assert lowest < touched_down[1] - 1.0                      # downhill
    assert body.awake is False                                 # into a hollow, at rest
    assert body.centre[1] - radius == pytest.approx(
        terrain.get_height_at_safe(body.centre[0], body.centre[2]), abs=0.05)


def test_the_higher_of_a_floor_and_the_terrain_is_what_a_body_stands_on(terrain):
    height = terrain.get_height_at_safe(100.0, 200.0)
    deck = box_brush('deck', (100, height + 190.0, 200), (400, 20, 400))
    world, _grid = _world(deck, terrain=terrain)
    prop = _prop((100.0, 900.0, 200.0))
    _drop(world, prop)

    assert prop.pos[1] == pytest.approx(height + 200.0, abs=1e-3)   # the deck's top
