"""Who takes substeps (engine/physics/rigid.py: step, _need_near).

A body that goes more than its own smallest half-size in a step takes the
step in substeps, so it cannot pass through anything. Only the bodies that
need them take them: the rest move once, a whole step, in the last. Passing
through a body takes going through the thinner of the two, so a thin body
near only thick ones goes as far as the thinnest of them at once. A blast's
shards (``is_debris``) near no body go a whole step, the world's boxes
caught by the sweep -- but not near a clipped brush, which the sweep leaves
out. Any other body near nothing keeps its own size (piles settle, barrels
fall the way they were pushed, by it)."""
import numpy as np
import pytest

from engine.physics import rigid
from engine.physics.soma import Soma
from engine.prop_entity import Prop
from engine.spatial_grid import SpatialGrid
from tests.helpers.worlds import angled_brush

DT = Soma.FIXED_DT
PLATE = (4.8, 22.0, 24.0)          # a shard's size: 2.4 thick
CRATE = (60.0, 60.0, 60.0)
FAST = 600.0                        # 20 units a step: eight shard-thicknesses


def _floor():
    return {'pos': [0.0, -50.0, 0.0], 'size': [4000.0, 100.0, 4000.0], 'is_trigger': False}


def _body(centre, size, **props):
    x, y, z = centre
    entity = Prop(pos=[x, y - size[1] / 2.0, z], properties={
        'physics_enabled': True, 'no_collision': False, 'mass': 20.0, 'gravity': False,
        'rotation': [0.0, 0.0, 0.0], 'linear_damping': 0.0, **props})
    brush = {'pos': [x, y, z], 'size': list(size), '_physics_body': True,
             '_physics_entity': entity}
    return entity, brush


def _world(bodies, statics=()):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([_floor(), *statics])
    world = Soma(grid)
    world.rebuild([brush for _e, brush in bodies])
    return world


@pytest.fixture
def substeps(monkeypatch):
    """Each substep of the next steps: how many bodies it moved."""
    calls = []
    real = rigid._substep

    def record(bodies, grid, rows, h, wake=rigid.WAKE_SPEED):
        calls.append(len(rows))
        return real(bodies, grid, rows, h, wake)

    monkeypatch.setattr(rigid, '_substep', record)
    return calls


def _one_step(world, *moving):
    for entity, velocity in moving:
        world.wake(entity, velocity)
    world.step(DT)


def test_only_the_fast_body_takes_substeps_and_the_rest_move_once(substeps):
    plate, plate_brush = _body((-600.0, 200.0, 0.0), PLATE)
    crate, crate_brush = _body((600.0, 200.0, 0.0), CRATE)
    world = _world([(plate, plate_brush), (crate, crate_brush)])
    start = list(world.get_body(crate).centre)
    _one_step(world, (plate, [FAST, 0.0, 0.0]), (crate, [0.0, 0.0, 50.0]))
    assert substeps == [1, 1, 1, 2]           # the plate alone, then both
    moved = np.subtract(world.get_body(crate).centre, start)
    assert moved == pytest.approx([0.0, 0.0, 50.0 * DT], abs=1e-6)   # a whole step


def test_a_body_that_is_not_debris_keeps_its_own_size_near_nothing(substeps):
    plate, brush = _body((0.0, 200.0, 0.0), PLATE)
    _one_step(_world([(plate, brush)]), (plate, [FAST, 0.0, 0.0]))
    assert len(substeps) == rigid.MAX_SUBSTEPS


def test_a_shard_near_nothing_goes_a_whole_step(substeps):
    shard, brush = _body((0.0, 200.0, 0.0), PLATE, is_debris=True)
    _one_step(_world([(shard, brush)]), (shard, [FAST, 0.0, 0.0]))
    assert substeps == [1]


def test_a_shard_near_a_clipped_brush_keeps_its_own_size(substeps):
    shard, brush = _body((0.0, 200.0, 0.0), PLATE, is_debris=True)
    wedge = angled_brush('wedge', (30.0, 200.0, 0.0), (40.0, 200.0, 200.0))
    _one_step(_world([(shard, brush)], statics=[wedge]), (shard, [FAST, 0.0, 0.0]))
    assert len(substeps) == rigid.MAX_SUBSTEPS


def test_a_thin_body_near_only_a_thick_one_goes_as_far_as_the_thick_one(substeps):
    plate, plate_brush = _body((0.0, 200.0, 0.0), PLATE)
    crate, crate_brush = _body((60.0, 200.0, 0.0), CRATE)
    _one_step(_world([(plate, plate_brush), (crate, crate_brush)]),
              (plate, [FAST, 0.0, 0.0]))
    assert len(substeps) == 1                  # 20 units, under the crate's 30


def test_a_thin_body_near_another_thin_one_keeps_its_own_size(substeps):
    plate, plate_brush = _body((0.0, 200.0, 0.0), PLATE)
    other, other_brush = _body((30.0, 200.0, 0.0), PLATE)
    _one_step(_world([(plate, plate_brush), (other, other_brush)]),
              (plate, [FAST, 0.0, 0.0]))
    assert len(substeps) == rigid.MAX_SUBSTEPS


@pytest.mark.parametrize('speed', [600.0, 1500.0, 3000.0])
@pytest.mark.parametrize('face', [99.0, 102.3, 103.8, 159.0])
def test_a_shard_going_a_whole_step_does_not_pass_through_a_wall(speed, face):
    # An 8-unit wall, met wherever a step ends: through it, or in it.
    wall = {'pos': [face + 4.0, 200.0, 0.0], 'size': [8.0, 400.0, 400.0],
            'is_trigger': False}
    shard, brush = _body((0.0, 200.0, 0.0), PLATE, is_debris=True)
    world = _world([(shard, brush)], statics=[wall])
    world.wake(shard, [speed, 0.0, 0.0])
    for _ in range(30):
        world.step(DT)
    assert world.get_body(shard).centre[0] + PLATE[0] / 2.0 <= face + 1e-3
