"""Seeing, shooting and chasing through portals (for monsters, and any
agent -- a bot -- that aims at a goal).

A linked pair of open portals A -> B shows, through A, what is in front of
B. A target T in front of B therefore has an *image* behind A: T carried
through the pair backwards. An agent M in front of A whose line to that
image passes through A's aperture sees T through the portal, and:

* shooting at the image sends a projectile into A that comes out of B
  flying at T (projectiles transit portals: LogicPortals);
* walking toward the image walks into A, and through it (monster transit),
  toward T;
* ``|M - image|`` is exactly the length of the way M -> A -> T, so the
  image is taken only where it is nearer than T itself: a portal is used
  when it is the shorter way to the goal, never merely because it is there.

:class:`PortalSight` keeps the open pairs as a dense table (positions,
bases, apertures), made again only when the set of open pairs changes or a
carried portal moves (:meth:`LogicPortals.update` says so). With no open
pair it is empty and :meth:`aim` costs one length check. A few agents are
aimed in Python; many as arrays over (agents x pairs).
"""

from __future__ import annotations

import math

import numpy as np

#: (agents x pairs) from which :meth:`PortalSight.aim` uses NumPy.
VECTORISE_FROM = 64

#: The image must be nearer than the target by this share to be taken: no
#: flip-flopping between two nearly equal ways.
PREFER = 0.98


class Mouths(list):
    """:meth:`PortalSight.mouths`' answer: the pairs (a list), and whether
    an entrance refused the point for its size (``refused``)."""
    __slots__ = ('refused',)

    def __init__(self):
        super().__init__()
        self.refused = False


class PortalSight:
    """The open portal pairs, as arrays, and aiming through them."""

    __slots__ = ('count', 'a_pos', 'a_basis', 'b_pos', 'b_basis', 'w2', 'h2',
                 'portals', '_rows')

    def __init__(self):
        self.count = 0
        self.portals = []
        self._rows = []
        self.a_pos = self.b_pos = np.zeros((0, 3))
        self.a_basis = self.b_basis = np.zeros((0, 3, 3))
        self.w2 = self.h2 = np.zeros(0)

    def rebuild(self, pairs):
        """*pairs*: ``(portal, partner)`` for each open aperture."""
        self.portals = list(pairs)
        self.count = len(self.portals)
        rows = []
        for a, b in self.portals:
            rows.append((tuple(map(float, a.pos)), tuple(map(tuple, a.get_basis())),
                         tuple(map(float, b.pos)), tuple(map(tuple, b.get_basis())),
                         float(a.get_width()) * 0.5, float(a.get_height()) * 0.5))
        self._rows = rows
        if rows:
            self.a_pos = np.array([r[0] for r in rows])
            self.a_basis = np.array([r[1] for r in rows])
            self.b_pos = np.array([r[2] for r in rows])
            self.b_basis = np.array([r[3] for r in rows])
            self.w2 = np.array([r[4] for r in rows])
            self.h2 = np.array([r[5] for r in rows])

    def aim(self, positions, targets):
        """``(aim, via)`` for agents at *positions* going for *targets*
        (``(N, 3)`` each): where each should aim, move and measure to -- its
        target, or the target's image through the pair ``via`` (an index into
        :attr:`portals`) where that is the shorter way -- and the pair (-1:
        straight). *aim* is a new array; inputs are not changed."""
        pts = np.asarray(positions, dtype=np.float64).reshape(-1, 3)
        goal = np.asarray(targets, dtype=np.float64).reshape(-1, 3)
        n = len(pts)
        via = np.full(n, -1, dtype=np.int64)
        aim = goal.copy()
        if not self.count or not n:
            return aim, via
        if n * self.count < VECTORISE_FROM:
            for i in range(n):
                best = self._aim_one(tuple(pts[i]), tuple(goal[i]))
                if best is not None:
                    via[i], aim[i] = best
            return aim, via
        direct = np.linalg.norm(goal - pts, axis=1)
        best_d = direct * PREFER
        for k in range(self.count):
            ra, rb = self.a_basis[k], self.b_basis[k]
            tb = (goal - self.b_pos[k]) @ rb.T             # target in B's frame
            image_local = tb * np.array([-1.0, 1.0, -1.0])
            image = self.a_pos[k] + image_local @ ra       # behind A
            m = (pts - self.a_pos[k]) @ ra.T               # agent in A's frame
            mz, iz = m[:, 2], image_local[:, 2]
            with np.errstate(divide='ignore', invalid='ignore'):
                t = mz / (mz - iz)
            hit = m + t[:, None] * (image_local - m)
            ok = ((tb[:, 2] > 0.0) & (mz > 0.0)
                  & (np.abs(hit[:, 0]) <= self.w2[k]) & (np.abs(hit[:, 1]) <= self.h2[k]))
            d = np.linalg.norm(image - pts, axis=1)
            take = ok & (d < best_d)
            if take.any():
                aim[take] = image[take]
                via[take] = k
                best_d = np.where(take, d, best_d)
        return aim, via

    def _aim_one(self, p, g):
        """:meth:`aim` for one agent: ``(pair, image)`` or None."""
        best = None
        best_d = math.dist(p, g) * PREFER
        for k, (ao, ra, bo, rb, w2, h2) in enumerate(self._rows):
            dx, dy, dz = g[0] - bo[0], g[1] - bo[1], g[2] - bo[2]
            tx = rb[0][0] * dx + rb[0][1] * dy + rb[0][2] * dz
            ty = rb[1][0] * dx + rb[1][1] * dy + rb[1][2] * dz
            tz = rb[2][0] * dx + rb[2][1] * dy + rb[2][2] * dz
            if tz <= 0.0:
                continue                    # behind B: not seen through it
            ix, iy, iz = -tx, ty, -tz
            ex, ey, ez = p[0] - ao[0], p[1] - ao[1], p[2] - ao[2]
            mx = ra[0][0] * ex + ra[0][1] * ey + ra[0][2] * ez
            my = ra[1][0] * ex + ra[1][1] * ey + ra[1][2] * ez
            mz = ra[2][0] * ex + ra[2][1] * ey + ra[2][2] * ez
            if mz <= 0.0:
                continue                    # behind A: cannot look into it
            t = mz / (mz - iz)
            if abs(mx + t * (ix - mx)) > w2 or abs(my + t * (iy - my)) > h2:
                continue                    # the line misses the aperture
            image = (ao[0] + ra[0][0] * ix + ra[1][0] * iy + ra[2][0] * iz,
                     ao[1] + ra[0][1] * ix + ra[1][1] * iy + ra[2][1] * iz,
                     ao[2] + ra[0][2] * ix + ra[1][2] * iy + ra[2][2] * iz)
            d = math.dist(p, image)
            if d < best_d:
                best, best_d = (k, image), d
        return best

    def through(self, k, start, image):
        """``(at_a, at_b)``: where the line from *start* to *image* passes
        through pair *k*'s entrance, and the matching point on its exit --
        the two legs a sight test checks (start -> at_a, at_b -> target).
        None where that line does not cross the entrance front to back
        inside its aperture (a line between eyes can miss an opening the
        line between feet went through)."""
        ao, ra, bo, rb, w2, h2 = self._rows[k]

        def local(o, r, q):
            d = (q[0] - o[0], q[1] - o[1], q[2] - o[2])
            return tuple(r[i][0] * d[0] + r[i][1] * d[1] + r[i][2] * d[2] for i in range(3))

        def world(o, r, v):
            return tuple(o[j] + r[0][j] * v[0] + r[1][j] * v[1] + r[2][j] * v[2]
                         for j in range(3))

        m = local(ao, ra, start)
        i = local(ao, ra, image)
        if not m[2] > 0.0 > i[2]:
            return None
        t = m[2] / (m[2] - i[2])
        hx, hy = m[0] + t * (i[0] - m[0]), m[1] + t * (i[1] - m[1])
        if abs(hx) > w2 or abs(hy) > h2:
            return None
        return world(ao, ra, (hx, hy, 0.0)), world(bo, rb, (-hx, hy, 0.0))

    def image(self, k, point):
        """*point* carried back through pair *k* (exit -> entrance): where
        a point in front of the exit is seen, behind the entrance. The
        inverse of :meth:`carry` (with no *out*)."""
        ao, ra, bo, rb = self._rows[k][:4]
        d = (point[0] - bo[0], point[1] - bo[1], point[2] - bo[2])
        x, y, z = (rb[i][0] * d[0] + rb[i][1] * d[1] + rb[i][2] * d[2] for i in range(3))
        v = (-x, y, -z)
        return tuple(ao[j] + ra[0][j] * v[0] + ra[1][j] * v[1] + ra[2][j] * v[2]
                     for j in range(3))

    # -- walking through ------------------------------------------------------

    def local(self, k, point):
        """*point* in pair *k*'s entrance frame: (right, up, out)."""
        ao, ra = self._rows[k][0], self._rows[k][1]
        d = (point[0] - ao[0], point[1] - ao[1], point[2] - ao[2])
        return tuple(ra[i][0] * d[0] + ra[i][1] * d[1] + ra[i][2] * d[2] for i in range(3))

    def entrance_point(self, k, v):
        """The world point at *v* (right, up, out) in pair *k*'s entrance
        frame: the inverse of :meth:`local`."""
        ao, ra = self._rows[k][0], self._rows[k][1]
        return tuple(ao[j] + ra[0][j] * v[0] + ra[1][j] * v[1] + ra[2][j] * v[2]
                     for j in range(3))

    def in_mouth(self, point, depth):
        """Whether *point* is in the mouth of an open entrance: across its
        aperture, within *depth* of its plane either side -- where the wall
        it stands in is open (a monster's wall test lets it in, as the
        player's holes do)."""
        for k, row in enumerate(self._rows):
            x, y, z = self.local(k, point)
            if abs(x) <= row[4] and abs(y) <= row[5] and -depth <= z <= depth:
                return True
        return False

    def mouths(self, point, depth):
        """The pairs whose entrance's mouth holds *point* (:meth:`in_mouth`,
        naming them), as a :class:`Mouths` list. Its ``refused`` says, from
        the same pass, that none holds it but one refuses it for its size:
        *point* across that aperture's width and within *depth* of its
        plane, out of its height by no more than *depth* -- a body of that
        half-size reaching the opening whose point it is not taken at."""
        out = Mouths()
        refused = False
        for k, row in enumerate(self._rows):
            x, y, z = self.local(k, point)
            if abs(x) <= row[4] and -depth <= z <= depth:
                ay = abs(y)
                if ay <= row[5]:
                    out.append(k)
                elif ay <= row[5] + depth:
                    refused = True
        out.refused = refused and not out
        return out

    def front(self, k, box):
        """How far the world box *box* ``(x0, y0, z0, x1, y1, z1)`` reaches
        in front of pair *k*'s entrance plane (its corner furthest out):
        at most about 0 for the wall the portal stands in."""
        ao, ra = self._rows[k][0], self._rows[k][1]
        n = ra[2]
        reach = 0.0
        for j in range(3):
            centre = (box[j] + box[3 + j]) * 0.5
            reach += n[j] * (centre - ao[j]) + abs(n[j]) * (box[3 + j] - box[j]) * 0.5
        return reach

    def near(self, points, pad):
        """``(rows, pairs)``: the agents (indices into *points*) within *pad*
        of an entrance's mouth, and which -- the broad phase of walking
        through. Python for a few, arrays for many."""
        pts = np.asarray(points, dtype=np.float64).reshape(-1, 3)
        n = len(pts)
        if not self.count or not n:
            return [], []
        out_rows, out_pairs = [], []
        if n * self.count < VECTORISE_FROM:
            for i in range(n):
                p = tuple(pts[i])
                for k, row in enumerate(self._rows):
                    x, y, z = self.local(k, p)
                    if abs(x) <= row[4] + pad and abs(y) <= row[5] + pad and abs(z) <= pad:
                        out_rows.append(i)
                        out_pairs.append(k)
            return out_rows, out_pairs
        for k in range(self.count):
            m = (pts - self.a_pos[k]) @ self.a_basis[k].T
            hit = np.flatnonzero((np.abs(m[:, 0]) <= self.w2[k] + pad)
                                 & (np.abs(m[:, 1]) <= self.h2[k] + pad)
                                 & (np.abs(m[:, 2]) <= pad))
            out_rows.extend(hit.tolist())
            out_pairs.extend([k] * len(hit))
        return out_rows, out_pairs

    def carry(self, k, point, out=0.0):
        """*point* through pair *k* (entrance -> exit), set *out* further
        in front of the exit."""
        bo, rb = self._rows[k][2], self._rows[k][3]
        x, y, z = self.local(k, point)
        v = (-x, y, -z + out)
        return tuple(bo[j] + rb[0][j] * v[0] + rb[1][j] * v[1] + rb[2][j] * v[2]
                     for j in range(3))

    def carry_dir(self, k, d):
        """A direction through pair *k*."""
        ra, rb = self._rows[k][1], self._rows[k][3]
        x, y, z = (sum(ra[i][j] * d[j] for j in range(3)) for i in range(3))
        v = (-x, y, -z)
        return tuple(rb[0][j] * v[0] + rb[1][j] * v[1] + rb[2][j] * v[2] for j in range(3))

    def mouths_refused_many(self, points, depth):
        """``(inside, refused)`` for an ``(N, 3)`` array, in one pass: the
        bool arrays of :meth:`in_mouth` and of :meth:`mouths`' ``refused``."""
        pts = np.asarray(points, dtype=np.float64).reshape(-1, 3)
        n = len(pts)
        if n * max(self.count, 1) < VECTORISE_FROM:
            inside = np.zeros(n, dtype=np.bool_)
            refused = np.zeros(n, dtype=np.bool_)
            for i in range(n):
                found = self.mouths(tuple(pts[i]), depth)
                inside[i] = bool(found)
                refused[i] = found.refused
            return inside, refused
        inside = np.zeros(n, dtype=np.bool_)
        reached = np.zeros(n, dtype=np.bool_)
        for k in range(self.count):
            m = (pts - self.a_pos[k]) @ self.a_basis[k].T
            ay = np.abs(m[:, 1])
            facing = (np.abs(m[:, 0]) <= self.w2[k]) & (np.abs(m[:, 2]) <= depth)
            inside |= facing & (ay <= self.h2[k])
            reached |= facing & (ay > self.h2[k]) & (ay <= self.h2[k] + depth)
        return inside, reached & ~inside

    def in_mouth_many(self, points, depth):
        """:meth:`in_mouth` for an ``(N, 3)`` array: a bool array."""
        pts = np.asarray(points, dtype=np.float64).reshape(-1, 3)
        n = len(pts)
        if n * max(self.count, 1) < VECTORISE_FROM:
            return np.fromiter((self.in_mouth(tuple(p), depth) for p in pts),
                               dtype=np.bool_, count=n)
        inside = np.zeros(n, dtype=np.bool_)
        for k in range(self.count):
            m = (pts - self.a_pos[k]) @ self.a_basis[k].T
            inside |= ((np.abs(m[:, 0]) <= self.w2[k]) & (np.abs(m[:, 1]) <= self.h2[k])
                       & (np.abs(m[:, 2]) <= depth))
        return inside
