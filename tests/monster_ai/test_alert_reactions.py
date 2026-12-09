"""What else makes a monster stop, face and go to look (engine.monster_alert),
and what sound cannot get through.

* an explosion is heard at EXPLOSION_LOUDNESS times a monster's hearing range;
* sound (noises and shouts) does not travel through walls: it reaches a
  listener in reach only along a clear line, tested once per noise and
  listener, never for one out of reach; an open doorway lets it through;
* a body seen while patrolling or investigating, a death seen, a hurt from
  an attacker it cannot see and a player's shot landing (or projectile
  passing) nearby each start the 'alert' phase (yellow "!") the same tick and
  then an investigation; none of them reaches a sleeping or parked monster,
  except that a hurt wakes the hurt monster.

Every test drives ``MonsterAI.update`` with an explicit delta against the
production LogicThread and SpatialGrid (tests/monster_ai/conftest.py), on
both AI paths where both apply.
"""

import math

import glm
import pytest

from engine.explosions import EXPLOSION_LOUDNESS
from engine.items import WeaponSpec
from engine.logic_combat import PLAYER_PROJECTILE_OWNER
from engine.monster_constants import (
    ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_NONE, ALERT_ICON_SEEN,
    ALERT_SECONDS, AWARENESS_SUSPICIOUS, BODY_CHECK_SECONDS, BODY_LOOK_EXTRA_TURNS,
    DEATH_ALERT_SECONDS, LOOK_AROUND_PAUSE_SECONDS, LOOK_AROUND_TURNS,
    LOOK_AROUND_TURN_SECONDS, MONSTER_SIGHT_RANGE, SHOT_NOTICE_RADIUS)
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
GUARD_AT = (2000.0, 96.0, 0.0)
FAR_PLAYER = (-4000.0, 0.0, 0.0)
PATHS = pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
PER_TURN = LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS
#: A solid wall across x = 1700, between the guard and anything west of it.
WALL = box_brush("wall", (1700.0, 200.0, 0.0), (32.0, 400.0, 3200.0))
#: The same wall with an open doorway 200 wide at z = 0.
DOORWAY = [box_brush("wall_n", (1700.0, 200.0, 850.0), (32.0, 400.0, 1500.0)),
           box_brush("wall_s", (1700.0, 200.0, -850.0), (32.0, 400.0, 1500.0))]
GUN = WeaponSpec(mode="hitscan", damage=10, range=9000.0, cooldown=0.1, pellets=1,
                 spread=0.0, ammo=0, ammo_per_shot=0, sound="", noise=0.0,
                 muzzle_flash="", projectile_speed=0.0)


def _ticks(seconds):
    return int(round(seconds / TICK))


def _run(ai, seconds):
    for _ in range(_ticks(seconds)):
        ai.update(TICK)


def _run_until(ai, condition, seconds, what):
    for _ in range(_ticks(seconds)):
        ai.update(TICK)
        if condition():
            return
    raise AssertionError("not within %.1f s: %s" % (seconds, what))


def _icon(monster):
    return monster.properties.get("alert_icon", ALERT_ICON_NONE)


def _inv(ai, monster):
    return ai.monster_states.get(id(monster), {}).get("investigation")


def _flat(a, b):
    return math.hypot(a[0] - b[0], a[2] - b[2])


def _world(ai_world, monster_factory, flat_ground, dense, things=(), extra=(),
           player=FAR_PLAYER, **guard_props):
    guard_props.setdefault("can_hear", True)
    guard_props.setdefault("sight", float(MONSTER_SIGHT_RANGE))
    guard_props.setdefault("angle", 0.0)
    guard = monster_factory("Guard", GUARD_AT, **guard_props)
    ai, logic = ai_world(brushes=list(flat_ground) + list(extra),
                         things=[guard] + list(things), player_pos=player)
    logic.collision_runtime.refresh_collision_brushes_cache()
    ai.DENSE_UPDATE = dense
    ai.update(TICK)
    ai.alerts.log = []
    return ai, logic, guard


def _log(ai):
    return [(kind, m.name) for kind, m, _icon in ai.alerts.log]


def _noise(logic, pos, source="gunfire", loudness=1.0):
    logic.combat_runtime._emit_noise_event(pos, source=source, loudness=loudness)


# ---------------------------------------------------------------------------
# Explosions are loud
# ---------------------------------------------------------------------------

@PATHS
def test_an_explosion_beyond_hearing_range_but_within_twice_it_is_investigated(
        monster_factory, ai_world, flat_ground, dense, monkeypatch):
    import engine.monster_ai as monster_ai
    lines = []
    monkeypatch.setattr(monster_ai, "debug_log", lambda cat, line: lines.append(line))
    assert EXPLOSION_LOUDNESS == 2.0
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, sight=600.0)
    ai.monster_debug_active = True
    blast = (2000.0, 96.0, 1000.0)                  # 1000 away: past 600, inside 1200
    _noise(logic, blast)                            # a gunshot there: out of reach
    _run(ai, 0.2)
    assert _icon(guard) == ALERT_ICON_NONE
    _noise(logic, blast, source="explosion", loudness=EXPLOSION_LOUDNESS)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    assert _inv(ai, guard)["target"] == pytest.approx(list(blast))
    assert any("heard an explosion" in line for line in lines), lines
    _run(ai, ALERT_SECONDS)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    before = _flat(guard.pos, blast)
    _run(ai, 1.0)
    assert _flat(guard.pos, blast) < before - 50.0, "it is not going to the blast"


# ---------------------------------------------------------------------------
# Sound does not travel through walls
# ---------------------------------------------------------------------------

@PATHS
def test_a_noise_behind_a_solid_wall_is_not_heard_and_is_tested_once(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, extra=[WALL])
    tests = ai.alerts.sound_line_tests
    _noise(logic, (1500.0, 96.0, 0.0))              # 500 away: in reach, behind the wall
    _run(ai, 1.0)
    assert _icon(guard) == ALERT_ICON_NONE and _inv(ai, guard) is None
    # One line test for that noise and that listener, not one a tick.
    assert ai.alerts.sound_line_tests == tests + 1


@PATHS
def test_the_same_noise_through_an_open_doorway_is_heard(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, extra=DOORWAY)
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD


@PATHS
def test_a_noise_out_of_reach_costs_no_line_test(monster_factory, ai_world, flat_ground,
                                                 dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, sight=300.0)
    tests = ai.alerts.sound_line_tests
    _noise(logic, (1500.0, 96.0, 0.0))
    _run(ai, 0.5)
    assert ai.alerts.sound_line_tests == tests
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_a_shout_through_a_wall_is_not_heard(monster_factory, ai_world, flat_ground, dense):
    """B is in A's earshot, out of the player's sight, but behind a wall."""
    a = monster_factory("A", (2000.0, 96.0, 0.0), can_hear=True, sight=1024.0)
    b = monster_factory("B", (2000.0, 96.0, 900.0), can_hear=True, sight=1024.0)
    wall = box_brush("between", (2000.0, 200.0, 450.0), (3000.0, 400.0, 32.0))
    ai, logic = ai_world(brushes=list(flat_ground) + [wall], things=[a, b],
                         player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    ai.update(TICK)
    ai.alerts.log = []
    logic.player_runtime.player.pos = glm.vec3(1300.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(a) == ALERT_ICON_SEEN
    assert _icon(b) == ALERT_ICON_NONE and _inv(ai, b) is None
    assert _log(ai) == [("seen", "A")]


# ---------------------------------------------------------------------------
# (a) A body
# ---------------------------------------------------------------------------

@PATHS
def test_a_monster_that_sees_a_body_goes_to_look_longer_and_reacts_to_it_once(
        monster_factory, ai_world, flat_ground, dense):
    body = monster_factory("Body", (1500.0, 96.0, 300.0), dead=True)
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, things=[body])
    _run_until(ai, lambda: _icon(guard) == ALERT_ICON_HEARD, BODY_CHECK_SECONDS + 0.2,
               "see the body")
    inv = _inv(ai, guard)
    assert inv["kind"] == "body" and inv["phase"] == "alert"
    assert inv["target"][0] == pytest.approx(1500.0) and inv["target"][2] == pytest.approx(300.0)
    assert _log(ai) == [("body", "Guard")]
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "look", 15.0,
               "reach the body")
    assert _flat(guard.pos, body.pos) < 100.0
    looked = 0
    while (_inv(ai, guard) or {}).get("phase") == "look":
        ai.update(TICK)
        looked += 1
        assert looked < _ticks(30.0)
    # Centred on the body, longer than a noise's look around.
    assert looked * TICK == pytest.approx((LOOK_AROUND_TURNS + BODY_LOOK_EXTRA_TURNS) * PER_TURN,
                                          abs=2 * TICK)
    state = ai.monster_states[id(guard)]
    assert state["awareness"] == AWARENESS_SUSPICIOUS and state["alertness"] > 0.0
    # Home again past the same body: no second reaction.
    _run_until(ai, lambda: _inv(ai, guard) is None, 15.0, "walk home")
    _run(ai, 2.0)
    assert _log(ai) == [("body", "Guard")]
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_a_body_behind_a_wall_is_not_seen(monster_factory, ai_world, flat_ground, dense):
    body = monster_factory("Body", (1500.0, 96.0, 0.0), dead=True)
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, things=[body],
                              extra=[WALL])
    _run(ai, 1.0)
    assert _log(ai) == [] and _icon(guard) == ALERT_ICON_NONE


def test_no_bodies_no_body_checks(monster_factory, ai_world, flat_ground, monkeypatch):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, True)
    calls = []
    monkeypatch.setattr(ai.alerts, "_look_for_bodies", lambda *a: calls.append(a))
    _run(ai, 1.0)
    assert calls == [] and ai.alerts.bodies == {}


# ---------------------------------------------------------------------------
# (b) Hurt by an attacker it cannot see
# ---------------------------------------------------------------------------

def _shoot_at(logic, monster, origin, offset=(0.0, 0.0, 0.0)):
    start = glm.vec3(*origin)
    aim = glm.vec3(float(monster.pos[0]) + offset[0], float(monster.pos[1]) + offset[1],
                   float(monster.pos[2]) + offset[2])
    return logic.combat_runtime._fire_rays(GUN, start, [glm.normalize(aim - start)])


@PATHS
def test_shot_from_out_of_sight_it_faces_the_shooter_and_goes_to_look(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, angle=90.0)
    shooter = (-4000.0, 100.0, 0.0)
    assert _shoot_at(logic, guard, shooter) == [True]
    assert guard.properties["health"] == 90
    assert _icon(guard) == ALERT_ICON_HEARD, "no '!' the moment it was hurt"
    inv = _inv(ai, guard)
    assert inv["kind"] == "hurt"
    # The shooter's position, not the hit point.
    assert inv["target"] == pytest.approx(list(FAR_PLAYER), abs=1.0)
    assert guard.properties["angle"] == pytest.approx(270.0)
    assert _log(ai) == [("hurt", "Guard")]
    _run(ai, ALERT_SECONDS + TICK)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    x = guard.pos[0]
    _run(ai, 1.0)
    assert guard.pos[0] < x - 50.0, "it is not going toward the shooter"


@PATHS
def test_hurt_it_turns_and_seeing_the_player_chases_with_a_red_bang(
        monster_factory, ai_world, flat_ground, dense):
    # 1400 away: beyond sight range, inside a glance once it faces that way.
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, angle=90.0,
                              player=(600.0, 0.0, 0.0))
    _shoot_at(logic, guard, (600.0, 100.0, 0.0))
    assert _icon(guard) == ALERT_ICON_HEARD
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN
    assert _inv(ai, guard)["phase"] == "hunt"
    assert _log(ai) == [("hurt", "Guard"), ("seen", "Guard")]


@PATHS
def test_hurt_while_it_sees_the_player_changes_nothing(monster_factory, ai_world,
                                                       flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              player=(1300.0, 0.0, 0.0))
    assert _icon(guard) == ALERT_ICON_SEEN
    ai.alerts.log = []
    _shoot_at(logic, guard, (1300.0, 100.0, 0.0))
    assert _icon(guard) == ALERT_ICON_SEEN and _inv(ai, guard) is None
    assert _log(ai) == []


@PATHS
def test_a_sleeping_monster_hurt_wakes_and_goes_to_look(monster_factory, ai_world,
                                                        flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense, awake=False)
    assert guard.properties["awake"] is False
    _shoot_at(logic, guard, (-4000.0, 100.0, 0.0))
    assert guard.properties["awake"] is True
    assert _icon(guard) == ALERT_ICON_HEARD
    ai.update(TICK)
    assert _inv(ai, guard)["kind"] == "hurt"


def test_a_player_projectile_hurt_points_at_the_player(monster_factory, ai_world,
                                                       flat_ground):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, True)
    logic.combat_runtime._projectile_damage(guard, 5, PLAYER_PROJECTILE_OWNER)
    assert _inv(ai, guard)["kind"] == "hurt"
    assert _inv(ai, guard)["target"] == pytest.approx(list(FAR_PLAYER), abs=1.0)


# ---------------------------------------------------------------------------
# (c) Seeing another monster die
# ---------------------------------------------------------------------------

@PATHS
def test_seeing_a_monster_die_it_goes_to_the_spot_at_once(monster_factory, ai_world,
                                                          flat_ground, dense):
    victim = monster_factory("Victim", (2000.0, 96.0, 600.0))
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              things=[victim], angle=180.0)
    ai._apply_monster_damage(victim, 1000, attacker=None)
    assert victim.properties["dead"]
    assert _icon(guard) == ALERT_ICON_HEARD, "no '!' the moment it saw the death"
    inv = _inv(ai, guard)
    assert inv["kind"] == "death" and inv["left"] == pytest.approx(DEATH_ALERT_SECONDS)
    assert inv["target"][2] == pytest.approx(600.0)
    assert ("death", "Guard") in _log(ai)
    _run(ai, DEATH_ALERT_SECONDS + TICK)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "look", 12.0,
               "reach the spot")
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") != "look", 15.0,
               "look around")
    # It saw this body die: it does not react to it again as a found body.
    assert ("body", "Guard") not in _log(ai)


@PATHS
def test_a_death_behind_a_wall_is_not_seen(monster_factory, ai_world, flat_ground, dense):
    victim = monster_factory("Victim", (1500.0, 96.0, 0.0))
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              things=[victim], extra=[WALL])
    ai._apply_monster_damage(victim, 1000, attacker=None)
    assert _inv(ai, guard) is None and _icon(guard) == ALERT_ICON_NONE


# ---------------------------------------------------------------------------
# (d) Shots landing nearby
# ---------------------------------------------------------------------------

#: Behind the guard: a bullet aimed past it strikes here.
BACKSTOP = box_brush("backstop", (2150.0, 200.0, 0.0), (32.0, 400.0, 3200.0))


@PATHS
def test_a_bullet_striking_nearby_sends_it_to_where_the_shot_came_from(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              extra=[BACKSTOP])
    shooter = (-2000.0, 100.0, 100.0)
    # Past the guard (it is not hit) into the backstop, within the radius.
    assert _shoot_at(logic, guard, shooter, offset=(150.0, 4.0, 100.0)) == [False]
    assert guard.properties["health"] == 100
    assert _icon(guard) == ALERT_ICON_HEARD
    inv = _inv(ai, guard)
    assert inv["kind"] == "shot" and inv["target"] == pytest.approx(list(shooter))
    assert _log(ai) == [("shot", "Guard")]


@PATHS
def test_a_bullet_striking_far_off_is_not_noticed(monster_factory, ai_world, flat_ground,
                                                  dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              extra=[BACKSTOP])
    _shoot_at(logic, guard, (-2000.0, 100.0, 800.0), offset=(150.0, 4.0, 800.0))
    assert _inv(ai, guard) is None and _log(ai) == []


@PATHS
def test_a_player_projectile_passing_close_sends_it_to_where_it_was_fired(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense)
    start = (1000.0, 100.0, 150.0)
    assert 150.0 < SHOT_NOTICE_RADIUS
    logic.combat_runtime._add_monster_projectile(start, (1500.0, 0.0, 0.0),
                                                 PLAYER_PROJECTILE_OWNER, 5, 3.0)
    for _ in range(_ticks(1.0)):
        logic.combat_runtime._update_monster_projectiles(TICK)
        ai.update(TICK)
        if _inv(ai, guard):
            break
    inv = _inv(ai, guard)
    assert inv is not None, "the passing projectile went unnoticed"
    assert inv["kind"] == "shot" and _icon(guard) == ALERT_ICON_HEARD
    assert inv["target"] == pytest.approx(list(start), abs=60.0)
    assert guard.properties["health"] == 100
    assert _log(ai) == [("shot", "Guard")]


# ---------------------------------------------------------------------------
# None of them reaches a sleeping or parked monster (a hurt wakes the hurt one)
# ---------------------------------------------------------------------------

@PATHS
@pytest.mark.parametrize("asleep", ["sleeping", "DISTANT", "DORMANT"])
@pytest.mark.parametrize("reaction", ["body", "death", "shot"])
def test_a_sleeping_or_parked_monster_notices_none_of_them(
        monster_factory, ai_world, flat_ground, dense, asleep, reaction):
    from engine import spatial
    things = []
    if reaction == "body":
        things.append(monster_factory("Body", (1500.0, 96.0, 300.0), dead=True))
    elif reaction == "death":
        things.append(monster_factory("Victim", (2000.0, 96.0, 600.0)))
    props = {}
    if asleep == "sleeping":
        props.update(awake=False)
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense,
                              things=things, extra=[BACKSTOP], **props)
    if asleep != "sleeping":
        guard.properties[spatial.SIM_TIER_KEY] = getattr(spatial, "TIER_" + asleep)
    if reaction == "death":
        ai._apply_monster_damage(things[0], 1000, attacker=None)
    elif reaction == "shot":
        _shoot_at(logic, guard, (-2000.0, 100.0, 100.0), offset=(150.0, 4.0, 100.0))
    _run(ai, 1.0)
    assert _inv(ai, guard) is None and _icon(guard) == ALERT_ICON_NONE
    assert guard.properties["awake"] is (asleep != "sleeping")
    assert all(name != "Guard" for _kind, name in _log(ai))


@PATHS
def test_a_noise_made_at_floor_level_is_heard(monster_factory, ai_world, flat_ground, dense):
    """A splash at the player's feet lies on the floor's top face: the line
    of sound starts just above it (engine.monster_alert.sound_reaches)."""
    ai, logic, guard = _world(ai_world, monster_factory, flat_ground, dense)
    _noise(logic, (1500.0, 0.0, 0.0), source="water_enter")
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
