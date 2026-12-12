"""New objects go where the user is (editor/placement.py), not the origin."""

import pytest

from editor.placement import (PLACE_AHEAD, WALL_MARGIN, floor_below, placement_ahead,
                              standing_feet)


def box(pos, size, **extra):
    brush = {'pos': list(pos), 'size': list(size)}
    brush.update(extra)
    return brush


FLOOR = box((0, -32, 0), (4096, 64, 4096))           # top at y = 0


def test_placed_ahead_of_the_camera_on_the_floor():
    # yaw 0 looks along +x
    pos = placement_ahead((100.0, 120.0, 50.0), 0.0, [FLOOR])
    assert pos == pytest.approx([100.0 + PLACE_AHEAD, 0.0, 50.0])

    # yaw -90 (the editor's default) looks along -z
    pos = placement_ahead((0.0, 120.0, 0.0), -90.0, [FLOOR])
    assert pos == pytest.approx([0.0, 0.0, -PLACE_AHEAD], abs=1e-6)


def test_stops_short_of_a_wall_in_the_way():
    wall = box((100, 64, 0), (16, 256, 512))           # near face at x = 92
    pos = placement_ahead((0.0, 120.0, 0.0), 0.0, [FLOOR, wall])
    assert pos[0] == pytest.approx(92.0 - WALL_MARGIN)
    assert pos[1] == pytest.approx(0.0)


def test_set_down_on_the_highest_floor_below_not_one_above():
    table = box((PLACE_AHEAD, 20, 0), (64, 40, 64))     # top at y = 40
    ceiling = box((PLACE_AHEAD, 300, 0), (512, 16, 512))
    pos = placement_ahead((0.0, 120.0, 0.0), 0.0, [FLOOR, table, ceiling])
    assert pos[1] == pytest.approx(40.0)


def test_triggers_and_water_are_not_floors():
    trigger = box((PLACE_AHEAD, 50, 0), (64, 100, 64), is_trigger=True)
    pos = placement_ahead((0.0, 120.0, 0.0), 0.0, [FLOOR, trigger])
    assert pos[1] == pytest.approx(0.0)


def test_snapped_to_the_grid():
    pos = placement_ahead((3.0, 120.0, 7.0), 0.0, [FLOOR], grid=16)
    assert pos[0] % 16 == 0 and pos[2] % 16 == 0


def test_a_glm_camera_position_is_accepted():
    glm = pytest.importorskip("glm")
    pos = placement_ahead(glm.vec3(0.0, 120.0, 0.0), 0.0, [FLOOR])
    assert pos == pytest.approx([PLACE_AHEAD, 0.0, 0.0])


def test_with_no_floor_it_stays_at_camera_height():
    assert placement_ahead((0.0, 120.0, 0.0), 0.0, [])[1] == pytest.approx(120.0)


def test_terrain_is_a_floor():
    class Terrain:
        def get_height_at_safe(self, x, z):
            return 12.5
    assert floor_below(0.0, 0.0, 100.0, [], Terrain()) == pytest.approx(12.5)
    assert floor_below(0.0, 0.0, 10.0, [], Terrain()) is None


# -- standing_feet: a new PlayerStart is never in the ground ---------------------------

HULL = 100.0
ROOM_FLOOR = box((0, 8, 0), (1024, 16, 1024))          # y 0..16: a Room's bottom wall


def test_feet_inside_a_floor_are_raised_onto_it():
    assert standing_feet(0.0, 0.0, 0.0, HULL, [ROOM_FLOOR]) == pytest.approx(16.0)
    assert standing_feet(0.0, 0.0, 9.0, HULL, [ROOM_FLOOR]) == pytest.approx(16.0)


def test_feet_on_or_above_the_floor_stay_where_they_are():
    assert standing_feet(0.0, 0.0, 16.0, HULL, [ROOM_FLOOR]) == pytest.approx(16.0)   # touching
    assert standing_feet(0.0, 0.0, 40.0, HULL, [ROOM_FLOOR]) == pytest.approx(40.0)
    assert standing_feet(0.0, 0.0, 0.0, HULL, []) == pytest.approx(0.0)


def test_a_body_whose_head_is_in_a_brush_above_is_lifted_past_it():
    # Feet just under a low slab: standing there, the body would be inside it.
    slab = box((0, 60, 0), (128, 20, 128))              # y 50..70
    assert standing_feet(0.0, 0.0, 0.0, HULL, [slab]) == pytest.approx(70.0)


def test_a_stack_of_brushes_is_climbed_to_the_first_clear_space():
    lower = box((0, 8, 0), (512, 16, 512))              # 0..16
    crate = box((0, 48, 0), (64, 64, 64))               # 16..80 -- in the way once on the floor
    assert standing_feet(0.0, 0.0, 0.0, HULL, [crate, lower]) == pytest.approx(80.0)


def test_a_wall_beside_the_start_does_not_lift_it():
    wall = box((40, 128, 0), (16, 256, 512))            # x 32..48: beside x = 0, not under it
    assert standing_feet(0.0, 0.0, 16.0, HULL, [ROOM_FLOOR, wall]) == pytest.approx(16.0)


def test_never_lowered_and_not_lifted_onto_a_ceiling_far_above():
    ceiling = box((0, 248, 0), (1024, 16, 1024))        # 240..256
    assert standing_feet(0.0, 0.0, 0.0, HULL, [ROOM_FLOOR, ceiling]) == pytest.approx(16.0)


def test_triggers_water_and_hidden_brushes_are_not_ground():
    for extra in ({'is_trigger': True}, {'is_water': True}, {'hidden': True}):
        brush = box((0, 50, 0), (256, 100, 256), **extra)
        assert standing_feet(0.0, 0.0, 0.0, HULL, [brush]) == pytest.approx(0.0), extra


def test_terrain_above_the_feet_raises_them():
    class Terrain:
        def get_height_at_safe(self, x, z):
            return 30.0
    assert standing_feet(0.0, 0.0, 0.0, HULL, [], Terrain()) == pytest.approx(30.0)
    assert standing_feet(0.0, 0.0, 50.0, HULL, [], Terrain()) == pytest.approx(50.0)
    rock = box((0, 40, 0), (64, 40, 64))                # 20..60, half sunk in the ground
    assert standing_feet(0.0, 0.0, 0.0, HULL, [rock], Terrain()) == pytest.approx(60.0)


def test_terrain_that_fails_or_has_no_height_there_is_ignored():
    class Broken:
        def get_height_at_safe(self, x, z):
            raise RuntimeError("no terrain here")
    class Off:
        def get_height_at_safe(self, x, z):
            return None
    assert standing_feet(0.0, 0.0, 5.0, HULL, [], Broken()) == pytest.approx(5.0)
    assert standing_feet(0.0, 0.0, 5.0, HULL, [], Off()) == pytest.approx(5.0)
