"""Portals parented to a mover (``parent_mover``) ride it rigidly.

A portal off a spinning brush's centre used to be swung round it the
opposite way to the brush, and turned about the vertical whatever the
spin's axis, so the view through it (built from its frame) looked out of
the wrong place in the wrong direction. It now keeps its place and facing
in the mover's frame (engine.logic_parenting). The transit is tested
relative to the portal, so a portal a mover carries onto a standing player
takes them (engine.logic_portals). With no portal parented to a mover,
none of that runs.
"""

import math

import glm
import numpy as np
import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart, Portal                # noqa: E402
from engine.brush_placement import (                         # noqa: E402
    MAP_VERSION, placed_box, rotation_matrix, runtime_spin)
from engine.logic_portals import LogicPortals                # noqa: E402
from tests.helpers.worlds import box_brush, level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


def _thing(session, name):
    return next(t for t in session.logic.editor_state.things
                if t.properties.get("name") == name)


def _brush(session, name):
    return next(b for b in session.logic.editor_state.brushes if b.get("name") == name)


def _spinner_level(axis):
    brushes = room(size=2048.0, height=512.0)
    brushes.append(box_brush("spin", (0.0, 256.0, 0.0), (256.0, 256.0, 32.0),
                             is_mover=True, start_on=True, rotate=True,
                             speed=45.0, distance=0, rot_axis=axis))
    things = [
        make_thing(PlayerStart, "spawn", (0.0, 50.0, -800.0)),
        # On the plate's +z face, off its centre, facing +z.
        make_thing(Portal, "A", (64.0, 256.0, 17.0), portal_target="B",
                   width=96.0, height=128.0, rotation=[0.0, 0.0, 0.0],
                   parent_mover="spin", show_rim=False),
        make_thing(Portal, "B", (-900.0, 128.0, 0.0), portal_target="A",
                   width=96.0, height=128.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False),
    ]
    return level_data(brushes=brushes, things=things, version=MAP_VERSION)


@pytest.mark.parametrize("axis", [[0, 1, 0], [0, -1, 0], [1, 0, 0], [1, 1, 0]])
def test_a_portal_rides_a_spinning_brush(fio_session, axis):
    session = fio_session(_spinner_level(axis)).start_play()
    session.step(60)
    portal, spin = _thing(session, "A"), _brush(session, "spin")
    turn = runtime_spin(spin)
    assert turn is not None and abs(turn[3]) > 10.0, "the brush has turned"
    r = np.array(rotation_matrix(turn[:3], turn[3]), float)
    centre = np.array(placed_box(spin)[:3], float)
    _right, up, normal = (np.array(v, float) for v in portal.get_basis())
    assert np.allclose(portal.pos, centre + r @ [64.0, 0.0, 17.0], atol=1e-3)
    assert np.allclose(normal, r @ [0.0, 0.0, 1.0], atol=1e-6)
    assert np.allclose(up, r @ [0.0, 1.0, 0.0], atol=1e-6)


def test_stopping_play_puts_a_parented_portal_back(fio_session):
    session = fio_session(_spinner_level([1, 0, 0])).start_play()
    session.step(60)
    portal = _thing(session, "A")
    assert list(portal.pos) != pytest.approx([64.0, 256.0, 17.0])
    session.stop_play()
    assert list(portal.pos) == pytest.approx([64.0, 256.0, 17.0])
    assert portal.properties["rotation"] == pytest.approx([0.0, 0.0, 0.0], abs=1e-9)


def _slider_level():
    brushes = room(size=2048.0, height=512.0)
    # Overhead, clear of the player: it carries the portal frame below it.
    brushes.append(box_brush("slider", (-100.0, 450.0, 0.0), (32.0, 32.0, 32.0),
                             is_mover=True, start_on=True, speed=200.0,
                             distance=600.0, direction=[1, 0, 0]))
    things = [
        make_thing(PlayerStart, "spawn", (300.0, 50.0, 0.0), angle=90.0),
        # Facing +x, the way it is carried: it sweeps over the player.
        make_thing(Portal, "A", (0.0, 128.0, 0.0), portal_target="B",
                   width=128.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   parent_mover="slider", show_rim=False),
        make_thing(Portal, "B", (-800.0, 128.0, 600.0), portal_target="A",
                   width=128.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False),
    ]
    return level_data(brushes=brushes, things=things, version=MAP_VERSION)


def test_a_carried_portal_takes_a_standing_player(fio_session):
    session = fio_session(_slider_level()).start_play()
    runtime = session.logic.portal_runtime
    transits = []
    run = runtime._execute_player_transit

    def counted(a, b, *args, **kwargs):
        transits.append((a.properties["name"], b.properties["name"]))
        # How fast A was going: the mover eases in and out, so not its speed.
        then = runtime._frames[id(a)][0]
        transits.append((float(a.pos[0]) - then[0]) / kwargs["delta"])
        out = run(a, b, *args, **kwargs)
        transits.append(float(session.logic.player_runtime.player.velocity.x))
        return out

    runtime._execute_player_transit = counted
    player = session.logic.player_runtime.player
    for _ in range(300):
        session.step(1)
        if transits:
            break
    assert transits[:1] == [("A", "B")], "the portal swept over the player"
    # Out of B carried along +x at the speed A hit them with.
    assert transits[1] > 50.0
    assert transits[2] == pytest.approx(transits[1], rel=1e-3)
    assert abs(player.pos.z - 600.0) < 1.0
    assert player.pos.x > -800.0


def test_no_parented_portal_costs_nothing(fio_session, monkeypatch):
    calls = []
    real = LogicPortals._frame
    monkeypatch.setattr(LogicPortals, "_frame",
                        staticmethod(lambda p: calls.append(p) or real(p)))
    level = _slider_level()
    for thing in level["things"]:
        thing.get("properties", {}).pop("parent_mover", None)
    session = fio_session(level).start_play()
    player = session.logic.player_runtime.player
    player.angle = math.pi / 2
    session.step(60)
    assert session.logic.parenting_runtime._parented_portals == []
    assert session.logic.portal_runtime._carried == ()
    assert session.logic.portal_runtime._frames == {}
    assert calls == []
    assert isinstance(player.pos, glm.vec3)
