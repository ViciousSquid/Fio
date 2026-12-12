"""``SpatialGrid.add_static``: a streamed-in prop's collision proxies filed
without rebuilding the grid.

Big World builds a cell's props as the cell comes in. Repopulating a large
world for every few props cost ~150 ms a time, so plain static brushes are
added to the cells they cover instead. What is asked of the grid afterwards
must be exactly what a full populate of the same brushes would answer.
"""

import random

import glm
import numpy as np
import pytest

from engine.spatial_grid import SpatialGrid
from tests.helpers.worlds import box_brush, room


def _props(count, seed=7):
    rng = random.Random(seed)
    return [box_brush(f"prop{i}", (rng.uniform(-1500, 1500), rng.uniform(0, 64),
                                   rng.uniform(-1500, 1500)),
                      (rng.uniform(8, 300), rng.uniform(8, 128), rng.uniform(8, 300)))
            for i in range(count)]


def _grids():
    world = room() + [box_brush("pillar", (600, 64, 600), (64, 128, 64))]
    props = _props(120)
    whole = SpatialGrid()
    whole.populate(world + props)
    added = SpatialGrid()
    added.populate(world)
    assert added.add_static(props[:50])
    assert added.add_static(props[50:])
    return whole, added, world + props


def _bucket_ids(grid):
    return {coord: sorted(id(b) for b in bucket) for coord, bucket in grid.cells.items()}


def test_added_brushes_are_filed_where_a_populate_files_them():
    whole, added, _brushes = _grids()
    assert _bucket_ids(added) == _bucket_ids(whole)
    assert sorted(map(id, added._all_solid)) == sorted(map(id, whole._all_solid))


def test_queries_answer_as_after_a_full_populate():
    whole, added, _brushes = _grids()
    rng = random.Random(3)
    for _ in range(200):
        x, z = rng.uniform(-1700, 1700), rng.uniform(-1700, 1700)
        lo = glm.vec3(x - 20, 0, z - 20)
        hi = glm.vec3(x + 20, 40, z + 20)
        assert (sorted(map(id, added.get_potential_colliders(lo, hi)))
                == sorted(map(id, whole.get_potential_colliders(lo, hi))))
        assert added.raycast_down(x, z, 1000.0) == whole.raycast_down(x, z, 1000.0)
        assert added.overlaps_wall(x, 20.0, z, 16.0) == whole.overlaps_wall(x, 20.0, z, 16.0)
        start = glm.vec3(x, 32.0, z)
        end = glm.vec3(rng.uniform(-1700, 1700), 32.0, rng.uniform(-1700, 1700))
        assert added.has_line_of_sight(start, end) == whole.has_line_of_sight(start, end)
    xs = np.array([rng.uniform(-1700, 1700) for _ in range(64)])
    zs = np.array([rng.uniform(-1700, 1700) for _ in range(64)])
    a = added.raycast_down_batch(xs, zs, np.full(64, 1000.0))
    w = whole.raycast_down_batch(xs, zs, np.full(64, 1000.0))
    assert np.array_equal(np.nan_to_num(a, nan=-1.0), np.nan_to_num(w, nan=-1.0))


def test_line_of_sight_rows_match_the_rebuilt_ones():
    whole, added, _brushes = _grids()
    a, w = added._los_rows, whole._los_rows
    for coord in w.static_bounds_by_cell:
        def boxes(rows, cell):
            return sorted(entry[1:] for entry in rows.static_bounds_by_cell.get(cell, ()))
        assert boxes(a, coord) == boxes(w, coord)
        got = sorted(tuple(a.lo[r]) + tuple(a.hi[r]) for r in a.static_by_cell[coord])
        want = sorted(tuple(w.lo[r]) + tuple(w.hi[r]) for r in w.static_by_cell[coord])
        assert got == want
    assert set(a.static_by_cell) == set(w.static_by_cell)
    assert {k: len(v) for k, v in a.brushes_by_cell.items()} == \
        {k: len(v) for k, v in w.brushes_by_cell.items()}


@pytest.mark.parametrize("kind", [
    {"is_mover": True}, {"is_door": True}, {"is_trigger": True}, {"is_water": True},
])
def test_kinds_only_populate_files_are_refused(kind):
    grid = SpatialGrid()
    grid.populate(room())
    before = _bucket_ids(grid)
    assert grid.add_static([box_brush("new", (0, 0, 0), (32, 32, 32)),
                            box_brush("odd", (64, 0, 0), (32, 32, 32), **kind)]) is False
    assert _bucket_ids(grid) == before, "a refused add must file nothing"


def test_physics_bodies_hidden_and_fog_are_left_out_as_populate_leaves_them():
    grid = SpatialGrid()
    grid.populate(room())
    body = box_brush("body", (0, 0, 0), (32, 32, 32))
    body["_physics_body"] = True
    assert grid.add_static([body, box_brush("hidden", (0, 0, 0), (32, 32, 32), hidden=True),
                            box_brush("fog", (0, 0, 0), (32, 32, 32), is_fog=True)])
    names = {b.get("name") for bucket in grid.cells.values() for b in bucket}
    assert not names & {"body", "hidden", "fog"}


def test_every_populate_is_counted():
    grid = SpatialGrid()
    assert grid.populations == 0
    grid.populate(room())
    grid.add_static(_props(3))
    grid.populate(room())
    assert grid.populations == 2


def _rows_by_brush(grid):
    """Every cell's brushes, each with its box, from the batched rows and
    from the per-query rows: what both say, whatever rows they are in."""
    rows = grid._rows_now()
    cells = {}
    for i, key in enumerate(rows.keys.tolist()):
        picked = rows.rows[rows.starts[i]:rows.starts[i + 1]].tolist()
        cells[key] = [(id(rows.brushes[r]), tuple(rows.lo[r]), tuple(rows.hi[r]),
                       bool(rows.shaped[r]), int(rows.passes[r])) for r in picked]
    boxes = grid._boxes()
    return (cells, {c: sorted(v) for c, v in boxes.statics.items()},
            {c: sorted(map(id, v)) for c, v in boxes.moving.items()})


def test_rows_in_use_are_extended_not_rebuilt_and_match_a_rebuild():
    """Rows a query already built are extended for the cells the new props
    cover: what they hold is what rows built whole hold."""
    from engine import spatial_grid
    lift = box_brush("lift", (-300, 32, -300), (128, 16, 128))
    lift['is_mover'] = True
    world = room() + [box_brush("pillar", (600, 64, 600), (64, 128, 64)), lift]
    props = _props(120)
    added = SpatialGrid()
    added.populate(world)
    built = []
    real = spatial_grid._CellRows.__init__

    def counted(self, cells):
        built.append(1)
        real(self, cells)

    for part in (props[:40], props[40:41], props[41:]):
        added._boxes()                  # both rows current, as in play
        built.clear()
        spatial_grid._CellRows.__init__ = counted
        try:
            assert added.add_static(part)
            got = _rows_by_brush(added)
        finally:
            spatial_grid._CellRows.__init__ = real
        assert built == [], "extended, not built whole"
        whole = SpatialGrid()
        whole.populate(world + props[:props.index(part[-1]) + 1])
        assert got == _rows_by_brush(whole)
    rng = random.Random(5)
    xs = np.array([rng.uniform(-1700, 1700) for _ in range(64)])
    zs = np.array([rng.uniform(-1700, 1700) for _ in range(64)])
    a = added.raycast_down_batch(xs, zs, np.full(64, 1000.0))
    w = whole.raycast_down_batch(xs, zs, np.full(64, 1000.0))
    assert np.array_equal(np.nan_to_num(a, nan=-1.0), np.nan_to_num(w, nan=-1.0))
    for x, z in zip(xs.tolist(), zs.tolist()):
        assert added.overlaps_wall(x, 20.0, z, 16.0) == whole.overlaps_wall(x, 20.0, z, 16.0)
