"""A loaded save puts physics bodies where it saved them, and they stay there.

A restore is an overlay (engine.savegame._overlay_entities): it assigns each
saved thing's ``pos`` and ``rotation``. Soma reads a body's placement only
when told to, so a sleeping body used to keep its row where the live session
had it -- raycasts and the player's proxy found it there -- and, when woken,
was written back there; an awake one was on its very next step. Soma now
takes the restored placements (Soma.restore_placements), stopped.
"""

import pytest

pytest.importorskip("PyQt5")

from engine import savegame                                          # noqa: E402
from engine.prop_entity import prop_physics                          # noqa: E402
from tests.e2e.test_explosive_barrels import _named, _play, _step    # noqa: E402
from tests.e2e.test_explosive_barrels import clock                   # noqa: E402,F401
from tests.helpers.worlds import make_thing                          # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


def _crate(name, x):
    return make_thing(prop_physics, name, (x, 0.0, 0.0), model_path="Oil_Drum.obj",
                      topples=False)


def _settle(session, body, limit=600):
    for _ in range(limit):
        if not body.awake:
            return
        _step(session)
    raise AssertionError("the body never came to rest")


def _pos(entity):
    return [round(float(v), 3) for v in entity.pos]


def test_a_sleeping_body_is_restored_and_stays_where_it_was_saved(fio_session, clock):
    session = _play(fio_session, clock, [_crate("crate", 90.0)])
    crate = _named(session, "crate")
    physics = session.logic.session_runtime.physics_world
    body = physics.get_body(crate)
    _settle(session, body)
    saved_pos = _pos(crate)
    snapshot = savegame.build_snapshot(session.logic)

    physics.impulse(crate, (20.0 * 400.0, 20.0 * 150.0, 0.0))
    _settle(session, body)
    assert _pos(crate) != saved_pos

    savegame.restore_snapshot(session.logic, snapshot)
    assert _pos(crate) == saved_pos
    _step(session, 30)
    assert _pos(crate) == saved_pos, "the body went back to where the live session had it"
    physics.wake(crate)
    _step(session, 30)
    assert _pos(crate) == pytest.approx(saved_pos, abs=1.0)


def test_a_moving_body_is_restored_stopped_where_it_was_saved(fio_session, clock):
    session = _play(fio_session, clock, [_crate("crate", 90.0)])
    crate = _named(session, "crate")
    physics = session.logic.session_runtime.physics_world
    body = physics.get_body(crate)
    _settle(session, body)
    saved_pos = _pos(crate)
    snapshot = savegame.build_snapshot(session.logic)

    physics.impulse(crate, (20.0 * 400.0, 20.0 * 150.0, 0.0))
    _step(session, 3)
    assert body.awake

    savegame.restore_snapshot(session.logic, snapshot)
    assert list(body.velocity) == [0.0, 0.0, 0.0]
    _step(session, 30)
    assert _pos(crate) == pytest.approx(saved_pos, abs=1.0)
