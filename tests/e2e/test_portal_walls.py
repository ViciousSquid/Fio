"""Portals set on walls can be walked through, like Portal 2's linked portals.

A transit fires when the middle of the player's hull crosses the aperture,
but the hull is 50 units deep: a wall closer than 25 units behind a portal
used to stop the player before the middle got there, so the portal was a
wall (maps/_SHOWCASE.json: Portal_1 24 units out, Portal_2 16). An active,
linked portal now cuts a hole in its wall for the player
(engine.portal_holes). And there is no transit cooldown any more: walking
straight back into the portal you came out of takes you back.
"""

import math

import glm
import pytest

pytest.importorskip("PyQt5")

from PyQt5.QtCore import Qt                                  # noqa: E402

from editor.portal_links import set_group_active             # noqa: E402
from editor.things import PlayerStart, Portal                # noqa: E402
from engine.brush_geometry import box_to_geometry            # noqa: E402
from engine.brush_placement import MAP_VERSION               # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

#: How far in front of its wall each portal stands: under half the hull.
GAP = 8.0
WALL = 32.0
HALF = 1024.0


def _level(active=True):
    brushes = room(size=2 * HALF, wall=WALL, height=256.0)
    # The west wall as six axis planes, as most walls are saved.
    box_to_geometry(brushes[5])
    things = [
        make_thing(PlayerStart, "spawn", (600.0, 50.0, -400.0), angle=90.0),
        # On the east wall, facing -x (into the room).
        make_thing(Portal, "A", (HALF - GAP, 128.0, -400.0), portal_target="B",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   active=active, show_rim=False),
        # On the west wall, facing +x.
        make_thing(Portal, "B", (-HALF + GAP, 128.0, 400.0), portal_target="A",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   active=active, show_rim=False),
    ]
    # The current version: the west wall's planes are in its own frame.
    return level_data(brushes=brushes, things=things, version=MAP_VERSION)


def _start(fio_session, active=True):
    session = fio_session(_level(active)).start_play()
    session.step(10)                                  # land on the floor
    logic = session.logic
    transits = []
    run = logic.portal_runtime._execute_player_transit

    def counted(a, b, *args, **kwargs):
        transits.append((a.properties["name"], b.properties["name"]))
        return run(a, b, *args, **kwargs)

    logic.portal_runtime._execute_player_transit = counted
    return session, logic.player_runtime.player, transits


def _place(session, x, z, angle):
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, player.pos.y, z)
    player.velocity = glm.vec3(0.0)
    player.angle = angle
    player.pitch = 0.0
    session.logic.portal_runtime.note_player_teleported()
    session.step(2)


def test_walking_into_a_portal_on_a_wall_goes_through_once(fio_session):
    session, player, transits = _start(fio_session)
    _place(session, 800.0, -400.0, math.pi / 2)       # facing A (+x)
    session.step(90, keys={Qt.Key_W})
    assert transits == [("A", "B")]
    # Out of B (facing +x), carried on into the room, on the floor.
    assert player.pos.x > -HALF + GAP
    assert abs(player.pos.z - 400.0) < 1.0
    assert player.pos.y == pytest.approx(50.0, abs=1.0)


def test_turning_straight_back_goes_back_through(fio_session):
    session, player, transits = _start(fio_session)
    _place(session, 800.0, -400.0, math.pi / 2)
    for _ in range(120):
        session.step(1, keys={Qt.Key_W})
        if transits:
            break
    assert transits == [("A", "B")]
    # Back at once: the 0.5 s cooldown made B a wall for that long.
    session.step(40, keys={Qt.Key_S})
    assert transits == [("A", "B"), ("B", "A")]


def test_the_wall_behind_a_closed_portal_is_solid(fio_session):
    session, player, transits = _start(fio_session, active=False)
    _place(session, 800.0, -400.0, math.pi / 2)
    session.step(90, keys={Qt.Key_W})
    assert transits == []
    assert player.pos.x == pytest.approx(HALF - 25.0, abs=0.5)


def test_a_portal_closing_on_the_player_pushes_them_out(fio_session):
    session, player, transits = _start(fio_session)
    # Into the west wall's hole at B, the middle a little short of the plane.
    _place(session, -800.0, 400.0, -math.pi / 2)
    for _ in range(200):
        session.step(1, keys={Qt.Key_W})
        if player.pos.x < -HALF + GAP + 4.0:
            break
    assert transits == []
    assert player.pos.x - 25.0 < -HALF, "the hull is in the wall's hole"
    logic = session.logic
    portal = next(t for t in logic.editor_state.things if t.properties.get("name") == "B")
    player.velocity = glm.vec3(0.0)
    set_group_active(portal, logic.editor_state.things, False)
    session.step(1)
    # Pushed out to just in front of the portal: the hull clear of its plane.
    assert player.pos.x - 25.0 >= -HALF + GAP, "left standing in the wall"
    session.step(30, keys={Qt.Key_W})
    assert transits == []
    assert player.pos.x == pytest.approx(-HALF + 25.0, abs=0.5), "the wall is solid again"
