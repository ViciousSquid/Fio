"""The hole an active portal cuts in its wall for the player (engine.portal_holes)."""

import math

import pytest

from engine.brush_geometry import box_to_geometry
from engine.constants import brush_aabb_bounds
from engine.portal_holes import (
    HOLE_DEPTH, HOLE_FRONT, PortalHole, carve_box, carve_brushes,
    carve_gathered, hole_box)
from engine.portal_transform import basis_from_rotation
from tests.helpers.worlds import angled_brush, box_brush


def _volume(lo, hi):
    return (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2])


def test_the_hole_runs_behind_the_aperture_plane():
    # Facing -x (yaw 270), 200 wide and 256 high, on x = 100.
    lo, hi = hole_box((100.0, 128.0, 0.0), basis_from_rotation([270.0, 0.0, 0.0]),
                      200.0, 256.0)
    assert lo[0] == pytest.approx(100.0 - HOLE_FRONT)
    assert hi[0] == pytest.approx(100.0 + HOLE_DEPTH)
    assert (lo[1], hi[1]) == pytest.approx((0.0, 256.0))
    assert (lo[2], hi[2]) == pytest.approx((-100.0, 100.0))


def test_a_floor_portal_is_cut_downwards():
    lo, hi = hole_box((0.0, 0.0, 0.0), basis_from_rotation([0.0, -90.0, 0.0]),
                      128.0, 128.0)
    # Pitch -90 faces up: the hole goes down into the floor.
    assert lo[1] == pytest.approx(-HOLE_DEPTH)
    assert hi[1] == pytest.approx(HOLE_FRONT)


def test_a_turned_portal_cuts_nothing():
    assert hole_box((0.0, 0.0, 0.0), basis_from_rotation([30.0, 0.0, 0.0]),
                    128.0, 256.0) is None


def test_carving_leaves_the_box_less_the_hole():
    lo, hi = (0.0, 0.0, 0.0), (64.0, 256.0, 512.0)
    hole_lo, hole_hi = (-1.0, 0.0, 100.0), (96.0, 200.0, 300.0)
    pieces = carve_box(lo, hi, hole_lo, hole_hi)
    total = sum(_volume(a, b) for a, b in pieces)
    cut = 64.0 * 200.0 * 200.0
    assert total == pytest.approx(_volume(lo, hi) - cut)
    for a, b in pieces:
        overlap = all(min(b[i], hole_hi[i]) > max(a[i], hole_lo[i]) for i in range(3))
        assert not overlap, "a piece reaches into the hole"


def test_a_box_that_only_touches_the_hole_is_left_whole():
    # The floor's top face is the aperture's bottom edge.
    lo, hi = (-512.0, -32.0, -512.0), (512.0, 0.0, 512.0)
    assert carve_box(lo, hi, (-1.0, 0.0, -100.0), (96.0, 256.0, 100.0)) == [(lo, hi)]


def _wall_hole():
    """A portal 8 units in front of a wall whose face is at x = 100."""
    box = hole_box((92.0, 128.0, 0.0), basis_from_rotation([270.0, 0.0, 0.0]),
                   200.0, 256.0)
    return PortalHole(*box)


def test_a_box_wall_is_cut_and_the_rest_left_alone():
    wall = box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))
    floor = box_brush("floor", (0.0, -16.0, 0.0), (1024.0, 32.0, 1024.0))
    out = carve_brushes([floor, wall], [_wall_hole()])
    assert out[0] is floor
    pieces = out[1:]
    assert pieces and all(p.get('_portal_hole_piece') for p in pieces)
    total = sum(_volume(brush_aabb_bounds(p)[:3], brush_aabb_bounds(p)[3:]) for p in pieces)
    assert total == pytest.approx(32.0 * 256.0 * 1024.0 - 32.0 * 256.0 * 200.0)


def test_no_hole_hands_the_list_back_as_it_is():
    brushes = [box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))]
    assert carve_brushes(brushes, []) is brushes
    far = PortalHole((5000.0, 0.0, 0.0), (5100.0, 100.0, 100.0))
    assert carve_brushes(brushes, [far]) is brushes


def test_movers_and_doors_keep_their_walls():
    mover = box_brush("mover", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0), is_mover=True)
    door = box_brush("door", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0), is_door=True)
    assert carve_brushes([mover, door], [_wall_hole()]) == [mover, door]


def test_a_box_saved_as_planes_is_cut_like_a_box():
    """Most walls are stored as six axis planes: the shape passes would
    meet them whole, so they move to the box passes, in pieces."""
    wall = box_to_geometry(box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0)))
    assert 'geometry' in wall
    aabb, mesh, shapes = carve_gathered([], [wall], ['shape'], [_wall_hole()])
    assert mesh == [] and shapes == []
    assert aabb and all(p.get('_portal_hole_piece') for p in aabb)


def test_an_angled_wall_keeps_its_shape():
    wall = angled_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))
    aabb, mesh, shapes = carve_gathered([], [wall], ['shape'], [_wall_hole()])
    assert aabb == [] and mesh == [wall] and shapes == ['shape']


def test_pieces_are_kept_while_the_wall_stands():
    hole = _wall_hole()
    wall = box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))
    first = carve_brushes([wall], [hole])
    assert carve_brushes([wall], [hole]) == first
    assert all(a is b for a, b in zip(carve_brushes([wall], [hole]), first))
    assert not math.isnan(first[0]['pos'][0])


def _hole_at(z):
    box = hole_box((92.0, 128.0, z), basis_from_rotation([270.0, 0.0, 0.0]),
                   100.0, 128.0)
    return PortalHole(*box)


def _held(hole):
    """Every piece object *hole* keeps, wherever in its cache."""
    held = set()
    for kept in hole._pieces.values():
        held.update(id(p) for p in kept[2])
        if kept[3] is not None:
            held.update(id(p) for p in kept[3][1])
    return held


def test_a_moving_hole_before_a_still_one_is_not_kept_by_it():
    """A hole that moves is a new hole each tick: the still hole on the same
    wall must not keep every piece it ever cut (it grew without end)."""
    wall = box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))
    still = _hole_at(300.0)
    for step in range(50):
        moving = _hole_at(-300.0 + step)
        out = carve_brushes([wall], [moving, still])
        cut = 100.0 * 128.0 * 32.0
        total = sum(_volume(brush_aabb_bounds(p)[:3], brush_aabb_bounds(p)[3:]) for p in out)
        assert total == pytest.approx(32.0 * 256.0 * 1024.0 - 2 * cut)
    assert len(still._pieces) <= 1
    assert len(_held(still)) <= 6


def test_two_still_holes_on_one_wall_keep_their_pieces():
    wall = box_brush("wall", (116.0, 128.0, 0.0), (32.0, 256.0, 1024.0))
    a, b = _hole_at(-300.0), _hole_at(300.0)
    first = carve_brushes([wall], [a, b])
    again = carve_brushes([wall], [a, b])
    assert len(first) == len(again)
    assert all(x is y for x, y in zip(first, again))
