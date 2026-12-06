"""A body taken through a portal (engine.logic_portals): Soma.teleport_body
puts it somewhere else, turned and moving as it is told, and
Soma.portal_candidates finds the free bodies near an aperture. And the turn a
portal pair gives a body is the turn it gives a direction."""
import math

import numpy as np
import pytest

from engine.logic_portals import _portal_turn, _qmat, _qmul, _quat_from_matrix, _turn
from engine.portal_transform import basis_from_rotation, map_direction
from tests.physics.test_dynamic_bodies import _drum_brush, _floor, _prop, _world


def _build(*props):
    world = _world(_floor())
    world.rebuild([_drum_brush(prop) for prop in props])
    world.step(1.0 / 60.0)
    return world


def test_a_teleported_body_is_where_and_how_it_is_told():
    prop = _prop()
    world = _build(prop)
    q = (math.cos(0.4), 0.0, math.sin(0.4), 0.0)              # turned about y
    assert world.teleport_body(prop, (500.0, 80.0, -300.0), q,
                               (0.0, 0.0, 250.0), (0.0, 1.5, 0.0)) is True
    body = world.get_body(prop)
    assert body.centre == pytest.approx([500.0, 80.0, -300.0])
    assert body.orientation == pytest.approx(list(q))
    assert body.velocity == pytest.approx([0.0, 0.0, 250.0])
    assert body.angular_velocity == pytest.approx([0.0, 1.5, 0.0])
    assert body.awake
    # Its entity is written at once, not at the next step.
    offset = np.asarray(body.offset)
    assert list(prop.pos) == pytest.approx(list(np.asarray(body.centre) - offset))


def test_teleport_body_refuses_what_has_no_body_or_no_place():
    prop = _prop()
    world = _build(prop)
    assert world.teleport_body(object(), (0.0, 0.0, 0.0), (1.0, 0.0, 0.0, 0.0)) is False
    assert world.teleport_body(prop, (math.nan, 0.0, 0.0), (1.0, 0.0, 0.0, 0.0)) is False
    assert world.teleport_body(prop, (0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 0.0)) is False


def test_portal_candidates_are_the_free_bodies_in_the_box():
    near = _prop((0.0, 0.0, 0.0))
    far = _prop((0.0, 0.0, 2000.0))
    held = _prop((100.0, 0.0, 0.0))
    world = _build(near, far, held)
    world.hold(held, (100.0, 60.0, 0.0))
    entities, centres, reach = world.portal_candidates((-200.0, -100.0, -200.0),
                                                       (200.0, 300.0, 200.0))
    assert entities == [near]
    assert centres.shape == (1, 3) and reach.shape == (1, 3)
    assert (reach > 0.0).all()
    assert world.portal_candidates((5000.0, 0.0, 5000.0), (5100.0, 10.0, 5100.0)) == ((), None, None)


@pytest.mark.parametrize("rot_a, rot_b", [
    ([270.0, 0.0, 0.0], [90.0, 0.0, 0.0]),
    ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
    ([30.0, -90.0, 0.0], [90.0, 0.0, 180.0]),
    ([12.0, 25.0, 40.0], [-70.0, 10.0, 95.0]),
])
def test_a_pair_turns_a_body_as_it_turns_a_direction(rot_a, rot_b):
    a, b = basis_from_rotation(rot_a), basis_from_rotation(rot_b)
    turn = _portal_turn(a, b)
    for v in ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.3, -0.5, 0.8)):
        assert _turn(turn, v) == pytest.approx(map_direction(a, b, v), abs=1e-9)
    # The quaternion of the turn is the same turn, and composes with a
    # body's own as matrices do.
    assert np.asarray(_qmat(_quat_from_matrix(turn))) == pytest.approx(np.asarray(turn), abs=1e-9)
    q = (math.cos(0.3), 0.2, math.sin(0.3) * 0.5, -0.1)
    n = math.sqrt(sum(c * c for c in q))
    q = tuple(c / n for c in q)
    both = _qmat(_qmul(_quat_from_matrix(turn), q))
    assert np.asarray(both) == pytest.approx(np.asarray(turn) @ np.asarray(_qmat(q)), abs=1e-9)
