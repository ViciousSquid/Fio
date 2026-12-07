"""Mass in the editor is real kilograms; maps and Soma keep their own unit."""

import pytest

from engine.physics.rules import HEAVY_MASS, KG_PER_MASS, SV_GRAVITY, kg_to_mass, mass_to_kg


def test_kilograms_round_trip():
    for mass in (0.01, 1.0, 7.5, HEAVY_MASS):
        assert kg_to_mass(mass_to_kg(mass)) == pytest.approx(mass)


def test_the_standard_crate_and_the_push_limit_are_believable_weights():
    metre = SV_GRAVITY / 9.81                           # world units per metre
    assert 0.7 < 64.0 / metre < 0.9                     # the standard cube, ~0.8 m
    assert mass_to_kg(1.0) == KG_PER_MASS == 20.0
    assert mass_to_kg(HEAVY_MASS) == 200.0
