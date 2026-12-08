"""Curves that touch along an edge meet without a crack or a shading seam,
and stay two curves (engine.patch_seams): the shared edge is subdivided
alike on both sides, and where the surfaces join smoothly both sides give
its vertices one normal. A crease stays hard; a lone curve is unchanged."""
import numpy as np

from engine import patch_geometry as pg
from engine import patch_seams as ps
from engine.render_table import RenderTable


def _curve(world, subdivisions=(8, 8), inverted=False):
    """A curve brush whose control grid is *world* (``(h, w, 3)``)."""
    world = np.asarray(world, dtype=np.float64)
    brush = pg.make_curve('cylinder', (0.0, 0.0, 0.0))
    pos = np.asarray(brush['pos'], dtype=np.float64)
    patch = pg.make_patch(world - pos, subdivisions=subdivisions,
                          inverted=inverted)
    assert pg.set_grid(brush, patch)
    assert np.allclose(pg.world_points(brush), world, atol=1e-9)
    return brush


def _cylinder(y0, height=128.0, top_scale=1.0, subdivisions=(8, 8)):
    rows = pg.cylinder(64.0, height) + (0.0, y0, 0.0)
    top = rows[2].copy()
    top[:, [0, 2]] *= top_scale
    rows[2] = top
    rows[1] = (rows[0] + rows[2]) * 0.5
    return rows


def _world_mesh(brush, mesh):
    pos = np.asarray(brush['pos'], dtype=np.float64)
    return (mesh.positions + pos).reshape(mesh.rows, mesh.cols, 3), \
        mesh.normals.reshape(mesh.rows, mesh.cols, 3)


def _angle(a, b):
    a = a / np.linalg.norm(a, axis=-1, keepdims=True)
    b = b / np.linalg.norm(b, axis=-1, keepdims=True)
    return np.degrees(np.arccos(np.clip(np.einsum('...k,...k->...', a, b), -1, 1)))


def test_stacked_cylinders_share_their_ring_sample_for_sample():
    low = _curve(_cylinder(0.0), subdivisions=(8, 8))
    high = _curve(_cylinder(128.0), subdivisions=(3, 2))
    meshes = ps.seam_meshes([low, high])
    pa, _ = _world_mesh(low, meshes[0])
    pb, _ = _world_mesh(high, meshes[1])
    # The finer side wins along the ring; across, each keeps its own.
    assert pa.shape[1] == pb.shape[1] == 4 * 8 + 1
    assert pa.shape[0] == 8 + 1 and pb.shape[0] == 2 + 1
    np.testing.assert_allclose(pa[-1], pb[0], rtol=0, atol=1e-9)
    # Without the seam the coarse ring would leave T-junctions.
    alone = pg.tessellate(high['patch'])
    assert alone.cols == 4 * 3 + 1


def test_finest_subdivision_travels_along_a_chain():
    a = _curve(_cylinder(0.0), subdivisions=(2, 2))
    b = _curve(_cylinder(128.0), subdivisions=(4, 2))
    c = _curve(_cylinder(256.0), subdivisions=(12, 2))
    seams = ps.find_seams([a, b, c])
    assert {i: seams[i][:2] for i in seams} == {0: (12, 2), 1: (12, 2), 2: (12, 2)}


def test_row_meets_column_of_a_transposed_neighbour():
    low = _curve(_cylinder(0.0, top_scale=0.8), subdivisions=(6, 4))
    # The same kind of piece above, its grid transposed: the shared ring is
    # its first column, and (to face the same way) it is inverted.
    above = _cylinder(128.0, top_scale=0.6)
    above[0] = _cylinder(0.0, top_scale=0.8)[2]
    above[1] = (above[0] + above[2]) * 0.5
    high = _curve(above.transpose(1, 0, 2), subdivisions=(2, 3), inverted=True)
    edges = ps.shared_edges([low, high])
    assert edges == [(0, 1, 1, 2, False)]
    meshes = ps.seam_meshes([low, high])
    pa, na = _world_mesh(low, meshes[0])
    pb, nb = _world_mesh(high, meshes[1])
    # low's u (around) is high's v; high's u (up) keeps its own 2.
    assert pa.shape[1] == pb.shape[0] == 4 * 6 + 1
    assert pb.shape[1] == 2 + 1
    np.testing.assert_allclose(pa[-1], pb[:, 0], rtol=0, atol=1e-9)
    # A smooth (shallow) join: one normal on both sides.
    assert np.array_equal(na[-1], nb[:, 0])


def test_reversed_edge_matches_end_to_end():
    low = _curve(_cylinder(0.0), subdivisions=(5, 2))
    above = _cylinder(128.0)[:, ::-1]           # the ring the other way round
    high = _curve(above, subdivisions=(7, 2), inverted=True)
    assert ps.shared_edges([low, high]) == [(0, 1, 1, 0, True)]
    meshes = ps.seam_meshes([low, high])
    pa, na = _world_mesh(low, meshes[0])
    pb, nb = _world_mesh(high, meshes[1])
    np.testing.assert_allclose(pa[-1], pb[0, ::-1], rtol=0, atol=1e-9)
    assert np.array_equal(na[-1], nb[0, ::-1])


def test_smooth_join_shares_its_normals():
    # A straight tube under a tapering one: the surfaces meet at ~6 degrees.
    low = _curve(_cylinder(0.0))
    above = _cylinder(128.0, top_scale=0.8)
    high = _curve(above)
    before_a = pg.tessellate(low['patch']).normals.reshape(9, 33, 3)
    before_b = pg.tessellate(high['patch']).normals.reshape(9, 33, 3)
    assert _angle(before_a[-1], before_b[0]).max() > 3.0
    meshes = ps.seam_meshes([low, high])
    _pa, na = _world_mesh(low, meshes[0])
    _pb, nb = _world_mesh(high, meshes[1])
    assert np.array_equal(na[-1], nb[0])
    # Halfway between the two sides' own normals, still unit length.
    np.testing.assert_allclose(np.linalg.norm(na[-1], axis=1), 1.0, atol=1e-12)
    assert _angle(na[-1], before_a[-1]).max() < _angle(before_a[-1], before_b[0]).max()
    # Away from the edge nothing changed.
    np.testing.assert_array_equal(na[:-1], before_a[:-1])


def test_a_crease_keeps_both_normals():
    # A wall standing on a floor, sharing the floor's back edge: 90 degrees.
    xs = np.linspace(-64.0, 64.0, 3)
    wall = np.array([[[x, y, 0.0] for x in xs] for y in (0.0, 32.0, 64.0)])
    floor = np.array([[[x, 0.0, z] for x in xs] for z in (64.0, 32.0, 0.0)])
    a = _curve(wall, subdivisions=(4, 4))
    b = _curve(floor, subdivisions=(2, 2))
    assert ps.shared_edges([a, b]) == [(0, 0, 1, 1, False)]
    meshes = ps.seam_meshes([a, b])
    pa, na = _world_mesh(a, meshes[0])
    pb, nb = _world_mesh(b, meshes[1])
    np.testing.assert_allclose(pa[0], pb[-1], rtol=0, atol=1e-9)
    assert pa.shape[1] == pb.shape[1] == 4 + 1
    np.testing.assert_allclose(_angle(na[0], nb[-1]), 90.0, atol=1e-6)
    np.testing.assert_array_equal(na, pg.tessellate(
        dict(a['patch'], subdivisions=[4, 4])).normals.reshape(na.shape))


def test_a_lone_curve_is_unchanged():
    brush = pg.make_curve('cylinder', (0.0, 0.0, 0.0))  # its own seam is no seam
    patch = brush['patch']
    assert ps.find_seams([brush]) == {}
    assert ps.shared_edges([brush]) == []
    assert pg.frozen(patch) == pg.frozen(patch, None)
    assert all(key != pg.SEAM_KEY for key, _ in pg.frozen(patch))
    before = pg.tessellate(patch)
    for mesh in (pg.tessellate(pg.thawed(pg.frozen(patch))),
                 ps.seam_meshes([brush])[0]):
        for name in ('positions', 'normals', 'uvs', 'indices'):
            assert getattr(mesh, name).tobytes() == getattr(before, name).tobytes()
        assert (mesh.rows, mesh.cols, mesh.extent) == (before.rows, before.cols,
                                                       before.extent)


def test_curves_apart_do_not_join():
    low = _curve(_cylinder(0.0))
    high = _curve(_cylinder(128.0 + 0.01))
    assert ps.find_seams([low, high]) == {}


def test_render_table_records_carry_the_seams_and_follow_a_move():
    low = _curve(_cylinder(0.0), subdivisions=(8, 8))
    high = _curve(_cylinder(128.0), subdivisions=(3, 2))
    table = RenderTable()
    table.sync([low, high], 1)

    def seams():
        return [dict(rec.patch).get(pg.SEAM_KEY) for rec in table.geometry_records]

    joined = seams()
    assert all(seam is not None for seam in joined)
    mesh = pg.tessellate(pg.thawed(table.geometry_records[1].patch))
    assert mesh.cols == 4 * 8 + 1

    # One moves away: both records lose their seam (the neighbour too).
    high['pos'] = [high['pos'][0], high['pos'][1] + 40.0, high['pos'][2]]
    table.refresh_transforms(table.brushes, [1])
    assert seams() == [None, None]
    assert pg.tessellate(pg.thawed(table.geometry_records[1].patch)).cols == 4 * 3 + 1

    # And back: joined again, with the same seams as before.
    high['pos'] = [high['pos'][0], high['pos'][1] - 40.0, high['pos'][2]]
    table.refresh_rows(table.brushes, [1])
    assert seams() == joined


def test_render_table_without_curves_finds_no_seams():
    brush = {'id': 'b', 'pos': [0.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0]}
    table = RenderTable()
    table.sync([brush], 1)
    assert table._curve_slots == set() and table._seam_of == {}
