"""Alerts and investigation (engine.monster_alert): the icon over a monster's
head and what a heard noise makes it do.

``alert_icon`` reads out what the AI is doing right now: 1 (yellow "!") in
the investigation's 'alert' phase (it noticed something, stopped and faces
it), 3 (yellow "?") while it walks there and looks around, 2 (red "!") while
it has just spotted its target (for SEEN_ICON_SECONDS; then none while it
chases), 4 (red "?")
while it searches where it last saw the player, 0 otherwise. Every
test drives ``MonsterAI.update`` with an explicit delta against the
production LogicThread and SpatialGrid (tests/monster_ai/conftest.py), on
both AI paths where both apply: the dense pass and the per-monster one.
"""

import json
import math

import glm
import pytest

from engine import savegame
from engine.monster_constants import (
    ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_LOST,
    ALERT_ICON_NONE, ALERT_ICON_SEEN, ALERT_SECONDS, HOME_ARRIVE_DISTANCE,
    INVESTIGATE_MAX_SECONDS, LOOK_AROUND_PAUSE_SECONDS, LOOK_AROUND_TURNS,
    LOOK_AROUND_TURN_SECONDS, MONSTER_SIGHT_RANGE, SEEN_ICON_SECONDS)
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0
GUARD_AT = (2000.0, 96.0, 0.0)
#: Out of sight and out of any glance (engine.monster_alert._sees_player).
FAR_PLAYER = (-4000.0, 0.0, 0.0)
PATHS = pytest.mark.parametrize("dense", [True, False], ids=["dense", "per-monster"])
LOOK_SECONDS = LOOK_AROUND_TURNS * (LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS)


def _guard(ai_world, monster_factory, flat_ground, dense=True, player=FAR_PLAYER,
           pos=GUARD_AT, extra=(), **props):
    props.setdefault("can_hear", True)
    props.setdefault("sight", float(MONSTER_SIGHT_RANGE))
    props.setdefault("angle", 0.0)
    guard = monster_factory("Guard", pos, **props)
    ai, logic = ai_world(brushes=list(flat_ground) + list(extra), things=[guard],
                         player_pos=player)
    ai.DENSE_UPDATE = dense
    return ai, logic, guard


def _noise(logic, pos, loudness=1.0):
    logic.combat_runtime._emit_noise_event(pos, source="gunfire", loudness=loudness)


def _icon(monster):
    return monster.properties.get("alert_icon", ALERT_ICON_NONE)


def _inv(ai, monster):
    return ai.monster_states.get(id(monster), {}).get("investigation")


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


def _flat(a, b):
    return math.hypot(a[0] - b[0], a[2] - b[2])


def _behaviour_icon(ai, monster):
    """The icon the AI's behaviour state calls for, read independently of
    engine.monster_alert.icon_of."""
    if monster.properties.get("dead") or monster.properties.get("hidden"):
        return ALERT_ICON_NONE
    st = ai.monster_states.get(id(monster), {})
    inv = st.get("investigation") or {}
    if st.get("in_sight") or inv.get("phase") == "hunt":
        return ALERT_ICON_SEEN if st.get("seen_icon", 0.0) > 0.0 else ALERT_ICON_NONE
    if inv.get("phase") == "alert":
        return ALERT_ICON_HEARD
    if inv.get("phase") in ("investigate", "look"):
        return ALERT_ICON_LOST if inv.get("kind") == "lost" else ALERT_ICON_INVESTIGATING
    return ALERT_ICON_NONE


# ---------------------------------------------------------------------------
# Hearing: every path raises the yellow "!" on the tick the noise is heard
# ---------------------------------------------------------------------------

@PATHS
def test_an_awake_monster_shows_a_yellow_bang_the_tick_it_hears(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_NONE
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    assert _inv(ai, guard)["phase"] == "alert"


@PATHS
def test_a_sleeping_monster_woken_by_a_noise_shows_the_bang_that_tick(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              awake=False)
    ai.update(TICK)
    assert guard.properties["awake"] is False
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert guard.properties["awake"] is True
    assert _icon(guard) == ALERT_ICON_HEARD


def test_in_notarget_a_monster_still_hears_and_shows_the_bang(
        monster_factory, ai_world, flat_ground):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground,
                              player=(1800.0, 0.0, 0.0))
    logic.player_runtime.notarget = True
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD


@PATHS
def test_a_noise_out_of_hearing_range_raises_nothing(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense, sight=400.0)
    _noise(logic, (1500.0, 96.0, 0.0))          # 500 away, reach 400
    _run(ai, 0.5)
    assert _icon(guard) == ALERT_ICON_NONE
    assert _inv(ai, guard) is None


@PATHS
def test_a_deaf_monster_never_shows_the_bang(monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense, can_hear=False)
    _noise(logic, (1900.0, 96.0, 0.0))
    _run(ai, 0.5)
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_seeing_the_player_alone_never_shows_the_heard_bang(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              player=(1500.0, 0.0, 0.0))
    seen = []
    for _ in range(_ticks(3.0)):
        ai.update(TICK)
        seen.append(_icon(guard))
    assert ALERT_ICON_HEARD not in seen and ALERT_ICON_INVESTIGATING not in seen


# ---------------------------------------------------------------------------
# The "!" lasts ALERT_SECONDS, then "?" and the walk to the noise
# ---------------------------------------------------------------------------

@PATHS
def test_the_bang_lasts_alert_seconds_then_the_question_mark_and_the_walk(
        monster_factory, ai_world, flat_ground, dense):
    assert ALERT_SECONDS == 2.0
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    noise = (1500.0, 96.0, 0.0)
    _noise(logic, noise)
    ai.update(TICK)
    start = list(guard.pos)
    # It turned to face the noise (-X: 270 degrees) and stands there.
    assert guard.properties["angle"] == pytest.approx(270.0)
    for _ in range(_ticks(ALERT_SECONDS) - 1):
        ai.update(TICK)
        assert _icon(guard) == ALERT_ICON_HEARD, "the '!' ended early"
        assert _flat(guard.pos, start) < 1e-6, "it walked during the '!'"
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    _run(ai, 1.0)
    assert _flat(guard.pos, noise) < _flat(start, noise) - 50.0, "it is not walking to the noise"
    assert _icon(guard) == ALERT_ICON_INVESTIGATING


@PATHS
def test_the_same_noise_heard_on_later_ticks_does_not_restart_the_bang(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    ai.alerts.log = []
    _noise(logic, (1500.0, 96.0, 0.0))
    _run(ai, ALERT_SECONDS + TICK)      # the "!" tick, then ALERT_SECONDS
    assert [kind for kind, _m, _i in ai.alerts.log] == ["heard"]
    assert _icon(guard) == ALERT_ICON_INVESTIGATING


@PATHS
def test_a_second_noise_while_investigating_raises_the_bang_again_toward_it(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    home = list(guard.pos)
    _noise(logic, (1500.0, 96.0, 0.0))
    _run(ai, ALERT_SECONDS + 0.5)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    second = (2000.0, 96.0, 600.0)
    _noise(logic, second)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    assert _inv(ai, guard)["target"] == pytest.approx(list(second))
    here = list(guard.pos)
    for _ in range(_ticks(ALERT_SECONDS) - 1):
        ai.update(TICK)
        assert _icon(guard) == ALERT_ICON_HEARD
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    _run(ai, 1.0)
    assert _flat(guard.pos, second) < _flat(here, second) - 50.0
    # The home is where it started, not where it heard the second noise.
    assert ai.monster_states[id(guard)]["home"] == pytest.approx(home)


# ---------------------------------------------------------------------------
# Arrive, look around, give up, go home / resume the patrol
# ---------------------------------------------------------------------------

@PATHS
def test_it_arrives_looks_all_round_gives_up_and_returns_home(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense, angle=45.0)
    home = list(guard.pos)
    _noise(logic, (1700.0, 96.0, 0.0))
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "look", 12.0,
               "arrive and start looking around")
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    angles = []
    _run_until(ai, lambda: angles.append(guard.properties["angle"])
               or (_inv(ai, guard) or {}).get("phase") != "look",
               LOOK_SECONDS + 1.0, "finish looking around")
    # The sweep took about LOOK_SECONDS and faced every quarter.
    assert len(angles) * TICK == pytest.approx(LOOK_SECONDS, abs=2 * TICK)
    start = angles[0]
    turned = {int(((a - start) % 360.0) // 90.0) for a in angles}
    assert turned == {0, 1, 2, 3}
    # Giving up: no icon while it walks home.
    assert _inv(ai, guard)["phase"] == "return"
    assert _icon(guard) == ALERT_ICON_NONE
    _run_until(ai, lambda: _inv(ai, guard) is None, 10.0, "walk home")
    assert _flat(guard.pos, home) <= HOME_ARRIVE_DISTANCE
    assert guard.properties["angle"] == pytest.approx(45.0)
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_a_patrolling_monster_resumes_its_route_after_giving_up(
        monster_factory, path_node_factory, ai_world, flat_ground, dense):
    nodes = [path_node_factory("n0", (2000.0, 96.0, 1500.0)),
             path_node_factory("n1", (2000.0, 96.0, -1500.0))]
    nodes[0].properties["next_node"] = "n1"
    guard = monster_factory("Guard", GUARD_AT, can_hear=True, sight=1024.0,
                            patrol=True, patrol_target="n0")
    ai, logic = ai_world(brushes=flat_ground, things=[guard] + nodes,
                         player_pos=FAR_PLAYER)
    logic.world_runtime.build_entity_caches()
    ai.DENSE_UPDATE = dense
    _run(ai, 1.0)
    assert guard.pos[2] > GUARD_AT[2] + 50.0, "patrolling toward n0"
    _noise(logic, (1700.0, 96.0, guard.pos[2]))
    _run_until(ai, lambda: _inv(ai, guard) is None, INVESTIGATE_MAX_SECONDS,
               "investigate and give up")
    assert ai.monster_states[id(guard)].get("patrol_chain") == ["n0", "n1"]
    before = guard.pos[2]
    _run(ai, 1.0)
    assert guard.pos[2] > before + 50.0, "back on its route to n0"
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_blocked_short_of_the_noise_it_looks_around_and_gives_up(
        monster_factory, ai_world, flat_ground, dense):
    wall = box_brush("wall", (1700.0, 200.0, 0.0), (32.0, 400.0, 3000.0))
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense, extra=[wall])
    _noise(logic, (1400.0, 96.0, 0.0))
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") in ("return", None)
               and _icon(guard) == ALERT_ICON_NONE,
               INVESTIGATE_MAX_SECONDS, "give up behind the wall")
    assert guard.pos[0] > 1700.0, "it walked through the wall"


@PATHS
def test_it_gives_up_at_the_time_cap_even_if_it_never_arrives(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    _noise(logic, (-1500.0, 96.0, 0.0), loudness=4.0)   # 3500 away: too far to walk
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    _run(ai, INVESTIGATE_MAX_SECONDS - 0.5)
    assert _inv(ai, guard)["phase"] == "investigate"
    _run(ai, 1.0)
    assert _inv(ai, guard)["phase"] == "return"
    assert _icon(guard) == ALERT_ICON_NONE


# ---------------------------------------------------------------------------
# Looking around spots a player behind it
# ---------------------------------------------------------------------------

@PATHS
def test_the_look_around_spots_a_player_behind_it_not_before(
        monster_factory, ai_world, flat_ground, dense):
    # The player is 1400 behind it: beyond sight range, inside a glance.
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              player=(600.0, 0.0, 0.0))
    _noise(logic, (2400.0, 96.0, 0.0))
    phases = []
    for _ in range(_ticks(12.0)):
        ai.update(TICK)
        inv = _inv(ai, guard) or {}
        phases.append((inv.get("phase"), _icon(guard)))
        if _icon(guard) == ALERT_ICON_SEEN:
            break
    assert _icon(guard) == ALERT_ICON_SEEN, "never spotted the player"
    before = [p for p, _i in phases[:-1]]
    assert "look" in before, "spotted before it looked around: %s" % (before[-5:],)
    assert _inv(ai, guard)["phase"] == "hunt"
    # Then it goes for the player and the sight range takes over.
    _run_until(ai, lambda: ai.monster_states[id(guard)]["in_sight"], 15.0,
               "close on the player")
    assert _inv(ai, guard) is None


# ---------------------------------------------------------------------------
# Seeing the player: red "!"; losing it: red "?"
# ---------------------------------------------------------------------------

@PATHS
def test_spotting_the_player_shows_a_red_bang_and_the_chase_starts_that_tick(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    ai.alerts.log = []
    ai.update(TICK)
    player = logic.player_runtime.player
    player.pos = glm.vec3(1300.0, 0.0, 0.0)          # 700 away: in sight
    before = list(guard.pos)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN
    assert ai.monster_states[id(guard)]["in_sight"] is True
    assert guard.pos[0] < before[0], "the chase did not start this tick"
    # The red "!" shows for SEEN_ICON_SECONDS from the spotting, then none
    # while it goes on chasing; staying in sight raises (or shouts) nothing.
    assert SEEN_ICON_SECONDS == 1.0
    for _ in range(_ticks(SEEN_ICON_SECONDS) - 1):
        player.pos = glm.vec3(guard.pos[0] - 700.0, 0.0, 0.0)
        ai.update(TICK)
        assert _icon(guard) == ALERT_ICON_SEEN, "the red '!' ended early"
    for _ in range(_ticks(3 * ALERT_SECONDS)):
        player.pos = glm.vec3(guard.pos[0] - 700.0, 0.0, 0.0)
        ai.update(TICK)
        assert ai.monster_states[id(guard)]["in_sight"] is True
        assert _icon(guard) == ALERT_ICON_NONE, "the red '!' outlived its second"
    assert [k for k, _m, _i in ai.alerts.log] == ["seen"]
    # Notarget: it no longer targets the player, and the red "!" goes.
    logic.player_runtime.notarget = True
    ai.update(TICK)
    assert ai.monster_states[id(guard)]["in_sight"] is False
    assert _icon(guard) == ALERT_ICON_NONE


@PATHS
def test_losing_sight_it_searches_where_it_last_saw_the_player_under_a_red_question_mark(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              player=(1300.0, 0.0, 0.0))
    ai.alerts.log = []
    _run(ai, 0.2)
    assert _icon(guard) == ALERT_ICON_SEEN
    last_seen = tuple(float(v) for v in logic.player_runtime.player.pos)
    logic.player_runtime.player.pos = glm.vec3(*FAR_PLAYER)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_LOST, "the red '?' replaces the red '!'"
    inv = _inv(ai, guard)
    assert inv["kind"] == "lost" and inv["phase"] == "investigate"
    assert inv["target"] == pytest.approx(list(last_seen), abs=1.0)
    start = _flat(guard.pos, last_seen)
    # The red "?" lasts exactly as long as the search: walking there, then
    # looking around; then it gives up, walks home with no icon, more alert.
    phases = []
    for _ in range(_ticks(INVESTIGATE_MAX_SECONDS + 1.0)):
        ai.update(TICK)
        inv = _inv(ai, guard) or {}
        phases.append(inv.get("phase"))
        searching = inv.get("kind") == "lost" and inv.get("phase") in ("investigate", "look")
        assert (_icon(guard) == ALERT_ICON_LOST) == searching, phases[-3:]
        if not searching:
            break
    assert "look" in phases, "it never looked around where it lost the player"
    assert _flat(guard.pos, last_seen) < start - 200.0, "it did not go to the last-seen spot"
    assert _icon(guard) == ALERT_ICON_NONE
    assert (_inv(ai, guard) or {}).get("phase") in ("return", None)
    assert ai.monster_states[id(guard)]["alertness"] > 0.0
    assert [k for k, _m, _i in ai.alerts.log] == ["seen", "lost"]


@PATHS
def test_losing_and_regaining_sight_raises_the_red_bang_again(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              player=(1300.0, 0.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN
    player = logic.player_runtime.player
    player.pos = glm.vec3(*FAR_PLAYER)
    _run(ai, 0.3)
    assert _icon(guard) == ALERT_ICON_LOST
    player.pos = glm.vec3(guard.pos[0] - 600.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN
    # Again for at most SEEN_ICON_SECONDS, then it chases unmarked.
    for _ in range(_ticks(SEEN_ICON_SECONDS) - 1):
        player.pos = glm.vec3(guard.pos[0] - 600.0, 0.0, 0.0)
        ai.update(TICK)
        assert _icon(guard) == ALERT_ICON_SEEN
    player.pos = glm.vec3(guard.pos[0] - 600.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_NONE
    assert ai.monster_states[id(guard)]["in_sight"] is True


@PATHS
def test_a_noise_during_the_red_question_mark_raises_the_yellow_bang(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense,
                              player=(1300.0, 0.0, 0.0))
    ai.update(TICK)
    logic.player_runtime.player.pos = glm.vec3(*FAR_PLAYER)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_LOST
    _noise(logic, (guard.pos[0], 96.0, 500.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    _run(ai, ALERT_SECONDS)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING


@PATHS
def test_spotting_the_player_while_investigating_ends_it_with_a_red_bang(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    logic.player_runtime.player.pos = glm.vec3(guard.pos[0] - 700.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN, "a red '!' overrides the yellow one"
    assert _inv(ai, guard) is None


def test_a_noise_never_turns_a_red_bang_yellow(monster_factory, ai_world, flat_ground):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground,
                              player=(1300.0, 0.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_SEEN
    assert not ai.alerts.perceived(guard, "heard", (1500.0, 96.0, 0.0), event={"time": 1.0})
    assert _icon(guard) == ALERT_ICON_SEEN and _inv(ai, guard) is None


@PATHS
def test_a_dead_monster_shows_nothing(monster_factory, ai_world, flat_ground, dense):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    _noise(logic, (1500.0, 96.0, 0.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    guard.properties["dead"] = True
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_NONE
    assert _inv(ai, guard) is None


# ---------------------------------------------------------------------------
# The render flag is touched only when it changes
# ---------------------------------------------------------------------------

def test_the_icon_is_journalled_only_when_it_changes(monster_factory, ai_world,
                                                     flat_ground, monkeypatch):
    import engine.monster_ai as monster_ai
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground)
    touched = []
    real = monster_ai.touch
    monkeypatch.setattr(monster_ai, "touch",
                        lambda thing, *a: (touched.append(_icon(thing)), real(thing, *a)))
    _noise(logic, (1700.0, 96.0, 0.0))
    _run_until(ai, lambda: _inv(ai, guard) is None, 25.0, "investigate and go home")
    assert touched == [ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING, ALERT_ICON_NONE]


# ---------------------------------------------------------------------------
# Every behaviour change from a noise comes with the "!" that tick
# ---------------------------------------------------------------------------

@PATHS
def test_every_noise_driven_change_shows_the_bang_that_tick(
        monster_factory, ai_world, flat_ground, dense):
    a = monster_factory("A", (2000.0, 96.0, 0.0), can_hear=True, sight=1024.0)
    b = monster_factory("B", (2000.0, 96.0, 900.0), can_hear=True, sight=1024.0,
                        awake=False)
    deaf = monster_factory("Deaf", (2000.0, 96.0, -900.0), can_hear=False, sight=1024.0)
    ai, logic = ai_world(brushes=flat_ground, things=[a, b, deaf], player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    ai.alerts.log = []
    noises = {5: (1600.0, 96.0, 300.0), 40: (2300.0, 96.0, 700.0),
              100: (1900.0, 96.0, -200.0), 160: (2100.0, 96.0, 1000.0)}
    monsters = (a, b, deaf)

    def snapshot(m):
        inv = _inv(ai, m)
        return (m.properties.get("awake"), tuple(inv["target"]) if inv and "target" in inv else None)

    for tick in range(240):
        if tick in noises:
            _noise(logic, noises[tick])
        before = {id(m): snapshot(m) for m in monsters}
        logged = len(ai.alerts.log)
        ai.update(TICK)
        heard = {id(m) for kind, m, _i in ai.alerts.log[logged:] if kind == "heard"}
        for m in monsters:
            now = snapshot(m)
            woke = now[0] and not before[id(m)][0]
            retarget = now[1] is not None and now[1] != before[id(m)][1]
            if woke or retarget:
                assert id(m) in heard, "%s changed on tick %d without hearing" % (m.name, tick)
                assert _icon(m) == ALERT_ICON_HEARD, (
                    "%s changed on tick %d without its '!'" % (m.name, tick))
            if id(m) in heard:
                assert _icon(m) == ALERT_ICON_HEARD
    assert _icon(deaf) == ALERT_ICON_NONE and not any(m is deaf for _k, m, _i in ai.alerts.log)
    assert {m.name for _k, m, _i in ai.alerts.log} == {"A", "B"}


# ---------------------------------------------------------------------------
# The icon is a readout of the behaviour state, every tick
# ---------------------------------------------------------------------------

@PATHS
def test_every_tick_the_icon_is_what_the_ai_is_doing(
        monster_factory, ai_world, flat_ground, dense):
    """Noises, a shout, spotting, losing, a glance and giving up, over two
    monsters: on every tick each icon is exactly what its behaviour state
    calls for, so no icon outlives its behaviour."""
    a = monster_factory("A", (2000.0, 96.0, 0.0), can_hear=True, sight=1024.0)
    b = monster_factory("B", (2000.0, 96.0, 900.0), can_hear=True, sight=1024.0)
    ai, logic = ai_world(brushes=list(flat_ground) + [SHOUT_WALL], things=[a, b],
                         player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    player = logic.player_runtime.player
    script = {5: ("noise", (1600.0, 96.0, 300.0)), 150: ("player", (1300.0, 0.0, 0.0)),
              260: ("player", FAR_PLAYER), 520: ("noise", (2300.0, 96.0, 700.0)),
              700: ("player", (600.0, 0.0, 0.0)), 900: ("player", FAR_PLAYER)}
    seen = set()
    for tick in range(1500):
        what = script.get(tick)
        if what and what[0] == "noise":
            _noise(logic, what[1])
        elif what:
            player.pos = glm.vec3(*what[1])
        ai.update(TICK)
        for m in (a, b):
            assert _icon(m) == _behaviour_icon(ai, m), (
                "%s on tick %d: icon %d, state %r" % (
                    m.name, tick, _icon(m), _inv(ai, m)))
            seen.add(_icon(m))
    assert seen == {ALERT_ICON_NONE, ALERT_ICON_HEARD, ALERT_ICON_INVESTIGATING,
                    ALERT_ICON_SEEN, ALERT_ICON_LOST}


# ---------------------------------------------------------------------------
# A savegame keeps an investigation
# ---------------------------------------------------------------------------

def test_a_savegame_keeps_an_investigation(monster_factory, ai_world, flat_ground):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground)
    _noise(logic, (1500.0, 96.0, 0.0))
    _run(ai, ALERT_SECONDS + 1.0)
    assert _inv(ai, guard)["phase"] == "investigate"
    snapshot = savegame.build_snapshot(logic)
    json.dumps(snapshot)                                 # plain data
    record = snapshot["runtime"]["monster_states"][guard.properties["id"]]
    assert record["investigation"]["phase"] == "investigate"
    assert record["home"] == pytest.approx(list(GUARD_AT))

    # Restored into a fresh state: it carries on with its "?".
    ai.monster_states.clear()
    guard.properties["alert_icon"] = ALERT_ICON_NONE
    savegame._restore_runtime_and_players(logic, snapshot)
    ai.update(TICK)
    assert _inv(ai, guard)["phase"] == "investigate"
    assert _icon(guard) == ALERT_ICON_INVESTIGATING
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "return", 15.0,
               "finish the restored investigation")


def test_a_savegame_keeps_a_showing_bang(monster_factory, ai_world, flat_ground):
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground)
    _noise(logic, (1500.0, 96.0, 0.0))
    _run(ai, 0.5)
    snapshot = savegame.build_snapshot(logic)
    ai.monster_states.clear()
    savegame._restore_runtime_and_players(logic, snapshot)
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    _run(ai, ALERT_SECONDS - 0.5)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING


# ---------------------------------------------------------------------------
# Shouts: a spotting monster alerts the monsters in earshot
# ---------------------------------------------------------------------------

#: Hides B and C from the player at (1300, 0, 0) but not A, nor the shout.
SHOUT_WALL = box_brush("screen", (1225.0, 200.0, 450.0), (1250.0, 400.0, 32.0))


def _shout_world(ai_world, monster_factory, flat_ground, dense, **b_props):
    a = monster_factory("A", (2000.0, 96.0, 0.0), can_hear=True, sight=1024.0)
    b_props.setdefault("can_hear", True)
    b_props.setdefault("sight", 1024.0)
    b = monster_factory("B", (2000.0, 96.0, 900.0), **b_props)
    # In B's earshot, out of A's: a shout must not be passed on.
    c = monster_factory("C", (2000.0, 96.0, 1800.0), can_hear=True, sight=1024.0)
    ai, logic = ai_world(brushes=list(flat_ground) + [SHOUT_WALL], things=[a, b, c],
                         player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    ai.update(TICK)
    ai.alerts.log = []
    return ai, logic, a, b, c


@PATHS
def test_a_spotting_monster_shouts_and_listeners_come_to_look(
        monster_factory, ai_world, flat_ground, dense, monkeypatch):
    import engine.monster_ai as monster_ai
    lines = []
    monkeypatch.setattr(monster_ai, "debug_log", lambda cat, line: lines.append(line))
    ai, logic, a, b, c = _shout_world(ai_world, monster_factory, flat_ground, dense)
    ai.monster_debug_active = dense is False      # (the debug view is per-monster)
    logic.player_runtime.player.pos = glm.vec3(1300.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(a) == ALERT_ICON_SEEN
    assert _icon(b) == ALERT_ICON_HEARD, "B did not hear A shout"
    assert _inv(ai, b)["target"] == pytest.approx([2000.0, 96.0, 0.0], abs=5.0)
    assert _icon(c) == ALERT_ICON_NONE, "a shout was passed on"
    assert [(k, m.name) for k, m, _i in ai.alerts.log] == [("seen", "A"), ("shout", "B")]
    if not dense:
        assert "B heard A shout" in lines and "A spotted the player" in lines
    _run(ai, ALERT_SECONDS + TICK)
    assert _icon(b) == ALERT_ICON_INVESTIGATING
    before = _flat(b.pos, (2000.0, 0.0, 0.0))
    _run(ai, 1.0)
    assert _flat(b.pos, (2000.0, 0.0, 0.0)) < before - 50.0, "B is not coming over"
    assert _icon(c) == ALERT_ICON_NONE


@PATHS
def test_a_listener_that_sees_the_player_itself_ignores_the_shout(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, a, b, c = _shout_world(ai_world, monster_factory, flat_ground, dense)
    logic.player_runtime.player.pos = glm.vec3(2000.0, 0.0, 450.0)   # both see it
    ai.update(TICK)
    assert _icon(a) == ALERT_ICON_SEEN and _icon(b) == ALERT_ICON_SEEN
    log = [(k, m.name) for k, m, _i in ai.alerts.log]
    assert ("seen", "A") in log and ("seen", "B") in log
    assert ("shout", "B") not in log, log


@PATHS
def test_a_sleeping_monster_in_earshot_of_a_shout_sleeps_on(
        monster_factory, ai_world, flat_ground, dense):
    ai, logic, a, b, c = _shout_world(ai_world, monster_factory, flat_ground, dense,
                                      awake=False)
    logic.player_runtime.player.pos = glm.vec3(1300.0, 0.0, 0.0)
    _run(ai, 0.5)
    assert _icon(a) == ALERT_ICON_SEEN
    assert b.properties["awake"] is False and _icon(b) == ALERT_ICON_NONE


@PATHS
@pytest.mark.parametrize("tier", ["DISTANT", "DORMANT"])
def test_a_parked_monster_hears_no_shout(monster_factory, ai_world, flat_ground, dense, tier):
    from engine import spatial
    ai, logic, a, b, c = _shout_world(ai_world, monster_factory, flat_ground, dense)
    b.properties[spatial.SIM_TIER_KEY] = getattr(spatial, "TIER_" + tier)
    logic.player_runtime.player.pos = glm.vec3(1300.0, 0.0, 0.0)
    ai.update(TICK)
    assert _icon(a) == ALERT_ICON_SEEN
    assert _icon(b) == ALERT_ICON_NONE and _inv(ai, b) is None


# ---------------------------------------------------------------------------
# Awareness, and staying more alert after giving up
# ---------------------------------------------------------------------------

@PATHS
def test_awareness_follows_what_it_perceived_and_decays_to_calm(
        monster_factory, ai_world, flat_ground, dense):
    from engine.monster_constants import (
        ALERTED_SECONDS, AWARENESS_CALM, AWARENESS_CERTAIN, AWARENESS_SUSPICIOUS)
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense)
    ai.update(TICK)
    state = ai.monster_states[id(guard)]
    assert state.get("awareness", AWARENESS_CALM) == AWARENESS_CALM
    _noise(logic, (1700.0, 96.0, 0.0))
    ai.update(TICK)
    assert state["awareness"] == AWARENESS_SUSPICIOUS
    _run_until(ai, lambda: _inv(ai, guard) is None, 25.0, "investigate and go home")
    assert state["awareness"] == AWARENESS_SUSPICIOUS, "calm straight after giving up"
    assert state["alertness"] > ALERTED_SECONDS - 10.0
    _run_until(ai, lambda: state["awareness"] == AWARENESS_CALM, ALERTED_SECONDS + 1.0,
               "calm down")
    assert "alertness" not in state
    # Spotting the player: certain, as long as it stays in sight.
    logic.player_runtime.player.pos = glm.vec3(guard.pos[0] - 600.0, 0.0, 0.0)
    ai.update(TICK)
    assert state["awareness"] == AWARENESS_CERTAIN
    _run(ai, ALERT_SECONDS + 0.5)
    assert state["awareness"] == AWARENESS_CERTAIN
    # Losing it: suspicious.
    logic.player_runtime.player.pos = glm.vec3(*FAR_PLAYER)
    ai.update(TICK)
    assert state["awareness"] == AWARENESS_SUSPICIOUS


@PATHS
def test_after_giving_up_it_hears_further_with_a_shorter_bang_for_a_while(
        monster_factory, ai_world, flat_ground, dense):
    from engine.monster_constants import (
        ALERTED_ALERT_SECONDS, ALERTED_HEARING_MULT, ALERTED_SECONDS)
    ai, logic, guard = _guard(ai_world, monster_factory, flat_ground, dense, sight=600.0)
    _noise(logic, (1700.0, 96.0, 0.0))
    _run_until(ai, lambda: _inv(ai, guard) is None, 25.0, "investigate and go home")
    state = ai.monster_states[id(guard)]
    assert state["alertness"] > 0.0
    # 1.3x its range away: heard only while more alert.
    reach = 600.0 * 1.3
    assert 600.0 < reach < 600.0 * ALERTED_HEARING_MULT
    _noise(logic, (guard.pos[0], 96.0, guard.pos[2] + reach))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD, "the boosted hearing missed it"
    for _ in range(_ticks(ALERTED_ALERT_SECONDS) - 1):
        ai.update(TICK)
        assert _icon(guard) == ALERT_ICON_HEARD
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_INVESTIGATING, "the '!' was not the short one"
    # Once it has calmed down the same noise is out of range again.
    _run_until(ai, lambda: "alertness" not in ai.monster_states[id(guard)],
               ALERTED_SECONDS + 30.0, "calm down")
    _run_until(ai, lambda: _inv(ai, guard) is None, 25.0, "settle")
    logic.combat_runtime._gunfire_events.clear()
    _noise(logic, (guard.pos[0], 96.0, guard.pos[2] + reach))
    _run(ai, 0.2)
    assert _icon(guard) == ALERT_ICON_NONE
    _noise(logic, (guard.pos[0], 96.0, guard.pos[2] + 500.0))
    ai.update(TICK)
    assert _icon(guard) == ALERT_ICON_HEARD
    assert _inv(ai, guard)["left"] == pytest.approx(ALERT_SECONDS)


# ---------------------------------------------------------------------------
# Bodies
# ---------------------------------------------------------------------------

@PATHS
def test_a_body_found_while_investigating_a_noise_is_a_new_bang_and_a_longer_look(
        monster_factory, ai_world, flat_ground, dense):
    from engine.monster_constants import AWARENESS_SUSPICIOUS, BODY_LOOK_EXTRA_TURNS
    per = LOOK_AROUND_TURN_SECONDS + LOOK_AROUND_PAUSE_SECONDS
    # Out of sight (past sight range) until it walks toward the noise.
    guard = monster_factory("Guard", (2600.0, 96.0, 0.0), can_hear=True, sight=1024.0)
    body = monster_factory("Body", (1400.0, 96.0, 150.0), dead=True)
    ai, logic = ai_world(brushes=flat_ground, things=[guard, body], player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    ai.alerts.log = []
    _noise(logic, (1700.0, 96.0, 0.0))
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("kind") == "body", 12.0,
               "see the body on the way")
    assert _icon(guard) == ALERT_ICON_HEARD and _inv(ai, guard)["phase"] == "alert"
    assert [k for k, _m, _i in ai.alerts.log] == ["heard", "body"]
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "look", 15.0, "arrive")
    looked = 0
    while (_inv(ai, guard) or {}).get("phase") == "look":
        ai.update(TICK)
        looked += 1
        assert looked < _ticks(30.0)
        assert ai.monster_states[id(guard)]["awareness"] == AWARENESS_SUSPICIOUS
    expected = (LOOK_AROUND_TURNS + BODY_LOOK_EXTRA_TURNS) * per
    assert looked * TICK == pytest.approx(expected, abs=2 * TICK)
    assert ai.monster_states[id(guard)]["bodies_seen"] == [body.properties["id"]]


@PATHS
def test_a_body_out_of_sight_is_not_found(monster_factory, ai_world, flat_ground, dense):
    wall = box_brush("crypt", (1700.0, 200.0, 300.0), (600.0, 400.0, 32.0))
    guard = monster_factory("Guard", GUARD_AT, can_hear=True, sight=1024.0)
    body = monster_factory("Body", (1700.0, 96.0, 450.0), dead=True)
    ai, logic = ai_world(brushes=list(flat_ground) + [wall], things=[guard, body],
                         player_pos=FAR_PLAYER)
    ai.DENSE_UPDATE = dense
    ai.alerts.log = []
    _noise(logic, (1700.0, 96.0, 0.0))
    _run_until(ai, lambda: (_inv(ai, guard) or {}).get("phase") == "return", 20.0,
               "look around and give up")
    assert [k for k, _m, _i in ai.alerts.log] == ["heard"]
