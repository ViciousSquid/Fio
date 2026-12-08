"""Curves: quadratic Bezier patches, the way Quake III and Doom 3 make them.

A curve is a brush dict carrying a ``patch`` block. The block is the curve's
authored data and the only thing an edit changes::

    brush['patch'] = {
        'width': 9,                 # control points per row (odd, >= 3)
        'height': 3,                # rows (odd, >= 3)
        'points': [[x, y, z], ...], # width * height, row-major, in the
                                    # brush's own frame (relative to pos)
        'subdivisions': [8, 8],     # per 3x3 section, horizontal / vertical
        'solid': True,              # Collision on or off
        'inverted': False,          # the other side is the visible one
        'preset': 'cylinder',       # what made it (informational)
    }

As in ``tr_curve.c``, an odd grid is a row of 3x3 quadratic sections sharing
their edge rows and columns, so adding a section adds two rows or columns and
the surface stays continuous. Each section is evaluated as

    S(u, v) = sum_i sum_j B(i,2)(u) B(j,2)(v) P(i,j)

with a fixed number of subdivisions per section, like Doom 3's
``idSurface_Patch::SubdivideExplicit``; there is no adaptive LOD.

Everything else about a curve is derived and rebuilt by :func:`commit`:

* the brush's plane set: the box of its control points. A Bezier surface
  lies inside its control points' hull, so the box always holds it; it
  gives the curve its bounds (``pos``/``size``, the RenderTable row, Big
  World's cell index, culling, the picking broad phase) for six planes'
  work on every control-point edit (no hull is solved). The box is never a
  collision shape: a curve's own brush is not part of the solid world;
* with Collision on, a rough triangle mesh of the surface
  (:func:`collision_triangles`) collides, filed like a Prop's Mesh
  collision (``LogicCollision.build_curve_collision_brushes``): an arch's
  opening stays open;
* every plane carries the curve's one material, so Fio's texture tools apply
  to a curve as they do to a brush;
* the render mesh (:func:`tessellate`), built by the renderers' shared
  geometry path from the patch, never from the planes. As in Quake III a
  curve is one-sided: it shows the side its normals face (``du x dv``), and
  Invert (Ctrl+I, GtkRadiant's ``Patch_ToggleInverted``) shows the other.
  Curves that touch along a whole edge stay separate patches but meet
  without a crack or a shading seam: the render table gives each a seam
  (``engine.patch_seams``) that :func:`tessellate` honours.

A curve is only a surface: never a trigger, mover, door, prop_physics,
gravity or light volume, and it has no shader (``engine.brush_kinds``). It may
have a colour or tint, like any brush.

NumPy only (no Qt, no OpenGL): headless-testable and safe on any thread.
"""

from __future__ import annotations

import math
import functools
import uuid

import numpy as np

from engine import brush_geometry

#: The authored block's key on a brush dict.
KEY = 'patch'

#: Subdivisions per section in each direction, unless the curve says.
DEFAULT_SUBDIVISIONS = 8
MIN_SUBDIVISIONS = 1
MAX_SUBDIVISIONS = 32

#: The smallest grid, and the largest (Quake III's MAX_PATCH_SIZE).
MIN_POINTS = 3
MAX_POINTS = 31

#: A frozen patch's seam with the curves it touches (:func:`frozen`): the
#: subdivisions it is tessellated at and the shared normals of its edge
#: vertices (``engine.patch_seams``). Runtime only, never authored or saved.
SEAM_KEY = '_seam'

#: The material a new curve takes.
DEFAULT_TEXTURE = 'default.png'

#: A flat curve's box would have no volume: it is given this thickness.
_FLAT_THICKNESS = 2.0


# --------------------------------------------------------------------------
# The authored block
# --------------------------------------------------------------------------

def is_curve(brush):
    """Whether *brush* is a curve (carries a patch block)."""
    return isinstance(brush, dict) and isinstance(brush.get(KEY), dict)


def collides(brush):
    """Whether a curve's Collision is on. True for anything that is not a
    curve (this module has no say over brushes)."""
    if not is_curve(brush):
        return True
    return bool(brush[KEY].get('solid', False))


def is_nonsolid_curve(brush):
    """A curve whose Collision is off: no collision consumer may treat it as
    part of the solid world."""
    return is_curve(brush) and not bool(brush[KEY].get('solid', False))


def grid(patch):
    """The control points as a ``(height, width, 3)`` float64 array."""
    w, h = int(patch['width']), int(patch['height'])
    return np.asarray(patch['points'], dtype=np.float64).reshape(h, w, 3)


def frozen(patch, seam=None):
    """A hashable, exact copy of a patch block, for a cache key (the render
    record's): its points as their float64 bytes -- one copy, not a tuple
    for every number. :func:`thawed` gives a block :func:`tessellate` reads.

    *seam* is the curve's seam with the curves it touches
    (:func:`engine.patch_seams.find_seams`), when it has one: it is carried
    as :data:`SEAM_KEY` -- never an authored key, so it is never saved -- and
    :func:`tessellate` honours it. Without one the copy is what it was."""
    out = []
    for key, value in sorted(patch.items()):
        if key == SEAM_KEY:
            continue
        if key == 'points':
            value = ('f8', np.asarray(value, dtype=np.float64).tobytes())
        elif isinstance(value, list):
            value = tuple(value)
        out.append((key, value))
    if seam is not None:
        out.append((SEAM_KEY, seam))
    return tuple(out)


def thawed(frozen_patch):
    """A patch block from :func:`frozen` (its points an array)."""
    patch = dict(frozen_patch)
    points = patch.get('points')
    if isinstance(points, tuple) and len(points) == 2 and points[0] == 'f8':
        patch['points'] = np.frombuffer(points[1], dtype=np.float64).reshape(-1, 3)
    return patch


def subdivisions(patch):
    """``(horizontal, vertical)`` subdivisions per section."""
    sub = patch.get('subdivisions') or (DEFAULT_SUBDIVISIONS, DEFAULT_SUBDIVISIONS)
    return (_clamp_sub(sub[0]), _clamp_sub(sub[1]))


def _clamp_sub(value):
    try:
        value = int(value)
    except (TypeError, ValueError):
        value = DEFAULT_SUBDIVISIONS
    return max(MIN_SUBDIVISIONS, min(MAX_SUBDIVISIONS, value))


def _valid_size(n):
    return MIN_POINTS <= n <= MAX_POINTS and n % 2 == 1


def make_patch(points, preset='', solid=False, subdivisions=None, inverted=False,
               cap_texture=False):
    """A patch block from a ``(height, width, 3)`` grid of points.
    *cap_texture* maps the texture flat across the surface (Radiant's Cap
    texturing, for caps and other flat pieces) instead of along it."""
    pts = np.asarray(points, dtype=np.float64)
    h, w = pts.shape[:2]
    if not (_valid_size(w) and _valid_size(h)):
        raise ValueError(f"a patch grid is odd and {MIN_POINTS}..{MAX_POINTS} "
                         f"points each way, not {w} x {h}")
    sub = subdivisions or (DEFAULT_SUBDIVISIONS, DEFAULT_SUBDIVISIONS)
    return {'width': int(w), 'height': int(h),
            'points': [[float(c) for c in p] for p in pts.reshape(-1, 3)],
            'subdivisions': [_clamp_sub(sub[0]), _clamp_sub(sub[1])],
            'solid': bool(solid), 'inverted': bool(inverted), 'preset': str(preset),
            'cap_texture': bool(cap_texture)}


def sanitise_patch(patch):
    """A well-formed copy of *patch*, or None if it cannot be one (wrong
    sizes, a point count that does not match, non-finite numbers)."""
    if not isinstance(patch, dict):
        return None
    try:
        w, h = int(patch.get('width', 0)), int(patch.get('height', 0))
        pts = np.asarray(patch.get('points'), dtype=np.float64)
    except (TypeError, ValueError):
        return None
    if not (_valid_size(w) and _valid_size(h)):
        return None
    if pts.shape != (w * h, 3) or not np.all(np.isfinite(pts)):
        return None
    return make_patch(pts.reshape(h, w, 3), preset=patch.get('preset', ''),
                      solid=patch.get('solid', False),
                      subdivisions=patch.get('subdivisions'),
                      inverted=patch.get('inverted', False),
                      cap_texture=patch.get('cap_texture', False))


# --------------------------------------------------------------------------
# Evaluation
# --------------------------------------------------------------------------

def _basis(t):
    """Quadratic Bernstein weights and their derivatives at *t* (arrays)."""
    t = np.asarray(t, dtype=np.float64)
    s = 1.0 - t
    b = np.stack([s * s, 2.0 * s * t, t * t], axis=-1)
    db = np.stack([-2.0 * s, 2.0 * (s - t), 2.0 * t], axis=-1)
    return b, db


def evaluate(points3x3, u, v):
    """``S(u, v)`` of one 3x3 section (``points3x3[row][col]``; u runs along
    a row, v down the rows)."""
    p = np.asarray(points3x3, dtype=np.float64).reshape(3, 3, 3)
    bu, _ = _basis(u)
    bv, _ = _basis(v)
    return np.einsum('j,i,jik->k', bv, bu, p)


def _section_params(sections, sub):
    """Global parameters along one direction: ``(section, t)`` per sample,
    shared edges emitted once -- ``sections * sub + 1`` samples."""
    sec = np.repeat(np.arange(sections), sub)
    t = np.tile(np.arange(sub) / sub, sections)
    sec = np.append(sec, sections - 1)
    t = np.append(t, 1.0)
    return sec, t


def _surface(points, su, sv, nudge=False):
    """Positions and the two partial derivatives on the tessellation grid:
    each ``(rows, cols, 3)``. *nudge* moves every parameter a hair inward,
    for derivatives where the exact one vanishes (a dome's pole)."""
    h, w = points.shape[:2]
    cu, tu = _section_params((w - 1) // 2, su)
    cv, tv = _section_params((h - 1) // 2, sv)
    if nudge:
        tu = np.clip(tu, 1e-3, 1.0 - 1e-3)
        tv = np.clip(tv, 1e-3, 1.0 - 1e-3)
    return surface_at(points, cu, tu, cv, tv)


def _basis_matrix(sections, t, count):
    """The ``(samples, count)`` matrices taking a line of *count* control
    points to the samples at sections *sections*, parameters *t*: the
    positions' and the derivatives'. Three weights a row."""
    b, db = _basis(t)
    m = np.zeros((len(t), count))
    dm = np.zeros((len(t), count))
    rows = np.arange(len(t))[:, None]
    cols = 2 * np.asarray(sections)[:, None] + np.arange(3)[None, :]
    m[rows, cols] = b
    dm[rows, cols] = db
    return m, dm


def surface_at(points, cu, tu, cv, tv):
    """Positions and partial derivatives at the parameters given per
    column (section *cu*, *tu*) and per row (*cv*, *tv*): ``(rows, cols, 3)``
    each.

    Separable: every control row is evaluated along u first, then those
    along v -- two small matrix products instead of a 3x3 block of control
    points gathered for every sample (a 31x31 grid at 32 subdivisions is
    ~25x faster)."""
    points = np.asarray(points, dtype=np.float64)
    h, w = points.shape[:2]
    mu, dmu = _basis_matrix(cu, tu, w)       # (cols, w)
    mv, dmv = _basis_matrix(cv, tv, h)       # (rows, h)
    flat = points.transpose(0, 2, 1)         # (h, 3, w)
    along = flat @ mu.T                      # (h, 3, cols)
    d_along = flat @ dmu.T
    pos = np.tensordot(mv, along, axes=(1, 0)).transpose(0, 2, 1)
    du = np.tensordot(mv, d_along, axes=(1, 0)).transpose(0, 2, 1)
    dv = np.tensordot(dmv, along, axes=(1, 0)).transpose(0, 2, 1)
    return pos, du, dv


def surface_points(patch, su=None, sv=None):
    """The tessellated surface's positions, ``(rows, cols, 3)``."""
    dsu, dsv = subdivisions(patch)
    pos, _du, _dv = _surface(grid(patch), su or dsu, sv or dsv)
    return pos


def _length(v):
    """Lengths along the last axis (no temporaries beyond the result)."""
    return np.sqrt(np.einsum('...k,...k->...', v, v))


def _cross(a, b):
    out = np.empty_like(a)
    out[..., 0] = a[..., 1] * b[..., 2] - a[..., 2] * b[..., 1]
    out[..., 1] = a[..., 2] * b[..., 0] - a[..., 0] * b[..., 2]
    out[..., 2] = a[..., 0] * b[..., 1] - a[..., 1] * b[..., 0]
    return out


def _normals(points, pos, du, dv, su, sv):
    n = _cross(du, dv)
    length = _length(n)
    # The surface lies in its control points' box (convex hull property).
    flat = points.reshape(-1, 3)
    scale = float(np.max(flat.max(axis=0) - flat.min(axis=0))) or 1.0
    bad = length < 1e-9 * scale * scale
    if bad.any():
        # A degenerate edge (a dome's pole, a cone's tip): the derivative
        # there is zero, so take it a hair inside the section instead.
        _p, du2, dv2 = _surface(points, su, sv, nudge=True)
        n2 = _cross(du2, dv2)
        n[bad] = n2[bad]
        length = _length(n)
    length[length < 1e-12] = 1.0
    return n / length[..., None]


class PatchMesh:
    """One curve's tessellation: indexed triangles in the patch's frame.

    ``positions`` / ``normals`` ``(N, 3)``, ``uvs`` ``(N, 2)`` (0..1 over the
    whole surface, continuous across sections), ``indices`` ``(M, 3)``
    counter-clockwise about ``normals`` (the visible side: ``du x dv``, or
    its opposite when the patch is inverted); ``rows`` x ``cols`` vertices, and
    ``extent`` the surface's mean length along u and v in world units (what
    a Natural texture scale is measured over).
    """
    __slots__ = ('positions', 'normals', 'uvs', 'indices', 'rows', 'cols',
                 'extent')


@functools.lru_cache(maxsize=64)
def _grid_triangles(rows, cols, inverted):
    """The triangles of a *rows* x *cols* vertex grid (shared, read-only):
    (i,j) (i+1,j) (i,j+1), counter-clockwise about du x dv, or the other way
    round when *inverted*."""
    r, c = np.meshgrid(np.arange(rows - 1), np.arange(cols - 1), indexing='ij')
    a = (r * cols + c).ravel()
    b, d, e = a + 1, a + cols, a + cols + 1
    tris = np.concatenate([np.stack([a, b, d], 1), np.stack([b, e, d], 1)])
    if inverted:
        tris = tris[:, ::-1]
    tris = np.ascontiguousarray(tris, dtype=np.int32)
    tris.setflags(write=False)
    return tris


def seam_overrides(seam):
    """``(sub_override, edge_normals)`` from a seam value (:data:`SEAM_KEY`):
    ``(su, sv)`` and ``(indices (k,), normals (k, 3))`` or None."""
    if not seam:
        return None, None
    su, sv, idx, nrm = seam
    edge = None
    if idx:
        edge = (np.frombuffer(idx, dtype=np.int64),
                np.frombuffer(nrm, dtype=np.float64).reshape(-1, 3))
    return (int(su), int(sv)), edge


def tessellate(patch, sub_override=None, edge_normals=None):
    """The :class:`PatchMesh` of a patch block, at its own subdivisions.

    Where the curve touches others (``engine.patch_seams``) its seam --
    *sub_override* ``(su, sv)`` and *edge_normals* ``(indices, normals)``,
    or the block's :data:`SEAM_KEY` when neither is given -- tessellates it
    at the subdivisions its neighbours share along each edge and gives those
    edge vertices (row-major indices) the normals both sides agree on (the
    visible side's). With neither, the mesh is exactly the lone curve's."""
    if sub_override is None and edge_normals is None:
        sub_override, edge_normals = seam_overrides(patch.get(SEAM_KEY))
    points = grid(patch)
    su, sv = sub_override if sub_override is not None else subdivisions(patch)
    pos, du, dv = _surface(points, su, sv)
    normals = _normals(points, pos, du, dv, su, sv)
    rows, cols = pos.shape[:2]

    # Texture coordinates by distance along the surface, averaged over the
    # other direction so the mapping is a regular grid: continuous across
    # sections, no shear, one texel per world unit at Natural scale.
    lu = _length(np.diff(pos, axis=1)).mean(axis=0)
    lv = _length(np.diff(pos, axis=0)).mean(axis=1)
    u = np.concatenate([[0.0], np.cumsum(lu)])
    v = np.concatenate([[0.0], np.cumsum(lv)])
    eu, ev = max(float(u[-1]), 1e-6), max(float(v[-1]), 1e-6)
    uvs = np.empty((rows, cols, 2))
    if patch.get('cap_texture'):
        # Projected flat along the surface's main axis (Radiant's
        # Patch_CapTexture): a cap's texture lies as on a brush face.
        flat = pos.reshape(-1, 3)
        axis = int(np.argmax(np.abs(normals.reshape(-1, 3).sum(axis=0))))
        a, b = [(1, 2), (0, 2), (0, 1)][axis]
        lo = flat.min(axis=0)
        span = np.maximum(flat.max(axis=0) - lo, 1e-6)
        eu, ev = float(span[a]), float(span[b])
        uvs[..., 0] = (pos[..., a] - lo[a]) / eu
        uvs[..., 1] = (pos[..., b] - lo[b]) / ev
    else:
        uvs[..., 0] = (u / eu)[None, :]
        uvs[..., 1] = (v / ev)[:, None]

    tris = _grid_triangles(rows, cols, bool(patch.get('inverted')))
    if patch.get('inverted'):
        normals = -normals
    if edge_normals is not None and len(edge_normals[0]):
        normals = normals.reshape(-1, 3).copy()
        normals[np.asarray(edge_normals[0], dtype=np.intp)] = edge_normals[1]

    mesh = PatchMesh()
    mesh.positions = pos.reshape(-1, 3)
    mesh.normals = normals.reshape(-1, 3)
    mesh.uvs = uvs.reshape(-1, 2)
    mesh.indices = tris
    mesh.rows, mesh.cols = rows, cols
    mesh.extent = (eu, ev)
    return mesh


#: The most wire lines a section shows each way in the 2D views.
WIRE_SUBDIVISIONS = 4


def wire_grid(brush):
    """The world points a 2D view draws a curve's wire through:
    ``(rows, cols, 3)``, the surface at the curve's own subdivisions or
    :data:`WIRE_SUBDIVISIONS` a section, if fewer -- every row and column of
    it is a line of the wire, as Radiant draws a patch in its 2D views."""
    patch = brush[KEY]
    su, sv = subdivisions(patch)
    pos, _du, _dv = _surface(grid(patch), min(su, WIRE_SUBDIVISIONS),
                             min(sv, WIRE_SUBDIVISIONS))
    return pos + np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)


#: Subdivisions a section's collision mesh has each way (fewer when the
#: curve itself is drawn coarser): a rough mesh, close to the surface -- a
#: quarter-circle section strays under 1% of its radius -- at a sixteenth
#: of the triangles of a curve drawn at 16.
COLLISION_SUBDIVISIONS = 4


def _straight(points, axis, eps=1e-6):
    """True when the control grid is straight along *axis* (0: down the
    rows, 1: along the columns): each section's middle row or column lies
    halfway between its ends, so every section is a straight, evenly
    paced line that way."""
    pts = np.moveaxis(np.asarray(points, dtype=np.float64), axis, 0)
    middle = pts[1:-1:2]
    halfway = (pts[0:-2:2] + pts[2::2]) * 0.5
    return bool(np.all(np.abs(middle - halfway) <= eps * max(1.0, float(np.abs(pts).max()))))


def collision_triangles(brush):
    """A solid curve's rough collision mesh, in the world: ``(verts (n, 3, 3),
    normals (n, 3))`` float64, the surface tessellated at
    :data:`COLLISION_SUBDIVISIONS` (or the curve's own subdivisions, if
    fewer), and one panel along a direction it runs straight. Facing does not matter (collision takes either side); triangles
    with no area (a dome's pole) are left out."""
    patch = brush[KEY]
    su, sv = subdivisions(patch)
    most = COLLISION_SUBDIVISIONS
    points = grid(patch)
    # A direction the surface runs straight along (every section's middle
    # control row halfway between its neighbours: a wall's height, a pipe's
    # length) needs one panel that way, however finely it curves the other.
    su = 1 if _straight(points, axis=1) else min(su, most)
    sv = 1 if _straight(points, axis=0) else min(sv, most)
    pos, _du, _dv = _surface(points, su, sv)
    pos = pos + np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
    rows, cols = pos.shape[:2]
    verts = pos.reshape(-1, 3)[_grid_triangles(rows, cols, False)]      # (n, 3, 3)
    normals = _cross(verts[:, 1] - verts[:, 0], verts[:, 2] - verts[:, 0])
    length = _length(normals)
    keep = length > 1e-9
    return verts[keep], normals[keep] / length[keep, None]


#: The one face a curve has, for the tools that address faces by key (the
#: Surface Inspector, Face mode, picking): its whole surface.
FACE_KEY = 'curve'

#: Where a curve's tessellation is kept between picks (a runtime key,
#: never saved: brush_geometry.GEO_RUNTIME_KEYS).
_MESH_CACHE = '_patch_mesh'


def cached_mesh(brush):
    """The curve's :class:`PatchMesh`, kept on the brush until its geometry
    changes (every :func:`commit` bumps the brush's geometry epoch)."""
    epoch = brush_geometry._brush_epoch(brush)
    cached = brush.get(_MESH_CACHE)
    if cached is not None and cached[0] == epoch:
        return cached[1]
    mesh = tessellate(brush[KEY])
    brush[_MESH_CACHE] = (epoch, mesh)
    return mesh


def ray_hit(brush, ray_o, ray_d, eps=1e-9):
    """Distance along a ray, given in the curve's own frame (relative to its
    ``pos``, as ``engine.brush_placement.ray_to_shape_parts`` gives it), to
    where it meets the surface, from either side; None if it misses. A
    curve is picked where it is drawn, not by its box: a click through an
    arch's opening does not select the arch."""
    mesh = cached_mesh(brush)
    tri = mesh.positions[mesh.indices]                   # (M, 3, 3)
    o = np.asarray(ray_o, dtype=np.float64)
    d = np.asarray(ray_d, dtype=np.float64)
    e1 = tri[:, 1] - tri[:, 0]
    e2 = tri[:, 2] - tri[:, 0]
    p = np.cross(d, e2)
    det = np.einsum('ij,ij->i', e1, p)
    ok = np.abs(det) > eps
    inv = np.zeros_like(det)
    inv[ok] = 1.0 / det[ok]
    s = o - tri[:, 0]
    u = np.einsum('ij,ij->i', s, p) * inv
    q = np.cross(s, e1)
    v = (q @ d) * inv
    t = np.einsum('ij,ij->i', e2, q) * inv
    hit = ok & (u >= 0.0) & (v >= 0.0) & (u + v <= 1.0) & (t >= 0.0)
    if not hit.any():
        return None
    return float(t[hit].min())


def cage_lines(patch):
    """The control cage as line segments, ``(K, 2, 3)``: every row and every
    column of control points joined in order."""
    p = grid(patch)
    rows = np.stack([p[:, :-1], p[:, 1:]], axis=2).reshape(-1, 2, 3)
    cols = np.stack([p[:-1, :], p[1:, :]], axis=2).reshape(-1, 2, 3)
    return np.concatenate([rows, cols])


# --------------------------------------------------------------------------
# Grid editing: sections are added and removed whole
# --------------------------------------------------------------------------

def _sections(points, axis):
    return (points.shape[axis] - 1) // 2


def _insert(points, axis, section):
    """Two new rows/columns along *axis*: section *section* is split in two
    with de Casteljau, so the surface is unchanged (GtkRadiant's Insert and
    Add (2) Rows/Columns, which split the section at the selection or the
    last one)."""
    p = np.moveaxis(points, axis, 0)
    k = 2 * int(section)
    p0, p1, p2 = p[k], p[k + 1], p[k + 2]
    q0 = (p0 + p1) * 0.5
    q2 = (p1 + p2) * 0.5
    mid = (q0 + q2) * 0.5
    out = np.concatenate([p[:k], np.stack([p0, q0, mid, q2, p2]), p[k + 3:]])
    return np.moveaxis(out, 0, axis)


def _remove(points, axis, section):
    """Merge section *section* with the one after it into one (Delete
    First/Last (2) Rows/Columns), keeping both outer ends: the merged
    section's control point is the one whose curve passes through the old
    joint at t = 0.5 (S(0.5) = (p0 + 2 c + p2) / 4)."""
    p = np.moveaxis(points, axis, 0)
    k = 2 * int(section)
    p0, mid, p2 = p[k], p[k + 2], p[k + 4]
    ctrl = 2.0 * mid - 0.5 * (p0 + p2)
    out = np.concatenate([p[:k], np.stack([p0, ctrl, p2]), p[k + 5:]])
    return np.moveaxis(out, 0, axis)


def resize_grid(patch, rows=0, cols=0, at=None):
    """A copy of *patch* with one section more (``+1``) or fewer (``-1``)
    along its rows and/or columns, or None if that would leave the grid
    outside ``3..31`` points. *at* is the section split (or merged with the
    next): None for the last one, ``0`` for the first. The surface is kept."""
    points = grid(patch)
    for axis, step in ((0, rows), (1, cols)):
        if not step:
            continue
        size = points.shape[axis] + 2 * step
        if not _valid_size(size):
            return None
        count = _sections(points, axis)
        if step > 0:
            section = count - 1 if at is None else min(max(int(at), 0), count - 1)
            points = _insert(points, axis, section)
        else:
            section = count - 2 if at is None else min(max(int(at), 0), count - 2)
            points = _remove(points, axis, section)
    out = dict(patch)
    out.update(make_patch(points, preset=patch.get('preset', ''),
                          solid=patch.get('solid', False),
                          subdivisions=patch.get('subdivisions'),
                          inverted=patch.get('inverted', False),
                          cap_texture=patch.get('cap_texture', False)))
    return out


# --------------------------------------------------------------------------
# Presets
# --------------------------------------------------------------------------

def _arc(radius, start, end, sections):
    """2D control points ``(2 * sections + 1, 2)`` approximating a circular
    arc with *sections* quadratic spans: each span's control point is where
    the tangents at its ends meet."""
    pts = []
    step = (end - start) / sections
    for k in range(sections):
        a0 = start + k * step
        am = a0 + step * 0.5
        if k == 0:
            pts.append((radius * math.cos(a0), radius * math.sin(a0)))
        rc = radius / math.cos(step * 0.5)
        pts.append((rc * math.cos(am), rc * math.sin(am)))
        a1 = a0 + step
        pts.append((radius * math.cos(a1), radius * math.sin(a1)))
    return np.asarray(pts, dtype=np.float64)


def _lerp_rows(a, b, n=3):
    """*n* rows evenly from row *a* to row *b*."""
    return np.stack([a + (b - a) * (k / (n - 1)) for k in range(n)])


def cylinder(radius=64.0, height=128.0):
    """An open tube about +Y, base at y = 0: four quarter sections around,
    one straight section up. Faces outward."""
    ring = _arc(radius, 0.0, -2.0 * math.pi, 4)       # clockwise from above
    base = np.column_stack([ring[:, 0], np.zeros(len(ring)), ring[:, 1]])
    top = base + (0.0, height, 0.0)
    return _lerp_rows(base, top)


def arch(width=128.0, height=128.0, depth=32.0):
    """The underside of a round arch, in the XY plane and *depth* deep along
    Z: two straight legs from the floor to the springing line and a half
    circle over the opening (four sections). Faces into the opening."""
    radius = width * 0.5
    spring = max(height - radius, 0.0)
    left_leg = np.array([[-radius, 0.0], [-radius, spring * 0.5], [-radius, spring]])
    curve = _arc(radius, math.pi, 0.0, 2) + (0.0, spring)
    right_leg = np.array([[radius, spring], [radius, spring * 0.5], [radius, 0.0]])
    profile = np.concatenate([left_leg, curve[1:], right_leg[1:]])
    front = np.column_stack([profile, np.full(len(profile), depth * 0.5)])
    back = front.copy()
    back[:, 2] = -depth * 0.5
    # Rows from back to front: du x dv then points into the opening.
    return _lerp_rows(back, front)


def curved_wall(radius=128.0, height=128.0, angle=90.0):
    """A wall bent through *angle* degrees about +Y, *radius* from its
    centre, base at y = 0: two sections along. Faces outward."""
    ring = _arc(radius, 0.0, -math.radians(angle), 2)
    ring -= ring.mean(axis=0)
    base = np.column_stack([ring[:, 0], np.zeros(len(ring)), ring[:, 1]])
    return _lerp_rows(base, base + (0.0, height, 0.0))


def dome(radius=64.0):
    """A hemisphere over y = 0: four sections around, one from the rim to
    the pole (the pole row's points coincide). Faces outward."""
    ring = _arc(1.0, 0.0, -2.0 * math.pi, 4)
    profile = ((radius, 0.0), (radius, radius), (0.0, radius))  # r, y
    rows = [np.column_stack([ring[:, 0] * r, np.full(len(ring), y), ring[:, 1] * r])
            for r, y in profile]
    return np.stack(rows)


#: name -> (builder, Collision on by default). Every curve collides as a
#: rough mesh of its surface, so all are made solid.
PRESETS = {
    'cylinder': (cylinder, True),
    'arch': (arch, True),
    'curved_wall': (curved_wall, True),
    'dome': (dome, True),
}


def make_curve(preset, base, texture=DEFAULT_TEXTURE, subdivisions=None):
    """A new curve brush of *preset*, its base centred on *base* (the
    floor point Fio puts a new object at). Planes and bounds are derived."""
    build, solid = PRESETS[preset]
    points = build()
    lo = points.reshape(-1, 3).min(axis=0)
    hi = points.reshape(-1, 3).max(axis=0)
    centre = (lo + hi) * 0.5
    local = points - centre
    pos = [float(base[0]), float(base[1]) + float(centre[1] - lo[1]), float(base[2])]
    brush = {'id': new_id(), 'pos': pos, 'size': [float(v) for v in hi - lo],
             'operation': 'add',
             KEY: make_patch(local, preset=preset, solid=solid,
                             subdivisions=subdivisions)}
    if not commit(brush, texture=texture):
        raise ValueError(f"preset {preset!r} built no surface")
    return brush


def curve_from_brush(preset, brush, texture=None, subdivisions=None):
    """A new curve of *preset* filling *brush*'s bounds -- GtkRadiant's
    ``Patch_BrushToMesh``: draw a block, then turn it into a cylinder. The
    brush's texture (its first face's) carries over unless *texture* says."""
    from engine import brush_placement, brush_faces
    cx, cy, cz, hx, hy, hz = brush_placement.world_box(brush)
    if texture is None:
        textures = brush_faces.face_textures(brush)
        texture = textures[0] if textures else DEFAULT_TEXTURE
    curve = make_curve(preset, (cx, cy - hy, cz), texture=texture,
                       subdivisions=subdivisions)
    lo = (cx - hx, cy - hy, cz - hz)
    hi = (cx + hx, cy + hy, cz + hz)
    if not fit_to_bounds(curve, lo, hi):
        raise ValueError("that brush is too thin to hold a curve")
    return curve


# --------------------------------------------------------------------------
# The derived brush: bounds planes, material
# --------------------------------------------------------------------------

def material_texture(brush):
    """The curve's texture: the one its planes carry (the first textured
    plane, as a convex brush's dominant texture)."""
    geo = brush.get('geometry') or {}
    return brush_geometry._dominant_texture(geo.get('planes') or []) or DEFAULT_TEXTURE


def _material_fields(brush):
    """The material record every plane of the curve carries: its texture and
    mapping, taken from its first plane (all of them carry the same one)."""
    planes = (brush.get('geometry') or {}).get('planes') or []
    first = next((p for p in planes if p.get('texture')), None)
    if first is None:
        return {'texture': DEFAULT_TEXTURE, 'uv_natural': True}
    keep = {k: first[k] for k in ('texture', 'uv_scale', 'uv_shift', 'uv_angle',
                                  'uv_natural') if k in first}
    return keep


def commit(brush, points=None, texture=None):
    """Make *brush*'s derived data agree with its patch.

    *points*, when given, is the new ``(height, width, 3)`` grid in the
    brush's frame. The grid is re-centred on its bounds (``pos`` moves by as
    much, so nothing moves in the world), the box planes are rebuilt
    carrying the curve's material (*texture*, or the one it has),
    and ``size`` and every cache follow. Returns False, changing nothing,
    when the grid describes no surface.
    """
    patch = brush[KEY]
    if points is not None:
        patch = dict(patch)
        patch['points'] = [[float(c) for c in p]
                           for p in np.asarray(points, dtype=np.float64).reshape(-1, 3)]
    pts = grid(patch)
    if not np.all(np.isfinite(pts)):
        return False
    # The control points' box holds the surface (convex hull property).
    lo, hi = pts.reshape(-1, 3).min(axis=0), pts.reshape(-1, 3).max(axis=0)
    if float(np.max(hi - lo)) <= 1e-6:
        return False
    if float(np.max(hi - lo)) > brush_geometry.MAX_BRUSH_EXTENT:
        return False
    centre = (lo + hi) * 0.5
    size = np.maximum(hi - lo, _FLAT_THICKNESS)
    planes = brush_geometry.box_planes(centre, size)
    material = _material_fields(brush)
    if texture is not None:
        material['texture'] = texture
    for plane in planes:
        plane.pop('face', None)
        plane.update(material)
    # The planes are given where the surface is; the brush's one commit
    # funnel re-centres them on their bounds and moves ``pos`` to match. The
    # grid then moves by exactly as much as ``pos`` did, so the world points
    # are what they were (to the last bits).
    old = brush.get(KEY)
    before = np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
    brush[KEY] = patch
    if not brush_geometry._commit_local_planes(brush, planes):
        brush[KEY] = old
        brush_geometry.invalidate_geometry_cache(brush)
        return False
    shift = np.asarray(brush['pos'], dtype=np.float64) - before
    patch['points'] = [[float(c) for c in p] for p in (pts - shift).reshape(-1, 3)]
    brush.pop(_MESH_CACHE, None)        # in case anything read it meanwhile
    return True


def world_points(brush):
    """The control points in world space, ``(height, width, 3)``."""
    return grid(brush[KEY]) + np.asarray(brush.get('pos') or (0, 0, 0), dtype=np.float64)


def set_world_points(brush, points):
    """Replace the control grid with *points* given in world space."""
    pos = np.asarray(brush.get('pos') or (0, 0, 0), dtype=np.float64)
    return commit(brush, np.asarray(points, dtype=np.float64) - pos)


def set_point(brush, index, world_xyz):
    """Move control point *index* (row-major) to *world_xyz*."""
    pts = world_points(brush).reshape(-1, 3).copy()
    pts[int(index)] = [float(c) for c in world_xyz]
    return set_world_points(brush, pts.reshape(grid(brush[KEY]).shape))


def invert(brush):
    """Show a curve's other side (GtkRadiant's Invert, Ctrl+I). Its shape,
    bounds are unchanged; only the mesh is wound the other way."""
    patch = dict(brush[KEY])
    patch['inverted'] = not patch.get('inverted', False)
    brush[KEY] = patch
    brush_geometry.invalidate_geometry_cache(brush)
    # The planes are unchanged, so the solved shape can be kept: solving it
    # again would only re-derive the same windings.
    return True


def set_subdivisions(brush, values):
    """Set the subdivisions per section, ``[horizontal, vertical]``. Only the
    mesh changes: the bounds come from the control points."""
    patch = dict(brush[KEY])
    sub = [_clamp_sub(v) for v in values]
    if sub == list(subdivisions(patch)):
        return False
    patch['subdivisions'] = sub
    brush[KEY] = patch
    brush_geometry.invalidate_geometry_cache(brush)
    return True


def set_solid(brush, solid):
    """Turn a curve's collision on or off (its rough mesh collides; see
    :func:`collides` and :func:`collision_triangles`)."""
    patch = dict(brush[KEY])
    if bool(patch.get('solid')) == bool(solid):
        return False
    patch['solid'] = bool(solid)
    brush[KEY] = patch
    # A new epoch tells the views and the world runtime it changed.
    brush_geometry.invalidate_geometry_cache(brush)
    return True


def set_grid(brush, patch):
    """Install a reshaped patch block (from :func:`resize_grid`)."""
    keep = brush[KEY]
    brush[KEY] = patch
    if commit(brush):
        return True
    brush[KEY] = keep
    return False


def rotate(brush, angle_deg, axis, pivot=None):
    """Turn a curve about *pivot* (its centre by default): its control
    points turn, and everything else is derived again."""
    pos = brush.get('pos') or [0.0, 0.0, 0.0]
    pivot = pos if pivot is None else pivot
    pts = world_points(brush)
    shape = pts.shape
    turned = [brush_geometry.rotate_point(p, angle_deg, axis, pivot)
              for p in pts.reshape(-1, 3)]
    return set_world_points(brush, np.asarray(turned, dtype=np.float64).reshape(shape))


def fit_to_bounds(brush, new_lo, new_hi):
    """Stretch a curve's control points so its bounds become
    ``[new_lo, new_hi]`` (the resize handles)."""
    convex = brush_geometry.get_convex(brush)
    if convex is None or not convex.is_valid:
        return False
    old_lo, old_hi = (np.asarray(v, dtype=np.float64) for v in convex.bounds)
    lo = np.asarray(new_lo, dtype=np.float64)
    hi = np.asarray(new_hi, dtype=np.float64)
    ext = old_hi - old_lo
    scale = np.where(np.abs(ext) > 1e-9, (hi - lo) / np.where(ext == 0, 1, ext), 1.0)
    pts = world_points(brush)
    return set_world_points(brush, (pts - old_lo) * scale + lo)


# --------------------------------------------------------------------------
# What a curve may be
# --------------------------------------------------------------------------

def new_id():
    """A fresh UUID for a curve: every curve has its own, from the moment it
    is made (copies, caps and thickened pieces included)."""
    return str(uuid.uuid4())


def has_valid_id(brush):
    """Whether *brush* carries a well-formed UUID as its id."""
    try:
        uuid.UUID(str(brush.get('id')))
    except (TypeError, ValueError, AttributeError):
        return False
    return True


def sanitise(brush):
    """Mend a loaded curve in place: a malformed patch block is dropped (the
    brush stays the convex brush its planes describe); a well-formed one is
    normalised, and its planes derived again when they are missing. What a
    curve may not be (a behaviour, a shader) is ``engine.brush_kinds``'
    to remove. Returns what was dropped, as words for a warning."""
    if not isinstance(brush, dict) or KEY not in brush:
        return []
    patch = sanitise_patch(brush.get(KEY))
    if patch is None:
        brush.pop(KEY, None)
        return ['malformed curve dropped (the brush is kept)']
    brush[KEY] = patch
    if not brush_geometry.brush_has_geometry(brush):
        if not commit(brush):
            brush.pop(KEY, None)
            return ['malformed curve dropped (the brush is kept)']
    problems = []
    if not has_valid_id(brush):
        # A curve's id is a UUID (one shared with another object is made
        # unique by the loader, which keeps the first holder's).
        if 'id' in brush:
            problems.append(f"curve id {brush.get('id')!r} (not a UUID; a new one given)")
        brush['id'] = new_id()
    return problems
