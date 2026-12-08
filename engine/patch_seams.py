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

#: Spatial-hash cell for finding edges by their first control point.
_CELL = 1.0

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


def shared_edges(brushes):
    """The edges the curves in *brushes* share: ``(i, side_i, j, side_j,
    reversed)`` with ``i < j``, sides numbered row 0, last row, column 0,
    last column, and *reversed* when the two control lines run opposite
    ways. Anything in *brushes* that is not a curve shares nothing."""
    lines = []                  # (i, side, (n, 3) world line)
    cells = {}
    for i, brush in enumerate(brushes):
        if not pg.is_curve(brush):
            continue
        points = pg.world_points(brush)
        for side in range(_SIDES):
            line = _line(points, side)
            if float(np.max(np.ptp(line, axis=0))) <= TOUCH:
                continue        # a pole: every point the same
            k = len(lines)
            lines.append((i, side, line))
            for end in (line[0], line[-1]):
                key = tuple(np.floor(end / _CELL).astype(np.int64).tolist())
                cells.setdefault(key, []).append(k)

    found = []
    seen = set()
    for k, (i, side, line) in enumerate(lines):
        base = np.floor(line[0] / _CELL).astype(np.int64)
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                for dz in (-1, 0, 1):
                    key = (int(base[0]) + dx, int(base[1]) + dy, int(base[2]) + dz)
                    for m in cells.get(key, ()):
                        if m <= k or (k, m) in seen:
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
                        seen.add((k, m))
                        found.append((i, side, j, side_j, rev))
    return found


def find_seams(brushes):
    """``{index: seam}`` for the curves in *brushes* that share an edge with
    another; a curve sharing none is left out. A seam is the hashable value
    :func:`engine.patch_geometry.frozen` carries and
    :func:`engine.patch_geometry.tessellate` honours: ``(su, sv, indices,
    normals)``, the subdivisions to tessellate at and, as float64/int64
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

    # Each joined curve's visible normals at those subdivisions.
    normals = {}
    shape = {}
    for i in joined:
        patch = brushes[i][pg.KEY]
        points = pg.grid(patch)
        su, sv = final[i]
        pos, du, dv = pg._surface(points, su, sv)
        n = pg._normals(points, pos, du, dv, su, sv)
        if patch.get('inverted'):
            n = -n
        shape[i] = n.shape[:2]
        normals[i] = n.reshape(-1, 3)

    # Edge vertices joined smoothly share one normal: the normalised sum over
    # every vertex linked to them (a corner where several curves meet).
    smooth = math.cos(math.radians(SMOOTH_DEGREES))
    verts = _Union()
    for i, side_i, j, side_j, rev in edges:
        a = _edge_vertices(side_i, *shape[i])
        b = _edge_vertices(side_j, *shape[j])
        if rev:
            b = b[::-1]
        if len(a) != len(b):
            continue            # cannot happen: one control line, one subdivision
        dots = np.einsum('ij,ij->i', normals[i][a], normals[j][b])
        for va, vb in zip(a[dots >= smooth].tolist(), b[dots >= smooth].tolist()):
            verts.join((i, va), (j, vb))
    groups = {}
    for node in list(verts.parent):
        groups.setdefault(verts.find(node), []).append(node)
    shared = {i: ([], []) for i in joined}
    for members in groups.values():
        if len(members) < 2:
            continue
        members.sort()
        total = np.zeros(3)
        for i, v in members:
            total = total + normals[i][v]
        length = float(np.linalg.norm(total))
        if length < 1e-12:
            continue
        value = total / length
        for i, v in members:
            shared[i][0].append(v)
            shared[i][1].append(value)

    out = {}
    for i in joined:
        idx, nrm = shared[i]
        order = np.argsort(np.asarray(idx, dtype=np.int64), kind='stable')
        idx = np.asarray(idx, dtype=np.int64)[order]
        nrm = np.asarray(nrm, dtype=np.float64).reshape(-1, 3)[order]
        out[i] = (int(final[i][0]), int(final[i][1]),
                  idx.tobytes(), np.ascontiguousarray(nrm).tobytes())
    return out


def seam_meshes(brushes):
    """Every curve in *brushes*' :class:`engine.patch_geometry.PatchMesh`
    with its seams, by index (for tools and tests; the renderers get theirs
    through :class:`engine.render_table.RenderTable`)."""
    seams = find_seams(brushes)
    return {i: pg.tessellate(pg.thawed(pg.frozen(brush[pg.KEY], seams.get(i))))
            for i, brush in enumerate(brushes) if pg.is_curve(brush)}
