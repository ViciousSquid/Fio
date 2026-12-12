"""What a barrel does around its explosion: it can burn
first, on a fixed fuse or one that damage hurries; it breaks into pieces,
or leaves a scorched husk knocked over or launched the way where it stands
lets it go; it leaves a burn mark on the floor, and a hard knock can set
it off. The explosion itself is unchanged
(tests/e2e/test_explosive_barrels.py)."""

import math

import time

import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart                                # noqa: E402
from engine.explosions import (BURN_FIRE_SINK, DEBRIS_MODEL_PATH,      # noqa: E402
                               EXPLOSIVE_DEFAULTS, HUSK_TINT, IMPACT_FULL_SPEED,
                               wreck_of)
from engine.prop_entity import Prop                                  # noqa: E402
from engine.spatial import SIM_TIER_KEY, TIER_DISTANT, TIER_NEAR      # noqa: E402
from tests.helpers.worlds import (box_brush, level_data, make_thing,  # noqa: E402
                                  room)

pytestmark = [pytest.mark.qt, pytest.mark.integration]

TICK = 1.0 / 60.0


def _barrel(name, x, z, y=0.0, **props):
    settings = {"model_path": "assets/models/Oil_Drum.obj", "explosive": True,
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


def _play(fio_session, clock, things, brushes=()):
    level = level_data(brushes=room(size=1600.0) + list(brushes),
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
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=2.0, fuse="fixed")])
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
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=1.0, fuse="fixed")])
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
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, husk_time=3.0, debris=0,
                                                 wreck="launched")])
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


def test_by_default_it_breaks_into_pieces_and_the_model_goes_at_once(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.explode_prop(barrel)
    assert barrel.properties.get("hidden") is True
    assert id(barrel) not in explosions.husks
    pieces = [t for t in session.state.things
              if t.properties.get("model_path") == DEBRIS_MODEL_PATH]
    assert len(pieces) == EXPLOSIVE_DEFAULTS["debris"] > 0
    assert all("tint" not in p.properties for p in pieces)      # its own paint


@pytest.mark.parametrize("leaves_husk, wreck", [(False, "pieces"), (True, "launched")])
def test_an_older_map_s_leaves_husk_still_means_what_it_did(leaves_husk, wreck):
    assert wreck_of({"leaves_husk": leaves_husk}) == wreck
    assert wreck_of({"leaves_husk": leaves_husk, "wreck": "husk"}) == "husk"
    assert wreck_of({}) == "pieces"


def _peak_and_travel(session, barrel, ticks):
    start = [float(v) for v in barrel.pos]
    peak = start[1]
    for _ in range(ticks):
        _step(session)
        peak = max(peak, float(barrel.pos[1]))
    travel = math.hypot(float(barrel.pos[0]) - start[0], float(barrel.pos[2]) - start[2])
    return peak - start[1], travel, [float(v) - s for v, s in zip(barrel.pos, start)]


def _blow(session, name, ticks=90):
    barrel = _named(session, name)
    session.logic.explosion_runtime.explode_prop(barrel)
    return _peak_and_travel(session, barrel, ticks)


def test_a_husk_that_stays_is_knocked_over_with_a_small_hop_at_most(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, wreck="husk", debris=0)])
    rise, travel, _moved = _blow(session, "b1")
    barrel = _named(session, "b1")
    assert id(barrel) in session.logic.explosion_runtime.husks
    assert rise < 30.0
    assert travel < 200.0


def test_a_standing_barrel_with_room_above_is_launched_up(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, wreck="launched",
                                                 debris=0)])
    rise, _travel, _moved = _blow(session, "b1")
    assert rise > 60.0


def test_launch_strength_sets_how_hard_it_is_thrown(fio_session, clock):
    session = _play(fio_session, clock, [
        _barrel("soft", -300.0, 0.0, wreck="launched", husk_launch=200.0, debris=0),
        _barrel("hard", 300.0, 0.0, wreck="launched", husk_launch=600.0, debris=0)])
    soft, _t, _m = _blow(session, "soft")
    hard, _t, _m = _blow(session, "hard")
    assert hard > soft * 2.0


def test_a_low_ceiling_keeps_a_launched_husk_down(fio_session, clock):
    lid = box_brush("lid", (-400.0, 106.0, 0.0), (160.0, 32.0, 160.0))
    session = _play(fio_session, clock, [
        _barrel("open", 400.0, 0.0, wreck="launched", debris=0),
        _barrel("under", -400.0, 0.0, wreck="launched", debris=0)], brushes=[lid])
    open_rise, _t, _m = _blow(session, "open")
    under_rise, _t, _m = _blow(session, "under")
    assert under_rise < open_rise * 0.6


def test_a_husk_beside_a_wall_is_thrown_away_from_it(fio_session, clock):
    # The room's east wall stands at x = 800.
    session = _play(fio_session, clock, [_barrel("b1", 760.0, 0.0, wreck="launched",
                                                 debris=0)])
    _rise, _travel, moved = _blow(session, "b1", ticks=30)
    assert moved[0] < -20.0


def test_a_lying_husk_shoots_along_its_length_not_up(fio_session, clock):
    session = _play(fio_session, clock, [
        _barrel("lying", 0.0, 0.0, y=40.0, wreck="launched", debris=0,
                rotation=[0.0, 0.0, 90.0]),
        _barrel("standing", 0.0, -400.0, wreck="launched", debris=0)])
    _step(session, 60)                          # settles on its side
    lying = _named(session, "lying")
    physics = session.logic.session_runtime.physics_world
    assert physics.get_body(lying).toppled
    lying_rise, lying_travel, moved = _blow(session, "lying", ticks=20)
    standing_rise, _t, _m = _blow(session, "standing", ticks=20)
    assert lying_rise < standing_rise * 0.5
    assert lying_travel > 40.0
    assert abs(moved[0]) > abs(moved[2])        # its length lies along x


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


@pytest.mark.parametrize("wreck", ["husk", "launched"])
def test_a_husk_stays_whole_and_throws_no_debris(fio_session, clock, wreck):
    # Only a barrel that breaks into pieces has debris, however many its
    # settings ask for.
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, wreck=wreck, debris=6)])
    explosions = session.logic.explosion_runtime
    explosions.explode_prop(_named(session, "b1"))
    assert id(_named(session, "b1")) in explosions.husks
    assert explosions.debris == []
    assert not [t for t in session.state.things
                if t.properties.get("model_path") == DEBRIS_MODEL_PATH]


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
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=2.0, fuse="fixed")])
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


def test_a_fixed_fuse_is_not_hurried_by_more_damage(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=2.0, fuse="fixed")])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    assert not explosions.damage_prop(barrel, 15)        # not yet: health 20
    assert id(barrel) not in explosions.burning
    explosions.damage_prop(barrel, 10)
    when = explosions.burning[id(barrel)][1]
    explosions.damage_prop(barrel, 500)
    assert explosions.burning[id(barrel)][1] == when


def test_a_hurried_fuse_catches_when_nearly_out_of_health_and_hits_shorten_it(
        fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=4.0,
                                                 fuse="damage")])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 14)
    assert id(barrel) not in explosions.burning
    explosions.damage_prop(barrel, 1)                    # a quarter left: it catches
    assert id(barrel) in explosions.burning
    left = explosions.burning[id(barrel)][1] - clock[0]
    assert left == pytest.approx(4.0)
    explosions.damage_prop(barrel, 2.5)                  # half of what is left
    assert explosions.burning[id(barrel)][1] - clock[0] == pytest.approx(2.0)
    explosions.damage_prop(barrel, 2.5)                  # the rest: it goes now
    _step(session, 2)
    assert id(barrel) in explosions.exploded


def test_a_hurried_fuse_goes_at_once_on_a_hit_bigger_than_its_health(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=4.0,
                                                 fuse="damage")])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 25)
    assert id(barrel) not in explosions.burning
    _step(session, 2)
    assert id(barrel) in explosions.exploded


def test_a_hurried_fuse_that_is_burning_goes_at_once_on_a_big_hit(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=4.0,
                                                 fuse="damage")])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 16)
    assert id(barrel) in explosions.burning
    explosions.damage_prop(barrel, 30)
    _step(session, 2)
    assert id(barrel) in explosions.exploded


# -- the default barrel: fire on its top when nearly out of health ------------

def _fire_foot(fire):
    """The foot of a FIRE Effect (it is centred on its position)."""
    return float(fire.pos[1]) - float(fire.properties["height"]) * 0.5


def _knock_over(session, barrel):
    """Knock *barrel* over onto its side and let it settle. Soma's own
    ``topple`` gives it just enough to go over; a far harder shove at its top
    tumbles it end over end, and where a tumble ends is chaotic."""
    physics = session.logic.session_runtime.physics_world
    body = physics.get_body(barrel)
    assert physics.topple(barrel, (1.0, 0.0, 0.0))
    for _ in range(240):
        _step(session)
        if body.toppled and not body.awake:
            break
    assert body.toppled


def test_by_default_a_barrel_nearly_out_of_health_catches_fire_on_its_top(
        fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    assert EXPLOSIVE_DEFAULTS["fuse"] == "damage" and EXPLOSIVE_DEFAULTS["burn_time"] > 0
    explosions.damage_prop(barrel, 14)
    assert id(barrel) not in explosions.burning
    explosions.damage_prop(barrel, 2)                    # nearly out: it catches
    assert id(barrel) in explosions.burning
    fire = _named(session, "b1_fire")
    lo, hi = explosions.box(barrel)
    assert _fire_foot(fire) == pytest.approx(hi[1] - BURN_FIRE_SINK)   # on its top...
    assert abs(float(fire.pos[0]) - (lo[0] + hi[0]) * 0.5) < 2.0
    _step(session, int(EXPLOSIVE_DEFAULTS["burn_time"] / TICK) + 5)
    assert id(barrel) in explosions.exploded             # ...and then it goes


def test_a_burning_barrel_knocked_over_keeps_burning_from_its_side_and_explodes(
        fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=8.0,
                                                 impact_damage=False)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 16)
    when = explosions.burning[id(barrel)][1]
    standing_top = explosions.box(barrel)[1][1]
    _knock_over(session, barrel)
    assert id(barrel) in explosions.burning              # still burning...
    assert explosions.burning[id(barrel)][1] == when     # ...on the same fuse
    fire = _named(session, "b1_fire")
    lo, hi = explosions.box(barrel)
    assert hi[1] < standing_top - 15.0                    # lying: lower than it stood
    assert _fire_foot(fire) == pytest.approx(hi[1] - BURN_FIRE_SINK, abs=0.6)  # highest point,
    assert abs(float(fire.pos[0]) - (lo[0] + hi[0]) * 0.5) < 2.0   # over its middle
    _step(session, int(max(when - clock[0], 0.0) / TICK) + 5)
    assert id(barrel) in explosions.exploded


def test_a_barrel_lying_down_catches_fire_too(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, impact_damage=False)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    _knock_over(session, barrel)
    explosions.damage_prop(barrel, 16)
    assert id(barrel) in explosions.burning


def test_the_fire_stays_on_the_top_while_the_barrel_is_pushed(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=30.0,
                                                 impact_damage=False)])
    barrel = _named(session, "b1")
    explosions = session.logic.explosion_runtime
    explosions.damage_prop(barrel, 16)
    physics = session.logic.session_runtime.physics_world
    physics.wake(barrel, [200.0, 0.0, 0.0])               # slid, not tipped
    _step(session, 30)
    fire = _named(session, "b1_fire")
    lo, hi = explosions.box(barrel)
    assert id(barrel) in explosions.burning
    assert float(barrel.pos[0]) > 10.0
    assert abs(float(fire.pos[0]) - (lo[0] + hi[0]) * 0.5) < 3.0


# -- the flame burns what touches it -------------------------------------------

def test_a_burning_barrel_s_flame_burns_the_player_touching_it(fio_session, clock):
    import glm
    from engine.explosions import BURN_DAMAGE, BURN_PULSE
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=30.0,
                                                 impact_damage=False)])
    logic = session.logic
    explosions = logic.explosion_runtime
    explosions.damage_prop(_named(session, "b1"), 16)
    fire = _named(session, "b1_fire")
    player = logic.player_runtime.player
    health = logic.player_runtime.player_health
    _step(session)
    # Standing on the barrel, in its flame.
    player.pos = glm.vec3(float(fire.pos[0]), _fire_foot(fire) + player.height * 0.5,
                          float(fire.pos[2]))
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    _step(session, int(BURN_PULSE * 2 / TICK) + 2)
    assert logic.player_runtime.player_health <= health - BURN_DAMAGE


def test_the_flame_does_not_burn_the_player_away_from_it(fio_session, clock):
    import glm
    from engine.explosions import BURN_PULSE
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=30.0,
                                                 impact_damage=False)])
    logic = session.logic
    logic.explosion_runtime.damage_prop(_named(session, "b1"), 16)
    player = logic.player_runtime.player
    player.pos = glm.vec3(200.0, player.pos.y, 0.0)
    health = logic.player_runtime.player_health
    _step(session, int(BURN_PULSE * 4 / TICK))
    assert logic.player_runtime.player_health == health


def test_the_flame_burns_a_monster_in_it_and_blames_who_lit_it(fio_session, clock):
    from editor.things import Monster
    from engine.explosions import BURN_PULSE
    lighter = make_thing(Monster, "lighter", (-500.0, 64.0, 0.0), health=500)
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=30.0,
                                                 impact_damage=False), lighter])
    logic = session.logic
    lighter = _named(session, "lighter")
    logic.explosion_runtime.damage_prop(_named(session, "b1"), 16, source=lighter)
    fire = _named(session, "b1_fire")
    victim = make_thing(Monster, "victim", (float(fire.pos[0]), 0.0, float(fire.pos[2])),
                        health=500)
    victim.pos = [float(fire.pos[0]), float(fire.pos[1]), float(fire.pos[2])]
    logic.world_runtime.monster_things.append(victim)
    _step(session, int(BURN_PULSE * 2 / TICK) + 2)
    assert victim.properties["health"] < 500
    assert victim.properties["_aggro_target"] == id(lighter)
