"""Flying Capture the Flag, the improved bot AI, gravity volumes and the arenas.

Real Fio sessions throughout: LogicThread, Player physics, the SpatialGrid,
gravity volumes, the editor for Play, loopback sockets for LAN.
"""
import json
import math
from pathlib import Path

import glm
import pytest

from editor.editor_state import EditorState
from engine.logic_thread import LogicThread
from engine.player import Player
from engine.threaded_game_state import ThreadedGameState
from plugins.manager import get_manager, load_plugins
from plugins.deathmatch.entities import (
    DeathmatchBot, DeathmatchFlag, DeathmatchNode, DeathmatchSettings, DeathmatchSpawn)
from plugins.deathmatch.flight import is_air
from plugins.deathmatch.navigation import Navigation
from plugins.deathmatch.network_game import HostGame, clean_snapshot
from plugins.deathmatch.tests.test_deathmatch import brush, place
from plugins.deathmatch.tests.test_lan import linked  # noqa: F401

pytestmark = pytest.mark.qt

HERE = Path(__file__).parents[1]
MAPS = ("Space_Arena.json", "Fortress_Arena.json", "Canyon_Arena.json")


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


def fctf_things(**settings):
    props = dict(game_type="fctf", frag_limit=0, spawn_protection=0, capture_limit=3)
    props.update(settings)
    return [DeathmatchSettings(properties=props),
            DeathmatchBot([-450, 0, 0], {"name": "Red Flyer", "team": "red"}),
            DeathmatchBot([450, 0, 0], {"name": "Blue Flyer", "team": "blue"}),
            DeathmatchFlag([-500, 0, 0], {"team": "red"}),
            DeathmatchFlag([500, 0, 0], {"team": "blue"}),
            DeathmatchSpawn([-600, 0, 0], {"team": "red"}),
            DeathmatchSpawn([600, 0, 0], {"team": "blue"}),
            DeathmatchSpawn([0, 0, -1500], {"team": "any"}),
            DeathmatchNode([-500, 0, 0], {"name": "RedGround", "links": "Mid"}),
            DeathmatchNode([0, 460, 0], {"name": "Mid", "air": True, "links": "RedGround,BlueGround"}),
            DeathmatchNode([500, 0, 0], {"name": "BlueGround", "links": "Mid"})]


#: A wall across the middle: only the air over it joins the two bases.
WALL = brush([0, 150, 0], [40, 300, 6000])


@pytest.fixture
def fctf():
    logic, session, stop = start(fctf_things(), [WALL])
    red = next(f for f in session.fighters.values() if f.name == "Red Flyer")
    blue = next(f for f in session.fighters.values() if f.name == "Blue Flyer")
    human = session.fighters["player"]
    place(human, [0, 0, -2500])
    yield logic, session, human, red, blue
    stop()


def quiet(*bots):
    """No perception or shooting: the run is the routing alone."""
    for bot in bots:
        bot.think_at = bot.fire_at = bot.memory_until = 1e9


def test_fctf_starts_with_two_flying_teams(fctf):
    logic, session, human, red, blue = fctf
    assert session.game.mode == "fctf" and session.game.ctf and session.game.flying
    assert red.team == "red" and blue.team == "blue"
    assert red.fly and blue.fly and not human.fly
    for bot in (red, blue):
        assert bot.entity.properties["monster_type"] == "flying"
        assert session.mass(bot) == 45.0
    assert session.flight is not None and len(session.flight) == 3
    assert session.snapshot["mode"] == "fctf"


def test_flying_bots_get_off_the_ground_and_route_over_a_wall_in_3d(fctf):
    logic, session, human, red, blue = fctf
    quiet(red, blue)
    place(red, [-450, 0, 200])
    highest, crossed = 0.0, False
    for _ in range(900):
        session.update_bot(red, 1 / 60)
        feet = session.feet(red)
        highest = max(highest, feet[1])
        if feet[0] > 100:
            crossed = True
            break
    assert highest > 300, highest          # over the 300-unit wall
    assert crossed, session.feet(red)
    assert not red.actor.on_ground


def test_a_bot_picks_up_and_captures_the_flag_scripted(fctf):
    logic, session, human, red, blue = fctf
    quiet(red, blue)
    session.remove_bot("Blue Flyer")
    place(red, [-450, 0, 200])
    took = None
    for tick in range(3600):
        session.step(1 / 60)
        quiet(red)
        if took is None and red.carrying == "blue":
            took = tick
        if session.game.scores["red"] == 1:
            break
    assert took is not None
    assert session.game.scores["red"] == 1 and red.captures == 1
    assert session.game.flags["blue"].state == "home"


def test_a_dead_flying_bot_falls(fctf):
    logic, session, human, red, blue = fctf
    place(red, [-800, 400, 300])
    red.actor.velocity = glm.vec3(0)
    session.kill(red)
    assert not red.alive and not red.entity.properties["hidden"]
    start_y = session.feet(red)[1]
    for _ in range(90):
        session.step(1 / 60)
    assert session.feet(red)[1] < start_y - 300
    for _ in range(60):
        session.step(1 / 60)
        if red.alive:
            break
    assert red.alive or red.actor.on_ground


def test_a_stuck_flyer_sidesteps_round_a_pillar(fctf):
    from plugins.deathmatch.navigation import Waypoint
    logic, session, human, red, blue = fctf
    quiet(red, blue)
    pillar = brush([-900, 300, 600], [160, 1200, 160])
    logic.editor_state.brushes.append(pillar)
    logic.collision_runtime.refresh_collision_brushes_cache()
    logic.session_runtime.spatial_grid.populate(logic.editor_state.brushes)
    place(red, [-900, 200, 300])
    goal = Waypoint((-900, 200, 1000), 48)
    sidestepped = False
    for _ in range(900):
        red.route, red.route_at = [goal], 1e9
        session.clock += 1 / 60
        session.update_flyer(red, 1 / 60)
        sidestepped = sidestepped or red.sidestep is not None
        if session.feet(red)[2] > 760:
            break
    assert sidestepped
    assert session.feet(red)[2] > 760, session.feet(red)


def test_a_stuck_walker_sidesteps_across_its_way(fctf):
    logic, session, human, red, blue = fctf
    red.fly = False
    red.actor.angle = 0.0                  # wants +Z
    for _ in range(40):
        session.track_stuck(red, 1 / 60, True, flyer=False)
    way = red.sidestep["way"]
    assert abs(way[2]) < 1e-6 and abs(abs(way[0]) - 1) < 1e-6   # across +Z
    assert session.clock < red.escape_until and not red.route
    first = red.sidestep["side"]
    for _ in range(40):
        session.track_stuck(red, 1 / 60, True, flyer=False)
    assert red.sidestep["side"] != first   # a blocked sidestep turns to the other side


def test_explosions_hurt_and_shove_bots_by_their_mass(fctf):
    logic, session, human, red, blue = fctf
    place(red, [-800, 0, 0])
    place(blue, [800, 0, 0])
    red.fly = False                        # a walker, 85 kg
    logic.explosion_runtime.blast((-900, 40, 0), 300, 30, 400)
    logic.explosion_runtime.blast((700, 40, 0), 300, 30, 400)
    assert red.entity.properties["health"] < 100 and blue.entity.properties["health"] < 100
    assert red.actor.velocity.x > 0 and blue.actor.velocity.x > 0
    # The same blast moves the 45 kg flyer 85/45 times as fast.
    assert blue.actor.velocity.x == pytest.approx(red.actor.velocity.x * 85 / 45, rel=1e-3)


def test_footsteps_are_heard_round_an_open_corner_only(fctf):
    logic, session, human, red, blue = fctf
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
    things = fctf_things(game_type="ctf")
    ceiling = brush([0, 632, 0], [3000, 64, 3000])
    zone = volume("Upside", (-1000, 300, 800), (800, 600, 800), "up")
    logic, session, stop = start(things, [ceiling, zone])
    try:
        red = next(f for f in session.fighters.values() if f.name == "Red Flyer")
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


@pytest.mark.parametrize("linked", ["fctf"], indirect=True)
def test_lan_snapshot_round_trip_keeps_the_mode_and_a_gravity_frame(linked):
    from engine.gravity_frame import frame_for
    hl, hs, cl, cs, host, client, remote, pump = linked
    assert hs.game.mode == cs.game.mode == "fctf"
    bot = next(f for f in hs.fighters.values() if f.role == "bot")
    bot.actor.gravity_frame = frame_for((1.0, 0.0, 0.0))
    packet = json.loads(json.dumps(host.snapshot()))
    clean = clean_snapshot(packet)
    assert clean["mode"] == "fctf"
    record = next(a for a in clean["actors"] if a["key"] == bot.key)
    assert record["down"] == (1.0, 0.0, 0.0)
    client.apply(packet)
    mirrored = cs.fighters[bot.key]
    assert mirrored.actor.gravity_frame is not None
    assert mirrored.actor.gravity_frame.down == (1.0, 0.0, 0.0)
    assert any(f.fly for f in hs.fighters.values()) and not remote.fly
    wrong = dict(packet, mode="ctf")
    with pytest.raises(ValueError):
        client.apply(wrong)
    with pytest.raises(ValueError):
        clean_snapshot(dict(packet, mode="soccer"))


# ---------------------------------------------------------------------------
# The arenas
# ---------------------------------------------------------------------------

def load(name):
    return json.loads((HERE / name).read_text())


def nodes_of(data):
    return [t for t in data["things"] if t["type"] == "deathmatchnode"]


@pytest.mark.parametrize("name", MAPS)
def test_arena_nodes_copy_the_bundled_layout_and_link_both_bases(name):
    data = load(name)
    bundled = {tuple(sorted(t["properties"])) for t in nodes_of(load("CTF_Arena.json"))}
    assert bundled == {("id", "links", "name", "type")}
    nodes = nodes_of(data)
    edges = {t["properties"]["name"]: set() for t in nodes}
    for t in nodes:
        layout = set(t["properties"]) - {"air"}
        assert layout == {"id", "links", "name", "type"}
        for other in t["properties"]["links"].split(","):
            if other in edges:
                edges[t["properties"]["name"]].add(other)
                edges[other].add(t["properties"]["name"])
    assert all(edges.values()), [n for n, e in edges.items() if not e]
    flags = {t["properties"]["team"]: t["pos"] for t in data["things"] if t["type"] == "deathmatchflag"}
    ground = [t for t in nodes if not t["properties"].get("air")]
    near = {team: min(ground, key=lambda t: math.dist(t["pos"], pos))["properties"]["name"]
            for team, pos in flags.items()}
    seen, todo = {near["red"]}, [near["red"]]
    while todo:
        for nxt in edges[todo.pop()]:
            if nxt not in seen:
                seen.add(nxt)
                todo.append(nxt)
    assert near["blue"] in seen
    # As dense as the bundled arenas: no flag far from a node.
    assert all(math.dist(flags[team], next(t["pos"] for t in ground if t["properties"]["name"] == near[team]))
               < 400 for team in flags)


@pytest.mark.parametrize("name", MAPS)
def test_arena_plays_a_bot_match_for_hundreds_of_ticks(name):
    data = load(name)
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
    try:
        session = plugin._sessions[logic]
        bots = [f for f in session.fighters.values() if f.entity is not None]
        assert len(bots) >= 6 and {f.team for f in bots} == {"red", "blue"}
        before = {f.key: session.feet(f) for f in bots}
        for _ in range(360):
            logic._tick_play_mode(1 / 60)
        moved = sum(math.dist(before[f.key], session.feet(f)) > 64 for f in bots)
        assert moved >= len(bots) // 2
        assert any(f.decision is not None for f in bots)
    finally:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()
        manager.set_enabled(plugin, was)


def test_space_air_nodes_layer_the_sky_and_join_both_flags():
    data = load("Space_Arena.json")
    nodes = nodes_of(data)
    air = [t for t in nodes if t["properties"].get("air")]
    heights = sorted({round(t["pos"][1]) for t in air})
    assert len(heights) >= 3 and heights[-1] > 1000
    names = {t["properties"]["name"] for t in air}
    graph = {t["properties"]["name"]: set() for t in air}
    for t in air:
        for other in t["properties"]["links"].split(","):
            if other in names:
                graph[t["properties"]["name"]].add(other)
                graph[other].add(t["properties"]["name"])
    flags = {t["properties"]["team"]: t["pos"] for t in data["things"] if t["type"] == "deathmatchflag"}
    over = {team: min(air, key=lambda t: math.dist(t["pos"], pos))["properties"]["name"]
            for team, pos in flags.items()}
    seen, todo = {over["red"]}, [over["red"]]
    while todo:
        for nxt in graph[todo.pop()]:
            if nxt not in seen:
                seen.add(nxt)
                todo.append(nxt)
    assert over["blue"] in seen
    assert any(t["properties"].get("air") is not True for t in nodes)


@pytest.fixture
def space_session():
    data = load("Space_Arena.json")
    state = EditorState()
    state.load_from_data(data)
    load_plugins()
    manager = get_manager()
    plugin = manager.find_plugin("deathmatch")
    was = plugin.enabled
    manager.set_enabled(plugin, True)
    logic = LogicThread(ThreadedGameState(), state)
    logic.player_runtime.player = Player(-2000, 300)
    logic.session_runtime.apply_play_mode(True)
    yield logic, plugin._sessions[logic], data
    logic.session_runtime.apply_play_mode(False)
    logic.stop()
    manager.set_enabled(plugin, was)


def test_space_walkers_never_route_through_air_nodes_flyers_do(space_session):
    logic, session, data = space_session
    flags = {t["properties"]["team"]: tuple(t["pos"]) for t in data["things"] if t["type"] == "deathmatchflag"}
    air_points = {tuple(float(v) for v in t["pos"]) for t in nodes_of(data) if t["properties"].get("air")}
    assert not any(is_air(n) for n in [t for t in logic.editor_state.things if isinstance(t, DeathmatchNode)]
                   if n.name in session.nav.points)
    walk = session.nav.route(flags["red"], flags["blue"], session.walkable)
    assert walk, "walkers can cross the Space arena"
    assert all((p[0], p[1], p[2]) not in air_points for p in walk)
    assert max(p[1] for p in walk) <= 600              # on the platforms
    fly = session.flight.route((flags["red"][0], flags["red"][1] + 400, flags["red"][2]), flags["blue"])
    names = [getattr(p, "name", "") for p in fly]
    assert any(name.startswith("Air_") for name in names), names
    base_y = flags["red"][1]
    assert max(p[1] for p in fly) > base_y + 200       # above the platform level


def test_space_void_kills_bots_and_the_player(space_session):
    logic, session, data = space_session
    bot = next(f for f in session.fighters.values() if f.entity is not None)
    assert session.hurt_zones
    place(bot, [0, -1000, 3000])                        # inside the void trigger
    bot.fly = False
    deaths = bot.deaths
    session.update_bot(bot, 1 / 60)
    assert not bot.alive and bot.deaths == deaths + 1
    human = session.fighters["player"]
    human.protected_until = 0
    player = logic.player_runtime.player
    player.pos = glm.vec3(0, -1000, 3000)
    player.velocity = glm.vec3(0)
    for _ in range(240):
        logic._tick_play_mode(1 / 60)
        if not human.alive:
            break
    assert not human.alive and human.deaths == 1


def test_space_loads_in_the_editor_and_enters_play_with_both_teams(fio_session):
    editor = fio_session("plugins/deathmatch/Space_Arena.json")
    editor.start_play().step(120)
    plugin = get_manager().find_plugin("deathmatch")
    session = plugin._sessions[editor.logic]
    assert session.game.mode == "fctf"
    teams = {f.team for f in session.fighters.values() if f.entity is not None}
    assert teams == {"red", "blue"}
    flags = session.game.flags
    nodes = [t for t in editor.state.things if isinstance(t, DeathmatchNode)]
    for team in ("red", "blue"):
        near = [n for n in nodes if math.dist(n.pos, flags[team].home) < 900]
        assert any(not is_air(n) for n in near) and any(is_air(n) for n in near), team
    assert sum(is_air(n) for n in nodes) > 20
    assert any(f.fly and session.feet(f)[1] > flags["red"].home[1] + 20
               for f in session.fighters.values() if f.entity is not None)
    editor.stop_play()


# ---------------------------------------------------------------------------
# pick: the console's pick on a real play view shows a bot's fuzzy state
# ---------------------------------------------------------------------------

def _look_at(view, eye, target):
    view.resize(320, 240)
    view.projection_matrix = glm.perspective(glm.radians(60.0), 320 / 240, 1.0, 20000.0)
    view.view_matrix = glm.lookAt(glm.vec3(*eye), glm.vec3(*target), glm.vec3(0, 1, 0))


def _click(view, x, y):
    from PyQt5.QtCore import QEvent, QPoint, Qt
    from PyQt5.QtGui import QMouseEvent
    view.mousePressEvent(QMouseEvent(QEvent.MouseButtonPress, QPoint(x, y), Qt.LeftButton,
                                     Qt.LeftButton, Qt.NoModifier))


def test_pick_pauses_selects_a_bot_shows_its_state_and_resumes(fio_session, monkeypatch):
    import editor.console_commands as console_module
    editor = fio_session("plugins/deathmatch/Deathmatch_Arena.json")
    editor.start_play().step(40)
    plugin = get_manager().find_plugin("deathmatch")
    session = plugin._sessions[editor.logic]
    bot = next(f for f in session.fighters.values() if f.entity is not None and f.alive)
    quiet(*[f for f in session.fighters.values() if f.entity is not None])
    view, handler = editor.view, editor.window.console_handler
    said = []
    real_log = console_module.debug_log
    monkeypatch.setattr(console_module, "debug_log", lambda level, text: (said.append(text),
                                                                        real_log(level, text)))
    handler.handle_command("pick")
    view._close_console_overlay()
    assert editor.logic.session_runtime.world_paused
    assert view.picking.actor_pick_active
    # Looking at the sky over the arena: nothing there.
    centre = glm.vec3(*bot.entity.pos)
    _look_at(view, centre + glm.vec3(0, 400, 0), centre + glm.vec3(0, 4000, 1))
    editor.publish()
    _click(view, 160, 120)
    assert any("no bot there" in text for text in said)
    assert view.picking.actor_pick_active and handler.pick_selected is None
    assert editor.logic.session_runtime.world_paused
    # Straight at the bot: it is selected and the panel describes it.
    _look_at(view, centre + glm.vec3(0, 200, -300), centre)
    editor.publish()
    _click(view, 160, 120)
    assert handler.pick_selected is bot.entity
    assert view.console_pick_label[1] == bot.key
    assert plugin._picked_bot(view, session) is bot
    text = "\n".join(plugin.pick_text(editor.logic, bot.key))
    assert f"Health {session.health(bot)}" in text
    assert bot.decision is not None and f"Chosen goal: {bot.decision.goal}" in text
    for heading in ("Inputs:", "Fired rules:", "Desires:", "Route goal", "Heard:", "Stuck"):
        assert heading in text, heading
    # The world stays frozen while the panel is up: no per-frame evaluation.
    clock, decision = session.clock, bot.decision
    editor.step(5)
    assert session.clock == clock and bot.decision is decision
    # Once a bot is selected, a click on empty space closes the panel and
    # resumes (a miss before any selection kept the pick armed, above).
    _look_at(view, centre + glm.vec3(0, 400, 0), centre + glm.vec3(0, 4000, 1))
    editor.publish()
    _click(view, 160, 120)
    assert not editor.logic.session_runtime.world_paused
    assert handler.pick_selected is None and plugin._picked_bot(view, session) is None
    assert view.console_pick_label is None
    editor.step(5)
    assert session.clock > clock
    # pick again resumes too.
    handler.handle_command("pick")
    view._close_console_overlay()
    centre = glm.vec3(*bot.entity.pos)
    _look_at(view, centre + glm.vec3(0, 200, -300), centre)
    editor.publish()
    _click(view, 160, 120)
    assert handler.pick_selected is bot.entity and editor.logic.session_runtime.world_paused
    handler.handle_command("pick")
    assert not editor.logic.session_runtime.world_paused
    assert handler.pick_selected is None and plugin._picked_bot(view, session) is None
    editor.stop_play()


def test_help_lists_pick_for_bots(main_window):
    rows = [(names, usage) for _t, _i, entries in main_window.console_handler.help_sections()
            for names, usage in entries]
    usage = next(usage for names, usage in rows if "pick" in names)
    assert "Deathmatch bot" in usage and "fuzzy" in usage
