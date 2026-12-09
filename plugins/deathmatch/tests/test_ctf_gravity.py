"""CTF bots: stuck sidesteps, explosions, footsteps; gravity volumes; the LAN
gravity frame; and maps from the removed Flying Capture the Flag mode.

Real Fio sessions throughout: LogicThread, Player physics, the SpatialGrid,
gravity volumes, loopback sockets for LAN.
"""
import json
import math

import glm
import pytest

from editor.editor_state import EditorState
from engine.logic_thread import LogicThread
from engine.player import Player
from engine.threaded_game_state import ThreadedGameState
from plugins.manager import get_manager, load_plugins
from plugins.deathmatch.entities import (
    DeathmatchBot, DeathmatchFlag, DeathmatchNode, DeathmatchSettings, DeathmatchSpawn)
from plugins.deathmatch.network_game import RetiredMode, clean_snapshot, handshake
from plugins.deathmatch.tests.test_deathmatch import brush, place
from plugins.deathmatch.tests.test_lan import linked  # noqa: F401

pytestmark = pytest.mark.qt


def start(things, brushes=(), player=(0, 0, -1500)):
    """A real session on a flat floor plus *brushes* and *things*."""
    load_plugins()
    manager = get_manager()
    plugin = manager.find_plugin("deathmatch")
    was = plugin.enabled
    manager.set_enabled(plugin, True)
    state = EditorState()
    state.brushes = [brush([0, -25, 0], [6000, 50, 6000]), *brushes]
    state.things = list(things)
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(player[0], player[2])
    logic.session_runtime.apply_play_mode(True)
    session = plugin._sessions[logic]

    def stop():
        logic.session_runtime.apply_play_mode(False)
        logic.stop()
        manager.set_enabled(plugin, was)
    return logic, session, stop


def ctf_things(**settings):
    props = dict(game_type="ctf", frag_limit=0, spawn_protection=0, capture_limit=3)
    props.update(settings)
    return [DeathmatchSettings(properties=props),
            DeathmatchBot([-450, 0, 0], {"name": "Red Bot", "team": "red"}),
            DeathmatchBot([450, 0, 0], {"name": "Blue Bot", "team": "blue"}),
            DeathmatchFlag([-500, 0, 0], {"team": "red"}),
            DeathmatchFlag([500, 0, 0], {"team": "blue"}),
            DeathmatchSpawn([-600, 0, 0], {"team": "red"}),
            DeathmatchSpawn([600, 0, 0], {"team": "blue"}),
            DeathmatchSpawn([0, 0, -1500], {"team": "any"}),
            DeathmatchNode([-500, 0, 0], {"name": "RedGround", "links": "Mid"}),
            DeathmatchNode([0, 0, 0], {"name": "Mid", "links": "RedGround,BlueGround"}),
            DeathmatchNode([500, 0, 0], {"name": "BlueGround", "links": "Mid"})]


@pytest.fixture
def ctf():
    logic, session, stop = start(ctf_things())
    red = next(f for f in session.fighters.values() if f.name == "Red Bot")
    blue = next(f for f in session.fighters.values() if f.name == "Blue Bot")
    human = session.fighters["player"]
    place(human, [0, 0, -2500])
    yield logic, session, human, red, blue
    stop()


def quiet(*bots):
    """No perception or shooting: the run is the routing alone."""
    for bot in bots:
        bot.think_at = bot.fire_at = bot.memory_until = 1e9


def test_a_stuck_walker_sidesteps_across_its_way(ctf):
    logic, session, human, red, blue = ctf
    red.actor.angle = 0.0                  # wants +Z
    for _ in range(40):
        session.track_stuck(red, 1 / 60, True)
    way = red.sidestep["way"]
    assert abs(way[2]) < 1e-6 and abs(abs(way[0]) - 1) < 1e-6   # across +Z
    assert session.clock < red.escape_until and not red.route
    first = red.sidestep["side"]
    for _ in range(40):
        session.track_stuck(red, 1 / 60, True)
    assert red.sidestep["side"] != first   # a blocked sidestep turns to the other side


def test_explosions_hurt_and_shove_bots_by_their_mass(ctf):
    from engine.physics.rules import MONSTER_MASS, STANDARD_MASS
    logic, session, human, red, blue = ctf
    place(red, [-800, 0, 0])
    place(blue, [800, 0, 0])
    logic.explosion_runtime.blast((-900, 40, 0), 300, 30, 400)
    logic.explosion_runtime.blast((700, 40, 0), 300, 30, 400)
    assert red.entity.properties["health"] < 100 and blue.entity.properties["health"] < 100
    assert red.actor.velocity.x > 0 and blue.actor.velocity.x > 0
    # Both 85 kg walkers, both 100 units from their blast: the same shove,
    # the speed the blast gives the standard body scaled by 20/85.
    assert session.mass(red) == session.mass(blue) == MONSTER_MASS
    assert blue.actor.velocity.x == pytest.approx(red.actor.velocity.x, rel=1e-3)
    falloff = 1.0 - 100.0 / 300.0
    push = 400 * logic.explosion_runtime.ACTOR_PUSH * falloff * STANDARD_MASS / MONSTER_MASS
    assert red.actor.velocity.x == pytest.approx(push, rel=1e-3)


def test_footsteps_are_heard_round_an_open_corner_only(ctf):
    logic, session, human, red, blue = ctf
    place(human, [-800, 0, 600])
    human.actor.on_ground = True
    human.actor.velocity = glm.vec3(250, 0, 0)
    session.footsteps(human, 1 / 60)
    assert session.noises[-1][4] == "footsteps"
    place(blue, [-800, 0, 900], angle=0)    # faces away, 300 away: in reach
    blue.memory_until = 0
    session.perceive(blue)
    assert blue.heard is not None and blue.heard["kind"] == "footsteps"
    place(red, [-800, 0, -200], angle=math.pi)
    logic.editor_state.brushes.append(brush([-800, 150, 200], [400, 300, 40]))
    logic.collision_runtime.refresh_collision_brushes_cache()
    logic.session_runtime.spatial_grid.populate(logic.editor_state.brushes)
    red.memory_until = 0
    session.perceive(red)
    assert red.heard is None


# ---------------------------------------------------------------------------
# Gravity volumes
# ---------------------------------------------------------------------------

def volume(name, pos, size, direction, strength=1.0):
    return dict(brush(pos, size), name=name, is_gravity_volume=True, gravity_direction=direction,
                gravity_strength=strength, gravity_enabled=True, gravity_blend_time=0.0)


def test_a_bot_in_a_sideways_volume_walks_on_the_wall_to_a_node_there():
    things = [DeathmatchSettings(properties=dict(frag_limit=0, spawn_protection=0)),
              DeathmatchBot([200, 0, 0], {"name": "Climber"}), DeathmatchSpawn([0, 0, -2000]),
              DeathmatchNode([380, 520, 300], {"name": "OnTheWall"})]
    wall = brush([420, 500, 0], [80, 1000, 2000])
    zone = volume("Sideways", (230, 500, 0), (300, 1000, 2000), "east")
    logic, session, stop = start(things, [wall, zone])
    try:
        bot = next(f for f in session.fighters.values() if f.entity is not None)
        quiet(bot)
        place(session.fighters["player"], [-2000, 0, -2000])
        place(bot, [250, 0, 0])
        node = next(t for t in logic.editor_state.things if isinstance(t, DeathmatchNode))
        bot.last_seen = tuple(node.pos)
        bot.memory_until = 1e9
        reached = False
        for _ in range(1200):
            session.update_bot(bot, 1 / 60)
            if bot.actor.gravity_frame is not None and math.dist(session.feet(bot), node.pos) < 72:
                reached = True
                break
        assert bot.actor.gravity_frame is not None and bot.actor.gravity_frame.down == (1.0, 0.0, 0.0)
        assert reached, (session.feet(bot), bot.mode)
    finally:
        stop()


def test_a_flag_dropped_in_an_inverted_volume_falls_to_the_ceiling():
    ceiling = brush([0, 632, 0], [3000, 64, 3000])
    zone = volume("Upside", (-1000, 300, 800), (800, 600, 800), "up")
    logic, session, stop = start(ctf_things(), [ceiling, zone])
    try:
        red = next(f for f in session.fighters.values() if f.name == "Red Bot")
        session.game.touch(red, session.game.flags["blue"])
        assert red.carrying == "blue"
        place(red, [-1000, 250, 800])
        session.game.drop(red)
        flag = session.game.flags["blue"]
        assert flag.dropped
        assert 590 < flag.pos[1] < 600.5, flag.pos       # against the ceiling's underside
        assert flag.up == (-0.0, -1.0, -0.0) or flag.up == (0.0, -1.0, 0.0)
        assert flag.entity.pos[1] < flag.pos[1]           # hangs below it
    finally:
        stop()


@pytest.mark.parametrize("linked", ["ctf"], indirect=True)
def test_lan_snapshot_round_trip_keeps_the_mode_and_a_gravity_frame(linked):
    from engine.gravity_frame import frame_for
    hl, hs, cl, cs, host, client, remote, pump = linked
    assert hs.game.mode == cs.game.mode == "ctf"
    bot = next(f for f in hs.fighters.values() if f.role == "bot")
    bot.actor.gravity_frame = frame_for((1.0, 0.0, 0.0))
    packet = json.loads(json.dumps(host.snapshot()))
    clean = clean_snapshot(packet)
    assert clean["mode"] == "ctf"
    record = next(a for a in clean["actors"] if a["key"] == bot.key)
    assert record["down"] == (1.0, 0.0, 0.0)
    client.apply(packet)
    mirrored = cs.fighters[bot.key]
    assert mirrored.actor.gravity_frame is not None
    assert mirrored.actor.gravity_frame.down == (1.0, 0.0, 0.0)
    wrong = dict(packet, mode="deathmatch")
    with pytest.raises(ValueError):
        client.apply(wrong)
    with pytest.raises(ValueError):
        clean_snapshot(dict(packet, mode="soccer"))


# ---------------------------------------------------------------------------
# Maps and hosts from the removed Flying Capture the Flag mode
# ---------------------------------------------------------------------------

def _record(entity):
    return dict(type=entity.properties["type"], pos=list(entity.pos), properties=dict(entity.properties))


def test_an_old_fctf_map_with_air_nodes_loads_and_plays_as_ctf():
    things = [_record(t) for t in ctf_things()]
    settings = next(t for t in things if t["type"] == "deathmatchsettings")
    settings["properties"]["game_type"] = "fctf"
    # Air nodes as the old builder wrote them: in open air, linking each
    # other and down to the ground; and a ground node that links up to one.
    things += [dict(type="deathmatchnode", pos=[0.0, 460.0, 0.0],
                    properties=dict(type="deathmatchnode", name="Air_0", air=True,
                                    links="RedGround,BlueGround,Air_1")),
               dict(type="deathmatchnode", pos=[0.0, 760.0, 300.0],
                    properties=dict(type="deathmatchnode", name="Air_1", air=True, links="Air_0"))]
    mid = next(t for t in things if t["properties"].get("name") == "Mid")
    mid["properties"]["links"] += ",Air_0"
    data = dict(version=3, brushes=[brush([0, -25, 0], [6000, 50, 6000])],
                things=json.loads(json.dumps(things)))
    state = EditorState()
    state.load_from_data(data)
    loaded = next(t for t in state.things if isinstance(t, DeathmatchSettings))
    assert loaded.properties["game_type"] == "ctf"
    logic, session, stop = start(state.things, player=(0, 0, -1500))
    try:
        assert session.game.mode == "ctf" and session.game.ctf
        assert session.snapshot["mode"] == "ctf"
        # Air nodes are left out: no walker ever routes to the sky.
        assert set(session.nav.points) == {"RedGround", "Mid", "BlueGround"}
        route = session.nav.route((-500, 0, 0), (500, 0, 0), session.walkable)
        assert route and all(p[1] < 100 for p in route)
        bots = [f for f in session.fighters.values() if f.entity is not None]
        assert {f.team for f in bots} == {"red", "blue"}
        for _ in range(120):
            logic._tick_play_mode(1 / 60)
        assert all(f.actor.pos.y < 200 for f in bots if f.alive)     # nobody took off
        red = next(f for f in bots if f.team == "red")
        red.alive, red.protected_until = True, 0
        place(red, [500, 0, 0])
        session.game.touch(red, session.game.flags["blue"])
        assert red.carrying == "blue"
        session.game.touch(red, session.game.flags["red"])
        assert session.game.scores["red"] == 1 and red.captures == 1
    finally:
        stop()


def test_a_lan_host_still_playing_fctf_is_refused_with_a_clear_message():
    level = dict(version=3, brushes=[], things=[dict(
        type="deathmatchsettings", pos=[0, 0, 0],
        properties=dict(type="deathmatchsettings", game_type="fctf"))])
    from plugins.deathmatch.lan import PROTOCOL
    welcome = dict(type="welcome", protocol=PROTOCOL, you="peer", name="Guest", map=level)
    with pytest.raises(RetiredMode, match="Flying Capture the Flag"):
        handshake(welcome)
    level["things"][0]["properties"]["game_type"] = "ctf"
    assert handshake(welcome) == ("peer", "Guest")
    with pytest.raises(RetiredMode, match="no longer has"):
        clean_snapshot(dict(type="snapshot", mode="fctf", actors=[], flags=[], scores={},
                            clock=0, finished=False, limit=0, captures=0))
