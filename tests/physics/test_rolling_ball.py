"""The Ball: a rolling, bouncing, tintable Prop, simulated by Soma."""
import glm
import numpy as np
import pytest

from engine.entity_table import _model_recipe, _model_transform_columns
from engine.obj_loader import OBJLoader
from engine.physics.soma import Soma, quat_from_rotation, rotation_from_quat
from engine.spatial_grid import SpatialGrid
from engine.player import Player
from engine.prop_entity import BALL_MODEL_PATH, BALL_NUMBERS_MODEL_PATH, Prop, prop_physics
from engine.shaders import DEFAULT_SHADERS

FRAME = 1.0 / 60.0


def _floor():
    return {'pos': [0.0, -50.0, 0.0], 'size': [2000.0, 100.0, 2000.0],
            'is_trigger': False}


def _wall(x=120.0):
    return {'pos': [x, 100.0, 0.0], 'size': [40.0, 200.0, 400.0],
            'is_trigger': False}


def _ball_world(pos=(0.0, 25.0, 0.0), statics=None, size=50.0, **props):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(statics or [_floor()])
    world = Soma(grid)
    ball = prop_physics.for_model(BALL_MODEL_PATH, pos=list(pos), properties=props)
    world.rebuild([{
        'pos': list(pos), 'size': [size, size, size],
        '_physics_body': True, '_physics_entity': ball,
        '_collision_mode': 'aabb',
    }])
    return world, ball


def _player(x, vx=0.0):
    player = Player(x, 0.0)
    player.pos = glm.vec3(x, 50.0, 0.0)
    player.velocity = glm.vec3(vx, 0.0, 0.0)
    player.width, player.height, player.depth = 50.0, 100.0, 50.0
    return player


def _run(world, frames, player=None):
    for _ in range(frames):
        world.step(FRAME, player)


def _walk(world, player, frames, statics, forward=1.0):
    """The player moved as play moves it: its own collision, which meets
    the bodies near it (``Soma.player_colliders``), then the step."""
    for _ in range(frames):
        player.update(FRAME, glm.vec3(0.0, 0.0, forward), False, False, statics, [], [],
                      None, spatial_grid=world.spatial_grid,
                      bodies=world.player_colliders(player))
        world.step(FRAME, player)


def _walker(x):
    """A player at *x* on the floor, facing +x."""
    player = _player(x)
    player.angle = np.pi / 2.0
    player.pos = glm.vec3(x, 0.0, 0.0)
    return player


def _rolling(world, ball, speed):
    """Set *ball* rolling along +x at *speed*: turning as fast as it goes,
    so it rolls from the start rather than skidding first."""
    world.wake(ball, [speed, 0.0, 0.0])
    world.get_body(ball).angular_velocity = [0.0, 0.0, -speed / 25.0]


# -- the model ---------------------------------------------------------------

def test_ball_model_is_a_golf_ball_half_the_player_centred_and_textured():
    loader = OBJLoader()
    assert loader.load(BALL_MODEL_PATH)
    vertices = np.asarray(loader.vertices)
    size = vertices.max(axis=0) - vertices.min(axis=0)
    # The player is 100 units tall; the ball is half that, on every axis.
    assert np.allclose(size, 50.0, atol=1e-3)
    assert np.allclose(vertices.max(axis=0) + vertices.min(axis=0), 0.0, atol=1e-3)
    assert loader.up_axis == 'y'
    assert all(material['texture'] for material in loader.materials.values())
    # Low-poly: an icosahedron with every edge split in two.
    assert len(loader.faces) == 80
    radii = np.linalg.norm(vertices, axis=1)
    assert np.allclose(radii, 25.0, atol=1e-3)


def test_the_numbered_ball_is_the_same_ball_with_a_cell_per_face():
    plain, numbered = OBJLoader(), OBJLoader()
    assert plain.load(BALL_MODEL_PATH) and numbered.load(BALL_NUMBERS_MODEL_PATH)
    assert np.allclose(sorted(map(tuple, np.round(plain.vertices, 4))),
                       sorted(map(tuple, np.round(numbered.vertices, 4))))
    uvs = np.asarray(numbered.texcoords)
    cells = {tuple(sorted(map(tuple, np.round(uvs[[c[1] for c in face['vertices']]], 5))))
             for face in numbered.faces}
    # Every face shows its own part of the atlas: its own number.
    assert len(numbered.faces) == len(cells) == 80
    assert ((uvs >= 0.0) & (uvs <= 1.0)).all()


def test_a_ball_model_brings_the_ball_settings():
    ball = prop_physics.for_model(BALL_MODEL_PATH, pos=[1, 2, 3])
    p = ball.properties
    assert p['render_mode'] == 'model' and p['model_path'] == BALL_MODEL_PATH
    assert p['physics_enabled'] and not p['no_collision']
    assert p['collision_shape'] == 'simple'          # every prop_physics
    assert p['rolls'] and p['bounciness'] > 0.0
    assert p['mass'] == 20.0                                   # kg: the standard body


# -- tint ----------------------------------------------------------------------

def test_tint_rides_in_the_model_recipe_and_white_is_no_tint():
    assert _model_recipe(Prop.for_model(BALL_MODEL_PATH))[3] is None
    red = Prop.for_model(BALL_MODEL_PATH, properties={'tint': [1.0, 0.0, 0.0]})
    assert _model_recipe(red) == (BALL_MODEL_PATH, None, None, (1.0, 0.0, 0.0))
    bytes_tint = Prop.for_model(BALL_MODEL_PATH, properties={'tint': [255, 128, 0]})
    assert _model_recipe(bytes_tint)[3] == pytest.approx((1.0, 128 / 255, 0.0))


@pytest.mark.parametrize('name', ['textured.frag', 'textured_arm.frag'])
def test_textured_shaders_take_a_model_tint_that_defaults_to_none(name):
    source = DEFAULT_SHADERS[name]
    assert 'uniform vec4 model_tint;' in source
    # An unset uniform is all zeros: alpha 0 must leave brushes untinted.
    assert 'mix(vec3(1.0), model_tint.rgb, model_tint.a)' in source


# -- orientation ---------------------------------------------------------------

def test_quaternion_round_trip_matches_how_models_are_drawn():
    rng = np.random.default_rng(3)
    rotations = rng.uniform(-170.0, 170.0, size=(20, 3))
    rotations[:, 0] = rng.uniform(-85.0, 85.0, size=20)
    back = rotation_from_quat(quat_from_rotation(rotations))
    for before, after in zip(rotations, back):
        a = Prop(properties={'model_path': BALL_MODEL_PATH, 'rotation': list(before)})
        b = Prop(properties={'model_path': BALL_MODEL_PATH, 'rotation': list(after)})
        assert np.allclose(_model_transform_columns(a)[0],
                           _model_transform_columns(b)[0], atol=1e-5)


# -- rolling -------------------------------------------------------------------

def test_a_ball_turns_by_the_distance_it_rolls():
    """Sent off without a turn it skids a moment, its friction setting it
    turning; then it rolls, turning by the distance over its radius."""
    world, ball = _ball_world()
    world.wake(ball, [200.0, 0.0, 0.0])
    _run(world, 20)                                     # skidding, then rolling
    before = quat_from_rotation(ball.properties['rotation'])[0]
    start_x = ball.pos[0]
    _run(world, 20)
    rolled = ball.pos[0] - start_x
    after = quat_from_rotation(ball.properties['rotation'])[0]
    turned = 2.0 * np.arccos(min(1.0, abs(float(before @ after))))
    assert rolled > 20.0
    assert turned == pytest.approx(rolled / 25.0, rel=0.02)
    # Rolling along +X turns the ball about -Z alone.
    assert after[3] * after[0] < 0.0
    assert abs(after[1]) < 1e-6 and abs(after[2]) < 1e-6


def test_a_ball_rolls_further_than_the_same_prop_slides():
    rolled_world, ball = _ball_world()
    slid_world, crate = _ball_world(rolls=False)
    for world, prop in ((rolled_world, ball), (slid_world, crate)):
        world.wake(prop, [300.0, 0.0, 0.0])
        _run(world, 600)                                # each until it stops
    assert ball.pos[0] > crate.pos[0] * 2.0


# -- bounce and mass -------------------------------------------------------------

def _bounce_peaks(mass):
    world, ball = _ball_world(pos=(0.0, 200.0, 0.0), mass=mass, bounciness=0.6)
    world.wake(ball)
    heights = []
    for _ in range(400):
        steps = world.physics_steps
        world.step(FRAME)
        if world.physics_steps != steps:        # a tick that ran a step
            heights.append(ball.pos[1])
    peaks = [heights[i] for i in range(1, len(heights) - 1)
             if heights[i - 1] < heights[i] >= heights[i + 1]]
    return peaks, heights[-1], world.get_body(ball).awake


def test_a_light_ball_bounces_lower_each_time_then_rests():
    peaks, final, awake = _bounce_peaks(20.0)
    assert len(peaks) >= 2
    assert all(later < earlier for earlier, later in zip(peaks, peaks[1:]))
    assert final == pytest.approx(25.0) and not awake


def test_mass_takes_the_bounce_away():
    light, _, _ = _bounce_peaks(20.0)
    medium, _, _ = _bounce_peaks(100.0)
    heavy, final, _ = _bounce_peaks(Soma.HEAVY_MASS)
    assert medium[0] < light[0]
    # No bounce off the floor: no rise above where it comes to rest (but
    # the solver's slop, taken back as it is settled there).
    assert all(peak <= final + Soma.PENETRATION_SLOP for peak in heavy)
    assert final == pytest.approx(25.0)
    assert Soma.restitution(0.6, Soma.HEAVY_MASS) == 0.0
    assert Soma.restitution(0.6, 1000.0) == 0.0


# -- the player ----------------------------------------------------------------

def test_the_player_pushes_a_light_ball():
    world, ball = _ball_world(pos=(40.0, 25.0, 0.0))
    player = _player(-30.0, 120.0)
    for _ in range(30):
        player.pos.x += player.velocity.x * FRAME
        world.step(FRAME, player)
    assert ball.pos[0] > 60.0


# A ball the size of Angled_Brush_Test's (the numbered ball at scale 3),
# turned about the way it rolls along x as a roll leaves it.
BIG = 150.0


def _turned_ball(turn, x=150.0, z=0.0, **props):
    return _ball_world(pos=(x, BIG / 2.0, z), size=BIG, rotation=[0.0, 0.0, turn], **props)


@pytest.mark.parametrize('turn', [0.0, 20.0, 45.0, 70.0])
def test_the_player_pushes_a_ball_however_a_roll_left_it_turned(turn):
    # A box turning with the ball put its corners up to 30 units in front of
    # it: the player stopped there, out of the push's reach, and the ball
    # could not be pushed at all once it had rolled to most angles.
    world, ball = _turned_ball(turn)
    player = _walker(-60.0)
    _walk(world, player, 90, [_floor()])
    assert ball.pos[0] > 150.0 + 50.0


@pytest.mark.parametrize('turn', [0.0, 45.0])
def test_the_player_meets_a_ball_at_its_surface_however_it_is_turned(turn):
    world, ball = _turned_ball(turn, mass=Soma.HEAVY_MASS)
    player = _walker(-60.0)
    _walk(world, player, 90, [_floor()])
    assert ball.pos[0] == pytest.approx(150.0)
    # Touching: the ball's radius and the player's half width apart.
    assert player.pos.x == pytest.approx(150.0 - BIG / 2.0 - 25.0, abs=2.0)


def test_a_ball_walked_into_off_its_middle_goes_off_to_the_side():
    world, ball = _turned_ball(0.0)
    player = _walker(-60.0)
    player.pos.z = 45.0                     # met on its +z side
    _walk(world, player, 90, [_floor()])
    assert ball.pos[0] > 150.0 + 20.0
    assert ball.pos[2] < -20.0              # away from where it was touched


def test_a_ball_rolled_into_the_player_bounces_off():
    world, ball = _ball_world(pos=(-200.0, 25.0, 0.0), bounciness=0.5)
    _rolling(world, ball, 400.0)
    player = _walker(0.0)
    back = 0.0
    for _ in range(60):
        _walk(world, player, 1, [_floor()], forward=0.0)
        back = min(back, world.get_body(ball).velocity[0])
    # Back at about half the speed it met the player with, not stopped dead.
    assert back < -100.0
    # And it never shoved the player.
    assert player.pos.x == pytest.approx(0.0, abs=0.5)


@pytest.mark.parametrize('rolling', [False, True], ids=['still', 'rolling'])
def test_the_player_cannot_stand_on_a_ball_they_slide_off_it(rolling):
    # A ball is round all over: nowhere on top of it to stand, not even
    # dropped on dead centre. The player slides off it to the floor.
    world, ball = _turned_ball(0.0, x=0.0, mass=Soma.HEAVY_MASS)
    if rolling:
        _rolling(world, ball, 60.0)
    player = _walker(0.0)
    player.pos.x = float(ball.pos[0])
    player.pos.y = BIG + 50.0 + 5.0
    on_ball = []
    for _ in range(180):
        _walk(world, player, 1, [_floor()], forward=0.0)
        if player.pos.y - 50.0 > 1.0:
            on_ball.append(player.on_ground)
    assert on_ball and not any(on_ball)        # never standing on it
    assert player.on_ground
    assert player.pos.y == pytest.approx(50.0, abs=1.0)        # on the floor
    assert np.hypot(player.pos.x - ball.pos[0],
                    player.pos.z - ball.pos[2]) >= BIG / 2.0   # beside the ball


@pytest.mark.parametrize('rolls', [True, False], ids=['ball', 'any-body'])
def test_a_heavy_body_is_not_pushed_it_blocks_the_player(rolls):
    world, ball = _ball_world(pos=(40.0, 25.0, 0.0), mass=Soma.HEAVY_MASS,
                              rolls=rolls)
    player = _walker(-60.0)
    _walk(world, player, 60, [_floor()])
    assert ball.pos[0] == pytest.approx(40.0)
    # Never further in than touching the ball.
    assert player.pos.x <= 40.0 - 50.0 + 1.0


def test_a_rolling_heavy_ball_shoves_the_player_along():
    world, ball = _ball_world(pos=(-200.0, 25.0, 0.0), mass=1000.0)
    _rolling(world, ball, 300.0)
    player = _player(0.0)
    for _ in range(60):
        player.pos.x += player.velocity.x * FRAME
        world.step(FRAME, player)
    assert player.pos.x > 100.0
    assert player.velocity.x > 200.0
    assert not world.player_crushed


def test_a_heavy_ball_crushes_a_player_pinned_against_a_wall():
    world, ball = _ball_world(pos=(-150.0, 25.0, 0.0), mass=1000.0,
                              statics=[_floor(), _wall()])
    world.wake(ball, [300.0, 0.0, 0.0])
    player = _player(60.0)
    crushed = False
    for _ in range(90):
        world.step(FRAME, player)
        crushed |= world.player_crushed
    assert crushed


@pytest.mark.parametrize('mass, speed', [(100.0, 300.0), (1000.0, 0.0)])
def test_only_a_moving_heavy_ball_crushes(mass, speed):
    world, ball = _ball_world(pos=(-150.0, 25.0, 0.0), mass=mass,
                              statics=[_floor(), _wall()])
    world.wake(ball, [speed, 0.0, 0.0])
    player = _player(60.0)
    for _ in range(90):
        world.step(FRAME, player)
        assert not world.player_crushed


# -- cost ------------------------------------------------------------------------

def test_a_body_that_neither_rolls_nor_bounces_slides_flat_to_a_stop():
    world, crate = _ball_world(rolls=False, bounciness=0.0)
    assert world.get_body(crate).shape == 'box'
    world.wake(crate, [300.0, 0.0, 0.0])
    heights = []
    for _ in range(120):
        world.step(FRAME, _player(-200.0, 100.0))
        heights.append(world.get_body(crate).centre[1])
    assert max(heights) <= 25.0 + 1e-6                  # never off the floor
    assert crate.properties['rotation'] == pytest.approx([0.0, 0.0, 0.0], abs=1e-6)
    assert crate.pos[0] > 50.0
    assert not world.get_body(crate).awake


# -- staying out of the walls --------------------------------------------------

def _static_overlap(world, ball):
    """Whether *ball*'s box is in a static brush deeper than a body in
    contact sits in what it touches (the solver's slop)."""
    body = world.get_body(ball)
    centre = np.asarray(body.centre)
    lo, hi = centre - np.asarray(body.half_extents), centre + np.asarray(body.half_extents)
    skin = Soma.PENETRATION_SLOP * 2.0
    for brushes in world.spatial_grid.cells.values():
        for brush in brushes:
            b_lo = np.asarray(brush['pos']) - np.asarray(brush['size']) / 2
            b_hi = np.asarray(brush['pos']) + np.asarray(brush['size']) / 2
            if np.all(hi > b_lo + skin) and np.all(lo < b_hi - skin):
                return True
    return False


def test_a_ball_placed_sunk_in_the_floor_starts_on_it():
    # Placed by its centre at floor height, as the editor does: half sunk.
    world, ball = _ball_world(pos=(0.0, 0.0, 0.0))
    assert ball.pos[1] == pytest.approx(25.0)
    world.wake(ball, [200.0, 0.0, 0.0])
    _run(world, 60)
    assert ball.pos[1] == pytest.approx(25.0, abs=2.0 * Soma.PENETRATION_SLOP)   # rolling on it
    _run(world, 600)
    assert ball.pos[1] == pytest.approx(25.0)                              # at rest on it


@pytest.mark.parametrize('rolls', [True, False], ids=['ball', 'any-body'])
def test_the_player_cannot_push_a_body_into_a_wall(rolls):
    # Wall face at x = 100; the body starts against it. The same rule holds
    # for every physics body, rolling or not.
    world, ball = _ball_world(pos=(74.0, 25.0, 0.0), statics=[_floor(), _wall()],
                              rolls=rolls)
    player = _walker(-20.0)
    for _ in range(40):
        _walk(world, player, 1, [_floor(), _wall()])
        assert not _static_overlap(world, ball)
        # Stopped at the ball rather than walking into it.
        assert player.pos.x <= ball.pos[0] - 50.0 + 1.0


def test_a_bouncing_ball_does_not_rise_into_a_ceiling():
    ceiling = {'pos': [0.0, 120.0, 0.0], 'size': [400.0, 20.0, 400.0], 'is_trigger': False}
    world, ball = _ball_world(pos=(0.0, 25.0, 0.0), statics=[_floor(), ceiling],
                              bounciness=0.9)
    world.wake(ball, [0.0, 900.0, 0.0])
    for _ in range(120):
        world.step(FRAME)
        assert not _static_overlap(world, ball)
    assert ball.pos[1] + 25.0 <= 110.0 + 1e-3


def test_the_numbered_ball_is_a_ball_at_twice_the_size():
    ball = prop_physics.for_model(BALL_NUMBERS_MODEL_PATH)
    p = ball.properties
    assert p['rolls'] and p['physics_enabled'] and not p['no_collision']
    assert p['scale'] == [2.0, 2.0, 2.0]


@pytest.mark.parametrize('count', [8, 64])
def test_sunk_bodies_settle_onto_the_floor(count):
    """Bodies placed into the floor are stood on it as the world is built."""
    grid = SpatialGrid(cell_size=512.0)
    grid.populate([_floor()])
    world = Soma(grid)
    balls = [prop_physics.for_model(BALL_MODEL_PATH, pos=[-900.0 + 1800.0 * k / count, 0.0, 0.0])
             for k in range(count)]
    world.rebuild([{'pos': list(b.pos), 'size': [50.0] * 3, '_physics_body': True,
                    '_physics_entity': b, '_collision_mode': 'aabb'} for b in balls])
    assert all(b.pos[1] == pytest.approx(25.0) for b in balls)


# -- play start ----------------------------------------------------------------

def test_a_floating_ball_falls_as_play_starts():
    world, ball = _ball_world(pos=(0.0, 200.0, 0.0))
    _run(world, 120)
    assert ball.pos[1] == pytest.approx(25.0, abs=2.0 * Soma.PENETRATION_SLOP)  # down, on it
    _run(world, 600)
    assert ball.pos[1] == pytest.approx(25.0)                              # at rest on the floor


def test_only_the_near_tier_wakes_as_play_starts():
    from engine.change_journal import touch
    from engine.spatial import SIM_TIER_KEY, TIER_ACTIVE
    world, ball = _ball_world(pos=(0.0, 200.0, 0.0))
    # Classified after the world is built, as Big World's play_start does.
    ball.properties[SIM_TIER_KEY] = TIER_ACTIVE
    touch(ball)                         # a classifier journals what it stamps
    _run(world, 60)
    assert ball.pos[1] == pytest.approx(200.0)


def test_a_resting_body_is_left_asleep_as_play_starts():
    world, ball = _ball_world(pos=(0.0, 25.0, 0.0))
    rested = []
    world.set_rest_callback(ball, rested.append)
    _run(world, 30)
    assert not world.get_body(ball).awake
    assert rested == []


def test_prepared_at_play_entry_a_floating_ball_is_awake_before_any_step():
    """Soma.prepare (Play entry) does the first step's wake-and-part work."""
    world, ball = _ball_world(pos=(0.0, 200.0, 0.0))
    assert not world.get_body(ball).awake
    world.prepare()
    assert world.get_body(ball).awake
    assert not world._wake_floating_pending
    assert world._recover_rows is not None  # the full first pass is done
    _run(world, 120)
    assert ball.pos[1] == pytest.approx(25.0, abs=2.0 * Soma.PENETRATION_SLOP)


def test_prepare_leaves_a_resting_ball_asleep_and_in_place():
    world, ball = _ball_world(pos=(0.0, 25.0, 0.0))
    world.prepare()
    assert not world.get_body(ball).awake
    assert ball.pos[1] == pytest.approx(25.0)


def test_prepare_with_no_bodies_does_nothing():
    world = Soma(SpatialGrid(cell_size=512.0))
    world.prepare()
