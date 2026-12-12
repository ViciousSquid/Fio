"""Explosive Props (barrels), in a real Play session.

A Prop with ``explosive`` on takes damage from shots, projectiles and other
explosions; once it has taken its ``explosive_health`` it explodes: the model
is removed (hidden, its collision gone), an EXPLOSION Effect plays where it
stood, everything within ``explosion_radius`` that the blast can see takes
``explosion_damage`` -- the player, monsters, and other explosive Props, which
go off in turn -- and the player, monsters and physics Props are pushed away.
Stopping Play puts the world back as authored.

The clock is frozen and stepped, so the chain's delays are exact.
"""

import time

import glm
import pytest

pytest.importorskip("PyQt5")

from types import SimpleNamespace                                    # noqa: E402

from editor.things import Monster, PlayerStart                       # noqa: E402
from engine.explosions import ExplosionRuntime                       # noqa: E402
from engine.prop_entity import Prop                                  # noqa: E402
from tests.helpers.worlds import box_brush, level_data, make_thing, room  # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

TICK = 1.0 / 60.0


def _barrel(name, x, z, **props):
    # The model goes at once: what the explosion leaves behind (husk,
    # debris, scorch) and impact damage are tests/e2e/test_barrel_wrecks.py's.
    settings = {"model_path": "Oil_Drum.obj", "explosive": True,
                "explosive_health": 20, "explosion_damage": 40,
                "explosion_radius": 200.0, "explosion_force": 400.0,
                "wreck": "pieces", "debris": 0, "scorch": False,
                "impact_damage": False, "burn_time": 0.0}
    settings.update(props)
    return make_thing(Prop, name, (x, 0.0, z), **settings)


@pytest.fixture
def clock(monkeypatch):
    import engine.entity_table as et
    now = [et._CLOCK_ORIGIN + 1000.0]
    monkeypatch.setattr(time, "perf_counter", lambda: now[0])
    return now


def _play(fio_session, clock, things, brushes=None):
    level = level_data(brushes=brushes if brushes is not None else room(size=1600.0),
                       things=[make_thing(PlayerStart, "spawn", (500.0, 40.0, 500.0))]
                       + list(things))
    session = fio_session(level).start_play()
    session.clock = clock
    _step(session, 2)
    return session


def _step(session, ticks=1):
    for _ in range(ticks):
        session.clock[0] += TICK
        session.step(1)


def _named(session, name):
    return next(t for t in session.state.things if t.properties.get("name") == name)


def _shoot(session, prop, damage=12, origin=(0.0, 0.0, 300.0)):
    logic = session.logic
    centre = glm.vec3(*logic.explosion_runtime.centre(prop))
    start = glm.vec3(origin[0], centre.y, origin[2])
    weapon = SimpleNamespace(damage=damage, range=4000.0, mode="hitscan")
    return logic.combat_runtime._fire_rays(weapon, start, [glm.normalize(centre - start)])


def _exploded(session, prop):
    return id(prop) in session.logic.explosion_runtime.exploded


def test_shots_add_up_until_the_barrel_explodes(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    _shoot(session, barrel)
    _step(session)
    assert not _exploded(session, barrel)
    assert session.logic.explosion_runtime.damage_taken[id(barrel)] == 12
    _shoot(session, barrel)                       # 24 >= 20
    _step(session)
    assert _exploded(session, barrel)
    assert barrel.properties["hidden"] is True
    fireball = _named(session, "b1_explosion")
    assert fireball in session.logic.session_runtime.session_things
    # Its collision went with it: no model box of it is left.
    assert not any(b.get("_physics_entity") is barrel
                   for b in session.logic.collision_runtime._model_collision_brushes)


def test_a_shot_hits_a_barrel_flush_with_a_wall_that_rounds_in_front_of_it(
        fio_session, clock, monkeypatch):
    """A wall flush with the barrel's front meets the ray at the barrel's
    distance but for rounding (which differs by platform: Windows ARM64
    rounded such a wall nearer). A wall a hair nearer still lets the shot hit."""
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    combat = session.logic.combat_runtime
    explosions = session.logic.explosion_runtime

    def rounded_nearer(rows, origin, direction, reach, **kw):
        _prop, front = explosions.trace(origin, direction, reach)
        return front - 1e-9, origin + direction * (front - 1e-9)

    monkeypatch.setattr(combat, "_trace_brushes", rounded_nearer)
    _shoot(session, barrel)
    assert session.logic.explosion_runtime.damage_taken.get(id(barrel)) == 12


def test_the_slack_a_barrel_is_given_does_not_carry_a_shot_past_the_wall(
        fio_session, clock, monkeypatch):
    """A barrel hit within BARREL_WALL_SLACK behind the wall stops the shot
    at the wall, not at the barrel: a monster in between is not hit."""
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    combat = session.logic.combat_runtime
    explosions = session.logic.explosion_runtime
    walls_seen = []

    def wall_short_of_the_barrel(rows, origin, direction, reach, **kw):
        _prop, front = explosions.trace(origin, direction, reach)
        walls_seen.append(front - 0.005)
        return front - 0.005, origin + direction * (front - 0.005)

    cutoffs = []
    trace_monsters = combat._trace_monsters

    def record_cutoffs(origin, directions, reach, walls, *rest):
        cutoffs.extend(walls)
        return trace_monsters(origin, directions, reach, walls, *rest)

    monkeypatch.setattr(combat, "_trace_brushes", wall_short_of_the_barrel)
    monkeypatch.setattr(combat, "_trace_monsters", record_cutoffs)
    _shoot(session, barrel)
    assert session.logic.explosion_runtime.damage_taken.get(id(barrel)) == 12
    assert cutoffs == walls_seen


def test_a_barrel_the_last_shot_jolted_is_hit_where_it_now_stands(fio_session, clock):
    """A shot's jolt moves a prop_physics barrel away from where its own
    collision was built. The next shot hits the barrel where it stands; the
    collision it left behind does not stop the shot short of it."""
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    _shoot(session, barrel)
    barrel.pos = [barrel.pos[0], barrel.pos[1], barrel.pos[2] - 3.0]   # jolted along the shot
    _shoot(session, barrel)
    assert session.logic.explosion_runtime.damage_taken[id(barrel)] == 24


def test_a_barrel_behind_a_wall_is_not_hit(fio_session, clock):
    """The slack a barrel is given is for rounding, not for walls: a barrel
    just behind a thin wall is shielded by it."""
    wall = box_brush("screen", (0.0, 60.0, 25.0), (200.0, 120.0, 2.0))
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)],
                    brushes=room(size=1600.0) + [wall])
    barrel = _named(session, "b1")
    _shoot(session, barrel)
    assert id(barrel) not in session.logic.explosion_runtime.damage_taken


def test_a_projectile_damages_a_barrel(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, explosive_health=5)])
    barrel = _named(session, "b1")
    cx, cy, cz = session.logic.explosion_runtime.centre(barrel)
    session.logic.combat_runtime._add_monster_projectile(
        [cx + 60.0, cy, cz], [-900.0, 0.0, 0.0], 0, 10.0, 2.0)
    _step(session, 6)
    assert _exploded(session, barrel)


def test_the_blast_damages_and_pushes_what_it_can_see(fio_session, clock):
    walls = room(size=1600.0) + [box_brush("screen", (0.0, 128.0, -150.0), (400.0, 256.0, 32.0))]
    session = _play(fio_session, clock, [
        _barrel("b1", 0.0, 0.0),
        make_thing(Monster, "near", (0.0, 64.0, 120.0), health=100),
        make_thing(Monster, "hidden_by_wall", (0.0, 64.0, -260.0), health=100),
    ], brushes=walls)
    logic = session.logic
    player = logic.player_runtime.player
    player.pos = glm.vec3(130.0, player.pos.y, 0.0)
    player.velocity = glm.vec3(0.0, 0.0, 0.0)
    near, shielded = _named(session, "near"), _named(session, "hidden_by_wall")
    start = list(near.pos)

    logic.explosion_runtime.explode_prop(_named(session, "b1"))

    assert logic.player_runtime.player_health == 60
    assert player.velocity.x > 50.0 and player.velocity.y > 0.0     # shoved away, lifted
    assert logic.player_runtime.damage_marks                        # the HUD shows where
    assert near.properties["health"] == 60
    assert shielded.properties["health"] == 100                     # the wall stopped it
    # Pushed away from it, by momentum: an 85 kg monster gets 20/85 of the
    # speed the blast gives a 20 kg crate -- too little now to outrun its
    # own walk at the player over 12 ticks, so the shove itself is read.
    shove = logic.monster_ai._knockback[id(near)]
    assert shove[2] > 30.0 and shove[2] > 10.0 * abs(shove[1])     # away from it
    _step(session, 2)
    assert near.pos[2] > start[2]


def test_barrels_set_each_other_off_in_turn(fio_session, clock):
    session = _play(fio_session, clock, [
        _barrel("b1", 0.0, 0.0), _barrel("b2", 150.0, 0.0),
        _barrel("b3", 600.0, 0.0)])                                 # out of reach
    b1, b2, b3 = (_named(session, n) for n in ("b1", "b2", "b3"))
    session.logic.explosion_runtime.explode_prop(b1)
    assert not _exploded(session, b2)                               # not at once...
    _step(session, int(ExplosionRuntime.CHAIN_DELAY / TICK) + 2)
    assert _exploded(session, b2)                                   # ...but soon after
    _step(session, 30)
    assert not _exploded(session, b3)


def test_stopping_play_puts_the_world_back(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0),
                                         _barrel("b2", 150.0, 0.0)])
    count = len(session.state.things)
    b1, b2 = _named(session, "b1"), _named(session, "b2")
    session.logic.explosion_runtime.explode_prop(b1)
    _step(session, 20)
    assert _exploded(session, b2) and len(session.state.things) == count + 2
    session.stop_play()
    assert b1.properties["hidden"] is False and b2.properties["hidden"] is False
    assert len(session.state.things) == count                       # fireballs gone
    session.start_play()
    _step(session, 2)
    assert not session.logic.explosion_runtime.exploded
    assert len(session.logic.explosion_runtime.explosives()) == 2


def test_a_prop_that_is_not_explosive_ignores_damage(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("plain", 0.0, 0.0, explosive=False)])
    plain = _named(session, "plain")
    assert session.logic.explosion_runtime.explosives() == []
    _shoot(session, plain, damage=500)
    _step(session)
    assert not _exploded(session, plain) and not plain.properties.get("hidden")


def test_the_damage_and_explode_inputs(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0),
                                         _barrel("b2", 700.0, 0.0)])
    io = session.logic.io_manager
    io._execute_input("b1", "Damage", "15", "test")
    _step(session)
    assert not _exploded(session, _named(session, "b1"))
    io._execute_input("b1", "Damage", "5", "test")
    _step(session)
    assert _exploded(session, _named(session, "b1"))
    io._execute_input("b2", "Explode", "", "test")
    assert _exploded(session, _named(session, "b2"))


def test_physics_props_are_pushed(fio_session, clock):
    session = _play(fio_session, clock, [
        _barrel("b1", 0.0, 0.0),
        make_thing(Prop, "crate", (90.0, 0.0, 0.0), model_path="Oil_Drum.obj",
                   physics_enabled=True)])
    crate = _named(session, "crate")
    if session.logic.session_runtime.physics_world is None:
        pytest.skip("physics is off")
    before = float(crate.pos[0])
    session.logic.explosion_runtime.explode_prop(_named(session, "b1"))
    _step(session, 20)
    assert float(crate.pos[0]) > before + 2.0


def test_a_map_without_explosives_pays_nothing(fio_session, clock):
    """Every entry point returns at its first check."""
    session = _play(fio_session, clock, [])
    runtime = session.logic.explosion_runtime
    assert runtime.explosives() == []
    assert runtime.trace((0, 0, 0), (1, 0, 0), 100.0) is None
    assert runtime.point_hit(0, 0, 0) is None
    runtime.update()
    assert not runtime.pending


def test_a_pushed_monster_stops_at_a_wall(fio_session, clock):
    from engine.monster_constants import MONSTER_WALL_MARGIN
    session = _play(fio_session, clock, [
        make_thing(Monster, "grunt", (500.0, 64.0, 0.0), health=100)])
    grunt = _named(session, "grunt")
    ai = session.logic.monster_ai
    with session.logic.session_runtime.monster_lock:
        ai.knock_back(grunt, 1.0, 0.0, 3000.0)       # hard, into the east wall
    _step(session, 60)
    assert not ai._knockback                          # the shove is over
    x, y, z = grunt.pos
    assert not ai._monster_overlaps_wall(x, y, z, MONSTER_WALL_MARGIN)
    assert 500.0 < x <= 800.0 - MONSTER_WALL_MARGIN + 1e-3


def test_a_prop_with_physics_off_is_never_moved(fio_session, clock):
    session = _play(fio_session, clock, [
        _barrel("b1", 0.0, 0.0),
        make_thing(Prop, "statue", (90.0, 0.0, 0.0), model_path="Oil_Drum.obj",
                   physics_enabled=False)])
    statue = _named(session, "statue")
    session.logic.explosion_runtime.explode_prop(_named(session, "b1"))
    _step(session, 20)
    assert list(statue.pos) == [90.0, 0.0, 0.0]
    assert type(statue) is Prop and "physics_enabled" not in statue.properties


def test_with_physics_off_in_settings_nothing_is_pushed(fio_session, clock):
    level = level_data(brushes=room(size=1600.0), things=[
        make_thing(PlayerStart, "spawn", (500.0, 40.0, 500.0)),
        _barrel("b1", 0.0, 0.0),
        make_thing(Prop, "crate", (90.0, 0.0, 0.0), model_path="Oil_Drum.obj",
                   physics_enabled=True)])
    session = fio_session(level)
    session.clock = clock
    session.window.config.set("Settings", "physics", "False")
    session.start_play()
    _step(session, 2)
    assert session.logic.session_runtime.physics_world is None
    crate = _named(session, "crate")
    session.logic.explosion_runtime.explode_prop(_named(session, "b1"))
    _step(session, 20)
    assert list(crate.pos) == [90.0, 0.0, 0.0]
    assert crate.properties["physics_enabled"] is True        # left as authored


def test_a_barrel_becomes_an_effect_explosion_where_its_model_was(fio_session, clock):
    """The model is removed and, at the same moment, an EXPLOSION Effect is
    spawned where it was, carrying the barrel's settings, sized to cover the
    model and opening partway in: the Effect does the exploding."""
    from engine.effect_entity import Effect
    from engine.explosions import BARREL_COVER, BARREL_SKIP
    session = _play(fio_session, clock, [_barrel("b1", 40.0, -30.0, explosion_damage=33,
                                                 explosion_radius=150.0, explosion_force=250.0,
                                                 explosion_volume=0.5)])
    runtime = session.logic.explosion_runtime
    barrel = _named(session, "b1")
    lo, hi = runtime.box(barrel)
    centre = runtime.centre(barrel)
    effect = runtime.explode_prop(barrel)
    assert isinstance(effect, Effect) and barrel.properties["hidden"] is True
    assert effect in session.state.things
    assert list(effect.pos) == pytest.approx([centre[0], lo[1], centre[2]])
    p = effect.properties
    assert p["effect_type"] == "EXPLOSION"
    assert (p["explosion_damage"], p["explosion_radius"], p["explosion_force"],
            p["explosion_volume"]) == (33, 150.0, 250.0, 0.5)
    assert p["height"] >= BARREL_COVER * (hi[1] - lo[1]) - 1e-6
    assert p["explosion_skip"] == BARREL_SKIP
    # It is playing: the Effect's own explosion.
    _step(session)
    with session.render_state() as frame:
        table = frame.entity_table
        slot = table.slot_of_id[p["id"]]
        assert bool(table.effect_alive[slot]) and int(table.effect_type[slot]) == 1
        assert table.effect_skip[slot] == pytest.approx(BARREL_SKIP)


def test_a_physics_barrel_explodes_where_it_has_rolled_to(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    barrel.pos = [210.0, 0.0, -75.0]                  # knocked across the room
    effect = session.logic.explosion_runtime.explode_prop(barrel)
    assert effect.pos[0] == pytest.approx(210.0) and effect.pos[2] == pytest.approx(-75.0)


def test_an_effect_is_harmless_unless_given_a_blast(fio_session, clock):
    from engine.effect_entity import Effect
    session = _play(fio_session, clock, [
        make_thing(Effect, "torch", (0.0, 30.0, 0.0), effect_type="FIRE"),
        make_thing(Effect, "mine", (0.0, 0.0, 400.0), effect_type="EXPLOSION",
                   explosion_damage=25, explosion_radius=150.0)])
    logic = session.logic
    player = logic.player_runtime.player
    player.pos = glm.vec3(60.0, player.pos.y, 0.0)
    logic.io_manager._execute_input("torch", "Explode", "", "test")
    assert logic.player_runtime.player_health == 100            # no blast set
    player.pos = glm.vec3(60.0, player.pos.y, 400.0)
    logic.io_manager._execute_input("mine", "Explode", "", "test")
    assert logic.player_runtime.player_health == 75             # its own blast


def _hits(session, prop, start, direction):
    logic = session.logic
    before = logic.explosion_runtime.damage_taken.get(id(prop), 0.0)
    weapon = SimpleNamespace(damage=1, range=4000.0, mode="hitscan")
    logic.combat_runtime._fire_rays(weapon, glm.vec3(*start), [glm.normalize(glm.vec3(*direction))])
    return logic.explosion_runtime.damage_taken.get(id(prop), 0.0) > before


def test_a_shot_anywhere_on_the_barrel_hits_it(fio_session, clock):
    """Not only at its middle: its edges and top and bottom too."""
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, explosive_health=9999)])
    barrel = _named(session, "b1")
    lo, hi = session.logic.explosion_runtime.box(barrel)
    for x in (lo[0] + 2.0, 0.0, hi[0] - 2.0):
        for y in (lo[1] + 2.0, (lo[1] + hi[1]) * 0.5, hi[1] - 2.0):
            assert _hits(session, barrel, (x, y, 300.0), (0.0, 0.0, -1.0)), (x, y)
    assert not _hits(session, barrel, (hi[0] + 4.0, 30.0, 300.0), (0.0, 0.0, -1.0))
    assert not _hits(session, barrel, (0.0, hi[1] + 4.0, 300.0), (0.0, 0.0, -1.0))


def test_a_barrel_lying_on_its_side_is_hit_along_its_whole_length(fio_session, clock):
    """Knocked over (physics writes its rotation), a barrel is a long low
    shape: a shot at either end hits it, a shot where it no longer stands
    passes by."""
    lying = _barrel("b1", 0.0, 0.0, explosive_health=9999, rotation=[90.0, 0.0, 0.0])
    lying.pos = [0.0, 23.0, 0.0]            # its round side on the floor
    session = _play(fio_session, clock, [lying])
    barrel = _named(session, "b1")
    ex = session.logic.explosion_runtime
    lo, hi = ex.box(barrel)
    # Turned by 90 degrees about X, the drum's height lies along +Z.
    assert hi[2] - lo[2] > 60.0 and hi[1] - lo[1] < 50.0
    middle = (lo[1] + hi[1]) * 0.5
    for z in (lo[2] + 3.0, (lo[2] + hi[2]) * 0.5, hi[2] - 3.0):
        assert _hits(session, barrel, (300.0, middle, z), (-1.0, 0.0, 0.0)), z
    # Above where it lies, though an upright barrel would be there.
    assert not _hits(session, barrel, (300.0, hi[1] + 15.0, 10.0), (-1.0, 0.0, 0.0))
    assert ex.point_hit(0.0, middle, hi[2] - 3.0) is barrel
    assert ex.point_hit(0.0, hi[1] + 15.0, 10.0) is None


def _grid_of_barrels(n, spacing=110.0, **props):
    side = int(n ** 0.5)
    return [_barrel("g%d" % i, (i % side) * spacing - 300.0, (i // side) * spacing - 300.0,
                    **props)
            for i in range(n)]


def test_a_chain_reaction_never_rescans_the_world(fio_session, clock):
    """The standing barrels are listed once; a barrel that goes leaves the
    list itself, and its fireball (a session Thing) does not empty the cache."""
    session = _play(fio_session, clock, _grid_of_barrels(25, explosion_radius=260.0))
    runtime = session.logic.explosion_runtime
    assert len(runtime.explosives()) == 25
    scans = runtime.scans
    runtime.explode_prop(_named(session, "g0"))
    _step(session, 120)
    assert len(runtime.exploded) == 25 and runtime.explosives() == []
    # Was one full scan of the things per explosion (25).
    assert runtime.scans == scans


def test_a_chain_reaction_tests_each_barrels_sight_until_it_is_caught(fio_session, clock):
    """A barrel already waiting to go off is not looked at again by every
    later blast that reaches it."""
    session = _play(fio_session, clock, _grid_of_barrels(25, explosion_radius=260.0))
    runtime = session.logic.explosion_runtime
    runtime.explode_prop(_named(session, "g0"))
    _step(session, 120)
    assert len(runtime.exploded) == 25
    # 25 blasts each reaching ~10 neighbours used to test ~150 lines of sight;
    # now a barrel is tested only by blasts before the one that caught it.
    assert runtime.sight_tests <= 60, runtime.sight_tests


def test_out_of_range_blast_settings_are_clamped(fio_session, clock):
    """``"inf"`` and absurd values neither fault the tick nor reach the
    radius queries and physics as they are: a value that is not a finite
    number is the default, one past its maximum is the maximum."""
    from engine.explosions import BLAST_MAXIMUMS, EXPLOSIVE_DEFAULTS
    session = _play(fio_session, clock, [
        _barrel("b1", 0.0, 0.0, explosion_radius="inf", explosion_force=1e12),
        _barrel("b2", 150.0, 0.0)])
    runtime = session.logic.explosion_runtime
    # A map holding an infinity is refused on load (level_validation); one
    # can still arrive while the session runs, as a console setprop sets it.
    _named(session, "b1").properties["explosion_damage"] = float("inf")
    runtime.explode_prop(_named(session, "b1"))         # used to raise OverflowError
    fireball = _named(session, "b1_explosion")
    assert fireball.properties["explosion_radius"] == EXPLOSIVE_DEFAULTS["explosion_radius"]
    assert fireball.properties["explosion_damage"] == EXPLOSIVE_DEFAULTS["explosion_damage"]
    assert fireball.properties["explosion_force"] == BLAST_MAXIMUMS["explosion_force"]
    _step(session, int(ExplosionRuntime.CHAIN_DELAY / TICK) + 2)
    assert _exploded(session, _named(session, "b2"))


# -- the screen shakes ------------------------------------------------------------

def test_an_explosion_near_the_player_shakes_the_screen_and_a_far_one_does_not(
        fio_session, clock):
    """The player starts at (500, 40, 500). Every explosion shakes the view
    (engine.shake, purely visual): hardest at the blast, fading with the
    player's distance, to nothing well outside it."""
    session = _play(fio_session, clock, [
        _barrel("near", 450.0, 450.0),
        _barrel("far", -5000.0, -5000.0, explosion_radius=100.0)])
    shaker = session.logic.shake_runtime
    session.logic.explosion_runtime.explode_prop(_named(session, "far"))
    assert shaker.shakes == []                      # out of reach
    session.logic.explosion_runtime.explode_prop(_named(session, "near"))
    assert len(shaker.shakes) == 1
    _start, duration, intensity = shaker.shakes[0]
    assert 0.4 < intensity <= 0.6                   # the default, a little off
    assert 0.35 < duration <= 0.9
    # It shakes the view, and nothing else: the player is where it was.
    player = session.logic.player_runtime.player
    where = glm.vec3(player.pos)
    view = glm.lookAt(glm.vec3(0.0, 0.0, 0.0), glm.vec3(0.0, 0.0, -1.0), glm.vec3(0.0, 1.0, 0.0))
    assert shaker.apply(view) != view
    assert glm.vec3(player.pos) == where


def test_a_barrel_set_not_to_shake_does_not(fio_session, clock):
    from engine.explosions import (EXPLOSION_SHAKE, barrel_effect, explosion_shake,
                                   shake_for_explosion)
    quiet = make_thing(Prop, "quiet", (0.0, 0.0, 0.0), explosive=True, explosion_shake=0.0)
    assert barrel_effect(quiet, (0.0, 0.0, 0.0)).properties['explosion_shake'] == 0.0
    loud = make_thing(Prop, "loud", (0.0, 0.0, 0.0), explosive=True)
    assert barrel_effect(loud, (0.0, 0.0, 0.0)).properties['explosion_shake'] == EXPLOSION_SHAKE
    assert explosion_shake({'explosion_shake': 'nonsense'}) == EXPLOSION_SHAKE
    assert explosion_shake({'explosion_shake': 7}) == 1.0

    session = _play(fio_session, clock, [])
    logic = session.logic
    shaker = logic.shake_runtime
    player = logic.player_runtime.player
    at = (float(player.pos.x), float(player.pos.y), float(player.pos.z))
    assert shake_for_explosion(logic, at, 200.0, 0.0) == 0.0
    assert shaker.shakes == []
    assert shake_for_explosion(logic, at, 200.0, 1.0) == pytest.approx(1.0)
    # Fading with distance: half way out (reach 4 radii = 800), a quarter as
    # hard (squared).
    shaker.stop()
    half = shake_for_explosion(logic, (at[0] + 400.0, at[1], at[2]), 200.0, 1.0)
    assert half == pytest.approx(0.25)


def test_a_shot_jolts_a_physics_barrel_along_the_shot(fio_session, clock):
    """Doom 3's barrels jump when they are shot: a shot that hits a
    prop_physics barrel pushes it along the shot (the physics contract's
    impulse), short of knocking it over."""
    from engine.logic_combat import LogicCombat
    from engine.prop_entity import prop_physics
    session = _play(fio_session, clock, [make_thing(
        prop_physics, "drum", (0.0, 0.0, 0.0), model_path="Oil_Drum.obj",
        explosive=True, explosive_health=1000, mass=40.0)])          # kg
    drum = _named(session, "drum")
    physics = session.logic.session_runtime.physics_world
    _shoot(session, drum, damage=10, origin=(0.0, 0.0, 300.0))     # shot along -z
    vx, _vy, vz = physics.get_body(drum).velocity
    assert vz == pytest.approx(-LogicCombat.SHOT_PUSH * 10 / 40.0, rel=0.05)
    assert vz == pytest.approx(-0.6 * 10 / 2.0, rel=0.05)         # as at mass 2 before kg
    assert abs(vx) < 1e-3
    assert abs(vz) < 200.0                                           # a jolt, not a knock


@pytest.mark.parametrize("mass", [20.0, 100.0])                     # kg
def test_a_shotgun_blast_nudges_a_barrel_a_little_and_a_heavier_one_less(
        fio_session, clock, mass):
    """The shotgun's blast moves a barrel it does not set off a very small
    way, by its mass: a few units at 20 kg, a fifth of the push at 100."""
    from engine.items import DEFAULT_DEFINITIONS
    from engine.prop_entity import prop_physics
    damage = DEFAULT_DEFINITIONS["gun2"]["weapon"]["damage"]
    session = _play(fio_session, clock, [make_thing(
        prop_physics, "drum", (0.0, 0.0, 0.0), model_path="Oil_Drum.obj",
        explosive=True, explosive_health=1000, mass=mass)])
    drum = _named(session, "drum")
    physics = session.logic.session_runtime.physics_world
    before = list(drum.pos)
    _shoot(session, drum, damage=damage, origin=(0.0, 0.0, 300.0))
    speed = -physics.get_body(drum).velocity[2]
    assert speed == pytest.approx(0.6 * damage / (mass / 20.0), rel=0.05)   # as before kg
    _step(session, 90)
    moved = before[2] - drum.pos[2]
    assert not physics.get_body(drum).toppled
    if mass == 20.0:
        assert 0.5 < moved < 8.0          # a nudge along the shot
    else:
        assert 0.0 <= moved < 1.5         # barely


# -- blame --------------------------------------------------------------------

def _grunt(name, x, z):
    return make_thing(Monster, name, (x, 64.0, z), health=500, awake=False)


def test_a_barrel_the_player_set_off_turns_the_monsters_it_hurts_on_the_player(
        fio_session, clock):
    from engine.explosions import BLAME_PLAYER
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0), _grunt("near", 0.0, 120.0)])
    near = _named(session, "near")
    near.properties["_aggro_target"] = 12345                  # busy with someone else
    session.logic.explosion_runtime.damage_prop(_named(session, "b1"), 20,
                                                source=BLAME_PLAYER)
    _step(session)
    assert near.properties["health"] < 500
    assert "_aggro_target" not in near.properties and near.properties["awake"] is True


def test_a_barrel_a_monster_set_off_turns_the_others_on_that_monster(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0),
                                         _grunt("shooter", 600.0, 0.0),
                                         _grunt("near", 0.0, 120.0)])
    shooter, near = _named(session, "shooter"), _named(session, "near")
    session.logic.explosion_runtime.damage_prop(_named(session, "b1"), 20, source=shooter)
    _step(session)
    assert near.properties["health"] < 500
    assert near.properties["_aggro_target"] == id(shooter)


def test_the_blame_passes_down_a_chain_of_barrels(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0), _barrel("b2", 150.0, 0.0),
                                         _grunt("shooter", -600.0, 0.0),
                                         _grunt("far", 300.0, 0.0)])     # b2's blast only
    shooter, far = _named(session, "shooter"), _named(session, "far")
    session.logic.explosion_runtime.damage_prop(_named(session, "b1"), 20, source=shooter)
    _step(session, int(ExplosionRuntime.CHAIN_DELAY / TICK) + 3)
    assert _exploded(session, _named(session, "b2"))
    assert far.properties["_aggro_target"] == id(shooter)


def test_a_monster_caught_in_its_own_barrel_is_not_angry_with_itself(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0), _grunt("fool", 0.0, 120.0)])
    fool = _named(session, "fool")
    session.logic.explosion_runtime.damage_prop(_named(session, "b1"), 20, source=fool)
    _step(session)
    assert fool.properties["health"] < 500
    assert fool.properties.get("_aggro_target") != id(fool)


def test_a_lit_fixed_fuse_keeps_who_lit_it(fio_session, clock):
    from engine.explosions import BLAME_PLAYER
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0, burn_time=1.0, fuse="fixed"),
                                         _grunt("late", 600.0, 0.0)])
    runtime = session.logic.explosion_runtime
    barrel = _named(session, "b1")
    runtime.damage_prop(barrel, 20, source=BLAME_PLAYER)
    runtime.damage_prop(barrel, 20, source=_named(session, "late"))
    assert runtime.blame[id(barrel)] is BLAME_PLAYER


def test_a_monster_s_shot_hits_a_barrel_in_its_line_of_fire(fio_session, clock):
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0), _grunt("shooter", -400.0, 0.0)])
    logic = session.logic
    shooter, barrel = _named(session, "shooter"), _named(session, "b1")
    health = logic.player_runtime.player_health
    eye, target = glm.vec3(-400.0, 30.0, 0.0), glm.vec3(400.0, 30.0, 0.0)
    logic.monster_ai._monster_attack(shooter, "human", target, None, 800.0 ** 2, eye, target)
    assert logic.explosion_runtime.damage_taken[id(barrel)] > 0
    assert logic.explosion_runtime.blame[id(barrel)] is shooter
    assert logic.player_runtime.player_health == health          # the barrel took it


def test_a_projectile_is_blamed_on_who_fired_it(fio_session, clock):
    from engine.explosions import BLAME_PLAYER
    from engine.logic_combat import PLAYER_PROJECTILE_OWNER
    session = _play(fio_session, clock, [_grunt("imp", 300.0, 0.0)])
    combat = session.logic.combat_runtime
    imp = _named(session, "imp")
    assert combat._blame(PLAYER_PROJECTILE_OWNER) is BLAME_PLAYER
    assert combat._blame(id(imp)) is imp
    assert combat._blame(987654321) is None


def test_a_barrel_the_player_shoots_is_blamed_on_the_player(fio_session, clock):
    from engine.explosions import BLAME_PLAYER
    session = _play(fio_session, clock, [_barrel("b1", 0.0, 0.0)])
    barrel = _named(session, "b1")
    _shoot(session, barrel)
    assert session.logic.explosion_runtime.blame[id(barrel)] is BLAME_PLAYER


def test_an_exploding_barrel_is_a_loud_noise_monsters_can_hear(fio_session, clock):
    from engine.explosions import EXPLOSION_LOUDNESS
    session = _play(fio_session, clock, [_barrel("b", 0.0, 0.0)])
    logic = session.logic
    combat = logic.combat_runtime
    before = len(combat.get_recent_noise_events())
    _shoot(session, _named(session, "b"), damage=25)
    _step(session)
    booms = [e for e in combat.get_recent_noise_events()[before:]
             if e["source"] == "explosion"]
    assert len(booms) == 1
    assert EXPLOSION_LOUDNESS == 2.0              # twice a monster's hearing range
    assert booms[0]["loudness"] == EXPLOSION_LOUDNESS
    centre = logic.explosion_runtime.centre(_named(session, "b"))
    assert booms[0]["pos"][0] == pytest.approx(centre[0], abs=1.0)
    assert booms[0]["pos"][2] == pytest.approx(centre[2], abs=1.0)
