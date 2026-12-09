"""Around a portal transit (engine.logic_portals, Prey's portals, clean-room).

* Safe exit: a player who would come out inside something comes out where
  they fit -- in front of the exit portal, shifted along its up axis.
* Bodies -- physics brushes and prop_physics -- go through an open pair, come
  out moving through it, and do not bounce straight back; one bigger than
  the aperture does not go through.
* A transit is heard by monsters at both ends; a pair's transit sound is off
  until it is set; what stands in the way at the exit is pushed out of it.
* auto_open opens a group as the player comes near and closes it as they go.
* None of it costs anything on a map that does not use it.
"""

import math

import glm
import pytest

pytest.importorskip("PyQt5")

from PyQt5.QtCore import Qt                                  # noqa: E402

from editor.portal_links import set_group_active             # noqa: E402
from editor.things import Monster, PlayerStart, Portal       # noqa: E402
from engine.brush_placement import MAP_VERSION               # noqa: E402
from engine.physics import brush_body                        # noqa: E402
from tests.helpers.worlds import box_brush, level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

HALF = 1024.0
GAP = 8.0
#: The player's hull half height: its middle stands this far above a floor.
HULL_Y = 50.0


def _level(extra=(), things=(), active=True, a=None, b=None):
    brushes = room(size=2 * HALF, wall=32.0, height=256.0) + list(extra)
    level_things = [
        make_thing(PlayerStart, "spawn", (0.0, 50.0, 0.0), angle=90.0),
        # On the east wall, facing -x (into the room).
        make_thing(Portal, "A", (HALF - GAP, 128.0, -400.0), portal_target="B",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   active=active, show_rim=False, **(a or {})),
        # On the west wall, facing +x.
        make_thing(Portal, "B", (-HALF + GAP, 128.0, 400.0), portal_target="A",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   active=active, show_rim=False, **(b or {})),
    ] + list(things)
    return level_data(brushes=brushes, things=level_things, version=MAP_VERSION)


def _crate(name, pos, size=(48.0, 48.0, 48.0)):
    crate = box_brush(name, pos, size)
    brush_body.make(crate)
    return crate


def _body(session, name):
    brush = next(b for b in session.state.brushes if b.get("name") == name)
    entity = brush["_physics_entity"]
    world = session.logic.session_runtime.physics_world
    return world, entity, world.get_body(entity)


def _count_transits(logic):
    """Record each player transit ``(from, to)``."""
    transits = []
    run = logic.portal_runtime._execute_player_transit

    def counted(a, b, *args, **kwargs):
        transits.append((a.properties["name"], b.properties["name"]))
        return run(a, b, *args, **kwargs)

    logic.portal_runtime._execute_player_transit = counted
    return transits


def _walk_into_a(session, ticks=120):
    """Put the player in front of A, facing it, and walk in until through."""
    logic = session.logic
    player = logic.player_runtime.player
    player.pos = glm.vec3(800.0, player.pos.y, -400.0)
    player.velocity = glm.vec3(0.0)
    player.angle = math.pi / 2
    player.pitch = 0.0
    logic.portal_runtime.note_player_teleported()
    session.step(2)
    transits = _count_transits(logic)
    for _ in range(ticks):
        session.step(1, keys={Qt.Key_W})
        if transits:
            break
    return transits


# -- safe exit ----------------------------------------------------------------

def test_a_clear_exit_is_where_the_transit_puts_the_player(fio_session):
    session = fio_session(_level()).start_play()
    session.step(10)
    transits = _walk_into_a(session)
    assert transits == [("A", "B")]
    player = session.logic.player_runtime.player
    # Just in front of B, at the height they went in, the hull in B's hole.
    assert player.pos.x == pytest.approx(-HALF + GAP, abs=12.0)
    assert player.pos.y == pytest.approx(HULL_Y, abs=1.0)
    assert player.pos.z == pytest.approx(400.0, abs=1.0)


def test_a_blocked_exit_puts_the_player_where_they_fit(fio_session):
    # A low block fills the bottom of B's exit: the hull cannot come out at
    # floor height, nor just in front of B, only lifted along B's up axis.
    block = box_brush("block", (-HALF + 40.0, 30.0, 400.0), (80.0, 60.0, 240.0))
    session = fio_session(_level([block])).start_play()
    session.step(10)
    transits = _walk_into_a(session)
    assert transits == [("A", "B")]
    player = session.logic.player_runtime.player
    feet = float(player.pos.y) - HULL_Y
    assert feet >= 60.0 - 0.5, "the hull came out above the block, not in it"
    assert float(player.pos.x) - 25.0 >= -HALF + GAP, "wholly in front of B"
    session.step(30)
    # It lands on the block and stays out of it.
    assert float(player.pos.y) == pytest.approx(60.0 + HULL_Y, abs=1.0)


def test_safe_exit_keeps_the_mapped_spot_when_nothing_fits(fio_session, monkeypatch):
    session = fio_session(_level()).start_play()
    portals = session.logic.portal_runtime
    monkeypatch.setattr(portals, "_box_fits", lambda lo, hi, holes=(): False)
    portal_b = portals.portal_things[1]
    mapped = (-HALF + GAP + 0.05, HULL_Y, 400.0)
    assert portals._safe_exit(portal_b, mapped, (25.0, 50.0, 25.0)) == mapped


def test_the_safe_exit_tests_the_hull_as_the_player_is_stood_up(
        fio_session, monkeypatch):
    """In a sideways gravity frame the hull's tall axis lies along the
    world's x: the exit is tested with that hull, not an upright one."""
    from engine.gravity_frame import frame_for
    session = fio_session(_level()).start_play()
    session.step(10)
    portals = session.logic.portal_runtime
    player = session.logic.player_runtime.player
    frame = frame_for((1.0, 0.0, 0.0))
    half = player._half
    sideways = tuple(abs(v) for v in frame.to_world(float(half.x), float(half.y),
                                                    float(half.z)))
    assert sideways[0] == pytest.approx(float(half.y))      # tall along x
    player.gravity_frame = frame
    seen = []
    run = portals._safe_exit

    def recorded(portal, mapped, box, holes=(), what="Body"):
        if what == "Player":
            seen.append(tuple(box))
        return run(portal, mapped, box, holes, what)

    monkeypatch.setattr(portals, "_safe_exit", recorded)
    a, b = portals.portal_things[0], portals.portal_things[1]
    portals._execute_player_transit(a, b)
    assert seen and seen[0] == pytest.approx(sideways)


# -- bodies -------------------------------------------------------------------

@pytest.mark.parametrize("vector_from", [16, 0], ids=["python", "numpy"])
def test_a_crate_goes_through_and_comes_out_moving_out_of_the_exit(
        fio_session, monkeypatch, vector_from):
    # Both crossing tests: the loop for a few bodies, NumPy for many.
    monkeypatch.setattr("engine.logic_portals._BODY_VECTOR_FROM", vector_from)
    session = fio_session(_level([_crate("crate", (800.0, 24.0, -400.0))])).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    went = []
    run = session.logic.portal_runtime._transit_body

    def counted(*args, **kwargs):
        ok = run(*args, **kwargs)
        if ok:
            went.append(args[2].properties["name"])
        return ok

    session.logic.portal_runtime._transit_body = counted
    world.wake(entity, (500.0, 0.0, 0.0))                    # into A
    for _ in range(90):
        session.step(1)
        if went:
            break
    assert went == ["A"]
    # Out of B, wholly in front of it, level with where it went in, moving
    # +x (out of B) as fast as it went into A, less the floor's friction.
    centre, velocity = body.centre, body.velocity
    assert centre[0] - 24.0 >= -HALF + GAP
    assert centre[0] < -HALF + 200.0
    assert centre[2] == pytest.approx(400.0, abs=1.0)
    assert centre[1] == pytest.approx(24.0, abs=2.0)
    assert velocity[0] > 100.0
    assert abs(velocity[2]) < 1.0
    # It moves on out of B and does not go back through.
    session.step(60)
    assert went == ["A"]
    assert body.centre[0] > centre[0]


def test_a_prop_physics_drum_goes_through_too(fio_session):
    from engine.prop_entity import prop_physics as PropPhysics
    drum = make_thing(PropPhysics, "Drum", (800.0, 0.0, -400.0),
                      model_path="assets/models/Oil_Drum.obj", explosive=False)
    session = fio_session(_level(things=[drum])).start_play()
    session.step(20)
    world = session.logic.session_runtime.physics_world
    drum = next(t for t in session.logic.editor_state.things
                if t.properties.get("name") == "Drum")
    body = world.get_body(drum)
    world.wake(drum, (500.0, 0.0, 0.0))
    for _ in range(90):
        session.step(1)
        if body.centre[0] < 0.0:
            break
    assert body.centre[0] < -HALF + 200.0
    assert body.centre[2] == pytest.approx(400.0, abs=1.0)
    assert body.velocity[0] > 100.0
    # The entity is where its body is.
    assert drum.pos[0] == pytest.approx(body.position[0], abs=1.0)


def test_a_crate_bigger_than_the_aperture_does_not_go_through(fio_session):
    # 240 wide through a 200 wide aperture.
    big = _crate("big", (800.0, 32.0, -400.0), size=(64.0, 64.0, 240.0))
    session = fio_session(_level([big])).start_play()
    session.step(20)
    world, entity, body = _body(session, "big")
    world.wake(entity, (500.0, 0.0, 0.0))
    session.step(90)
    assert body.centre[0] > 0.0, "still on A's side of the room"


def test_a_crate_at_a_closed_portal_stays(fio_session):
    session = fio_session(_level([_crate("crate", (800.0, 24.0, -400.0))],
                                 active=False)).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    world.wake(entity, (500.0, 0.0, 0.0))
    session.step(90)
    assert body.centre[0] > 0.0


# -- noise, sound, exit push --------------------------------------------------

def test_a_transit_is_heard_at_both_ends(fio_session):
    session = fio_session(_level()).start_play()
    session.step(10)
    combat = session.logic.combat_runtime
    heard = []
    emit = combat._emit_noise_event

    def recorded(pos, source, loudness=1.0):
        heard.append((tuple(float(v) for v in pos), source))
        return emit(pos, source, loudness)

    combat._emit_noise_event = recorded
    assert _walk_into_a(session) == [("A", "B")]
    portal = [p for p in heard if p[1] == "portal"]
    assert len(portal) == 2
    assert portal[0][0][0] == pytest.approx(HALF - GAP)       # at A
    assert portal[1][0][0] == pytest.approx(-HALF + GAP, abs=30.0)  # at B


def test_the_transit_sound_is_off_until_set(fio_session):
    session = fio_session(_level()).start_play()
    session.step(10)
    assert session.logic.portal_runtime.portal_things[0].properties["transit_sound"] == ""
    queued = []
    queue = session.logic.game_state.queue_sound
    session.logic.game_state.queue_sound = lambda r: (queued.append(r), queue(r))
    assert _walk_into_a(session) == [("A", "B")]
    assert not [r for r in queued if r.get("radius") == 512.0 and "position" in r]


def test_a_set_transit_sound_plays_at_both_ends(fio_session):
    session = fio_session(_level(a={"transit_sound": "activate.wav"})).start_play()
    session.step(10)
    queued = []
    queue = session.logic.game_state.queue_sound
    session.logic.game_state.queue_sound = lambda r: (queued.append(r), queue(r))
    assert _walk_into_a(session) == [("A", "B")]
    played = [r for r in queued if r.get("file") == "assets/sounds/activate.wav"]
    assert sorted(round(r["position"][0]) for r in played) == [
        round(-HALF + GAP), round(HALF - GAP)]


@pytest.mark.parametrize("sound", ["enterwater.wav", "exitwater.wav", "ENTERWATER.WAV"])
def test_the_water_sounds_are_never_a_transit_sound(fio_session, sound):
    session = fio_session(_level(a={"transit_sound": sound})).start_play()
    session.step(10)
    queued = []
    queue = session.logic.game_state.queue_sound
    session.logic.game_state.queue_sound = lambda r: (queued.append(r), queue(r))
    assert _walk_into_a(session) == [("A", "B")]
    assert not [r for r in queued if r.get("radius") == 512.0 and "position" in r]


def test_a_crate_in_the_way_at_the_exit_is_pushed_out(fio_session):
    session = fio_session(_level([_crate("crate", (-HALF + 30.0, 24.0, 400.0))])).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    assert _walk_into_a(session) == [("A", "B")]
    assert body.velocity[0] > 0.0 or body.centre[0] > -HALF + 30.0


def test_a_monster_in_the_way_at_the_exit_is_pushed_out(fio_session):
    monster = make_thing(Monster, "Blocker", (-HALF + 30.0, 64.0, 400.0),
                         monster_type="human", non_hostile=True, awake=False,
                         patrol=False, sprite_width=64, sprite_height=128)
    session = fio_session(_level(things=[monster])).start_play()
    session.step(10)
    logic = session.logic
    portals = logic.portal_runtime
    portals.drain_monster_exit_pushes()
    raised = []
    emit = logic._plugin_emit

    def recorded(event, **kwargs):
        if event == "portal_exit_push":
            raised.append((kwargs["monster"], kwargs["push"], kwargs["portal"]))
        return emit(event, **kwargs)

    logic._plugin_emit = recorded
    blocker = next(m for m in logic.world_runtime.monster_things
                   if m.properties["name"] == "Blocker")
    before = float(blocker.pos[0])
    assert _walk_into_a(session) == [("A", "B")]
    # Queued once, for the monster in the way at B, out along B's normal (+x)...
    assert [m.properties["name"] for m, _push, _portal in raised] == ["Blocker"]
    _m, push, portal = raised[0]
    assert push[0] > 0.0 and portal.properties["name"] == "B"
    # ...and taken by the monster AI, which moves it out of the way.
    session.step(30)
    assert portals.drain_monster_exit_pushes() == []
    assert float(blocker.pos[0]) > before


# -- destination gravity --------------------------------------------------------

def test_the_player_takes_the_exits_gravity_at_once(fio_session):
    volume = box_brush("UpHere", (-HALF + 300.0, 128.0, 400.0), (600.0, 256.0, 600.0),
                       is_gravity_volume=True, gravity_direction="up",
                       gravity_strength=1.0, gravity_enabled=True)
    session = fio_session(_level([volume])).start_play()
    session.step(10)
    gravity = session.logic.gravity_runtime
    assert gravity.active
    taken = []
    take = gravity.take_player
    gravity.take_player = lambda v: (taken.append(v), take(v))
    assert _walk_into_a(session) == [("A", "B")]
    assert len(taken) == 1 and taken[0] is not None
    assert taken[0].name == "UpHere"


# -- auto-open ------------------------------------------------------------------

def _teleport_player(session, x, z):
    player = session.logic.player_runtime.player
    player.pos = glm.vec3(x, player.pos.y, z)
    player.velocity = glm.vec3(0.0)
    session.logic.portal_runtime.note_player_teleported()
    session.step(2)


def test_auto_open_opens_near_and_closes_far(fio_session):
    session = fio_session(_level(active=False, a={"auto_open": True,
                                                  "auto_open_distance": 300.0})).start_play()
    session.step(5)
    logic = session.logic
    a, b = logic.portal_runtime.portal_things
    fired = []
    fire = logic.io_manager.fire_output
    logic.io_manager.fire_output = lambda e, name, *args, **kw: (
        fired.append((e.properties.get("name"), name)), fire(e, name, *args, **kw))
    assert not a.is_active() and not b.is_active()
    _teleport_player(session, HALF - 200.0, -400.0)          # near A
    assert a.is_active() and b.is_active()
    assert ("A", "OnEnabled") in fired
    _teleport_player(session, 0.0, 0.0)                      # far from both
    assert not a.is_active() and not b.is_active()
    assert ("A", "OnDisabled") in fired
    _teleport_player(session, -HALF + 200.0, 400.0)          # near B
    assert a.is_active() and b.is_active()


def test_auto_open_is_off_by_default(fio_session):
    session = fio_session(_level(active=False)).start_play()
    session.step(5)
    portals = session.logic.portal_runtime
    assert portals.portal_things[0].properties["auto_open"] is False
    assert portals.portal_things[0].properties["auto_open_distance"] == pytest.approx(512.0)
    assert portals._auto_open == ()
    _teleport_player(session, HALF - 100.0, -400.0)
    assert not portals.portal_things[0].is_active()


# -- zero cost --------------------------------------------------------------------

def test_no_open_pair_no_body_test(fio_session):
    session = fio_session(_level([_crate("crate", (800.0, 24.0, -400.0))],
                                 active=False)).start_play()
    session.step(5)
    world = session.logic.session_runtime.physics_world
    asked = []
    look = world.portal_candidates
    world.portal_candidates = lambda lo, hi: (asked.append(1), look(lo, hi))[1]
    session.step(30)
    assert asked == []


def test_no_body_no_body_test(fio_session):
    session = fio_session(_level()).start_play()
    session.step(5)
    world = session.logic.session_runtime.physics_world
    portals = session.logic.portal_runtime
    if world is not None:
        assert not world.bodies
        asked = []
        world.portal_candidates = lambda lo, hi: (asked.append(1), ((), None, None))[1]
        session.step(30)
        assert asked == []
    assert portals._body_sides == {}


def test_no_gravity_volume_no_gravity_lookup(fio_session):
    session = fio_session(_level()).start_play()
    session.step(10)
    gravity = session.logic.gravity_runtime
    assert not gravity.active
    asked = []
    gravity.volume_at = lambda *a: asked.append(a)
    gravity.take_player = lambda v: asked.append(v)
    assert _walk_into_a(session) == [("A", "B")]
    assert asked == []


def test_a_body_does_not_go_through_a_pair_closed_earlier_in_the_tick(fio_session):
    """The player's transit can close the pair at once (OnTeleport wired to
    Disable, no delay) after the tick listed the open pairs: the bodies'
    pass must not take a body through it all the same."""
    session = fio_session(_level([_crate("crate", (800.0, 24.0, -400.0))])).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    logic = session.logic
    portals = logic.portal_runtime
    a = portals.portal_things[0]
    run = portals._update_bodies

    def closed_meanwhile(delta, pairs=None):
        things = logic.editor_state.things
        set_group_active(a, things, False)
        try:
            return run(delta, pairs)
        finally:
            set_group_active(a, things, True)

    portals._update_bodies = closed_meanwhile
    world.wake(entity, (500.0, 0.0, 0.0))                    # into A
    session.step(90)
    assert body.centre[0] > 0.0, "went through a closed pair"


def _crossed_level():
    """C stands free facing +x with B behind it, facing -x: what comes out
    of B comes out behind C. A, facing -x in front of C, leads to B."""
    crate = _crate("crate", (100.0, 24.0, 0.0))
    things = [
        make_thing(PlayerStart, "spawn", (0.0, 50.0, -800.0), angle=90.0),
        make_thing(Portal, "C", (0.0, 128.0, 0.0), portal_target="D",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False),
        make_thing(Portal, "D", (-700.0, 128.0, 600.0), portal_target="C",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False),
        make_thing(Portal, "A", (200.0, 128.0, 0.0), portal_target="B",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   show_rim=False),
        make_thing(Portal, "B", (-100.0, 128.0, 0.0), portal_target="A",
                   width=200.0, height=256.0, rotation=[270.0, 0.0, 0.0],
                   show_rim=False),
    ]
    return level_data(brushes=room(size=2 * HALF, wall=32.0, height=256.0) + [crate],
                      things=things, version=MAP_VERSION)


@pytest.mark.parametrize("vector_from", [16, 0], ids=["python", "numpy"])
def test_a_body_that_went_through_does_not_cross_a_portal_it_never_reached(
        fio_session, monkeypatch, vector_from):
    """C saw the crate in front of it, then A (looked at after C) sent it
    out of B, behind C: the next step must not count that as crossing C."""
    monkeypatch.setattr("engine.logic_portals._BODY_VECTOR_FROM", vector_from)
    session = fio_session(_crossed_level()).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    went = []
    run = session.logic.portal_runtime._transit_body

    def counted(*args, **kwargs):
        ok = run(*args, **kwargs)
        if ok:
            went.append(args[2].properties["name"])
        return ok

    session.logic.portal_runtime._transit_body = counted
    world.wake(entity, (500.0, 0.0, 0.0))                    # into A
    for _ in range(60):
        session.step(1)
        if went:
            break
    assert went == ["A"]
    session.step(10)
    assert went == ["A"], "taken through C without crossing it"


def _crossed_again_level():
    """:func:`_crossed_level` with E, after A, 30 units behind B facing +x:
    the crate out of B, moving -x, comes out in front of E and crosses it
    on the next step."""
    data = _crossed_level()
    data["things"] = list(data["things"]) + [
        make_thing(Portal, "E", (-155.0, 128.0, 0.0), portal_target="F",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False).to_dict(),
        make_thing(Portal, "F", (-700.0, 128.0, -600.0), portal_target="E",
                   width=200.0, height=256.0, rotation=[90.0, 0.0, 0.0],
                   show_rim=False).to_dict(),
    ]
    return data


@pytest.mark.parametrize("vector_from", [16, 0], ids=["python", "numpy"])
def test_a_body_that_went_through_crosses_a_portal_just_past_the_exit(
        fio_session, monkeypatch, vector_from):
    """E (looked at after A) saw the crate where A put it, in front of E:
    that is kept, so the next step's crossing of E takes it through."""
    monkeypatch.setattr("engine.logic_portals._BODY_VECTOR_FROM", vector_from)
    session = fio_session(_crossed_again_level()).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    went = []
    run = session.logic.portal_runtime._transit_body

    def counted(*args, **kwargs):
        ok = run(*args, **kwargs)
        if ok:
            went.append(args[2].properties["name"])
        return ok

    session.logic.portal_runtime._transit_body = counted
    world.wake(entity, (500.0, 0.0, 0.0))                    # into A
    for _ in range(60):
        session.step(1)
        if went:
            break
    assert went == ["A"]
    session.step(10)
    assert went == ["A", "E"], "went on behind E without going through"


@pytest.mark.parametrize("vector_from", [16, 0], ids=["python", "numpy"])
def test_a_pair_closed_by_a_body_transit_forgets_what_it_saw(
        fio_session, monkeypatch, vector_from):
    """C saw the crate in front of it, then A (looked at after C) sent it
    out of B, behind C, and the transit closed C (a portal_body_transit
    handler). C reopened before the next step must not take the crate
    through on what it saw before the transit."""
    monkeypatch.setattr("engine.logic_portals._BODY_VECTOR_FROM", vector_from)
    session = fio_session(_crossed_level()).start_play()
    session.step(20)
    world, entity, body = _body(session, "crate")
    logic = session.logic
    portals = logic.portal_runtime
    c = next(p for p in portals.portal_things if p.properties["name"] == "C")
    things = logic.editor_state.things
    went = []
    run = portals._transit_body
    update = portals._update_bodies

    def counted(*args, **kwargs):
        ok = run(*args, **kwargs)
        if ok:
            went.append(args[2].properties["name"])
            if args[2].properties["name"] == "A":
                set_group_active(c, things, False)
        return ok

    def reopened(delta, pairs=None):
        try:
            return update(delta, pairs)
        finally:
            if not c.is_active():
                set_group_active(c, things, True)

    portals._transit_body = counted
    portals._update_bodies = reopened
    world.wake(entity, (500.0, 0.0, 0.0))                    # into A
    for _ in range(60):
        session.step(1)
        if went:
            break
    assert went == ["A"]
    assert c.is_active()
    session.step(10)
    assert went == ["A"], "taken through C on what it saw before the transit"
