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


def wave_amplitudes(params, sizes):
    """Each water row's wave amplitude, world units, as the water pass works
    it out (its ``waveAmp``): from ``water_params`` (height, waves on) and the
    brush's world size."""
    params = np.asarray(params, dtype=np.float64).reshape(-1, 7)
    sizes = np.asarray(sizes, dtype=np.float64).reshape(-1, 3)
    h = params[:, 2].copy()
    h = np.where(h > 2.0, h / 100.0, h)
    amp = np.where(params[:, 3] != 0.0, h * 30.0, 1.2)
    return np.minimum(np.minimum(amp, sizes[:, 1] * 0.45), 30.0)


#: The uniforms a joined brush is drawn with, in order (water.vert Joins).
JOIN_UNIFORMS = ('joinedSides', 'joinLo', 'joinHi', 'seamAmp', 'seamSpread',
                 'seamFlowX', 'seamFlowZ')


def frame_joins(table, time):
    """``{slot: (joinedSides, joinLo, joinHi, seamAmp, seamSpread, seamFlowX,
    seamFlowZ)}`` -- four floats each -- for the water rows of render
    *table* that share a side with another, at frame *time* (seconds; the
    flow has run that long). Every shown water row counts as a neighbour,
    drawn this frame or not, so a join at the screen's edge still holds."""
    from engine import render_table
    n = int(getattr(table, 'count', 0) or 0)
    if n < 2:
        return {}
    bits = table.class_bits[:n]
    rows = np.flatnonzero(((bits & render_table.CLASS_WATER) != 0) & ~table.hidden[:n])
    if len(rows) < 2:
        return {}
    bounds = np.asarray(table.bounds[rows], dtype=np.float64)
    turned = np.asarray(table.rot[rows], dtype=np.float64)
    boxy = (((bits[rows] & render_table.CLASS_HAS_GEOMETRY) == 0)
            & ~np.any(np.abs(turned) > 1.0e-6, axis=1))
    joins = find_joins(bounds[:, 0:3], bounds[:, 3:6], boxy)
    if not joins.joined.any():
        return {}
    amp = wave_amplitudes(table.water_params[rows], bounds[:, 3:6] * 2.0)
    spread = np.clip(np.asarray(table.water_wave_spread[rows], dtype=np.float64), 0.0, 1.0)
    flow = np.asarray(table.water_flow[rows], dtype=np.float64) * float(time)
    seam_amp = seam_values(amp, joins)
    seam_spread = seam_values(spread, joins)
    seam_flow = seam_values(flow, joins)
    joined = joins.joined.astype(np.float64)
    out = {}
    for k in np.flatnonzero(joins.joined.any(axis=1)):
        out[int(rows[k])] = (tuple(joined[k]), tuple(joins.lo[k]), tuple(joins.hi[k]),
                             tuple(seam_amp[k]), tuple(seam_spread[k]),
                             tuple(seam_flow[k, :, 0]), tuple(seam_flow[k, :, 1]))
    return out


def water_bodies(table):
    """The bodies of water touching brushes make: ``(body, lo, hi)`` where
    ``body`` maps the slot of every water row that shares a side with
    another to its body's index, and ``lo`` / ``hi`` (``(bodies, 3)``) are
    each body's combined box. A brush that touches no other water is in no
    body. Every shown water row counts, drawn this frame or not."""
    from engine import render_table
    empty = ({}, np.zeros((0, 3)), np.zeros((0, 3)))
    n = int(getattr(table, 'count', 0) or 0)
    if n < 2:
        return empty
    bits = table.class_bits[:n]
    rows = np.flatnonzero(((bits & render_table.CLASS_WATER) != 0) & ~table.hidden[:n])
    if len(rows) < 2:
        return empty
    bounds = np.asarray(table.bounds[rows], dtype=np.float64)
    turned = np.asarray(table.rot[rows], dtype=np.float64)
    boxy = (((bits[rows] & render_table.CLASS_HAS_GEOMETRY) == 0)
            & ~np.any(np.abs(turned) > 1.0e-6, axis=1))
    joins = find_joins(bounds[:, 0:3], bounds[:, 3:6], boxy)
    if not joins.joined.any():
        return empty
    # Connected brushes, by union-find over the joins.
    parent = list(range(len(rows)))

    def root(k):
        while parent[k] != k:
            parent[k] = parent[parent[k]]
            k = parent[k]
        return k

    for k, partners in enumerate(joins.partner):
        for other in partners:
            if other >= 0:
                a, b = root(k), root(int(other))
                if a != b:
                    parent[b] = a
    members = {}
    for k in np.flatnonzero(joins.joined.any(axis=1)):
        members.setdefault(root(int(k)), []).append(int(k))
    body, lows, highs = {}, [], []
    for index, ks in enumerate(members.values()):
        lows.append((bounds[ks, 0:3] - bounds[ks, 3:6]).min(axis=0))
        highs.append((bounds[ks, 0:3] + bounds[ks, 3:6]).max(axis=0))
        for k in ks:
            body[int(rows[k])] = index
    return body, np.asarray(lows), np.asarray(highs)


def body_probes(lo, hi, positions, radii, usable):
    """For each body of water (its box *lo* / *hi*), the index of the probe
    it reflects, or -1: of the *usable* probes whose radius reaches the box,
    the one nearest to it, then nearest its centre (several probes may stand
    over the water). One probe for the whole body, so touching brushes
    reflect the same snapshot."""
    lo = np.asarray(lo, dtype=np.float64).reshape(-1, 3)
    hi = np.asarray(hi, dtype=np.float64).reshape(-1, 3)
    positions = np.asarray(positions, dtype=np.float64).reshape(-1, 3)
    radii = np.asarray(radii, dtype=np.float64).reshape(-1)
    usable = np.asarray(usable, dtype=bool).reshape(-1)
    if not len(lo) or not len(positions):
        return np.full(len(lo), -1, dtype=np.int64)
    nearest = np.clip(positions[None, :, :], lo[:, None, :], hi[:, None, :])
    to_box = np.sqrt(((nearest - positions[None, :, :]) ** 2).sum(axis=2))
    centre = (lo + hi) * 0.5
    to_centre = np.sqrt(((centre[:, None, :] - positions[None, :, :]) ** 2).sum(axis=2))
    reaches = (to_box <= radii[None, :]) & usable[None, :]
    rank = np.where(reaches, to_box * 1.0e6 + to_centre, np.inf)
    chosen = rank.argmin(axis=1)
    return np.where(reaches.any(axis=1), chosen, -1)
