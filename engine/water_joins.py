"""Where water brushes touch, so their waves meet without a seam.

Each water brush pins its waves to zero at its edges, so its surface meets its
side walls exactly. Two water brushes placed side by side therefore met in a
flat, foam-lined strip with their inner walls showing through. Here the sides
two brushes share are found; the water shader then lets the waves run across
that stretch of side (blending both brushes' wave height, spacing and flow to
their average at the shared edge, so the two sides reach the same surface),
draws no shore foam there and leaves out the walls between them.

Only box water counts: an axis-aligned box (no angled geometry, not turned)
whose top is at the same height as its neighbour's. Numpy only, no GL.

Sides are numbered as the shader numbers them:

    0  -X     1  +X     2  -Z     3  +Z

and a side's stretch is ``(lo, hi)`` in the brush's unit box, along the axis
the side runs: z for the X sides, x for the Z sides (-0.5 .. 0.5).
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

#: How far apart two faces (or two tops) may be and still touch, world units.
TOUCH = 1.0
#: A shared stretch shorter than this (world units) is not a join.
MIN_SHARED = 4.0

#: For each side: the axis it faces (0 x, 2 z), the way it faces, and the
#: axis it runs along.
SIDES = ((0, -1.0, 2), (0, 1.0, 2), (2, -1.0, 0), (2, 1.0, 0))
OPPOSITE = (1, 0, 3, 2)


@dataclass(frozen=True)
class Joins:
    """The joins of *n* water brushes.

    ``partner[i, s]`` is the brush side *s* of brush *i* meets (-1: none),
    ``lo`` / ``hi`` the stretch of that side it meets, in the brush's unit box.
    """
    partner: np.ndarray        # (n, 4) int
    lo: np.ndarray             # (n, 4) float
    hi: np.ndarray             # (n, 4) float

    @property
    def joined(self):
        return self.partner >= 0


def find_joins(centres, halves, boxy=None) -> Joins:
    """The sides of the water boxes (*centres*, *halves*: ``(n, 3)``) that
    touch another's, and over what stretch. *boxy* (``(n,)`` bool) says
    which are plain boxes; the rest join nothing.

    Where several brushes touch one side, the one sharing the longest
    stretch is its partner."""
    c = np.asarray(centres, dtype=np.float64).reshape(-1, 3)
    h = np.abs(np.asarray(halves, dtype=np.float64).reshape(-1, 3))
    n = len(c)
    partner = np.full((n, 4), -1, dtype=np.int64)
    lo = np.zeros((n, 4), dtype=np.float64)
    hi = np.zeros((n, 4), dtype=np.float64)
    if n < 2:
        return Joins(partner, lo, hi)
    ok = np.ones(n, dtype=bool) if boxy is None else np.asarray(boxy, dtype=bool).copy()
    ok &= np.isfinite(c).all(axis=1) & np.isfinite(h).all(axis=1) & (h > 0.0).all(axis=1)
    top = c[:, 1] + h[:, 1]
    same_top = np.abs(top[:, None] - top[None, :]) <= TOUCH
    pair = ok[:, None] & ok[None, :] & same_top
    np.fill_diagonal(pair, False)
    best = np.zeros((n, 4), dtype=np.float64)
    for s, (axis, way, along) in enumerate(SIDES):
        # Side s of i sits on side OPPOSITE[s] of j.
        face_i = c[:, axis] + way * h[:, axis]
        face_j = c[:, axis] - way * h[:, axis]
        touching = np.abs(face_i[:, None] - face_j[None, :]) <= TOUCH
        a_lo = c[:, along] - h[:, along]
        a_hi = c[:, along] + h[:, along]
        shared_lo = np.maximum(a_lo[:, None], a_lo[None, :])
        shared_hi = np.minimum(a_hi[:, None], a_hi[None, :])
        shared = shared_hi - shared_lo
        hit = pair & touching & (shared >= MIN_SHARED)
        if not hit.any():
            continue
        length = np.where(hit, shared, -np.inf)
        j = np.argmax(length, axis=1)
        rows = np.flatnonzero(hit.any(axis=1))
        for i in rows:
            k = int(j[i])
            partner[i, s] = k
            best[i, s] = shared[i, k]
            span = 2.0 * h[i, along]
            lo[i, s] = (shared_lo[i, k] - c[i, along]) / span
            hi[i, s] = (shared_hi[i, k] - c[i, along]) / span
    np.clip(lo, -0.5, 0.5, out=lo)
    np.clip(hi, -0.5, 0.5, out=hi)
    return Joins(partner, lo, hi)


def seam_values(values, joins: Joins, *, absent=0.0):
    """Per brush and side, the value both brushes reach at the edge they
    share: the mean of the brush's own *values* and its partner's
    (``absent`` where a side joins nothing). *values*: ``(n,)`` or
    ``(n, k)``; the result is ``(n, 4)`` or ``(n, 4, k)``."""
    v = np.asarray(values, dtype=np.float64)
    partner = joins.partner
    own = np.repeat(v[:, None, ...], 4, axis=1)
    other = v[np.clip(partner, 0, None)]
    mean = (own + other) * 0.5
    mask = partner >= 0
    if v.ndim > 1:
        mask = mask[..., None]
    return np.where(mask, mean, absent)
