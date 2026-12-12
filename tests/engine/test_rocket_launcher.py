"""gun3, the Rocket Launcher: slot 3, rockets at 950 units a second that carry
a light and explode where they stop.

These drive the real ``LogicThread`` over a small world (as
tests/engine/test_item_runtime.py does). The rocket is a row of the shared
projectile store, armed with a blast and a light handle
(engine.projectile_table); the light is a session Light moved with it; its
explosion is the barrels' own (engine.explosions: ExplosionRuntime.explode_at),
with damage falling off over the radius.
"""

import math
import time

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="drives the real editor state and logic thread")

from editor.editor_state import EditorState               # noqa: E402
from editor.things import Light, Monster, PlayerStart, Prop  # noqa: E402
from engine import savegame                               # noqa: E402
from engine.explosions import TRANSIENT_LINGER, EXPLOSION_SOUND  # noqa: E402
from engine.items import (                                # noqa: E402
    CUSTOM_ITEM_IDS, DEFAULT_DEFINITIONS, DEFAULT_REGISTRY, ITEM_IDS,
    ItemDefinitionError, ItemDefinitions, compile_definition, default_definition,
)
from engine.logic_combat import PLAYER_PROJECTILE_OWNER   # noqa: E402
from engine.logic_thread import LogicThread               # noqa: E402
from engine.player import Player                          # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing    # noqa: E402

pytestmark = [pytest.mark.qt, pytest.mark.integration]

TICK = 1.0 / 60.0
#: The player's eye: Player(0, 0) at y=40 with camera_height 40, facing +z.
EYE_Y = 80.0
#: A wall across the player's view: its near face at z = 584.
WALL = box_brush("wall", (0, 200, 600), (3000, 400, 32))


@pytest.fixture
def clock(monkeypatch):
    import engine.entity_table as et
    now = [et._CLOCK_ORIGIN + 1000.0]
    monkeypatch.setattr(time, "perf_counter", lambda: now[0])
    return now


@pytest.fixture
def world(clock):
    made = []

    def _build(things=(), brushes=()):
        state = EditorState()
        state.brushes = [box_brush("floor", (0, -16, 0), (4096, 32, 4096)), *brushes]
        state.things = [make_thing(PlayerStart, "spawn", (0, 64, 0)), *things]
        logic = LogicThread(ThreadedGameState(), state)
        made.append(logic)
        logic.player_runtime.player = Player(0.0, 0.0)
        logic.session_runtime.apply_play_mode(True)
        logic.session_runtime.stop_monster_ai()
        player = logic.player_runtime.player
        player.pos.x, player.pos.y, player.pos.z = 0.0, 40.0, 0.0
        player.angle, player.pitch = 0.0, 0.0
        logic.game_state.consume_sounds()
        return logic

    yield _build
    for logic in made:
        logic.session_runtime.apply_play_mode(False)
        logic.stop()


def _step(logic, clock, ticks=1):
    for _ in range(ticks):
        clock[0] += TICK
        logic._tick(TICK)


def _arm(logic):
    combat = logic.combat_runtime
    combat.give_weapon(combat.items.resolve("gun3"))
    return combat


def _fire(logic):
    combat = logic.combat_runtime
    combat._handle_shooting()
    return combat._monster_projectiles


def _lights(logic):
    return [t for t in logic.editor_state.things
            if isinstance(t, Light) and t.properties["name"].startswith("projectile_light")]


def _monster(name, x, z, health=500):
    return make_thing(Monster, name, (x, EYE_Y, z), health=health)


# -- the definition --------------------------------------------------------------

def test_gun3_is_the_third_slot_and_the_custom_slots_follow_it():
    assert ITEM_IDS == ("gun1", "gun2", "gun3", "custom1", "custom2")
    assert ITEM_IDS.index("gun3") + 1 == 3              # number key 3
    assert ITEM_IDS.index("custom1") + 1 == 4
    assert ITEM_IDS.index("custom2") + 1 == 5
    assert CUSTOM_ITEM_IDS == ("custom1", "custom2")
    item = DEFAULT_REGISTRY.resolve("gun3")
    weapon = item.weapon
    assert (item.name, item.hud_align) == ("Rocket Launcher", "center")
    assert weapon.mode == "projectile"
    assert weapon.projectile_speed == 950.0
    assert weapon.cooldown == 0.8
    assert (weapon.ammo, weapon.ammo_per_shot) == (10, 1)
    assert weapon.splash_radius > 0 and weapon.splash_damage > 0
    assert weapon.light_radius > 0 and weapon.light_intensity > 0
    assert item.world_sprite == "assets/sprites/gun3.png"
    assert weapon.muzzle_flash == "assets/sprites/gun3HUD_flash.png"


def test_gun3_is_built_in_and_the_custom_slots_are_as_they_were():
    definitions = ItemDefinitions()
    with pytest.raises(ItemDefinitionError):
        definitions.set_custom("gun3", default_definition("gun3"))
    # The custom slots' authoring form has no rocket settings: a custom
    # weapon that names one does not compile, exactly as before.
    for item_id in CUSTOM_ITEM_IDS:
        assert "splash_radius" not in DEFAULT_DEFINITIONS[item_id]["weapon"]
        bad = default_definition(item_id)
        bad["weapon"]["splash_radius"] = 100.0
        with pytest.raises(ItemDefinitionError, match="unknown settings"):
            compile_definition(item_id, bad)
    # Nothing built in is saved with a map.
    assert definitions.to_level_data() == {}


def test_every_other_weapon_carries_no_blast_and_no_light():
    for item in DEFAULT_REGISTRY:
        if item.id == "gun3" or item.weapon is None:
            continue
        assert (item.weapon.splash_radius, item.weapon.light_radius) == (0.0, 0.0)


# -- firing --------------------------------------------------------------------------

def test_slot_key_3_takes_the_launcher_and_4_and_5_the_custom_slots(world):
    logic = world()
    combat = _arm(logic)
    for item_id in ("custom1", "custom2", "gun1"):
        combat.give_weapon(combat.items.resolve(item_id))
    combat.select_slot(3)
    assert combat.active_weapon == "gun3"
    combat.select_slot(4)
    assert combat.active_weapon == "custom1"
    combat.select_slot(5)
    assert combat.active_weapon == "custom2"


def test_firing_launches_one_rocket_at_950_units_a_second(world, clock):
    logic = world()
    combat = _arm(logic)
    ammo = combat.player_ammo
    store = _fire(logic)
    assert len(store) == 1
    assert store.armed == 1
    assert int(store.owner_id[0]) == PLAYER_PROJECTILE_OWNER
    assert float(np.linalg.norm(store.vel[0])) == pytest.approx(950.0, rel=1e-5)
    assert combat.player_ammo == ammo - 1
    assert logic.combat_runtime.muzzle_flash_active
    # One shot every 0.8 s.
    _fire(logic)
    assert len(store) == 1
    clock[0] += 0.79
    _fire(logic)
    assert len(store) == 1
    clock[0] += 0.02
    _fire(logic)
    assert len(store) == 2


def test_the_rockets_light_goes_with_it_and_goes_when_it_does(world, clock):
    logic = world(brushes=[WALL])
    _arm(logic)
    store = _fire(logic)
    lights = _lights(logic)
    assert len(lights) == 1
    light = lights[0]
    assert light in logic.session_runtime.session_things
    assert light.properties["radius"] == DEFAULT_REGISTRY.resolve("gun3").weapon.light_radius
    for _ in range(10):
        _step(logic, clock)
        assert len(store) == 1
        assert list(light.pos) == pytest.approx(store.pos[0].tolist())
    # It moved: 10 ticks at 950 units a second.
    assert light.pos[2] == pytest.approx(950.0 * 10 * TICK, abs=1.0)

    _step(logic, clock, 40)                      # into the wall
    assert len(store) == 0 and store.armed == 0
    assert _lights(logic) == []
    assert light not in logic.session_runtime.session_things
    assert logic.combat_runtime._projectile_lights == {}


def test_impact_explodes_with_damage_falling_off_over_the_radius(world, clock):
    near = _monster("near", 150.0, 560.0)
    far = _monster("far", -220.0, 520.0)
    away = _monster("away", -600.0, 560.0)
    logic = world(things=[near, far, away], brushes=[WALL])
    _arm(logic)
    _fire(logic)
    logic.game_state.consume_sounds()
    _step(logic, clock, 50)
    combat = logic.combat_runtime
    assert combat.projectile_blasts == 1
    lost = {m.properties["name"]: 500 - m.properties["health"] for m in (near, far, away)}
    weapon = DEFAULT_REGISTRY.resolve("gun3").weapon
    assert 0 < lost["far"] < lost["near"] < weapon.splash_damage
    assert lost["away"] == 0
    # The barrels' explosion: its Effect, its sound, the noise monsters hear.
    effects = [t for t in logic.session_runtime.session_things
               if t.properties.get("name", "").startswith("projectile_explosion")]
    assert len(effects) == 1
    assert effects[0].properties["effect_type"] == "EXPLOSION"
    assert EXPLOSION_SOUND in [s.get("file") for s in logic.game_state.consume_sounds()]
    assert any(e["source"] == "explosion" for e in combat.get_recent_noise_events())
    # Taken away once it has played.
    _step(logic, clock, int((1.0 + TRANSIENT_LINGER) / TICK) + 10)
    assert effects[0] not in logic.editor_state.things
    assert logic.explosion_runtime.transient == {}


def test_a_direct_hit_hurts_more_than_the_splash_alone(world, clock):
    target = _monster("target", 0.0, 400.0)
    logic = world(things=[target], brushes=[WALL])
    _arm(logic)
    _fire(logic)
    _step(logic, clock, 40)
    weapon = DEFAULT_REGISTRY.resolve("gun3").weapon
    lost = 500 - target.properties["health"]
    assert lost > weapon.damage
    assert logic.combat_runtime.projectile_blasts == 1


def test_the_blast_hurts_the_one_who_fired_it(world, clock):
    logic = world()
    player = logic.player_runtime.player
    player.pitch = -0.6                          # at the floor ~120 units ahead
    _arm(logic)
    _fire(logic)
    _step(logic, clock, 20)
    assert logic.combat_runtime.projectile_blasts == 1
    health = logic.player_runtime.player_health
    assert 0 < health < 100
    weapon = DEFAULT_REGISTRY.resolve("gun3").weapon
    assert 100 - health < weapon.splash_damage       # fell off with distance


def test_a_rocket_that_reaches_nothing_explodes_at_the_end_of_its_reach(world, clock):
    logic = world()
    player = logic.player_runtime.player
    player.pitch = math.radians(30.0)            # into the open sky
    _arm(logic)
    _fire(logic)
    _step(logic, clock, int(2048.0 / 950.0 / TICK) + 5)
    assert len(logic.combat_runtime._monster_projectiles) == 0
    assert logic.combat_runtime.projectile_blasts == 1
    assert _lights(logic) == []


def test_plain_projectiles_do_no_rocket_work(world, clock, monkeypatch):
    logic = world(brushes=[WALL])
    combat = logic.combat_runtime

    def never(*_args, **_kwargs):
        raise AssertionError("rocket work with no rocket in flight")

    monkeypatch.setattr(combat, "_spend_armed", never)
    monkeypatch.setattr(combat, "_carry_lights", never)
    monkeypatch.setattr(combat, "_set_off_blasts", never)
    combat._add_monster_projectile((0.0, EYE_Y, 0.0), (0.0, 0.0, 900.0), 12345, 5, 5.0)
    assert combat._monster_projectiles.armed == 0
    _step(logic, clock, 60)                      # flies into the wall and is gone
    assert len(combat._monster_projectiles) == 0
    assert combat.projectile_blasts == 0
    assert logic.explosion_runtime.transient == {}


def test_stopping_play_takes_a_rocket_in_flight_and_its_light_away(world, clock):
    logic = world()
    _arm(logic)
    _fire(logic)
    _step(logic, clock)
    assert len(_lights(logic)) == 1
    logic.session_runtime.apply_play_mode(False)
    assert _lights(logic) == []
    assert len(logic.combat_runtime._monster_projectiles) == 0
    assert logic.combat_runtime._projectile_lights == {}


# -- pickups and saves -----------------------------------------------------------

def test_picking_the_launcher_up_gives_it_and_its_rockets(world, clock):
    prop = make_thing(Prop, "launcher", (0, 40, 0), collect_enabled=True,
                      collect_type="item", collect_item="gun3")
    logic = world(things=[prop])
    _step(logic, clock, 2)
    combat = logic.combat_runtime
    assert "gun3" in combat.weapons
    assert combat.active_weapon == "gun3"
    assert combat.player_ammo == 10


def test_a_save_with_the_launcher_restores_it(world):
    logic = world()
    combat = _arm(logic)
    combat.give_weapon(combat.items.resolve("gun1"))
    combat.select_slot(3)
    combat.player_ammo = 7
    data = savegame.build_snapshot(logic, map_name="items.json")
    assert data["runtime"]["weapons"] == ["gun1", "gun3"]

    combat.reset_weapons()
    savegame.restore_snapshot(logic, data)
    assert (combat.active_weapon, combat.weapons, combat.player_ammo) == (
        "gun3", {"gun1", "gun3"}, 7)


# -- switching weapons -----------------------------------------------------------

from engine import logic_combat as _lc                    # noqa: E402


def _offsets(combat, seconds):
    """``(item shown, offset)`` each tick for *seconds* of play."""
    seen = []
    for _ in range(int(round(seconds / TICK))):
        combat.advance_switch(TICK)
        seen.append(combat.shown_weapon())
    return seen


def _two_guns(logic):
    combat = _arm(logic)
    combat.give_weapon(combat.items.resolve("gun1"))      # in hand at once
    assert not combat.switching
    return combat


def test_a_switch_lowers_the_old_weapon_then_raises_the_new_one(world):
    combat = _two_guns(world())
    assert _lc.SWITCH_TIME < 0.75
    combat.select_slot(3)
    assert combat.active_weapon == "gun3" and combat.switching
    assert combat.shown_weapon() == ("gun1", 0.0)
    seen = _offsets(combat, _lc.SWITCH_TIME + 0.1)
    down = [o for w, o in seen if w == "gun1"]
    up = [o for w, o in seen if w == "gun3"]
    # The old one goes down, all the way, then the new one comes up.
    assert down == sorted(down) and down[-1] > 0.5
    assert up == sorted(up, reverse=True) and up[-1] == 0.0
    assert [w for w, _o in seen] == ["gun1"] * len(down) + ["gun3"] * len(up)
    # Done within the switch time.
    done = next(k for k, (w, o) in enumerate(seen) if w == "gun3" and o == 0.0)
    assert (done + 1) * TICK == pytest.approx(_lc.SWITCH_TIME, abs=TICK + 1e-9)
    assert not combat.switching


def test_no_shot_goes_off_while_weapons_are_switched(world, clock):
    logic = world()
    combat = _two_guns(logic)
    combat.select_slot(3)
    store = _fire(logic)
    assert len(store) == 0
    for _ in range(int(_lc.SWITCH_TIME / TICK) - 1):
        combat.advance_switch(TICK)
        assert not combat.shot_ready(time.perf_counter())
    _offsets(combat, 0.1)
    assert combat.shot_ready(time.perf_counter())
    assert len(_fire(logic)) == 1


def test_choosing_again_mid_switch_retargets_it(world):
    combat = _two_guns(world())
    combat.give_weapon(combat.items.resolve("gun2"))
    combat.select_slot(3)                       # gun2 -> gun3
    _offsets(combat, 0.1)                       # going down
    weapon, offset = combat.shown_weapon()
    assert weapon == "gun2" and 0.0 < offset < 1.0
    combat.select_slot(1)                       # still going down: only what comes up
    after = _offsets(combat, _lc.SWITCH_TIME)
    assert after[0][1] > offset                 # carried on down, no jump
    assert {w for w, _o in after} == {"gun2", "gun1"}
    assert combat.shown_weapon() == ("gun1", 0.0)

    combat.select_slot(3)                       # gun1 -> gun3
    _offsets(combat, _lc.SWITCH_TIME * _lc.SWITCH_LOWER_SHARE + 0.1)
    weapon, offset = combat.shown_weapon()
    assert weapon == "gun3" and 0.0 < offset < 1.0      # coming up
    combat.select_slot(2)                       # down again, from where it is
    combat.advance_switch(TICK)
    weapon, lower = combat.shown_weapon()
    assert weapon == "gun3" and lower > offset
    _offsets(combat, _lc.SWITCH_TIME)
    assert combat.shown_weapon() == ("gun2", 0.0)
    assert combat.active_weapon == "gun2"


def test_choosing_the_weapon_in_hand_switches_nothing(world):
    combat = _two_guns(world())
    combat.select_slot(1)
    assert not combat.switching
    assert combat.shown_weapon() == ("gun1", 0.0)


def test_a_pickup_switches_to_its_weapon_the_same_way(world, clock):
    prop = make_thing(Prop, "launcher", (0, 40, 300), collect_enabled=True,
                      collect_type="item", collect_item="gun3")
    logic = world(things=[prop])
    combat = logic.combat_runtime
    combat.give_weapon(combat.items.resolve("gun1"))
    logic.player_runtime.player.pos.z = 300.0
    _step(logic, clock)
    assert combat.active_weapon == "gun3" and combat.switching
    assert combat.shown_weapon()[0] == "gun1"
    _step(logic, clock, int(_lc.SWITCH_TIME / TICK) + 2)
    assert combat.shown_weapon() == ("gun3", 0.0)


def test_a_paused_world_holds_the_switch(world, clock):
    logic = world()
    combat = _two_guns(logic)
    combat.select_slot(3)
    _step(logic, clock, 5)
    held = combat.shown_weapon()
    logic._tick_paused_world(TICK)
    logic._tick_paused_world(TICK)
    assert combat.shown_weapon() == held


def test_a_switch_asks_for_its_sound_once(world):
    from engine.gameplay_sounds import WEAPON_SWITCH_SOUND
    logic = world()
    combat = _two_guns(logic)
    combat.give_weapon(combat.items.resolve("gun2"))
    logic.game_state.consume_sounds()
    combat.select_slot(1)                       # in hand already: no sound
    combat.select_slot(3)
    combat.advance_switch(TICK)
    combat.select_slot(2)                       # retarget: the same switch
    files = [s.get("file") for s in logic.game_state.consume_sounds()]
    assert files == [WEAPON_SWITCH_SOUND]


def test_a_missing_switch_sound_is_skipped_quietly(fio_session, monkeypatch, capsys):
    """The file may not be there yet: the audio looks for it once, remembers
    the miss, says so once and plays nothing -- no error, no disk probe per
    switch."""
    from engine.gameplay_sounds import WEAPON_SWITCH_SOUND
    from tests.helpers.worlds import level_data, room
    session = fio_session(level_data(brushes=room(),
                                     things=[make_thing(PlayerStart, "spawn", (0, 40, 0))]))
    audio = session.view.audio
    # As with a working sound device (none here): misses are remembered.
    monkeypatch.setattr(audio, "_ensure_pygame_mixer", lambda: True)
    missing = "no_such_sound_for_this_test.mp3"
    asked = []
    lookup = audio._lookup_sound_instance
    monkeypatch.setattr(audio, "_lookup_sound_instance",
                        lambda name: asked.append(name) or lookup(name))
    capsys.readouterr()
    for name in (missing, WEAPON_SWITCH_SOUND):
        for _ in range(3):
            session.game_state.queue_sound({"file": name, "volume": 1.0})
            audio._process_sound_queue()
    assert asked.count(missing) == 1
    assert asked.count(WEAPON_SWITCH_SOUND) <= 1
    assert capsys.readouterr().out.count(missing) <= 1
    # ...and the one miss is in the missing-file list (engine.missing_files).
    from engine.missing_files import missing_files
    assert [record.path for record in missing_files()].count("assets/sounds/" + missing) == 1
    del audio, lookup
