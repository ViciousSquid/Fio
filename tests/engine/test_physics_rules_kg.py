"""Mass is real kilograms everywhere: maps, saves, the editor and Soma hold
the same number, and the player weighs 85 kg."""

import pytest

from engine import physics
from engine.physics import rules
from engine.physics.rules import (BOUNCE_MASS, HEAVY_MASS, LEGACY_MASS_TO_KG, MIN_MASS,
                                  PLAYER_MASS, STANDARD_MASS, SV_GRAVITY, push_speed,
                                  restitution)


def test_the_rules_are_kilograms():
    assert PLAYER_MASS == 85.0
    assert HEAVY_MASS == 200.0
    assert STANDARD_MASS == 20.0
    assert BOUNCE_MASS == STANDARD_MASS
    assert LEGACY_MASS_TO_KG == 20.0
    assert MIN_MASS == pytest.approx(0.01 * LEGACY_MASS_TO_KG)
    assert physics.PLAYER_MASS is PLAYER_MASS and physics.push_speed is push_speed
    # The display-only conversion is gone: the stored number is kilograms.
    for gone in ('KG_PER_MASS', 'mass_to_kg', 'kg_to_mass', 'PUSH_SCALE'):
        assert not hasattr(rules, gone)


def test_the_standard_crate_and_the_push_limit_are_believable_weights():
    metre = SV_GRAVITY / 9.81                           # world units per metre
    assert 0.7 < 64.0 / metre < 0.9                     # the standard cube, ~0.8 m
    assert STANDARD_MASS == 20.0 and HEAVY_MASS == 200.0


@pytest.mark.parametrize('bounciness', [0.0, 0.3, 0.6, 1.0])
def test_bounce_is_whole_at_20_kg_and_gone_at_200(bounciness):
    assert restitution(bounciness, 20.0) == bounciness
    assert restitution(bounciness, 5.0) == bounciness
    assert restitution(bounciness, 200.0) == 0.0
    assert restitution(bounciness, 1000.0) == 0.0


@pytest.mark.parametrize('old_mass', [0.01, 0.5, 1.0, 2.5, 5.0, 9.0, 10.0, 40.0])
def test_bounce_fades_with_mass_exactly_as_it_did_in_the_old_unit(old_mass):
    """Before kilograms: whole at mass 1 or less, gone at HEAVY_MASS 10."""
    old = 0.6 * min(1.0, max(0.0, (10.0 - old_mass) / (10.0 - 1.0)))
    assert restitution(0.6, old_mass * LEGACY_MASS_TO_KG) == pytest.approx(old, abs=1e-12)


def test_pushing_follows_momentum():
    v = 300.0
    assert push_speed(v, 20.0) == pytest.approx(v * 85.0 / 105.0)
    assert push_speed(v, 85.0) == pytest.approx(v / 2.0)
    assert push_speed(v, 0.0) == pytest.approx(v)
    assert push_speed(v, 200.0) == pytest.approx(v * 85.0 / 285.0)
