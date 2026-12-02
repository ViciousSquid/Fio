"""Which sides of touching water brushes are shared (engine/water_joins.py)."""

import numpy as np
import pytest

from engine.water_joins import Joins, find_joins, seam_values


def _boxes(*boxes):
    centres = np.array([b[0] for b in boxes], dtype=float)
    halves = np.array([b[1] for b in boxes], dtype=float)
    return centres, halves


def test_two_pools_side_by_side_share_their_facing_sides_whole():
    # A: x -100..100; B: x 100..300; same z span and the same top.
    centres, halves = _boxes(((0, -50, 0), (100, 50, 80)), ((200, -50, 0), (100, 50, 80)))
    joins = find_joins(centres, halves)
    assert joins.partner.tolist() == [[-1, 1, -1, -1], [0, -1, -1, -1]]
    assert joins.lo[0, 1] == pytest.approx(-0.5) and joins.hi[0, 1] == pytest.approx(0.5)
    assert joins.lo[1, 0] == pytest.approx(-0.5) and joins.hi[1, 0] == pytest.approx(0.5)


def test_a_narrow_pool_joins_part_of_a_wide_ones_side():
    wide = ((0, -50, 0), (100, 50, 200))           # z -200..200
    narrow = ((0, -50, 260), (100, 50, 60))        # z 200..320, touching wide's +Z
    joins = find_joins(*_boxes(wide, narrow))
    assert joins.partner[0, 3] == 1 and joins.partner[1, 2] == 0
    # wide's +Z side runs along x: the narrow one covers all of it here (same x span)
    assert (joins.lo[0, 3], joins.hi[0, 3]) == pytest.approx((-0.5, 0.5))
    offset = ((40, -50, 260), (30, 50, 60))        # x 10..70 of wide's x -100..100
    joins = find_joins(*_boxes(wide, offset))
    assert (joins.lo[0, 3], joins.hi[0, 3]) == pytest.approx((0.05, 0.35))
    assert (joins.lo[1, 2], joins.hi[1, 2]) == pytest.approx((-0.5, 0.5))


def test_different_tops_a_gap_a_corner_only_or_an_angled_brush_do_not_join():
    a = ((0, -50, 0), (100, 50, 80))
    higher = ((200, -40, 0), (100, 50, 80))        # top 10 higher: a step, a fall
    gap = ((210, -50, 0), (100, 50, 80))           # 10 apart
    corner = ((200, -50, 160), (100, 50, 80))      # meets at a corner only
    for other in (higher, gap, corner):
        assert not find_joins(*_boxes(a, other)).joined.any(), other
    joins = find_joins(*_boxes(a, ((200, -50, 0), (100, 50, 80))), boxy=[True, False])
    assert not joins.joined.any()


def test_the_longest_shared_stretch_wins_a_side():
    a = ((0, -50, 0), (100, 50, 200))
    short = ((200, -50, -150), (100, 50, 50))      # shares 100 of a's +X
    long_ = ((200, -50, 100), (100, 50, 100))      # shares 200
    joins = find_joins(*_boxes(a, short, long_))
    assert joins.partner[0, 1] == 2


def test_seam_values_are_the_mean_of_both_sides():
    joins = Joins(partner=np.array([[-1, 1, -1, -1], [0, -1, -1, -1]]),
                  lo=np.zeros((2, 4)), hi=np.zeros((2, 4)))
    amp = seam_values([10.0, 20.0], joins)
    assert amp.tolist() == [[0.0, 15.0, 0.0, 0.0], [15.0, 0.0, 0.0, 0.0]]
    flow = seam_values([[2.0, 0.0], [0.0, 4.0]], joins)
    assert flow[0, 1].tolist() == [1.0, 2.0] and flow[1, 0].tolist() == [1.0, 2.0]


def test_no_brushes_or_one_join_nothing():
    assert find_joins(np.zeros((0, 3)), np.zeros((0, 3))).partner.shape == (0, 4)
    assert not find_joins(*_boxes(((0, 0, 0), (10, 10, 10)))).joined.any()
