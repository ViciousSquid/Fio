"""Soma's bodies in gravity volumes (engine.gravity_volumes): each falls,
rests, wakes, stands up and is pushed along its own gravity, and a world
with no volume takes the code path it always had.

Runs against the real SpatialGrid and GravityVolumes, as in play: the
logic hands the session's volumes to Soma as ``gravity_field``, moves their
blends on once a tick (``update``) and then steps the bodies.
"""
import numpy as np
import pytest

from engine.gravity_volumes import DIRECTIONS, GRACE_TIME, GravityVolumes
from engine.physics import rigid
from engine.physics.soma import Soma
from engine.prop_entity import Prop
from engine.spatial_grid import SpatialGrid

SIZE = 40.0
HALF = SIZE / 2
INNER = 400.0                     # the room: -400..400 in x and z, 0..800 in y
TICK = 1.0 / 60.0


def _box(pos, size):
    return {'pos': list(pos), 'size': list(size), 'is_trigger': False}


def _room_walls():
    return [_box((0, -50, 0), (1000, 100, 1000)), _box((0, 850, 0), (1000, 100, 1000)),
            _box((450, 400, 0), (100, 800, 1000)), _box((-450, 400, 0), (100, 800, 1000)),
            _box((0, 400, 450), (1000, 800, 100)), _box((0, 400, -450), (1000, 800, 100))]


def _volume(direction='down', strength=1.0, blend=0.0, pos=(0, 400, 0), size=(800, 800, 800)):
    return {'name': 'Vol', 'pos': list(pos), 'size': list(size), 'is_gravity_volume': True,
            'gravity_direction': direction, 'gravity_strength': strength,
            'gravity_blend_time': blend}


def _world(*volumes, walls=None):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate((_room_walls() if walls is None else walls) + list(volumes))
    field = GravityVolumes()
    field.sync(grid)
    world = Soma(grid)
    world.gravity_field = field
    return world, field, grid


def _prop(pos=(0.0, 0.0, 0.0), **props):
    properties = {
        'physics_enabled': True, 'no_collision': False, 'mass': 20.0, 'gravity': True,
        'friction': 0.55, 'linear_damping': 0.08, 'rotation': [0.0, 0.0, 0.0],
        'drop_angular_velocity': [0.0, 0.0, 0.0]}
    properties.update(props)
    return Prop(pos=list(pos), properties=properties)


def _crate(centre):
    """A crate body centred at *centre* (its entity's origin there too)."""
    prop = _prop(centre)
    brush = {'pos': list(centre), 'size': [SIZE, SIZE, SIZE], '_physics_body': True,
             '_physics_entity': prop, '_collision_mode': 'aabb'}
    return prop, brush


def _run(world, field, grid, ticks):
    for _ in range(ticks):
        field.update(TICK, grid)
        world.step(TICK)


def _row(world, prop):
    world._pack()
    return world._indices[id(prop)]


def _centre(world, prop):
    return world._rows.position[_row(world, prop)].copy()


def _awake(world, prop):
    return bool(world._rows.awake[_row(world, prop)])


# -- falling along each of the six directions ------------------------------------------

@pytest.mark.parametrize('direction', list(DIRECTIONS))
def test_a_crate_falls_along_its_volumes_gravity_and_rests_there(direction):
    world, field, grid = _world(_volume(direction))
    prop, brush = _crate((0.0, 400.0, 0.0))
    world.rebuild([brush])
    world.wake(prop)

    _run(world, field, grid, 240)

    down = np.array(DIRECTIONS[direction])
    centre = _centre(world, prop)
    # On the face of the room its gravity pulls toward, square to it.
    target = np.array([0.0, 400.0, 0.0]) + down * (INNER - HALF)
    assert centre == pytest.approx(target, abs=0.5)
    assert not _awake(world, prop)


def test_outside_every_volume_a_crate_falls_as_it_always_did():
    """A volume elsewhere in the room changes nothing for a body outside it."""
    elsewhere = _volume('up', pos=(-300, 400, -300), size=(100, 100, 100))
    with_volume, field, grid = _world(elsewhere)
    plain = Soma(grid)
    a, brush_a = _crate((200.0, 300.0, 200.0))
    b, brush_b = _crate((200.0, 300.0, 200.0))
    with_volume.rebuild([brush_a])
    plain.rebuild([brush_b])
    with_volume.wake(a)
    plain.wake(b)

    for _ in range(180):
        field.update(TICK, grid)
        with_volume.step(TICK)
        plain.step(TICK)

    assert _centre(with_volume, a) == pytest.approx(_centre(plain, b), abs=1e-9)
    assert _centre(plain, b)[1] == pytest.approx(HALF, abs=0.5)
    assert not _awake(with_volume, a)


# -- resting on walls and ceilings -------------------------------------------------------

def test_a_crate_resting_on_the_east_wall_in_an_east_volume_stays_asleep_and_held():
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush])

    _run(world, field, grid, 120)

    assert not _awake(world, prop)
    assert _centre(world, prop) == pytest.approx((INNER - HALF, 300.0, 0.0), abs=1e-6)


def test_a_stack_on_the_ceiling_in_an_up_volume_wakes_when_its_bottom_crate_is_hit():
    world, field, grid = _world(_volume('up'))
    bottom, brush_bottom = _crate((0.0, 800.0 - HALF, 0.0))          # on the ceiling
    hanging, brush_hanging = _crate((0.0, 800.0 - HALF - SIZE, 0.0))  # "on" the bottom one
    world.rebuild([brush_bottom, brush_hanging])
    _run(world, field, grid, 60)
    assert not _awake(world, bottom) and not _awake(world, hanging)

    world.wake(bottom, [200.0, 0.0, 0.0])
    world.step(TICK)

    assert _awake(world, hanging)
    _run(world, field, grid, 300)
    # Knocked from under it, it falls up onto the ceiling beside it.
    assert _centre(world, hanging)[1] == pytest.approx(800.0 - HALF, abs=0.5)
    assert _centre(world, bottom)[1] == pytest.approx(800.0 - HALF, abs=0.5)
    assert not _awake(world, hanging) and not _awake(world, bottom)


def test_supports_follow_each_bodys_own_up():
    world, field, grid = _world(_volume('east'))
    lower, brush_lower = _crate((INNER - HALF, 300.0, 0.0))
    upper, brush_upper = _crate((INNER - HALF - SIZE, 300.0, 0.0))
    world.rebuild([brush_lower, brush_upper])
    world.wake(lower)
    world.wake(upper)
    _run(world, field, grid, 120)

    assert world.get_body(upper).resting_on is lower
    assert world.get_body(lower).resting_on is None


# -- zero-g -----------------------------------------------------------------------------

def test_a_zero_g_body_drifts_slowing_a_little_and_does_not_rest():
    world, field, grid = _world(_volume('down', strength=0.0))
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world.wake(prop, [30.0, 0.0, 0.0])

    _run(world, field, grid, 60)

    centre = _centre(world, prop)
    velocity = world._rows.velocity[_row(world, prop)]
    assert centre[1] == pytest.approx(300.0, abs=1e-6)       # nothing pulls it down
    assert centre[0] > 20.0                                   # it drifted
    assert 0.0 < velocity[0] < 30.0                           # damped, still going
    assert _awake(world, prop)


def test_a_zero_g_body_sleeps_only_when_nearly_still():
    world, field, grid = _world(_volume('down', strength=0.0))
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world.wake(prop, [rigid.REST_SPEED * 0.5, 0.0, 0.0])   # slow enough to rest on a floor

    _run(world, field, grid, 60)
    assert _awake(world, prop)                              # but not to sleep in zero-g

    world.wake(prop, [0.0, 0.0, 0.0])
    _run(world, field, grid, 60)
    assert not _awake(world, prop)
    assert _centre(world, prop)[1] == pytest.approx(300.0, abs=1e-6)


# -- a volume's change wakes what is in it -----------------------------------------------

def test_set_gravity_wakes_sleeping_bodies_and_they_fall_the_new_way():
    world, field, grid = _world(_volume('east'))
    volume_brush = field.volumes[0].brush
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world.wake(prop)
    _run(world, field, grid, 240)
    assert not _awake(world, prop)

    # As in play: the I/O, then the volumes' update, then the bodies.
    assert field.handle_input(volume_brush, 'SetGravity', 'west')
    _run(world, field, grid, 1)
    assert _awake(world, prop)

    _run(world, field, grid, 300)
    assert _centre(world, prop)[0] == pytest.approx(-(INNER - HALF), abs=0.5)
    assert not _awake(world, prop)


def test_a_blend_keeps_the_bodies_in_its_volume_awake():
    world, field, grid = _world(_volume('down', blend=1.0))
    volume_brush = field.volumes[0].brush
    prop, brush = _crate((0.0, HALF, 0.0))
    world.rebuild([brush])
    _run(world, field, grid, 30)
    assert not _awake(world, prop)

    field.update(TICK, grid)
    field.handle_input(volume_brush, 'SetStrength', '2')
    world.step(TICK)
    for _ in range(40):                  # well inside the one-second ramp
        _run(world, field, grid, 1)
        assert _awake(world, prop)


def test_disabling_a_volume_hands_its_bodies_back_to_world_gravity():
    world, field, grid = _world(_volume('up'))
    volume_brush = field.volumes[0].brush
    prop, brush = _crate((0.0, 800.0 - HALF, 0.0))
    world.rebuild([brush])
    _run(world, field, grid, 30)

    field.update(TICK, grid)
    field.handle_input(volume_brush, 'Disable')
    world.step(TICK)
    _run(world, field, grid, 300)

    assert _centre(world, prop)[1] == pytest.approx(HALF, abs=0.5)


# -- crossing a volume's boundary ------------------------------------------------------

def test_a_body_leaving_a_volume_keeps_its_gravity_for_the_grace_time():
    """The west half of the room pulls east; a crate floating out of it at
    speed is still pulled east for GRACE_TIME, then by the world."""
    half_room = _volume('east', pos=(-200, 400, 0), size=(400, 800, 800))
    world, field, grid = _world(half_room)
    prop, brush = _crate((-60.0, 600.0, 0.0))
    world.rebuild([brush])
    world.wake(prop, [600.0, 0.0, 0.0])
    i = _row(world, prop)
    pull = 800.0 * np.array(DIRECTIONS['east'])

    left_at = None
    t = 0.0
    while t < 1.0:
        _run(world, field, grid, 1)
        t += TICK
        g = world._rows.gravity[i]
        if left_at is None and world._rows.position[i, 0] > 0.0 + 1.0:
            left_at = t
        if left_at is not None and t - left_at < GRACE_TIME - 2.0 * Soma.FIXED_DT:
            assert g == pytest.approx(pull)                     # still the volume's
        if left_at is not None and t - left_at > GRACE_TIME + 2.0 * Soma.FIXED_DT:
            assert np.isnan(g).all()                            # the world's
            break
    else:
        pytest.fail('the crate never left the volume')


def test_a_body_moved_into_a_volume_takes_its_gravity_at_once():
    half_room = _volume('east', pos=(-200, 400, 0), size=(400, 800, 800))
    world, field, grid = _world(half_room)
    prop, brush = _crate((200.0, 600.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    world._rows.position[i] = (-200.0, 600.0, 0.0)
    world.gravity_moved(prop)
    world.wake(prop)
    _run(world, field, grid, 2)
    assert world._rows.gravity[i] == pytest.approx(800.0 * np.array(DIRECTIONS['east']))


# -- lying, standing up, being knocked over and blown about ---------------------------

def test_lying_and_standing_up_are_along_the_bodys_own_up():
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    body = world.get_body(prop)
    up = -np.array(DIRECTIONS['east'])

    # Placed as it would stand on a floor: on the east wall that is lying.
    assert body.toppled
    assert world.stand(prop)
    axis = rigid.qmat(world._rows.orientation[i:i + 1])[0][:, 1]
    assert float(axis @ up) == pytest.approx(1.0, abs=1e-6)
    assert not body.toppled
    # Its foot stays on the wall: never lifted along the world's y.
    assert world._rows.position[i, 1] == pytest.approx(300.0, abs=1e-6)


def test_nothing_topples_in_zero_g():
    world, field, grid = _world(_volume('down', strength=0.0))
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world._topples[_row(world, prop)] = True
    assert not world.get_body(prop).toppled
    assert world.topple(prop, (1.0, 0.0, 0.0)) is False


def test_a_blast_pushes_at_the_bodys_height_along_its_own_up():
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((INNER - HALF, 300.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    # A blast level with the crate along its own up (x), off to one side
    # across the wall: it is pushed and turned about its up, never about an
    # axis that tips it off the wall.
    world.impulse_radial((INNER - HALF, 1000.0, -300.0), 1200.0, 16000.0)
    spin = world._rows.spin[i]
    assert world._rows.velocity[i, 2] > 0.0
    assert abs(spin[1]) < 1e-9 and abs(spin[2]) < 1e-9


# -- held bodies -------------------------------------------------------------------------

def test_a_held_body_ignores_the_volume_and_takes_its_gravity_when_let_go():
    world, field, grid = _world(_volume('east'))
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    i = _row(world, prop)
    for _ in range(30):
        world.hold(prop, (0.0, 300.0, 0.0))
        field.update(TICK, grid)
        world.step(TICK)
    assert abs(world._rows.position[i, 0]) < 2.0          # held where the hands are

    world.let_go(prop)
    _run(world, field, grid, 240)
    assert world._rows.position[i, 0] == pytest.approx(INNER - HALF, abs=0.5)


# -- zero cost with no volume ------------------------------------------------------------

class _Untouchable:
    """A gravity field with no volume: ``active`` is all that may be read."""

    active = False

    def __getattr__(self, name):
        raise AssertionError('the gravity field was consulted: %s' % name)


def test_with_no_volume_the_gravity_field_is_never_consulted(monkeypatch):
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(_room_walls())
    world = Soma(grid)
    world.gravity_field = _Untouchable()
    calls = []
    real_step = rigid.step

    def spy(*args, **kwargs):
        calls.append(kwargs)
        return real_step(*args, **kwargs)

    monkeypatch.setattr(rigid, 'step', spy)
    a, brush_a = _crate((0.0, 300.0, 0.0))
    b, brush_b = _crate((100.0, 300.0, 0.0))
    world.rebuild([brush_a, brush_b])
    world.wake(a)
    world.wake(b, [50.0, 0.0, 0.0])
    for _ in range(120):
        world.step(TICK)
    world.stand(a)
    world.topple(b, (1.0, 0.0, 0.0))
    world.impulse_radial((0.0, 0.0, 0.0), 300.0, 8000.0)
    for _ in range(30):
        world.step(TICK)

    assert calls and all('gravity_vec' not in kw for kw in calls)
    # Nothing was asked of any body, and nothing was kept.
    assert np.isnan(world._rows.gravity).all()
    assert not world._gravity_known.any()


def test_with_no_volume_bodies_move_exactly_as_without_a_field():
    grid = SpatialGrid(cell_size=512.0)
    grid.populate(_room_walls())
    empty = GravityVolumes()
    empty.sync(grid)
    assert not empty.active
    worlds = [Soma(grid), Soma(grid)]
    worlds[1].gravity_field = empty
    props = []
    for world in worlds:
        a, brush_a = _crate((0.0, 300.0, 0.0))
        b, brush_b = _crate((10.0, 360.0, 5.0))
        world.rebuild([brush_a, brush_b])
        world.wake(a, [40.0, 0.0, 10.0])
        world.wake(b)
        props.append((a, b))
    for _ in range(200):
        empty.update(TICK, grid)
        for world in worlds:
            world.step(TICK)

    assert np.array_equal(worlds[0]._rows.position, worlds[1]._rows.position)
    assert np.array_equal(worlds[0]._rows.orientation, worlds[1]._rows.orientation)


def test_a_volume_pulling_as_the_world_does_leaves_the_one_gravity_path(monkeypatch):
    """Inside a volume whose gravity is the world's (down, strength 1) no body
    has its own: the step is the one-gravity step."""
    world, field, grid = _world(_volume('down'))
    calls = []
    real_step = rigid.step

    def spy(*args, **kwargs):
        calls.append(kwargs)
        return real_step(*args, **kwargs)

    monkeypatch.setattr(rigid, 'step', spy)
    prop, brush = _crate((0.0, 300.0, 0.0))
    world.rebuild([brush])
    world.wake(prop)
    _run(world, field, grid, 120)

    assert calls and all('gravity_vec' not in kw for kw in calls)
    assert _centre(world, prop)[1] == pytest.approx(HALF, abs=0.5)


# -- who a volume pulls ---------------------------------------------------------


def test_a_volume_for_the_player_only_lets_a_crate_fall_the_worlds_way():
    world, field, grid = _world(_volume('up') | {
        'gravity_affects_physics': False})
    prop, brush = _crate((0.0, 400.0, 0.0))
    world.rebuild([brush])
    world.wake(prop)
    _run(world, field, grid, 240)
    assert _centre(world, prop)[1] == pytest.approx(HALF, abs=0.5)    # on the floor
    assert world._gravity_live() is None       # no volume is there for bodies


def test_a_physics_only_volume_pulls_crates():
    world, field, grid = _world(_volume('up') | {
        'gravity_affects_player': False, 'gravity_affects_monsters': False})
    prop, brush = _crate((0.0, 400.0, 0.0))
    world.rebuild([brush])
    world.wake(prop)
    _run(world, field, grid, 240)
    assert _centre(world, prop)[1] == pytest.approx(800.0 - HALF, abs=0.5)  # ceiling


def test_a_room_of_crates_rises_settles_and_falls_back_when_gravity_is_set_down():
    """Up: every crate to the ceiling, asleep. SetGravity down (the I/O
    input): every one let go of, tumbling down to land where it will --
    on the floor or on another -- and asleep again."""
    vol = _volume('up', blend=0.5) | {'gravity_affects_player': False,
                                       'gravity_affects_monsters': False}
    world, field, grid = _world(vol)
    crates = []
    for layer, y in enumerate((HALF, 3 * HALF + 4.0)):
        for ix in range(5):
            for iz in range(5):
                x = -300.0 + ix * 150.0 + layer * 75.0
                z = -300.0 + iz * 150.0 + layer * 75.0
                crates.append(_crate((x, y, z)))
    world.rebuild([brush for _prop_, brush in crates])
    for prop, _brush in crates:
        world.wake(prop)

    _run(world, field, grid, 360)
    for prop, _brush in crates:
        assert _centre(world, prop)[1] == pytest.approx(800.0 - HALF, abs=1.0)
        assert not _awake(world, prop)

    top = {id(prop): _centre(world, prop) for prop, _brush in crates}
    turned = {id(prop): world._rows.orientation[_row(world, prop)].copy()
              for prop, _brush in crates}
    assert field.handle_input(vol, 'setgravity', 'down')
    _run(world, field, grid, 480)
    moved, spun = [], []
    for prop, _brush in crates:
        centre = _centre(world, prop)
        # On the floor, or on another crate that landed first.
        assert min(abs(centre[1] - HALF), abs(centre[1] - 3 * HALF)) < 1.5
        assert np.all(np.abs(centre[[0, 2]]) <= INNER)
        assert not _awake(world, prop)
        moved.append(np.linalg.norm((centre - top[id(prop)])[[0, 2]]))
        q = world._rows.orientation[_row(world, prop)]
        spun.append(abs(float(np.dot(q, turned[id(prop)]))) < 0.999)
    # Let go of as real crates are, not perfectly square: they tumble and
    # land somewhere of their own, not each just under where it lay.
    assert np.median(moved) > 5.0
    assert sum(spun) > len(crates) // 2


def test_falling_up_is_falling_down_mirrored():
    """Crates and barrels tilted every which way, falling in an up-volume,
    end exactly as their mirror images falling under the world's gravity (the room is
    the same top and bottom): tumbling, toppling, resting and squaring up
    all along each body's own up."""
    import math
    rng = np.random.default_rng(7)

    def quat(axis, deg):
        a = np.asarray(axis, float)
        a = a / np.linalg.norm(a)
        h = math.radians(deg) / 2.0
        return np.array([math.cos(h), *(a * math.sin(h))])

    setup = [((rng.uniform(-300, 300), rng.uniform(60, 500), rng.uniform(-300, 300)),
              quat(rng.normal(size=3), rng.uniform(5, 50))) for _ in range(16)]

    def mirror(q):                  # reflected through the xz plane
        return np.array([q[0], -q[1], q[2], -q[3]])

    def run(up):
        world, field, grid = _world(*([_volume('up')] if up else []))
        bodies = []
        for k, ((x, y, z), q) in enumerate(setup):
            centre = (x, 800.0 - y if up else y, z)
            if k % 2:                       # a barrel: a Prop that topples, round
                prop = _prop(centre, topples=True)
                body = (prop, {'pos': list(centre), 'size': [SIZE, SIZE * 1.4, SIZE],
                               '_physics_body': True, '_physics_entity': prop,
                               '_collision_mode': 'aabb'})
            else:
                body = _crate(centre)
            bodies.append((body, mirror(q) if up else q))
        world.rebuild([brush for (_p, brush), _q in bodies])
        for (prop, _b), q in bodies:
            world._rows.orientation[_row(world, prop)] = q
            world.wake(prop)
        _run(world, field, grid, 480)
        out = []
        for (prop, _b), _q in bodies:
            i = _row(world, prop)
            p = world._rows.position[i].copy()
            q = world._rows.orientation[i].copy()
            if up:
                p[1], q = 800.0 - p[1], mirror(q)
            out.append((p, q, bool(world._rows.awake[i])))
        return out

    for (pa, qa, awake_a), (pb, qb, awake_b) in zip(run(False), run(True)):
        assert pb == pytest.approx(pa, abs=1e-6)
        assert abs(float(np.dot(qa, qb))) == pytest.approx(1.0, abs=1e-9)
        assert awake_a == awake_b is False


def test_a_barrel_tipped_onto_its_rim_falls_over():
    """Pivoting on its rim is not rolling: rolling resistance must not take
    back each step's tip and stand it there for ever."""
    world, field, grid = _world()
    prop = _prop((0.0, 44.66, 0.0), topples=True)
    brush = {'pos': [0.0, 44.66, 0.0], 'size': [64.0, 64.0, 64.0], '_physics_body': True,
             '_physics_entity': prop, '_collision_mode': 'aabb'}
    world.rebuild([brush])
    world.wake(prop)
    i = _row(world, prop)
    world._rows.orientation[i] = (0.37714, 0.87858, 0.16635, -0.24122)    # 48 deg over
    _run(world, field, grid, 600)
    assert world._rows.kind[_row(world, prop)] == 1        # a cylinder
    assert _centre(world, prop)[1] == pytest.approx(32.0, abs=0.5)       # on its side
    assert not _awake(world, prop)


def test_a_physics_brush_that_topples_is_a_box_not_a_barrel():
    """A crate brush with Topples on goes over as a box: with no model it
    was taken for a barrel, and balanced on a rim no crate has."""
    from engine.physics import brush_body
    from engine.physics.rigid import BOX
    brush = brush_body.prepare({'name': 'Crate', 'pos': [0, 32, 0], 'size': [64, 64, 64],
                                'is_physics': True, 'physics_topples': True})
    world, field, grid = _world()
    world.rebuild([brush])
    world._pack()
    assert world._rows.kind[world._indices[id(brush['_physics_entity'])]] == BOX
