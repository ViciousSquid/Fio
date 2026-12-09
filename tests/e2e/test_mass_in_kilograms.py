"""Mass is kilograms: content made before (masses in a unit where the
standard body weighed 1) plays exactly as it did. An explosion's and a
shot's push on a 20 kg body give it the velocity a mass-1 body got before --
the expected values are worked out here from the old formulas -- and a map
saved before kilograms has its masses brought to kilograms as it loads."""

import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart                                # noqa: E402
from engine.prop_entity import prop_physics                          # noqa: E402
from tests.e2e.test_explosive_barrels import _named, _play, _shoot   # noqa: E402,F401
from tests.e2e.test_explosive_barrels import clock                   # noqa: E402,F401
from tests.helpers.worlds import make_thing, room                    # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]


def _crate(name, x, **props):
    return make_thing(prop_physics, name, (x, 0.0, 0.0), model_path="Oil_Drum.obj",
                      topples=False, **props)


def test_a_blast_moves_a_20_kg_crate_as_it_moved_a_mass_1_crate(fio_session, clock):
    session = _play(fio_session, clock, [_crate("crate", 90.0, mass=20.0)])
    crate = _named(session, "crate")
    logic = session.logic
    physics = logic.session_runtime.physics_world
    body = physics.get_body(crate)
    assert body.mass == 20.0
    centre = (0.0, 30.0, 0.0)
    radius, force = 200.0, 400.0
    bx, by, bz = logic.explosion_runtime.centre(crate)
    hx, hy, hz = bx - centre[0], by - centre[1], bz - centre[2]
    d = (hx * hx + hy * hy + hz * hz) ** 0.5
    before = list(body.velocity)
    logic.explosion_runtime.blast(centre, radius, 0, force)
    # The old formula: an impulse of force * falloff on a body of mass 1.
    old_mass = 1.0
    push = force * max(0.0, 1.0 - d / radius) / old_mass
    expected = [hx / d * push, max(hy / d, 0.25) * push, hz / d * push]
    after = body.velocity
    assert [a - b for a, b in zip(after, before)] == pytest.approx(expected, rel=1e-9, abs=1e-9)


def test_a_shot_jolts_a_20_kg_barrel_as_it_jolted_a_mass_1_barrel(fio_session, clock):
    session = _play(fio_session, clock, [_crate("drum", 0.0, mass=20.0, explosive=True,
                                                explosive_health=1000)])
    drum = _named(session, "drum")
    physics = session.logic.session_runtime.physics_world
    _shoot(session, drum, damage=10, origin=(0.0, 0.0, 300.0))      # along -z
    old_shot_push, old_mass = 0.6, 1.0
    assert physics.get_body(drum).velocity[2] == pytest.approx(
        -old_shot_push * 10 / old_mass, rel=1e-9)


def test_an_old_map_s_masses_load_as_kilograms(fio_session):
    """A map with no ``mass_unit``: its masses are the old unit, times 20."""
    old = {
        "version": 5,
        "brushes": room(size=1600.0),
        "things": [make_thing(PlayerStart, "spawn", (500.0, 40.0, 500.0)).to_dict(),
                   _crate("crate", 90.0, mass=1.0).to_dict(),
                   _crate("heavy", -200.0, mass=10.0).to_dict()],
    }
    session = fio_session(old).start_play()
    physics = session.logic.session_runtime.physics_world
    assert physics.get_body(_named(session, "crate")).mass == 20.0
    heavy = physics.get_body(_named(session, "heavy"))
    assert heavy.mass == 200.0 == physics.HEAVY_MASS                # still heavy
