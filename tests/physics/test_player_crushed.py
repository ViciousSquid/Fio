"""A heavy body crushes the player: driven into them against a wall, or
come down on them where they stand. Played as play plays it: the player's
own movement and collision (``Player.update`` against
``Soma.player_colliders``), then the step."""
import glm
import numpy as np
import pytest

from engine.physics.soma import Soma
from engine.player import Player
from engine.prop_entity import BALL_MODEL_PATH, Prop, prop_physics
from engine.spatial_grid import SpatialGrid

FRAME = 1.0 / 60.0
HEAVY = 1000.0                  # kg
SIZE = 60.0                     # the crate's side, the ball's width
WALL_FACE = 100.0               # the wall's face toward the player (x)
HALF_WIDTH = 25.0               # the player's


def _floor():
    return {'pos': [0.0, -50.0, 0.0], 'size': [2000.0, 100.0, 2000.0], 'is_trigger': False}


def _wall():
    return {'pos': [WALL_FACE + 20.0, 100.0, 0.0], 'size': [40.0, 200.0, 400.0],
            'is_trigger': False}


def _world(statics, kind, centre, mass):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(statics)
    world = Soma(grid)
    x, y, z = centre
    if kind == 'ball':
        entity = prop_physics.for_model(BALL_MODEL_PATH, pos=[x, y, z],
                                        properties={'mass': mass})
        brush = {'pos': [x, y, z], 'size': [SIZE] * 3, '_physics_body': True,
                 '_physics_entity': entity, '_collision_mode': 'aabb'}
    else:
        entity = Prop(pos=[x, y - SIZE / 2.0, z], properties={
            'physics_enabled': True, 'no_collision': False, 'mass': mass,
            'rotation': [0.0, 0.0, 0.0]})
        brush = {'pos': [x, y, z], 'size': [SIZE] * 3, '_physics_body': True,
                 '_physics_entity': entity}
    world.rebuild([brush])
    return world, entity


def _standing(x):
    player = Player(x, 0.0)
    player.pos = glm.vec3(x, 50.0, 0.0)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    player.width, player.height, player.depth = 50.0, 100.0, 50.0
    player.angle = np.pi / 2.0
    return player


def _play(world, player, statics, frames, forward=0.0):
    """Frames of play; whether the player was crushed in any, and where
    the player went (a god-mode player lives on through it)."""
    crushed, places = False, []
    for _ in range(frames):
        player.update(FRAME, glm.vec3(0.0, 0.0, forward), False, False, statics, [], [],
                      None, spatial_grid=world.spatial_grid,
                      bodies=world.player_colliders(player))
        world.step(FRAME, player)
        crushed |= world.player_crushed
        world.player_crushed = False
        places.append((player.pos.x, player.pos.y))
    return crushed, places


def _driven(kind, mass, speed, start=-20.0):
    statics = [_floor(), _wall()]
    world, body = _world(statics, kind, (start, SIZE / 2.0, 0.0), mass)
    world.wake(body, [speed, 0.0, 0.0])
    if kind == 'ball':
        world.get_body(body).angular_velocity = [0.0, 0.0, -speed / (SIZE / 2.0)]
    return world, body, statics


# -- against a wall ------------------------------------------------------------

@pytest.mark.parametrize('kind', ['crate', 'ball'])
def test_a_heavy_body_driven_into_a_player_against_a_wall_crushes_them(kind):
    world, body, statics = _driven(kind, HEAVY, 300.0)
    crushed, places = _play(world, _standing(65.0), statics, 60)
    assert crushed


@pytest.mark.parametrize('kind', ['crate', 'ball'])
def test_a_pinned_player_is_never_put_into_the_wall(kind):
    # The shove that carries the player before a heavy body stops at the
    # wall: it once went on into it, and a player who lived through the
    # crush (god mode) was then inside the wall and fell out of the world.
    world, body, statics = _driven(kind, HEAVY, 300.0)
    _crushed, places = _play(world, _standing(65.0), statics, 60)
    xs, ys = zip(*places)
    assert max(xs) <= WALL_FACE - HALF_WIDTH + 1.0
    assert min(ys) == pytest.approx(50.0, abs=1.0)       # still on the floor
    # The body is stopped by the player it pins, as a wall stops it.
    assert body.pos[0] + SIZE / 2.0 <= WALL_FACE - 2.0 * HALF_WIDTH + 2.0


@pytest.mark.parametrize('kind', ['crate', 'ball'])
@pytest.mark.parametrize('mass, speed', [(100.0, 300.0), (HEAVY, 0.0)],
                         ids=['light', 'still'])
def test_only_a_moving_heavy_body_crushes_against_a_wall(kind, mass, speed):
    world, body, statics = _driven(kind, mass, speed, start=65.0 - HALF_WIDTH - SIZE / 2.0)
    crushed, _places = _play(world, _standing(65.0), statics, 60)
    assert not crushed


# -- from above ----------------------------------------------------------------

@pytest.mark.parametrize('kind', ['crate', 'ball'])
@pytest.mark.parametrize('off', [0.0, 20.0])
def test_a_heavy_body_falling_on_the_player_crushes_them(kind, off):
    statics = [_floor()]
    world, body = _world(statics, kind, (off, 250.0, 0.0), HEAVY)
    world.wake(body, [0.0, 0.0, 0.0])
    crushed, _places = _play(world, _standing(0.0), statics, 60)
    assert crushed


def test_walking_under_a_falling_heavy_crate_crushes():
    statics = [_floor()]
    world, body = _world(statics, 'crate', (80.0, 300.0, 0.0), HEAVY)
    world.wake(body, [0.0, 0.0, 0.0])
    crushed, _places = _play(world, _standing(0.0), statics, 60, forward=1.0)
    assert crushed


@pytest.mark.parametrize('kind', ['crate', 'ball'])
def test_a_light_body_falling_on_the_player_does_not_crush(kind):
    statics = [_floor()]
    world, body = _world(statics, kind, (0.0, 250.0, 0.0), 5.0)
    world.wake(body, [0.0, 0.0, 0.0])
    crushed, _places = _play(world, _standing(0.0), statics, 60)
    assert not crushed


def test_a_heavy_crate_landing_beside_the_player_does_not_crush():
    statics = [_floor()]
    # Its side a hair outside the player's.
    world, body = _world(statics, 'crate', (HALF_WIDTH + SIZE / 2.0 + 0.5, 250.0, 0.0), HEAVY)
    world.wake(body, [0.0, 0.0, 0.0])
    crushed, _places = _play(world, _standing(0.0), statics, 60)
    assert not crushed


def test_a_heavy_crate_resting_overhead_does_not_crush():
    ledge = {'pos': [0.0, 160.0, 0.0], 'size': [200.0, 20.0, 200.0], 'is_trigger': False}
    statics = [_floor(), ledge]
    world, body = _world(statics, 'crate', (0.0, 200.0, 0.0), HEAVY)
    crushed, _places = _play(world, _standing(0.0), statics, 60)
    assert not crushed
    assert body.pos[1] == pytest.approx(170.0, abs=1.0)
