"""Monsters have mass, and physics can kill them (engine.monster_physics).

A walker weighs 85 kg, a flyer 45 (engine.physics.rules), from its type
alone. Bodies meet monsters by momentum, as they meet the player: a falling
or thrown body hurts by its momentum, a heavy body crushes a monster it pins
against a wall, a blast shoves a monster by STANDARD_MASS / its mass. Every
hurt goes through the monster damage path (OnDamaged, OnDeath, dead).
"""

import glm
import pytest

from engine.monster_constants import MONSTER_WALL_MARGIN
from engine.physics import rules
from engine.physics.soma import Soma
from engine.prop_entity import Prop
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
SIZE = 60.0                     # a crate's side
HALF = 96.0                     # half a walker's 192-high sprite
METRE = rules.SV_GRAVITY / 9.81  # world units


def _soma(ai, *bodies):
    """Soma over the AI's grid, with crates ``(centre, mass)``; the
    session's physics world."""
    world = Soma(ai._grid)
    brushes, entities = [], []
    for (x, y, z), mass in bodies:
        entity = Prop(pos=[x, y - SIZE / 2.0, z], properties={
            'physics_enabled': True, 'no_collision': False, 'mass': mass,
            'rotation': [0.0, 0.0, 0.0]})
        brushes.append({'pos': [x, y, z], 'size': [SIZE] * 3, '_physics_body': True,
                        '_physics_entity': entity})
        entities.append(entity)
    world.rebuild(brushes)
    ai.lt.session_runtime.physics_world = world
    return world, entities


def _run(ai, world, seconds, drive=None):
    for _ in range(int(round(seconds / TICK))):
        if drive is not None:
            drive()
        world.step(TICK)
        ai.physics.after_step(world)


def _walker(monster_factory, x=0.0, **props):
    props.setdefault('sprite_height', 2 * HALF)
    return monster_factory("Walker", (x, HALF, 0.0), awake=False, wake_on_sight=False,
                           **props)


# -- the rules -----------------------------------------------------------------

def test_the_masses_are_kilograms_beside_the_players():
    assert rules.PLAYER_MASS == 85.0
    assert rules.MONSTER_MASS == 85.0
    assert rules.FLYER_MASS == 45.0
    assert rules.push_speed(100.0, 20.0) == pytest.approx(100.0 * 85.0 / 105.0)
    assert rules.push_speed(100.0, 20.0, rules.FLYER_MASS) == pytest.approx(100.0 * 45.0 / 65.0)


def test_impact_damage_is_by_momentum_and_nothing_below_the_safe_momentum():
    assert rules.impact_damage(20.0, 100.0) == 0                 # a nudge
    assert rules.impact_damage(20.0, rules.IMPACT_SAFE_MOMENTUM / 20.0) == 0
    one_metre = (2.0 * rules.SV_GRAVITY * METRE) ** 0.5
    three_metres = (2.0 * rules.SV_GRAVITY * 3.0 * METRE) ** 0.5
    assert 0 < rules.impact_damage(20.0, one_metre) < 20         # does little
    assert rules.impact_damage(200.0, three_metres) > 400        # kills


def test_a_flyer_weighs_45_kg_and_a_walker_85(monster_factory, ai_world, flat_ground):
    walker = _walker(monster_factory)
    flyer = monster_factory("Flyer", (400.0, 300.0, 0.0), monster_type="flying")
    ai, _logic = ai_world(brushes=flat_ground, things=[walker, flyer],
                          player_pos=(5000.0, 0.0, 5000.0))
    assert ai.mass_of(walker) == 85.0 and ai.mass_of(flyer) == 45.0   # before set-up
    ai.update(TICK)
    rows = ai.table.row_of
    assert ai.table.mass[rows[id(walker)]] == 85.0
    assert ai.table.mass[rows[id(flyer)]] == 45.0
    assert 'mass' not in walker.properties and 'mass' not in flyer.properties


def test_nothing_about_mass_is_in_the_editors_monster_section():
    import inspect

    import editor.property_editor as property_editor
    import editor.things as things
    from editor.things import Monster
    assert 'mass' not in Monster().properties
    for module in (things, property_editor):
        source = inspect.getsource(module)
        for line in source.splitlines():
            low = line.lower()
            if 'monster' in low:
                assert 'mass' not in low, line


# -- blasts ----------------------------------------------------------------------

def _shoves(ai, monkeypatch):
    shoves = {}
    real = ai.knock_back

    def record(monster, dx, dz, speed):
        shoves[monster.properties['name']] = speed
        return real(monster, dx, dz, speed)
    monkeypatch.setattr(ai, 'knock_back', record)
    return shoves


def test_a_blast_shoves_a_monster_by_momentum(monster_factory, ai_world, flat_ground,
                                              monkeypatch):
    # The same size, so the same distance into the blast.
    walker = _walker(monster_factory, x=100.0, health=10000, sprite_width=128)
    flyer = monster_factory("Flyer", (-100.0, HALF, 0.0), monster_type="flying",
                            sprite_height=2 * HALF, sprite_width=128, health=10000,
                            awake=False)
    ai, logic = ai_world(brushes=flat_ground, things=[walker, flyer],
                         player_pos=(5000.0, 0.0, 5000.0))
    shoves = _shoves(ai, monkeypatch)
    force = 1000.0
    logic.explosion_runtime.blast((0.0, HALF, 0.0), 400.0, 1, force)
    # A 20 kg crate there would go at force * falloff; the walker 20/85 of
    # the actors' share of it, the flyer 20/45 -- 85/45 as fast as the walker.
    from engine.explosions import ExplosionRuntime
    (wx, wy, wz), r = logic.combat_runtime.hit_sphere(walker.pos, walker.properties)
    d = max(((wx ** 2 + (wy - HALF) ** 2 + wz ** 2) ** 0.5) - r, 0.0)
    crate_speed = force * (1.0 - d / 400.0)
    assert shoves["Walker"] == pytest.approx(
        crate_speed * ExplosionRuntime.ACTOR_PUSH * 20.0 / 85.0)
    assert shoves["Flyer"] / shoves["Walker"] == pytest.approx(85.0 / 45.0)


def test_a_blast_kills_a_monster_through_the_death_path(monster_factory, ai_world,
                                                        flat_ground, io_manager):
    walker = _walker(monster_factory, x=100.0, health=50)
    ai, logic = ai_world(brushes=flat_ground, things=[walker],
                         player_pos=(5000.0, 0.0, 5000.0))
    logic.io_manager = io_manager
    logic.explosion_runtime.blast((0.0, HALF, 0.0), 400.0, 80, 100.0)
    assert walker.properties['dead'] is True
    assert walker.properties['health'] <= 0
    assert io_manager.names().count('OnDeath') == 1
    assert 'OnDamaged' in io_manager.names()
    assert id(walker) in ai.alerts.bodies


def test_a_blast_shoves_a_flyer_85_45_as_far_as_a_walker(monster_factory, ai_world,
                                                         flat_ground):
    walker = _walker(monster_factory, x=300.0, health=10000, sprite_width=128)
    flyer = monster_factory("Flyer", (-300.0, HALF, 0.0), monster_type="flying",
                            sprite_height=2 * HALF, sprite_width=128, health=10000,
                            awake=False)
    ai, logic = ai_world(brushes=flat_ground, things=[walker, flyer],
                         player_pos=(5000.0, 0.0, 5000.0))
    ai.update(TICK)
    # No damage, so neither goes to look; hard, so the slide's end
    # (KNOCKBACK_MIN_SPEED) is a small part of it.
    logic.explosion_runtime.blast((0.0, HALF, 0.0), 800.0, 0, 3000.0)
    for _ in range(90):
        ai.update(TICK)
    assert not ai._knockback
    walked = walker.pos[0] - 300.0
    flew = -300.0 - flyer.pos[0]
    assert walked > 1.0
    assert flew / walked == pytest.approx(85.0 / 45.0, rel=0.05)


# -- bodies ----------------------------------------------------------------------

def test_a_200_kg_body_dropped_3_m_onto_a_monster_kills_it(monster_factory, ai_world,
                                                           flat_ground, io_manager):
    walker = _walker(monster_factory)
    ai, logic = ai_world(brushes=flat_ground, things=[walker],
                         player_pos=(5000.0, 0.0, 5000.0))
    logic.io_manager = io_manager
    top = 2 * HALF
    world, _ = _soma(ai, ((0.0, top + 3.0 * METRE + SIZE / 2.0, 0.0), 200.0))
    _run(ai, world, 1.5)
    assert walker.properties['dead'] is True
    assert io_manager.names().count('OnDeath') == 1
    assert ai.physics.passes > 0


def test_a_20_kg_crate_nudged_onto_a_monster_does_nothing(monster_factory, ai_world,
                                                          flat_ground, io_manager):
    walker = _walker(monster_factory)
    ai, logic = ai_world(brushes=flat_ground, things=[walker],
                         player_pos=(5000.0, 0.0, 5000.0))
    logic.io_manager = io_manager
    world, (crate,) = _soma(ai, ((0.0, 2 * HALF + SIZE / 2.0 + 2.0, 0.0), 20.0))
    _run(ai, world, 1.0)
    assert walker.properties['health'] == 100
    assert not walker.properties.get('dead')
    assert 'OnDamaged' not in io_manager.names()
    # The monster held it up: it did not fall through to the floor.
    assert world.get_body(crate).centre[1] > HALF


def test_a_20_kg_crate_dropped_1_m_does_little(monster_factory, ai_world, flat_ground):
    walker = _walker(monster_factory)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(5000.0, 0.0, 5000.0))
    world, _ = _soma(ai, ((0.0, 2 * HALF + METRE + SIZE / 2.0, 0.0), 20.0))
    _run(ai, world, 1.0)
    assert 80 <= walker.properties['health'] < 100
    assert not walker.properties.get('dead')


def _against_the_wall(monster_factory, ai_world, flat_ground, speed, health=100000):
    """A heavy crate driven at *speed* along +x into a walker standing at
    the east wall; the crate's front starts just short of the walker."""
    wall_face = 600.0
    wall = box_brush("WallE", (wall_face + 16.0, 200.0, 0.0), (32.0, 400.0, 2000.0))
    x = wall_face - MONSTER_WALL_MARGIN - 0.5
    walker = monster_factory("Walker", (x, HALF, 0.0), sprite_height=2 * HALF,
                             health=health, awake=False, wake_on_sight=False)
    ai, logic = ai_world(brushes=list(flat_ground) + [wall], things=[walker],
                         player_pos=(-5000.0, 0.0, 5000.0))
    start = x - MONSTER_WALL_MARGIN - SIZE / 2.0 - 2.0
    world, (crate,) = _soma(ai, ((start, SIZE / 2.0 + 0.5, 0.0), 1000.0))

    def drive():
        world.wake(crate, [speed, 0.0, 0.0])
    return ai, logic, world, walker, drive


def test_a_heavy_body_crushes_a_monster_against_a_wall(monster_factory, ai_world,
                                                       flat_ground, io_manager):
    ai, logic, world, walker, drive = _against_the_wall(
        monster_factory, ai_world, flat_ground, speed=60.0)
    logic.io_manager = io_manager
    _run(ai, world, 1.0, drive)
    assert walker.properties['dead'] is True
    assert walker.properties['health'] <= 100000 - rules.CRUSH_DAMAGE
    assert io_manager.names().count('OnDeath') == 1


def test_a_slow_body_does_not_crush_a_monster(monster_factory, ai_world, flat_ground):
    ai, _logic, world, walker, drive = _against_the_wall(
        monster_factory, ai_world, flat_ground, speed=Soma.CRUSH_SPEED * 0.6)
    x = walker.pos[0]
    _run(ai, world, 2.0, drive)
    assert not walker.properties.get('dead')
    assert walker.properties['health'] == 100000
    assert walker.pos[0] == pytest.approx(x)            # nowhere to go


def test_a_heavy_body_shoves_a_monster_with_room_to_go(monster_factory, ai_world,
                                                       flat_ground):
    walker = _walker(monster_factory, health=100000)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(-5000.0, 0.0, 5000.0))
    start = -MONSTER_WALL_MARGIN - SIZE / 2.0 - 2.0
    world, (crate,) = _soma(ai, ((start, SIZE / 2.0 + 0.5, 0.0), 1000.0))
    _run(ai, world, 1.0, lambda: world.wake(crate, [60.0, 0.0, 0.0]))
    assert not walker.properties.get('dead')
    assert walker.pos[0] > 20.0


def test_a_monster_walking_into_a_crate_pushes_it_by_momentum(monster_factory, ai_world,
                                                              flat_ground):
    walker = _walker(monster_factory)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(-5000.0, 0.0, 5000.0))
    world, (crate,) = _soma(ai, ((MONSTER_WALL_MARGIN + SIZE / 2.0 + 1.0, SIZE / 2.0, 0.0),
                                 20.0))
    ai.update(TICK)
    world.step(TICK)
    ai.physics.after_step(world)
    walker.pos = [walker.pos[0] + 3.0, walker.pos[1], walker.pos[2]]   # 90 u/s
    ai.update(TICK)                 # the AI's tick: the table has it there
    world.step(TICK)
    ai.physics.after_step(world)
    vx = world.get_body(crate).velocity[0]
    assert vx == pytest.approx(rules.push_speed(3.0 / TICK, 20.0, 85.0), rel=0.05)


def test_a_body_the_player_dropped_is_the_players_to_blame(monster_factory, ai_world,
                                                           flat_ground, monkeypatch):
    sources = []
    walker = _walker(monster_factory, health=1000)
    ai, logic = ai_world(brushes=flat_ground, things=[walker],
                         player_pos=(700.0, 0.0, 0.0))
    real = ai._apply_monster_damage

    def record(victim, damage, attacker=None, source=None):
        sources.append(source)
        return real(victim, damage, attacker=attacker, source=source)
    monkeypatch.setattr(ai, '_apply_monster_damage', record)
    centre = (0.0, 2 * HALF + METRE + SIZE / 2.0, 0.0)
    world, (crate,) = _soma(ai, (centre, 60.0))
    world.hold(crate, crate.pos)                    # picked up ...
    world.let_go(crate)                             # ... and dropped
    _run(ai, world, 1.0)
    assert sources == [(700.0, 0.0, 0.0)]           # it looks to the player
    assert walker.properties['awake'] is True


def test_a_body_the_player_pushed_into_a_monster_is_the_players_to_blame(
        monster_factory, ai_world, flat_ground, monkeypatch):
    import numpy as np

    from engine.player import Player
    sources = []
    walker = _walker(monster_factory, health=1000)
    ai, logic = ai_world(brushes=flat_ground, things=[walker],
                         player_pos=(-300.0, 50.0, 0.0))
    real = ai._apply_monster_damage

    def record(victim, damage, attacker=None, source=None):
        sources.append(source)
        return real(victim, damage, attacker=attacker, source=source)
    monkeypatch.setattr(ai, '_apply_monster_damage', record)
    crate_x = -MONSTER_WALL_MARGIN - SIZE / 2.0 - 5.0
    world, (crate,) = _soma(ai, ((crate_x, SIZE / 2.0, 0.0), 60.0))
    player = Player(0.0, 0.0)
    player.pos = glm.vec3(crate_x - SIZE / 2.0 - 25.0 - 1.0, 50.0, 0.0)
    player.velocity = glm.vec3(300.0, 0.0, 0.0)
    player.width, player.height, player.depth = 50.0, 100.0, 50.0
    player.angle = np.pi / 2.0
    world.step(TICK, player)                        # the player walks into it
    assert world._blame[world._indices[id(crate)]]
    assert world.get_body(crate).velocity[0] > 100.0
    logic.player_runtime.player.pos = glm.vec3(player.pos)
    _run(ai, world, 1.0)
    assert len(sources) == 1
    assert sources[0] == pytest.approx(tuple(player.pos))   # it looks to the player
    assert walker.properties['health'] < 1000


def test_a_body_nobody_set_going_is_nobodys_to_blame(monster_factory, ai_world,
                                                     flat_ground, monkeypatch):
    sources = []
    walker = _walker(monster_factory, health=1000)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(700.0, 0.0, 0.0))
    real = ai._apply_monster_damage

    def record(victim, damage, attacker=None, source=None):
        sources.append(source)
        return real(victim, damage, attacker=attacker, source=source)
    monkeypatch.setattr(ai, '_apply_monster_damage', record)
    world, _ = _soma(ai, ((0.0, 2 * HALF + METRE + SIZE / 2.0, 0.0), 60.0))
    _run(ai, world, 1.0)
    assert len(sources) == 1
    assert sources[0] != (700.0, 0.0, 0.0)
    assert sources[0][1] > 2 * HALF                 # where the body was


def test_a_body_at_rest_forgets_who_set_it_going(monster_factory, ai_world, flat_ground):
    ai, _logic = ai_world(brushes=flat_ground, things=[], player_pos=(700.0, 0.0, 0.0))
    world, (crate,) = _soma(ai, ((1000.0, SIZE / 2.0 + 20.0, 0.0), 20.0))
    world.hold(crate, crate.pos)
    world.let_go(crate)
    row = world._indices[id(crate)]
    assert world._blame[row]
    for _ in range(int(5.0 / TICK)):
        world.step(TICK)
    assert not world.get_body(crate).awake
    assert not world._blame[row]


# -- cost ------------------------------------------------------------------------

def test_a_map_without_monsters_does_no_work(ai_world, flat_ground):
    ai, _logic = ai_world(brushes=flat_ground, things=[], player_pos=(0.0, 0.0, 0.0))
    world, _ = _soma(ai, ((0.0, 500.0, 0.0), 200.0))
    _run(ai, world, 1.0)
    assert ai.physics.passes == 0 and ai.physics.pairs_met == 0


def test_a_map_without_bodies_does_no_work(monster_factory, ai_world, flat_ground):
    walker = _walker(monster_factory)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(5000.0, 0.0, 5000.0))
    world, _ = _soma(ai)
    for _ in range(30):
        walker.pos = [walker.pos[0] + 3.0, walker.pos[1], walker.pos[2]]
        world.step(TICK)
        ai.physics.after_step(world)
    assert ai.physics.passes == 0


def test_bodies_far_from_any_monster_meet_none(monster_factory, ai_world, flat_ground):
    walker = _walker(monster_factory)
    ai, _logic = ai_world(brushes=flat_ground, things=[walker],
                          player_pos=(5000.0, 0.0, 5000.0))
    world, _ = _soma(ai, ((2000.0, 500.0, 0.0), 200.0))
    _run(ai, world, 1.0)
    assert ai.physics.passes > 0                  # a body was moving ...
    assert ai.physics.pairs_met == 0              # ... near no monster


# -- flyers ----------------------------------------------------------------------

def test_a_living_flyer_in_mid_air_does_not_fall(monster_factory, ai_world, flat_ground):
    flyer = monster_factory("Flyer", (0.0, 400.0, 0.0), monster_type="flying",
                            sprite_height=160, awake=False, wake_on_sight=False)
    ai, _logic = ai_world(brushes=flat_ground, things=[flyer],
                          player_pos=(5000.0, 0.0, 5000.0))
    for dense in (True, False):
        ai.DENSE_UPDATE = dense
        for _ in range(30):
            ai.update(TICK)
    assert flyer.pos[1] == pytest.approx(400.0)


@pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
def test_a_flyer_killed_in_mid_air_falls_to_the_floor(monster_factory, ai_world,
                                                      flat_ground, dense):
    flyer = monster_factory("Flyer", (0.0, 400.0, 0.0), monster_type="flying",
                            sprite_height=160, awake=False, wake_on_sight=False)
    ai, _logic = ai_world(brushes=flat_ground, things=[flyer],
                          player_pos=(5000.0, 0.0, 5000.0))
    ai.DENSE_UPDATE = dense
    ai.update(TICK)
    ai._apply_monster_damage(flyer, 1000)
    assert flyer.properties['dead'] is True
    for _ in range(int(3.0 / TICK)):
        ai.update(TICK)
    assert flyer.pos[1] == pytest.approx(80.0, abs=1.0)


def test_a_flyer_killed_by_a_dropped_body_falls_to_the_floor(monster_factory, ai_world,
                                                             flat_ground):
    flyer = monster_factory("Flyer", (0.0, 400.0, 0.0), monster_type="flying",
                            sprite_height=160, awake=False, wake_on_sight=False)
    ai, _logic = ai_world(brushes=flat_ground, things=[flyer],
                          player_pos=(5000.0, 0.0, 5000.0))
    ai.update(TICK)
    world, _ = _soma(ai, ((0.0, 480.0 + 3.0 * METRE + SIZE / 2.0, 0.0), 200.0))
    for _ in range(int(3.0 / TICK)):
        world.step(TICK)
        ai.physics.after_step(world)
        ai.update(TICK)
    assert flyer.properties['dead'] is True
    assert flyer.pos[1] == pytest.approx(80.0, abs=1.0)


def test_in_a_sideways_gravity_a_dead_flyer_falls_sideways(request):
    from editor.editor_state import EditorState
    from editor.things import Monster
    from engine.logic_thread import LogicThread
    from engine.monster_ai import MonsterAI
    from engine.player import Player
    from engine.spatial_grid import SpatialGrid
    from engine.threaded_game_state import ThreadedGameState
    from tests.helpers.worlds import make_thing

    east, ceiling = 768.0, 768.0
    brushes = [
        box_brush("Floor", (0, -16, 0), (1600, 32, 1600)),
        box_brush("Ceiling", (0, ceiling + 16, 0), (1600, 32, 1600)),
        box_brush("WallE", (east + 16, ceiling / 2, 0), (32, ceiling, 1600)),
        box_brush("WallW", (-east - 16, ceiling / 2, 0), (32, ceiling, 1600)),
        box_brush("Chamber", (0, ceiling / 2, 0), (2 * east, ceiling, 2 * east),
                  is_gravity_volume=True, gravity_direction="east",
                  gravity_strength=1.0, gravity_blend_time=0.0),
    ]
    flyer = make_thing(Monster, "Flyer", (0.0, 300.0, 0.0), monster_type="flying",
                       sprite_height=160, awake=False, wake_on_sight=False, health=100)
    state = EditorState()
    state.brushes, state.things = brushes, [flyer]
    logic = LogicThread(ThreadedGameState(), state)
    request.addfinalizer(logic.stop)
    logic.player_runtime.player = Player(0.0, 0.0)
    logic.player_runtime.player.pos = glm.vec3(5000.0, 50.0, 5000.0)
    logic.world_runtime.build_entity_caches()
    ai = MonsterAI(logic)
    logic.monster_ai = ai
    grid = SpatialGrid()
    grid.populate(brushes)
    ai.set_spatial_grid(grid)
    logic.session_runtime.spatial_grid = grid
    logic.gravity_runtime.update(0.0, grid)
    for _ in range(10):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)
    assert flyer.pos[0] == pytest.approx(0.0) and flyer.pos[1] == pytest.approx(300.0)
    ai._apply_monster_damage(flyer, 1000)
    for _ in range(int(3.0 / TICK)):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)
    assert flyer.pos[0] == pytest.approx(east - 80.0, abs=1.0)    # down on the east wall
    assert flyer.pos[1] == pytest.approx(300.0, abs=1.0)


def test_a_saved_falling_corpse_keeps_falling(monster_factory, ai_world, flat_ground):
    """A save drops a corpse's fall speed (savegame's transient keys): loaded,
    the corpse is dead in mid-air and falls on from rest."""
    from engine import savegame
    flyer = monster_factory("Flyer", (0.0, 400.0, 0.0), monster_type="flying",
                            sprite_height=160, awake=False, wake_on_sight=False)
    ai, _logic = ai_world(brushes=flat_ground, things=[flyer],
                          player_pos=(5000.0, 0.0, 5000.0))
    ai.update(TICK)
    ai._apply_monster_damage(flyer, 1000)
    for _ in range(3):
        ai.update(TICK)
    assert flyer.pos[1] < 400.0 and flyer.pos[1] > 100.0
    assert '_vel_y' in savegame._TRANSIENT_THING_KEYS
    flyer.properties.pop('_vel_y', None)          # as loaded
    for _ in range(int(3.0 / TICK)):
        ai.update(TICK)
    assert flyer.pos[1] == pytest.approx(80.0, abs=1.0)


# -- under a sideways gravity ----------------------------------------------------

EAST = 768.0                    # the east wall's face; the room is 768 high
TALL = 200.0                    # half a 400-high sprite: tall along its up


def _east_room(monster_factory, ai_world, health=100000):
    """A walker stood on the east wall of a room whose gravity volume pulls
    east: its up is -x, its floor the wall, its feet at x = EAST. Its box,
    400 along x and 200 across, is not the upright one (200 x 400 x 200)."""
    room = [
        box_brush("Floor", (0, -16, 0), (1600, 32, 1600)),
        box_brush("Ceiling", (0, EAST + 16, 0), (1600, 32, 1600)),
        box_brush("WallE", (EAST + 16, EAST / 2, 0), (32, EAST, 1600)),
        box_brush("WallW", (-EAST - 16, EAST / 2, 0), (32, EAST, 1600)),
        box_brush("WallN", (0, EAST / 2, EAST + 16), (1600, EAST, 32)),
        box_brush("WallS", (0, EAST / 2, -EAST - 16), (1600, EAST, 32)),
        box_brush("Chamber", (0, EAST / 2, 0), (2 * EAST, EAST, 2 * EAST),
                  is_gravity_volume=True, gravity_direction="east",
                  gravity_strength=1.0, gravity_blend_time=0.0),
    ]
    walker = monster_factory("Walker", (0.0, 300.0, 0.0), sprite_height=2 * TALL,
                             health=health, awake=False, wake_on_sight=False,
                             non_hostile=True)
    ai, logic = ai_world(brushes=room, things=[walker], player_pos=(5000.0, 50.0, 5000.0))
    grid = ai._grid
    logic.session_runtime.spatial_grid = grid
    logic.gravity_runtime.update(0.0, grid)
    for _ in range(int(2.5 / TICK)):
        logic.gravity_runtime.update(TICK, grid)
        ai.update(TICK)
    row = ai.table.row_of[id(walker)]
    assert ai.table.g_active[row] and walker.properties.get('_sprite_up') == 5   # -x
    assert walker.pos[0] == pytest.approx(EAST - TALL, abs=1.0)
    assert walker.pos[1] == pytest.approx(300.0, abs=1.0)
    return ai, logic, walker


def _east_soma(ai, logic, *bodies):
    """:func:`_soma`, its bodies falling by the room's volume (as the
    session hands Soma the volumes)."""
    world, entities = _soma(ai, *bodies)
    world.gravity_field = logic.gravity_runtime
    return world, entities


def test_in_a_sideways_gravity_a_heavy_body_crushes_a_monster_against_its_floor(
        monster_factory, ai_world, io_manager):
    # Driven east -- down the walker's up -- onto its head, the crate pins it
    # against the wall it stands on. (The upright box's top end stops 100
    # short of the wall: the crate would only shove it into the wall.)
    ai, logic, walker = _east_room(monster_factory, ai_world)
    logic.io_manager = io_manager
    start = EAST - 2 * TALL - SIZE / 2.0 - 2.0
    world, (crate,) = _east_soma(ai, logic, ((start, 300.0, 0.0), 1000.0))
    _run(ai, world, 1.0, lambda: world.wake(crate, [60.0, 0.0, 0.0]))
    assert walker.properties['dead'] is True
    assert walker.properties['health'] <= 100000 - rules.CRUSH_DAMAGE
    assert io_manager.names().count('OnDeath') == 1


def test_in_a_sideways_gravity_a_body_hits_the_monsters_box_along_its_up(
        monster_factory, ai_world):
    # The crate crosses the walker's head end, 150 out from the wall: clear
    # of the upright box (which ends 300 out), inside the sideways one.
    ai, logic, walker = _east_room(monster_factory, ai_world, health=1000)
    x = EAST - 350.0
    world, (crate,) = _east_soma(ai, logic, ((x, 300.0, -(TALL / 2.0 + SIZE / 2.0 + 5.0)),
                                             20.0))
    world.wake(crate, [0.0, 0.0, 600.0])
    _run(ai, world, 1.0)
    assert ai.physics.pairs_met > 0
    assert walker.properties['health'] < 1000             # 20 kg at 600 u/s hurts
    # Knocked back across its floor (the wall), not off it.
    assert walker.pos[2] > 5.0
    assert walker.pos[0] == pytest.approx(EAST - TALL, abs=1.0)


def test_in_a_sideways_gravity_a_heavy_body_shoves_a_walker_along_its_wall(
        monster_factory, ai_world):
    # A heavy crate on the wall the walker stands on, driven up the wall
    # (+y) into it: the walker gives way up the wall, staying on it.
    ai, logic, walker = _east_room(monster_factory, ai_world)
    start = 300.0 - MONSTER_WALL_MARGIN - SIZE / 2.0 - 2.0
    world, (crate,) = _east_soma(ai, logic, ((EAST - SIZE / 2.0 - 0.5, start, 0.0), 1000.0))
    _run(ai, world, 1.0, lambda: world.wake(crate, [0.0, 60.0, 0.0]))
    assert not walker.properties.get('dead')
    assert walker.pos[1] > 330.0
    assert walker.pos[0] == pytest.approx(EAST - TALL, abs=1.0)
    assert walker.pos[2] == pytest.approx(0.0, abs=1.0)


def test_in_a_sideways_gravity_a_200_kg_body_dropped_onto_a_monster_kills_it(
        monster_factory, ai_world, io_manager, monkeypatch):
    # Dropped 3 m "above" the walker's head along its up, it falls east by
    # the volume and kills it as it lands on its head.
    ai, logic, walker = _east_room(monster_factory, ai_world, health=100)
    logic.io_manager = io_manager
    sources = []
    real = ai._apply_monster_damage

    def record(victim, damage, attacker=None, source=None):
        sources.append(source)
        return real(victim, damage, attacker=attacker, source=source)
    monkeypatch.setattr(ai, '_apply_monster_damage', record)
    head = EAST - 2 * TALL
    world, _ = _east_soma(ai, logic, ((head - 3.0 * METRE - SIZE / 2.0, 300.0, 0.0), 200.0))
    _run(ai, world, 1.5)
    assert walker.properties['dead'] is True
    assert io_manager.names().count('OnDeath') == 1
    # Nobody to blame: the source is where the body was -- at its head.
    assert len(sources) == 1 and sources[0][0] < head
