"""What a barrel does around its explosion, as Doom 3's do: it can burn
first, the explosion throws it up as a scorched husk with pieces of its
wall, leaves a burn mark on the floor, and a hard knock can set it off.
The explosion itself is unchanged (tests/e2e/test_explosive_barrels.py)."""

import time

import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart                                # noqa: E402
from engine.explosions import (DEBRIS_MODEL_PATH, HUSK_TINT,          # noqa: E402
                               IMPACT_FULL_SPEED)
from engine.prop_entity import Prop                                  # noqa: E402
from engine.spatial import SIM_TIER_KEY, TIER_DISTANT, TIER_NEAR      # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room        # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

TICK = 1.0 / 60.0


def _barrel(name, x, z, y=0.0, **props):
    settings = {"model_path": "Oil_Drum.obj", "explosive": True,
                "explosive_health": 20, "explosion_damage": 40,
                "explosion_radius": 200.0, "explosion_force": 400.0,
                "physics_enabled": True, "gravity": True, "no_collision": False}
    settings.update(props)
    return make_thing(Prop, name, (x, y, z), **settings)


@pytest.fixture
def clock(monkeypatch):
    import engine.entity_table as et
    now = [et._CLOCK_ORIGIN + 1000.0]
    monkeypatch.setattr(time, "perf_counter", lambda: now[0])
    return now


def _play(fio_session, clock, things):
    level = level_data(brushes=room(size=1600.0),
                       things=[make_thing(PlayerStart, "spawn", (500.0, 40.0, 500.0))]
                       + list(things))
    session = fio_session(level).start_play()
    session.clock = clock
    _step(session, 2)
    if session.logic.session_runtime.physics_world is None:
        pytest.skip("physics is off")
    return session


def _step(session, ticks=1):
    for _ in range(ticks):
        session.clock[0] += TICK
        session.step(1)


def _named(session, name):
    return next(t for t in session.state.things if t.properties.get("name") == name)


def _outputs(session):
    fired = []
    io = session.logic.io_manager
    real = io.fire_output

    def spy(entity, output, *args, **kwargs):
        fired.append((entity.properties.get("name"), output))
        return real(entity, output, *args, **kwargs)

    io.fire_output = spy
    return fired


def test_a_barrel_with_a_burn_time_burns_and_then_explodes(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=2.0)])
    fired = _outputs(session)
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 25)
    assert id(barrel) in explosions.burning
    assert ("b1", "OnBurn") in fired
    fire = _named(session, "b1_fire")
    assert fire in session.logic.session_runtime.session_things
    explosions.damage_prop(barrel, 500)          # burning: no hurry
    _step(session, 60)
    assert id(barrel) not in explosions.exploded
    _step(session, 70)
    assert id(barrel) in explosions.exploded
    assert ("b1", "OnExplode") in fired
    assert fire not in session.state.things      # the fire went with it


def test_a_burning_barrel_held_by_big_world_holds_its_time(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=1.0)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 25)
    barrel.properties[SIM_TIER_KEY] = TIER_DISTANT
    _step(session, 180)
    assert id(barrel) not in explosions.exploded
    barrel.properties[SIM_TIER_KEY] = TIER_NEAR
    _step(session, 70)
    assert id(barrel) in explosions.exploded


def test_the_explosion_throws_a_scorched_husk_that_goes_in_time(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, husk_time=3.0, debris=0)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.explode_prop(barrel)
    assert id(barrel) in explosions.husks
    assert not barrel.properties.get("hidden")
    assert barrel.properties["tint"] == HUSK_TINT
    _step(session, 12)
    assert float(barrel.pos[1]) > 20.0           # thrown up
    _step(session, 120)
    # And down again: upright its origin is on the floor, on its side a
    # radius above it.
    assert float(barrel.pos[1]) < 30.0
    assert not barrel.properties.get("hidden")
    _step(session, 70)
    assert barrel.properties.get("hidden") is True
    assert id(barrel) not in explosions.husks
    session.stop_play()
    assert "tint" not in barrel.properties and not barrel.properties.get("hidden")


def test_without_a_husk_the_model_goes_at_once(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, leaves_husk=False)])
    barrel = _named(session, "b1")
    session.logic.explosion_runtime.explode_prop(barrel)
    assert barrel.properties.get("hidden") is True


def test_debris_is_thrown_out_and_goes(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, debris=3)])
    explosions = session.logic.explosion_runtime
    explosions.explode_prop(_named(session, "b1"))
    pieces = [t for t in session.state.things
              if t.properties.get("model_path") == DEBRIS_MODEL_PATH]
    assert len(pieces) == 3
    physics = session.logic.session_runtime.physics_world
    assert all(physics.get_body(p) is not None for p in pieces)
    _step(session, 20)
    assert any(abs(float(p.pos[0])) + abs(float(p.pos[2])) > 30.0 for p in pieces)
    _step(session, 60 * 9)
    assert not any(p in session.state.things for p in pieces)
    assert explosions.debris == []


def test_the_explosion_scorches_the_floor(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, debris=0)])
    blood = session.logic.combat_runtime.blood
    count = blood.count
    session.logic.explosion_runtime.explode_prop(_named(session, "b1"))
    assert blood.count == count + 1


def test_a_hard_knock_sets_a_barrel_off_and_a_soft_one_does_not(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("high", 0.0, 0.0, y=900.0),
                                         _barrel("low", 400.0, 0.0, y=40.0)])
    explosions = session.logic.explosion_runtime
    physics = session.logic.session_runtime.physics_world
    high, low = _named(session, "high"), _named(session, "low")
    physics.wake(high, [0.0, -IMPACT_FULL_SPEED, 0.0])
    physics.wake(low)
    _step(session, 120)
    assert id(high) in explosions.exploded or any(
        p is high for _when, p in explosions.pending)
    assert id(low) not in explosions.exploded and id(low) not in explosions.damage_taken


def test_a_saved_game_keeps_a_burning_barrel_burning(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=2.0)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 25)
    _step(session, 30)
    saved = explosions.capture()
    ident = barrel.properties["id"]
    assert saved["burning"][ident] == pytest.approx(1.5, abs=0.05)
    explosions.restore(saved)
    assert id(barrel) in explosions.burning
    _step(session, 100)
    assert id(barrel) in explosions.exploded
