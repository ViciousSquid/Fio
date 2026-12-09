"""Rigid bodies: how Soma's bodies move, turn, touch and come to rest.

Each body is one rigid shape -- a box, an upright cylinder (a barrel) or a
sphere (a ball) -- with a position (its centre), an orientation (a unit
quaternion), a velocity and a spin. Nothing is jointed to anything: there
are no constraints but contacts, which is all Fio's props need.

A step, for the bodies that are awake:

1. **Forces.** Gravity, then exponential damping of velocity and spin.
2. **Move.** Position by velocity, orientation by spin (the exact turn of
   the spin over the step). Fast bodies take the step in a few substeps, so
   no body moves more than its own smallest half-size at once.
3. **Contacts.** Each shape is a few points fixed to it: a box's corners; a
   cylinder's two rims and the lowest point of each rim (so a barrel on its
   side rolls on a true circle, not a polygon); a sphere's points at its
   radius. A point inside the world or inside another body's shape is a
   contact: a point, the normal out of what it is inside, and how deep.
   Against a world box the face is the one the point came in through, so
   a body sliding over a seam between two floor brushes is not caught by
   the next brush's side.
4. **Impulses.** Every contact stops its point closing (or bounces it, by
   the pair's restitution, when it closed fast enough), and friction slows
   its sliding, no more than friction times the push. Velocity and spin both
   change, by the body's mass and inertia. The contacts are solved together,
   a fixed number of passes, each body's share divided among its contacts.
5. **Separation.** What is still inside is moved out by most of its depth,
   position only -- nothing is launched -- and a body meeting the world
   unequally deep is turned a little toward level.
6. **Rest.** A body that is slow and spinning slowly for long enough, and is
   held up (three or more contacts for a box, two for a cylinder, one for a
   sphere, or that many with one under it: leaning on a wall) or does not
   fall, goes to sleep and costs nothing until something
   wakes it.

Gravity is one number for every body, along the world's y -- unless
:func:`step` is handed each body's own (*gravity_vec*: a gravity volume,
:mod:`engine.gravity_volumes`). Then each falls along its own, and what
"under", "held up" and "rolling" mean is taken along its own up: a body
pulled toward a wall rests on the wall. One with next to no pull (zero-g)
drifts, a little damped, rests on nothing and sleeps only when nearly
still. Without *gravity_vec* none of this is looked at.

This module is the dynamics alone: arrays in, arrays out. It knows the world
only through the :class:`engine.spatial_grid.SpatialGrid` it is handed.
"""

from __future__ import annotations

import math

import numpy as np

from .. import mesh_columns
from .rules import STANDARD_MASS
from ..actor_filters import PASS_PROPS

BOX, CYLINDER, SPHERE = 0, 1, 2

#: Contact passes per step.
ITERATIONS = 20
#: Depth left in a contact after separation, so a resting body keeps it.
SLOP = 0.5
#: Share of the remaining depth separation removes each step.
SEPARATION = 0.8
#: A point this close under a box's top is on it, whichever face it came in
#: through: the seam between two floor brushes.
SEAM = 4.0
#: A point this close to a face, inside or out, is on it: equal boxes
#: stacked exactly have every corner on the other's edge.
EDGE = 0.05
#: An edge met through a body's middle is as deep out of either face: within
#: this of the middle it goes out the positive one. A shared tie-break, so the
#: loop and NumPy (whose rounding differs by machine) push the same way.
_TIE = 1e-9
#: A point this far under a world box (in the floor it stands on) that came
#: in through one of the box's sides still meets that side: a body resting
#: a little into the floor would otherwise slide its lower corners under a
#: wall standing on it.
UNDER = 2.0
#: Closing speed below which a contact does not bounce (units a second).
BOUNCE_MIN = 60.0
#: Slow enough to rest: speed (units a second) and spin (radians a second)...
REST_SPEED = 8.0
REST_SPIN = 0.25
#: ...for this long (seconds).
REST_TIME = 0.25
#: Contacts a shape needs under it to rest, by kind.
REST_CONTACTS = np.array([3, 2, 1])
#: A sleeping body is woken by a contact closing faster than this, past
#: what one step of gravity closes.
WAKE_SPEED = 20.0
#: Least spin lost per second (exponential), on top of contact friction:
#: without it a ball on a level floor would roll for ever.
ANGULAR_DAMPING = 0.6
#: In a contact between two bodies one above the other, the lower one's
#: inverse mass and inertia are scaled by this: a body counts as heavier to
#: what rests on it, so a stack holds rather than being pressed slowly into
#: the floor while its contacts are solved together.
STACK_SCALE = 0.2
#: Passes of separation per step.
SEPARATION_PASSES = 4
#: Each contact pushes with ``1 / n ** SHARE_POWER`` of what it would alone,
#: *n* the most contacts either of its bodies has. 1 never overshoots but
#: settles a stack slowly; 0.5 settles it at once but sets a rolling barrel
#: hopping. 0.75 does both.
SHARE_POWER = 0.75
#: Points on each rim of a cylinder.
RIM_POINTS = 8
#: Most substeps a step is cut into for fast bodies.
MAX_SUBSTEPS = 4
#: Rolling resistance: a round body (a barrel on its side, a ball) of
#: STANDARD_MASS (20 kg) rolling on what holds it up slows by this fraction
#: of gravity -- about 64 units a second each second -- so a roll ends in
#: seconds, not when the spin damping finally takes it. A heavier body slows
#: less, by the square root of its mass over that (one of 180 kg a third as
#: much), a lighter one more, up to ROLLING_LIGHTEST's. A body skidding (not yet rolling) is left to its
#: friction.
ROLLING_RESISTANCE = 0.08
#: A ball meeting another body grips it by this share of the pair's
#: friction: round, it glances off what it hits -- as billiard balls do --
#: rather than dragging the face it meets along its own spin. At the pair's
#: whole friction a rolling ball's topspin dragged a barrel's face down as it
#: hit, and held the barrel upright however hard and high it was hit. Its
#: grip on the ground it rolls on is its whole friction.
BALL_GRIP = 0.1
#: The least a ball resting on another leans off its top (the sine of the
#: angle): set there dead centre, it rolls off rather than balancing.
BALL_LEAN = 0.01
#: The mass (kilograms) under which a body slows no faster as it rolls.
ROLLING_LIGHTEST = 5.0
#: With each body's own gravity (:func:`step`'s *gravity_vec*): less pull
#: than this (units a second, a second) is zero-g. A body in zero-g loses
#: this share of its speed and spin a second, on top of its own damping (it
#: drifts to a stop, slowly), and is slow enough to sleep only under these.
ZERO_G_PULL = 1.0
ZERO_G_DAMPING = 0.1
ZERO_G_REST_SPEED = 1.0
ZERO_G_REST_SPIN = 0.05

_SPHERE_DIRS = np.array(
    [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
    + [(sx, sy, sz) for sx in (-1, 1) for sy in (-1, 1) for sz in (-1, 1)],
    dtype=np.float64)
_SPHERE_DIRS /= np.linalg.norm(_SPHERE_DIRS, axis=1, keepdims=True)
_BOX_SIGNS = np.array([(sx, sy, sz) for sx in (-1, 1) for sy in (-1, 1)
                       for sz in (-1, 1)], dtype=np.float64)
_ANGLES = np.arange(RIM_POINTS) * (2.0 * np.pi / RIM_POINTS)
_RIM = np.concatenate([
    np.stack((np.cos(_ANGLES), np.full(RIM_POINTS, s), np.sin(_ANGLES)), axis=1)
    for s in (-1.0, 1.0)])
_UP = np.array([0.0, 1.0, 0.0])
_UP_LIST, _X_LIST = [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]

#: A shape's points meet what is under them only where they are; a box
#: half over a ledge would be held up by the corners on it alone and tip
#: off with its centre still well over the top. So along each edge between
#: two points (a box's twelve, a cylinder's rims and the lines between
#: them) with one end meeting something and the other past its edge, the
#: furthest point that still meets it is a contact too, found by halving
#: the edge this many times...
LEDGE_STEPS = 5
#: ...for an edge lying along the surface, no more than this (the sine of
#: its angle, 2 degrees: what is squared up at rest) out of it. An edge
#: rising off a floor is not over a ledge, and a body landing tilted falls
#: level on its corners before its edges hold it.
LEDGE_FLAT = np.sin(np.radians(2.0))
#: A ledge's edge goes on into what holds it about as deep as its end that
#: meets it; a face tilted across another's edge thins out to nothing and
#: holds nothing up. A point along an edge keeps less than this share of
#: its meeting end's depth is not a ledge.
LEDGE_DEPTH = 0.5


# The corners of a box as picks of lo (0) or hi (1) per axis, and its
# twelve edges as pairs of them (corners differing in one axis).
_CUBE_CORNERS = np.array([(i, j, k) for i in (0, 1) for j in (0, 1) for k in (0, 1)])
_CUBE_EDGES = np.array([(p, q) for p in range(8) for q in range(p + 1, 8)
                        if np.sum(_CUBE_CORNERS[p] != _CUBE_CORNERS[q]) == 1])
# Out from each edge between its two faces: an edge another box covers
# there (a wall's foot on a floor, two blocks side by side) is a seam.
_CUBE_EDGE_OUT = np.where(_CUBE_CORNERS[_CUBE_EDGES[:, 0]] == _CUBE_CORNERS[_CUBE_EDGES[:, 1]],
                          _CUBE_CORNERS[_CUBE_EDGES[:, 0]] * 2.0 - 1.0, 0.0)
_CUBE_CORNERS_LIST = _CUBE_CORNERS.tolist()
_CUBE_EDGES_LIST = [tuple(edge) for edge in _CUBE_EDGES.tolist()]
_CUBE_EDGE_OUT_LIST = _CUBE_EDGE_OUT.tolist()
#: The two axes each edge does not run along.
_CUBE_EDGE_ACROSS = [tuple(i for i in (0, 1, 2) if _CUBE_CORNERS[p][i] == _CUBE_CORNERS[q][i])
                     for p, q in _CUBE_EDGES.tolist()]


def _template_edges():
    box = [(i, j) for i in range(8) for j in range(i + 1, 8)
           if np.count_nonzero(_BOX_SIGNS[i] != _BOX_SIGNS[j]) == 1]
    r = RIM_POINTS
    cylinder = ([(s * r + k, s * r + (k + 1) % r) for s in (0, 1) for k in range(r)]
                + [(k, r + k) for k in range(r)])
    return np.array(box, dtype=np.int64), np.array(cylinder, dtype=np.int64)


_BOX_EDGES, _CYLINDER_EDGES = _template_edges()


# -- quaternions (w, x, y, z) -----------------------------------------------

def qmul(a, b):
    aw, ax, ay, az = a[..., 0], a[..., 1], a[..., 2], a[..., 3]
    bw, bx, by, bz = b[..., 0], b[..., 1], b[..., 2], b[..., 3]
    return np.stack((aw * bw - ax * bx - ay * by - az * bz,
                     aw * bx + ax * bw + ay * bz - az * by,
                     aw * by - ax * bz + ay * bw + az * bx,
                     aw * bz + ax * by - ay * bx + az * bw), axis=-1)


#: Quaternions from which :func:`qmat` and :func:`turn` run on NumPy; below
#: it, a Python loop. Each is a dozen NumPy calls however few the rows, and
#: a step asks for a few bodies' rotations many times over. Both give the
#: same matrices and turns (tests/physics/test_soma_small_n.py). Measured on
#: the development container (microseconds a call):
#:
#: ====  ===========  ============  ===========  ============
#: rows  qmat (loop)  qmat (NumPy)  turn (loop)  turn (NumPy)
#: ====  ===========  ============  ===========  ============
#: 1             1.9          29.7          1.8          34.1
#: 4             5.1          30.0          4.3          35.0
#: 16           17.9          31.0         14.3          37.1
#: 24           26.5          28.6         20.9          34.3
#: 32           35.1          29.0         28.2          36.7
#: ====  ===========  ============  ===========  ============
QUAT_VECTOR_FROM = 26


def qmat(q):
    """``(n, 3, 3)`` rotation matrices of unit quaternions ``(n, 4)``."""
    if len(q) < QUAT_VECTOR_FROM:
        out = []
        for w, x, y, z in q.tolist():
            out.append(((1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)),
                        (2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)),
                        (2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y))))
        return np.array(out, dtype=np.float64).reshape(len(q), 3, 3)
    w, x, y, z = q[:, 0], q[:, 1], q[:, 2], q[:, 3]
    return np.stack((
        np.stack((1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)), -1),
        np.stack((2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)), -1),
        np.stack((2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)), -1),
    ), axis=1)


def turn(q, spin, dt):
    """*q* turned by angular velocity *spin* (radians a second, world axes)
    for *dt* seconds: the exact turn, renormalised."""
    if len(q) < QUAT_VECTOR_FROM:
        return _turn_small(q, spin, dt)
    angle = np.linalg.norm(spin, axis=1) * dt
    moving = angle > 1e-12
    if not moving.any():
        return q
    out = q.copy()
    axis = spin[moving] / (angle[moving] / dt)[:, None]
    half = angle[moving] * 0.5
    dq = np.concatenate((np.cos(half)[:, None], axis * np.sin(half)[:, None]), axis=1)
    out[moving] = qmul(dq, q[moving])
    out /= np.linalg.norm(out, axis=1, keepdims=True)
    return out


def _turn_small(q, spin, dt):
    """:func:`turn` as a Python loop, for a few rows."""
    out, moved = [], False
    for (qw, qx, qy, qz), (sx, sy, sz) in zip(q.tolist(), spin.tolist()):
        rate = math.sqrt(sx * sx + sy * sy + sz * sz)
        angle = rate * dt
        if angle > 1e-12:
            moved = True
            half = angle * 0.5
            c, s = math.cos(half), math.sin(half)
            ax, ay, az = sx / rate * s, sy / rate * s, sz / rate * s
            qw, qx, qy, qz = (c * qw - ax * qx - ay * qy - az * qz,
                              c * qx + ax * qw + ay * qz - az * qy,
                              c * qy - ax * qz + ay * qw + az * qx,
                              c * qz + ax * qy - ay * qx + az * qw)
        length = math.sqrt(qw * qw + qx * qx + qy * qy + qz * qz)
        out.append((qw / length, qx / length, qy / length, qz / length))
    if not moved:
        return q
    return np.array(out, dtype=np.float64).reshape(len(q), 4)


# -- shapes ----------------------------------------------------------------

def inertia(kind, half, mass):
    """Principal moments ``(n, 3)`` about the body's own axes, *mass* in
    kilograms."""
    kind = np.asarray(kind)
    half = np.asarray(half, dtype=np.float64)
    mass = np.asarray(mass, dtype=np.float64)[:, None]
    hx, hy, hz = half[:, 0], half[:, 1], half[:, 2]
    box = np.stack((hy * hy + hz * hz, hx * hx + hz * hz, hx * hx + hy * hy), 1) / 3.0
    r2 = (hx * hz)                                   # radius squared (x, z equal)
    side = (3.0 * r2 + 4.0 * hy * hy) / 12.0
    cylinder = np.stack((side, r2 * 0.5, side), 1)
    radius = half.max(axis=1)
    sphere = np.repeat((0.4 * radius * radius)[:, None], 3, axis=1)
    moments = np.where((kind == BOX)[:, None], box,
                       np.where((kind == CYLINDER)[:, None], cylinder, sphere))
    return np.maximum(moments * mass, 1e-6 * STANDARD_MASS)


def _points(kind, half, rotation, rows, up=None):
    """``(owner, local)``: the contact points of bodies *rows*, in each
    body's own frame (``local``, ``(m, 3)``) and the row each belongs to.
    *up* (or None: the world's) is each body's up, a row a body: a
    cylinder's rim points are turned to its own down."""
    owners, locals_ = [], []
    k = kind[rows]
    boxes = rows[k == BOX]
    if boxes.size:
        owners.append(np.repeat(boxes, 8))
        locals_.append((half[boxes][:, None, :] * _BOX_SIGNS[None]).reshape(-1, 3))
    cyls = rows[k == CYLINDER]
    if cyls.size:
        h = half[cyls]
        # Each rim's points turned so one of them is its lowest point, where
        # its "down" (the world's, or its own gravity's) falls in the body's
        # frame: a barrel on its side rests and rolls on a true circle, not a
        # polygon, on one point a rim -- on a ceiling as on a floor.
        if up is None:
            down = np.einsum('nji,j->ni', rotation[cyls], -_UP)
        else:
            down = np.einsum('nji,nj->ni', rotation[cyls], -up[cyls])
        phase = np.where(np.hypot(down[:, 0], down[:, 2]) > 1e-3,
                         np.arctan2(down[:, 2], down[:, 0]), 0.0)
        angles = phase[:, None] + _ANGLES[None]                     # (n, RIM_POINTS)
        ring = np.stack((np.cos(angles), np.zeros_like(angles), np.sin(angles)), axis=2)
        rims = np.concatenate((ring + [0.0, -1.0, 0.0], ring + [0.0, 1.0, 0.0]), axis=1)
        owners.append(np.repeat(cyls, 2 * RIM_POINTS))
        locals_.append((h[:, None, :] * rims).reshape(-1, 3))
    spheres = rows[k == SPHERE]
    if spheres.size:
        radius = half[spheres].max(axis=1)
        world = radius[:, None, None] * _SPHERE_DIRS[None]
        local = np.einsum('nji,nkj->nki', rotation[spheres], world)
        owners.append(np.repeat(spheres, len(_SPHERE_DIRS)))
        locals_.append(local.reshape(-1, 3))
    if not owners:
        return np.empty(0, np.int64), np.empty((0, 3))
    return np.concatenate(owners), np.concatenate(locals_)


def _edges(kind, starts):
    """``(i, j)``: the edges between the points of shapes whose points
    (in :func:`_points`' order) start at *starts* in one array, *kind*
    each, as index pairs into that array."""
    ends_a, ends_b = [], []
    for k, template in ((BOX, _BOX_EDGES), (CYLINDER, _CYLINDER_EDGES)):
        s = starts[kind == k]
        if s.size:
            ends_a.append((s[:, None] + template[None, :, 0]).ravel())
            ends_b.append((s[:, None] + template[None, :, 1]).ravel())
    if not ends_a:
        e = np.empty(0, np.int64)
        return e, e
    return np.concatenate(ends_a), np.concatenate(ends_b)


def _ledge_edges(ea, eb, meets, clear, points, normal, test):
    """``(a, b)``: of edges *ea*-*eb*, those with one end meeting (*meets*,
    with *normal*) and the other *clear*, lying along the surface
    (:data:`LEDGE_FLAT`), the meeting end first -- and over an edge of it:
    the clear end, brought down to the meeting end's depth, still meets
    nothing (*test(points, rows)* says what would). An edge rising off a
    surface that goes on is not over a ledge."""
    a = np.concatenate((ea[meets[ea] & clear[eb]], eb[meets[eb] & clear[ea]]))
    b = np.concatenate((eb[meets[ea] & clear[eb]], ea[meets[eb] & clear[ea]]))
    if not a.size:
        return a, b
    d = points[b] - points[a]
    along = np.einsum('ij,ij->i', d, normal[a])
    flat = np.abs(along) < LEDGE_FLAT * np.linalg.norm(d, axis=1)
    a, b, d, along = a[flat], b[flat], d[flat], along[flat]
    if not a.size:
        return a, b
    down = points[b] - normal[a] * along[:, None]
    over = ~test(down, a)
    return a[over], b[over]


def _ledge(test, n):
    """``(t, depth, normal)``: how far along each of *n* edges (0 at the end
    that meets, 1 at the end that does not) the last point that still meets
    is, and that contact. *test(t)* is ``(meets, depth, normal)`` at *t*."""
    lo, hi = np.zeros(n), np.ones(n)
    depth, normal = np.zeros(n), np.zeros((n, 3))
    for _ in range(LEDGE_STEPS):
        mid = (lo + hi) * 0.5
        ok, d, nrm = test(mid)
        lo, hi = np.where(ok, mid, lo), np.where(ok, hi, mid)
        depth = np.where(ok, d, depth)
        normal = np.where(ok[:, None], nrm, normal)
    return lo, depth, normal


def _face(gap, gap_before, gap_centre=None):
    """Which face of a world box a point is against, by its gaps to the six
    faces (inside is positive) now and at the start of the step, and its
    body's centre's: the face it came in through; already in, the face its
    body is on the outside of (a corner worked into a thin wall is pushed
    back out of the side it went in, not out of the far side once past the
    middle); else the face it was nearest at the start.
    ``(inside, depth, face)``."""
    entered = gap_before < -EDGE
    fallback = np.argmin(gap_before, axis=1)
    if gap_centre is not None:
        outside = gap_centre < 0.0
        fallback = np.where(outside.any(axis=1), np.argmin(gap_centre, axis=1), fallback)
    face = np.where(entered.any(axis=1),
                    np.argmin(np.where(entered, gap, np.inf), axis=1),
                    fallback)
    depth = gap[np.arange(len(gap)), face]
    return np.all(gap > -EDGE, axis=1) & (depth > 0.0), depth, face


# -- contacts with the world -------------------------------------------------

def _slope_normal(top, top_x, top_z, step):
    gx = np.where(np.isfinite(top_x), (top_x - top) / step, 0.0)
    gz = np.where(np.isfinite(top_z), (top_z - top) / step, 0.0)
    n = np.stack((-gx, np.ones_like(gx), -gz), 1)
    return n / np.linalg.norm(n, axis=1, keepdims=True)


#: Point-box pairs from which :func:`world_contacts` meets boxes with NumPy;
#: below it, a Python loop (:func:`_box_contacts_small`). The NumPy path is
#: some forty calls however few the pairs; a body's few points touching a
#: floor and a wall are a handful. Both give the same contacts
#: (tests/physics/test_soma_small_n.py). Measured on the development
#: container (points in a floor and a wall at its foot, microseconds a
#: whole call, sides and centres given):
#:
#: =====  ====  =====
#: pairs  loop  NumPy
#: =====  ====  =====
#: 4       105    155
#: 8       119    156
#: 16      153    179
#: 24      183    178
#: 32      212    190
#: =====  ====  =====
WORLD_VECTOR_FROM = 24

_FACE_NORMALS = [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0],
                 [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]


def _box_contacts_small(depth, normal, side_depth, side_normal, query, lo, hi,
                        point, before, centre):
    """:func:`world_contacts`' boxes as a Python loop, for few point-box
    pairs: the same faces met, written into *depth* and *normal* (and the
    sides' arrays, when given), which hold nothing yet."""
    inf = math.inf
    best, sides = {}, {}
    centres = centre.tolist() if centre is not None else None
    for k, (q, l, h, p, b) in enumerate(zip(query.tolist(), lo.tolist(), hi.tolist(),
                                            point.tolist(), before.tolist())):
        gaps = [p[0] - l[0], p[1] - l[1], p[2] - l[2], h[0] - p[0], h[1] - p[1], h[2] - p[2]]
        gaps_b = [b[0] - l[0], b[1] - l[1], b[2] - l[2], h[0] - b[0], h[1] - b[1], h[2] - b[2]]
        gaps_c = None
        if centres is not None:
            c = centres[k]
            gaps_c = [c[0] - l[0], c[1] - l[1], c[2] - l[2],
                      h[0] - c[0], h[1] - c[1], h[2] - c[2]]
        if gaps[1] <= -EDGE:                       # under it: only its sides
            side = any(gaps_b[i] < -EDGE for i in (0, 2, 3, 5))
            if gaps_c is not None:
                side = side or any(gaps_c[i] < 0.0 for i in (0, 2, 3, 5))
                gaps_c[1] = inf
            gaps[1] = inf if side else -inf
        if -UNDER - EDGE < gaps_b[1] <= -EDGE:     # started just under it
            gaps_b[1] = inf
        entered = [g < -EDGE for g in gaps_b]
        if any(entered):
            face = min(range(6), key=lambda i: gaps[i] if entered[i] else inf)
        elif gaps_c is not None and any(g < 0.0 for g in gaps_c):
            face = gaps_c.index(min(gaps_c))
        else:
            face = gaps_b.index(min(gaps_b))
        d = gaps[face]
        inside = all(g > -EDGE for g in gaps) and d > 0.0
        if 0.0 < gaps[4] <= SEAM:
            face, d, inside = 4, gaps[4], True
        if not inside:
            continue
        # Deepest wins; of equals, the last (as _keep_deepest).
        if d > 0.0 and (q not in best or d >= best[q][0]):
            best[q] = (d, face)
        if side_depth is not None and face % 3 != 1 and d > 0.0 \
                and (q not in sides or d >= sides[q][0]):
            sides[q] = (d, face)
    for found, into_depth, into_normal in ((best, depth, normal),
                                           (sides, side_depth, side_normal)):
        if found:
            index = list(found)
            into_depth[index] = [found[i][0] for i in index]
            into_normal[index] = [_FACE_NORMALS[found[i][1]] for i in index]


def world_contacts(grid, points, before, sides=False, centres=None, centres_before=None):
    """``(depth, normal)`` for each of *points* ``(m, 3)`` against the
    world, zero depth where it is clear. *before* is where each point was
    at the start of the step, which says which face of a box it came in
    through; *centres*, its body's centre, which side of a box it is on.

    With *sides*, also ``(index, depth, normal)``: a second contact for each
    point whose first is a floor under it and which is also in a box's side
    (a lower corner at the foot of a wall).

    *centres_before*, where each point's body's centre was at the start of
    the step: which side of a curve's surface the body is on
    (:func:`curve_contacts`)."""
    m = len(points)
    depth = np.zeros(m)
    normal = np.zeros((m, 3))
    side_depth = np.zeros(m) if sides else None
    side_normal = np.zeros((m, 3)) if sides else None
    if not m or grid is None:
        if sides:
            return depth, normal, _seconds(depth, normal, side_depth, side_normal)
        return depth, normal
    eps = 1e-3
    query, row, rows = grid.box_pairs(points - eps, points + eps + np.array([0.0, UNDER, 0.0]), passes=PASS_PROPS)
    if len(query):
        lo, hi = rows.lo[row], rows.hi[row]
        p, pb = points[query], before[query]
        reach = np.zeros_like(lo)
        reach[:, 1] = UNDER
        inside = np.all((p > lo - EDGE - reach) & (p < hi + EDGE), axis=1)
        shaped = rows.shaped[row]

        box = inside & ~shaped
        if box.any() and np.count_nonzero(box) < WORLD_VECTOR_FROM:
            _box_contacts_small(depth, normal, side_depth, side_normal, query[box],
                                lo[box], hi[box], p[box], pb[box],
                                None if centres is None else centres[query[box]])
        elif box.any():
            q, lo_b, hi_b, pp, pbb = query[box], lo[box], hi[box], p[box], pb[box]
            gaps = np.concatenate((pp - lo_b, hi_b - pp), axis=1)       # -x -y -z +x +y +z
            gaps_b = np.concatenate((pbb - lo_b, hi_b - pbb), axis=1)
            gaps_c = None
            if centres is not None:
                cc = centres[q]
                gaps_c = np.concatenate((cc - lo_b, hi_b - cc), axis=1)
            # Under the box: only its sides, and only if it came in through
            # one or its body is beside the box.
            under = gaps[:, 1] <= -EDGE
            if under.any():
                side = np.any(gaps_b[:, (0, 2, 3, 5)] < -EDGE, axis=1)
                if gaps_c is not None:
                    side |= np.any(gaps_c[:, (0, 2, 3, 5)] < 0.0, axis=1)
                    gaps_c[under, 1] = np.inf
                gaps[under, 1] = np.where(side[under], np.inf, -np.inf)
            # Started just under it: that is not coming in through its bottom.
            band = (gaps_b[:, 1] <= -EDGE) & (gaps_b[:, 1] > -UNDER - EDGE)
            gaps_b[band, 1] = np.inf
            ins, d, face = _face(gaps, gaps_b, gaps_c)
            idx = np.arange(len(q))
            seam = (gaps[:, 4] <= SEAM) & (gaps[:, 4] > 0.0)
            face = np.where(seam, 4, face)
            d = np.where(seam, gaps[:, 4], d)
            ins = ins | seam
            nrm = np.zeros((len(q), 3))
            nrm[idx, face % 3] = np.where(face >= 3, 1.0, -1.0)
            _keep_deepest(depth, normal, q[ins], d[ins], nrm[ins])
            if sides:
                wall = ins & (face % 3 != 1)
                _keep_deepest(side_depth, side_normal, q[wall], d[wall], nrm[wall])

        # A curve's mesh is a surface with no thickness: its columns have
        # none to be inside of. It is met triangle by triangle, below.
        shp = inside & shaped & ~rows.curves[row]
        if shp.any():
            q, r = query[shp], row[shp]
            lo_s, hi_s = lo[shp], hi[shp]
            x, y, z = points[q, 0], points[q, 1], points[q, 2]
            step = 2.0
            bottom, top = (a[:, 0] for a in grid.columns(rows, r, x[:, None], z[:, None]))
            bottom_x, top_x = grid.columns(rows, r, (x + step)[:, None], z[:, None])
            bottom_z, top_z = grid.columns(rows, r, x[:, None], (z + step)[:, None])
            under = bottom < y
            if centres is not None:
                # A body's lower points just under its foot (a slope standing
                # on the floor the body sits a little into) are at its foot;
                # its upper points under it are passing beneath.
                under |= (y > bottom - SEAM) & (y < centres[q, 1])
            hit = under & (y < top)
            if hit.any():
                q, y, top, low = q[hit], y[hit], top[hit], bottom[hit]
                n = _slope_normal(top, top_x[hit, 0], top_z[hit, 0], step)
                up = top - y
                # Through its box's sides, how far in.
                pq = points[q][:, (0, 2)]
                side = np.minimum(pq - lo_s[hit][:, (0, 2)], hi_s[hit][:, (0, 2)] - pq).min(axis=1)
                # On its top: nearer it than a side (a slope is a plane, met
                # along its normal, however fast it is come at), come from
                # above it, or (a lift risen under it) the body's centre is
                # above it.
                on_top = (up <= SEAM) | (before[q, 1] >= top - SEAM)
                below = centres[q, 1] < low if centres is not None else before[q, 1] <= low
                into = y - low
                # A slab thinner than two seams: come from under it and
                # nearer its underside, a point is not on its top.
                mid = 0.5 * (low + top)
                on_top &= ~(below & (into < up) & (before[q, 1] < mid))
                if centres is not None:
                    on_top |= centres[q, 1] >= top
                floor = on_top | (up * n[:, 1] <= side)
                # Its underside (a clipped ceiling, or anything a body falls
                # up into): the body's centre (a lone point: where it was)
                # under it, and come in through it -- just inside, or from
                # under it this substep -- nearer it than its top or a side.
                ceiling = (~on_top & below & (into > 0.0)
                           & ((into <= SEAM) | (before[q, 1] <= low + SEAM)))
                if ceiling.any():
                    n_low = -_slope_normal(low, bottom_x[hit, 0], bottom_z[hit, 0], step)
                    d_low = into * -n_low[:, 1]
                    ceiling &= (d_low <= side) & (d_low < up * n[:, 1])
                    floor &= ~ceiling
                back = before[q] - points[q]
                back[:, 1] = 0.0
                flat = np.linalg.norm(back, axis=1)
                wall_n = back / np.maximum(flat, 1e-9)[:, None]
                nrm = np.where(floor[:, None], n, wall_n)
                d = np.where(floor, up * n[:, 1], np.maximum(flat, SLOP))
                if ceiling.any():
                    nrm = np.where(ceiling[:, None], n_low, nrm)
                    d = np.where(ceiling, d_low, d)
                ok = floor | ceiling | (flat > 1e-6)
                _keep_deepest(depth, normal, q[ok], d[ok], nrm[ok])

    if getattr(rows, 'any_curves', True):
        # A world with no curve has none to meet: its padded query is skipped.
        curve_contacts(grid, points, before, centres, depth, normal, side_depth, side_normal,
                       centres_before=centres_before)

    heights = grid.terrain_heights(points[:, 0], points[:, 2])
    if heights is not None:
        heights = np.asarray(heights, dtype=np.float64)
        under = np.isfinite(heights) & (points[:, 1] < heights)
        if under.any():
            q = np.flatnonzero(under)
            step = 2.0
            hx = np.asarray(grid.terrain_heights(points[q, 0] + step, points[q, 2]), np.float64)
            hz = np.asarray(grid.terrain_heights(points[q, 0], points[q, 2] + step), np.float64)
            n = _slope_normal(heights[q], hx, hz, step)
            _keep_deepest(depth, normal, q, (heights[q] - points[q, 1]) * n[:, 1], n)
    if sides:
        return depth, normal, _seconds(depth, normal, side_depth, side_normal)
    return depth, normal


#: How far behind a curve's surface a point may be and still be pushed back
#: out of it (further is the other side of it). Deeper than a substep's move
#: at the speeds bodies reach; a faster one is caught by :func:`sweep`.
CURVE_REACH = 24.0
#: Barycentric slack: a point over the shared edge of two of a curve's
#: triangles is over both, so none slips between them.
_CURVE_EDGE = 1e-3


def _curve_triangles(brush):
    """A curve proxy's triangles as arrays, prepared once and kept on it:
    ``(a, e1, e2, n, d00, d01, d11, inv)`` -- a corner, its two edges, the
    unit normal, and what the barycentric test needs."""
    prepared = brush.get('_curve_planes')
    if prepared is not None:
        return prepared
    arrays = brush.get('_mesh_arrays')
    verts = np.asarray(arrays[1] if arrays else (), dtype=np.float64).reshape(-1, 3, 3)
    a = verts[:, 0]
    e1 = verts[:, 1] - a
    e2 = verts[:, 2] - a
    n = np.cross(e1, e2)
    length = np.linalg.norm(n, axis=1)
    keep = length > 1e-9                        # no degenerate slivers
    a, e1, e2 = a[keep], e1[keep], e2[keep]
    n = n[keep] / length[keep, None]
    d00 = np.einsum('ij,ij->i', e1, e1)
    d01 = np.einsum('ij,ij->i', e1, e2)
    d11 = np.einsum('ij,ij->i', e2, e2)
    inv = 1.0 / (d00 * d11 - d01 * d01)
    prepared = brush['_curve_planes'] = (a, e1, e2, n, d00, d01, d11, inv)
    return prepared


def _over_triangles(tri, p):
    """``(k, t)``: whether each of points *p* ``(k, 3)`` lies over (projects
    into) each triangle of *tri*."""
    a, e1, e2, _n, d00, d01, d11, inv = tri
    v = p[:, None, :] - a[None, :, :]
    d20 = np.einsum('ktj,tj->kt', v, e1)
    d21 = np.einsum('ktj,tj->kt', v, e2)
    bv = (d11 * d20 - d01 * d21) * inv
    bw = (d00 * d21 - d01 * d20) * inv
    return (bv >= -_CURVE_EDGE) & (bw >= -_CURVE_EDGE) & (bv + bw <= 1.0 + _CURVE_EDGE)


def _over_each(tri, p, t):
    """Whether each point *p[i]* lies over triangle *t[i]* of *tri*."""
    a, e1, e2, _n, d00, d01, d11, inv = (part[t] for part in tri)
    v = p - a
    d20 = np.einsum('ij,ij->i', v, e1)
    d21 = np.einsum('ij,ij->i', v, e2)
    bv = (d11 * d20 - d01 * d21) * inv
    bw = (d00 * d21 - d01 * d20) * inv
    return (bv >= -_CURVE_EDGE) & (bw >= -_CURVE_EDGE) & (bv + bw <= 1.0 + _CURVE_EDGE)


def _curve_pairs(grid, lo, hi):
    """``(query, row, rows)`` of the curve meshes near boxes *lo*..*hi*."""
    query, row, rows = grid.box_pairs(lo, hi, passes=PASS_PROPS)
    if not len(query):
        return query, row, rows
    near = (rows.curves[row]
            & np.all(lo[query] <= rows.hi[row] + CURVE_REACH, axis=1)
            & np.all(rows.lo[row] - CURVE_REACH <= hi[query], axis=1))
    return query[near], row[near], rows


def curve_contacts(grid, points, before, centres, depth, normal,
                   side_depth=None, side_normal=None, centres_before=None):
    """Contacts of *points* with the curves' surfaces (a Cylinder, a Bevel,
    any patch with Collision on), written into *depth* / *normal* where
    deeper than what they hold.

    A curve is a surface, not a solid: it has two sides and no inside. A
    point is in it when it is behind one of its triangles -- over it, or
    come through it this substep (from where it was, *before*), at most
    :data:`CURVE_REACH` past its plane -- while its body's centre is in
    front (where the centre was at the start of the step, *centres_before*,
    when given; a lone point: where it was): it is pushed back out to its
    body's side. A wall-like contact (not a floor) is also a side
    contact, as a box's wall is (world_contacts' *sides*)."""
    if grid is None or not len(points):
        return
    pad = np.full(3, CURVE_REACH)
    query, row, rows = _curve_pairs(grid, points - pad, points + pad)
    if not len(query):
        return
    for curve_row in np.unique(row).tolist():
        tri = _curve_triangles(rows.brushes[curve_row])
        if not len(tri[0]):
            continue
        q = np.unique(query[row == curve_row])
        a, n = tri[0], tri[3]
        p = points[q]
        s_p = np.einsum('ktj,tj->kt', p[:, None, :] - a[None], n)
        s_b = np.einsum('ktj,tj->kt', before[q][:, None, :] - a[None], n)
        if centres is None:
            s_ref = s_b
        else:
            # The side its body's centre is on -- was on, at the start of the
            # step, when that is known: a tumbling body's centre can pass the
            # plane of a facet its far side is still in front of within the
            # step. (Not the side the point came from: one on its way back
            # out of the surface came from behind it.) A centre on the plane:
            # the side the point came from.
            ref = centres if centres_before is None else centres_before
            s_c = np.einsum('ktj,tj->kt', ref[q][:, None, :] - a[None], n)
            s_ref = np.where(np.abs(s_c) < 1e-6, s_b, s_c)
        sign = np.where(s_ref >= 0.0, 1.0, -1.0)
        ahead = sign * s_p                         # in front: positive
        hit = (ahead < 0.0) & (ahead > -CURVE_REACH)
        if not hit.any():
            continue
        # Over the triangle: where it is now, or -- come through it this
        # substep -- where its move went through the plane. In the inside of
        # a fold (two facets meeting in a V that opens towards the body) a
        # point just past the fold is behind both planes but over neither.
        over = _over_triangles(tri, p)
        through = hit & ~over & (sign * s_b >= 0.0)       # came in this substep
        if through.any():
            k, t = np.nonzero(through)
            share = s_b[k, t] / (s_b[k, t] - s_p[k, t])
            at = before[q][k] + (p[k] - before[q][k]) * share[:, None]
            over[k, t] = _over_each(tri, at, t)
        hit &= over
        k, t = np.nonzero(hit)
        if not len(k):
            continue
        d = -ahead[k, t]
        nrm = sign[k, t, None] * n[t]
        _keep_deepest(depth, normal, q[k], d, nrm)
        if side_depth is not None:
            wall = np.abs(nrm[:, 1]) <= 0.5
            _keep_deepest(side_depth, side_normal, q[k][wall], d[wall], nrm[wall])


def _curve_crossings(times, grid, points, before, index, seam):
    """:func:`sweep` for the curves: each of *points* whose move from
    *before* went through a curve's triangle further than *seam* is given
    (in ``times[index]``) the share of its move at which it is just past
    the surface, so the contacts meet it there."""
    lo = np.minimum(points, before)
    hi = np.maximum(points, before)
    query, row, rows = _curve_pairs(grid, lo, hi)
    if not len(query):
        return
    for curve_row in np.unique(row).tolist():
        tri = _curve_triangles(rows.brushes[curve_row])
        if not len(tri[0]):
            continue
        q = np.unique(query[row == curve_row])
        a, n = tri[0], tri[3]
        p, b = points[q], before[q]
        s_p = np.einsum('ktj,tj->kt', p[:, None, :] - a[None], n)
        s_b = np.einsum('ktj,tj->kt', b[:, None, :] - a[None], n)
        crosses = (s_b * s_p < 0.0)
        if not crosses.any():
            continue
        span = s_b - s_p
        share = np.where(crosses, s_b / np.where(span == 0.0, 1.0, span), 1.0)
        move = p - b
        length = np.maximum(np.linalg.norm(move, axis=1), 1e-9)
        past = (1.0 - share) * length[:, None]   # how far beyond it the move ends
        crosses &= past > seam
        if not crosses.any():
            continue
        # Where each crossing meets the plane: over the triangle?
        k, t = np.nonzero(crosses)
        at = b[k] + move[k] * share[k, t, None]
        over = _over_each(tri, at, t)
        if not over.any():
            continue
        k, t = k[over], t[over]
        # Just past the surface, so the contact pushes it back out.
        when = np.minimum(share[k, t] + SLOP / length[k], 1.0)
        np.minimum.at(times, index[q[k]], when)


def _seconds(depth, normal, side_depth, side_normal):
    """The side contacts of points whose deepest contact is a floor."""
    second = (side_depth > 0.0) & (normal[:, 1] > 0.5) & (depth > 0.0)
    index = np.flatnonzero(second)
    return index, side_depth[index], side_normal[index]


#: A point that moved further than this in a substep is also swept
#: (:func:`sweep`): under the thinnest wall, so a body creeping into one
#: cannot step from one side of it to the other.
SWEEP = 1.0


def sweep(grid, points, before, seam=SEAM):
    """For each of *points* that went right through a world box since
    *before* (a fast body's corner can cross a thin wall between two
    substeps), the share of its move at which it is just inside the face it
    came in through; 1 for the rest. A move that would end less than *seam*
    past the face is left to the contacts (a body's own; a lone probe that
    has none passes 0)."""
    m = len(points)
    times = np.ones(m)
    if not m or grid is None:
        return times
    travel = points - before
    fast = np.flatnonzero(np.einsum('ij,ij->i', travel, travel) > SWEEP * SWEEP)
    if not fast.size:
        return times
    query, row, rows = grid.box_pairs(np.minimum(points[fast], before[fast]),
                                      np.maximum(points[fast], before[fast]), passes=PASS_PROPS)
    if not len(query):
        return times
    lo, hi = rows.lo[row], rows.hi[row]
    # Only a box its move's bounds meet (down to UNDER under it, for the
    # side test) can it have crossed.
    a, b = points[fast][query], before[fast][query]
    keep = (~rows.shaped[row]
            & np.all(np.minimum(a, b) <= hi, axis=1)
            & np.all(np.maximum(a, b) >= lo - _UNDER_BAND, axis=1))
    if not keep.any():
        if rows.curves.any():
            _curve_crossings(times, grid, points[fast], before[fast], fast, seam)
        return times
    query, lo, hi = query[keep], lo[keep], hi[keep]
    q = fast[query]
    start, move = before[q], travel[q]
    if rows.curves.any():
        _curve_crossings(times, grid, points[fast], before[fast], fast, seam)
    if len(q) < SWEEP_VECTOR_FROM:
        _crossing_small(times, q, start, move, lo, hi, seam)
        return times
    _crossing(times, q, start, move, lo, hi, sides_only=False, seam=seam)
    # And through a side within UNDER below the box (world_contacts).
    low = lo.copy()
    low[:, 1] -= UNDER
    _crossing(times, q, start, move, low, hi, sides_only=True, seam=seam)
    return times


_UNDER_BAND = np.array([0.0, UNDER, 0.0])

#: Point-box pairs from which :func:`sweep` runs its slab tests on NumPy;
#: below it, a Python loop (:func:`_crossing_small`): two tests of some
#: twenty-five calls each, however few the pairs. Both take the same points
#: back by the same share (tests/physics/test_soma_small_n.py). Measured on
#: the development container (microseconds for both tests):
#:
#: =====  ====  =====
#: pairs  loop  NumPy
#: =====  ====  =====
#: 1       5.3   58.4
#: 4      11.4   61.7
#: 16     39.6   64.4
#: 24     58.8   67.2
#: 32     75.4   70.9
#: =====  ====  =====
SWEEP_VECTOR_FROM = 28


def _crossing_small(times, q, start, move, lo, hi, seam=SEAM):
    """Both of :func:`sweep`'s :func:`_crossing` tests (through a box, and
    through a side within UNDER below it), as a Python loop."""
    inf = math.inf
    least = {}
    for k, s, m, l, h in zip(q.tolist(), start.tolist(), move.tolist(),
                             lo.tolist(), hi.tolist()):
        for sides_only in (False, True):
            if sides_only:
                l = [l[0], l[1] - UNDER, l[2]]
            near, far, outside = [0.0] * 3, [0.0] * 3, False
            for i in (0, 1, 2):
                if m[i] == 0.0:
                    near[i], far[i] = -inf, inf
                    outside = outside or s[i] <= l[i] or s[i] >= h[i]
                else:
                    inv = 1.0 / m[i]
                    t0, t1 = (l[i] - s[i]) * inv, (h[i] - s[i]) * inv
                    near[i], far[i] = min(t0, t1), max(t0, t1)
            enter, leave = max(near), min(far)
            crossed = not outside and 0.0 < enter <= 1.0 and enter < leave
            axis = near.index(enter)
            if sides_only:
                crossed = crossed and axis != 1
            else:
                gaps = [s[0] - l[0], s[1] - l[1], s[2] - l[2], h[0] - s[0], h[1] - s[1], h[2] - s[2]]
                if all(g > 0.0 for g in gaps) and leave <= 1.0:
                    out_axis = far.index(leave)
                    out_face = out_axis + (3 if m[out_axis] > 0.0 else 0)
                    if out_face == (gaps.index(min(gaps)) + 3) % 6:
                        least[k] = min(least.get(k, 1.0), 0.0)
            if not crossed:
                continue
            across = abs(m[axis])
            if not across * (1.0 - min(max(enter, 0.0), 1.0)) > seam:
                continue
            t = min(enter + 2.0 * EDGE / max(across, 1e-9), 1.0)
            least[k] = min(least.get(k, 1.0), t)
    for k, t in least.items():
        if t < times[k]:
            times[k] = t


def _crossing(times, q, start, move, lo, hi, sides_only, seam=SEAM):
    """Slab test of moves *start* + t *move* against boxes ``lo..hi``; the
    share at which each that came in from outside is just inside, written
    into *times* (the least per point *q*)."""
    still = move == 0.0
    with np.errstate(divide='ignore', invalid='ignore'):
        inv = 1.0 / np.where(still, 1.0, move)
    t0, t1 = (lo - start) * inv, (hi - start) * inv
    near = np.where(still, -np.inf, np.minimum(t0, t1))
    far = np.where(still, np.inf, np.maximum(t0, t1))
    outside = (still & ((start <= lo) | (start >= hi))).any(axis=1)
    enter, leave = near.max(axis=1), far.min(axis=1)
    # Came in from outside during this move, and was not inside before.
    crossed = ~outside & (enter > 0.0) & (enter <= 1.0) & (enter < leave)
    axis = near.argmax(axis=1)
    if sides_only:
        crossed &= axis != 1
    else:
        # Already in, and out through the side opposite the one it was
        # nearest (right through a thin wall): held where it was, where its
        # contact stops it.
        gaps = np.concatenate((start - lo, hi - start), axis=1)
        was_in = np.all(gaps > 0.0, axis=1) & (leave <= 1.0)
        if was_in.any():
            out_axis = far.argmin(axis=1)
            out_face = out_axis + np.where(move[np.arange(len(q)), out_axis] > 0.0, 3, 0)
            nearest = gaps.argmin(axis=1)
            through = was_in & (out_face == (nearest + 3) % 6)
            if through.any():
                np.minimum.at(times, q[through], 0.0)
    # Only one that would end deep in it: a point settling a little into a
    # floor or a wall is a contact's to meet, and taking the whole body
    # back for it would stop it sliding along.
    across = np.abs(move[np.arange(len(q)), axis])
    crossed &= across * (1.0 - np.clip(enter, 0.0, 1.0)) > seam
    if not crossed.any():
        return
    q, enter, axis, move, across = (q[crossed], enter[crossed], axis[crossed],
                                    move[crossed], across[crossed])
    # A little past the face, so the point is found inside it.
    t = np.minimum(enter + 2.0 * EDGE / np.maximum(across, 1e-9), 1.0)
    np.minimum.at(times, q, t)


def _keep_deepest(depth, normal, index, d, n):
    """Write contacts ``(d, n)`` for points *index*, keeping each point's
    deepest (*index* may repeat)."""
    if not len(index):
        return
    order = np.argsort(d, kind='stable')          # deepest written last wins
    index, d, n = index[order], d[order], n[order]
    better = d > depth[index]
    depth[index[better]] = d[better]
    normal[index[better]] = n[better]


# -- contacts between bodies -------------------------------------------------

def body_pairs(lo, hi, candidates, others):
    """``(i, j)``, ``i < j``: pairs of overlapping boxes, at least one of them
    in *candidates* (a mask), both in *others*."""
    rows = np.flatnonzero(others)
    if rows.size < 2:
        e = np.empty(0, np.int64)
        return e, e
    e = np.empty(0, np.int64)
    order = rows[np.argsort(lo[rows, 0], kind='stable')]
    start = lo[order, 0]
    mine = np.flatnonzero(candidates[order])        # sorted positions
    if not mine.size:
        return e, e
    if 2 * mine.size < order.size:
        a_pos, b_pos = _swept_from(start, hi[order, 0], mine)
    else:
        end = np.searchsorted(start, hi[order, 0], side='right')
        count = np.maximum(end - np.arange(order.size) - 1, 0)
        a_pos = np.repeat(np.arange(order.size), count)
        b_pos = a_pos + 1 + _runs(count)
    if not a_pos.size:
        return e, e
    a, b = order[a_pos], order[b_pos]
    keep = (np.all((lo[a] <= hi[b]) & (lo[b] <= hi[a]), axis=1)
            & (candidates[a] | candidates[b]))
    a, b = a[keep], b[keep]
    return np.minimum(a, b), np.maximum(a, b)


def _runs(count):
    """``0 .. count[k] - 1`` for each *k*, end to end."""
    return np.arange(count.sum()) - np.repeat(np.cumsum(count) - count, count)


def _swept_from(start, end, mine):
    """Sorted position pairs ``(p, q)``, ``p < q``, whose x spans may meet,
    at least one of them in *mine*: swept from *mine* alone, so a few awake
    bodies among many asleep cost what is near them. Boxes far wider than
    the rest are paired with *mine* directly, so they do not widen every
    sweep."""
    width = end - start
    wide = width > 4.0 * max(float(np.median(width)), 1.0)
    reach = float(width[~wide].max()) if not wide.all() else 0.0
    first = np.searchsorted(start, start[mine] - reach, side='left')
    count = np.searchsorted(start, end[mine], side='right') - first
    p = np.repeat(mine, count)
    q = np.repeat(first, count) + _runs(count)
    big = np.flatnonzero(wide)
    if big.size:
        p = np.concatenate((p, np.repeat(mine, big.size)))
        q = np.concatenate((q, np.tile(big, mine.size)))
    a, b = np.minimum(p, q), np.maximum(p, q)
    pair = np.unique((a * start.size + b)[a != b])   # in (p, q) order
    return pair // start.size, pair % start.size


def _extent(kind, half, rotation, n):
    """How far each shape reaches from its centre along unit *n* (world)."""
    local = np.einsum('nji,nj->ni', rotation, n)          # n in the body frame
    box = np.einsum('ni,ni->n', np.abs(local), half)
    along = np.abs(local[:, 1])
    cylinder = half[:, 1] * along + half[:, 0] * np.sqrt(np.maximum(0.0, 1.0 - along * along))
    sphere = half.max(axis=1)
    return np.where(kind == BOX, box, np.where(kind == CYLINDER, cylinder, sphere))


def _pair_axis(kind, half, position, rotation, a, b):
    """``(normal, depth)`` per pair: the direction in which the two shapes
    overlap least, pointing from *b* into *a*, and by how much (zero or
    less: they do not touch). The candidates are each body's three axes,
    the nine crossings of one's with the other's, and the line between their
    centres -- for two boxes, a separating direction is always among them."""
    ra, rb = rotation[a], rotation[b]
    between = position[a] - position[b]
    ca, cb = ra.transpose(0, 2, 1), rb.transpose(0, 2, 1)       # axes as rows
    crossings = _cross(ca[:, :, None, :], cb[:, None, :, :]).reshape(len(a), 9, 3)
    axes = np.concatenate((ca, cb, crossings, between[:, None, :]), axis=1)   # (p, 16, 3)
    length = np.sqrt(np.einsum('pkj,pkj->pk', axes, axes))
    usable = length > 1e-6
    axes /= np.maximum(length, 1e-9)[:, :, None]
    reach = _reach(kind[a], half[a], ra, axes) + _reach(kind[b], half[b], rb, axes)
    gap = np.abs(np.einsum('pkj,pj->pk', axes, between))
    depth = np.where(usable, reach - gap, np.inf)
    best = np.argmin(depth, axis=1)
    rows = np.arange(len(a))
    normal = axes[rows, best]
    # Two at one centre: the first of the pair (the lower row) to the minus side.
    normal *= np.where(np.einsum('pj,pj->p', normal, between) > 0.0, 1.0, -1.0)[:, None]
    return normal, depth[rows, best]


def _reach(kind, half, rotation, axes):
    """:func:`_extent` of each shape along each of its rows of *axes*
    ``(p, k, 3)``: ``(p, k)``."""
    local = np.abs(np.einsum('pkj,pji->pki', axes, rotation))      # in body frame
    box = np.einsum('pki,pi->pk', local, half)
    along = local[:, :, 1]
    cylinder = (half[:, 1:2] * along
                + half[:, 0:1] * np.sqrt(np.maximum(0.0, 1.0 - along * along)))
    sphere = np.broadcast_to(half.max(axis=1)[:, None], along.shape)
    k = kind[:, None]
    return np.where(k == BOX, box, np.where(k == CYLINDER, cylinder, sphere))


def _within(kind, half, local):
    """Whether points *local* (each in its shape's own frame) are in the
    shape or within :data:`EDGE` of it."""
    box = np.all(np.abs(local) <= half + EDGE, axis=1)
    radial = np.hypot(local[:, 0], local[:, 2])
    cylinder = (radial <= half[:, 0] + EDGE) & (np.abs(local[:, 1]) <= half[:, 1] + EDGE)
    sphere = np.linalg.norm(local, axis=1) <= half.max(axis=1) + EDGE
    return np.where(kind == BOX, box, np.where(kind == CYLINDER, cylinder, sphere))


def _expand(owner_sorted, bodies):
    """For each of *bodies*: the indices of its points in the sorted owner
    array, flattened, and which entry of *bodies* each belongs to."""
    first = np.searchsorted(owner_sorted, bodies, side='left')
    count = np.searchsorted(owner_sorted, bodies, side='right') - first
    which = np.repeat(np.arange(len(bodies)), count)
    idx = np.repeat(first, count) + (np.arange(count.sum())
                                     - np.repeat(np.cumsum(count) - count, count))
    return idx, which


def _mesh_meet(meshes, position, rotation, owner, points):
    """``(inside, depth, normal)``: whether each of *points* is in the model
    of Mesh body *owner* (``meshes[owner]``: its prepared triangles, and the
    centre and rotation it had when they were placed), how far under its
    surface, and the surface's normal (world, out of the model). The model
    is asked in its own frame, so it goes where its body goes."""
    n = len(points)
    inside = np.zeros(n, dtype=bool)
    depth = np.zeros(n)
    normal = np.zeros((n, 3))
    step = 2.0
    for r in np.unique(owner).tolist():
        mesh, centre, placed = meshes[r]
        at = np.flatnonzero(owner == r)
        local = (points[at] - position[r]) @ rotation[r]
        p0 = centre + local @ placed.T
        x, y, z = p0[:, 0][None], p0[:, 1], p0[:, 2][None]
        bottom, top = (c[0] for c in mesh_columns.column(mesh, x, z))
        hit = (bottom < y) & (y < top)
        if not hit.any():
            continue
        at, x, y, z, top = at[hit], x[:, hit], y[hit], z[:, hit], top[hit]
        _b, top_x = mesh_columns.column(mesh, x + step, z)
        _b, top_z = mesh_columns.column(mesh, x, z + step)
        n0 = _slope_normal(top, top_x[0], top_z[0], step)
        inside[at] = True
        depth[at] = (top - y) * n0[:, 1]
        normal[at] = (n0 @ placed) @ rotation[r].T
    return inside, depth, normal


def _pair_contacts(kind, half, position, rotation, owner, world, a, b, meshes=None):
    """Contacts between bodies *a* and *b* (pairwise): ``(body, other,
    point, normal, depth)``, the normal pointing into *body* (always *a*)
    out of *other*. Each pair's normal is its least-overlap direction
    (:func:`_pair_axis`); its points are those of each body that lie in the
    other. A body in *meshes* (``{row: ...}``, :func:`_mesh_meet`) is its
    model, not its box: a point in its box but not its model meets nothing,
    and one in its model is pushed out of its surface, or out of its box
    where that is nearer (a side)."""
    e = np.empty(0, np.int64)
    nothing = e, e, np.empty((0, 3)), np.empty((0, 3)), np.empty(0)
    if not len(a):
        return nothing
    normal, overlap = _pair_axis(kind, half, position, rotation, a, b)
    touching = overlap > 0.0
    a, b, normal = a[touching], b[touching], normal[touching]
    if not len(a):
        return nothing
    order = np.argsort(owner, kind='stable')
    owner_s, world_s = owner[order], world[order]
    is_mesh = np.zeros(len(position), dtype=bool)
    if meshes:
        is_mesh[list(meshes)] = True
    out = []
    pairs = []         # which pair each of out's contacts is of
    met = []           # each side's contacts: (pair, point)
    ledges = []        # each side's ledge contacts, and how near is the same
    for mine, theirs, sign in ((a, b, 1.0), (b, a, -1.0)):
        idx, which = _expand(owner_s, mine)
        p = world_s[idx]
        other = theirs[which]
        n = normal[which]
        rel = np.einsum('nji,nj->ni', rotation[other], p - position[other])
        within = _within(kind[other], half[other], rel)
        # How far the point is behind the other's surface along the normal.
        reach = _extent(kind[other], half[other], rotation[other], n)
        depth = sign * (np.einsum('nj,nj->n', position[other] - p, n)) + reach
        keep = within & (depth > 0.0)
        modelled = keep & is_mesh[other]
        if modelled.any():
            m = np.flatnonzero(modelled)
            inside, surface, outward = _mesh_meet(meshes, position, rotation, other[m], p[m])
            keep[m[~inside]] = False
            nearer = inside & (surface < depth[m])
            n = n.copy()
            n[m[nearer]] = sign * outward[nearer]
            depth = depth.copy()
            depth[m[nearer]] = surface[nearer]
        out.append((a[which][keep], b[which][keep], p[keep], n[keep], depth[keep]))
        pairs.append(which[keep])
        met.append((which[keep], p[keep]))
        # Where an edge of this one goes over the other's edge (a model's
        # surface is met where its points are).
        count = np.bincount(which, minlength=len(mine))
        ea, eb = _edges(kind[mine], np.cumsum(count) - count)
        box_only = ~is_mesh[other]

        def meets(points, rows, sign=sign):
            o_ = other[rows]
            rel_ = np.einsum('nji,nj->ni', rotation[o_], points - position[o_])
            dep = sign * np.einsum('nj,nj->n', position[o_] - points, n[rows]) + reach[rows]
            return _within(kind[o_], half[o_], rel_) & (dep > 0.0)

        e_a, e_b = _ledge_edges(ea, eb, keep & box_only, ~keep & box_only, p, n, meets)
        if e_a.size:
            d, o_, n_, r_ = p[e_b] - p[e_a], other[e_a], n[e_a], reach[e_a]

            def test(t, e_a=e_a, d=d, o_=o_, n_=n_, r_=r_, sign=sign):
                q_ = p[e_a] + d * t[:, None]
                rel_ = np.einsum('nji,nj->ni', rotation[o_], q_ - position[o_])
                dep = sign * np.einsum('nj,nj->n', position[o_] - q_, n_) + r_
                return _within(kind[o_], half[o_], rel_) & (dep > 0.0), dep, n_

            t, dep, _n = _ledge(test, len(e_a))
            on = (t > 0.0) & (dep >= LEDGE_DEPTH * depth[e_a])
            w_ = which[e_a][on]
            near = np.linalg.norm(d[on], axis=1) / (1 << LEDGE_STEPS) + EDGE
            ledges.append((len(met) - 1, w_, p[e_a][on] + d[on] * t[on, None],
                           n_[on], dep[on], near))
    for side, w_, q_, n_, dep, near in ledges:
        # Where the other's own corners already meet this one, they hold it.
        o_pair, o_point = met[1 - side]
        same = w_[:, None] == o_pair[None, :]
        apart = q_[:, None, :] - o_point[None, :, :]
        apart -= np.einsum('lkj,lj->lk', apart, n_)[:, :, None] * n_[:, None, :]
        close = same & (np.linalg.norm(apart, axis=2) <= near[:, None])
        new = ~close.any(axis=1)
        out.append((a[w_][new], b[w_][new], q_[new], n_[new], dep[new]))
        pairs.append(w_[new])
    # Two edges crossed (neither's corner in the other): the pair overlaps
    # deeper than any point of it shows. Met once, between the two shapes'
    # nearest features, as deep as they overlap.
    deepest = np.zeros(len(a))
    np.maximum.at(deepest, np.concatenate(pairs),
                  np.concatenate([o[4] for o in out]))
    hidden = ((overlap[touching] > deepest + EDGE) & (overlap[touching] > EDGE)
              & ~is_mesh[a] & ~is_mesh[b])
    if hidden.any():
        ha, hb, hn = a[hidden], b[hidden], normal[hidden]
        point = 0.5 * (_support(kind[ha], half[ha], position[ha], rotation[ha], -hn)
                       + _support(kind[hb], half[hb], position[hb], rotation[hb], hn))
        out.append((ha, hb, point, hn, overlap[touching][hidden]))
    return tuple(np.concatenate([o[k] for o in out]) for k in range(5))


def _support(kind, half, position, rotation, n):
    """The middle of each shape's face, edge or corner furthest along unit
    *n* (world)."""
    local = np.einsum('nji,nj->ni', rotation, n)
    flat = np.abs(local) < 1e-6
    box = np.where(flat, 0.0, np.sign(local)) * half
    across = np.hypot(local[:, 0], local[:, 2])
    ring = np.stack((local[:, 0], np.zeros(len(n)), local[:, 2]), axis=1)
    ring = np.where((across > 1e-6)[:, None], ring / np.maximum(across, 1e-9)[:, None], 0.0)
    cylinder = ring * half[:, 0:1]
    cylinder[:, 1] = np.where(flat[:, 1], 0.0, np.sign(local[:, 1])) * half[:, 1]
    sphere = local * half.max(axis=1)[:, None]
    k = kind[:, None]
    far = np.where(k == BOX, box, np.where(k == CYLINDER, cylinder, sphere))
    return position + np.einsum('nij,nj->ni', rotation, far)


def overlap_box(kind, half, position, rotation, centre, box_half):
    """``(normal, depth)`` of each body ``(n, ...)`` against one upright box
    (*centre*, *box_half*): the direction from the body toward the box in
    which they overlap least, and by how much (zero or less: apart). How
    the player's box meets the bodies."""
    n = len(position)
    if not n:
        return np.empty((0, 3)), np.empty(0)
    if n < OVERLAP_VECTOR_FROM:
        return _overlap_box_small(kind, half, position, rotation, centre, box_half)
    k = np.concatenate((kind, [BOX]))
    h = np.concatenate((half, np.asarray(box_half, np.float64)[None]))
    x = np.concatenate((position, np.asarray(centre, np.float64)[None]))
    r = np.concatenate((rotation, np.eye(3)[None]))
    return _pair_axis(k, h, x, r, np.full(n, n), np.arange(n))


#: Bodies from which :func:`overlap_box` runs on NumPy (:func:`_pair_axis`);
#: below it, :func:`_overlap_box_small`, the same sixteen axes a body in a
#: Python loop. The player meets one or two bodies at a time, every tick
#: while pushing, and NumPy's fixed cost made that one test the dearest
#: thing in the tick. Both give the same normals and depths
#: (tests/physics/test_soma_small_n.py). Measured on the development
#: container (boxes turned at random, microseconds a call)::
#:
#:     bodies   loop   NumPy
#:          1     11      81
#:          4     38      93
#:          8     72     105
#:         12    106     114
#:         14    128     162
#:         16    221     203
OVERLAP_VECTOR_FROM = 12


def _overlap_box_small(kind, half, position, rotation, centre, box_half):
    """:func:`overlap_box` one body at a time, in Python."""
    cx, cy, cz = (float(v) for v in centre)
    hx, hy, hz = (float(v) for v in box_half)
    world_axes = ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))
    normals, depths = [], []
    for k, h, p, r in zip(kind.tolist(), half.tolist(), position.tolist(),
                          rotation.tolist()):
        bx, by, bz = cx - p[0], cy - p[1], cz - p[2]         # body to box
        own = ((r[0][0], r[1][0], r[2][0]), (r[0][1], r[1][1], r[2][1]),
               (r[0][2], r[1][2], r[2][2]))                 # its axes, world
        axes = list(world_axes) + list(own)                 # _pair_axis's order
        for e in world_axes:
            for u in own:
                axes.append((e[1] * u[2] - e[2] * u[1], e[2] * u[0] - e[0] * u[2],
                             e[0] * u[1] - e[1] * u[0]))
        axes.append((bx, by, bz))
        best, best_n = math.inf, (0.0, 0.0, 0.0)
        radius = max(h)
        for ax, ay, az in axes:
            length = math.sqrt(ax * ax + ay * ay + az * az)
            if length <= 1e-6:
                continue
            ax, ay, az = ax / length, ay / length, az / length
            lx = abs(ax * r[0][0] + ay * r[1][0] + az * r[2][0])   # in its frame
            ly = abs(ax * r[0][1] + ay * r[1][1] + az * r[2][1])
            lz = abs(ax * r[0][2] + ay * r[1][2] + az * r[2][2])
            if k == BOX:
                reach = lx * h[0] + ly * h[1] + lz * h[2]
            elif k == CYLINDER:
                reach = h[1] * ly + h[0] * math.sqrt(max(0.0, 1.0 - ly * ly))
            else:
                reach = radius
            reach += abs(ax) * hx + abs(ay) * hy + abs(az) * hz
            depth = reach - abs(ax * bx + ay * by + az * bz)
            if depth < best:
                best, best_n = depth, (ax, ay, az)
        sign = 1.0 if best_n[0] * bx + best_n[1] * by + best_n[2] * bz > 0.0 else -1.0
        normals.append((best_n[0] * sign, best_n[1] * sign, best_n[2] * sign))
        depths.append(best)
    return np.array(normals, dtype=np.float64).reshape(-1, 3), np.array(depths)


# -- the step ----------------------------------------------------------------

def _cross(a, b):
    """Row-wise cross product of ``(n, 3)`` arrays (``np.cross`` without its
    general-purpose overhead)."""
    out = np.empty(np.broadcast_shapes(a.shape, b.shape))
    out[..., 0] = a[..., 1] * b[..., 2] - a[..., 2] * b[..., 1]
    out[..., 1] = a[..., 2] * b[..., 0] - a[..., 0] * b[..., 2]
    out[..., 2] = a[..., 0] * b[..., 1] - a[..., 1] * b[..., 0]
    return out


def _sum_by(index, values, size):
    """``(size, 3)``: *values* ``(n, 3)`` summed by row *index*."""
    out = np.empty((size, 3))
    for k in range(3):
        out[:, k] = np.bincount(index, weights=values[:, k], minlength=size)
    return out


def _inv_inertia_apply(rotation, inv_moments, vec):
    local = np.einsum('nji,nj->ni', rotation, vec)
    return np.einsum('nij,nj->ni', rotation, local * inv_moments)


class Contacts:
    """The contacts of one step, for whoever wants to know what touched
    what: body, other body (-1 for the world), point, normal, closing speed
    before the impulses, and depth as found."""

    __slots__ = ('body', 'other', 'point', 'normal', 'speed', 'depth')

    def __init__(self, body, other, point, normal, speed, depth=None):
        self.body, self.other, self.point = body, other, point
        self.normal, self.speed = normal, speed
        self.depth = np.zeros(len(body)) if depth is None else depth


def _ups(gravity_vec):
    """``(up, pull)`` of each body from its gravity: the unit vector against
    it (zero in zero-g) and how strong it is."""
    pull = np.linalg.norm(gravity_vec, axis=1)
    up = np.zeros_like(gravity_vec)
    pulled = pull >= ZERO_G_PULL
    up[pulled] = -gravity_vec[pulled] / pull[pulled, None]
    return up, pull


def _dot(a, b):
    return np.einsum('ij,ij->i', a, b)


def _across(up):
    """Two unit vectors square to each of *up* (unit, ``(n, 3)``) and to
    each other: the ground's two ways, seen along it."""
    helper = np.where(np.abs(up[:, 0:1]) < 0.9, np.array([1.0, 0.0, 0.0]),
                      np.array([0.0, 1.0, 0.0]))
    t1 = _cross(up, helper)
    t1 /= np.maximum(np.linalg.norm(t1, axis=1), 1e-12)[:, None]
    return t1, _cross(up, t1)


def step(bodies, grid, dt, gravity, sleep=True, gravity_vec=None):
    """Advance *bodies* by *dt* seconds under *gravity* (negative is down).

    *bodies* has these arrays, changed in place: ``position`` (centres),
    ``orientation`` (quaternions), ``velocity``, ``spin``, ``still`` (seconds
    each has been slow), ``awake``; and reads ``kind``, ``half``,
    ``inv_mass``, ``inv_moments``, ``friction``, ``restitution``,
    ``falls`` (gravity on), ``damping`` and ``spin_damping`` (each lost per
    second), ``moves`` (simulated now), ``solid`` (takes part in contacts:
    a body that is not passes through everything), ``fixed`` (solid but
    never moved by a contact: carried, or held where it is). With *sleep*
    false nothing is put to sleep. Returns the :class:`Contacts` of the
    last substep, or None when nothing moved.

    *gravity_vec* (or None): each body's own gravity, an ``(N, 3)``
    acceleration, in place of *gravity* -- what a world with gravity
    volumes passes. None takes the one-gravity path, untouched.
    """
    if gravity_vec is not None:
        return _step_own_gravity(bodies, grid, dt, gravity_vec, sleep)
    moves = bodies.moves & bodies.awake & ~bodies.fixed
    rows = np.flatnonzero(moves)
    if not rows.size:
        return None
    v, w = bodies.velocity, bodies.spin
    falls = rows[bodies.falls[rows]]
    if falls.size:
        v[falls, 1] += gravity * dt
    v[rows] *= np.exp(-bodies.damping[rows] * dt)[:, None]
    w[rows] *= np.exp(-bodies.spin_damping[rows] * dt)[:, None]

    # Substeps: nothing moves more than its smallest half-size at once.
    speed = np.linalg.norm(v[rows], axis=1) + np.linalg.norm(w[rows], axis=1) \
        * bodies.half[rows].max(axis=1)
    reach = np.maximum(bodies.half[rows].min(axis=1), 1.0)
    need = speed * dt / reach
    if need.max() > 1.0:
        need = _need_near(bodies, grid, rows, need, speed * dt, reach)
    substeps = int(min(MAX_SUBSTEPS, max(1, np.ceil(need.max()))))
    h = dt / substeps
    contacts = None
    # What wakes a sleeping body is a knock, not the weight of one resting
    # on it: one step of gravity closes that fast.
    wake = WAKE_SPEED + abs(gravity) * dt
    if substeps > 1:
        # Only the bodies that need them take the substeps (a blast's thin
        # debris, flying fast, once took every body in the world four
        # times; and needed none, far from anything as thin as they are). The rest move once, a whole step, in the last substep,
        # with the fast ones' last; until then they stand where they are,
        # met as any body is (_substep: the moving against every solid).
        fast = need > 1.0
        if fast.all():
            for _ in range(substeps):
                contacts = _substep(bodies, grid, rows, h, wake)
        else:
            for _ in range(substeps - 1):
                _substep(bodies, grid, rows[fast], h, wake)
            contacts = _substep(bodies, grid, rows, np.where(fast, h, dt), wake)
    else:
        contacts = _substep(bodies, grid, rows, h, wake)
    _roll_resist(bodies, contacts, abs(gravity) * ROLLING_RESISTANCE * dt)
    if sleep:
        _rest(bodies, rows, contacts, dt, grid)
    return contacts


def _step_own_gravity(bodies, grid, dt, gravity_vec, sleep):
    """:func:`step` with each body's own gravity (*gravity_vec*, ``(N, 3)``):
    the same step, with "down" each body's own."""
    moves = bodies.moves & bodies.awake & ~bodies.fixed
    rows = np.flatnonzero(moves)
    if not rows.size:
        return None
    gravity_vec = np.asarray(gravity_vec, dtype=np.float64)
    up, pull = _ups(gravity_vec)
    v, w = bodies.velocity, bodies.spin
    falls = rows[bodies.falls[rows]]
    if falls.size:
        v[falls] += gravity_vec[falls] * dt
    v[rows] *= np.exp(-bodies.damping[rows] * dt)[:, None]
    w[rows] *= np.exp(-bodies.spin_damping[rows] * dt)[:, None]
    floating = falls[pull[falls] < ZERO_G_PULL]
    if floating.size:
        drift = math.exp(-ZERO_G_DAMPING * dt)
        v[floating] *= drift
        w[floating] *= drift

    speed = np.linalg.norm(v[rows], axis=1) + np.linalg.norm(w[rows], axis=1) \
        * bodies.half[rows].max(axis=1)
    reach = np.maximum(bodies.half[rows].min(axis=1), 1.0)
    need = speed * dt / reach
    if need.max() > 1.0:
        need = _need_near(bodies, grid, rows, need, speed * dt, reach)
    substeps = int(min(MAX_SUBSTEPS, max(1, np.ceil(need.max()))))
    h = dt / substeps
    contacts = None
    # A knock wakes a sleeping body, not the weight of one resting on it:
    # each body's own step of gravity.
    wake = WAKE_SPEED + pull * dt
    if substeps > 1:
        fast = need > 1.0
        if fast.all():
            for _ in range(substeps):
                contacts = _substep(bodies, grid, rows, h, wake, up)
        else:
            for _ in range(substeps - 1):
                _substep(bodies, grid, rows[fast], h, wake, up)
            contacts = _substep(bodies, grid, rows, np.where(fast, h, dt), wake, up)
    else:
        contacts = _substep(bodies, grid, rows, h, wake, up)
    _roll_resist_up(bodies, contacts, pull * (ROLLING_RESISTANCE * dt), up)
    if sleep:
        _rest(bodies, rows, contacts, dt, grid, up, pull)
    return contacts


def _need_near(bodies, grid, rows, need, go, own):
    """*need* (substeps each of *rows* wants: how many of its smallest
    half-sizes, *own*, it goes, *go*, this step) for those over one, from
    what they can meet on the way. Passing through a body takes going
    through the thinner of the two, so a thin body near only thick ones may
    go as far as the thinnest of them at once (a blast's debris among
    crates). A body near a thinner one is held to its own size, as ever.

    Near no body, its own size holds too: it lands and meets walls a
    substep at a time, which is what lets piles settle and barrels fall the
    way they were pushed. Except a blast's debris (``coarse``), scenery
    that lies a few seconds: near no body, it goes as far as it likes,
    a box of the world it crosses caught by :func:`sweep` -- but not a
    clipped brush or a mesh, which the sweep leaves out: near one of those
    its own size holds."""
    fast = np.flatnonzero(need > 1.0)
    f = rows[fast]
    x, half, solid = bodies.position, bodies.half, bodies.solid
    radius = np.linalg.norm(half, axis=1)
    lo = x - radius[:, None]
    hi = x + radius[:, None]
    lo[f] -= go[fast, None]
    hi[f] += go[fast, None]
    mine = np.zeros(len(x), dtype=bool)
    mine[f] = True
    thinnest = np.full(len(x), np.inf)
    a, b = body_pairs(lo, hi, mine & solid, solid)
    if len(a):
        size = np.maximum(half.min(axis=1), 1.0)
        np.minimum.at(thinnest, a, size[b])
        np.minimum.at(thinnest, b, size[a])
    reach = np.maximum(own[fast], thinnest[f])          # inf: no body near
    coarse = getattr(bodies, 'coarse', None)
    alone = ~np.isfinite(reach)
    if coarse is not None:
        alone &= ~coarse[f]
    reach[alone] = own[fast][alone]
    loose = np.flatnonzero(~np.isfinite(reach))
    if loose.size and grid is not None:
        query, row, brushes = grid.box_pairs(lo[f[loose]], hi[f[loose]], passes=PASS_PROPS)
        if len(query):
            shaped = (brushes.shaped[row]
                      & np.all(lo[f[loose]][query] <= brushes.hi[row], axis=1)
                      & np.all(brushes.lo[row] <= hi[f[loose]][query], axis=1))
            near = loose[np.unique(query[shaped])]
            reach[near] = own[fast][near]
    need = need.copy()
    need[fast] = go[fast] / reach
    return need


#: A cylinder rolls (and rolling resistance slows it) only lying on its side:
#: its axis within this (the cosine of its angle to the up) of across it.
#: Standing, or tipped onto its rim, it does not roll: it pivots, and must
#: be let go over -- slowed as a roll, a barrel tipping on its rim had each
#: step's tip taken back and stood on the rim for ever.
ROLL_ACROSS = 0.2


def _rolls_on(bodies, body, up):
    """Per entry of *body* (rows, with each one's *up*): whether it rolls
    on what holds it up -- a ball, or a cylinder lying on its side."""
    kind = bodies.kind[body]
    out = kind == SPHERE
    cyl = kind == CYLINDER
    if cyl.any():
        axis = qmat(bodies.orientation[body[cyl]])[:, :, 1]     # its own y
        out[cyl] = np.abs(_dot(axis, up[cyl])) < ROLL_ACROSS
    return out


def _roll_resist(bodies, contacts, slowing):
    """Slow each round body rolling on something under it by *slowing*
    (units a second, for a body of STANDARD_MASS; over the square root of its
    mass over that):
    its speed and its spin together, so it goes on rolling, not skidding,
    until it stops."""
    if contacts is None or not contacts.body.size or not slowing > 0.0:
        return
    body, normal = contacts.body, contacts.normal
    under = (normal[:, 1] > 0.7) & _rolls_on(bodies, body, np.tile(_UP, (len(body), 1)))
    if not under.any():
        return
    body, point = body[under], contacts.point[under]
    x, v, w = bodies.position, bodies.velocity, bodies.spin
    # Rolling: the point it stands on hardly moves, against its centre's speed.
    at_point = v[body] + _cross(w[body], point - x[body])
    flat = np.hypot(v[body, 0], v[body, 2])
    rolling = np.hypot(at_point[:, 0], at_point[:, 2]) < 0.3 * np.maximum(flat, 1e-9)
    rows = np.unique(body[rolling & (flat > 0.0)])
    if not rows.size:
        return
    speed = np.hypot(v[rows, 0], v[rows, 2])
    slowing = slowing * np.sqrt(STANDARD_MASS * np.minimum(bodies.inv_mass[rows],
                                                           1.0 / ROLLING_LIGHTEST))
    keep = np.maximum(speed - slowing, 0.0) / np.maximum(speed, 1e-12)
    v[rows, 0] *= keep
    v[rows, 2] *= keep
    w[rows] *= keep[:, None]


def _roll_resist_up(bodies, contacts, slowing, up):
    """:func:`_roll_resist` with each body's own *up* and *slowing* (arrays
    over the bodies): the roll across its own floor slows, its fall does
    not. Zero-g bodies (no up) have nothing under them."""
    if contacts is None or not contacts.body.size:
        return
    body, normal = contacts.body, contacts.normal
    under = ((_dot(normal, up[body]) > 0.7) & _rolls_on(bodies, body, up[body])
             & (slowing[body] > 0.0))
    if not under.any():
        return
    body, point = body[under], contacts.point[under]
    x, v, w = bodies.position, bodies.velocity, bodies.spin
    u = up[body]
    at_point = v[body] + _cross(w[body], point - x[body])
    across = v[body] - u * _dot(v[body], u)[:, None]
    at_across = at_point - u * _dot(at_point, u)[:, None]
    flat = np.linalg.norm(across, axis=1)
    rolling = np.linalg.norm(at_across, axis=1) < 0.3 * np.maximum(flat, 1e-9)
    rows = np.unique(body[rolling & (flat > 0.0)])
    if not rows.size:
        return
    u = up[rows]
    along = _dot(v[rows], u)[:, None] * u
    across = v[rows] - along
    speed = np.linalg.norm(across, axis=1)
    slow = slowing[rows] * np.sqrt(STANDARD_MASS * np.minimum(bodies.inv_mass[rows],
                                                              1.0 / ROLLING_LIGHTEST))
    keep = np.maximum(speed - slow, 0.0) / np.maximum(speed, 1e-12)
    v[rows] = along + across * keep[:, None]
    w[rows] *= keep[:, None]


def _substep(bodies, grid, rows, h, wake=WAKE_SPEED, up=None):
    """Move *rows* on by *h* seconds -- one for all, or one each (an
    array along *rows*) -- and meet what they meet. *wake* may be one
    speed or one a body; *up* (or None: the world's) each body's up."""
    x, q, v, w = bodies.position, bodies.orientation, bodies.velocity, bodies.spin
    all_before_x = x.copy()
    all_before_rot = qmat(q)
    if np.ndim(h):
        for each in np.unique(h).tolist():
            some = rows[h == each]
            x[some] += v[some] * each
            q[some] = turn(q[some], w[some], each)
        by_body = np.zeros(len(x))
        by_body[rows] = h
        h = by_body                     # _balls_met: each pair's own
    else:
        x[rows] += v[rows] * h
        q[rows] = turn(q[rows], w[rows], h)

    rotation = qmat(q)
    kind, half = bodies.kind, bodies.half

    # The points of the moving bodies against the world.
    solid = bodies.solid
    owner, local = _points(kind, half, rotation, rows[solid[rows]], up)
    world = x[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
    before = all_before_x[owner] + np.einsum('nij,nj->ni', all_before_rot[owner], local)
    times = sweep(grid, world, before)
    if (times < 1.0).any():
        # A body that went through a wall is taken back to where it met it.
        when = np.ones(len(x))
        np.minimum.at(when, owner, times)
        back = np.flatnonzero(when < 1.0)
        x[back] = all_before_x[back] + (x[back] - all_before_x[back]) * when[back, None]
        world = x[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
    depth, normal, (second, s_depth, s_normal) = world_contacts(
        grid, world, before, sides=True, centres=x[owner],
        centres_before=all_before_x[owner])
    hit = np.flatnonzero(depth > 0.0)
    h_point, h_depth, h_keep = _tangent(kind, half, x, rotation, owner[hit], local[hit],
                                        world[hit], normal[hit], depth[hit])
    hit = hit[h_keep]
    c_body = [owner[hit], owner[second]]
    c_other = [np.full(len(hit) + len(second), -1)]
    c_point = [h_point[h_keep], world[second]]
    c_normal = [normal[hit], s_normal]
    c_depth = [h_depth[h_keep], s_depth]
    ledge = _world_ledges(grid, kind, x, owner, world, before, depth, normal)
    if ledge is not None:
        c_body.append(ledge[0])
        c_other.append(np.full(len(ledge[0]), -1))
        c_point.append(ledge[1])
        c_normal.append(ledge[2])
        c_depth.append(ledge[3])

    edge = _world_edges(grid, kind, half, x, rotation, rows[solid[rows]])
    if edge is not None:
        c_body.append(edge[0])
        c_other.append(np.full(len(edge[0]), -1))
        c_point.append(edge[1])
        c_normal.append(edge[2])
        c_depth.append(edge[3])

    # Bodies against bodies: any solid one near a moving one.
    radius = np.linalg.norm(half, axis=1)
    lo = x - radius[:, None]
    hi = x + radius[:, None]
    moving = np.zeros(len(x), dtype=bool)
    moving[rows] = True
    a, b = body_pairs(lo, hi, moving & solid, solid)
    if len(a):
        everyone = np.unique(np.concatenate((a, b)))
        o_all, l_all = _points(kind, half, rotation, everyone, up)
        w_all = x[o_all] + np.einsum('nij,nj->ni', rotation[o_all], l_all)
        cb, co, cp, cn, cd = _pair_contacts(kind, half, x, rotation, o_all, w_all, a, b,
                                            getattr(bodies, 'meshes', None))
        cn = _balls_met(kind, half, x, v, cb, co, cn, h, up)
        c_body.append(cb)
        c_other.append(co)
        c_point.append(cp)
        c_normal.append(cn)
        c_depth.append(cd)

    body = np.concatenate(c_body)
    other = np.concatenate(c_other)
    if not body.size:
        return Contacts(body, other, np.empty((0, 3)), np.empty((0, 3)), np.empty(0))
    point = np.concatenate(c_point)
    nrm = np.concatenate(c_normal)
    dep = np.concatenate(c_depth)

    # A sleeping body met hard enough wakes, and is moved from now on:
    # either of a pair (the sleeping one may be the lower row).
    pair = other >= 0
    asleep_other = pair & ~bodies.awake[np.maximum(other, 0)]
    asleep_body = pair & ~bodies.awake[body]
    if asleep_other.any() or asleep_body.any():
        if np.ndim(wake):
            hard = _closing(bodies, body, other, point, nrm) < -np.maximum(
                wake[body], wake[np.maximum(other, 0)])
        else:
            hard = _closing(bodies, body, other, point, nrm) < -wake
        woken = np.unique(np.concatenate((other[asleep_other & hard],
                                          body[asleep_body & hard])))
        woken = woken[bodies.moves[woken] & ~bodies.fixed[woken]]
        if woken.size:
            bodies.awake[woken] = True
            bodies.still[woken] = 0.0
            # Woken, it is held up by what it rests on from this substep on:
            # settled at rest, it stands exactly on it (no depth), so it is
            # looked for a little under each point.
            w_owner, w_local = _points(kind, half, rotation, woken[solid[woken]], up)
            if w_owner.size and up is not None:
                w_world = x[w_owner] + np.einsum('nij,nj->ni', rotation[w_owner], w_local)
                w_up = up[w_owner]
                probe = w_world - w_up * SLOP
                w_depth, w_normal = world_contacts(grid, probe, w_world, centres=x[w_owner])
                w_along = _dot(w_normal, w_up)
                w_hit = (w_depth > 0.0) & (w_along > 0.5)
                w_depth = np.maximum(w_depth - SLOP * w_along, 0.0)
                if w_hit.any():
                    body = np.concatenate((body, w_owner[w_hit]))
                    other = np.concatenate((other, np.full(int(w_hit.sum()), -1)))
                    point = np.concatenate((point, w_world[w_hit]))
                    nrm = np.concatenate((nrm, w_normal[w_hit]))
                    dep = np.concatenate((dep, w_depth[w_hit]))
            elif w_owner.size:
                w_world = x[w_owner] + np.einsum('nij,nj->ni', rotation[w_owner], w_local)
                probe = w_world - np.array([0.0, SLOP, 0.0])
                w_depth, w_normal = world_contacts(grid, probe, w_world, centres=x[w_owner])
                w_hit = (w_depth > 0.0) & (w_normal[:, 1] > 0.5)
                w_depth = np.maximum(w_depth - SLOP * w_normal[:, 1], 0.0)
                if w_hit.any():
                    body = np.concatenate((body, w_owner[w_hit]))
                    other = np.concatenate((other, np.full(int(w_hit.sum()), -1)))
                    point = np.concatenate((point, w_world[w_hit]))
                    nrm = np.concatenate((nrm, w_normal[w_hit]))
                    dep = np.concatenate((dep, w_depth[w_hit]))

    # Each normal along both its bodies' own ups: which of two rests on the
    # other is the one whose gravity presses it into the other.
    along = None if up is None else np.stack(
        (_dot(nrm, up[body]), _dot(nrm, up[np.where(other >= 0, other, body)])), axis=1)
    speed = _solve(bodies, rotation, body, other, point, nrm, along)
    dep = _separate(bodies, rotation, body, other, point, nrm, dep, along)
    return Contacts(body, other, point, nrm, speed, dep)


def _balls_met(kind, half, x, v, body, other, normal, h, up=None):
    """*normal* with each contact between two balls turned to the way they
    met: along the line between their centres when they first touched, not
    now. Found a step's move into each other, that line has turned toward
    the side they pass on, and a ball met off centre was sent off wider than
    it is hit (53 degrees out at 40 off a 50-wide pair's line, not 63).
    Taken back along their speed toward each other, at most this substep
    (*h*): ones resting together are as they are."""
    both = (kind[body] == SPHERE) & (kind[other] == SPHERE)
    if not both.any():
        return normal
    i = np.flatnonzero(both)
    a, b = body[i], other[i]
    reach = half[a].max(axis=1) + half[b].max(axis=1)
    d = x[a] - x[b]
    vr = v[a] - v[b]
    speed2 = np.einsum('ij,ij->i', vr, vr)
    along = np.einsum('ij,ij->i', d, vr)
    inside = np.einsum('ij,ij->i', d, d) - reach * reach
    with np.errstate(invalid='ignore', divide='ignore'):
        back = (along + np.sqrt(np.maximum(along * along - speed2 * inside, 0.0))) / speed2
    if np.ndim(h):                      # each body's own substep (_substep)
        h = np.maximum(h[a], h[b])
    back = np.where((speed2 > 1e-9) & (inside < 0.0) & np.isfinite(back),
                    np.clip(back, 0.0, h), 0.0)
    met = d - vr * back[:, None]
    length = np.linalg.norm(met, axis=1)
    ok = length > 1e-9
    normal = normal.copy()
    normal[i[ok]] = met[ok] / length[ok, None]
    # One placed dead on top of another balances there for ever, as no real
    # ball does: the least lean (BALL_LEAN), whichever way where they are
    # says, and it rolls off.
    n = normal[i]
    if up is not None:                  # on top along its own up (zero-g: none)
        u = up[body[i]]
        ny = _dot(n, u)
        level = (np.linalg.norm(n - u * ny[:, None], axis=1) < BALL_LEAN) & (np.abs(ny) > 0.5)
        if level.any():
            k, uk = i[level], u[level]
            at = x[np.where(ny[level] > 0.0, other[k], body[k])]
            t1, t2 = _across(uk)
            angle = (np.sin(_dot(at, t1) * 12.9898 + _dot(at, t2) * 78.233)
                     * 43758.5453) % 1.0 * 2.0 * np.pi
            normal[k] = ((np.cos(angle) * BALL_LEAN)[:, None] * t1
                         + (np.sin(angle) * BALL_LEAN)[:, None] * t2
                         + (np.sign(ny[level]) * np.sqrt(1.0 - BALL_LEAN ** 2))[:, None] * uk)
        return normal
    level = np.hypot(n[:, 0], n[:, 2]) < BALL_LEAN
    if level.any():
        k = i[level]
        at = x[np.where(n[level, 1] > 0.0, other[k], body[k])]
        angle = (np.sin(at[:, 0] * 12.9898 + at[:, 2] * 78.233) * 43758.5453) % 1.0 * 2.0 * np.pi
        up = np.sign(n[level, 1])
        normal[k] = np.stack((np.cos(angle) * BALL_LEAN, up * np.sqrt(1.0 - BALL_LEAN ** 2),
                              np.sin(angle) * BALL_LEAN), axis=1)
    return normal


def _tangent(kind, half, x, rotation, owner, local, point, normal, depth):
    """``(point, depth, keep)``: a round shape's points against the world,
    met where the surface touches it. Its points are a polygon (a rim's,
    turned so one is straight down; a ball's, a few directions); on a slope
    the circle touches it off that point, and a contact left on the polygon
    would hold the shape as a face does, not roll it. So each is moved to
    the shape's furthest point against the surface's normal, as deep as that
    is (the surface taken flat there), and one is kept per rim (or ball) and
    surface."""
    k = kind[owner]
    round_ = (k == SPHERE) | (k == CYLINDER)
    keep = np.ones(len(owner), dtype=bool)
    if not round_.any():
        return point, depth, keep
    point, depth = point.copy(), depth.copy()
    r = np.flatnonzero(round_)
    o, n = owner[r], normal[r]
    R = rotation[o]
    n_local = np.einsum('nji,nj->ni', R, -n)                   # into the surface
    ball = kind[o] == SPHERE
    radius = np.where(ball, half[o].max(axis=1), half[o, 0])
    # A cylinder: on the rim the point is on, out across it toward the surface.
    across = n_local.copy()
    across[:, 1] = np.where(ball, across[:, 1], 0.0)
    width = np.linalg.norm(across, axis=1)
    side = (width > 1e-3) & (ball | (np.abs(n_local[:, 1]) < 0.999))
    best = np.zeros_like(n_local)
    best[side] = across[side] / width[side, None] * radius[side, None]
    best[:, 1] += np.where(ball, 0.0, np.sign(local[r, 1]) * half[o, 1])
    moved = side
    if not moved.any():
        return point, depth, keep
    to = x[o] + np.einsum('nij,nj->ni', R, best)
    gain = np.einsum('nj,nj->n', point[r] - to, n)
    deeper = moved & (gain > -EDGE)
    i = r[deeper]
    point[i] = to[deeper]
    depth[i] = depth[i] + np.maximum(gain[deeper], 0.0)
    # One a rim (or ball) and surface: the deepest.
    rim = np.where(ball, 0, np.sign(local[r, 1]))[deeper]
    face = np.round(normal[i] * 64.0)
    key = np.concatenate((owner[i][:, None], rim[:, None], face), axis=1)
    order = np.lexsort((-depth[i],) + tuple(key.T[::-1]))
    sorted_key = key[order]
    first = np.r_[True, np.any(sorted_key[1:] != sorted_key[:-1], axis=1)]
    keep[i[order[~first]]] = False
    return point, depth, keep


def _world_ledges(grid, kind, x, owner, world, before, depth, normal):
    """``(body, point, normal, depth)``: the contacts where a body's edge
    goes over the edge of a floor (:data:`LEDGE_STEPS`), or None."""
    if not owner.size:
        return None
    starts = np.flatnonzero(np.r_[True, owner[1:] != owner[:-1]])
    ea, eb = _edges(kind[owner[starts]], starts)
    floor = (depth > 0.0) & (normal[:, 1] > 0.5)

    def meets(points, rows):
        dd, nn = world_contacts(grid, points, points, centres=x[owner[rows]])
        return (dd > 0.0) & (nn[:, 1] > 0.5)

    a, b = _ledge_edges(ea, eb, floor, depth <= 0.0, world, normal, meets)
    if not a.size:
        return None
    d, d_before, centres = world[b] - world[a], before[b] - before[a], x[owner[a]]

    def test(t):
        dd, nn = world_contacts(grid, world[a] + d * t[:, None],
                                before[a] + d_before * t[:, None], centres=centres)
        return (dd > 0.0) & (nn[:, 1] > 0.5), dd, nn

    t, dd, nn = _ledge(test, len(a))
    keep = (t > 0.0) & (dd >= LEDGE_DEPTH * depth[a])
    if not keep.any():
        return None
    return (owner[a][keep], world[a][keep] + d[keep] * t[keep, None], nn[keep], dd[keep])


def _world_edges(grid, kind, half, x, rotation, bodies_in):
    """``(body, point, normal, depth)``: where an edge of a world box runs
    through one of *bodies_in* (a post or a block's corner in a body's face,
    which none of the body's own points is in), or None.

    The stretch of the edge inside the body is met at its middle, pushed out
    through the body's face nearest it."""
    if grid is None or not bodies_in.size:
        return None
    reach = np.linalg.norm(half[bodies_in], axis=1)[:, None]
    query, row, rows = grid.box_pairs(x[bodies_in] - reach, x[bodies_in] + reach, passes=PASS_PROPS)
    if not len(query):
        return None
    # An edge is where two of a box's faces meet, so one can be in a body
    # only where the body's bounds take in a face of the box on two axes: a
    # floor a body rests on (its top alone) has none in it.
    centre, r = x[bodies_in][query], reach[query]
    lo, hi = rows.lo[row], rows.hi[row]
    faces = (((centre - r <= lo) & (lo <= centre + r))
             | ((centre - r <= hi) & (hi <= centre + r))).sum(axis=1)
    flat = ~rows.shaped[row] & (faces >= 2)
    query, row = query[flat], row[flat]
    if not len(query):
        return None
    if len(query) < EDGES_VECTOR_FROM:
        return _world_edges_small(grid, kind, half, x, rotation, bodies_in, query, row, rows)
    # Once each: a box in several of the grid's cells is found in each.
    pair = np.unique(np.stack((query, row), axis=1), axis=0)
    query, row = pair[:, 0], pair[:, 1]
    who = bodies_in[query]
    lo, hi = rows.lo[row], rows.hi[row]
    # The box's twelve edges, each of every pair.
    pick = np.stack((lo, hi), axis=1)                       # (p, 2, 3)
    corners = pick[:, _CUBE_CORNERS, np.arange(3)]          # (p, 8, 3)
    start = corners[:, _CUBE_EDGES[:, 0]].reshape(-1, 3)
    end = corners[:, _CUBE_EDGES[:, 1]].reshape(-1, 3)
    out_of = np.tile(_CUBE_EDGE_OUT, (len(who), 1))
    who = np.repeat(who, len(_CUBE_EDGES))
    R = rotation[who]
    a = np.einsum('nji,nj->ni', R, start - x[who])          # into the body's frame
    d = np.einsum('nji,nj->ni', R, end - start)
    k, h = kind[who], half[who]
    bound = np.where((k == SPHERE)[:, None], h.max(axis=1)[:, None], h)
    bound = np.where((k == CYLINDER)[:, None], h[:, (0, 1, 0)], bound)
    # Clipped to the shape's bounding box.
    with np.errstate(divide='ignore', invalid='ignore'):
        t_lo = (-bound - a) / d
        t_hi = (bound - a) / d
    still = np.abs(d) < 1e-9
    enter = np.where(still, np.where(np.abs(a) < bound, -np.inf, np.inf), np.minimum(t_lo, t_hi))
    leave = np.where(still, np.where(np.abs(a) < bound, np.inf, -np.inf), np.maximum(t_lo, t_hi))
    t0 = np.maximum(enter.max(axis=1), 0.0)
    t1 = np.minimum(leave.min(axis=1), 1.0)
    keep = t1 > t0
    if not keep.any():
        return None
    who, R, k, h, a, d, out_of = (who[keep], R[keep], k[keep], h[keep], a[keep], d[keep],
                                  out_of[keep])
    t0, t1 = t0[keep], t1[keep]
    m = a + d * ((t0 + t1) * 0.5)[:, None]                  # the middle inside
    n = len(m)
    idx = np.arange(n)
    # Box: out through the face nearest.
    gaps = h - np.abs(m)
    axis = np.argmin(gaps, axis=1)
    depth = gaps[idx, axis]
    out = np.zeros((n, 3))
    out[idx, axis] = np.where(m[idx, axis] >= -_TIE, 1.0, -1.0)
    # Cylinder: through its round side or an end.
    radial = np.hypot(m[:, 0], m[:, 2])
    side = h[:, 0] - radial
    cap = h[:, 1] - np.abs(m[:, 1])
    cyl = k == CYLINDER
    by_side = cyl & (side < cap)
    by_cap = cyl & ~by_side
    depth = np.where(by_side, side, np.where(by_cap, cap, depth))
    ring = np.stack((m[:, 0], np.zeros(n), m[:, 2]), axis=1) / np.maximum(radial, 1e-9)[:, None]
    out = np.where(by_side[:, None], ring, out)
    out = np.where(by_cap[:, None], np.stack((np.zeros(n), np.where(m[:, 1] < -_TIE, -1.0, 1.0),
                                              np.zeros(n)), axis=1), out)
    # Sphere: straight out from its centre.
    ball = k == SPHERE
    span = np.linalg.norm(m, axis=1)
    depth = np.where(ball, h.max(axis=1) - span, depth)
    out = np.where(ball[:, None], m / np.maximum(span, 1e-9)[:, None], out)
    inside = depth > EDGE
    if not inside.any():
        return None
    R, who, m, out, depth = R[inside], who[inside], m[inside], out[inside], depth[inside]
    a, d, t0, t1 = a[inside], d[inside], t0[inside], t1[inside]
    out_of = out_of[inside]
    point = x[who] + np.einsum('nij,nj->ni', R, m)
    # A floor's top edge no higher in a body than a floor it rests on is
    # (the joint between two slabs it slides over) holds nothing up that the
    # floor does not, and would trip it; so too a ceiling's lower edge.
    reach = _extent(kind[who], half[who], R, np.tile(_UP, (len(who), 1)))
    above_foot = point[:, 1] - (x[who, 1] - reach)
    below_head = (x[who, 1] + reach) - point[:, 1]
    resting = (((out_of[:, 1] > 0.0) & (above_foot <= 2.0 * SLOP + EDGE))
               | ((out_of[:, 1] < 0.0) & (below_head <= 2.0 * SLOP + EDGE)))
    probe = point + out_of * SEAM
    exposed = ~resting & (world_contacts(grid, probe, probe)[0] <= 0.0)
    if not exposed.any():
        return None
    R, who, out, depth = R[exposed], who[exposed], out[exposed], depth[exposed]
    a, d, t0, t1 = a[exposed], d[exposed], t0[exposed], t1[exposed]
    # An edge across a face holds it along a line: met at two points on
    # it, a quarter of the way in from each end, as deep as its middle.
    span = (t1 - t0)[:, None]
    ends = np.concatenate((a + d * (t0[:, None] + span * 0.25),
                           a + d * (t0[:, None] + span * 0.75)))
    R, who = np.concatenate((R, R)), np.concatenate((who, who))
    point = x[who] + np.einsum('nij,nj->ni', R, ends)
    normal = -np.einsum('nij,nj->ni', R, np.concatenate((out, out)))
    return who, point, normal, np.concatenate((depth, depth))


#: (body, box) pairs from which :func:`_world_edges` runs on NumPy; below
#: it, a Python loop (:func:`_world_edges_small`). The NumPy path is some
#: hundred calls, a fixed cost however few the edges; a pair is twelve
#: edges, a few microseconds each in the loop. Both give the same contacts
#: (tests/physics/test_soma_small_n.py). Measured on the development
#: container (a box among a ring of posts it touches, microseconds a call;
#: both include the grid's broad phase and one probe of the world):
#:
#: =====  ====  =====
#: pairs  loop  NumPy
#: =====  ====  =====
#: 1       240    469
#: 4       414    628
#: 8       590    593
#: 16      770    708
#: =====  ====  =====
EDGES_VECTOR_FROM = 10


def _world_edges_small(grid, kind, half, x, rotation, bodies_in, query, row, rows):
    """:func:`_world_edges` from its broad phase on, as a Python loop for a
    few (body, box) pairs: the same edges, in the same order, met the same
    way."""
    inf = math.inf
    lo_all, hi_all = rows.lo, rows.hi
    who_all = bodies_in.tolist()
    found = []                                        # (who, R, m, out, depth, a, d, t0, t1, out_of)
    for q, r in sorted(set(zip(query.tolist(), row.tolist()))):
        who = who_all[q]
        lo, hi = lo_all[r].tolist(), hi_all[r].tolist()
        corners = [[(lo, hi)[c[i]][i] for i in (0, 1, 2)] for c in _CUBE_CORNERS_LIST]
        R = rotation[who].tolist()
        c = x[who].tolist()
        k = int(kind[who])
        h = half[who].tolist()
        hmax = max(h)
        bound = [hmax] * 3 if k == SPHERE else ([h[0], h[1], h[0]] if k == CYLINDER else h)
        reach2 = h[0] * h[0] + h[1] * h[1] + h[2] * h[2]
        for (i0, i1), out_of, (i, j) in zip(_CUBE_EDGES_LIST, _CUBE_EDGE_OUT_LIST,
                                            _CUBE_EDGE_ACROSS):
            s, e = corners[i0], corners[i1]
            # Along one axis at two fixed coordinates: out of the body's
            # reach across those two, it is nowhere in it.
            if (s[i] - c[i]) ** 2 + (s[j] - c[j]) ** 2 > reach2:
                continue
            rel = [s[0] - c[0], s[1] - c[1], s[2] - c[2]]
            run = [e[0] - s[0], e[1] - s[1], e[2] - s[2]]
            a = [R[0][i] * rel[0] + R[1][i] * rel[1] + R[2][i] * rel[2] for i in (0, 1, 2)]
            d = [R[0][i] * run[0] + R[1][i] * run[1] + R[2][i] * run[2] for i in (0, 1, 2)]
            enter, leave = -inf, inf
            for i in (0, 1, 2):
                if abs(d[i]) < 1e-9:
                    inside = abs(a[i]) < bound[i]
                    lo_t, hi_t = (-inf, inf) if inside else (inf, -inf)
                else:
                    t_lo, t_hi = (-bound[i] - a[i]) / d[i], (bound[i] - a[i]) / d[i]
                    lo_t, hi_t = min(t_lo, t_hi), max(t_lo, t_hi)
                enter, leave = max(enter, lo_t), min(leave, hi_t)
            t0, t1 = max(enter, 0.0), min(leave, 1.0)
            if not t1 > t0:
                continue
            mid = (t0 + t1) * 0.5
            m = [a[0] + d[0] * mid, a[1] + d[1] * mid, a[2] + d[2] * mid]
            if k == SPHERE:
                span = math.sqrt(m[0] * m[0] + m[1] * m[1] + m[2] * m[2])
                depth = hmax - span
                out = [m[0] / max(span, 1e-9), m[1] / max(span, 1e-9), m[2] / max(span, 1e-9)]
            elif k == CYLINDER:
                radial = math.hypot(m[0], m[2])
                side, cap = h[0] - radial, h[1] - abs(m[1])
                if side < cap:
                    depth = side
                    out = [m[0] / max(radial, 1e-9), 0.0, m[2] / max(radial, 1e-9)]
                else:
                    depth = cap
                    out = [0.0, -1.0 if m[1] < -_TIE else 1.0, 0.0]
            else:
                gaps = [h[0] - abs(m[0]), h[1] - abs(m[1]), h[2] - abs(m[2])]
                axis = gaps.index(min(gaps))
                depth = gaps[axis]
                out = [0.0, 0.0, 0.0]
                out[axis] = 1.0 if m[axis] >= -_TIE else -1.0
            if not depth > EDGE:
                continue
            point = [c[i] + R[i][0] * m[0] + R[i][1] * m[1] + R[i][2] * m[2] for i in (0, 1, 2)]
            up = R[1]                                     # the world's up, in the body's frame
            if k == BOX:
                reach = abs(up[0]) * h[0] + abs(up[1]) * h[1] + abs(up[2]) * h[2]
            elif k == CYLINDER:
                along = abs(up[1])
                reach = h[1] * along + h[0] * math.sqrt(max(0.0, 1.0 - along * along))
            else:
                reach = hmax
            if ((out_of[1] > 0.0 and point[1] - (c[1] - reach) <= 2.0 * SLOP + EDGE)
                    or (out_of[1] < 0.0 and (c[1] + reach) - point[1] <= 2.0 * SLOP + EDGE)):
                continue                                  # resting on it, not tripped by it
            found.append((who, R, c, out, depth, a, d, t0, t1, out_of, point))
    if not found:
        return None
    probe = np.array([[f[10][i] + f[9][i] * SEAM for i in (0, 1, 2)] for f in found])
    exposed = (world_contacts(grid, probe, probe)[0] <= 0.0).tolist()
    found = [f for f, keep in zip(found, exposed) if keep]
    if not found:
        return None
    who, point, normal, depth = [], [], [], []
    for share in (0.25, 0.75):
        for b, R, c, out, dep, a, d, t0, t1, _, _ in found:
            t = t0 + (t1 - t0) * share
            end = [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
            who.append(b)
            point.append([c[i] + R[i][0] * end[0] + R[i][1] * end[1] + R[i][2] * end[2]
                          for i in (0, 1, 2)])
            normal.append([-(R[i][0] * out[0] + R[i][1] * out[1] + R[i][2] * out[2])
                           for i in (0, 1, 2)])
            depth.append(dep)
    return (np.array(who, dtype=np.int64), np.array(point), np.array(normal),
            np.array(depth))


def _closing(bodies, body, other, point, normal):
    """Normal speed of each contact's point on *body* relative to *other*
    (negative: closing)."""
    x, v, w = bodies.position, bodies.velocity, bodies.spin
    va = v[body] + _cross(w[body], point - x[body])
    o = np.maximum(other, 0)
    vb = np.where((other >= 0)[:, None], v[o] + _cross(w[o], point - x[o]), 0.0)
    return np.einsum('ij,ij->i', va - vb, normal)


def _share(body, o, has_b, n_bodies):
    """Each contact's share of its bodies: the contacts are solved together,
    so each pushes with a part of what it would alone (:data:`SHARE_POWER`)."""
    count = np.bincount(body, minlength=n_bodies) + np.bincount(o[has_b], minlength=n_bodies)
    most = np.maximum(count[body], np.where(has_b, count[o], 1))
    return 1.0 / np.maximum(most, 1) ** SHARE_POWER


def _alongs(normal, along):
    """``(own, other's)``: each contact's normal along its body's up and
    along the other body's, from *along* -- None (the world's up for both),
    one column (one up for both) or two (each its own)."""
    if along is None:
        return normal[:, 1], normal[:, 1]
    if np.ndim(along) == 2:
        return along[:, 0], along[:, 1]
    return along, along


def _stacked(normal, has_b, ball_a=False, ball_b=False, along=None):
    """Inverse-mass scales ``(a, b)`` for each contact: the lower of two
    stacked bodies counts as heavier (:data:`STACK_SCALE`). The normal points
    into *a*: up along *a*'s own up, so *a* rests on *b* and *b* is the
    lower; down along *b*'s own up, so *b* rests on *a* and *a* is. A ball
    below (*ball_a*, *ball_b*: which are) holds no stack up: what rolls off
    it pushes it away as hard as it is pushed. *along* (or None: the
    normal's y): each normal along its bodies' own ups (:func:`_alongs`)."""
    ny, nb = _alongs(normal, along)
    scale_a = np.where(has_b & (nb < -0.5) & ~np.asarray(ball_a), STACK_SCALE, 1.0)
    scale_b = np.where(has_b & (ny > 0.5) & ~np.asarray(ball_b), STACK_SCALE, 1.0)
    return scale_a, scale_b


def _solve(bodies, rotation, body, other, point, normal, along=None):
    """Apply the contact impulses; returns each contact's closing speed
    before them. *along* (or None: the world's up): each normal along its
    bodies' own ups (:func:`_alongs`), which says which of two stacked is
    the lower."""
    if len(body) < SOLVE_VECTOR_FROM:
        return _solve_small(bodies, rotation, body, other, point, normal, along)
    x, v, w = bodies.position, bodies.velocity, bodies.spin
    n_bodies = len(x)
    has_b = other >= 0
    o = np.maximum(other, 0)
    ball_a = bodies.kind[body] == SPHERE
    ball_b = has_b & (bodies.kind[o] == SPHERE)
    scale_a, scale_b = _stacked(normal, has_b, ball_a, ball_b, along)
    movable = bodies.awake & bodies.moves & ~bodies.fixed
    inv_m_a = np.where(movable[body], bodies.inv_mass[body], 0.0) * scale_a
    inv_m_b = np.where(has_b & movable[o], bodies.inv_mass[o], 0.0) * scale_b
    inv_i_a = np.where(movable[body][:, None], bodies.inv_moments[body], 0.0) * scale_a[:, None]
    inv_i_b = np.where((has_b & movable[o])[:, None], bodies.inv_moments[o], 0.0) * scale_b[:, None]
    ra = point - x[body]
    rb = np.where(has_b[:, None], point - x[o], 0.0)
    # A ball is met on its surface straight along the normal: what pushes
    # it goes through its centre, and only its friction turns it.
    if ball_a.any() or ball_b.any():
        radius = bodies.half.max(axis=1)
        on_a = x[body] - normal * radius[body][:, None]
        on_b = x[o] + normal * radius[o][:, None]
        ra = np.where(ball_a[:, None], on_a - x[body], ra)
        rb = np.where(ball_b[:, None], on_b - x[o], rb)
    rot_a, rot_b = rotation[body], rotation[o]

    # Two tangents for each normal.
    helper = np.where(np.abs(normal[:, 1:2]) < 0.9, _UP, np.array([1.0, 0.0, 0.0]))
    t1 = _cross(normal, helper)
    t1 /= np.linalg.norm(t1, axis=1, keepdims=True)
    t2 = _cross(normal, t1)

    # What a unit impulse along each direction does to each body's spin, and
    # the resulting effective mass: worked out once, used every pass.
    def response(d):
        spin_a = _inv_inertia_apply(rot_a, inv_i_a, _cross(ra, d))
        spin_b = _inv_inertia_apply(rot_b, inv_i_b, _cross(rb, d))
        k = (inv_m_a + inv_m_b + np.einsum('ij,ij->i', _cross(spin_a, ra), d)
             + np.einsum('ij,ij->i', _cross(spin_b, rb), d))
        return spin_a, spin_b, np.maximum(k, 1e-12)

    sa_n, sb_n, kn = response(normal)
    sa_1, sb_1, k1 = response(t1)
    sa_2, sb_2, k2 = response(t2)
    # Against the world a body slides by its own friction; two bodies by
    # the mean (geometric) of theirs.
    mu = np.where(has_b, np.sqrt(bodies.friction[body] * bodies.friction[o]),
                  bodies.friction[body])
    mu = np.where(has_b & ((bodies.kind[body] == SPHERE) | (bodies.kind[o] == SPHERE)),
                  mu * BALL_GRIP, mu)
    e = np.maximum(bodies.restitution[body], np.where(has_b, bodies.restitution[o], 0.0))

    def relative():
        rel = v[body] + _cross(w[body], ra)
        if has_b.any():
            rel -= np.where(has_b[:, None], v[o] + _cross(w[o], rb), 0.0)
        return rel

    closing = np.einsum('ij,ij->i', relative(), normal)
    target = np.where(closing < -BOUNCE_MIN, -e * closing, 0.0)
    share = _share(body, o, has_b, n_bodies)
    kn_share, k1_share, k2_share = share / kn, share / k1, share / k2
    b_rows = o[has_b]
    any_b = bool(b_rows.size)

    jn = np.zeros(len(body))
    jt1 = np.zeros(len(body))
    jt2 = np.zeros(len(body))
    for _ in range(ITERATIONS):
        rel = relative()
        vn = np.einsum('ij,ij->i', rel, normal)
        new = np.maximum(jn + (target - vn) * kn_share, 0.0)
        dn, jn = new - jn, new
        limit = mu * jn
        new1 = np.clip(jt1 - np.einsum('ij,ij->i', rel, t1) * k1_share, -limit, limit)
        new2 = np.clip(jt2 - np.einsum('ij,ij->i', rel, t2) * k2_share, -limit, limit)
        d1, d2, jt1, jt2 = new1 - jt1, new2 - jt2, new1, new2
        impulse = dn[:, None] * normal + d1[:, None] * t1 + d2[:, None] * t2
        v += _sum_by(body, impulse * inv_m_a[:, None], n_bodies)
        w += _sum_by(body, dn[:, None] * sa_n + d1[:, None] * sa_1 + d2[:, None] * sa_2,
                     n_bodies)
        if any_b:
            v -= _sum_by(b_rows, (impulse * inv_m_b[:, None])[has_b], n_bodies)
            w -= _sum_by(b_rows, (dn[:, None] * sb_n + d1[:, None] * sb_1
                                  + d2[:, None] * sb_2)[has_b], n_bodies)
    return closing


#: Contacts from which :func:`_solve` runs on NumPy; below it, a Python loop
#: (:func:`_solve_small`). NumPy pays a fixed cost a call, and a solve is
#: some sixty calls to set up and twenty passes of a dozen more, so for the
#: handful of contacts of a few bodies the loop is faster, by seven times
#: for one box on the floor; past some eighty contacts NumPy is. Both give
#: the same impulses (tests/physics/test_soma_small_n.py). Measured on the
#: development container (``python tools/bench_soma_small_n.py``: boxes on
#: a floor, microseconds a solve):
#:
#: ========  ====  =====
#: contacts  loop  NumPy
#: ========  ====  =====
#: 4          132    857
#: 32         475    996
#: 48         698   1075
#: 64         921   1110
#: 80        1136   1153
#: 96        1351   1184
#: 112       1565   1237
#: ========  ====  =====
SOLVE_VECTOR_FROM = 80


def _solve_small(bodies, rotation, body, other, point, normal, along=None):
    """:func:`_solve` as a Python loop, for few contacts: the same effective
    masses, shares and Jacobi passes (every contact from the same velocities,
    then summed per body in contact order)."""
    A0, B0 = body.tolist(), other.tolist()
    rows = sorted(set(A0) | {r for r in B0 if r >= 0})
    slot = {r: k for k, r in enumerate(rows)}
    A = [slot[r] for r in A0]
    B = [slot[r] if r >= 0 else -1 for r in B0]
    movable = (bodies.awake & bodies.moves & ~bodies.fixed)[rows].tolist()
    X = bodies.position[rows].tolist()
    V, W = bodies.velocity[rows].tolist(), bodies.spin[rows].tolist()
    inv_mass = bodies.inv_mass[rows].tolist()
    inv_moments = bodies.inv_moments[rows].tolist()
    friction = bodies.friction[rows].tolist()
    bounce = bodies.restitution[rows].tolist()
    ball = (bodies.kind[rows] == SPHERE).tolist()
    radius = bodies.half[rows].max(axis=1).tolist()
    R = rotation[rows].tolist()
    P, N = point.tolist(), normal.tolist()
    for c, (a, b) in enumerate(zip(A, B)):
        if b < 0 and ball[a]:
            # A ball is met on its surface straight along the normal (as
            # _solve): what pushes it goes through its centre.
            n, r = N[c], radius[a]
            P[c] = [X[a][0] - n[0] * r, X[a][1] - n[1] * r, X[a][2] - n[2] * r]
    count, size = len(A), len(rows)
    touching = [0] * size
    for a, b in zip(A, B):
        touching[a] += 1
        if b >= 0:
            touching[b] += 1
    if max(B) < 0:
        closing = _solve_world(A, movable, X, V, W, inv_mass, inv_moments,
                               friction, bounce, R, P, N, touching)
        bodies.velocity[rows] = V
        bodies.spin[rows] = W
        return np.array(closing, dtype=np.float64)

    def cross(p, q):
        return [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0]]

    def dot(p, q):
        return p[0] * q[0] + p[1] * q[1] + p[2] * q[2]

    def turn(m, inv, vec):                       # _inv_inertia_apply
        local = [(m[0][i] * vec[0] + m[1][i] * vec[1] + m[2][i] * vec[2]) * inv[i]
                 for i in (0, 1, 2)]
        return [m[i][0] * local[0] + m[i][1] * local[1] + m[i][2] * local[2]
                for i in (0, 1, 2)]

    zero = [0.0, 0.0, 0.0]
    RA, RB, T1, T2 = [], [], [], []
    SA, SB, K, IMA, IMB, MU, TARGET, CLOSING = [], [], [], [], [], [], [], []
    NY, NB = (None, None) if along is None else (a_.tolist() for a_ in _alongs(normal, along))
    for c in range(count):
        a, b, n, p = A[c], B[c], N[c], P[c]
        has_b = b >= 0
        ny = n[1] if NY is None else NY[c]
        nb = n[1] if NB is None else NB[c]
        scale_a = STACK_SCALE if has_b and nb < -0.5 and not ball[a] else 1.0
        scale_b = STACK_SCALE if has_b and ny > 0.5 and not ball[b] else 1.0
        ma = scale_a if movable[a] else 0.0
        mb = scale_b if has_b and movable[b] else 0.0
        ima, imb = inv_mass[a] * ma, (inv_mass[b] * mb if has_b else 0.0)
        iia = [i * ma for i in inv_moments[a]]
        iib = [i * mb for i in inv_moments[b]] if has_b else zero
        ra = [p[0] - X[a][0], p[1] - X[a][1], p[2] - X[a][2]]
        rb = [p[0] - X[b][0], p[1] - X[b][1], p[2] - X[b][2]] if has_b else zero
        if has_b and ball[a]:
            r = radius[a]
            on = [X[a][0] - n[0] * r, X[a][1] - n[1] * r, X[a][2] - n[2] * r]
            ra = [on[0] - X[a][0], on[1] - X[a][1], on[2] - X[a][2]]
        if has_b and ball[b]:
            r = radius[b]
            on = [X[b][0] + n[0] * r, X[b][1] + n[1] * r, X[b][2] + n[2] * r]
            rb = [on[0] - X[b][0], on[1] - X[b][1], on[2] - X[b][2]]
        rot_b = R[b] if has_b else R[a]
        t1 = cross(n, _UP_LIST if abs(n[1]) < 0.9 else _X_LIST)
        length = (t1[0] * t1[0] + t1[1] * t1[1] + t1[2] * t1[2]) ** 0.5
        t1 = [t1[0] / length, t1[1] / length, t1[2] / length]
        t2 = cross(n, t1)
        spins_a, spins_b, ks = [], [], []
        for d in (n, t1, t2):
            sa = turn(R[a], iia, cross(ra, d))
            k = ima + imb + dot(cross(sa, ra), d)
            if has_b:
                sb = turn(rot_b, iib, cross(rb, d))
                k += dot(cross(sb, rb), d)
            else:
                sb = zero                     # the world: nothing turns
                k += 0.0
            spins_a.append(sa)
            spins_b.append(sb)
            ks.append(k if k > 1e-12 else 1e-12)
        if has_b:
            mu = (friction[a] * friction[b]) ** 0.5
            if ball[a] or ball[b]:
                mu *= BALL_GRIP
            e = max(bounce[a], bounce[b])
            most = max(touching[a], touching[b])
        else:
            mu, e, most = friction[a], max(bounce[a], 0.0), touching[a]
        rel = [V[a][i] + w for i, w in enumerate(cross(W[a], ra))]
        if has_b:
            rel = [rel[i] - (V[b][i] + w) for i, w in enumerate(cross(W[b], rb))]
        closing = dot(rel, n)
        share = 1.0 / max(most, 1) ** SHARE_POWER
        RA.append(ra), RB.append(rb), T1.append(t1), T2.append(t2)
        SA.append(spins_a), SB.append(spins_b)
        K.append([share / k for k in ks])
        IMA.append(ima), IMB.append(imb), MU.append(mu), CLOSING.append(closing)
        TARGET.append(-e * closing if closing < -BOUNCE_MIN else 0.0)

    # Each contact flat: its bodies' slots (b -1 for the world), its arms,
    # directions, responses, shares, masses, friction and target.
    flat = []
    for c in range(count):
        n, u, t = N[c], T1[c], T2[c]
        (san, sa1, sa2), (sbn, sb1, sb2) = SA[c], SB[c]
        flat.append((A[c], B[c], *RA[c], *RB[c], *n, *u, *t, *san, *sa1, *sa2,
                     *sbn, *sb1, *sb2, *K[c], IMA[c], IMB[c], MU[c], TARGET[c]))
    V = [list(row) for row in V]
    W = [list(row) for row in W]
    jn, j1, j2 = [0.0] * count, [0.0] * count, [0.0] * count
    for _ in range(ITERATIONS):
        dva = [0.0] * (3 * size)
        dwa = [0.0] * (3 * size)
        dvb = [0.0] * (3 * size)
        dwb = [0.0] * (3 * size)
        for c, (a, b, rax, ray, raz, rbx, rby, rbz, nx, ny, nz, ux, uy, uz, tx, ty, tz,
                sanx, sany, sanz, sa1x, sa1y, sa1z, sa2x, sa2y, sa2z,
                sbnx, sbny, sbnz, sb1x, sb1y, sb1z, sb2x, sb2y, sb2z,
                kn, k1, k2, ima, imb, mu, target) in enumerate(flat):
            p, q = V[a], W[a]
            x = p[0] + (q[1] * raz - q[2] * ray)
            y = p[1] + (q[2] * rax - q[0] * raz)
            z = p[2] + (q[0] * ray - q[1] * rax)
            if b >= 0:
                p, q = V[b], W[b]
                x -= p[0] + (q[1] * rbz - q[2] * rby)
                y -= p[1] + (q[2] * rbx - q[0] * rbz)
                z -= p[2] + (q[0] * rby - q[1] * rbx)
            old = jn[c]
            new = old + (target - (x * nx + y * ny + z * nz)) * kn
            if new < 0.0:
                new = 0.0
            dn = new - old
            jn[c] = new
            limit = mu * new
            old = j1[c]
            new = old - (x * ux + y * uy + z * uz) * k1
            new = -limit if new < -limit else (limit if new > limit else new)
            d1 = new - old
            j1[c] = new
            old = j2[c]
            new = old - (x * tx + y * ty + z * tz) * k2
            new = -limit if new < -limit else (limit if new > limit else new)
            d2 = new - old
            j2[c] = new
            ix = dn * nx + d1 * ux + d2 * tx
            iy = dn * ny + d1 * uy + d2 * ty
            iz = dn * nz + d1 * uz + d2 * tz
            i = 3 * a
            dva[i] += ix * ima
            dva[i + 1] += iy * ima
            dva[i + 2] += iz * ima
            dwa[i] += dn * sanx + d1 * sa1x + d2 * sa2x
            dwa[i + 1] += dn * sany + d1 * sa1y + d2 * sa2y
            dwa[i + 2] += dn * sanz + d1 * sa1z + d2 * sa2z
            if b >= 0:
                i = 3 * b
                dvb[i] += ix * imb
                dvb[i + 1] += iy * imb
                dvb[i + 2] += iz * imb
                dwb[i] += dn * sbnx + d1 * sb1x + d2 * sb2x
                dwb[i + 1] += dn * sbny + d1 * sb1y + d2 * sb2y
                dwb[i + 2] += dn * sbnz + d1 * sb1z + d2 * sb2z
        for j in range(size):
            p, q, i = V[j], W[j], 3 * j
            p[0] = (p[0] + dva[i]) - dvb[i]
            p[1] = (p[1] + dva[i + 1]) - dvb[i + 1]
            p[2] = (p[2] + dva[i + 2]) - dvb[i + 2]
            q[0] = (q[0] + dwa[i]) - dwb[i]
            q[1] = (q[1] + dwa[i + 1]) - dwb[i + 1]
            q[2] = (q[2] + dwa[i + 2]) - dwb[i + 2]
    bodies.velocity[rows] = V
    bodies.spin[rows] = W
    return np.array(CLOSING, dtype=np.float64)


def _solve_world(A, movable, X, V, W, inv_mass, inv_moments, friction, bounce,
                 R, P, N, touching):
    """:func:`_solve_small` when every contact is with the world, written out
    in scalars. No contact then touches two bodies, so each body is solved on
    its own with its velocity and spin in locals. Every product and sum is
    the one :func:`_solve_small` makes, in the same order, so the answer is
    the same to the bit. ``V`` and ``W`` (the bodies' rows) are replaced in
    place; returns each contact's closing speed."""
    closing, mine = [], {}
    for c, a in enumerate(A):
        nx, ny, nz = N[c]
        px, py, pz = P[c]
        xa, m = X[a], R[a]
        ma = 1.0 if movable[a] else 0.0
        ima = inv_mass[a] * ma
        i0, i1, i2 = inv_moments[a]
        i0, i1, i2 = i0 * ma, i1 * ma, i2 * ma
        rax, ray, raz = px - xa[0], py - xa[1], pz - xa[2]
        # Tangents: n x up (or n x x when n is nearly up), then n x t1.
        if abs(ny) < 0.9:
            ux, uy, uz = ny * 0.0 - nz * 1.0, nz * 0.0 - nx * 0.0, nx * 1.0 - ny * 0.0
        else:
            ux, uy, uz = ny * 0.0 - nz * 0.0, nz * 1.0 - nx * 0.0, nx * 0.0 - ny * 1.0
        length = (ux * ux + uy * uy + uz * uz) ** 0.5
        ux, uy, uz = ux / length, uy / length, uz / length
        tx, ty, tz = ny * uz - nz * uy, nz * ux - nx * uz, nx * uy - ny * ux
        (m00, m01, m02), (m10, m11, m12), (m20, m21, m22) = m
        record = [rax, ray, raz, nx, ny, nz, ux, uy, uz, tx, ty, tz]
        ks = []
        for dx, dy, dz in ((nx, ny, nz), (ux, uy, uz), (tx, ty, tz)):
            cx, cy, cz = ray * dz - raz * dy, raz * dx - rax * dz, rax * dy - ray * dx
            l0 = (m00 * cx + m10 * cy + m20 * cz) * i0
            l1 = (m01 * cx + m11 * cy + m21 * cz) * i1
            l2 = (m02 * cx + m12 * cy + m22 * cz) * i2
            sx = m00 * l0 + m01 * l1 + m02 * l2
            sy = m10 * l0 + m11 * l1 + m12 * l2
            sz = m20 * l0 + m21 * l1 + m22 * l2
            k = ima + 0.0 + ((sy * raz - sz * ray) * dx + (sz * rax - sx * raz) * dy
                             + (sx * ray - sy * rax) * dz)
            ks.append(k if k > 1e-12 else 1e-12)
            record += (sx, sy, sz)
        va, wa = V[a], W[a]
        wx, wy, wz = wa
        speed = ((va[0] + (wy * raz - wz * ray)) * nx + (va[1] + (wz * rax - wx * raz)) * ny
                 + (va[2] + (wx * ray - wy * rax)) * nz)
        e = max(bounce[a], 0.0)
        share = 1.0 / max(touching[a], 1) ** SHARE_POWER
        record += (share / ks[0], share / ks[1], share / ks[2], ima, friction[a],
                   -e * speed if speed < -BOUNCE_MIN else 0.0, 0.0, 0.0, 0.0)
        closing.append(speed)
        mine.setdefault(a, []).append(record)
    for a, contacts in mine.items():
        vx, vy, vz = V[a]
        wx, wy, wz = W[a]
        for _ in range(ITERATIONS):
            dvx = dvy = dvz = dwx = dwy = dwz = 0.0
            for c in contacts:
                (rax, ray, raz, nx, ny, nz, ux, uy, uz, tx, ty, tz,
                 sanx, sany, sanz, sa1x, sa1y, sa1z, sa2x, sa2y, sa2z,
                 kn, k1, k2, ima, mu, target, jn, j1, j2) = c
                x = vx + (wy * raz - wz * ray)
                y = vy + (wz * rax - wx * raz)
                z = vz + (wx * ray - wy * rax)
                new = jn + (target - (x * nx + y * ny + z * nz)) * kn
                if new < 0.0:
                    new = 0.0
                dn = new - jn
                c[27] = new
                limit = mu * new
                new = j1 - (x * ux + y * uy + z * uz) * k1
                new = -limit if new < -limit else (limit if new > limit else new)
                d1 = new - j1
                c[28] = new
                new = j2 - (x * tx + y * ty + z * tz) * k2
                new = -limit if new < -limit else (limit if new > limit else new)
                d2 = new - j2
                c[29] = new
                dvx += (dn * nx + d1 * ux + d2 * tx) * ima
                dvy += (dn * ny + d1 * uy + d2 * ty) * ima
                dvz += (dn * nz + d1 * uz + d2 * tz) * ima
                dwx += dn * sanx + d1 * sa1x + d2 * sa2x
                dwy += dn * sany + d1 * sa1y + d2 * sa2y
                dwz += dn * sanz + d1 * sa1z + d2 * sa2z
            vx, vy, vz = vx + dvx, vy + dvy, vz + dvz
            wx, wy, wz = wx + dwx, wy + dwy, wz + dwz
        V[a] = [vx, vy, vz]
        W[a] = [wx, wy, wz]
    return closing


def _separate(bodies, rotation, body, other, point, normal, depth, along=None):
    """Move bodies out of what they are still inside, past :data:`SLOP`:
    position only, so nothing is launched. A few passes, each contact's
    depth updated by how far its two bodies have moved apart. Then a body
    meeting the world at points unequally deep is turned a little toward
    level (:func:`_level`). Returns each contact's depth left. *along*
    (or None: the world's up): each normal along its bodies' own ups
    (:func:`_alongs`)."""
    if len(body) < SEPARATE_VECTOR_FROM:
        return _separate_small(bodies, rotation, body, other, point, normal, depth, along)
    n_bodies = len(bodies.position)
    has_b = other >= 0
    o = np.maximum(other, 0)
    movable = bodies.awake & bodies.moves & ~bodies.fixed
    scale_a, scale_b = _stacked(normal, has_b, bodies.kind[body] == SPHERE,
                                has_b & (bodies.kind[o] == SPHERE), along)
    ia = np.where(movable[body], bodies.inv_mass[body], 0.0) * scale_a
    ib = np.where(has_b & movable[o], bodies.inv_mass[o], 0.0) * scale_b
    total = np.maximum(ia + ib, 1e-12)
    share = _share(body, o, has_b, n_bodies)
    shift = np.zeros((n_bodies, 3))

    def apart():
        return np.einsum('ij,ij->i', shift[body] - np.where(has_b[:, None], shift[o], 0.0),
                         normal)

    if (depth > SLOP).any():
        for _ in range(SEPARATION_PASSES):
            excess = np.maximum(depth - apart() - SLOP, 0.0)
            if not excess.any():
                break
            move = (SEPARATION * excess * share / total)[:, None] * normal
            shift += _sum_by(body, move * ia[:, None], n_bodies)
            if has_b.any():
                shift -= _sum_by(o[has_b], move[has_b] * ib[has_b, None], n_bodies)
        bodies.position += shift
    left = depth - apart()
    # Levelled against what holds it up: the world, or the body under it.
    ny, nb = _alongs(normal, along)
    upper_a = has_b & (ny > 0.5)
    upper_b = has_b & (nb < -0.5) & movable[o]
    on = (~has_b | upper_a) & movable[body]
    _level(bodies, rotation,
           np.concatenate((body[on], o[upper_b])),
           np.concatenate((point[on], point[upper_b])),
           np.concatenate((normal[on], -normal[upper_b])),
           np.concatenate((left[on], left[upper_b])),
           None)
    return left


#: Contacts from which :func:`_separate` runs on NumPy; below it, a Python
#: loop (:func:`_separate_small`). The NumPy path's arrays are the size of
#: every body in the world, so for a few contacts the loop wins by more the
#: more bodies there are. Both give the same positions and orientations
#: (tests/physics/test_soma_small_n.py). Measured on the development
#: container (one awake body's contacts, tiled to each count and deep
#: enough to be pushed apart; microseconds a call, among 1 and 4096 bodies):
#:
#: ========  ====  ==========  ============
#: contacts  loop  NumPy (1)   NumPy (4096)
#: ========  ====  ==========  ============
#: 4           91         238           362
#: 16          86         189           338
#: 32         161         229           357
#: 48         206         252           430
#: 64         260         244           379
#: ========  ====  ==========  ============
SEPARATE_VECTOR_FROM = 56


def _separate_small(bodies, rotation, body, other, point, normal, depth, along=None):
    """:func:`_separate` and its :func:`_level` as a Python loop, for few
    contacts: the same passes, sums per body in contact order, and turns."""
    A0, B0 = body.tolist(), other.tolist()
    rows = sorted(set(A0) | {r for r in B0 if r >= 0})
    slot = {r: k for k, r in enumerate(rows)}
    A = [slot[r] for r in A0]
    B = [slot[r] if r >= 0 else -1 for r in B0]
    movable = (bodies.awake & bodies.moves & ~bodies.fixed)[rows].tolist()
    inv_mass = bodies.inv_mass[rows].tolist()
    ball = (bodies.kind[rows] == SPHERE).tolist()
    N, D = normal.tolist(), depth.tolist()
    count, size = len(A), len(rows)
    touching = [0] * size
    for a, b in zip(A, B):
        touching[a] += 1
        if b >= 0:
            touching[b] += 1
    IA, IB, MOVE = [], [], []
    NY, NB = (None, None) if along is None else (a_.tolist() for a_ in _alongs(normal, along))
    for c in range(count):
        a, b, n = A[c], B[c], N[c]
        has_b = b >= 0
        ny = n[1] if NY is None else NY[c]
        nb = n[1] if NB is None else NB[c]
        scale_a = STACK_SCALE if has_b and nb < -0.5 and not ball[a] else 1.0
        scale_b = STACK_SCALE if has_b and ny > 0.5 and not ball[b] else 1.0
        ia = (inv_mass[a] if movable[a] else 0.0) * scale_a
        ib = (inv_mass[b] if has_b and movable[b] else 0.0) * scale_b
        total = ia + ib
        most = max(touching[a], touching[b]) if has_b else touching[a]
        IA.append(ia)
        IB.append(ib)
        MOVE.append(SEPARATION * (1.0 / max(most, 1) ** SHARE_POWER)
                    / (total if total > 1e-12 else 1e-12))
    shift = [[0.0, 0.0, 0.0] for _ in rows]

    def apart(c):
        p, n, b = shift[A[c]], N[c], B[c]
        if b >= 0:
            q = shift[b]
            return (p[0] - q[0]) * n[0] + (p[1] - q[1]) * n[1] + (p[2] - q[2]) * n[2]
        return p[0] * n[0] + p[1] * n[1] + p[2] * n[2]

    if any(d > SLOP for d in D):
        for _ in range(SEPARATION_PASSES):
            excess = [max(D[c] - apart(c) - SLOP, 0.0) for c in range(count)]
            if not any(excess):
                break
            sa = [[0.0, 0.0, 0.0] for _ in rows]
            sb = [[0.0, 0.0, 0.0] for _ in rows]
            for c in range(count):
                if not excess[c]:
                    continue
                n, m, b = N[c], excess[c] * MOVE[c], B[c]
                move = (m * n[0], m * n[1], m * n[2])
                t, ia = sa[A[c]], IA[c]
                t[0] += move[0] * ia
                t[1] += move[1] * ia
                t[2] += move[2] * ia
                if b >= 0:
                    t, ib = sb[b], IB[c]
                    t[0] += move[0] * ib
                    t[1] += move[1] * ib
                    t[2] += move[2] * ib
            for j in range(size):
                p = shift[j]
                p[0] = (p[0] + sa[j][0]) - sb[j][0]
                p[1] = (p[1] + sa[j][1]) - sb[j][1]
                p[2] = (p[2] + sa[j][2]) - sb[j][2]
        moved = [j for j in range(size) if shift[j] != [0.0, 0.0, 0.0]]
        if moved:
            bodies.position[[rows[j] for j in moved]] += np.array([shift[j] for j in moved])
    left = [D[c] - apart(c) for c in range(count)]

    # _level: against what holds it up, the world or the body under it.
    held, P = [], point.tolist()
    for c in range(count):
        a, b, n = A[c], B[c], N[c]
        if (b < 0 or (n[1] if NY is None else NY[c]) > 0.5) and movable[a]:
            held.append((a, P[c], n, left[c]))
    for c in range(count):
        b, n = B[c], N[c]
        if b >= 0 and (n[1] if NB is None else NB[c]) < -0.5 and movable[b]:
            held.append((b, P[c], [-n[0], -n[1], -n[2]], left[c]))
    if len(held) < 2:
        return np.array(left, dtype=np.float64)
    many = [0] * size
    for j, _, _, _ in held:
        many[j] += 1
    held = [h for h in held if many[h[0]] >= 2]
    if not held:
        return np.array(left, dtype=np.float64)
    total = [0.0] * size
    for j, _, _, d in held:
        total[j] += d
    mean = [total[j] / max(many[j], 1) for j in range(size)]
    X = bodies.position[rows].tolist()
    R = rotation[rows].tolist()
    inv_moments = bodies.inv_moments[rows].tolist()
    angle = [[0.0, 0.0, 0.0] for _ in rows]
    for j, p, n, d in held:
        x = X[j]
        arm = [p[0] - x[0], p[1] - x[1], p[2] - x[2]]
        vec = [arm[1] * n[2] - arm[2] * n[1], arm[2] * n[0] - arm[0] * n[2],
               arm[0] * n[1] - arm[1] * n[0]]
        m, inv = R[j], inv_moments[j]
        local = [(m[0][i] * vec[0] + m[1][i] * vec[1] + m[2][i] * vec[2]) * inv[i]
                 for i in (0, 1, 2)]
        turn_ = [m[i][0] * local[0] + m[i][1] * local[1] + m[i][2] * local[2] for i in (0, 1, 2)]
        k = ((turn_[1] * arm[2] - turn_[2] * arm[1]) * n[0]
             + (turn_[2] * arm[0] - turn_[0] * arm[2]) * n[1]
             + (turn_[0] * arm[1] - turn_[1] * arm[0]) * n[2])
        step = (LEVEL * (d - mean[j]) / max(k, 1e-9) if k > 1e-9 else 0.0) / many[j]
        a = angle[j]
        a[0] += turn_[0] * step
        a[1] += turn_[1] * step
        a[2] += turn_[2] * step
    turned = [j for j in range(size) if angle[j] != [0.0, 0.0, 0.0]]
    if turned:
        index = [rows[j] for j in turned]
        bodies.orientation[index] = turn(bodies.orientation[index],
                                         np.array([angle[j] for j in turned]), 1.0)
    return np.array(left, dtype=np.float64)


#: Share of the difference in depth between a body's contacts with the
#: world that :func:`_level` turns away each step.
LEVEL = 0.5


def _level(bodies, rotation, body, point, normal, depth, mask):
    """Turn each body a little toward meeting the world equally deep at all
    its points. The slop a resting contact keeps would otherwise hold a box
    up a degree or two out of level, on all four corners. Only the
    differences turn it: nothing is lifted or launched."""
    if mask is not None:
        body, point, normal, depth = body[mask], point[mask], normal[mask], depth[mask]
    if len(body) < 2:
        return
    n_bodies = len(bodies.position)
    count = np.bincount(body, minlength=n_bodies)
    several = count[body] >= 2
    if not several.any():
        return
    body, point, normal, depth = body[several], point[several], normal[several], depth[several]
    mean = np.bincount(body, weights=depth, minlength=n_bodies) / np.maximum(count, 1)
    deviation = depth - mean[body]
    arm = point - bodies.position[body]
    turn_ = _inv_inertia_apply(rotation[body], bodies.inv_moments[body], _cross(arm, normal))
    k = np.einsum('ij,ij->i', _cross(turn_, arm), normal)
    useful = k > 1e-9
    if not useful.any():
        return
    step = np.where(useful, LEVEL * deviation / np.maximum(k, 1e-9), 0.0) / count[body]
    angle = _sum_by(body, turn_ * step[:, None], n_bodies)
    turned = np.flatnonzero(np.any(angle != 0.0, axis=1))
    if turned.size:
        bodies.orientation[turned] = turn(bodies.orientation[turned], angle[turned], 1.0)


def _rest(bodies, rows, contacts, dt, grid=None, up=None, pull=None):
    """Put bodies that are slow, spinning slowly and held up to sleep.
    *up* and *pull* (or None: the world's gravity) are each body's own up
    and gravity's strength (:func:`_ups`)."""
    v, w = bodies.velocity[rows], bodies.spin[rows]
    slow = ((np.linalg.norm(v, axis=1) < REST_SPEED)
            & (np.linalg.norm(w, axis=1) < REST_SPIN))
    held = np.zeros(len(rows), dtype=bool)
    if up is not None:
        slow, held = _held_own(bodies, rows, contacts, up, pull, v, w, slow)
    elif contacts is not None and contacts.body.size:
        n_bodies = len(bodies.position)
        above = contacts.other >= 0
        # A ball holds nothing round up: one on another rolls off it.
        balls = above & (bodies.kind[contacts.body] == SPHERE) & (
            bodies.kind[np.maximum(contacts.other, 0)] == SPHERE)
        under = (contacts.normal[:, 1] > 0.5) & ~balls
        support = np.bincount(contacts.body[under], minlength=n_bodies)
        support += np.bincount(contacts.other[above & ~balls & (contacts.normal[:, 1] < -0.5)],
                               minlength=n_bodies)
        need = REST_CONTACTS[bodies.kind[rows]]
        # Balanced: its centre over what holds it up (not tipped on a rim).
        down = above & ~balls & (contacts.normal[:, 1] < -0.5)
        held = (support[rows] >= need) & _balanced(
            bodies, np.concatenate((contacts.body[under], contacts.other[down])),
            np.concatenate((contacts.point[under], contacts.point[down])))[rows]
        # Or leaning: on something, and against something else (a wall).
        side = np.abs(contacts.normal[:, 1]) <= 0.5
        sides = (np.bincount(contacts.body[side], minlength=n_bodies)
                 + np.bincount(contacts.other[above & side], minlength=n_bodies))
        touching = (np.bincount(contacts.body, minlength=n_bodies)
                    + np.bincount(contacts.other[above], minlength=n_bodies))
        held |= (support[rows] >= 1) & (sides[rows] >= 1) & (touching[rows] >= need)
    # One that does not fall needs nothing under it to rest.
    held |= ~bodies.falls[rows]
    still = np.where(slow & held, bodies.still[rows] + dt, 0.0)
    bodies.still[rows] = still
    sleep = rows[still >= REST_TIME]
    if sleep.size and contacts is not None and contacts.body.size:
        sleep = _on_still(bodies, contacts, sleep, up)
    if sleep.size:
        bodies.awake[sleep] = False
        bodies.velocity[sleep] = 0.0
        bodies.spin[sleep] = 0.0
        settle(bodies, grid, sleep, up)


def _held_own(bodies, rows, contacts, up, pull, v, w, slow):
    """``(slow, held)`` of *rows* for :func:`_rest`, each body's "under"
    along its own *up*: what :func:`_rest` finds along the world's.
    A body in zero-g rests on nothing: it is held wherever it is, but
    slow enough only when nearly still."""
    held = np.zeros(len(rows), dtype=bool)
    if contacts is not None and contacts.body.size:
        n_bodies = len(bodies.position)
        body, other, normal = contacts.body, contacts.other, contacts.normal
        above = other >= 0
        o = np.maximum(other, 0)
        along_b = _dot(normal, up[body])         # > 0: body on top
        along_o = _dot(normal, up[o])            # < 0: other on top
        balls = above & (bodies.kind[body] == SPHERE) & (bodies.kind[o] == SPHERE)
        under = (along_b > 0.5) & ~balls
        down = above & ~balls & (along_o < -0.5)
        support = (np.bincount(body[under], minlength=n_bodies)
                   + np.bincount(other[down], minlength=n_bodies))
        need = REST_CONTACTS[bodies.kind[rows]]
        held = (support[rows] >= need) & _balanced(
            bodies, np.concatenate((body[under], other[down])),
            np.concatenate((contacts.point[under], contacts.point[down])), up)[rows]
        sides = (np.bincount(body[np.abs(along_b) <= 0.5], minlength=n_bodies)
                 + np.bincount(other[above & (np.abs(along_o) <= 0.5)], minlength=n_bodies))
        touching = (np.bincount(body, minlength=n_bodies)
                    + np.bincount(other[above], minlength=n_bodies))
        held |= (support[rows] >= 1) & (sides[rows] >= 1) & (touching[rows] >= need)
    floating = pull[rows] < ZERO_G_PULL
    if floating.any():
        held = held | floating
        nearly = ((np.linalg.norm(v, axis=1) < ZERO_G_REST_SPEED)
                  & (np.linalg.norm(w, axis=1) < ZERO_G_REST_SPIN))
        slow = np.where(floating, nearly, slow)
    return slow, held


#: Directions across the ground in which a body's centre is looked for
#: over its supports (:func:`_balanced`), and how far past them it may be.
_AROUND = np.stack((np.cos(np.arange(16) * np.pi / 8.0), np.sin(np.arange(16) * np.pi / 8.0)),
                   axis=1)
BALANCE = 1.0


def _balanced(bodies, body, point, up=None):
    """Per body: whether its centre is over the ground its supports
    (*point*, each of *body*) span, seen from above -- from each body's
    own *up*, when given (:data:`_AROUND` is the same set turned a
    quarter, so the world's up gives what x and z do)."""
    n_bodies = len(bodies.position)
    far = np.full((n_bodies, len(_AROUND)), -np.inf)
    if body.size:
        if up is None:
            rel = point[:, (0, 2)] - bodies.position[body][:, (0, 2)]
        else:
            t1, t2 = _across(up[body])
            d = point - bodies.position[body]
            rel = np.stack((_dot(d, t1), _dot(d, t2)), axis=1)
        np.maximum.at(far, body, rel @ _AROUND.T)
    return np.all(far >= -BALANCE, axis=1)


def _on_still(bodies, contacts, sleep, up=None):
    """Of *sleep*, those not resting on a body that goes on moving: one
    resting on another sleeps with it or after it, so it is settled onto
    where its support came to rest (:func:`settle`), not where it was."""
    n_bodies = len(bodies.position)
    going = np.zeros(n_bodies, dtype=bool)
    going[sleep] = True
    moving = bodies.awake & bodies.moves & ~bodies.fixed
    pair = contacts.other >= 0
    if up is None:
        on_body = pair & (contacts.normal[:, 1] > 0.5)
        on_other = pair & (contacts.normal[:, 1] < -0.5)
    else:                                   # along the upper one's own up
        # Under opposite pulls each rests on the other: both wait.
        on_body = pair & (_dot(contacts.normal, up[contacts.body]) > 0.5)
        on_other = pair & (
            _dot(contacts.normal, up[np.maximum(contacts.other, 0)]) < -0.5)
    upper = np.concatenate((contacts.body[on_body], contacts.other[on_other]))
    lower = np.concatenate((contacts.other[on_body], contacts.body[on_other]))
    for _ in range(4):                       # down a stack, a level a pass
        blocked = going[upper] & moving[lower] & ~going[lower]
        if not blocked.any():
            break
        going[upper[blocked]] = False
    return sleep[going[sleep]]


#: A body going to sleep within this of level (radians) on level ground is
#: squared up exactly (:func:`settle`).
SQUARE = np.radians(2.0)


def _square(bodies, rows, grid, up=None):
    """Turn each of *rows* whose own axis nearest its up -- the world's, or
    each body's own (*up*, ``(len(rows), 3)``) -- is within :data:`SQUARE`
    of it exactly onto it, where everything under it is level. Spheres are
    left: any turn of one is level. A body resting on the ceiling of an
    up-volume is squared as one resting on the floor is."""
    keep = bodies.kind[rows] != SPHERE
    rows = rows[keep]
    if not rows.size:
        return
    if up is None:
        u = np.tile(_UP, (len(rows), 1))
    else:
        u = np.asarray(up, dtype=np.float64).reshape(-1, 3)[keep]
    q = bodies.orientation[rows]
    rotation = qmat(q)
    ups = np.einsum('nij,ni->nj', rotation, u)     # each own axis along its up
    k = np.argmax(np.abs(ups), axis=1)
    lean = np.abs(ups[np.arange(len(rows)), k])
    near = lean > np.cos(SQUARE)
    if not near.any():
        return
    rows, rotation, k, q, u = rows[near], rotation[near], k[near], q[near], u[near]
    # Only on level ground: the world under each body's lowest points.
    full_up = None
    if up is not None:
        full_up = np.tile(_UP, (len(bodies.position), 1))
        full_up[rows] = u
    owner, local = _points(bodies.kind, bodies.half, qmat(bodies.orientation), rows, full_up)
    world = bodies.position[owner] + np.einsum('nij,nj->ni', qmat(bodies.orientation)[owner], local)
    slot = np.zeros(len(bodies.position), dtype=np.int64)
    slot[rows] = np.arange(len(rows))
    owner_up = u[slot[owner]]
    probe = world - owner_up
    depth, normal = world_contacts(grid, probe, probe)
    tilted = np.zeros(len(bodies.position), dtype=bool)
    tilted[owner[(depth > 0.0) & (_dot(normal, owner_up) < 0.999)]] = True
    level = ~tilted[rows]
    if not level.any():
        return
    rows, rotation, k, q, u = rows[level], rotation[level], k[level], q[level], u[level]
    axis = rotation[np.arange(len(rows)), :, k]
    axis *= np.where(_dot(axis, u) >= 0.0, 1.0, -1.0)[:, None]
    turn_ = _cross(axis, u)
    s_ = np.linalg.norm(turn_, axis=1)
    angle = np.arcsin(np.clip(s_, 0.0, 1.0))
    moving = s_ > 1e-12
    if not moving.any():
        return
    unit = turn_[moving] / s_[moving, None]
    half = angle[moving] * 0.5
    dq = np.concatenate((np.cos(half)[:, None], unit * np.sin(half)[:, None]), axis=1)
    out = qmul(dq, q[moving])
    bodies.orientation[rows[moving]] = out / np.linalg.norm(out, axis=1, keepdims=True)


def settle(bodies, grid, rows, up=None):
    """Bodies *rows*, going to sleep, are squared up on level ground
    (:func:`_square`) and moved out of what they still overlap by exactly
    what separation left (:data:`SLOP`): at rest a body stands on its floor
    and against its wall, not in them, and a body resting on another or
    beside one touches it. Position only. A body coming to rest on or
    beside one still moving is left to the step. With each body's own *up*
    (or None: the world's) only those whose up is the world's are squared,
    and "lowest" is along each one's own."""
    rows = np.asarray(rows, dtype=np.int64)
    if not rows.size:
        return
    x = bodies.position
    n_bodies = len(x)
    if up is None:
        _square(bodies, rows, grid)
        # Lowest first: what rests on another is moved after it.
        rows = rows[np.argsort(x[rows, 1], kind='stable')]
    else:
        _square(bodies, rows, grid, up[rows])
        rows = rows[np.argsort(_dot(x[rows], up[rows]), kind='stable')]
    for _pass in range(2):
        rotation = qmat(bodies.orientation)
        owner, local = _points(bodies.kind, bodies.half, rotation, rows, up)
        if owner.size:
            world = x[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
            depth, normal, (second, s_depth, s_normal) = world_contacts(
                grid, world, world, sides=True, centres=x[owner])
            hit = depth > 0.0
            body = np.concatenate((owner[hit], owner[second]))
            push = np.concatenate((normal[hit] * depth[hit, None], s_normal * s_depth[:, None]))
            if body.size:
                most = np.zeros((n_bodies, 3))
                least = np.zeros((n_bodies, 3))
                np.maximum.at(most, body, push)
                np.minimum.at(least, body, push)
                # Pushed both ways along an axis: wedged; left as it is.
                shift = np.where((most > 0.0) & (least < 0.0), 0.0, most + least)
                x[rows] += shift[rows]
        # Against the bodies it touches that are not moving.
        resting = ~bodies.awake | bodies.fixed
        solid = bodies.solid & resting
        if solid.sum() < 2:
            continue
        mine = np.zeros(n_bodies, dtype=bool)
        mine[rows] = True
        radius = np.linalg.norm(bodies.half, axis=1)
        a, b = body_pairs(x - radius[:, None], x + radius[:, None], mine & solid, solid)
        if not len(a):
            continue
        normal, depth = _pair_axis(bodies.kind, bodies.half, x, rotation, a, b)
        # Into each other a little, or one resting a hair over the other
        # (separation can push a stack a little past touching).
        if up is None:
            ny = normal[:, 1]
        else:                       # along the one settling's own up
            u = np.where(mine[a][:, None], up[a], up[b])
            ny = _dot(normal, u)
        stacked = np.abs(ny) > 0.5
        touching = (((depth > 0.0) | (stacked & (depth > -SLOP)))
                    & (depth <= 2.0 * SLOP + EDGE) & (depth != 0.0))
        a, b, normal, depth = a[touching], b[touching], normal[touching], depth[touching]
        if up is None:
            ny = normal[:, 1]
            height = np.minimum(x[a, 1], x[b, 1])
        else:
            u = u[touching]
            ny = ny[touching]
            height = np.minimum(_dot(x[a], u), _dot(x[b], u))
        for k in np.argsort(height, kind='stable').tolist():
            i, j, nrm, d = a[k], b[k], normal[k], depth[k]
            # The upper of two stacked (never the lower: into its floor or
            # off it), or both halves beside each other.
            move_i = mine[i] and not bodies.fixed[i]
            move_j = mine[j] and not bodies.fixed[j]
            if abs(ny[k]) > 0.5:
                if ny[k] > 0.0:
                    move_j = False
                else:
                    move_i = False
            if move_i and move_j:
                x[i] += nrm * d * 0.5
                x[j] -= nrm * d * 0.5
            elif move_i:
                x[i] += nrm * d
            elif move_j:
                x[j] -= nrm * d
