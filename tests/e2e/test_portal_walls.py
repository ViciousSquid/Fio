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


def _portal(session, name):
    return next(t for t in session.logic.editor_state.things
                if t.properties.get("name") == name)


def _in_b_hole(session, x=-1010.0):
    """The player standing in B's hole, the hull 11 units into the wall."""
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, player.pos.y, 400.0)
    player.velocity = glm.vec3(0.0)
    session.logic.portal_runtime.note_player_teleported()
    return player


def test_a_hull_carried_into_the_hole_by_its_last_move_is_let_out(fio_session):
    """The hull went into the hole during the tick's movement (it was clear
    of it before) and the portal closed before the next tick: the player is
    still let out -- the release looks at where the hull is now."""
    session, player, transits = _start(fio_session)
    portals = session.logic.portal_runtime
    player.pos = glm.vec3(-980.0, player.pos.y, 400.0)    # clear of the hole
    portals.release_player_from_closed_holes()            # B's hole handed out
    _in_b_hole(session)                                    # the move took it in
    set_group_active(_portal(session, "B"), session.logic.editor_state.things, False)
    portals.release_player_from_closed_holes()
    assert player.pos.x - 25.0 >= -HALF + GAP, "left standing in the wall"


def test_a_portal_turned_with_the_player_in_its_hole_lets_them_out(fio_session):
    """Still open, but turned off the world axes it cuts no hole: the wall
    is back round the player, who is pushed out in front of where it stood."""
    session, player, transits = _start(fio_session)
    portals = session.logic.portal_runtime
    _in_b_hole(session)
    portals.release_player_from_closed_holes()
    _portal(session, "B").set_rotation_degrees([120.0, 0.0, 0.0])
    portals.release_player_from_closed_holes()
    assert player.pos.x - 25.0 >= -HALF + GAP, "left standing in the wall"


def test_a_portal_moved_back_into_its_wall_and_closed_lets_them_out(fio_session):
    """The release is against the plane that cut the hole the player is in,
    not the one the portal stands on now (deep in the wall, behind them)."""
    session, player, transits = _start(fio_session)
    portals = session.logic.portal_runtime
    _in_b_hole(session)
    portals.release_player_from_closed_holes()
    b = _portal(session, "B")
    b.pos = [-HALF - 40.0, 128.0, 400.0]
    set_group_active(b, session.logic.editor_state.things, False)
    portals.release_player_from_closed_holes()
    assert player.pos.x - 25.0 >= -HALF + GAP, "left standing in the wall"


def test_a_portal_carried_a_little_with_the_player_in_its_hole_keeps_them(fio_session):
    """Its new hole still holds the hull: the player is not moved."""
    session, player, transits = _start(fio_session)
    portals = session.logic.portal_runtime
    _in_b_hole(session)
    portals.release_player_from_closed_holes()
    b = _portal(session, "B")
    b.pos = [b.pos[0], b.pos[1], b.pos[2] + 4.0]
    portals.release_player_from_closed_holes()
    assert player.pos.x == pytest.approx(-1010.0)


def _behind_level():
    """A stands free in the middle of the room facing -x; its partner B is on
    the east wall facing -x too: behind A's plane."""
    brushes = room(size=2 * HALF, wall=WALL, height=256.0)
    things = [
        make_thing(PlayerStart, "spawn", (-300.0, 50.0, -400.0), angle=90.0),
        make_thing(Portal, "A", (0.0, 128.0, -400.0), portal_target="B",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   show_rim=False),
        make_thing(Portal, "B", (HALF - GAP, 128.0, 400.0), portal_target="A",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   show_rim=False),
    ]
    return level_data(brushes=brushes, things=things, version=MAP_VERSION)


def test_closing_the_pair_on_transit_does_not_pull_the_player_back(fio_session):
    """OnPlayerEnter -> Disable closes the pair the moment the player is
    through: the hole they walked into at A is gone, but they are at B now,
    and must not be pushed back to A's plane. B's hole, which their hull is
    in at the exit, is gone too: they are let out of it into the room."""
    session = fio_session(_behind_level()).start_play()
    session.step(10)
    logic = session.logic
    player = logic.player_runtime.player
    portals = logic.portal_runtime
    run = portals._execute_player_transit
    transits = []

    def closing(a, b, *args, **kwargs):
        transits.append(a.properties["name"])
        result = run(a, b, *args, **kwargs)
        set_group_active(a, logic.editor_state.things, False)
        return result

    portals._execute_player_transit = closing
    _place(session, -300.0, -400.0, math.pi / 2)          # facing A (+x)
    for _ in range(120):
        session.step(1, keys={Qt.Key_W})
        if transits:
            break
    assert transits == ["A"]
    session.step(2)
    assert player.pos.x > HALF - 200.0, "pulled back towards A"
    assert player.pos.x + 25.0 <= HALF - GAP + 1.0, "left standing in B's wall"
    assert abs(player.pos.z - 400.0) < 2.0


def test_a_hole_opened_after_physics_and_used_by_the_transit_lets_them_out(fio_session):
    """An auto-open pair opens after the player's physics (no hole handed
    out), the player goes through at once and comes out with the hull in
    B's hole, then OnTeleport closes the pair: the next release still lets
    them out of B's wall -- it keeps the holes the transit used."""
    session, player, transits = _start(fio_session, active=False)
    portals = session.logic.portal_runtime
    things = session.logic.editor_state.things
    portals.release_player_from_closed_holes()            # nothing handed out
    a, b = _portal(session, "A"), _portal(session, "B")
    set_group_active(a, things, True)                      # auto-open, after physics
    player.pos = glm.vec3(HALF - GAP - 6.0, player.pos.y, -400.0)
    player.velocity = glm.vec3(0.0)
    portals._execute_player_transit(a, b)
    assert player.pos.x - 25.0 < -HALF, "the hull is in B's hole"
    set_group_active(a, things, False)                     # OnTeleport -> Disable
    portals.release_player_from_closed_holes()
    assert player.pos.x - 25.0 >= -HALF + GAP, "left standing in the wall"
