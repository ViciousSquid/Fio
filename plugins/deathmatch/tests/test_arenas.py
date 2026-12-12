"""The bundled arenas' navigation and bot matches, and the console's `pick`
on a real play view.

Real Fio sessions throughout: LogicThread, Player physics, the SpatialGrid,
the editor for Play.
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
from plugins.deathmatch.tests.test_ctf_gravity import quiet

pytestmark = pytest.mark.qt

HERE = Path(__file__).parents[1]
MAPS = ("Fortress_Arena.json",)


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
        assert set(t["properties"]) == {"id", "links", "name", "type"}     # no air nodes
        for other in t["properties"]["links"].split(","):
            if other in edges:
                edges[t["properties"]["name"]].add(other)
                edges[other].add(t["properties"]["name"])
    assert all(edges.values()), [n for n, e in edges.items() if not e]
    flags = {t["properties"]["team"]: t["pos"] for t in data["things"] if t["type"] == "deathmatchflag"}
    near = {team: min(nodes, key=lambda t: math.dist(t["pos"], pos))["properties"]["name"]
            for team, pos in flags.items()}
    seen, todo = {near["red"]}, [near["red"]]
    while todo:
        for nxt in edges[todo.pop()]:
            if nxt not in seen:
                seen.add(nxt)
                todo.append(nxt)
    assert near["blue"] in seen
    # As dense as the bundled arenas: no flag far from a node.
    assert all(math.dist(flags[team], next(t["pos"] for t in nodes if t["properties"]["name"] == near[team]))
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
