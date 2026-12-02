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


# -- one body of water, one reflection probe ------------------------------------------

def _water_table(*boxes):
    from engine.render_table import RenderTable
    from tests.helpers.worlds import box_brush
    brushes = []
    for k, (pos, size) in enumerate(boxes):
        b = box_brush(f"w{k}", pos, size)
        b.update(is_water=True, shader='Water')
        brushes.append(b)
    table = RenderTable()
    table.begin_frame(brushes, 1)
    return table


def test_touching_brushes_make_one_body_and_a_lone_one_none():
    from engine.water_joins import water_bodies
    table = _water_table(((0, -50, 0), (200, 100, 160)),        # 0: x -100..100
                         ((200, -50, 0), (200, 100, 160)),      # 1: x 100..300, joins 0
                         ((380, -50, 0), (160, 100, 160)),      # 2: x 300..460, joins 1
                         ((2000, -50, 0), (200, 100, 160)))     # 3: alone
    body, lo, hi = water_bodies(table)
    assert set(body) == {0, 1, 2} and len(set(body.values())) == 1
    index = body[0]
    assert lo[index].tolist() == pytest.approx([-100, -100, -80])
    assert hi[index].tolist() == pytest.approx([460, 0, 80])


def test_a_body_reflects_the_probe_nearest_it_that_reaches_it():
    from engine.water_joins import body_probes
    lo, hi = np.array([[-100, -100, -80]]), np.array([[460, 0, 80]])
    positions = np.array([[0.0, 50.0, 0.0],        # over the water
                          [600.0, 50.0, 0.0],      # 140 past its end
                          [5000.0, 50.0, 0.0]])    # far away
    radii = np.array([400.0, 400.0, 400.0])
    assert body_probes(lo, hi, positions, radii, [True, True, True]).tolist() == [0]
    assert body_probes(lo, hi, positions, radii, [False, True, True]).tolist() == [1]
    assert body_probes(lo, hi, positions, radii, [False, False, True]).tolist() == [-1]


@pytest.mark.parametrize("renderer", ["forward", "hd_high"])
def test_touching_brushes_share_the_probe_only_one_centre_was_near(renderer):
    import importlib
    pytest.importorskip("OpenGL", reason="the renderers need PyOpenGL")
    passes = importlib.import_module(f"engine.renderer.{renderer}.passes")
    table = _water_table(((0, -50, 0), (400, 100, 200)),        # centre at x 0
                         ((400, -50, 0), (400, 100, 200)),      # centre at x 400
                         ((3000, -50, 0), (400, 100, 200)))     # alone, far away

    class _View:
        _probe_capture_pass = False
        # One probe at x -150, radius 300: it holds the first brush's centre
        # (150 away) but not the second's (550), which reflected the sky.
        _probe_frame = (np.array([[-150.0, 50.0, 0.0]]), np.array([300.0]), np.array([7]))

    chosen = passes.PassesMixin._water_probe_textures(_View(), table, np.array([0, 1, 2]))
    assert chosen.tolist() == [7, 7, 0]


def test_lone_brushes_choose_their_probe_as_before():
    pytest.importorskip("OpenGL", reason="the renderers need PyOpenGL")
    from engine.renderer.forward.passes import PassesMixin
    table = _water_table(((0, -50, 0), (400, 100, 200)), ((3000, -50, 0), (400, 100, 200)))

    class _View:
        _probe_capture_pass = False
        _probe_frame = (np.array([[-150.0, 50.0, 0.0], [2900.0, 50.0, 0.0]]),
                        np.array([300.0, 300.0]), np.array([7, 9]))

    assert PassesMixin._water_probe_textures(_View(), table, np.array([0, 1])).tolist() == [7, 9]
    _View._probe_frame = (np.array([[9000.0, 0.0, 0.0]]), np.array([10.0]), np.array([7]))
    assert PassesMixin._water_probe_textures(_View(), table, np.array([0, 1])) is None
