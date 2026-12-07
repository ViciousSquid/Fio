"""Physics bodies meet the bots, flyers resupply through the air, and bot
matches capture.

Real Fio sessions throughout: LogicThread, Soma, Player physics, the
SpatialGrid, the bundled arenas.
"""
import glm
import pytest

from engine.physics import rules
from engine.prop_entity import Prop
from plugins.deathmatch.entities import (
    DeathmatchBot, DeathmatchFlag, DeathmatchNode, DeathmatchSettings, DeathmatchSpawn)
from plugins.deathmatch.tests.test_deathmatch import brush, place
from plugins.deathmatch.tests.test_fctf import WALL, quiet, start

pytestmark = pytest.mark.qt

TICK = 1 / 60
SIZE = 60.0
METRE = rules.SV_GRAVITY / 9.81


# ---------------------------------------------------------------------------
# Physics bodies and bots (engine.monster_physics, registered actors)
# ---------------------------------------------------------------------------

def dm_things(**settings):
    props = dict(game_type="deathmatch", frag_limit=0, spawn_protection=0)
    props.update(settings)
    return [DeathmatchSettings(properties=props),
            DeathmatchBot([0, 0, 0], {"name": "Target"}),
            DeathmatchSpawn([0, 0, 0]), DeathmatchSpawn([1500, 0, 1500])]


def crates(logic, *bodies):
    """Crates ``(centre, kg)`` in the session's own physics world."""
    world = logic.session_runtime.physics_world
    brushes, entities = [], []
    for (x, y, z), mass in bodies:
        entity = Prop(pos=[x, y - SIZE / 2.0, z], properties={
            'physics_enabled': True, 'no_collision': False, 'mass': mass,
            'rotation': [0.0, 0.0, 0.0]})
        brushes.append({'pos': [x, y, z], 'size': [SIZE] * 3, '_physics_body': True,
                        '_physics_entity': entity})
        entities.append(entity)
    world.rebuild(brushes)
    return world, entities


@pytest.fixture
def target():
    logic, session, stop = start(dm_things())
    bot = next(f for f in session.fighters.values() if f.entity is not None)
    human = session.fighters["player"]
    place(human, [-1500, 0, -1500])
    place(bot, [0, 0, 0])
    quiet(bot)
    yield logic, session, human, bot
    stop()


def hold_still(session, bot, feet, seconds, until=None):
    """Tick the real play loop with the bot standing at *feet* (its own
    roaming is not under test here)."""
    for _ in range(int(round(seconds / TICK))):
        if bot.alive:
            bot.actor.pos = glm.vec3(feet) + glm.vec3(0, bot.actor.height / 2, 0)
            bot.actor.velocity = glm.vec3(0)
            session.sync_entity_position(bot)
        session.logic._tick_play_mode(TICK)
        if until is not None and until():
            return


def test_bots_are_registered_physics_actors_and_cost_nothing_without_bodies(target):
    logic, session, human, bot = target
    meet = logic.monster_ai.physics
    assert meet.actors is session
    assert not logic.session_runtime.physics_world.has_bodies()
    passes = meet.passes
    hold_still(session, bot, (0, 0, 0), 0.5)
    assert meet.passes == passes and meet._claims is None    # never even asked
    assert session.physics_traits(bot)[:2] == (85.0, 0.0)


def test_a_heavy_body_the_player_dropped_kills_a_bot_and_credits_the_player(target):
    logic, session, human, bot = target
    top = bot.entity.properties["sprite_height"]
    world, (crate,) = crates(logic, ((0.0, top + 3 * METRE + SIZE / 2, 0.0), 200.0))
    world.hold(crate, crate.pos)                     # the player picked it up ...
    world.let_go(crate)                              # ... and dropped it
    hold_still(session, bot, (0, 0, 0), 1.5, until=lambda: not bot.alive)
    assert not bot.alive and bot.deaths == 1
    assert human.frags == 1 and bot.frags == 0
    assert any(text == f"You > {bot.name}" for _at, text in session.feed)
    assert logic.monster_ai.physics.passes > 0


def test_a_body_nobody_set_going_is_a_world_death(target):
    logic, session, human, bot = target
    top = bot.entity.properties["sprite_height"]
    crates(logic, ((0.0, top + 3 * METRE + SIZE / 2, 0.0), 200.0))
    hold_still(session, bot, (0, 0, 0), 1.5, until=lambda: not bot.alive)
    assert not bot.alive and human.frags == 0 and bot.frags == -1
    assert any(text == f"World > {bot.name}" for _at, text in session.feed)


def test_a_slow_crate_nudges_a_bot_without_harm(target):
    logic, session, human, bot = target
    half = bot.actor.width / 2
    start_x = -half - SIZE / 2 - 4.0
    world, (crate,) = crates(logic, ((start_x, SIZE / 2 + 0.5, 0.0), 20.0))
    world.wake(crate, [150.0, 0.0, 0.0])            # 3000 kg u/s: under the safe momentum
    pushed = 0.0
    for _ in range(30):
        bot.actor.velocity = glm.vec3(0)
        logic._tick_play_mode(TICK)
        pushed = max(pushed, bot.actor.velocity.x)
        if pushed > 0:
            break
    assert pushed > 0.0                              # momentum shared: it gives way
    assert pushed < 150.0 * 20 / (20 + 85) + 1e-6   # by the 85 kg walker's share
    assert bot.alive and bot.entity.properties["health"] == 100 and bot.deaths == 0


def test_a_bot_walking_into_a_crate_pushes_it_and_is_to_blame(target):
    logic, session, human, bot = target
    half = bot.actor.width / 2
    world, (crate,) = crates(logic, ((half + SIZE / 2 + 1.0, SIZE / 2, 0.0), 20.0))
    hold_still(session, bot, (0, 0, 0), 2 * TICK)
    hold_still(session, bot, (4, 0, 0), 3 * TICK)   # walks into it, one step
    assert world.get_body(crate).velocity[0] > 50.0
    assert session._pushed_bodies[id(crate)][0] == bot.key
    # What that crate hurts while the push is fresh is the bot's doing.
    session.add_bot("Victim")
    victim = next(f for f in session.fighters.values() if f.name == "Victim")
    victim.protected_until = 0
    assert session.physics_hurt(victim, 500, False, crate)
    assert bot.frags == 1 and any(text == f"{bot.name} > Victim" for _at, text in session.feed)


def test_a_flyer_weighs_45_kg_to_bodies(fctf_bodies):
    logic, session, red = fctf_bodies
    assert session.physics_traits(red)[:2] == (45.0, 1.0)


@pytest.fixture
def fctf_bodies():
    from plugins.deathmatch.tests.test_fctf import fctf_things
    logic, session, stop = start(fctf_things(), [WALL])
    red = next(f for f in session.fighters.values() if f.name == "Red Flyer")
    yield logic, session, red
    stop()


# ---------------------------------------------------------------------------
# Flyers resupply by the flight graph
# ---------------------------------------------------------------------------

def test_a_damaged_flyer_flies_to_a_health_pickup_no_walker_can_reach(fctf_bodies):
    from plugins.deathmatch.tests.test_deathmatch import pickup
    logic, session, red = fctf_bodies
    session.remove_bot("Blue Flyer")
    # A sheer pillar, 600 high, with no way up but the air.
    logic.editor_state.brushes.append(brush([-900, 300, 900], [240, 600, 240]))
    logic.collision_runtime.refresh_collision_brushes_cache()
    logic.session_runtime.spatial_grid.populate(logic.editor_state.brushes)
    prop = pickup(logic, [-900, 650, 900], collect_type="health", collect_value=50)
    assert not session.nav.route((-500, 0, 400), (-900, 600, 900), session.walkable)
    place(red, [-500, 600, 400])                 # in the air, the pickup in view
    red.entity.properties["health"] = 20
    modes = set()
    for _ in range(60 * 12):
        session.step(TICK)
        modes.add(red.mode)
        if prop.properties.get("collect_collected"):
            break
    assert "resupply" in modes
    assert prop.properties.get("collect_collected"), (session.feet(red), red.mode)
    assert red.entity.properties["health"] == 70


# ---------------------------------------------------------------------------
# Free-running bot matches capture
# ---------------------------------------------------------------------------

def free_match(name, game_type, extra=()):
    """A headless bot match on the bundled arena *name*: the human watches
    as a spectator, *extra* ``(name, team)`` bots join, the map's own seed."""
    import json
    from pathlib import Path

    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.player import Player
    from engine.threaded_game_state import ThreadedGameState
    from plugins.manager import get_manager, load_plugins
    data = json.loads((Path(__file__).parents[1] / name).read_text())
    settings = next(t for t in data["things"] if t["type"] == "deathmatchsettings")
    settings["properties"].update(game_type=game_type, time_limit=0)
    state = EditorState()
    state.load_from_data(data)
    load_plugins()
    manager = get_manager()
    plugin = manager.find_plugin("deathmatch")
    was = plugin.enabled
    manager.set_enabled(plugin, True)
    logic = LogicThread(ThreadedGameState(), state)
    start_pos = next(t for t in data["things"] if t["type"] == "playerstart")["pos"]
    logic.player_runtime.player = Player(start_pos[0], start_pos[2])
    logic.session_runtime.apply_play_mode(True)
    session = plugin._sessions[logic]
    session.spectators.set(session.fighters["player"], True)
    for bot_name, team in extra:
        session.add_bot(bot_name, "normal", team)

    def stop():
        logic.session_runtime.apply_play_mode(False)
        logic.stop()
        manager.set_enabled(plugin, was)
    return logic, session, stop


def first_capture(logic, session, seconds):
    """Simulated seconds to the first capture, or None within *seconds*."""
    for _ in range(int(seconds * 60)):
        logic._tick_play_mode(TICK)
        if any(session.game.scores.values()):
            return session.clock
    return None


@pytest.mark.slow
def test_a_seeded_4v4_fctf_bot_match_on_space_captures_within_a_minute():
    # Space's own seed: a flyer's run to the enemy flag and home again takes
    # about a minute, and this seed's first capture is that one clean run.
    logic, session, stop = free_match("Space_Arena.json", "fctf",
                                      [("Extra Red", "red"), ("Extra Blue", "blue")])
    try:
        bots = [f for f in session.fighters.values() if f.entity is not None]
        assert len(bots) == 8 and sorted(f.team for f in bots) == ["blue"] * 4 + ["red"] * 4
        assert all(f.fly for f in bots)
        assert first_capture(logic, session, 60) is not None, dict(session.game.scores)
    finally:
        stop()


def test_a_seeded_match_plays_the_same_twice():
    # Bots added in the match get random ids: roles and flag contacts go by
    # join order, so a seed replays the same match.
    def run():
        logic, session, stop = free_match("Space_Arena.json", "fctf",
                                          [("Extra Red", "red"), ("Extra Blue", "blue")])
        try:
            for _ in range(240):
                logic._tick_play_mode(TICK)
            return [(f.name, tuple(round(float(v), 3) for v in f.actor.pos))
                    for f in session.fighters.values() if f.entity is not None]
        finally:
            stop()
    assert run() == run()


def test_a_bot_stood_on_a_wall_meets_bodies_along_its_own_up():
    from plugins.deathmatch.tests.test_fctf import volume
    things = [DeathmatchSettings(properties=dict(frag_limit=0, spawn_protection=0)),
              DeathmatchBot([250, 0, 0], {"name": "Climber"}), DeathmatchSpawn([0, 0, -2000])]
    wall = brush([420, 500, 0], [80, 1000, 2000])
    zone = volume("Sideways", (230, 500, 0), (300, 1000, 2000), "east")
    logic, session, stop = start(things, [wall, zone])
    try:
        bot = next(f for f in session.fighters.values() if f.entity is not None)
        quiet(bot)
        place(session.fighters["player"], [-2000, 0, -2000])
        place(bot, [300, 300, 0])
        for _ in range(240):
            session.step(TICK)
            if bot.actor.gravity_frame is not None and bot.actor.on_ground:
                break
        assert bot.actor.gravity_frame.down == (1.0, 0.0, 0.0)
        assert session.physics_axes([bot]) == [5]          # SPRITE_UPS[5]: -x, off the wall
        # A heavy body driven along its down pins it to its floor, the wall.
        centre = session.centre(bot)
        world, (crate,) = crates(logic, ((centre[0] - 160, centre[1], centre[2]), 400.0))
        for _ in range(60):
            world.wake(crate, [500.0, 0.0, 0.0])
            logic._tick_play_mode(TICK)
            if not bot.alive:
                break
        assert not bot.alive and bot.deaths == 1
    finally:
        stop()
