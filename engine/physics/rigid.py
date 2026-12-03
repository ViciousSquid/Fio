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
   sphere), goes to sleep and costs nothing until something wakes it.

This module is the dynamics alone: arrays in, arrays out. It knows the world
only through the :class:`engine.spatial_grid.SpatialGrid` it is handed.
"""

from __future__ import annotations

import numpy as np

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
#: Closing speed below which a contact does not bounce (units a second).
BOUNCE_MIN = 60.0
#: Slow enough to rest: speed (units a second) and spin (radians a second)...
REST_SPEED = 8.0
REST_SPIN = 0.25
#: ...for this long (seconds).
REST_TIME = 0.4
#: Contacts a shape needs under it to rest, by kind.
REST_CONTACTS = np.array([3, 2, 1])
#: A sleeping body is woken by a contact closing faster than this.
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


# -- quaternions (w, x, y, z) -----------------------------------------------

def qmul(a, b):
    aw, ax, ay, az = a[..., 0], a[..., 1], a[..., 2], a[..., 3]
    bw, bx, by, bz = b[..., 0], b[..., 1], b[..., 2], b[..., 3]
    return np.stack((aw * bw - ax * bx - ay * by - az * bz,
                     aw * bx + ax * bw + ay * bz - az * by,
                     aw * by - ax * bz + ay * bw + az * bx,
                     aw * bz + ax * by - ay * bx + az * bw), axis=-1)


def qmat(q):
    """``(n, 3, 3)`` rotation matrices of unit quaternions ``(n, 4)``."""
    w, x, y, z = q[:, 0], q[:, 1], q[:, 2], q[:, 3]
    return np.stack((
        np.stack((1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)), -1),
        np.stack((2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)), -1),
        np.stack((2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)), -1),
    ), axis=1)


def turn(q, spin, dt):
    """*q* turned by angular velocity *spin* (radians a second, world axes)
    for *dt* seconds: the exact turn, renormalised."""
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


# -- shapes ----------------------------------------------------------------

def inertia(kind, half, mass):
    """Principal moments ``(n, 3)`` about the body's own axes."""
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
    return np.maximum(moments * mass, 1e-6)


def _points(kind, half, rotation, rows):
    """``(owner, local)``: the contact points of bodies *rows*, in each
    body's own frame (``local``, ``(m, 3)``) and the row each belongs to."""
    owners, locals_ = [], []
    k = kind[rows]
    boxes = rows[k == BOX]
    if boxes.size:
        owners.append(np.repeat(boxes, 8))
        locals_.append((half[boxes][:, None, :] * _BOX_SIGNS[None]).reshape(-1, 3))
    cyls = rows[k == CYLINDER]
    if cyls.size:
        h = half[cyls]
        owners.append(np.repeat(cyls, 2 * RIM_POINTS))
        locals_.append((h[:, None, :] * _RIM[None]).reshape(-1, 3))
        # The lowest point of each rim, where world "down" falls in the
        # body's frame: a barrel on its side rests on a true circle.
        down = np.einsum('nji,j->ni', rotation[cyls], -_UP)
        flat = np.hypot(down[:, 0], down[:, 2])
        tilted = flat > 1e-3
        if tilted.any():
            c = cyls[tilted]
            u = down[tilted][:, (0, 2)] / flat[tilted][:, None]
            r = half[c][:, 0]
            for sign in (-1.0, 1.0):
                pts = np.stack((u[:, 0] * r, sign * half[c][:, 1], u[:, 1] * r), 1)
                owners.append(c)
                locals_.append(pts)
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


def _face(gap, gap_before):
    """Which face of a world box a point is against, by its gaps to the six
    faces (inside is positive) now and at the start of the step: the face it
    came in through, or, already in, the nearest. ``(inside, depth, face)``."""
    entered = gap_before < -EDGE
    face = np.where(entered.any(axis=1),
                    np.argmin(np.where(entered, gap, np.inf), axis=1),
                    np.argmin(gap, axis=1))
    depth = gap[np.arange(len(gap)), face]
    return np.all(gap > -EDGE, axis=1) & (depth > 0.0), depth, face


# -- contacts with the world -------------------------------------------------

def _slope_normal(top, top_x, top_z, step):
    gx = np.where(np.isfinite(top_x), (top_x - top) / step, 0.0)
    gz = np.where(np.isfinite(top_z), (top_z - top) / step, 0.0)
    n = np.stack((-gx, np.ones_like(gx), -gz), 1)
    return n / np.linalg.norm(n, axis=1, keepdims=True)


def world_contacts(grid, points, before):
    """``(depth, normal)`` for each of *points* ``(m, 3)`` against the
    world, zero depth where it is clear. *before* is where each point was
    at the start of the step, which says which face of a box it came in
    through."""
    m = len(points)
    depth = np.zeros(m)
    normal = np.zeros((m, 3))
    if not m or grid is None:
        return depth, normal
    eps = 1e-3
    query, row, rows = grid.box_pairs(points - eps, points + eps)
    if len(query):
        lo, hi = rows.lo[row], rows.hi[row]
        p, pb = points[query], before[query]
        inside = np.all((p > lo - EDGE) & (p < hi + EDGE), axis=1)
        shaped = rows.shaped[row]

        box = inside & ~shaped
        if box.any():
            q, lo_b, hi_b, pp, pbb = query[box], lo[box], hi[box], p[box], pb[box]
            gaps = np.concatenate((pp - lo_b, hi_b - pp), axis=1)       # -x -y -z +x +y +z
            gaps_b = np.concatenate((pbb - lo_b, hi_b - pbb), axis=1)
            ins, d, face = _face(gaps, gaps_b)
            idx = np.arange(len(q))
            seam = (gaps[:, 4] <= SEAM) & (gaps[:, 4] > 0.0)
            face = np.where(seam, 4, face)
            d = np.where(seam, gaps[:, 4], d)
            ins = ins | seam
            nrm = np.zeros((len(q), 3))
            nrm[idx, face % 3] = np.where(face >= 3, 1.0, -1.0)
            _keep_deepest(depth, normal, q[ins], d[ins], nrm[ins])

        shp = inside & shaped
        if shp.any():
            q, r = query[shp], row[shp]
            x, y, z = points[q, 0], points[q, 1], points[q, 2]
            step = 2.0
            bottom, top = (a[:, 0] for a in grid.columns(rows, r, x[:, None], z[:, None]))
            _b, top_x = grid.columns(rows, r, (x + step)[:, None], z[:, None])
            _b, top_z = grid.columns(rows, r, x[:, None], (z + step)[:, None])
            hit = (bottom < y) & (y < top)
            if hit.any():
                q, y, top = q[hit], y[hit], top[hit]
                n = _slope_normal(top, top_x[hit, 0], top_z[hit, 0], step)
                up = top - y
                floor = (up <= SEAM) | (before[q, 1] >= top - SEAM)
                back = before[q] - points[q]
                back[:, 1] = 0.0
                flat = np.linalg.norm(back, axis=1)
                wall_n = back / np.maximum(flat, 1e-9)[:, None]
                nrm = np.where(floor[:, None], n, wall_n)
                d = np.where(floor, up * n[:, 1], np.maximum(flat, SLOP))
                ok = floor | (flat > 1e-6)
                _keep_deepest(depth, normal, q[ok], d[ok], nrm[ok])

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
    return depth, normal


#: A point that moved further than this in a substep is also swept
#: (:func:`sweep`).
SWEEP = 4.0


def sweep(grid, points, before):
    """For each of *points* that went right through a world box since
    *before* (a fast body's corner can cross a thin wall between two
    substeps), the share of its move at which it is just inside the face it
    came in through; 1 for the rest."""
    m = len(points)
    times = np.ones(m)
    if not m or grid is None:
        return times
    travel = points - before
    fast = np.flatnonzero(np.einsum('ij,ij->i', travel, travel) > SWEEP * SWEEP)
    if not fast.size:
        return times
    query, row, rows = grid.box_pairs(np.minimum(points[fast], before[fast]),
                                      np.maximum(points[fast], before[fast]))
    if not len(query):
        return times
    keep = ~rows.shaped[row]
    query, row = query[keep], row[keep]
    if not len(query):
        return times
    lo, hi = rows.lo[row], rows.hi[row]
    q = fast[query]
    start, move = before[q], travel[q]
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
    if not crossed.any():
        return times
    q, enter, near, move = q[crossed], enter[crossed], near[crossed], move[crossed]
    across = np.abs(move[np.arange(len(q)), near.argmax(axis=1)])
    # A little past the face, so the point is found inside it.
    t = np.minimum(enter + 2.0 * EDGE / np.maximum(across, 1e-9), 1.0)
    np.minimum.at(times, q, t)
    return times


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
    order = rows[np.argsort(lo[rows, 0], kind='stable')]
    start = lo[order, 0]
    end = np.searchsorted(start, hi[order, 0], side='right')
    count = end - np.arange(order.size) - 1
    count = np.maximum(count, 0)
    if not count.any():
        e = np.empty(0, np.int64)
        return e, e
    a_pos = np.repeat(np.arange(order.size), count)
    offs = np.arange(count.sum()) - np.repeat(np.cumsum(count) - count, count)
    b_pos = a_pos + 1 + offs
    a, b = order[a_pos], order[b_pos]
    keep = (np.all((lo[a] <= hi[b]) & (lo[b] <= hi[a]), axis=1)
            & (candidates[a] | candidates[b]))
    a, b = a[keep], b[keep]
    return np.minimum(a, b), np.maximum(a, b)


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
    normal *= np.where(np.einsum('pj,pj->p', normal, between) >= 0.0, 1.0, -1.0)[:, None]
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


def _pair_contacts(kind, half, position, rotation, owner, world, a, b):
    """Contacts between bodies *a* and *b* (pairwise): ``(body, other,
    point, normal, depth)``, the normal pointing into *body* (always *a*)
    out of *other*. Each pair's normal is its least-overlap direction
    (:func:`_pair_axis`); its points are those of each body that lie in the
    other."""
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
    out = []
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
        out.append((a[which][keep], b[which][keep], p[keep], n[keep], depth[keep]))
    return tuple(np.concatenate([o[k] for o in out]) for k in range(5))


def overlap_box(kind, half, position, rotation, centre, box_half):
    """``(normal, depth)`` of each body ``(n, ...)`` against one upright box
    (*centre*, *box_half*): the direction from the body toward the box in
    which they overlap least, and by how much (zero or less: apart). How
    the player's box meets the bodies."""
    n = len(position)
    if not n:
        return np.empty((0, 3)), np.empty(0)
    k = np.concatenate((kind, [BOX]))
    h = np.concatenate((half, np.asarray(box_half, np.float64)[None]))
    x = np.concatenate((position, np.asarray(centre, np.float64)[None]))
    r = np.concatenate((rotation, np.eye(3)[None]))
    return _pair_axis(k, h, x, r, np.full(n, n), np.arange(n))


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


def step(bodies, grid, dt, gravity, sleep=True):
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
    """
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
    substeps = int(min(MAX_SUBSTEPS, max(1, np.ceil((speed * dt / reach).max()))))
    h = dt / substeps
    contacts = None
    for _ in range(substeps):
        contacts = _substep(bodies, grid, rows, h)
    if sleep:
        _rest(bodies, rows, contacts, dt)
    return contacts


def _substep(bodies, grid, rows, h):
    x, q, v, w = bodies.position, bodies.orientation, bodies.velocity, bodies.spin
    all_before_x = x.copy()
    all_before_rot = qmat(q)
    x[rows] += v[rows] * h
    q[rows] = turn(q[rows], w[rows], h)

    rotation = qmat(q)
    kind, half = bodies.kind, bodies.half

    # The points of the moving bodies against the world.
    solid = bodies.solid
    owner, local = _points(kind, half, rotation, rows[solid[rows]])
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
    depth, normal = world_contacts(grid, world, before)
    hit = depth > 0.0
    c_body = [owner[hit]]
    c_other = [np.full(int(hit.sum()), -1)]
    c_point = [world[hit]]
    c_normal = [normal[hit]]
    c_depth = [depth[hit]]

    # Bodies against bodies: any solid one near a moving one.
    radius = np.linalg.norm(half, axis=1)
    lo = x - radius[:, None]
    hi = x + radius[:, None]
    moving = np.zeros(len(x), dtype=bool)
    moving[rows] = True
    a, b = body_pairs(lo, hi, moving & solid, solid)
    if len(a):
        everyone = np.unique(np.concatenate((a, b)))
        o_all, l_all = _points(kind, half, rotation, everyone)
        w_all = x[o_all] + np.einsum('nij,nj->ni', rotation[o_all], l_all)
        cb, co, cp, cn, cd = _pair_contacts(kind, half, x, rotation, o_all, w_all, a, b)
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

    # A sleeping body met hard enough wakes, and is moved from now on.
    asleep_other = (other >= 0) & ~bodies.awake[np.maximum(other, 0)]
    if asleep_other.any():
        closing = _closing(bodies, body, other, point, nrm)
        woken = np.unique(other[asleep_other & (closing < -WAKE_SPEED)])
        woken = woken[bodies.moves[woken] & ~bodies.fixed[woken]]
        if woken.size:
            bodies.awake[woken] = True
            bodies.still[woken] = 0.0

    speed = _solve(bodies, rotation, body, other, point, nrm)
    dep = _separate(bodies, rotation, body, other, point, nrm, dep)
    return Contacts(body, other, point, nrm, speed, dep)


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


def _stacked(normal, has_b):
    """Inverse-mass scales ``(a, b)`` for each contact: the lower of two
    stacked bodies counts as heavier (:data:`STACK_SCALE`). The normal points
    into *a*: up, so *b* is the lower; down, so *a* is."""
    scale_a = np.where(has_b & (normal[:, 1] < -0.5), STACK_SCALE, 1.0)
    scale_b = np.where(has_b & (normal[:, 1] > 0.5), STACK_SCALE, 1.0)
    return scale_a, scale_b


def _solve(bodies, rotation, body, other, point, normal):
    """Apply the contact impulses; returns each contact's closing speed
    before them."""
    x, v, w = bodies.position, bodies.velocity, bodies.spin
    n_bodies = len(x)
    has_b = other >= 0
    o = np.maximum(other, 0)
    scale_a, scale_b = _stacked(normal, has_b)
    movable = bodies.awake & bodies.moves & ~bodies.fixed
    inv_m_a = np.where(movable[body], bodies.inv_mass[body], 0.0) * scale_a
    inv_m_b = np.where(has_b & movable[o], bodies.inv_mass[o], 0.0) * scale_b
    inv_i_a = np.where(movable[body][:, None], bodies.inv_moments[body], 0.0) * scale_a[:, None]
    inv_i_b = np.where((has_b & movable[o])[:, None], bodies.inv_moments[o], 0.0) * scale_b[:, None]
    ra = point - x[body]
    rb = np.where(has_b[:, None], point - x[o], 0.0)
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


def _separate(bodies, rotation, body, other, point, normal, depth):
    """Move bodies out of what they are still inside, past :data:`SLOP`:
    position only, so nothing is launched. A few passes, each contact's
    depth updated by how far its two bodies have moved apart. Then a body
    meeting the world at points unequally deep is turned a little toward
    level (:func:`_level`). Returns each contact's depth left."""
    n_bodies = len(bodies.position)
    has_b = other >= 0
    o = np.maximum(other, 0)
    movable = bodies.awake & bodies.moves & ~bodies.fixed
    scale_a, scale_b = _stacked(normal, has_b)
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
    _level(bodies, rotation, body, point, normal, left, ~has_b & movable[body])
    return left


#: Share of the difference in depth between a body's contacts with the
#: world that :func:`_level` turns away each step.
LEVEL = 0.5


def _level(bodies, rotation, body, point, normal, depth, mask):
    """Turn each body a little toward meeting the world equally deep at all
    its points. The slop a resting contact keeps would otherwise hold a box
    up a degree or two out of level, on all four corners. Only the
    differences turn it: nothing is lifted or launched."""
    if mask.sum() < 2:
        return
    body, point, normal, depth = body[mask], point[mask], normal[mask], depth[mask]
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


def _rest(bodies, rows, contacts, dt):
    """Put bodies that are slow, spinning slowly and held up to sleep."""
    v, w = bodies.velocity[rows], bodies.spin[rows]
    slow = ((np.linalg.norm(v, axis=1) < REST_SPEED)
            & (np.linalg.norm(w, axis=1) < REST_SPIN))
    held = np.zeros(len(rows), dtype=bool)
    if contacts is not None and contacts.body.size:
        n_bodies = len(bodies.position)
        under = contacts.normal[:, 1] > 0.5
        support = np.bincount(contacts.body[under], minlength=n_bodies)
        above = contacts.other >= 0
        support += np.bincount(contacts.other[above & (contacts.normal[:, 1] < -0.5)],
                               minlength=n_bodies)
        held = support[rows] >= REST_CONTACTS[bodies.kind[rows]]
    still = np.where(slow & held, bodies.still[rows] + dt, 0.0)
    bodies.still[rows] = still
    sleep = rows[still >= REST_TIME]
    if sleep.size:
        bodies.awake[sleep] = False
        bodies.velocity[sleep] = 0.0
        bodies.spin[sleep] = 0.0
        _lift(bodies, sleep, contacts)


def _lift(bodies, sleep, contacts):
    """Bodies going to sleep are lifted out of what holds them up by the
    depth separation left (:data:`SLOP`): at rest a body stands on its floor,
    not in it. A body on another is lifted with it."""
    if contacts is None or not contacts.body.size:
        return
    n_bodies = len(bodies.position)
    asleep = np.zeros(n_bodies, dtype=bool)
    asleep[sleep] = True
    # A contact between bodies may name the upper one either way round.
    flip = (contacts.normal[:, 1] < -0.5) & (contacts.other >= 0)
    upper = np.where(flip, contacts.other, contacts.body)
    lower = np.where(flip, contacts.body, contacts.other)
    lean = np.abs(contacts.normal[:, 1])
    up = (lean > 0.5) & asleep[upper] & ((contacts.normal[:, 1] > 0.5) | flip)
    if not up.any():
        return
    body, other = upper[up], lower[up]
    depth = np.minimum(contacts.depth[up] * lean[up], 2.0 * SLOP)
    rise = np.zeros(n_bodies)
    np.maximum.at(rise, body, depth)
    support = np.full(n_bodies, -1)
    support[body] = other
    # Lowest first, each on top of what its support rose by.
    order = sleep[np.argsort(bodies.position[sleep, 1], kind='stable')]
    for i in order.tolist():
        below = support[i]
        if below >= 0 and asleep[below]:
            rise[i] += rise[below]
    bodies.position[sleep, 1] += rise[sleep]
