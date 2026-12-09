"""Walking into a body pushes it as momentum says: the player weighs
PLAYER_MASS (85 kg), so a body of *m* kg is pushed toward the player's speed
times ``85 / (85 + m)`` -- and from HEAVY_MASS (200 kg) it is not pushed.

(Before mass was kilograms the push was ``0.85 * speed / mass`` in a unit of
its own; this is the one behaviour the change to kilograms changed.)"""
import pytest

from engine.physics import rules
from engine.physics.soma import Soma
from tests.physics.test_dynamic_bodies import _drum_brush, _player, _prop, _world


def _pushed(mass, speed=120.0):
    """The body's speed along the walk right after the player walks into it
    (the push, with no step of the simulation after it)."""
    world = _world()
    prop = _prop(mass=mass)
    world.rebuild([_drum_brush(prop)])
    world.step(0.0, _player(vx=speed))
    return world.get_body(prop).velocity[0]


@pytest.mark.parametrize('speed', [120.0, 250.0])
def test_an_85_kg_player_pushes_a_20_kg_crate_at_85_105ths_of_its_speed(speed):
    assert _pushed(20.0, speed) == pytest.approx(speed * 85.0 / 105.0, rel=1e-9)
    assert _pushed(20.0, speed) == pytest.approx(rules.push_speed(speed, 20.0), rel=1e-9)


def test_a_body_as_heavy_as_the_player_goes_at_half_its_speed():
    assert _pushed(85.0) == pytest.approx(60.0, rel=1e-9)


def test_a_lighter_body_goes_faster_but_never_faster_than_the_player():
    light, standard, heavier = _pushed(5.0), _pushed(20.0), _pushed(150.0)
    assert 120.0 > light > standard > heavier > 0.0


@pytest.mark.parametrize('mass', [rules.HEAVY_MASS, 1000.0])
def test_a_200_kg_body_is_not_pushed(mass):
    assert Soma.HEAVY_MASS == 200.0
    assert _pushed(mass) == 0.0


def test_the_push_is_soma_s_rule():
    assert Soma.PLAYER_MASS == rules.PLAYER_MASS == 85.0
