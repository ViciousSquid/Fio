"""Where curves touch, so they meet without a crack or a shading seam.

Two curves (:mod:`engine.patch_geometry`) touch along an edge when a whole
boundary row or column of one has the same control points, in the world, as
a whole boundary row or column of the other -- in either order, and a row of
one may be a column of the other. Each is still its own patch (nothing is
welded); here the edges they share are found and each curve is given a
*seam*, which its tessellation honours:

* **Subdivisions.** A shared control line has the same sections on both
  sides, so the edge's samples coincide when both sides subdivide it alike.
  Each curve's horizontal and vertical subdivisions are linked to the ones
  its neighbours use along the shared edges (through chains of curves, so a
  ring of pieces agrees all the way round), and every linked set takes the
  finest of them: no T-junction, no crack.
* **Normals.** Where the two surfaces join smoothly -- their visible normals
  at an edge vertex within :data:`SMOOTH_DEGREES` -- that vertex takes the
  normalised sum of the normals of every curve meeting there, the same value
  on each side, so the shading runs straight across. A sharper join (a
  crease) keeps each side's own normal.

A curve that touches nothing has no seam, and tessellates exactly as before.
An edge a curve shares with itself (a closed tube's seam) is not a seam:
a lone curve stays the lone curve. NumPy only, no GL.
"""

from __future__ import annotations

import math

import numpy as np

from engine import patch_geometry as pg

#: How far apart (world units) two control points may be and still be the
#: same point of a shared edge.
TOUCH = 1e-3

#: Edge vertices whose visible normals differ by less than this share one
#: normal; a sharper join is a crease and stays hard.
SMOOTH_DEGREES = 30.0

#: Spatial-hash cell for finding edges by their first control point, and
#: its offset: a grid-snapped point (whole, half, quarter units) lies well
#: inside a cell, so it is looked for in one.
_CELL = 1.0
_CELL_SHIFT = 0.371

# The four boundary lines of a ``(h, w, 3)`` control grid: row 0, the last
# row (both along u: axis 0), column 0, the last column (along v: axis 1).
_SIDES = 4


def _line(points, side):
    if side == 0:
        return points[0, :]
    if side == 1:
        return points[-1, :]
    if side == 2:
        return points[:, 0]
    return points[:, -1]


def _axis(side):
    """0 when the side runs along u (a row), 1 along v (a column)."""
    return 0 if side < 2 else 1


def _edge_vertices(side, rows, cols):
    """Row-major indices of a tessellation grid's vertices along *side*, in
    the order of the side's control line."""
    if side == 0:
        return np.arange(cols)
    if side == 1:
        return (rows - 1) * cols + np.arange(cols)
    if side == 2:
        return np.arange(rows) * cols
    return np.arange(rows) * cols + (cols - 1)


class _Union:
    def __init__(self):
        self.parent = {}

    def find(self, a):
        parent = self.parent
        parent.setdefault(a, a)
        root = a
        while parent[root] != root:
            root = parent[root]
        while parent[a] != root:
            parent[a], a = root, parent[a]
        return root

    def join(self, a, b):
        ra, rb = self.find(a), self.find(b)
        if ra != rb:
            self.parent[max(ra, rb)] = min(ra, rb)


def _cells(lo, hi):
    """The hash cells from *lo* to *hi* (the cells a point within
    :data:`TOUCH` of another can be in: one, unless it lies that close to a
    cell's side)."""
    if lo == hi:
        return (tuple(lo),)
    return [(x, y, z) for x in range(lo[0], hi[0] + 1)
            for y in range(lo[1], hi[1] + 1) for z in range(lo[2], hi[2] + 1)]


def _lines(brushes):
    """Every curve's non-degenerate boundary lines: ``[(i, side, (n, 3))]``
    in the world."""
    lines = []
    for i, brush in enumerate(brushes):
        if not pg.is_curve(brush):
            continue
        points = pg.world_points(brush)
        for side in range(_SIDES):
            line = _line(points, side)
            if float(np.max(line.max(axis=0) - line.min(axis=0))) <= TOUCH:
                continue        # a pole: every point the same
            lines.append((i, side, line))
    return lines


def shared_edges(brushes):
    """The edges the curves in *brushes* share: ``(i, side_i, j, side_j,
    reversed)`` with ``i < j``, sides numbered row 0, last row, column 0,
    last column, and *reversed* when the two control lines run opposite
    ways. Anything in *brushes* that is not a curve shares nothing."""
    lines = _lines(brushes)
    if len(lines) < 2:
        return []
    # Each line filed under the cell of each of its ends; looked up by the
    # cells its first point may be in.
    ends = np.floor((np.array([(ln[0], ln[-1]) for _i, _s, ln in lines])
                     + _CELL_SHIFT) / _CELL).astype(np.int64).tolist()
    cells = {}
    for k, (first, last) in enumerate(ends):
        cells.setdefault(tuple(first), []).append(k)
        if last != first:
            cells.setdefault(tuple(last), []).append(k)

    firsts = np.array([ln[0] for _i, _s, ln in lines])
    lows = np.floor((firsts + (_CELL_SHIFT - TOUCH)) / _CELL).astype(np.int64).tolist()
    highs = np.floor((firsts + (_CELL_SHIFT + TOUCH)) / _CELL).astype(np.int64).tolist()
    found = []
    for k, (i, side, line) in enumerate(lines):
        candidates = set()
        for key in _cells(lows[k], highs[k]):
            candidates.update(cells.get(key, ()))
        for m in sorted(candidates):
            if m <= k:
                continue
            j, side_j, other = lines[m]
            if j == i or len(other) != len(line):
                continue
            if float(np.max(np.abs(other - line))) <= TOUCH:
                rev = False
            elif float(np.max(np.abs(other[::-1] - line))) <= TOUCH:
                rev = True
            else:
                continue
            found.append((i, side, j, side_j, rev))
    return found


#: Visible normals of a control grid at some subdivisions, by its exact
#: inputs: while one curve is dragged, the others' are not worked out again.
_NORMALS = {}
_NORMALS_LIMIT = 1024


def _visible_normals(patch, su, sv):
    """``(rows, cols, 3)``: the normals :func:`engine.patch_geometry.tessellate`
    gives *patch* at ``(su, sv)`` (the visible side's)."""
    points = pg.grid(patch)
    inverted = bool(patch.get('inverted'))
    key = (points.shape, points.tobytes(), su, sv, inverted)
    n = _NORMALS.get(key)
    if n is None:
        pos, du, dv = pg._surface(points, su, sv)
        n = pg._normals(points, pos, du, dv, su, sv)
        if inverted:
            n = -n
        n.setflags(write=False)
        if len(_NORMALS) >= _NORMALS_LIMIT:
            _NORMALS.clear()
        _NORMALS[key] = n
    return n


def _components(a, b, count):
    """Connected-component labels of *count* nodes joined in pairs
    ``(a[k], b[k])``: the smallest node of each component."""
    labels = np.arange(count)
    while True:
        low = np.minimum(labels[a], labels[b])
        before = labels.copy()
        np.minimum.at(labels, a, low)
        np.minimum.at(labels, b, low)
        labels = labels[labels]
        if np.array_equal(labels, before):
            return labels


def find_seams(brushes):
    """``{index: seam}`` for the curves in *brushes* that share an edge with
    another; a curve sharing none is left out. A seam is the hashable value
    :func:`engine.patch_geometry.frozen` carries and
    :func:`engine.patch_geometry.tessellate` honours: ``(su, sv, indices,
    normals)``, the subdivisions to tessellate at and, as int64/float64
    bytes, the edge vertices' shared (visible-side) normals."""
    edges = shared_edges(brushes)
    if not edges:
        return {}

    # Subdivisions: each curve's (u, v) linked across the shared edges, and
    # every linked set at the finest of its members.
    subs = _Union()
    joined = sorted({e[0] for e in edges} | {e[2] for e in edges})
    own = {i: pg.subdivisions(brushes[i][pg.KEY]) for i in joined}
    for i, side_i, j, side_j, _rev in edges:
        subs.join((i, _axis(side_i)), (j, _axis(side_j)))
    finest = {}
    for i in joined:
        for axis in (0, 1):
            root = subs.find((i, axis))
            finest[root] = max(finest.get(root, 0), own[i][axis])
    final = {i: (finest[subs.find((i, 0))], finest[subs.find((i, 1))])
             for i in joined}

    # Each joined curve's visible normals at those subdivisions, numbered
    # one after another (curve i's vertex v is node offset[i] + v).
    shape, offset, blocks = {}, {}, []
    total = 0
    for i in joined:
        n = _visible_normals(brushes[i][pg.KEY], *final[i])
        shape[i] = n.shape[:2]
        offset[i] = total
        total += shape[i][0] * shape[i][1]
        blocks.append(n.reshape(-1, 3))
    normals = np.concatenate(blocks)

    # Edge vertices joined smoothly share one normal: the normalised sum over
    # every vertex linked to them (a corner where several curves meet).
    smooth = math.cos(math.radians(SMOOTH_DEGREES))
    pairs_a, pairs_b = [], []
    for i, side_i, j, side_j, rev in edges:
        a = _edge_vertices(side_i, *shape[i]) + offset[i]
        b = _edge_vertices(side_j, *shape[j]) + offset[j]
        if rev:
            b = b[::-1]
        if len(a) != len(b):
            continue            # cannot happen: one control line, one subdivision
        keep = np.einsum('ij,ij->i', normals[a], normals[b]) >= smooth
        pairs_a.append(a[keep])
        pairs_b.append(b[keep])
    a = np.concatenate(pairs_a)
    b = np.concatenate(pairs_b)
    shared = {i: (np.empty(0, np.int64), np.empty((0, 3))) for i in joined}
    if len(a):
        nodes, inverse = np.unique(np.concatenate([a, b]), return_inverse=True)
        labels = _components(inverse[:len(a)], inverse[len(a):], len(nodes))
        sums = np.zeros((len(nodes), 3))
        np.add.at(sums, labels, normals[nodes])
        length = np.sqrt(np.einsum('ij,ij->i', sums, sums))
        ok = length[labels] > 1e-12
        value = sums[labels] / np.where(ok, length[labels], 1.0)[:, None]
        nodes, value = nodes[ok], value[ok]
        # nodes is sorted, so each curve's are one run of it.
        cuts = np.searchsorted(nodes, [offset[i] for i in joined] + [total])
        for k, i in enumerate(joined):
            run = slice(cuts[k], cuts[k + 1])
            shared[i] = (nodes[run] - offset[i], value[run])

    out = {}
    for i in joined:
        idx, nrm = shared[i]
        out[i] = (int(final[i][0]), int(final[i][1]),
                  np.ascontiguousarray(idx, dtype=np.int64).tobytes(),
                  np.ascontiguousarray(nrm, dtype=np.float64).tobytes())
    return out


def seam_meshes(brushes):
    """Every curve in *brushes*' :class:`engine.patch_geometry.PatchMesh`
    with its seams, by index (for tools and tests; the renderers get theirs
    through :class:`engine.render_table.RenderTable`)."""
    seams = find_seams(brushes)
    return {i: pg.tessellate(pg.thawed(pg.frozen(brush[pg.KEY], seams.get(i))))
            for i, brush in enumerate(brushes) if pg.is_curve(brush)}
