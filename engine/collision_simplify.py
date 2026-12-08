"""Simplified collision meshes generated from models.

A model drawn with thousands of triangles rarely needs them to collide: a
catwalk section is a floor and two railings, and a body or the player only
has to meet a crude ``U``. :func:`simplify` turns a model's triangles into a
handful of boxes that follow its shape:

1. **Voxels.** The model's bounds are cut into a coarse grid
   (:data:`RESOLUTION` cells along its longest side) and every cell a
   triangle passes through is marked, by sampling points over each triangle
   at less than half a cell apart.
2. **Gaps closed.** Within every slice of the grid along each axis, holes
   narrower than :data:`CLOSE_CELLS` cells each way are filled (a
   morphological closing with a flat square). A railing's posts and rails
   become a wall; the walkway between two railings, open to the sky, stays
   open; a right-angled corner stays square.
3. **Enclosed space filled.** Cells the outside cannot reach (a barrel's
   inside) are solid.
4. **Boxes.** The solid cells are merged greedily into boxes, and each face
   of a box with nothing beside it is pulled back to the model's own surface
   (the sampled points), so a floor's top is where the floor is drawn, not
   at the edge of a cell.
5. **Mesh.** Each box is twelve outward-facing triangles; corners the boxes
   share are one vertex, so dragging a corner moves every box that meets
   there.

Nothing here is Qt or OpenGL; NumPy only. A result is in the model's own
space, as :meth:`engine.logic_collision.LogicCollision._model_file_mesh`
gives it. :func:`simplify` returns None when no simpler shape is possible:
a model with no surface, or one whose own triangles are already fewer than
the boxes would need (:func:`worth_it`).
"""

from __future__ import annotations

import math

import numpy as np

#: Cells along the model's longest side.
RESOLUTION = 16
#: A coarser try when the first gives more than :data:`MAX_BOXES` boxes.
FALLBACK_RESOLUTION = 10
#: Holes up to this many cells across (each way, within a slice) are closed.
CLOSE_CELLS = 3
#: More boxes than this is no longer a crude shape: the coarser grid is
#: tried, and past that there is no simplified mesh.
MAX_BOXES = 48
#: Sample points per cell width along a triangle's longest edge (more than
#: two, so no cell a triangle crosses is missed).
SAMPLES_PER_CELL = 2.5
#: Columns of one box whose tops differ by more than this share of a cell's
#: height are separate boxes, each with its own top: a walkway between
#: raised edges keeps its own height instead of the edges'.
TOP_TOLERANCE = 0.15
#: A group of columns smaller than this share of a box's does not keep its
#: own top (:func:`_split_by_top`).
SMALL_GROUP = 0.25
#: Two touching boxes are one when the box around both adds no more than
#: this share of the model's bounding volume (:func:`_merge_boxes`).
MERGE_SHARE = 0.01
#: A merge may raise a top no more than this (half the player's step,
#: engine.player) where that top is :data:`WALKABLE` across each way.
MAX_RAISE = 9.0
WALKABLE = 16.0
#: The player's step (engine.player): a walkable surface buried deeper
#: than this is one the player could no longer reach.
STEP_HEIGHT = 18.0
#: A simplified mesh burying more than this share of the model's walkable
#: surface is not used by default (SimpleMesh.usable).
BURY_LIMIT = 0.02
#: How finely the walkable surface is sampled for that test.
SURFACE_SPACING = 4.0
#: The most subdivisions of one triangle's edge when sampling it.
MAX_SPLITS = 96

# The twelve triangles of a box with corners numbered by bits (x, y, z),
# wound so each faces outward.
_BOX_TRIS = np.array([
    (0, 2, 3), (0, 3, 1),        # -x
    (4, 5, 7), (4, 7, 6),        # +x
    (0, 1, 5), (0, 5, 4),        # -y
    (2, 6, 7), (2, 7, 3),        # +y
    (0, 4, 6), (0, 6, 2),        # -z
    (1, 3, 7), (1, 7, 5),        # +z
], dtype=np.int64)


#: Whether a newly placed model collides as its simplified mesh
#: (``collision_shape`` 'simple') rather than its own triangles: settings.ini
#: ``[Settings] simplified_collision`` (on unless set False), applied by the
#: editor at start (:func:`set_default`). Maps keep what they saved.
SIMPLIFIED_BY_DEFAULT = True


def set_default(enabled):
    global SIMPLIFIED_BY_DEFAULT
    SIMPLIFIED_BY_DEFAULT = bool(enabled)


def default_shape():
    """The collision shape a newly placed model starts with."""
    return 'simple' if SIMPLIFIED_BY_DEFAULT else 'mesh'


class SimpleMesh:
    """A simplified collision mesh: ``vertices`` (n, 3) float64 and
    ``triangles`` (m, 3) int64, in the model's own space, ``boxes``, how
    many boxes it was made of (0 for a mesh read from a file), and the
    ``pieces`` (convex point sets) it is made of."""

    __slots__ = ('vertices', 'triangles', 'boxes', 'pieces', 'buried')

    def __init__(self, vertices, triangles, boxes=0, pieces=None):
        self.vertices = np.asarray(vertices, dtype=np.float64).reshape(-1, 3)
        self.triangles = np.asarray(triangles, dtype=np.int64).reshape(-1, 3)
        self.boxes = int(boxes)
        #: The convex pieces it is made of, each an (k, 3) array of corner
        #: points: what the editor turns into brushes to edit.
        self.pieces = list(pieces or [])
        #: The share of the model's walkable surface it buries deeper than
        #: the player can step (:func:`buried_share`); 0 when not measured.
        self.buried = 0.0

    @property
    def usable(self):
        """Whether it may stand in for the model by default: it buries no
        more than :data:`BURY_LIMIT` of the model's walkable surface (a
        staircase made of boxes would bury its treads)."""
        return self.buried <= BURY_LIMIT

    def __iter__(self):
        # (vertices, triangles), as LogicCollision._model_file_mesh gives.
        return iter((self.vertices, self.triangles))

    def __len__(self):
        return 2

    def __getitem__(self, index):
        return (self.vertices, self.triangles)[index]

    def edges(self):
        """Its distinct edges as (k, 2) vertex index pairs."""
        tris = self.triangles
        if not len(tris):
            return np.zeros((0, 2), dtype=np.int64)
        pairs = np.concatenate([tris[:, [0, 1]], tris[:, [1, 2]], tris[:, [2, 0]]])
        pairs.sort(axis=1)
        return np.unique(pairs, axis=0)


    def feature_edges(self, crease=0.999):
        """The edges a preview draws: those between triangles that are not
        in one plane, and open edges -- a box's twelve, not the diagonals
        that split its faces."""
        tris = self.triangles
        if not len(tris):
            return np.zeros((0, 2), dtype=np.int64)
        corners = self.vertices[tris]
        normals = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
        length = np.linalg.norm(normals, axis=1)
        normals = normals / np.where(length > 1e-12, length, 1.0)[:, None]
        pairs = np.concatenate([tris[:, [0, 1]], tris[:, [1, 2]], tris[:, [2, 0]]])
        owner = np.tile(np.arange(len(tris)), 3)
        pairs.sort(axis=1)
        order = np.lexsort((pairs[:, 1], pairs[:, 0]))
        pairs, owner = pairs[order], owner[order]
        keys, start, count = np.unique(pairs, axis=0, return_index=True, return_counts=True)
        keep = count != 2
        two = np.nonzero(count == 2)[0]
        a = normals[owner[start[two]]]
        b = normals[owner[start[two] + 1]]
        keep[two] = np.einsum('ij,ij->i', a, b) < crease
        return keys[keep]


def worth_it(model_triangles, simple_triangles):
    """Whether a simplified mesh of *simple_triangles* triangles is worth
    using instead of a model's *model_triangles*: it has to be fewer."""
    return 0 < int(simple_triangles) < int(model_triangles)


def simplify(vertices, triangles, resolution=RESOLUTION):
    """A :class:`SimpleMesh` for the model with *vertices* (n, 3) and
    *triangles* (m, 3) (indices into *vertices*), or None when there is no
    simpler shape (see the module notes)."""
    vertices = np.asarray(vertices, dtype=np.float64).reshape(-1, 3)
    triangles = np.asarray(triangles, dtype=np.int64).reshape(-1, 3)
    if not len(vertices) or not len(triangles):
        return None
    sound = ((triangles >= 0) & (triangles < len(vertices))).all(axis=1)
    triangles = triangles[sound]
    corners = vertices[triangles]
    corners = corners[np.isfinite(corners).all(axis=(1, 2))]
    if not len(corners):
        return None
    for cells in (resolution, FALLBACK_RESOLUTION):
        mesh = _simplify_at(corners, cells)
        if mesh is not None and mesh.boxes <= MAX_BOXES:
            break
    else:
        return None
    if not worth_it(len(triangles), len(mesh.triangles)):
        return None
    mesh.buried = buried_share(corners, mesh)
    return mesh


def buried_share(corners, mesh, depth=None):
    """The share of the model's walkable surface -- the up-facing parts of
    its triangles *corners* (m, 3, 3) with nothing of it above them -- that
    a piece of *mesh* covers by more than *depth* (the player's step,
    :data:`STEP_HEIGHT`)."""
    depth = STEP_HEIGHT if depth is None else float(depth)
    if not mesh.pieces:
        return 0.0
    normals = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    length = np.linalg.norm(normals, axis=1)
    up = normals[:, 1] / np.maximum(length, 1e-12) > 0.7
    if not up.any():
        return 0.0
    spacing = SURFACE_SPACING
    everything = _sample(corners, spacing)
    walk = _sample(corners[up], spacing)
    # The top of the model over each spot (a grid of SURFACE_SPACING):
    # an up-facing surface under something else is not walked on.
    def spots(points):
        return np.floor(points[:, [0, 2]] / spacing).astype(np.int64)
    keys, inverse = np.unique(np.concatenate([spots(everything), spots(walk)]),
                              axis=0, return_inverse=True)
    inverse = inverse.reshape(-1)
    tops = np.full(len(keys), -np.inf)
    np.maximum.at(tops, inverse[:len(everything)], everything[:, 1])
    walk = walk[walk[:, 1] >= tops[inverse[len(everything):]] - 1.0]
    if not len(walk):
        return 0.0
    lo = np.array([p.min(axis=0) for p in mesh.pieces])
    hi = np.array([p.max(axis=0) for p in mesh.pieces])
    deepest = np.zeros(len(walk))
    for b_lo, b_hi in zip(lo, hi):
        inside = ((walk[:, [0, 2]] > b_lo[[0, 2]] + 0.5).all(axis=1)
                  & (walk[:, [0, 2]] < b_hi[[0, 2]] - 0.5).all(axis=1)
                  & (walk[:, 1] >= b_lo[1] - 0.5) & (walk[:, 1] < b_hi[1] - 0.5))
        deepest = np.where(inside, np.maximum(deepest, b_hi[1] - walk[:, 1]), deepest)
    return float((deepest > depth).mean())


def _simplify_at(corners, resolution):
    lo = corners.reshape(-1, 3).min(axis=0)
    hi = corners.reshape(-1, 3).max(axis=0)
    extent = hi - lo
    longest = float(extent.max())
    if not math.isfinite(longest) or longest <= 1e-6:
        return None
    target = longest / float(resolution)
    counts = np.maximum(1, np.ceil(extent / target - 1e-9)).astype(np.int64)
    # Each axis cut evenly; a flat model's thin axis is one cell as thick
    # as the model (zero thickness: a token width, pulled back later).
    cell = np.where(extent > 1e-6, extent / counts, target)
    points = _sample(corners, float(cell.min()) / SAMPLES_PER_CELL)
    index = np.clip(np.floor((points - lo) / cell).astype(np.int64), 0, counts - 1)
    solid = np.zeros(tuple(counts), dtype=bool)
    solid[index[:, 0], index[:, 1], index[:, 2]] = True
    for axis in range(3):
        solid |= _close_flat(solid, axis, CLOSE_CELLS)
    solid = _fill_enclosed(solid)
    boxes = _greedy_boxes(solid)
    if not boxes:
        return None
    if len(boxes) > MAX_BOXES:
        return SimpleMesh(np.zeros((0, 3)), np.zeros((0, 3)), boxes=len(boxes))
    # The sampled points per cell, for pulling exposed faces back to them.
    flat = np.ravel_multi_index(index.T, counts)
    cell_lo = np.full((solid.size, 3), np.inf)
    cell_hi = np.full((solid.size, 3), -np.inf)
    np.minimum.at(cell_lo, flat, points)
    np.maximum.at(cell_hi, flat, points)
    cell_lo = cell_lo.reshape(tuple(counts) + (3,))
    cell_hi = cell_hi.reshape(tuple(counts) + (3,))
    tolerance = TOP_TOLERANCE * float(cell[1])
    boxes = [part for box in boxes
             for part in _split_by_top(box, solid, cell_hi, tolerance, cell)]
    if len(boxes) > MAX_BOXES:
        return SimpleMesh(np.zeros((0, 3)), np.zeros((0, 3)), boxes=len(boxes))
    shapes = [_fit_box(box, solid, lo, cell, cell_lo, cell_hi) for box in boxes]
    shapes = _merge_boxes(shapes, MERGE_SHARE * float(np.prod(np.maximum(extent, cell))))
    return _box_mesh(shapes)


def _sample(corners, spacing):
    """Points over every triangle of *corners* (m, 3, 3), no more than
    *spacing* apart along any edge (corners included)."""
    edges = np.stack([corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 1],
                      corners[:, 0] - corners[:, 2]], axis=1)
    longest = np.linalg.norm(edges, axis=2).max(axis=1)
    splits = np.clip(np.ceil(longest / max(spacing, 1e-9)), 1, MAX_SPLITS).astype(np.int64)
    out = [corners.reshape(-1, 3)]
    for k in np.unique(splits):
        if k <= 1:
            continue
        group = corners[splits == k]
        i, j = np.meshgrid(np.arange(k + 1), np.arange(k + 1), indexing='ij')
        keep = (i + j) <= k
        a = i[keep] / float(k)
        b = j[keep] / float(k)
        weights = np.stack([1.0 - a - b, a, b], axis=1)           # (p, 3)
        out.append(np.einsum('pc,tcd->tpd', weights, group).reshape(-1, 3))
    return np.concatenate(out)


def _shift_or(grid, axis, r):
    """*grid* dilated by *r* cells either way along *axis*."""
    if r <= 0:
        return grid
    n = grid.shape[axis]
    pad = [(0, 0)] * 3
    pad[axis] = (r, r)
    padded = np.pad(grid, pad)
    out = np.zeros_like(grid)
    for s in range(2 * r + 1):
        sl = [slice(None)] * 3
        sl[axis] = slice(s, s + n)
        out |= padded[tuple(sl)]
    return out


def _shift_and(grid, axis, r):
    """*grid* eroded by *r* cells either way along *axis* (outside the grid
    counts as empty)."""
    if r <= 0:
        return grid
    n = grid.shape[axis]
    pad = [(0, 0)] * 3
    pad[axis] = (r, r)
    padded = np.pad(grid, pad)
    out = np.ones_like(grid)
    for s in range(2 * r + 1):
        sl = [slice(None)] * 3
        sl[axis] = slice(s, s + n)
        out &= padded[tuple(sl)]
    return out


def _close_flat(solid, normal_axis, r):
    """A closing of every slice of *solid* across *normal_axis* by a square
    *r* cells each way: holes the square cannot fit in are filled."""
    a, b = [k for k in range(3) if k != normal_axis]
    pad = [(r, r)] * 3
    pad[normal_axis] = (0, 0)
    grid = np.pad(solid, pad)
    grown = _shift_or(_shift_or(grid, a, r), b, r)
    closed = _shift_and(_shift_and(grown, a, r), b, r)
    sl = [slice(r, -r)] * 3
    sl[normal_axis] = slice(None)
    return closed[tuple(sl)]


def _fill_enclosed(solid):
    """*solid* with every empty cell the outside cannot reach made solid."""
    grid = np.pad(solid, 1)
    outside = np.zeros_like(grid)
    outside[0, :, :] = outside[-1, :, :] = True
    outside[:, 0, :] = outside[:, -1, :] = True
    outside[:, :, 0] = outside[:, :, -1] = True
    outside &= ~grid
    while True:
        grown = outside.copy()
        grown[1:] |= outside[:-1]
        grown[:-1] |= outside[1:]
        grown[:, 1:] |= outside[:, :-1]
        grown[:, :-1] |= outside[:, 1:]
        grown[:, :, 1:] |= outside[:, :, :-1]
        grown[:, :, :-1] |= outside[:, :, 1:]
        grown &= ~grid
        if (grown == outside).all():
            break
        outside = grown
    return ~outside[1:-1, 1:-1, 1:-1]


def _greedy_boxes(solid):
    """Boxes ``(lo, hi)`` of cell indices (hi exclusive) covering *solid*,
    each grown as far as it goes along x, then z, then y."""
    left = solid.copy()
    nx, ny, nz = solid.shape
    boxes = []
    for y in range(ny):
        for z in range(nz):
            for x in range(nx):
                if not left[x, y, z]:
                    continue
                x1 = x + 1
                while x1 < nx and left[x1, y, z]:
                    x1 += 1
                z1 = z + 1
                while z1 < nz and left[x:x1, y, z1].all():
                    z1 += 1
                y1 = y + 1
                while y1 < ny and left[x:x1, y1, z:z1].all():
                    y1 += 1
                left[x:x1, y:y1, z:z1] = False
                boxes.append(((x, y, z), (x1, y1, z1)))
    return boxes


def _split_by_top(box, solid, cell_hi, tolerance, cell):
    """*box* split into parts whose columns (x, z) share a top, so each
    part's top can be pulled back to its own surface (:func:`_fit_box`): a
    walkway between raised edges keeps its own height.

    Columns are grouped by the height of their sampled surface, heights
    within *tolerance* of the next chaining into one group. A group under
    :data:`SMALL_GROUP` of the columns joins the nearest group above it (a
    crude shape has no small dips). Columns covered by a solid cell above
    are parts of their own, their tops where that solid begins; columns
    with nothing sampled go with the group nearest them."""
    (x0, y0, z0), (x1, y1, z1) = box
    ny = solid.shape[1]
    tops = cell_hi[x0:x1, y0:y1, z0:z1, 1].max(axis=1)          # (dx, dz)
    if y1 < ny:
        covered = solid[x0:x1, y1, z0:z1]
    else:
        covered = np.zeros(tops.shape, dtype=bool)
    known = np.isfinite(tops) & ~covered
    if not known.any():
        return [box]
    heights = np.unique(tops[known])
    # Chain the sorted heights into groups.
    group_of = np.zeros(len(heights), dtype=np.int64)
    for k in range(1, len(heights)):
        group_of[k] = group_of[k - 1] + (heights[k] - heights[k - 1] > tolerance)
    if group_of[-1] == 0 and not covered.any():
        return [box]
    ids = np.full(tops.shape, -1, dtype=np.int64)
    ids[known] = group_of[np.searchsorted(heights, tops[known])]
    # Small groups join the nearest group above them.
    total = float(known.sum())
    while True:
        present = np.unique(ids[ids >= 0])
        if len(present) <= 1:
            break
        sizes = {g: int((ids == g).sum()) for g in present}
        peak = {g: float(tops[ids == g].max()) for g in present}
        def walkable(g):
            xs, zs = np.nonzero(ids == g)
            return ((xs.max() - xs.min() + 1) * cell[0] >= WALKABLE
                    and (zs.max() - zs.min() + 1) * cell[2] >= WALKABLE)

        small = []
        for g in present:
            if sizes[g] >= SMALL_GROUP * total:
                continue
            higher = [h for h in present if peak[h] > peak[g]]
            if not higher:
                continue
            above = min(higher, key=lambda h: peak[h])
            # A tread of a staircase stays a step the player can climb.
            if peak[above] - peak[g] > MAX_RAISE and walkable(g):
                continue
            small.append((g, above))
        if not small:
            break
        g, above = min(small, key=lambda pair: sizes[pair[0]])
        ids[ids == g] = above
    if len(np.unique(ids[ids >= 0])) <= 1 and not covered.any():
        return [box]
    # Covered columns are a part of their own (their top stays where the
    # solid above begins); the rest take a neighbour's group.
    cover_id = int(ids.max()) + 1
    ids[covered] = cover_id
    while (ids < 0).any():
        grown = ids.copy()
        for axis in (0, 1):
            for step in (1, -1):
                shifted = np.roll(ids, step, axis=axis)
                edge = [slice(None), slice(None)]
                edge[axis] = 0 if step == 1 else -1
                shifted[tuple(edge)] = -1
                take = (grown < 0) & (shifted >= 0)
                grown[take] = shifted[take]
        if (grown == ids).all():
            grown[grown < 0] = int(ids.max())
        ids = grown
    left = np.ones(ids.shape, dtype=bool)
    dx, dz = ids.shape
    parts = []
    for z in range(dz):
        for x in range(dx):
            if not left[x, z]:
                continue
            seed = ids[x, z]
            xe = x + 1
            while xe < dx and left[xe, z] and ids[xe, z] == seed:
                xe += 1
            ze = z + 1
            while ze < dz and (left[x:xe, ze] & (ids[x:xe, ze] == seed)).all():
                ze += 1
            left[x:xe, z:ze] = False
            parts.append(((x0 + x, y0, z0 + z), (x0 + xe, y1, z0 + ze)))
    return parts


def _fit_box(box, solid, lo, cell, cell_lo, cell_hi):
    """A box's world corners: its cells' bounds, each face with no solid
    cell beside it pulled back to the sampled surface inside the box."""
    (x0, y0, z0), (x1, y1, z1) = box
    b_lo = lo + np.array([x0, y0, z0]) * cell
    b_hi = lo + np.array([x1, y1, z1]) * cell
    region = (slice(x0, x1), slice(y0, y1), slice(z0, z1))
    s_lo = cell_lo[region].reshape(-1, 3).min(axis=0)
    s_hi = cell_hi[region].reshape(-1, 3).max(axis=0)
    starts, ends = (x0, y0, z0), (x1, y1, z1)
    shape = solid.shape
    for axis in range(3):
        for side in (0, 1):
            k = starts[axis] - 1 if side == 0 else ends[axis]
            exposed = True
            if 0 <= k < shape[axis]:
                beside = list(region)
                beside[axis] = slice(k, k + 1)
                exposed = not solid[tuple(beside)].any()
            if not exposed:
                continue
            if side == 0 and math.isfinite(s_lo[axis]):
                b_lo[axis] = max(b_lo[axis], s_lo[axis])
            elif side == 1 and math.isfinite(s_hi[axis]):
                b_hi[axis] = min(b_hi[axis], s_hi[axis])
    # A flat surface gives a box with no thickness: keep a sliver, so its
    # faces are still triangles with a normal.
    thin = b_hi - b_lo < 1e-3
    b_hi = np.where(thin, b_lo + 1e-3, b_hi)
    return b_lo, b_hi


def _merge_boxes(shapes, budget):
    """*shapes* (``(lo, hi)`` world boxes) with touching pairs merged into
    the box around both while that adds no more than *budget* volume, the
    cheapest merge first; boxes inside another dropped. Slivers left by
    small details (a railing's base fittings) become one crude piece."""
    boxes = [(np.asarray(a, dtype=np.float64), np.asarray(b, dtype=np.float64))
             for a, b in shapes]
    eps = 1e-3

    def volume(lo, hi):
        return float(np.prod(np.maximum(hi - lo, 0.0)))

    while len(boxes) > 1:
        best = None
        for i in range(len(boxes)):
            a_lo, a_hi = boxes[i]
            for j in range(i + 1, len(boxes)):
                b_lo, b_hi = boxes[j]
                if (a_lo > b_hi + eps).any() or (b_lo > a_hi + eps).any():
                    continue                      # not touching
                u_lo, u_hi = np.minimum(a_lo, b_lo), np.maximum(a_hi, b_hi)
                if _buries_floor(a_lo, a_hi, u_hi) or _buries_floor(b_lo, b_hi, u_hi):
                    continue
                overlap = volume(np.maximum(a_lo, b_lo), np.minimum(a_hi, b_hi))
                added = volume(u_lo, u_hi) - volume(a_lo, a_hi) - volume(b_lo, b_hi) + overlap
                if added <= budget and (best is None or added < best[0]):
                    best = (added, i, j, u_lo, u_hi)
        if best is None:
            break
        _added, i, j, u_lo, u_hi = best
        boxes = [b for k, b in enumerate(boxes) if k not in (i, j)] + [(u_lo, u_hi)]
    kept = []
    for k, (lo, hi) in enumerate(boxes):
        inside = any(m != k and (lo >= o_lo - 1e-6).all() and (hi <= o_hi + 1e-6).all()
                     and not (m > k and (o_lo >= lo - 1e-6).all() and (o_hi <= hi + 1e-6).all())
                     for m, (o_lo, o_hi) in enumerate(boxes))
        if not inside:
            kept.append((lo, hi))
    return kept


def _buries_floor(lo, hi, merged_hi):
    """Whether merging a box (*lo*, *hi*) into one reaching *merged_hi*
    raises a top someone could stand on -- :data:`WALKABLE` across each
    way -- by more than :data:`MAX_RAISE`: a staircase's treads stay steps
    the player can climb, a railing's narrow base fittings may merge."""
    across = hi[[0, 2]] - lo[[0, 2]]
    return bool(merged_hi[1] - hi[1] > MAX_RAISE and (across >= WALKABLE).all())


def _box_mesh(shapes):
    """One mesh of the boxes *shapes* (``(lo, hi)`` world corners), shared
    corners welded."""
    corners = []
    tris = []
    for b_lo, b_hi in shapes:
        base = len(corners)
        for bits in range(8):
            corners.append([b_hi[0] if bits & 4 else b_lo[0],
                            b_hi[1] if bits & 2 else b_lo[1],
                            b_hi[2] if bits & 1 else b_lo[2]])
        tris.append(_BOX_TRIS + base)
    corners = np.asarray(corners, dtype=np.float64)
    tris = np.concatenate(tris)
    keys = np.round(corners, 4)
    unique, inverse = np.unique(keys, axis=0, return_inverse=True)
    inverse = inverse.reshape(-1)
    welded = np.zeros((len(unique), 3))
    welded[inverse] = corners
    pieces = [corners[k * 8:(k + 1) * 8].copy() for k in range(len(shapes))]
    return SimpleMesh(welded, inverse[tris], boxes=len(shapes), pieces=pieces)
