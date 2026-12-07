"""GtkRadiant's patch operations, on Fio curves (engine/patch_geometry.py).

Each is a NumPy transform of a curve's control grid, after the function of
the same job in GtkRadiant's ``radiant/pmesh.cpp``:

* :func:`brush_to_mesh` -- the Curve menu's shapes made from a brush's bounds
  (``Patch_BrushToMesh``: Cylinder, Dense and Very Dense Cylinder, Square
  Cylinder, End cap, Bevel, Square End cap, Square Bevel, Cone; Fio adds
  Sphere, Dome, Arch and Curved Wall, and ``Patch_GenericMesh``'s Simple
  Patch Mesh);
* :func:`cap` -- ``Patch_CapCurrent``: a closed edge (a cylinder's end) gets
  a flat cap; an open curve (a bevel, an end cap) gets the cap the caller
  chose: Bevel, End cap, Inverted Bevel or Inverted End cap (``CapSpecial``);
* :func:`thicken` -- ``Patch_Thicken``: a copy pushed back along the surface
  normals, facing the other way, and with Seams the strips that close the
  open edges between the two;
* :func:`bend` -- Bend mode (``Patch_BendToggle``): the rows (or columns) on
  one side of an axis row turn about a pivot point on it;
* :func:`transpose`, :func:`redisperse` -- Matrix > Transpose and Redisperse.

Radiant is Z-up and Fio Y-up: a Radiant point ``(x, y, z)`` is Fio's
``(x, z, -y)``, a rotation, so a surface's facing is kept. Radiant's
``ctrl[i][j]`` (``i`` across the width) is Fio's ``grid[j][i]``.

Every function returns new grids in world space and leaves the curve alone,
so the caller can make it one undo step (or refuse it whole).
"""

from __future__ import annotations

import math

import numpy as np

from engine import patch_geometry as pg

#: The cap kinds of Radiant's Cap dialog for a curve with no closed edge.
CAP_BEVEL = 'bevel'
CAP_ENDCAP = 'endcap'
CAP_INVERTED_BEVEL = 'inverted_bevel'
CAP_INVERTED_ENDCAP = 'inverted_endcap'
CAP_KINDS = (CAP_BEVEL, CAP_ENDCAP, CAP_INVERTED_BEVEL, CAP_INVERTED_ENDCAP)

#: The control points across a bevel's and an end cap's width.
_CAP_WIDTH = {CAP_BEVEL: 3, CAP_INVERTED_BEVEL: 3,
              CAP_ENDCAP: 5, CAP_INVERTED_ENDCAP: 5}


class PatchError(ValueError):
    """An operation that cannot be done on this curve; the message says why."""


# --------------------------------------------------------------------------
# Small pieces
# --------------------------------------------------------------------------

def _close(a, b, tol=1e-3):
    return bool(np.all(np.abs(np.asarray(a) - np.asarray(b)) <= tol))


def closed_columns(points):
    """Whether the first and last columns coincide (a tube around its rows)."""
    return _close(points[:, 0], points[:, -1])


def closed_rows(points):
    """Whether the first and last rows coincide."""
    return _close(points[0], points[-1])


def _control_params(n):
    """``(section, t)`` of each control point along a direction of *n*
    points: the on-curve ones at their section's ends, the others at its
    middle."""
    k = np.arange(n)
    sections = (n - 1) // 2
    sec = np.minimum(k // 2, sections - 1)
    return sec, (k - 2 * sec) * 0.5


def control_normals(points, inverted=False):
    """The surface's visible normal at each control point, ``(h, w, 3)``
    (Radiant's ``Patch_MeshNormals``): at the surface point of the control
    point's parameter, a hair inside where the exact one vanishes."""
    h, w = points.shape[:2]
    cu, tu = _control_params(w)
    cv, tv = _control_params(h)
    _pos, du, dv = pg.surface_at(points, cu, tu, cv, tv)
    n = np.cross(du, dv)
    length = np.linalg.norm(n, axis=-1)
    scale = float(np.max(np.ptp(points.reshape(-1, 3), axis=0))) or 1.0
    bad = length < 1e-9 * scale * scale
    if bad.any():
        eps = 1e-3
        _p, du2, dv2 = pg.surface_at(points, cu, np.clip(tu, eps, 1 - eps),
                                     cv, np.clip(tv, eps, 1 - eps))
        n2 = np.cross(du2, dv2)
        n[bad] = n2[bad]
        length = np.linalg.norm(n, axis=-1)
    length[length < 1e-12] = 1.0
    n = n / length[..., None]
    return -n if inverted else n


def mean_facing(points):
    """The mean of the (uninverted) surface normal, area-weighted, over a
    coarse tessellation: which way a piece faces as a whole."""
    pos, du, dv = pg._surface(points, 2, 2)
    return np.cross(du, dv).reshape(-1, 3).sum(axis=0)


def inverted_for(points, wanted):
    """The ``inverted`` flag that makes *points* face along *wanted*."""
    return float(np.dot(mean_facing(points), np.asarray(wanted, dtype=np.float64))) < 0.0


def _rotation(axis, angle_deg):
    axis = np.asarray(axis, dtype=np.float64)
    norm = float(np.linalg.norm(axis))
    if norm < 1e-12:
        raise PatchError("a rotation needs an axis")
    x, y, z = axis / norm
    a = math.radians(angle_deg)
    c, s, t = math.cos(a), math.sin(a), 1.0 - math.cos(a)
    return np.array([[t * x * x + c, t * x * y - s * z, t * x * z + s * y],
                     [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
                     [t * x * z - s * y, t * y * z + s * x, t * z * z + c]])


def _from_radiant(ctrl):
    """Radiant ``ctrl[i][j] = (x, y, z)`` (a ``(w, h, 3)`` array) as a Fio
    grid ``(h, w, 3)``."""
    ctrl = np.asarray(ctrl, dtype=np.float64)
    fio = np.stack([ctrl[..., 0], ctrl[..., 2], -ctrl[..., 1]], axis=-1)
    return np.swapaxes(fio, 0, 1)


# --------------------------------------------------------------------------
# Shapes from a brush: Patch_BrushToMesh
# --------------------------------------------------------------------------

def _tube9(lo, hi, height=3):
    """Radiant's cylinder: nine columns about the box, its corners the
    control points of four quarter sections (``ctrl[1,3,5,7]``) and the
    on-curve points between them (``InterpolateInteriorPoints``)."""
    ctrl = np.zeros((9, height, 3))
    corners = {1: (lo[0], lo[1]), 3: (hi[0], lo[1]), 5: (hi[0], hi[1]), 7: (lo[0], hi[1])}
    z = np.linspace(lo[2], hi[2], height)
    for i, (x, y) in corners.items():
        ctrl[i, :, 0], ctrl[i, :, 1] = x, y
    for i in (2, 4, 6):
        ctrl[i, :, :2] = (ctrl[i - 1, :, :2] + ctrl[i + 1, :, :2]) * 0.5
    ctrl[0, :, :2] = (ctrl[7, :, :2] + ctrl[1, :, :2]) * 0.5
    ctrl[8] = ctrl[0]
    ctrl[:, :, 2] = z[None, :]
    return ctrl


def _radiant_shape(kind, lo, hi, height=3):
    """``Patch_BrushToMesh`` in Radiant's frame, for the box ``lo..hi``."""
    z = np.linspace(lo[2], hi[2], height)
    if kind == 'bevel':
        cols = [(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1])]
    elif kind == 'endcap':
        cols = [(lo[0], lo[1]), (lo[0], hi[1]), ((lo[0] + hi[0]) * 0.5, hi[1]),
                (hi[0], hi[1]), (hi[0], lo[1])]
    else:
        cols = None
    if cols is not None:
        ctrl = np.zeros((len(cols), height, 3))
        for i, (x, y) in enumerate(cols):
            ctrl[i, :, 0], ctrl[i, :, 1] = x, y
        ctrl[:, :, 2] = z[None, :]
        return ctrl
    ctrl = _tube9(lo, hi, height)
    if kind == 'square_bevel':
        ctrl[2] = ctrl[1]
        ctrl[6] = ctrl[7]
    elif kind == 'square_endcap':
        ctrl[4] = ctrl[5]
        ctrl[2] = ctrl[1]
        ctrl[6] = ctrl[7]
        ctrl[7] = ctrl[8]
    elif kind == 'square_cylinder':
        ctrl[:-1] = ctrl[1:].copy()
        ctrl[8] = ctrl[0]
    elif kind == 'cone':
        ctrl[:, -1, 0] = (lo[0] + hi[0]) * 0.5
        ctrl[:, -1, 1] = (lo[1] + hi[1]) * 0.5
    return ctrl


#: The shapes :func:`brush_to_mesh` makes: name -> (label, Collision on).
#: All solid: a curve collides as a rough mesh of its surface, so a hollow
#: shape (an arch, a bevel) keeps its hollow.
SHAPES = {
    'cylinder': ('Cylinder', True),
    'dense_cylinder': ('Dense Cylinder', True),
    'very_dense_cylinder': ('Very Dense Cylinder', True),
    'square_cylinder': ('Square Cylinder', True),
    'cone': ('Cone', True),
    'sphere': ('Sphere', True),
    'dome': ('Dome', True),
    'endcap': ('End Cap', True),
    'bevel': ('Bevel', True),
    'square_endcap': ('Square End Cap', True),
    'square_bevel': ('Square Bevel', True),
    'arch': ('Arch', True),
    'curved_wall': ('Curved Wall', True),
    'mesh': ('Simple Patch Mesh', True),
}


def _ring(sections, radius=1.0):
    """A closed ring of quarter-turn-or-smaller sections about +Y, clockwise
    from above (so ``du x dv`` faces out with rows going up)."""
    ring = pg._arc(radius, 0.0, -2.0 * math.pi, sections)
    return np.column_stack([ring[:, 0], np.zeros(len(ring)), ring[:, 1]])


def unit_shape(kind, width=3, height=3):
    """The control grid of shape *kind* in its own frame (any size: the
    caller fits it to a box). *width* x *height* is the Simple Patch Mesh's
    grid."""
    if kind in ('cylinder', 'dense_cylinder', 'very_dense_cylinder'):
        sections = {'cylinder': 4, 'dense_cylinder': 8, 'very_dense_cylinder': 12}[kind]
        base = _ring(sections)
        return pg._lerp_rows(base, base + (0.0, 2.0, 0.0))
    if kind == 'sphere':
        ring = _ring(4)
        prof = pg._arc(1.0, -0.5 * math.pi, 0.5 * math.pi, 2)    # (r, y), pole to pole
        return np.stack([np.column_stack([ring[:, 0] * r, np.full(len(ring), y),
                                          ring[:, 2] * r]) for r, y in prof])
    if kind == 'mesh':
        w, h = int(width), int(height)
        xs = np.linspace(-1.0, 1.0, w)
        zs = np.linspace(1.0, -1.0, h)
        # Flat and facing up: x along the columns, -z along the rows.
        out = np.zeros((h, w, 3))
        out[..., 0] = xs[None, :]
        out[..., 2] = zs[:, None]
        return out
    if kind in pg.PRESETS:
        return pg.PRESETS[kind][0]()
    lo, hi = np.array([-1.0, -1.0, 0.0]), np.array([1.0, 1.0, 2.0])
    return _from_radiant(_radiant_shape(kind, lo, hi))


def shape_curve(kind, lo, hi, texture=pg.DEFAULT_TEXTURE, subdivisions=None,
                width=3, height=3):
    """A new curve of shape *kind* filling the box ``lo..hi`` (a flat Simple
    Patch Mesh lies across the box's top)."""
    if kind not in SHAPES:
        raise PatchError(f"no shape {kind!r}")
    if kind == 'mesh':
        for n in (width, height):
            if not pg._valid_size(int(n)):
                raise PatchError("a patch mesh is 3 to 31 points each way, odd")
    points = unit_shape(kind, width, height)
    lo = np.asarray(lo, dtype=np.float64)
    hi = np.asarray(hi, dtype=np.float64)
    if kind == 'mesh':
        lo = np.array([lo[0], hi[1], lo[2]])
    p_lo = points.reshape(-1, 3).min(axis=0)
    p_hi = points.reshape(-1, 3).max(axis=0)
    ext = p_hi - p_lo
    scale = np.where(ext > 1e-9, (hi - lo) / np.where(ext > 1e-9, ext, 1.0), 0.0)
    world = (points - p_lo) * scale + lo
    if not np.all(np.isfinite(world)):
        raise PatchError("that box is too thin to hold a curve")
    solid = SHAPES[kind][1]
    return new_curve(world, texture=texture, preset=kind, solid=solid,
                     subdivisions=subdivisions)


def new_curve(world_points, like=None, texture=None, preset='', inverted=False,
              solid=False, cap_texture=False, subdivisions=None):
    """A curve brush with control grid *world_points* (world space). Its
    material, tint, subdivisions and collision come from the curve *like*
    unless given."""
    if like is not None:
        texture = texture or pg.material_texture(like)
        subdivisions = subdivisions or pg.subdivisions(like[pg.KEY])
    brush = {'id': pg.new_id(), 'pos': [0.0, 0.0, 0.0], 'size': [1.0, 1.0, 1.0],
             'operation': 'add',
             pg.KEY: pg.make_patch(world_points, preset=preset, solid=solid,
                                   subdivisions=subdivisions, inverted=inverted,
                                   cap_texture=cap_texture)}
    if like is not None:
        for key in ('tint', 'colour'):
            if key in like:
                brush[key] = like[key]
    if not pg.commit(brush, texture=texture or pg.DEFAULT_TEXTURE):
        raise PatchError("that would make a curve with no surface")
    return brush


# --------------------------------------------------------------------------
# Cap: Patch_CapCurrent, Cap, CapSpecial
# --------------------------------------------------------------------------

#: Radiant's border walks of a 3x3 and a 5x5 cap (``Index3By``,
#: ``Index5By``), as (column, row).
_BORDER3 = ((0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (1, 2), (0, 2), (0, 1))
_BORDER5 = ((0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (4, 1), (4, 2), (4, 3),
            (4, 4), (3, 4), (2, 4), (1, 4), (0, 4), (0, 3), (0, 2), (0, 1))


def _ring_cap(ring):
    """A flat cap over the closed ring of control points *ring* (``Cap``):
    a 3x3 (or 5x5) patch whose border is the ring's sections and whose
    middle is its centre; any other ring gets a fan to its centre."""
    ring = np.asarray(ring, dtype=np.float64)
    lo, hi = ring.min(axis=0), ring.max(axis=0)
    centre = (lo + hi) * 0.5
    n = len(ring)
    border = {9: (_BORDER3, 3), 17: (_BORDER5, 5)}.get(n)
    if border is None:
        return np.stack([ring, (ring + centre) * 0.5, np.repeat(centre[None], n, 0)])
    walk, size = border
    cap = np.repeat(np.repeat(centre[None, None], size, 0), size, 1)
    for k, (col, row) in enumerate(walk):
        cap[row, col] = ring[k]
    return cap


def _special_cap(kind, edge):
    """``CapSpecial``: the cap of an open curve's end, from that end's
    control points *edge* (3 for a bevel, 5 for an end cap)."""
    P = np.asarray(edge, dtype=np.float64)
    if kind == CAP_INVERTED_BEVEL:
        ctrl = np.repeat(np.repeat(P[1][None, None], 3, 0), 3, 1)
        ctrl[0, 0], ctrl[0, 1], ctrl[0, 2] = P[0], P[1], P[2]
    elif kind == CAP_BEVEL:
        p4 = P[0] + (P[2] - P[1])
        ctrl = np.repeat(np.repeat(p4[None, None], 3, 0), 3, 1)
        ctrl[2, 0], ctrl[2, 1], ctrl[2, 2] = P[2], P[1], P[0]
    elif kind == CAP_ENDCAP:
        mid = (P[4] + P[0]) * 0.5
        ctrl = np.zeros((3, 3, 3))
        ctrl[0, 0], ctrl[1, 0], ctrl[2, 0] = P[0], mid, P[4]
        ctrl[0, 2] = ctrl[1, 2] = ctrl[2, 2] = ctrl[1, 1] = P[2]
        ctrl[0, 1], ctrl[2, 1] = P[1], P[3]
    elif kind == CAP_INVERTED_ENDCAP:
        ctrl = np.zeros((5, 3, 3))
        ctrl[:, 0] = P[::-1]
        ctrl[:, 1] = ctrl[:, 2] = [P[3], P[3], P[2], P[1], P[1]]
    else:
        raise PatchError(f"no cap {kind!r}")
    return _from_radiant_grid(ctrl)


def _from_radiant_grid(ctrl):
    """A Radiant-indexed ``ctrl[i][j]`` already in Fio coordinates."""
    return np.swapaxes(ctrl, 0, 1)


def needs_cap_kind(brush):
    """Whether capping *brush* asks which kind of cap (no closed edge)."""
    pts = pg.world_points(brush)
    return not (closed_columns(pts) or closed_rows(pts))


def cap(brush, kind=None):
    """The caps of *brush* as new curve brushes (``Patch_CapCurrent``). A
    closed edge -- a cylinder's ends -- is capped flat. With none, *kind*
    (one of :data:`CAP_KINDS`) caps both ends of an open curve of the right
    width (3 across for a bevel, 5 for an end cap). Caps face out of the
    curve when it shows its outside, in when it shows its inside."""
    pts = pg.world_points(brush)
    centre = (pts.reshape(-1, 3).min(axis=0) + pts.reshape(-1, 3).max(axis=0)) * 0.5
    rings = []
    if closed_columns(pts):
        rings += [pts[0], pts[-1]]
    if closed_rows(pts):
        rings += [pts[:, 0], pts[:, -1]]
    # A ring drawn to a point (a dome's or a sphere's pole) needs no cap.
    scale = float(np.max(np.ptp(pts.reshape(-1, 3), axis=0))) or 1.0
    grids = [_ring_cap(r) for r in rings
             if float(np.max(np.ptp(r, axis=0))) > 1e-4 * scale]
    if rings and not grids:
        raise PatchError("this curve is closed: there is nothing to cap")
    if not rings:
        if kind not in CAP_KINDS:
            raise PatchError("this curve has no closed edge: choose a cap "
                             "(Bevel, End Cap, Inverted Bevel, Inverted End Cap)")
        need = _CAP_WIDTH[kind]
        if pts.shape[1] != need:
            shape = 'Bevel' if need == 3 else 'End Cap'
            raise PatchError(f"that cap fits a curve {need} points across, as "
                             f"a {shape} is; this one is {pts.shape[1]} across "
                             f"(Transpose turns a curve's rows into columns)")
        ends = (pts[0], pts[-1])
        grids = [_special_cap(kind, end) for end in ends]
    out = []
    for g in grids:
        mid = (g.reshape(-1, 3).min(axis=0) + g.reshape(-1, 3).max(axis=0)) * 0.5
        wanted = mid - centre
        if brush[pg.KEY].get('inverted'):
            wanted = -wanted
        out.append(new_curve(g, like=brush, preset='cap',
                             inverted=inverted_for(g, wanted), cap_texture=True))
    return out


# --------------------------------------------------------------------------
# Thicken: Patch_Thicken
# --------------------------------------------------------------------------

def _seam(a, b, outward):
    """A strip from edge *a* to edge *b* (each ``(n, 3)``), three across."""
    g = np.stack([a, (a + b) * 0.5, b], axis=1)       # (n, 3, 3): rows along the edge
    return g, inverted_for(g, outward)


def thicken(brush, amount, seams=True):
    """``Patch_Thicken``: new curves that give *brush* a thickness of
    *amount*: a copy pushed back from its visible side by *amount* along the
    normals, facing the other way, and with *seams* a strip closing each
    open edge between the two. Returns the new brushes."""
    amount = float(amount)
    if abs(amount) < 1e-6:
        raise PatchError("thicken by more than nothing")
    pts = pg.world_points(brush)
    inverted = bool(brush[pg.KEY].get('inverted'))
    normals = control_normals(pts, inverted)
    back = pts - amount * normals
    out = [new_curve(back, like=brush, preset='thick', inverted=not inverted,
                     solid=brush[pg.KEY].get('solid', False))]
    if seams:
        edges = []
        if not closed_columns(pts):
            edges += [(pts[:, 0], back[:, 0], pts[:, 0] - pts[:, 1]),
                      (pts[:, -1], back[:, -1], pts[:, -1] - pts[:, -2])]
        if not closed_rows(pts):
            edges += [(pts[0], back[0], pts[0] - pts[1]),
                      (pts[-1], back[-1], pts[-1] - pts[-2])]
        for a, b, away in edges:
            g, inv = _seam(a, b, away.sum(axis=0))
            out.append(new_curve(g, like=brush, preset='seam', inverted=inv))
    return out


# --------------------------------------------------------------------------
# Bend: Patch_BendToggle and its states
# --------------------------------------------------------------------------

def bend_axes(points):
    """The rows and columns Bend can turn about: ``[('row', i), ...,
    ('column', j), ...]``, the odd (inner control) ones, as Radiant's TAB
    walks them (rows first)."""
    h, w = points.shape[:2]
    return ([('row', i) for i in range(1, h, 2)] +
            [('column', j) for j in range(1, w, 2)])


def bend(points, line, index, pivot, upper, angle_deg, axis):
    """Bend a grid: the rows (``line == 'row'``) or columns on one side of
    row/column *index* (above it when *upper*) turn by *angle_deg* about
    *axis* through the control point *pivot* along that line -- Radiant's
    Bend mode (choose the axis row, ENTER, the pivot, ENTER, the side,
    ENTER, then rotate). Returns the new grid."""
    pts = np.array(points, dtype=np.float64)
    if line == 'column':
        out = bend(np.swapaxes(pts, 0, 1), 'row', index, pivot, upper,
                   angle_deg, axis)
        return np.swapaxes(out, 0, 1)
    h, w = pts.shape[:2]
    if not (0 <= index < h and 0 <= pivot < w):
        raise PatchError("no such row or point to bend about")
    origin = pts[index, pivot].copy()
    rows = slice(index + 1, h) if upper else slice(0, index)
    rot = _rotation(axis, angle_deg)
    pts[rows] = (pts[rows] - origin) @ rot.T + origin
    return pts


# --------------------------------------------------------------------------
# Matrix: Transpose, Redisperse
# --------------------------------------------------------------------------

def transpose(points):
    """``Patch_Transpose``: rows become columns; the rows are then reversed
    (``patchInvert``) so the curve keeps facing the same way."""
    return np.swapaxes(points, 0, 1)[::-1].copy()


EVEN_SPACING = ('columns', 'rows')


def _section_points(lines, u):
    """Points of the piecewise-quadratic control lines *lines* ``(n, 2k+1, 3)``
    at section parameters *u* (0..k, any shape): ``(n,) + u.shape + (3,)``."""
    k = (lines.shape[1] - 1) // 2
    u = np.clip(np.asarray(u, dtype=np.float64), 0.0, float(k))
    s = np.minimum(np.floor(u).astype(int), k - 1)
    t = (u - s)[None, ..., None]
    p0, p1, p2 = lines[:, 2 * s], lines[:, 2 * s + 1], lines[:, 2 * s + 2]
    return (1 - t) ** 2 * p0 + 2 * t * (1 - t) * p1 + t ** 2 * p2


def space_evenly(points, which='columns', samples=64):
    """Space the sections of a grid evenly along the surface without
    changing its shape (as near as quadratic sections can): after Add Column
    the last section is split in two, so its columns crowd together.

    *which* ``'columns'`` evens the columns (across each row), ``'rows'`` the
    rows. Every control line is re-cut at the same parameters, chosen so the
    sections are of equal length along the surface on average; each new
    section passes through the old curve at its ends and its middle. The
    first and last lines stay exactly where they are (seams and closed
    edges are kept)."""
    pts = np.array(points, dtype=np.float64)
    if which == 'rows':
        return np.swapaxes(space_evenly(np.swapaxes(pts, 0, 1), 'columns', samples), 0, 1)
    lines = pts                                   # (h, w, 3): one line per row
    k = (lines.shape[1] - 1) // 2
    if k < 2:
        return pts                                # one section: nothing to even out
    u = np.linspace(0.0, float(k), k * samples + 1)
    curve = _section_points(lines, u)             # (h, m, 3)
    seg = np.linalg.norm(np.diff(curve, axis=1), axis=2).mean(axis=0)
    length = np.concatenate(([0.0], np.cumsum(seg)))
    if length[-1] <= 1e-9:
        return pts
    # Where the even cuts (ends and middles) fall, as section parameters.
    wanted = np.linspace(0.0, length[-1], 2 * k + 1)
    cuts = np.interp(wanted, length, u)
    cuts[0], cuts[-1] = 0.0, float(k)
    at = _section_points(lines, cuts)             # (h, 2k+1, 3)
    out = at.copy()
    # A middle control point that makes the section pass through the curve
    # at its middle: P1 = 2 S(mid) - (P0 + P2) / 2.
    out[:, 1::2] = 2.0 * at[:, 1::2] - 0.5 * (at[:, 0:-1:2] + at[:, 2::2])
    out[:, 0], out[:, -1] = pts[:, 0], pts[:, -1]
    return out


REDISPERSE = ('rows', 'columns', 'intermediate_rows', 'intermediate_columns')


def redisperse(points, mode):
    """Radiant's Redisperse: *mode* ``'rows'`` spaces every column's points
    evenly from its first to its last (``Patch_DisperseRows``; ``'columns'``
    the same across), ``'intermediate_rows'`` puts each section's middle
    row half way between its ends (``Patch_DisperseIntermediateRows``;
    ``'intermediate_columns'`` likewise)."""
    pts = np.array(points, dtype=np.float64)
    if mode in ('columns', 'intermediate_columns'):
        out = redisperse(np.swapaxes(pts, 0, 1), mode.replace('columns', 'rows'))
        return np.swapaxes(out, 0, 1)
    h = pts.shape[0]
    if mode == 'rows':
        t = np.linspace(0.0, 1.0, h)[:, None, None]
        return pts[0][None] + (pts[-1] - pts[0])[None] * t
    if mode == 'intermediate_rows':
        pts[1::2] = (pts[0:-1:2] + pts[2::2]) * 0.5
        return pts
    raise PatchError(f"no redisperse mode {mode!r}")
