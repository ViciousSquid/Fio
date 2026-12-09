"""Weapon pickups: their look, their spin and their lighting, as table data.

* A collectible Prop has ``collect_lit`` (Lit by world), on unless the map
  says otherwise -- a map saved before it existed gets it on -- and it
  survives a save and a load.
* The entity table resolves a built-in weapon's pickup under the pickup look
  (Settings > Appearance > Pickups): Neon swaps in the square tile, Rotates
  gives it a spin shape; Flat without Rotates leaves the row exactly as it
  was (its own sprite, no spin) and no pickup row is drawn by the pickup pass.
* The spin angle comes from the play clock in one column step, advances with
  it and stands still while the world is paused.
* The light at a lit pickup comes from the table's lights; one far from every
  light is dark.
"""

import math

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="editor.things needs PyQt5")

from editor.things import Light, PlayerStart, Thing                  # noqa: E402
from engine import pickup_look                                         # noqa: E402
from engine.entity_table import EntityTable                            # noqa: E402
from engine.pickup_look import (CLASSIC_LOOK, DEFAULT_LOOK, PickupLook,  # noqa: E402
                                SPIN_RATE, SPIN_ROUND, SPIN_SQUARE)
from engine.prop_entity import Prop, prop_physics                      # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room          # noqa: E402

pytestmark = pytest.mark.qt


def _pickup(name="Shotgun", item="gun2", pos=(0.0, 24.0, 0.0), **props):
    return make_thing(prop_physics, name, pos, collect_enabled=True,
                      collect_type="item", collect_item=item,
                      render_mode="billboard", gravity=False, no_collision=True,
                      **props)


def _table(things, look=DEFAULT_LOOK):
    table = EntityTable()
    table.set_pickup_look(look)
    table.begin_frame(list(things), epoch=1)
    return table


# -- Lit by world ---------------------------------------------------------------

def test_a_pickup_is_lit_by_the_world_unless_told_otherwise():
    assert _pickup().properties["collect_lit"] is True
    assert _pickup(collect_lit=False).properties["collect_lit"] is False


def test_an_old_map_without_the_key_gets_it_on():
    record = _pickup().to_dict()
    del record["properties"]["collect_lit"]
    loaded = Thing.from_dict(record)
    assert loaded.properties["collect_lit"] is True
    assert pickup_look.is_lit(loaded.properties)


@pytest.mark.parametrize("lit", [True, False])
def test_the_flag_round_trips_through_save_and_load(lit):
    loaded = Thing.from_dict(_pickup(collect_lit=lit).to_dict())
    assert isinstance(loaded, prop_physics)
    assert loaded.properties["collect_lit"] is lit
    again = Thing.from_dict(loaded.to_dict())
    assert again.properties["collect_lit"] is lit


def test_the_flag_round_trips_through_a_saved_level(qt_app):
    from editor.editor_state import EditorState
    state = EditorState()
    record = _pickup("Old").to_dict()
    del record["properties"]["collect_lit"]              # saved before the flag
    data = level_data(
        brushes=room(),
        things=[make_thing(PlayerStart, "spawn", (0.0, 40.0, -300.0)),
                _pickup("Lit"), _pickup("Unlit", pos=(64.0, 24.0, 0.0), collect_lit=False)])
    data["things"].append(record)
    state.load_from_data(data)
    saved = state.get_level_data()
    by_name = {t["properties"].get("name"): t for t in saved["things"]}
    assert by_name["Lit"]["properties"]["collect_lit"] is True
    assert by_name["Unlit"]["properties"]["collect_lit"] is False
    assert by_name["Old"]["properties"]["collect_lit"] is True

    again = EditorState()
    again.load_from_data(saved)
    flags = {t.properties.get("name"): t.properties.get("collect_lit") for t in again.things}
    assert flags["Lit"] is True and flags["Unlit"] is False and flags["Old"] is True


def test_scenery_has_no_lit_flag():
    scenery = make_thing(Prop, "Poster", (0.0, 24.0, 0.0), render_mode="billboard",
                         sprite_path="assets/sprites/gun1.png")
    assert "collect_lit" not in scenery.properties
    table = _table([scenery])
    assert not table.pickup_lit[0]
    assert table.pickup_icon[0] == -1


# -- the look ------------------------------------------------------------------------

def _recipe_path(table, slot):
    key, filename, subfolder, _cache = table.sprite_recipes()[table.sprite_key_id[slot]][0]
    return "assets/%s/%s" % (subfolder, filename)


@pytest.mark.parametrize("index, item", list(enumerate(("gun1", "gun2", "gun3", "custom1", "custom2"))))
def test_neon_shows_the_square_tile_and_flat_the_badge(index, item):
    pickup = _pickup(item=item)
    assert pickup.properties["sprite_path"] == "assets/sprites/%s.png" % item
    table = _table([pickup], PickupLook("neon", True))
    assert table.pickup_icon[0] == index
    assert _recipe_path(table, 0) == "assets/sprites/%s_neon.png" % item
    assert table.pickup_spin[0] == SPIN_SQUARE
    np.testing.assert_allclose(table.pickup_edge[0], pickup_look.WEAPON_ICONS[index].neon_edge,
                               atol=1e-6)

    assert table.set_pickup_look(PickupLook("flat", True))
    assert _recipe_path(table, 0) == "assets/sprites/%s.png" % item
    assert table.pickup_spin[0] == SPIN_ROUND
    np.testing.assert_allclose(table.pickup_edge[0], pickup_look.WEAPON_ICONS[index].flat_edge,
                               atol=1e-6)


def test_flat_without_rotates_is_the_row_as_it_always_was():
    pickup = _pickup(collect_lit=False)
    classic = _table([pickup], CLASSIC_LOOK)
    plain = EntityTable()
    plain.begin_frame([_pickup(collect_lit=False)], epoch=1)
    plain.set_pickup_look(CLASSIC_LOOK)
    for table in (classic, plain):
        assert table.pickup_spin[0] == 0
        assert len(table.pickup_rows()) == 0          # the sprite pass draws it
        assert table.sprite_recipes()[table.sprite_key_id[0]] == \
            table.sprite_recipes()[table.pickup_flat_key[0]]
        assert _recipe_path(table, 0) == "assets/sprites/gun2.png"
        np.testing.assert_array_equal(table.sprite_size[0], (32.0, 32.0))


def test_changing_the_look_is_one_gather_and_moves_the_draw_version():
    table = _table([_pickup("A", "gun1"), _pickup("B", "gun3", pos=(64.0, 24.0, 0.0))])
    before = (table.draw_version, table.pickup_version)
    assert not table.set_pickup_look(DEFAULT_LOOK)            # the same look: nothing
    assert (table.draw_version, table.pickup_version) == before
    assert table.set_pickup_look(PickupLook("neon", False))
    assert table.draw_version > before[0] and table.pickup_version > before[1]
    assert list(table.pickup_spin[:2]) == [0, 0]
    assert _recipe_path(table, 1) == "assets/sprites/gun3_neon.png"


def test_an_authors_own_sprite_keeps_it_and_does_not_spin():
    pickup = _pickup(sprite_path="assets/sprites/health.png")
    table = _table([pickup])
    assert table.pickup_icon[0] == -1
    assert table.pickup_spin[0] == 0
    assert _recipe_path(table, 0) == "assets/sprites/health.png"


# -- the spin ------------------------------------------------------------------------

def test_the_angle_is_the_play_clock_in_one_step():
    table = _table([_pickup("A"), _pickup("B", pos=(64.0, 24.0, 0.0))])
    rows = table.spinning_rows()
    assert list(rows) == [0, 1]
    assert table.advance_pickups(0.0) == 2
    start = table.pickup_angle[rows].copy()
    np.testing.assert_allclose(start, table.pickup_phase[rows], atol=1e-6)
    table.advance_pickups(0.5)
    turned = (table.pickup_angle[rows] - start) % (2 * math.pi)
    np.testing.assert_allclose(turned, 0.5 * SPIN_RATE, atol=1e-5)
    # Side by side, they do not turn in step.
    assert start[0] != start[1]


def test_a_table_without_spinning_pickups_does_nothing():
    table = _table([_pickup()], CLASSIC_LOOK)
    version = table.draw_version
    assert table.advance_pickups(3.0) == 0
    assert table.draw_version == version


def _angle(session):
    with session.render_state() as frame:
        table = frame.entity_table
        rows = table.spinning_rows()
        assert len(rows) == 1
        return float(table.pickup_angle[rows[0]])


def test_the_spin_advances_with_the_play_clock_and_freezes_on_pause(fio_session):
    session = fio_session(level_data(
        brushes=room(),
        things=[make_thing(PlayerStart, "spawn", (0.0, 40.0, -300.0)), _pickup()]))
    session.start_play()
    session.step(1)
    first = _angle(session)
    session.step(30)
    second = _angle(session)
    turned = (second - first) % (2 * math.pi)
    assert turned == pytest.approx(30 * session.logic.TICK_DURATION * SPIN_RATE, abs=1e-3)

    clock = session.logic.prop_runtime.pickup_clock
    session.logic.session_runtime.set_world_paused("test", True)
    session.step(30)
    assert session.logic.prop_runtime.pickup_clock == clock
    assert _angle(session) == second
    session.logic.session_runtime.set_world_paused("test", False)
    session.step(30)
    assert _angle(session) != second


def test_facing_holds_the_spinning_pickups_face_on_and_writes_them_once():
    table = _table([_pickup("A"), _pickup("B", pos=(64.0, 24.0, 0.0))])
    rows = table.spinning_rows()
    table.advance_pickups(1.25, facing=True)
    np.testing.assert_array_equal(table.pickup_angle[rows], 0.0)
    # Unchanged rows are not written again: an angle set behind its back stays.
    table.pickup_angle[rows[0]] = 2.0
    table.advance_pickups(3.0, facing=True)
    assert table.pickup_angle[rows[0]] == np.float32(2.0)
    # Spinning again picks the play clock back up.
    table.advance_pickups(0.5)
    turned = (table.pickup_angle[rows] - table.pickup_phase[rows]) % (2 * math.pi)
    np.testing.assert_allclose(turned, (0.5 * SPIN_RATE) % (2 * math.pi), atol=1e-5)


def test_the_overhead_camera_shows_pickups_face_on_and_first_person_spins_them(fio_session):
    session = fio_session(level_data(
        brushes=room(),
        things=[make_thing(PlayerStart, "spawn", (0.0, 40.0, -300.0)), _pickup()]))
    session.start_play()
    session.logic.camera.start_camera_transition(target_mode="overhead", duration=0.0)
    session.step(2)
    assert _angle(session) == 0.0
    session.step(30)
    assert _angle(session) == 0.0
    session.logic.camera.start_camera_transition(target_mode="First Person", duration=0.0)
    session.step(2)
    first = _angle(session)
    session.step(30)
    assert _angle(session) != first


# -- the light -----------------------------------------------------------------------

def test_a_lit_pickup_far_from_every_light_is_dark_and_one_beside_a_light_is_not():
    lamp = make_thing(Light, "lamp", (0.0, 64.0, 0.0), radius=300.0, intensity=1.0,
                      colour=[255, 255, 255])
    near = _pickup("Near", pos=(0.0, 24.0, 40.0))
    far = _pickup("Far", pos=(2000.0, 24.0, 0.0))
    unlit = _pickup("Unlit", pos=(2000.0, 24.0, 64.0), collect_lit=False)
    things = [lamp, near, far, unlit]
    table = _table(things)
    assert table.light_pickups()
    slot = {t.properties["name"]: i for i, t in enumerate(things)}
    np.testing.assert_allclose(table.pickup_light[slot["Far"]], pickup_look.BASE_AMBIENT,
                               atol=1e-6)
    assert table.pickup_light[slot["Near"]].min() > 0.5
    # Not lit: drawn full bright, as before.
    assert not table.pickup_lit[slot["Unlit"]]
    np.testing.assert_array_equal(table.pickup_light[slot["Unlit"]], (1.0, 1.0, 1.0))
    assert list(table.lit_pickup_rows()) == [slot["Near"], slot["Far"]]
    # Nothing changed: nothing is worked out again.
    assert not table.light_pickups()


def test_a_wall_between_a_shadow_casting_light_and_a_pickup_darkens_it():
    lamp = make_thing(Light, "lamp", (0.0, 64.0, 0.0), radius=400.0, intensity=1.0,
                      colour=[255, 255, 255], casts_shadows=True)
    pickup = _pickup("Behind", pos=(100.0, 24.0, 0.0))
    table = _table([lamp, pickup])
    table.light_pickups(play_mode=True, sight=lambda start, end: False)
    np.testing.assert_allclose(table.pickup_light[1], pickup_look.BASE_AMBIENT, atol=1e-6)
    table._pickup_light_key = None
    traced = table._pickup_lighting.traced
    table.light_pickups(play_mode=True, sight=lambda start, end: False)
    # Neither moved: the line of sight is not traced again.
    assert table._pickup_lighting.traced == traced


def test_light_at_matches_the_lit_shaders_falloff():
    light = pickup_look.light_at([[0.0, 0.0, 0.0]], [[100.0, 0.0, 0.0]],
                                 [[2.0, 1.0, 0.5]], [200.0])
    np.testing.assert_allclose(light[0], 0.1 + 0.25 * np.array([2.0, 1.0, 0.5]))
