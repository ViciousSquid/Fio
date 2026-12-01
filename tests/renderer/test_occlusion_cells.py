"""The occlusion book, asked once a frame instead of once a cell.

A frame used to ask the book about every visible cell group in turn (a
Python call a cell: 884 a frame on the 3,604-brush streaming map) and to
rebuild each cell's coordinates from the index's array. It now asks the book
which cells it would skip -- those with a streak, a handful -- and looks
each up; the index hands out the same cells and signatures while no group
changed. The answers must be the ones the cell-by-cell walk gave.
"""

import numpy as np
import pytest

from engine import cell_cull
from engine.render_table import RenderTable
from tests.helpers.worlds import box_brush


def _random_book(rng, cells, frame):
    book = cell_cull.OcclusionProbeBook()
    for coord in cells:
        for _ in range(int(rng.integers(0, 6))):
            book.record(coord, int(rng.integers(0, 3)) if rng.random() < 0.3 else 0,
                        frame - int(rng.integers(0, 2 * cell_cull.MAX_RESULT_AGE + 2)))
    return book


@pytest.mark.parametrize("seed", range(30))
def test_the_mask_is_the_cell_by_cell_walks(seed):
    rng = np.random.default_rng(seed)
    count = int(rng.integers(0, 60))
    cells = [(int(x), int(z)) for x, z in
             {(int(a), int(b)) for a, b in rng.integers(-6, 6, (count, 2))}]
    frame = 500
    # The book also knows cells that are not among the groups, and the
    # groups hold cells the book has never heard of.
    book = _random_book(rng, cells + [(99, 99), (-40, 3)], frame)
    groups = cells[: max(0, len(cells) - 3)] + [(77, 0)]
    near_sq = rng.choice([0.0, 10.0, 1e4, 1e7, np.nan], len(groups))
    exempt = 256.0
    reference = cell_cull.culled_group_mask_reference(book, groups, near_sq, exempt, frame)
    fast = cell_cull.culled_group_mask(book, groups, near_sq, exempt, frame)
    assert fast.dtype == reference.dtype
    assert fast.tolist() == reference.tolist()
    given = cell_cull.culled_group_mask(book, groups, near_sq, exempt, frame,
                                        dict(zip(groups, range(len(groups)))))
    assert given.tolist() == reference.tolist()


def test_culled_cells_are_exactly_the_cells_culled_is_true_of():
    rng = np.random.default_rng(3)
    cells = [(x, z) for x in range(-5, 5) for z in range(-5, 5)]
    for frame in (0, 7, 500):
        book = _random_book(rng, cells, frame)
        assert sorted(book.culled_cells(frame)) == sorted(
            c for c in cells if book.culled(c, frame))


def test_cell_coords_are_the_int_tuples_of_the_array():
    cells = np.array([[3, -4], [0, 0], [-7, 12]], dtype=np.int64)
    coords = cell_cull.cell_coords(cells)
    assert coords == [(int(c[0]), int(c[1])) for c in cells]
    assert all(type(v) is int for coord in coords for v in coord)


def test_retire_takes_a_set_as_it_takes_any_cells():
    def book():
        made = cell_cull.OcclusionProbeBook()
        for coord in [(0, 0), (1, 2), (5, 5), (-3, 4)]:
            for _ in range(3):
                made.record(coord, 0, 10)
        return made
    keep = [(1, 2), (-3, 4), (8, 8)]
    by_list, by_set, by_array_rows = book(), book(), book()
    by_list.retire(keep)
    by_set.retire(frozenset(keep))
    by_array_rows.retire(np.array(keep, dtype=np.int64))
    assert by_list._streak == by_set._streak == by_array_rows._streak
    assert by_list._last_result == by_set._last_result == by_array_rows._last_result


def _table(count=40):
    brushes = [box_brush("b%d" % i, ((i % 8) * 700.0, 64.0, (i // 8) * 700.0),
                         (128.0, 128.0, 128.0)) for i in range(count)]
    table = RenderTable()
    table.begin_frame(brushes, epoch=1)
    return table, brushes


def _fresh_visible(table, slots):
    index = cell_cull.CellGroupIndex(table)
    return index.visible(slots)


def _same(a, b):
    assert (a is None) == (b is None)
    if a is None:
        return
    for x, y in zip(a[:5], b[:5]):
        assert np.array_equal(x, y) and x.dtype == y.dtype
    assert a[5] == b[5]


def test_the_index_hands_out_the_same_cells_while_nothing_changed():
    table, _brushes = _table()
    index = cell_cull.CellGroupIndex(table)
    slots = np.arange(table.count)
    first = index.visible(slots)
    again = index.visible(slots)
    assert again[3] is first[3] and again[5] is first[5]
    _same(first, _fresh_visible(table, slots))
    # Another set of visible rows: other cells, and a fresh index agrees.
    fewer = slots[::3]
    other = index.visible(fewer)
    assert other[3] is not first[3]
    _same(other, _fresh_visible(table, fewer))
    # And back: still what a fresh index gives.
    _same(index.visible(slots), _fresh_visible(table, slots))


def test_a_changed_group_is_not_served_from_what_was_kept():
    table, brushes = _table()
    index = cell_cull.CellGroupIndex(table)
    slots = np.arange(table.count)
    before = index.visible(slots)
    brushes[5]["pos"] = [5 * 700.0 + 40.0, 64.0, 0.0]
    table.refresh_transforms(brushes, [5])
    index.update(table, [5])
    after = index.visible(slots)
    assert after[5] is not before[5]
    assert after[5] != before[5]
    _same(after, _fresh_visible(table, slots))
