"""Walking through a portal with a carried prop_physics (engine.prop_runtime,
engine.logic_portals).

The hands reach through an open portal: a carried body is steered into the
aperture ahead of the player, the portal takes it through, and it is still
in the player's hands on the far side. One wider than the aperture is held
short of it and left behind, dropped, when the player goes through.
"""

import math

import glm
import pytest

pytest.importorskip("PyQt5")

from PyQt5.QtCore import Qt                                  # noqa: E402

from editor.things import PlayerStart, Portal                # noqa: E402
from engine.brush_placement import MAP_VERSION               # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

HALF = 1024.0
#: The drum's scale that makes it wider than the aperture.
SCALE_WIDE = 4.0
GAP = 8.0


def _level(scale=1.0):
    from engine.prop_entity import prop_physics as PropPhysics
    brushes = room(size=2 * HALF, wall=32.0, height=256.0)
    things = [
        make_thing(PlayerStart, "spawn", (0.0, 50.0, 0.0), angle=90.0),
        # On the east wall, facing -x; its partner on the west wall, facing +x.
        make_thing(Portal, "A", (HALF - GAP, 128.0, -400.0), portal_target="B",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   active=True, show_rim=False),
        make_thing(Portal, "B", (-HALF + GAP, 128.0, 400.0), portal_target="A",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   active=True, show_rim=False),
        make_thing(PropPhysics, "Drum", (700.0, 0.0, -400.0),
                   model_path="assets/models/Oil_Drum.obj", explosive=False,
                   carry_enabled=True, carry_reach=200.0,
                   scale=[scale, scale, scale]),
    ]
    return level_data(brushes=brushes, things=things, version=MAP_VERSION)


def _pick_up_and_walk(session, ticks=240):
    """Stand west of the drum facing east (towards A), pick it up, and walk
    into A. Returns ``(the drum, transits)``."""
    logic = session.logic
    drum = next(t for t in logic.editor_state.things
                if t.properties.get("name") == "Drum")
    player = logic.player_runtime.player
    session.step(20)
    player.pos = glm.vec3(float(drum.pos[0]) - 80.0, player.pos.y, -400.0)
    player.velocity = glm.vec3(0.0)
    player.angle = math.pi / 2
    player.pitch = 0.0
    logic.portal_runtime.note_player_teleported()
    session.step(3)
    # The pick-up looks for the Prop's own position (its foot), from the eye.
    origin, _direction = logic.combat_runtime._aim()
    foot = [float(v) for v in drum.pos]
    dx, dy, dz = (foot[0] - origin.x, foot[1] - origin.y, foot[2] - origin.z)
    player.angle = math.atan2(dx, dz)
    player.pitch = math.atan2(dy, math.hypot(dx, dz))
    session.step(1)
    session.step(1, use=True)
    session.step(5)
    assert logic.prop_runtime.held is drum, "the drum was not picked up"
    player.pitch = 0.0
    transits = []
    run = logic.portal_runtime._execute_player_transit

    def counted(a, b, *args, **kwargs):
        transits.append(a.properties["name"])
        return run(a, b, *args, **kwargs)

    logic.portal_runtime._execute_player_transit = counted
    for _ in range(ticks):
        session.step(1, keys={Qt.Key_W})
        if transits:
            break
    session.step(20)
    return drum, transits


def test_a_carried_drum_goes_through_the_portal_with_the_player(fio_session):
    session = fio_session(_level()).start_play()
    drum, transits = _pick_up_and_walk(session)
    assert transits == ["A"]
    logic = session.logic
    assert logic.prop_runtime.held is drum, "dropped on the way through"
    player = logic.player_runtime.player
    # Both out of B, on the west side of the room, the drum ahead of the player.
    assert float(player.pos.x) < 0.0
    assert float(drum.pos[0]) < -HALF + 300.0
    assert float(drum.pos[0]) > float(player.pos.x)
    assert abs(float(drum.pos[2]) - float(player.pos.z)) < 60.0


def test_a_drum_wider_than_the_portal_is_let_go_of_and_left_behind(fio_session):
    # A drum scaled to more than the 200-unit-wide aperture.
    session = fio_session(_level(scale=SCALE_WIDE)).start_play()
    logic = session.logic
    portal = next(t for t in logic.editor_state.things if t.properties.get("name") == "A")
    drum = next(t for t in logic.editor_state.things
                if t.properties.get("name") == "Drum")
    assert not logic.portal_runtime.fits_aperture(portal, drum)
    went = []
    run = logic.portal_runtime._transit_body

    def counted(*args, **kwargs):
        ok = run(*args, **kwargs)
        if ok:
            went.append(args[1])
        return ok

    logic.portal_runtime._transit_body = counted
    drum, _transits = _pick_up_and_walk(session, ticks=180)
    assert logic.prop_runtime.held is None, "still carried at the portal"
    assert drum not in went
    body = logic.session_runtime.physics_world.get_body(drum)
    assert float(body.centre[0]) > 0.0, "it went through"
