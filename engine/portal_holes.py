"""The hole a portal cuts in the wall it stands on, for the player's collision.

A portal is placed on a wall by the level designer, like Portal 2's
``prop_linked_portal_door``: a little in front of it, or flush with it. A
transit fires when the middle of the player's hull crosses the aperture
plane (:mod:`engine.logic_portals`), but the hull is 50 units deep, so a wall
closer than half of that behind the plane stopped the player before the
middle got there: on ``maps/_SHOWCASE.json`` the wall behind Portal_1 held
the player 1 unit short of the plane, and the one behind Portal_2 9 units
short. Nothing went through.

So an active, linked portal opens a hole for the player: the aperture
rectangle carried back behind the plane, :data:`HOLE_DEPTH` deep. The world
boxes the player collides with this tick are handed over with that box cut
out of them (:func:`carve_brushes`), in up to six pieces each -- the wall
above the hole, below it and to either side stays solid, so the hull walks
in only where it fits in the aperture, and its middle crosses the plane
inside it, where the transit takes it.

Only the player gets the hole; props, monsters and projectiles see the wall
as it is. Only an axis-aligned portal is cut (:func:`hole_box` answers None
for a turned one), and only out of a wall that is a box: a box brush, or a
convex brush whose faces all lie along the world axes -- a box saved as
planes, which is how most walls are stored (:func:`_is_box`). Any other
convex brush or model mesh keeps its wall. Movers, doors and physics brushes
are never cut: their boxes move.

GL-free and stdlib-only, like :mod:`engine.portal_transform`.
"""

from __future__ import annotations

from .constants import brush_aabb_bounds


#: How far behind the aperture plane the hole goes. The hull's middle is
#: taken through the portal as it crosses the plane, so no part of the hull
#: reaches deeper than half the hull (25) plus one tick of the fastest move;
#: the rest is margin.
HOLE_DEPTH = 96.0

#: How far in front of the plane the hole starts: a portal sunk a little into
#: its wall still opens it.
HOLE_FRONT = 1.0

#: A basis axis within this of a world axis counts as that axis.
_AXIS_EPS = 1e-4


def _world_axis(v):
    """``(index, sign)`` of the world axis *v* lies along, or None."""
    for i in range(3):
        if abs(abs(float(v[i])) - 1.0) <= _AXIS_EPS:
            others = [abs(float(v[j])) for j in range(3) if j != i]
            if max(others) <= _AXIS_EPS:
                return i, (1.0 if float(v[i]) > 0.0 else -1.0)
    return None


def hole_box(pos, basis, width, height, depth=HOLE_DEPTH, front=HOLE_FRONT):
    """The hole behind an aperture as a world box ``(lo, hi)``, or None for
    a portal whose frame is not along the world axes."""
    right, up, normal = basis
    axes = [_world_axis(right), _world_axis(up), _world_axis(normal)]
    if any(a is None for a in axes) or len({a[0] for a in axes}) != 3:
        return None
    w2 = max(16.0, float(width)) * 0.5
    h2 = max(16.0, float(height)) * 0.5
    lo = [0.0, 0.0, 0.0]
    hi = [0.0, 0.0, 0.0]
    (ri, _), (ui, _), (ni, ns) = axes
    for index, half in ((ri, w2), (ui, h2)):
        lo[index] = float(pos[index]) - half
        hi[index] = float(pos[index]) + half
    # In front of the plane is along +normal: the hole runs from *front*
    # in front of it to *depth* behind it.
    a = float(pos[ni]) + ns * float(front)
    b = float(pos[ni]) - ns * float(depth)
    lo[ni], hi[ni] = min(a, b), max(a, b)
    return tuple(lo), tuple(hi)


def carve_box(lo, hi, hole_lo, hole_hi):
    """*lo*..*hi* with *hole_lo*..*hole_hi* taken out, as boxes ``(lo, hi)``
    that do not overlap; ``[(lo, hi)]`` when the two only touch or miss."""
    for i in range(3):
        if hole_hi[i] <= lo[i] or hole_lo[i] >= hi[i]:
            return [(tuple(lo), tuple(hi))]
    pieces = []
    rest_lo = list(lo)
    rest_hi = list(hi)
    for i in range(3):
        if rest_lo[i] < hole_lo[i]:
            piece_hi = list(rest_hi)
            piece_hi[i] = hole_lo[i]
            pieces.append((tuple(rest_lo), tuple(piece_hi)))
            rest_lo[i] = hole_lo[i]
        if rest_hi[i] > hole_hi[i]:
            piece_lo = list(rest_lo)
            piece_lo[i] = hole_hi[i]
            pieces.append((tuple(piece_lo), tuple(rest_hi)))
            rest_hi[i] = hole_hi[i]
    # What is left, rest_lo..rest_hi, is inside the hole: dropped.
    return pieces


def _piece(lo, hi):
    """A box brush the player's AABB passes collide with like any other."""
    return {
        'pos': [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5],
        'size': [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
        '_portal_hole_piece': True,
    }


class PortalHole:
    """One portal's hole, with the pieces it cut each wall into kept until
    the wall's box changes (they are rebuilt only while the box moves).

    Where other holes touch the same wall too, the pieces they leave of this
    hole's pieces are kept with them, but only the latest such cut per wall:
    a hole that moves is a new hole each tick, and what it cut last tick is
    let go, not kept here."""

    __slots__ = ('lo', 'hi', '_pieces')

    def __init__(self, lo, hi):
        self.lo = tuple(float(v) for v in lo)
        self.hi = tuple(float(v) for v in hi)
        #: id(wall) -> [bounds, wall, pieces, (other holes, their pieces) or None]
        self._pieces = {}

    def _carve(self, bounds):
        return [_piece(lo, hi) for lo, hi in carve_box(bounds[:3], bounds[3:],
                                                       self.lo, self.hi)]

    def cut(self, brush, bounds, rest=()):
        """The pieces of *brush* (box *bounds*) outside the hole, and outside
        each hole in *rest* too (the other holes that touch it)."""
        key = id(brush)
        kept = self._pieces.get(key)
        if kept is None or kept[0] != bounds or kept[1] is not brush:
            kept = [bounds, brush, self._carve(bounds), None]
            self._pieces[key] = kept
        if not rest:
            return kept[2]
        chain = kept[3]
        if (chain is not None and len(chain[0]) == len(rest)
                and all(a is b for a, b in zip(chain[0], rest))):
            return chain[1]
        pieces = kept[2]
        for hole in rest:
            out = []
            for piece in pieces:
                b = tuple(float(v) for v in brush_aabb_bounds(piece))
                if hole.touches(b):
                    # Not through hole.cut: these pieces are this hole's,
                    # and the other hole would keep them for good.
                    out.extend(hole._carve(b))
                else:
                    out.append(piece)
            pieces = out
        kept[3] = (tuple(rest), pieces)
        return pieces

    def touches(self, bounds):
        lo, hi = self.lo, self.hi
        return (bounds[3] > lo[0] and bounds[0] < hi[0]
                and bounds[4] > lo[1] and bounds[1] < hi[1]
                and bounds[5] > lo[2] and bounds[2] < hi[2])


def _cuttable(brush):
    return not (brush.get('is_mover') or brush.get('is_door')
                or brush.get('is_physics') or brush.get('_physics_body'))


def _is_box(brush):
    """Whether a convex brush is a box: every face along a world axis."""
    geometry = brush.get('geometry')
    if not isinstance(geometry, dict):
        return False
    planes = geometry.get('planes')
    if not planes or len(planes) != 6:
        return False
    for plane in planes:
        n = plane.get('n') if isinstance(plane, dict) else None
        if not n or _world_axis(n) is None:
            return False
    return True


def carve_gathered(aabb_brushes, mesh_brushes, mesh_shapes, holes):
    """The player's gathered colliders, ``(aabb_brushes, mesh_brushes,
    mesh_shapes)``, with *holes* cut out: a box-shaped convex brush the hole
    touches leaves the shape passes for the box passes, in pieces."""
    if not holes:
        return aabb_brushes, mesh_brushes, mesh_shapes
    moved = None
    if mesh_brushes:
        for index, brush in enumerate(mesh_brushes):
            if not _cuttable(brush) or not _is_box(brush):
                continue
            bounds = tuple(float(v) for v in brush_aabb_bounds(brush))
            if not any(hole.touches(bounds) for hole in holes):
                continue
            if moved is None:
                moved = []
            moved.append(index)
    if moved:
        keep = [i for i in range(len(mesh_brushes)) if i not in set(moved)]
        aabb_brushes = list(aabb_brushes) + [mesh_brushes[i] for i in moved]
        mesh_brushes = [mesh_brushes[i] for i in keep]
        mesh_shapes = [mesh_shapes[i] for i in keep]
    return carve_brushes(aabb_brushes, holes), mesh_brushes, mesh_shapes


def carve_brushes(brushes, holes):
    """*brushes* (the player's box colliders this tick) with every hole in
    *holes* cut out of them. The list is returned as it is when no hole
    touches any of them."""
    if not holes or not brushes:
        return brushes
    out = None
    for index, brush in enumerate(brushes):
        if '_portal_hole_piece' in brush or not _cuttable(brush):
            if out is not None:
                out.append(brush)
            continue
        bounds = tuple(float(v) for v in brush_aabb_bounds(brush))
        touching = [hole for hole in holes if hole.touches(bounds)]
        if not touching:
            if out is not None:
                out.append(brush)
            continue
        if out is None:
            out = list(brushes[:index])
        out.extend(touching[0].cut(brush, bounds, touching[1:]))
    return brushes if out is None else out
