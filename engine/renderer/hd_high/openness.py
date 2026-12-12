"""Sky openness: how much sky is over a view point.

No OpenGL here -- NumPy over boxes, so it is testable headlessly;
``environment.py`` keeps the casters' boxes and asks. Rays from the view
point toward the upper sky are tested against the boxes of the map's
shadow-casting brushes; the share that reach the sky sets how far the
frame's exposure leans toward daylight.
"""

import math

import numpy as np

#: Directions a view point looks for sky in: straight up and two rings.
OPENNESS_RAYS = np.array(
    [(0.0, 1.0, 0.0)]
    + [(math.cos(a) * 0.5, 0.866, math.sin(a) * 0.5)
       for a in np.linspace(0.0, 2.0 * math.pi, 6, endpoint=False)]
    + [(math.cos(a) * 0.819, 0.574, math.sin(a) * 0.819)
       for a in np.linspace(0.3, 2.0 * math.pi + 0.3, 8, endpoint=False)],
    dtype=np.float64)
OPENNESS_RAYS.flags.writeable = False

#: Every ray climbs at least this steeply, so one that enters a box no
#: higher than ``h`` above the view point has gone no further than
#: ``h * _OPENNESS_SPREAD`` sideways. The true bound is the flattest ray's
#: run over its rise (0.819 / 0.574 = 1.427); the margin is there so that
#: rounding can never leave out a box a ray would be found to enter.
_OPENNESS_SPREAD = 1.5
assert _OPENNESS_SPREAD > 1.02 * float(
    (np.hypot(OPENNESS_RAYS[:, 0], OPENNESS_RAYS[:, 2]) / OPENNESS_RAYS[:, 1]).max())
assert float(OPENNESS_RAYS[:, 1].min()) > 0.0 and float(OPENNESS_RAYS[:, 1].max()) <= 1.0


def _rays_blocked(low, high):
    """Which of :data:`OPENNESS_RAYS` from the origin enter one of the boxes
    *low* .. *high* (``(N, 3)``, relative to the origin): the slab test."""
    rays = OPENNESS_RAYS
    with np.errstate(divide='ignore', invalid='ignore'):
        inverse = 1.0 / rays                                   # (R, 3)
        t0 = low[None, :, :] * inverse[:, None, :]             # (R, N, 3)
        t1 = high[None, :, :] * inverse[:, None, :]
    # A ray parallel to a slab is inside it or not, whatever t is.
    parallel = (rays == 0.0)[:, None, :]
    within = (low[None, :, :] <= 0.0) & (high[None, :, :] >= 0.0)
    near = np.where(parallel, np.where(within, -np.inf, np.inf), np.minimum(t0, t1))
    far = np.where(parallel, np.where(within, np.inf, -np.inf), np.maximum(t0, t1))
    enter = near.max(axis=2)
    leave = far.min(axis=2)
    return ((leave >= np.maximum(enter, 0.0)) & (leave > 0.0)).any(axis=1)


def sky_share_reference(centre, half, origin):
    """The share of :data:`OPENNESS_RAYS` from *origin* that none of the
    boxes *centre* +- *half* stands in the way of: every ray against every
    box. What :func:`sky_share` is held to, value for value."""
    centre = np.asarray(centre).astype(np.float64)
    half = np.asarray(half).astype(np.float64)
    origin = np.asarray(origin, dtype=np.float64)
    # Boxes the view point is inside (a volume it walks through) do not count.
    outside = (np.abs(centre - origin) > half).any(axis=1)
    low = (centre - half)[outside] - origin
    high = (centre + half)[outside] - origin
    if not len(low):
        return 1.0
    return float(1.0 - _rays_blocked(low, high).mean())


def sky_share(centre, half, low, high, origin):
    """:func:`sky_share_reference` from float64 columns worked out before
    (``low = centre - half``, ``high = centre + half``), testing the rays
    only against boxes one of them could enter.

    Every ray goes up, so it can only enter a box that reaches above the
    view point, and only within :data:`_OPENNESS_SPREAD` times that height
    to either side. A box left out is one no ray enters, so the rays found
    blocked -- and the share -- are the reference's exactly."""
    outside = (np.abs(centre - origin) > half).any(axis=1)
    low = low[outside] - origin
    high = high[outside] - origin
    if not len(low):
        return 1.0
    top = np.maximum(low[:, 1], high[:, 1])
    reach = top * _OPENNESS_SPREAD
    near = ((top > 0.0)
            & (np.minimum(low[:, 0], high[:, 0]) <= reach)
            & (np.maximum(low[:, 0], high[:, 0]) >= -reach)
            & (np.minimum(low[:, 2], high[:, 2]) <= reach)
            & (np.maximum(low[:, 2], high[:, 2]) >= -reach))
    return float(1.0 - _rays_blocked(low[near], high[near]).mean())
