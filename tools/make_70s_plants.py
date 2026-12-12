#!/usr/bin/env python3
"""Make late-1970s office and interior plants into ``assets/models_plants.fiopak``.

Rubber plants, snake plants, spider plants (one in a macrame hanger), yucca
canes, a dragon tree, kentia and parlour palms, a split-leaf plant on a moss
pole, a Boston fern on a walnut stand, an umbrella tree, trailing pothos,
cacti and succulents, a cast-iron plant, a weeping fig and two planter
troughs for office-landscape room dividers -- in glazed ceramic,
terracotta, white fibreglass, orange lacquer, chrome, copper, wicker and
walnut slats.

Built on tools/make_70s_models.py (its lathes, sweeps, tubes and leaves, its
writer and its materials) with leaf shapes made here: bent
blades whose midrib droops and twists, edges that fold, cup and ripple and
variegation by strips, bands and streaks (``blade``); heart and split leaves
on a polar grid (``polar_leaf``); feathery fronds (``frond``); rounded
square planters (``rlathe``). Every plant is grown from a fixed random seed,
so the files come out the same each time.

Modelled in centimetres and written in Fio units (times CM), Y up, standing
on y 0 with the pot centred on x and z. Plants have no front, except the
pothos (its longest trails go towards +Z), the split-leaf plant (its leaves
spread mostly along X) and the troughs (long along X).
The hanging spider plant's lowest point (its tassel) is at y 0 and its ring
at the top: hang it by the ring.

Every plant is in the plants pack, ``assets/models_plants.fiopak``, under
``assets/models/plants/`` (see tools/make_office_pack.py), with its own
material library ``plants_1970s.mtl`` (the materials the plants use, from
tools/make_70s_models.py's list). The ficus and the orange planter, made by
tools/make_70s_models.py (``PLANTERS``), are written here too.

    python3 tools/make_70s_plants.py [OUT_DIR]
    (default: into assets/models_plants.fiopak under assets/models/plants/;
    with OUT_DIR, OUT_DIR/plants_1970s.mtl and OUT_DIR/*.obj)
"""

from __future__ import annotations

import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_70s_models as m70  # noqa: E402
import make_office_pack  # noqa: E402
from make_70s_models import (  # noqa: E402
    Mesh, _grid_normals, _leaf_quads, _unit, bezier, box, circle, cylinder, lathe, sphere, sweep, tube, xf, xfs,
    wind_by_normals)

CM = m70.CM
MTL = 'plants_1970s.mtl'
FOLDER = make_office_pack.PLANTS_FOLDER
PACK = make_office_pack.PLANTS_PACK
#: Where the plants were before they had a pack of their own: taken out of
#: the 1970s pack when the plants are written.
OLD_MEMBERS = (m70.FOLDER + 'plants/', m70.FOLDER + 'Ficus_Planter.obj', m70.FOLDER + 'Orange_Planter.obj')
UP = np.array([0.0, 1.0, 0.0])


# --- leaf geometry ------------------------------------------------------------

def frame(d, up=UP):
    """Unit (along, side, normal) for a leaf pointing *d* with its face
    towards *up*."""
    d = _unit(d)
    up = np.asarray(up, dtype=np.float64)
    side = np.cross(d, up)
    if np.linalg.norm(side) < 1e-6:
        side = np.cross(d, (1.0, 0.0, 0.0) if abs(d[0]) < 0.9 else (0.0, 0.0, 1.0))
    side = _unit(side)
    return d, side, np.cross(side, d)


def _rib(base, d, side, n, length, droop, power, twist, u_lo=0.0):
    """Samples of a midrib that leaves *base* along *d* and bends towards
    -*n* by *droop* radians at *length* (as s ** *power*), twisting about
    itself by *twist*: (u, point, side, normal)."""
    lo = np.linspace(min(u_lo, 0.0), 0.0, 12) if u_lo < 0.0 else np.zeros(1)
    us = np.unique(np.concatenate([lo, np.linspace(0.0, length, 40)]))
    s = us / max(length, 1e-9)
    phi = droop * np.sign(s) * np.abs(s) ** power
    T = np.cos(phi)[:, None] * d - np.sin(phi)[:, None] * n
    N0 = np.sin(phi)[:, None] * d + np.cos(phi)[:, None] * n
    tau = twist * s
    S = np.cos(tau)[:, None] * side + np.sin(tau)[:, None] * N0
    N = -np.sin(tau)[:, None] * side + np.cos(tau)[:, None] * N0
    du = np.diff(us)[:, None]
    cum = np.vstack([np.zeros(3), np.cumsum((T[1:] + T[:-1]) * 0.5 * du, axis=0)])
    i0 = int(np.searchsorted(us, 0.0))
    return us, np.asarray(base, dtype=np.float64) + cum - cum[i0], S, N


def _bend(U, V, H, rib):
    us, M, S, N = rib
    u = U.ravel()

    def at(a):
        return np.stack([np.interp(u, us, a[:, k]) for k in range(3)], -1)

    P = at(M) + at(S) * V.ravel()[:, None] + at(N) * H.ravel()[:, None]
    return P.reshape(U.shape + (3,))


def sheet(P, mat, hint, double=True, gap=0.05, back=None):
    """Meshes over the grid *P* (nu, nv, 3), each quad in the material
    *mat* names (one name, or an (nu-1, nv-1) array of names, None for a
    hole), facing *hint*; with *double*, a back face *gap* behind (in
    *back*, if given)."""
    P = np.asarray(P, dtype=np.float64)
    nu, nv = P.shape[:2]
    N = _grid_normals(P)
    hint = np.asarray(hint, dtype=np.float64)
    if float(np.sum(N * hint)) < 0.0:
        N = -N
    if isinstance(mat, str):
        M = np.full((nu - 1, nv - 1), mat, dtype=object)
    else:
        M = np.asarray(mat, dtype=object)
    idx = np.arange(nu * nv).reshape(nu, nv)
    a, b, c, d = idx[:-1, :-1], idx[1:, :-1], idx[1:, 1:], idx[:-1, 1:]
    v, n = P.reshape(-1, 3), N.reshape(-1, 3)
    out = []
    for name in sorted({x for x in M.ravel() if x is not None}):
        sel = M == name
        f = np.concatenate([np.stack([a[sel], b[sel], c[sel]], -1), np.stack([a[sel], c[sel], d[sel]], -1)])
        used = np.unique(f)
        remap = np.full(nu * nv, -1)
        remap[used] = np.arange(len(used))
        f = remap[f]
        out.append(wind_by_normals(Mesh(name, v[used], n[used], f)))
        if double:
            out.append(wind_by_normals(Mesh(back or name, v[used] - n[used] * gap, -n[used], f)))
    return out


def taper(a=0.6, b=0.8):
    """A leaf's half-width along it, 0 at both ends, peaking at 1: blunt
    at the base for small *a*, pointed at the tip for large *b*."""
    peak = (a / (a + b)) ** a * (b / (a + b)) ** b

    def fn(s):
        s = np.clip(s, 0.0, 1.0)
        return s ** a * (1.0 - s) ** b / peak
    return fn


def strap(base_len=0.08, tip=0.35):
    """Nearly parallel sides narrowing to a point (strap and sword leaves)."""
    def fn(s):
        s = np.clip(s, 0.0, 1.0)
        return np.clip(s / base_len, 0.0, 1.0) ** 0.5 * (1.0 - s) ** tip * (1.0 + 0.15 * np.sin(math.pi * s))
    return fn


def blade(mat, base, d, up, length, width, shape, nu=8, nv=5, s_pts=None, t_pts=None, droop=0.4, power=2.0,
          fold=0.0, cup=0.0, twist=0.0, wave=0.0, wave_n=3.0, phase=0.0, double=True, back=None, gap=0.05):
    """A leaf blade from *base* along *d*, face towards *up*: *length* by
    *width*, its half-width along it given by *shape* (0..1 -> 0..1).

    The midrib droops by *droop* radians at the tip and twists by *twist*;
    the edges rise *fold* times their distance from the midrib (a V; less
    than 0 folds them down), *cup* curls them up, *wave* ripples them. *mat*
    is a material, or a function (s, t) -> material or None of the quad
    centres (s 0..1 along, t -1..1 across) for variegation and holes."""
    d, side, n = frame(d, up)
    s = np.asarray(s_pts if s_pts is not None else np.linspace(0.0, 1.0, nu), dtype=np.float64)
    t = np.asarray(t_pts if t_pts is not None else np.linspace(-1.0, 1.0, nv), dtype=np.float64)
    S, T = np.meshgrid(s, t, indexing='ij')
    W = 0.5 * width * shape(S)
    U, V = S * length, T * W
    H = fold * np.abs(V) + cup * T * T * W + wave * W * np.abs(T) * np.sin(wave_n * math.pi * S + phase)
    P = _bend(U, V, H, _rib(base, d, side, n, length, droop, power, twist))
    if callable(mat):
        sc, tc = (s[1:] + s[:-1]) / 2.0, (t[1:] + t[:-1]) / 2.0
        mat = np.array([[mat(a, b) for b in tc] for a in sc], dtype=object)
    return sheet(P, mat, n, double, gap, back)


def polar_leaf(mat, base, d, up, length, radius, angles, rings=10, droop=0.5, power=2.0, cup=0.1, fold=0.05,
               twist=0.0, cuts=(), holes=None, double=True, gap=0.05):
    """A heart-shaped leaf on a polar grid round its stalk's joint *base*:
    *radius* (angle in degrees, 0 to the tip -> fraction of *length*) is its
    outline, sampled at *angles*. *cuts* are angles (degrees) slit from the
    edge in to the given fraction of the radius, (angle, depth); *holes*
    (rho, angle) -> bool makes windows."""
    d, side, n = frame(d, up)
    th = np.asarray(angles, dtype=np.float64)
    rho = np.linspace(0.0, 1.0, rings)
    R, TH = np.meshgrid(rho, th, indexing='ij')
    r = radius(TH) * length * R
    U, V = r * np.cos(np.radians(TH)), r * np.sin(np.radians(TH))
    W = np.maximum(np.abs(V), 1e-9)
    H = cup * V * V / max(length, 1e-9) + fold * W
    P = _bend(U, V, H, _rib(base, d, side, n, length, droop, power, twist, u_lo=float(U.min())))
    rc, tc = (rho[1:] + rho[:-1]) / 2.0, (th[1:] + th[:-1]) / 2.0
    M = np.full((rings - 1, len(th) - 1), mat, dtype=object)
    for j in range(len(th) - 1):
        for angle, depth in cuts:
            if th[j] <= angle <= th[j + 1] or abs(tc[j] - angle) < 1e-6:
                M[rc > 1.0 - depth, j] = None
        if holes is not None:
            for i in range(rings - 1):
                if holes(rc[i], tc[j]):
                    M[i, j] = None
    return sheet(P, M, n, double, gap)


def heart(tip=1.0, side=0.62, lobe=0.5, sinus=0.25, sinus_at=165.0):
    """A heart-leaf outline for :func:`polar_leaf`."""
    a = [0.0, 20.0, 45.0, 70.0, 95.0, 120.0, 140.0, sinus_at - 12.0, sinus_at]
    f = [tip, tip * 0.86 + side * 0.04, side * 1.18, side * 1.06, side, side * 0.95 + lobe * 0.02,
         lobe * 1.02, lobe * 0.84, sinus]

    def fn(theta):
        return np.interp(np.abs(theta), a, f)
    return fn


def heart_angles(sinus_at=165.0, count=24, cuts=()):
    """Angles for :func:`polar_leaf`, with a narrow pair round each cut."""
    base = list(np.linspace(-sinus_at, sinus_at, count))
    for angle, _ in cuts:
        base += [angle - 1.8, angle + 1.8]
        base = [x for x in base if abs(x - angle) > 1.75 or abs(abs(x - angle) - 1.8) < 1e-9]
    return sorted(set(round(x, 4) for x in base))


def small_leaves(material, bases, dirs, ups, lengths, widths, fold=0.25, droop=0.15, gap=0.04):
    """Many small double-sided leaves with a rounded outline (16 triangles
    each), as one mesh: for figs and plantlets."""
    bases = np.asarray(bases, dtype=np.float64)
    count = len(bases)
    if not count:
        return []
    D = _unit(np.asarray(dirs, dtype=np.float64))
    Uu = np.asarray(ups, dtype=np.float64)
    S = np.cross(D, Uu)
    bad = np.linalg.norm(S, axis=1) < 1e-6
    S[bad] = np.cross(D[bad], (1.0, 0.0, 0.0))
    S = _unit(S)
    N = np.cross(S, D)
    L = np.asarray(lengths, dtype=np.float64)[:, None]
    W = np.asarray(widths, dtype=np.float64)[:, None]
    # base, m1, m2, tip, L1, R1, L2, R2: (along, across, lift)
    local = [(0.0, 0.0, 0.0), (0.3, 0.0, 0.0), (0.66, 0.0, 0.0), (1.0, 0.0, 0.0),
             (0.3, -0.48, 1.0), (0.3, 0.48, 1.0), (0.66, -0.42, 1.0), (0.66, 0.42, 1.0)]
    pts = []
    for a, c, lift in local:
        drop = droop * a * a
        pts.append(bases + D * (L * a) + S * (W * c) - N * (L * drop) - N * (W * fold * lift))
    V = np.stack(pts, 1)                                   # (count, 8, 3)
    tris = np.array([(0, 1, 4), (0, 5, 1), (1, 6, 4), (1, 2, 6), (1, 7, 2), (1, 5, 7), (2, 3, 6), (2, 7, 3)])
    e1 = V[:, tris[:, 1]] - V[:, tris[:, 0]]
    e2 = V[:, tris[:, 2]] - V[:, tris[:, 0]]
    fn = np.cross(e1, e2)                                  # (count, 8, 3)
    vn = np.zeros_like(V)
    for k in range(3):
        np.add.at(vn, (slice(None), tris[:, k]), fn)
    vn = _unit(vn)
    flip = np.einsum('ij,ij->i', vn.mean(axis=1), N) < 0
    vn[flip] *= -1.0
    off = np.arange(count)[:, None, None] * 8
    faces = (tris[None, :, :] + off).reshape(-1, 3)
    front = wind_by_normals(Mesh(material, V.reshape(-1, 3), vn.reshape(-1, 3), faces))
    back = wind_by_normals(Mesh(material, (V - vn * gap).reshape(-1, 3), -vn.reshape(-1, 3), faces))
    return [front, back]


def stalk(material, path, r0, r1, segments=6, caps=False):
    path = np.asarray(path, dtype=np.float64)
    return tube(material, path, np.linspace(r0, r1, len(path)), segments, caps=caps)


def along(path, s):
    """The point and unit tangent at fraction *s* of the way along *path*."""
    path = np.asarray(path, dtype=np.float64)
    seg = np.diff(path, axis=0)
    lengths = np.linalg.norm(seg, axis=1)
    cum = np.concatenate([[0.0], np.cumsum(lengths)])
    x = s * cum[-1]
    i = int(min(max(np.searchsorted(cum, x) - 1, 0), len(seg) - 1))
    f = (x - cum[i]) / max(lengths[i], 1e-9)
    return path[i] + seg[i] * f, _unit(seg[i])


def horiz(az):
    return np.array([math.cos(az), 0.0, math.sin(az)])


GOLDEN = math.radians(137.5)


# --- planters -------------------------------------------------------------------

def rlathe(material, profile, cx, cz, per_corner=6, smooth=50.0, centre=(0.0, 0.0, 0.0)):
    """A rounded-rectangle surface of revolution: :func:`lathe` round a
    core rectangle of half sizes *cx*, *cz* (the profile's radius is the
    distance out from the core), capped where the profile meets r 0."""
    p = [np.asarray(q, dtype=np.float64) for q in profile]
    p = [q for i, q in enumerate(p) if i == 0 or np.linalg.norm(q - p[i - 1]) > 1e-9]
    normals = []
    for i in range(len(p) - 1):
        dd = p[i + 1] - p[i]
        normals.append(np.array([dd[1], -dd[0]]) / np.linalg.norm(dd))
    cos_limit = math.cos(math.radians(smooth))
    angles, gx, gz = [], [], []
    for qd, (sx, sz) in enumerate(((1, 1), (1, -1), (-1, -1), (-1, 1))):
        for k in range(per_corner + 1):
            angles.append(math.radians(90.0 * qd + 90.0 * k / per_corner))
            gx.append(sx)
            gz.append(sz)
    sin_t, cos_t = np.sin(angles), np.cos(angles)
    gx, gz = np.array(gx, dtype=np.float64) * cx, np.array(gz, dtype=np.float64) * cz
    w = len(angles)
    ox, oy, oz = centre
    verts, norms, faces = [], [], []
    count = len(normals)
    for i, nrm in enumerate(normals):
        ends = []
        for j, other in ((i, i - 1), (i + 1, i + 1)):
            m = nrm
            if 0 <= other < count and other != i and float(np.dot(nrm, normals[other])) > cos_limit:
                m = _unit(nrm + normals[other])
            if p[j][0] < 1e-6:
                m = np.array([0.0, 1.0 if m[1] >= 0 else -1.0])
            ends.append((p[j], m))
        base = len(verts)
        for (q, m) in ends:
            for k in range(w):
                verts.append((ox + gx[k] + q[0] * sin_t[k], oy + q[1], oz + gz[k] + q[0] * cos_t[k]))
                norms.append((m[0] * sin_t[k], m[1], m[0] * cos_t[k]))
        for k in range(w):
            k1 = (k + 1) % w
            a, b = base + k, base + k1
            c, d = base + w + k1, base + w + k
            faces += [(a, b, c), (a, c, d)]
    out = [wind_by_normals(Mesh(material, verts, norms, faces))]
    for j, nrm_i in ((0, 0), (len(p) - 1, count - 1)):
        if p[j][0] < 1e-6:
            sign = 1.0 if normals[nrm_i][1] >= 0 else -1.0
            y = oy + p[j][1]
            quad = [(ox - cx, y, oz - cz), (ox + cx, y, oz - cz), (ox + cx, y, oz + cz), (ox - cx, y, oz + cz)]
            out.append(wind_by_normals(Mesh(material, quad, [(0.0, sign, 0.0)] * 4, [(0, 1, 2), (0, 2, 3)])))
    return out


def soil(rng, r, y, mound=0.8, bump=0.35, segments=40, rings=7, material='soil', centre=(0.0, 0.0)):
    """A round soil top of radius *r* at height *y* (its edge), slightly
    mounded and lumpy, reaching down 2 cm at its rim to meet the pot wall."""
    rho = np.linspace(0.0, 1.0, rings)
    th = np.linspace(0.0, 2.0 * math.pi, segments + 1)
    R, TH = np.meshgrid(rho, th, indexing='ij')
    noise = rng.normal(0.0, bump, R.shape) * (R < 0.999)
    noise[:, -1] = noise[:, 0]
    Y = y + mound * (1.0 - R * R) + noise * np.sin(math.pi * np.clip(R, 0, 1)) ** 0.5
    P = np.stack([centre[0] + R * r * np.cos(TH), Y, centre[1] + R * r * np.sin(TH)], -1)
    skirt = P[-1:].copy()
    skirt[..., 1] -= 2.0
    P = np.concatenate([P, skirt], axis=0)
    return sheet(P, material, UP, double=False)


def soil_rect(rng, hw, hd, y, bump=0.35, step=6.0, material='soil', centre=(0.0, 0.0), corner=1.2):
    """A lumpy oblong soil top of half sizes *hw*, *hd* at height *y*, its
    corners rounded to *corner* to sit inside a rounded planter."""
    nx, nz = max(int(2 * hw / step), 2) + 1, max(int(2 * hd / step), 2) + 1
    X, Z = np.meshgrid(np.linspace(-hw, hw, nx), np.linspace(-hd, hd, nz), indexing='ij')
    cx, cz = hw - corner, hd - corner
    dx, dz = np.maximum(np.abs(X) - cx, 0.0), np.maximum(np.abs(Z) - cz, 0.0)
    dist = np.hypot(dx, dz)
    k = np.where(dist > corner, corner / np.maximum(dist, 1e-9), 1.0)
    X = np.sign(X) * (np.minimum(np.abs(X), cx) + dx * k)
    Z = np.sign(Z) * (np.minimum(np.abs(Z), cz) + dz * k)
    edge = np.zeros(X.shape, dtype=bool)
    edge[0, :] = edge[-1, :] = edge[:, 0] = edge[:, -1] = True
    Y = y + (rng.normal(0.0, bump, X.shape) + 0.4) * ~edge
    P = np.stack([centre[0] + X, Y, centre[1] + Z], -1)
    return sheet(P, material, UP, double=False)


def _rim_profile(outer, inner, top, soil_y, bead=0.8):
    """Profile points over a rounded rim from *outer* to *inner* at *top*,
    then down inside to below the soil and in to the axis."""
    pts = []
    mid = (outer + inner) / 2.0
    half = (outer - inner) / 2.0
    for k in range(7):
        a = math.pi * k / 6.0
        pts.append((mid + half * math.cos(a), top - bead + bead * math.sin(a) + (half - bead) * 0.0))
    pts += [(inner, top - bead - 1.0), (inner - 0.2, soil_y - 2.5), (0.0, soil_y - 2.5)]
    return pts


def glazed_pot(rng, material, h, r_foot, r_belly, r_rim, belly=0.55, wall=1.1, soil_drop=2.5, segments=48,
               soil_mat='soil'):
    """A glazed ceramic pot: a foot ring, a full curved body and a rolled
    rim, soil inside. Returns (parts, soil height, soil radius)."""
    curve = bezier((r_foot, 1.0), (r_belly * 1.06, h * belly * 0.55), (r_belly * 1.02, h * (0.5 + belly * 0.5)),
                   (r_rim, h - 1.2), 12)
    prof = [(0.0, 0.9), (r_foot - 1.4, 0.9), (r_foot - 1.0, 0.0), (r_foot - 0.3, 0.0), (r_foot, 0.4)]
    prof += [tuple(q) for q in curve[1:]]
    soil_y = h - soil_drop
    prof += _rim_profile(r_rim + 0.5, r_rim - wall, h, soil_y)
    parts = [lathe(material, prof, segments, smooth=38.0)]
    parts += soil(rng, r_rim - wall - 0.1, soil_y)
    return parts, soil_y, r_rim - wall


def terracotta_pot(rng, r_top, h, saucer=True, segments=44):
    """A classic flowerpot: tapered body under a deep collar, and a saucer."""
    r_base = r_top * 0.74
    collar = h * 0.17
    prof = [(0.0, 0.0), (r_base - 0.6, 0.0), (r_base, 0.6), (r_top - 0.9, h - collar - 0.3),
            (r_top + 0.2, h - collar), (r_top + 0.8, h - collar + 0.6), (r_top + 0.8, h - 0.5),
            (r_top + 0.5, h), (r_top - 1.0, h), (r_top - 1.3, h - 0.6), (r_top - 1.6, h - 4.5),
            (0.0, h - 4.5)]
    parts = [lathe('terracotta', prof, segments, smooth=35.0)]
    if saucer:
        rs = r_base + 3.0
        parts.append(lathe('terracotta', [(0.0, 0.0), (rs - 2.0, 0.0), (rs - 1.2, 0.3), (rs, 2.6), (rs - 0.5, 2.9),
                                          (rs - 1.2, 1.2), (rs - 2.2, 0.9), (0.0, 0.9)], segments, smooth=35.0))
        parts = [xf(parts[0], offset=(0.0, 0.9, 0.0)), parts[1]]
        h += 0.9
    soil_y = h - 2.2
    parts += soil(rng, r_top - 1.5, soil_y)
    return parts, soil_y, r_top - 1.4


def cylinder_planter(rng, material, r, h, plinth='recess_dark', edge=0.8, segments=56):
    """A straight cylinder planter with rounded edges standing on a dark
    recessed plinth (the 1970s shadow gap)."""
    ph = 2.5
    parts = [lathe(plinth, [(0.0, 0.0), (r - 2.0, 0.0), (r - 2.0, ph + 0.5), (0.0, ph + 0.5)], segments)]
    prof = [(0.0, ph), (r - edge, ph), (r, ph + edge)]
    prof += [(r, h - edge)]
    prof += [(r - edge * (1 - math.cos(a)), h - edge + edge * math.sin(a)) for a in np.linspace(0.3, math.pi / 2, 4)]
    soil_y = h - 3.0
    prof += [(r - 1.6, h), (r - 1.6, soil_y - 2.5), (0.0, soil_y - 2.5)]
    parts.append(lathe(material, prof, segments, smooth=35.0))
    parts += soil(rng, r - 1.7, soil_y)
    return parts, soil_y, r - 1.6


def bowl_planter(rng, material, r, h, segments=56):
    """A white fibreglass bowl on a short flared foot."""
    rf = r * 0.42
    foot_h = h * 0.22
    bowl = bezier((r * 0.28, foot_h), (r * 0.75, foot_h - 1.0), (r * 1.02, h * 0.55), (r, h - 1.0), 12)
    prof = [(0.0, 0.0), (rf - 0.6, 0.0), (rf, 0.6), (rf * 0.85, 2.0), (r * 0.3, foot_h * 0.7),
            (r * 0.28, foot_h - 0.5)]
    prof += [tuple(q) for q in bowl]
    soil_y = h - 3.5
    prof += _rim_profile(r + 0.3, r - 1.8, h, soil_y, bead=1.0)
    parts = [lathe(material, prof, segments, smooth=40.0)]
    parts += soil(rng, r - 1.9, soil_y)
    return parts, soil_y, r - 1.8


def square_planter(rng, material, hw, hd, h, r=3.0, plinth='recess_dark', wall=1.6, soil_drop=3.0, per_corner=5):
    """A rounded-square (or oblong) planter of half sizes *hw*, *hd* on a
    recessed plinth."""
    cx, cz = hw - r, hd - r
    ph = 2.5
    parts = rlathe(plinth, [(0.0, 0.0), (r - 1.6, 0.0), (r - 1.6, ph + 0.5), (0.0, ph + 0.5)], cx, cz,
                   per_corner)
    soil_y = h - soil_drop
    prof = [(0.0, ph), (r - 0.6, ph), (r, ph + 0.6), (r, h - 0.7), (r - 0.25, h - 0.1), (r - 0.7, h),
            (r - wall + 0.25, h), (r - wall, h - 0.4), (r - wall, soil_y - 2.5), (0.0, soil_y - 2.5)]
    parts += rlathe(material, prof, cx, cz, per_corner, smooth=40.0)
    parts += soil_rect(rng, hw - wall, hd - wall, soil_y, corner=r - wall)
    return parts, soil_y, (hw - wall, hd - wall)


def wicker_basket(rng, r_base, r_top, h, segments=80, rows_per_cm=0.45):
    """A woven wicker basket: over-and-under strands round thin stakes,
    a wrapped rolled rim, soil at the top."""
    rows = int(h * rows_per_cm)
    ys = np.linspace(0.6, h - 1.2, rows * 3 + 1)
    th = np.linspace(0.0, 2.0 * math.pi, segments + 1)
    stakes = segments // 5
    Y, TH = np.meshgrid(ys, th, indexing='ij')
    f = (Y - ys[0]) / (ys[-1] - ys[0])
    radius = r_base + (r_top - r_base) * (f ** 0.9) + 0.8 * np.sin(math.pi * f)
    row = (Y - ys[0]) / (ys[-1] - ys[0]) * rows
    frac = row - np.floor(row)
    bulge = np.sin(math.pi * frac) ** 0.7
    over = np.cos(TH * stakes + math.pi * np.floor(row))
    radius = radius + 0.45 * bulge * (0.55 + 0.45 * over) - 0.2
    P = np.stack([radius * np.sin(TH), Y, radius * np.cos(TH)], -1)
    hint = np.stack([np.sin(TH), np.zeros_like(TH), np.cos(TH)], -1)
    parts = sheet(P, 'wicker', hint, double=False)
    parts.append(lathe('wicker', [(0.0, 0.0), (r_base - 0.8, 0.0), (r_base + 0.2, 0.8), (0.0, 0.8)], 48))
    rim = np.array([(r_top * math.sin(a), h - 0.4, r_top * math.cos(a))
                    for a in np.linspace(0.0, 2.0 * math.pi, 97)[:-1]])
    parts += sweep('wicker', rim, circle(1.1, 8), UP, closed=True, smooth_after=True)
    wrap = []
    turns = 50
    for a in np.linspace(0.0, 2.0 * math.pi, 321):
        c = np.array([r_top * math.sin(a), h - 0.4, r_top * math.cos(a)])
        out = horiz(math.pi / 2 - a)
        b = a * turns
        wrap.append(c + out * 1.15 * math.cos(b) + UP * 1.15 * math.sin(b))
    parts += tube('wicker', wrap, 0.32, 4, caps=False)
    # The lining pot inside.
    inner = r_top - 2.4
    parts.append(lathe('plastic_black', [(inner + 0.4, h - 0.4), (inner, h - 1.0), (inner - 0.6, h - 8.0),
                                         (0.0, h - 8.0)], 40))
    soil_y = h - 3.0
    parts += soil(rng, inner - 0.2, soil_y)
    return parts, soil_y, inner - 0.2


def copper_pot(rng, r, h, segments=56):
    """A spun copper cachepot: straight sides with rolled bands top and
    bottom and a pair of ring handles."""
    prof = [(0.0, 0.0), (r - 1.2, 0.0), (r - 0.6, 0.3), (r, 1.4), (r + 0.4, 1.9), (r, 2.4), (r * 1.02, h * 0.5),
            (r * 1.06, h - 2.6), (r * 1.06 + 0.5, h - 2.0), (r * 1.06 + 0.7, h - 1.2), (r * 1.06 + 0.4, h - 0.2),
            (r * 1.06 - 0.3, h), (r * 1.06 - 0.8, h - 0.4), (r * 1.06 - 1.0, h - 3.5), (0.0, h - 3.5)]
    parts = [lathe('copper', prof, segments, smooth=35.0)]
    rr = r * 1.06 + 0.3
    for side in (-1.0, 1.0):
        y = h - 6.0
        parts.append(cylinder('copper', (side * (rr + 0.4), y - 1.0, 0.0), 2.0, 0.9, 12))
        ring = [(side * (rr + 2.4) + side * 2.0 * math.sin(a), y - 2.2 + 2.0 * math.cos(a), 0.0)
                for a in np.linspace(0.0, 2.0 * math.pi, 25)[:-1]]
        parts += sweep('copper', np.array(ring), circle(0.35, 6), (0.0, 0.0, 1.0), closed=True, smooth_after=True)
    soil_y = h - 3.0
    parts += soil(rng, r * 1.06 - 1.1, soil_y)
    return parts, soil_y, r * 1.06 - 1.0


def walnut_stand(height, top=34.0):
    """A tall 1970s walnut plant stand: a square tapered column on a plinth
    under a square top."""
    parts = []
    parts += rlathe('walnut_dark', [(0.0, 0.0), (2.5, 0.0), (3.0, 0.5), (3.0, 3.5), (2.6, 4.0), (0.0, 4.0)],
                    13.0, 13.0, 4)
    col = height - 7.0
    parts += [deform_taper(box('walnut', (-6.0, 4.0, -6.0), (6.0, 4.0 + col, 6.0), 0.8, rounds=2), 4.0, 4.0 + col,
                           1.25, 0.85)]
    parts += rlathe('walnut', [(0.0, height - 3.0), (2.4, height - 3.0), (3.0, height - 2.5), (3.0, height - 0.5),
                               (2.5, height), (0.0, height)], top / 2.0 - 3.0, top / 2.0 - 3.0, 4)
    return parts


def deform_taper(mesh, y0, y1, s0, s1):
    """*mesh* scaled across x and z from *s0* at *y0* to *s1* at *y1*."""
    v = mesh.v.copy()
    f = np.clip((v[:, 1] - y0) / (y1 - y0), 0.0, 1.0)
    s = s0 + (s1 - s0) * f
    v[:, 0] *= s
    v[:, 2] *= s
    return Mesh(mesh.material, v, mesh.n, mesh.f)


def slat_box(rng, hw, hd, h, slat=9.0, gap=1.2):
    """A walnut-slat planter box: corner posts, horizontal slats on all four
    sides with shadow gaps, a mitred cap rail, a dark liner and soil."""
    parts = []
    post = 4.5
    for sx in (-1, 1):
        for sz in (-1, 1):
            x, z = sx * (hw - post / 2.0), sz * (hd - post / 2.0)
            parts.append(box('walnut_dark', (x - post / 2, 0.0, z - post / 2), (x + post / 2, h - 3.0, z + post / 2),
                             0.5, rounds=2))
    count = int((h - 6.0) // (slat + gap))
    y = 3.5
    for k in range(count):
        y0, y1 = y + k * (slat + gap), y + k * (slat + gap) + slat
        tone = 'walnut' if k % 2 == 0 else 'walnut_veneer'
        parts.append(box(tone, (-hw + post, y0, hd - 2.6), (hw - post, y1, hd - 0.6), 0.4, rounds=2))
        parts.append(box(tone, (-hw + post, y0, -hd + 0.6), (hw - post, y1, -hd + 2.6), 0.4, rounds=2))
        parts.append(box(tone, (hw - 2.6, y0, -hd + post), (hw - 0.6, y1, hd - post), 0.4, rounds=2))
        parts.append(box(tone, (-hw + 0.6, y0, -hd + post), (-hw + 2.6, y1, hd - post), 0.4, rounds=2))
    parts.append(box('recess_dark', (-hw + 2.6, 2.0, -hd + 2.6), (hw - 2.6, h - 3.0, hd - 2.6), 0.3, rounds=1))
    cap = 4.0
    parts.append(box('walnut', (-hw - 0.5, h - 3.0, hd - cap), (hw + 0.5, h, hd + 0.5), 0.6, rounds=2))
    parts.append(box('walnut', (-hw - 0.5, h - 3.0, -hd - 0.5), (hw + 0.5, h, -hd + cap), 0.6, rounds=2))
    parts.append(box('walnut', (hw - cap, h - 3.0, -hd + cap), (hw + 0.5, h, hd - cap), 0.6, rounds=2))
    parts.append(box('walnut', (-hw - 0.5, h - 3.0, -hd + cap), (-hw + cap, h, hd - cap), 0.6, rounds=2))
    soil_y = h - 4.0
    parts += soil_rect(rng, hw - cap, hd - cap, soil_y, corner=0.3)
    return parts, soil_y, (hw - cap, hd - cap)


# --- growers ---------------------------------------------------------------------
# Each returns a list of meshes for a plant rooted at *at* (the soil top).

def grow_rubber(rng, at, height, leaf_len=28.0, branches=0, lean=0.0):
    """Ficus elastica: a stem with big glossy oval leaves spiralling up it on
    short stalks, pale midribs, a red sheath at each growing tip."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    stems = []
    az0 = rng.uniform(0, 2 * math.pi)
    top = at + np.array([math.cos(az0) * lean, height, math.sin(az0) * lean])
    main = bezier(at - (0, 3.0, 0), at + (0, height * 0.4, 0), top - np.array([0, height * 0.25, 0]) + horiz(az0) * 3,
                  top, 16)
    stems.append((main, 1.6, 0.7, 0.18))
    for b in range(branches):
        s0 = rng.uniform(0.45, 0.65)
        p0, _ = along(main, s0)
        az = az0 + math.pi * (0.6 + b) + rng.uniform(-0.4, 0.4)
        blen = height * (1.0 - s0) * rng.uniform(0.7, 0.95)
        p3 = p0 + horiz(az) * blen * 0.45 + UP * blen * 0.85
        bp = bezier(p0, p0 + horiz(az) * blen * 0.35 + UP * blen * 0.15, p3 - UP * blen * 0.3, p3, 10)
        stems.append((bp, 0.8, 0.5, 0.0))
    for path, r0, r1, s_start in stems:
        parts += stalk('bark' if r0 > 1.0 else 'stem_green', path, r0, r1, 8)
        total = float(np.sum(np.linalg.norm(np.diff(path, axis=0), axis=1)))
        count = int(total * (1.0 - s_start) / 3.6)
        phase = rng.uniform(0, 2 * math.pi)
        for k in range(count):
            s = s_start + (1.0 - s_start) * (k + 0.5) / count
            p, tng = along(path, min(s, 0.985))
            youth = (s - s_start) / (1.0 - s_start)          # 1 at the tip
            az = phase + GOLDEN * k + rng.uniform(-0.25, 0.25)
            out = horiz(az)
            size = leaf_len * (1.0 - 0.5 * youth ** 3) * rng.uniform(0.85, 1.1)
            rise = 0.9 - 0.85 * (1 - youth) + rng.uniform(-0.15, 0.15)
            pet_end = p + out * 4.5 + UP * (2.0 + 2.5 * youth)
            parts += stalk('stem_green', bezier(p, p + out * 1.5 + UP * 1.5, pet_end - out * 1.0, pet_end, 5),
                           0.42, 0.3, 5)
            d = _unit(out + UP * rise)
            up = _unit(UP - d * np.dot(UP, d) + horiz(az + math.pi / 2) * rng.uniform(-0.25, 0.25))
            mats = (lambda sc, tc: 'leaf_midrib' if abs(tc) < 0.035 and sc < 0.9 else 'leaf_rubber')
            parts += blade(mats, pet_end, d, up, size, size * rng.uniform(0.5, 0.56), taper(0.5, 0.7),
                           nu=8, s_pts=None, t_pts=[-1, -0.55, -0.035, 0.035, 0.55, 1],
                           droop=0.2 + 0.45 * (1 - youth) + rng.uniform(-0.1, 0.1), power=1.6,
                           fold=0.06, cup=-0.06, wave=0.04, wave_n=2.0, phase=rng.uniform(0, 6),
                           twist=rng.uniform(-0.25, 0.25), back='leaf_mid')
        tip = path[-1]
        tdir = _unit(path[-1] - path[-3])
        sheath = bezier(tip, tip + tdir * 4.0, tip + tdir * 8.0 + horiz(az0) * 0.6, tip + tdir * 11.0, 6)
        parts += stalk('leaf_red', sheath, 0.65, 0.05, 6, caps=False)
    return parts


def grow_snake(rng, at, count, height, spread=(6.0, 6.0), clumps=1):
    """Sansevieria: stiff upright sword leaves, dark green banded with grey
    green, edged in yellow, slightly twisted and folded."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    centres = [at + np.array([rng.uniform(-spread[0], spread[0]), 0.0, rng.uniform(-spread[1], spread[1])])
               * (0 if clumps == 1 else 1) for _ in range(clumps)]
    for k in range(count):
        c = centres[k % clumps]
        az = rng.uniform(0, 2 * math.pi)
        rr = rng.uniform(0.0, 3.0)
        base = c + horiz(az) * rr + (0.0, -2.0, 0.0)
        tall = k < count * 0.6
        length = height * (rng.uniform(0.75, 1.05) if tall else rng.uniform(0.4, 0.7))
        lean = rng.uniform(0.03, 0.16) if tall else rng.uniform(0.1, 0.24)
        d = _unit(UP + horiz(az) * lean)
        face = horiz(az + rng.uniform(-0.9, 0.9))
        width = rng.uniform(5.5, 8.0) * (length / height) ** 0.3
        band = rng.uniform(2.4, 3.6)
        ph = rng.uniform(0, 10)

        def mats(sc, tc, length=length, band=band, ph=ph):
            if abs(tc) > 0.82:
                return 'leaf_yellow'
            zig = sc * length + 0.9 * math.sin(tc * 6.0 + ph) + 0.4 * math.sin(sc * 37.0 + ph)
            return 'leaf_greygreen' if (zig / band) % 1.0 < 0.38 else 'leaf_dark'

        parts += blade(mats, base, d, face, length, width, strap(0.06, 0.45), nu=20,
                       t_pts=[-1, -0.82, -0.45, 0.0, 0.45, 0.82, 1], droop=rng.uniform(-0.05, 0.1) +
                       (0.0 if tall else 0.12), power=2.0, fold=0.22, cup=0.1, twist=rng.uniform(-0.8, 0.8),
                       wave=0.06, wave_n=rng.uniform(2.0, 4.0), phase=ph, gap=0.25)
    return parts


def grow_spider(rng, at, size=1.0, leaves=34, runners=4, hang=0.0):
    """Chlorophytum: a fountain of arching cream-striped strap leaves, and
    runners arching out with little plantlets on their ends. *hang* makes
    everything spill further down (for a hanging pot)."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    stripe = (lambda sc, tc: 'leaf_cream' if abs(tc) < 0.32 else 'leaf_mid')
    for k in range(leaves):
        az = GOLDEN * k + rng.uniform(-0.3, 0.3)
        inner = k / leaves                  # later leaves are the young upright ones
        rise = 1.6 - 1.9 * (1 - inner) - 0.5 * hang + rng.uniform(-0.25, 0.25)
        d = _unit(horiz(az) + UP * max(rise, -0.2))
        length = size * rng.uniform(24.0, 38.0) * (0.65 + 0.35 * (1 - inner)) * (1.0 + 0.4 * hang)
        parts += blade(stripe, at + horiz(az) * 1.0, d, UP, length, size * rng.uniform(1.4, 2.0), strap(0.04, 0.5),
                       nu=12, t_pts=[-1, -0.32, 0.32, 1], droop=1.0 + 1.4 * (1 - inner) + 1.2 * hang +
                       rng.uniform(-0.3, 0.3), power=1.4, fold=0.25, twist=rng.uniform(-1.0, 1.0),
                       wave=0.1, wave_n=3.0, phase=rng.uniform(0, 6))
    for k in range(runners):
        az = 2 * math.pi * k / runners + rng.uniform(-0.4, 0.4)
        out = horiz(az)
        reach = size * rng.uniform(30.0, 48.0)
        drop = size * (rng.uniform(8.0, 16.0) + 30.0 * hang)
        p0 = at + UP * 2.0
        p3 = p0 + out * reach - UP * drop
        path = bezier(p0, p0 + out * reach * 0.3 + UP * size * 22.0, p3 + UP * drop * 0.6 - out * reach * 0.05, p3, 14)
        parts += stalk('stem_green', path, 0.22, 0.16, 5)
        parts += _plantlet(rng, p3 + (0.0, -0.5, 0.0), size * rng.uniform(0.8, 1.1))
        if rng.uniform() < 0.6:
            q, tng = along(path, 0.7)
            parts += _plantlet(rng, q, size * 0.55)
    return parts


def _plantlet(rng, at, size):
    stripe = (lambda sc, tc: 'leaf_cream' if abs(tc) < 0.3 else 'leaf_light')
    parts = []
    n = 7
    for k in range(n):
        az = GOLDEN * k + rng.uniform(-0.3, 0.3)
        d = _unit(horiz(az) + UP * rng.uniform(0.1, 0.9))
        parts += blade(stripe, at, d, UP, size * rng.uniform(7.0, 12.0), size * 1.1, strap(0.05, 0.5), nu=6,
                       t_pts=[-1, -0.3, 0.3, 1], droop=1.2, power=1.5, fold=0.2)
    parts += [sphere('stem_green', tuple(at), 0.5, 4, 6)]
    return parts


def _rosette(rng, top, count, length, width, mat='leaf_dark', droop_old=1.6, nu=7, dry=0):
    """A spiky yucca-style rosette crowning a cane at *top*."""
    parts = []
    for k in range(count):
        age = 1.0 - k / count                     # old outer leaves first
        az = GOLDEN * k + rng.uniform(-0.2, 0.2)
        elev = 1.35 - 1.6 * age + rng.uniform(-0.15, 0.15)
        d = _unit(horiz(az) + UP * elev)
        ln = length * (0.55 + 0.45 * math.sqrt(age)) * rng.uniform(0.85, 1.1)
        parts += blade(mat, top + UP * (1.0 - age) * 4.0, d, UP, ln, width * rng.uniform(0.85, 1.1),
                       taper(0.35, 1.1), nu=nu, nv=3, droop=0.12 + droop_old * age ** 2.5 + rng.uniform(0, 0.15),
                       power=2.0, fold=0.35, twist=rng.uniform(-0.3, 0.3))
    for k in range(dry):
        az = rng.uniform(0, 2 * math.pi)
        d = _unit(horiz(az) - UP * rng.uniform(0.6, 1.6))
        parts += blade('leaf_dry', top - UP * rng.uniform(1.0, 4.0), d, UP, length * rng.uniform(0.6, 0.9),
                       width * 0.8, taper(0.35, 1.1), nu=5, nv=3, droop=0.4, fold=-0.3,
                       twist=rng.uniform(-1.5, 1.5))
    return parts


def _cane(rng, base, height, radius, lean_az, lean, rings=True, wobble=1.0, material='bark'):
    """A thick plant cane with growth rings; returns (parts, path)."""
    n = max(int(height / 2.0), 8)
    ys = np.linspace(0.0, height, n)
    path = np.array([base + horiz(lean_az) * lean * (y / height) ** 1.5 + UP * y
                     + np.array([math.sin(y * 0.05 + lean_az), 0, math.cos(y * 0.043 + 2 * lean_az)]) * wobble
                     for y in ys])
    r = radius * (1.0 - 0.18 * ys / height)
    if rings:
        r = r * (1.0 + 0.06 * np.abs(np.sin(ys * math.pi / rng.uniform(1.6, 2.4))) ** 4)
    parts = tube(material, path, r, 10, caps=True)
    return parts, path


def grow_yucca(rng, at, heights, rosette=1.0):
    """Yucca canes: thick corky trunks of different heights, each sprouting
    a rosette of stiff spiky leaves from its cut top."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k, h in enumerate(heights):
        az = 2 * math.pi * k / len(heights) + rng.uniform(-0.4, 0.4)
        base = at + horiz(az) * 3.5 - UP * 3.0
        cane, path = _cane(rng, base, h, rng.uniform(3.2, 4.2), az, rng.uniform(4.0, 10.0), wobble=0.6)
        parts += cane
        top = path[-1]
        # The rosette sprouts from the side just under the cut.
        out = horiz(az + rng.uniform(-0.5, 0.5))
        sprout = bezier(top - UP * 4.0, top - UP * 2.0 + out * 4.0, top + out * 5.0 + UP * 3.0,
                        top + out * 5.5 + UP * 7.0, 6)
        parts += stalk('stem_green', sprout, 1.6, 1.3, 8, caps=True)
        parts += _rosette(rng, sprout[-1], int(rng.integers(34, 44)), 38.0 * rosette, 3.2, nu=7,
                          mat='leaf_dark' if k % 2 else 'leaf_mid', dry=int(rng.integers(2, 5)))
    return parts


def grow_dracaena(rng, at, heights):
    """Dracaena marginata: thin snaking canes topped by starbursts of very
    thin leaves edged in red."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    edge = (lambda sc, tc: 'leaf_red' if abs(tc) > 0.8 else 'leaf_dark')
    for k, h in enumerate(heights):
        az = 2 * math.pi * k / len(heights) + rng.uniform(-0.3, 0.3)
        reach = rng.uniform(10.0, 30.0)
        p0 = at + horiz(az) * 2.0 - UP * 3.0
        p3 = p0 + horiz(az) * reach + UP * h
        mid_off = horiz(az + rng.choice([-1.4, 1.4])) * rng.uniform(6.0, 14.0)
        path = bezier(p0, p0 + UP * h * 0.4 + mid_off, p3 - UP * h * 0.35 - mid_off * 0.6 - horiz(az) * reach * 0.6,
                      p3, 26)
        path = path + np.array([[math.sin(i * 0.5 + k) * 0.5, 0.0, math.cos(i * 0.45 + k) * 0.5]
                                for i in range(len(path))])
        rr = np.linspace(1.4, 0.9, len(path)) * (1.0 + 0.08 * (np.arange(len(path)) % 2))
        parts += tube('bark', path, rr, 8, caps=True)
        top = path[-1]
        tdir = _unit(path[-1] - path[-4])
        n = int(rng.integers(50, 60))
        for j in range(n):
            age = 1.0 - j / n
            a2 = GOLDEN * j
            radial = _unit(horiz(a2) - tdir * np.dot(horiz(a2), tdir))
            d = _unit(tdir * (1.5 - 2.0 * age) + radial)
            ln = rng.uniform(26.0, 38.0) * (0.6 + 0.4 * math.sqrt(age))
            parts += blade(edge, top - tdir * (age * 5.0), d, UP, ln, rng.uniform(1.7, 2.2), taper(0.3, 0.9),
                           nu=6, t_pts=[-1, -0.8, 0, 0.8, 1], droop=0.35 + 1.6 * age ** 2 + rng.uniform(0, 0.3),
                           power=1.6, fold=0.3, twist=rng.uniform(-0.6, 0.6))
        # A collar of old leaf scars under the tuft.
        parts += stalk('leaf_dry', [top - tdir * 7.0, top - tdir * 5.0], 1.2, 1.15, 8, caps=False)
    return parts


def frond(rng, base, d, length, pairs, leaflet, width, droop=1.0, leaflet_droop=0.9, mat='leaf_palm',
          rachis='stem_green', petiole=0.35, angle=60.0, cheap=False, r0=0.6, curl=0.0, gap_scale=1.0):
    """A pinnate palm or fern frond: a rachis arching from *base* along *d*
    with *pairs* of leaflets (*leaflet* long at the middle, tapering to both
    ends) the first *petiole* of the way bare."""
    d, side, n = frame(d, UP)
    us, M, S, N = _rib(base, d, side, n, length, droop, 1.7, curl)
    path = np.array([np.interp(np.linspace(0, length, 11 if cheap else 16), us, M[:, k]) for k in range(3)]).T
    parts = stalk(rachis, path, r0, r0 * 0.25, 4 if cheap else 5)
    bases, dirs, ups, lens, wids = [], [], [], [], []
    for k in range(pairs):
        f = (k + 0.5) / pairs
        s = petiole + (1.0 - petiole) * f
        u = s * length
        p = np.array([np.interp(u, us, M[:, j]) for j in range(3)])
        tng = np.array([np.interp(min(u + 0.5, length), us, M[:, j]) for j in range(3)]) - p
        tng = _unit(tng) if np.linalg.norm(tng) > 1e-9 else d
        sd = _unit(np.array([np.interp(u, us, S[:, j]) for j in range(3)]))
        nd = _unit(np.array([np.interp(u, us, N[:, j]) for j in range(3)]))
        ll = leaflet * (math.sin(math.pi * (0.12 + 0.88 * f)) ** 0.6) * (1.05 - 0.35 * f) * rng.uniform(0.88, 1.1)
        for sign in (-1.0, 1.0):
            a = math.radians(angle + rng.uniform(-8, 8)) * (0.85 + 0.3 * f)
            dd = _unit(tng * math.cos(a) + sd * sign * math.sin(a) + nd * rng.uniform(-0.1, 0.25))
            bases.append(p)
            dirs.append(dd)
            ups.append(nd)
            lens.append(ll)
            wids.append(width * rng.uniform(0.85, 1.1) * (0.7 + 0.3 * math.sin(math.pi * f)))
    if cheap:
        parts.append(_leaf_quads(mat, bases, dirs, ups, lens, wids, fold=0.15, droop=leaflet_droop * 0.25))
    else:
        for p, dd, u, ll, ww in zip(bases, dirs, ups, lens, wids):
            parts += blade(mat, p, dd, u, ll, ww, taper(0.4, 0.9), nu=4, nv=3, droop=leaflet_droop, power=1.5,
                           fold=0.25, twist=rng.uniform(-0.3, 0.3), gap=0.04 * gap_scale)
    return parts


def grow_palm(rng, at, fronds, height, spread=1.0, pairs=28, leaflet=26.0, width=2.6, mat='leaf_palm'):
    """A feather palm (kentia, parlour): fronds on long petioles from the
    soil, arching out, leaflets hanging."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k in range(fronds):
        age = 1.0 - k / fronds
        az = GOLDEN * k + rng.uniform(-0.3, 0.3)
        tilt = 0.12 + 0.45 * age * spread + rng.uniform(-0.08, 0.08)
        d = _unit(UP + horiz(az) * tilt)
        length = height * rng.uniform(0.85, 1.1) * (0.75 + 0.25 * age)
        parts += frond(rng, at + horiz(az) * rng.uniform(0.5, 2.5) - UP * 2.0, d, length,
                       int(pairs * (0.8 + 0.2 * age)), leaflet * (0.75 + 0.25 * age), width,
                       droop=0.35 + 1.0 * age * spread + rng.uniform(-0.1, 0.1), leaflet_droop=1.1, mat=mat,
                       petiole=0.38, angle=55.0, r0=0.008 * height + 0.05, curl=rng.uniform(-0.3, 0.3))
    return parts


def grow_monstera(rng, at, leaves, height, pole=True):
    """Monstera: big split and holed heart leaves on long stalks, climbing a
    moss pole."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    if pole:
        ph = height * 0.85
        th = np.linspace(0.0, 2 * math.pi, 25)
        ys = np.linspace(-6.0, ph, int(ph / 2.0))
        Y, TH = np.meshgrid(ys, th, indexing='ij')
        R = 3.6 + 0.45 * rng.random(Y.shape)
        R[:, -1] = R[:, 0]
        P = np.stack([at[0] + R * np.sin(TH), at[1] + Y, at[2] + R * np.cos(TH)], -1)
        hint = np.stack([np.sin(TH), np.zeros_like(TH), np.cos(TH)], -1)
        parts += sheet(P, 'moss', hint, double=False)
        parts.append(lathe('moss', [(3.8, ph), (2.5, ph + 1.0), (0.0, ph + 1.2)], 16, centre=tuple(at)))
        for y in (ph * 0.3, ph * 0.62):
            ring = [(at[0] + 4.3 * math.sin(a), at[1] + y + 0.4 * math.sin(3 * a), at[2] + 4.3 * math.cos(a))
                    for a in np.linspace(0, 2 * math.pi, 21)[:-1]]
            parts += sweep('macrame_cord', np.array(ring), circle(0.25, 5), UP, closed=True, smooth_after=True)
    # The climbing stems, round the pole.
    for k in range(2):
        a0 = k * math.pi
        path = np.array([at + np.array([5.0 * math.cos(a0 + y * 0.025), y, 5.0 * math.sin(a0 + y * 0.025)])
                         for y in np.linspace(-2.0, height * (0.8 - 0.12 * k), 20)])
        parts += stalk('stem_green', path, 1.3, 0.9, 8)
    for k in range(leaves):
        f = (k + 0.5) / leaves
        y = height * (0.12 + 0.7 * f) + rng.uniform(-4, 4)
        az = GOLDEN * k * 1.3 + rng.uniform(-0.3, 0.3)
        out = horiz(az)
        start = at + np.array([5.0 * math.cos(az), y * 0.6, 5.0 * math.sin(az)])
        size = rng.uniform(32.0, 44.0) * (1.05 - 0.25 * f)
        reach = rng.uniform(20.0, 38.0) * (1.1 - 0.4 * f)
        end = start + out * reach + UP * (y * 0.4 + rng.uniform(-5, 10))
        pet = bezier(start, start + UP * 15.0 + out * 4.0, end - out * 8.0 + UP * 5.0, end, 10)
        parts += stalk('stem_green', pet, 0.8, 0.55, 6)
        d = _unit(out + UP * rng.uniform(-0.35, 0.1))
        side = _unit(np.cross(d, UP))
        up = _unit(UP + side * rng.uniform(-0.4, 0.4) + out * 0.3)
        cuts, windows = [], []
        for sgn in (-1, 1):
            angles = np.linspace(30.0, 148.0, int(rng.integers(4, 6)))
            angles = angles + rng.uniform(-5, 5, len(angles))
            cuts += [(sgn * a, rng.uniform(0.45, 0.7)) for a in angles]
            for a0, a1 in zip(angles[:-1], angles[1:]):
                if rng.uniform() < 0.75:
                    windows.append((sgn * (a0 + a1) / 2.0, rng.uniform(0.25, 0.33), abs(a1 - a0) * 0.3))

        def holes(rc, tc, windows=windows):
            return any(abs(tc - a) < w and r0 < rc < r0 + 0.2 for a, r0, w in windows)

        parts += polar_leaf('leaf_dark' if k % 3 else 'leaf_rubber', end, d, up, size, heart(1.0, 0.66, 0.55, 0.18),
                            heart_angles(165.0, 38, cuts), rings=11, droop=0.7 + rng.uniform(-0.1, 0.25),
                            cup=0.08, fold=0.08, twist=rng.uniform(-0.2, 0.2), cuts=cuts, holes=holes)
    return parts


def grow_fern(rng, at, fronds, length, pairs=34, pinna=5.0):
    """Nephrolepis: a dense fountain of arching fronds of small pinnae."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k in range(fronds):
        age = 1.0 - k / fronds
        az = GOLDEN * k + rng.uniform(-0.3, 0.3)
        d = _unit(horiz(az) + UP * (1.6 - 1.6 * age + rng.uniform(-0.2, 0.2)))
        ln = length * rng.uniform(0.7, 1.1) * (0.6 + 0.4 * age)
        parts += frond(rng, at + horiz(az) * rng.uniform(0.0, 4.0), d, ln, int(pairs * ln / length) + 6, pinna,
                       pinna * 0.42, droop=1.0 + 1.6 * age + rng.uniform(-0.2, 0.2), leaflet_droop=0.4,
                       mat='leaf_fern' if k % 3 else 'leaf_light', rachis='stem_green', petiole=0.12,
                       angle=75.0, cheap=True, r0=0.25, curl=rng.uniform(-0.4, 0.4))
    return parts


def _palmate(rng, at, d, leaflets, size, mat):
    """A palmate cluster (umbrella tree): oval leaflets fanned in a ring
    round the end of a stalk."""
    parts = []
    d = _unit(d)
    _, side, n = frame(d, UP)
    for j in range(leaflets):
        a = 2 * math.pi * j / leaflets + rng.uniform(-0.12, 0.12)
        radial = _unit(side * math.cos(a) + d * math.sin(a) * 0.6 + n * 0.0)
        out = _unit(radial + n * 0.15 - UP * 0.1)
        ln = size * rng.uniform(0.85, 1.05) * (1.0 - 0.25 * abs(math.cos(a / 2.0 + math.pi / 2)))
        q = at + out * 1.5
        parts += stalk('stem_green', [at, q], 0.22, 0.18, 4)
        parts += blade(mat, q, out, n, ln, ln * rng.uniform(0.38, 0.45), taper(0.7, 0.8), nu=5, nv=5,
                       droop=0.4 + rng.uniform(0, 0.3), power=1.6, fold=0.12, cup=-0.04,
                       twist=rng.uniform(-0.3, 0.3), back='leaf_light')
    return parts


def grow_schefflera(rng, at, heights, cluster=16.0):
    """Schefflera: straight stems with long-stalked palmate clusters of
    glossy oval leaflets towards the top."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k, h in enumerate(heights):
        az = 2 * math.pi * k / len(heights) + rng.uniform(-0.3, 0.3)
        p0 = at + horiz(az) * 3.0 - UP * 3.0
        p3 = p0 + horiz(az) * h * 0.12 + UP * h
        path = bezier(p0, p0 + UP * h * 0.3, p3 - UP * h * 0.3, p3, 18)
        parts += stalk('stem_green', path, 1.2, 0.6, 8, caps=True)
        nodes = int(h / 6.5)
        for j in range(nodes):
            s = 0.35 + 0.65 * (j + 0.5) / nodes
            p, tng = along(path, s)
            youth = (s - 0.35) / 0.65
            a = GOLDEN * j + az
            out = horiz(a)
            ln = rng.uniform(16.0, 26.0) * (1.1 - 0.4 * youth)
            end = p + out * ln * (0.9 - 0.3 * youth) + UP * ln * (0.3 + 0.5 * youth)
            pet = bezier(p, p + out * 3.0 + UP * 4.0, end - out * 3.0 + UP * 1.0, end, 8)
            parts += stalk('stem_green', pet, 0.35, 0.22, 5)
            dd = _unit(out * (1.0 - 0.6 * youth) + UP * (0.2 + 0.6 * youth))
            parts += _palmate(rng, end, dd, int(rng.integers(7, 10)), cluster * (0.75 + 0.35 * (1 - youth)),
                              'leaf_rubber' if (j + k) % 3 == 0 else 'leaf_dark')
    return parts


def grow_pothos(rng, at, pot_r, pot_top, vines=7, leaf=9.0):
    """Golden pothos: heart leaves streaked yellow on vines that tumble over
    the pot rim and trail down its sides and along the shelf (mostly to
    +Z)."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k in range(vines):
        az = (math.pi / 2) + rng.uniform(-1.4, 1.4) if k < vines * 0.6 else rng.uniform(0, 2 * math.pi)
        out = horiz(az)
        rim = np.array([0.0, pot_top + 1.0, 0.0]) + out * (pot_r + 1.0)
        start = at + out * rng.uniform(0.0, 3.0)
        trail = rng.uniform(10.0, 60.0) if k < vines * 0.6 else rng.uniform(0.0, 15.0)
        floor_pt = np.array([0.0, 0.6, 0.0]) + out * (pot_r + 4.0)
        pts = [start, start + UP * 6.0 + out * 3.0, rim + UP * 3.0, rim + out * 2.5 - UP * 3.0]
        side_pts = bezier(rim + out * 2.5 - UP * 3.0, rim + out * 3.5 - UP * pot_top * 0.4,
                          floor_pt + UP * 4.0, floor_pt, 8)
        if trail > 5:
            sideways = horiz(az + rng.uniform(-0.6, 0.6))
            tail = bezier(floor_pt, floor_pt + out * trail * 0.4, floor_pt + sideways * trail * 0.8,
                          floor_pt + sideways * trail, 8) + np.array([0.0, 0.0, 0.0])
            path = np.vstack([bezier(*pts, 8), side_pts[1:], tail[1:]])
        elif rng.uniform() < 0.5:
            path = np.vstack([bezier(*pts, 8), side_pts[1:5]])
        else:
            path = bezier(*pts, 8)
        path[:, 1] = np.maximum(path[:, 1], 0.5)
        parts += stalk('stem_green', path, 0.3, 0.2, 5)
        total = float(np.sum(np.linalg.norm(np.diff(path, axis=0), axis=1)))
        n = max(int(total / 6.5), 3)
        for j in range(n):
            s = (j + 0.4) / n
            p, tng = along(path, s)
            side = _unit(np.cross(tng, UP)) * (1 if j % 2 else -1)
            on_floor = p[1] < 2.0
            size = leaf * rng.uniform(0.7, 1.15) * (0.6 + 0.4 * (1 - s))
            if on_floor:
                d = _unit(tng * 0.5 + side + UP * 0.25)
                up = _unit(UP * 1.0 + side * 0.2)
                base = p + side * 1.0 + UP * 1.2
            elif p[1] < pot_top - 1.0:
                outward = _unit(np.array([p[0], 0.0, p[2]]))
                d = _unit(-UP * 0.8 + side * 0.5 + outward * 0.35)
                up = outward
                base = p + outward * 1.2
            else:
                d = _unit(side + UP * 0.4 + tng * 0.3)
                up = _unit(UP + side * 0.2)
                base = p + UP * 1.0
            parts += stalk('stem_green', [p, base], 0.18, 0.16, 4)
            parts += _pothos_leaf(base, d, up, size, streaks(rng), rng)
    return parts


def streaks(rng):
    """Golden-pothos variegation for :func:`_pothos_leaf`: a few pale
    streaks running out from the stalk along the veins."""
    lines = [(rng.uniform(-140, 140), rng.uniform(0.15, 0.5), rng.uniform(0.6, 1.0))
             for _ in range(int(rng.integers(0, 4)))]

    def fn(rc, tc):
        return 'leaf_yellow' if any(abs(tc - a) < 7.0 and r0 < rc < r1 for a, r0, r1 in lines) else 'leaf_mid'
    return fn


def _pothos_leaf(base, d, up, size, streak, rng, rings=4, count=19):
    """A pothos heart leaf, streaked by *streak* (rho, angle) -> material."""
    shape = heart(1.0, 0.52, 0.4, 0.26, 150.0)
    th = np.asarray(heart_angles(150.0, count))
    rho = np.linspace(0.0, 1.0, rings)
    rc, tc = (rho[1:] + rho[:-1]) / 2.0, (th[1:] + th[:-1]) / 2.0
    M = np.array([[streak(a, b) for b in tc] for a in rc], dtype=object)
    dd, side, n = frame(d, up)
    R, TH = np.meshgrid(rho, th, indexing='ij')
    r = shape(TH) * size * R
    U, V = r * np.cos(np.radians(TH)), r * np.sin(np.radians(TH))
    H = 0.06 * V * V / size + 0.12 * np.abs(V)
    P = _bend(U, V, H, _rib(base, dd, side, n, size, 0.35, 2.0, rng.uniform(-0.3, 0.3), u_lo=float(U.min())))
    return sheet(P, M, n, True, 0.04)


def grow_aspidistra(rng, at, count, height):
    """Aspidistra: broad dark lance leaves rising on long stalks straight
    from the soil and arching over."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    for k in range(count):
        az = GOLDEN * k + rng.uniform(-0.4, 0.4)
        out = horiz(az)
        age = 1.0 - k / count
        base = at + out * rng.uniform(0.5, 6.0) - UP * 2.0
        pet_len = height * rng.uniform(0.25, 0.38)
        lean = 0.2 + 0.6 * age + rng.uniform(-0.1, 0.1)
        end = base + UP * pet_len + out * pet_len * lean
        parts += stalk('stem_green', bezier(base, base + UP * pet_len * 0.5, end - (UP + out * lean) * pet_len * 0.2,
                                            end, 6), 0.45, 0.35, 6)
        d = _unit(UP + out * (0.35 + 1.0 * age) + horiz(az + math.pi / 2) * rng.uniform(-0.3, 0.3))
        ln = height * rng.uniform(0.55, 0.75)
        mat = 'leaf_rubber' if k % 4 else 'leaf_dark'
        parts += blade(mat, end, d, UP, ln, ln * rng.uniform(0.19, 0.24), taper(0.6, 0.9), nu=10, nv=5,
                       droop=0.5 + 1.2 * age + rng.uniform(0, 0.4), power=1.5, fold=0.14,
                       twist=rng.uniform(-0.5, 0.5), wave=0.05, wave_n=3.0, phase=rng.uniform(0, 6),
                       back='leaf_mid')
    return parts


def grow_fig(rng, at, height, trunks=2, crown=1.0, leaf=6.0, density=0.9):
    """A weeping fig: braided trunks, arching branches, pendulous twigs of
    small pointed glossy leaves."""
    at = np.asarray(at, dtype=np.float64)
    parts = []
    branches, twigs = [], []
    trunk_top = height * 0.5
    ys = np.linspace(-3.0, trunk_top, 24)
    strands = []
    for k in range(trunks):
        a0 = 2.0 * math.pi * k / trunks
        path = np.array([at + np.array([1.1 * math.cos(a0 + y * 0.16), y, 1.1 * math.sin(a0 + y * 0.16)])
                         for y in ys])
        strands.append(path)
        branches.append((path, 1.3, 0.9))
    top = strands[0][-1]
    leader = bezier(top, top + UP * 15.0, top + UP * (height - trunk_top) * 0.7 + horiz(0.7) * 4.0,
                    at + UP * (height - 4.0) + horiz(0.7) * 6.0, 10)
    branches.append((leader, 0.9, 0.25))
    arms = [leader]
    count = 8
    for b in range(count):
        f = b / count
        start, _ = along(strands[b % trunks], 0.75 + 0.25 * f) if b < 4 else along(leader, 0.15 + 0.6 * (f - 0.5))
        az = GOLDEN * b * 1.1 + rng.uniform(-0.3, 0.3)
        lean = rng.uniform(0.5, 1.0)
        ln = (height - trunk_top) * rng.uniform(0.55, 0.8) * crown
        dd = _unit(horiz(az) * lean + UP)
        p3 = start + dd * ln * 0.7 + horiz(az) * ln * 0.35 - UP * ln * 0.05
        bp = bezier(start, start + dd * ln * 0.35, start + dd * ln * 0.65 + horiz(az) * 4.0, p3, 10)
        branches.append((bp, 0.7, 0.22))
        arms.append(bp)
    for arm in arms:
        base_az = math.atan2(arm[-1][2] - at[2], arm[-1][0] - at[0])
        for t in np.linspace(0.25, 1.0, 8):
            q, _ = along(arm, t)
            az2 = base_az + rng.uniform(-1.6, 1.6)
            tl = rng.uniform(12.0, 24.0) * crown
            o = horiz(az2)
            tw = bezier(q, q + o * tl * 0.35 + UP * 3.0, q + o * tl * 0.75 - UP * tl * 0.2,
                        q + o * tl - UP * tl * 0.75, 7)
            branches.append((tw, 0.22, 0.08))
            twigs.append(tw)
    for path, r0, r1 in branches:
        parts += stalk('bark', path, r0, r1, 7 if r0 > 0.5 else 4, caps=r0 > 1.0)
    bases, dirs, ups, lens, wids, mats = [], [], [], [], [], []
    for tw in twigs:
        seg = np.diff(tw, axis=0)
        cum = np.concatenate([[0.0], np.cumsum(np.linalg.norm(seg, axis=1))])
        for s in np.arange(1.0, cum[-1], 1.6 / density):
            i = min(np.searchsorted(cum, s) - 1, len(seg) - 1)
            f = (s - cum[i]) / max(cum[i + 1] - cum[i], 1e-9)
            p = tw[i] + seg[i] * f
            a = _unit(seg[i])
            spin = rng.uniform(0, 2 * math.pi)
            perp = _unit(np.cross(a, (math.cos(spin), 0.2, math.sin(spin))))
            d = _unit(a * 0.4 + perp - UP * 0.7 + rng.normal(0, 0.25, 3))
            u = _unit(UP + rng.normal(0, 0.4, 3))
            if abs(np.dot(u, d)) > 0.95:
                u = _unit(u + perp)
            bases.append(p)
            dirs.append(d)
            ups.append(u)
            lens.append(leaf * rng.uniform(0.8, 1.15))
            wids.append(leaf * rng.uniform(0.36, 0.46))
            mats.append(int(rng.choice(3, p=[0.45, 0.35, 0.2])))
    mats = np.array(mats)
    for k, name in enumerate(('leaf_dark', 'leaf_mid', 'leaf_light')):
        sel = np.nonzero(mats == k)[0]
        parts += small_leaves(name, [bases[i] for i in sel], [dirs[i] for i in sel], [ups[i] for i in sel],
                              [lens[i] for i in sel], [wids[i] for i in sel], fold=0.2, droop=0.25)
    return parts


def _ribbed(material, at, height, radius, ribs, depth=0.12, segments=None, rows=16, top_round=0.5, lean=(0, 0)):
    """A ribbed cactus body: a column (or ball, *top_round* 1) with
    *ribs* rounded ribs; returns (parts, function giving rib ridges)."""
    segments = segments or ribs * 4
    th = np.linspace(0.0, 2 * math.pi, segments + 1)
    vs = np.linspace(0.0, 1.0, rows)
    V, TH = np.meshgrid(vs, th, indexing='ij')
    y = V * height
    # profile: straight then rounding off to the top over top_round of the height
    knee = 1.0 - top_round
    prof = np.where(V < knee, 1.0, np.sqrt(np.clip(1.0 - ((V - knee) / max(top_round, 1e-6)) ** 2, 0, 1)))
    prof = prof * (0.85 + 0.15 * np.clip(V * 8, 0, 1))
    rib = 1.0 + depth * np.cos(TH * ribs)
    R = radius * prof * rib
    P = np.stack([at[0] + R * np.sin(TH) + lean[0] * V ** 2, at[1] + y, at[2] + R * np.cos(TH) + lean[1] * V ** 2], -1)
    P[-1] = P[-1].mean(axis=0)
    hint = np.stack([np.sin(TH), V, np.cos(TH)], -1)
    parts = sheet(P, material, hint, double=False)
    ridges = []
    for k in range(ribs):
        a = 2 * math.pi * k / ribs
        for v in np.linspace(0.05, 0.97, max(int(height / 1.4), 4)):
            kv = 1.0 if v < knee else math.sqrt(max(1.0 - ((v - knee) / max(top_round, 1e-6)) ** 2, 0.0))
            kv *= 0.85 + 0.15 * min(v * 8, 1)
            r = radius * kv * (1.0 + depth) + 0.15
            ridges.append((np.array([at[0] + r * math.sin(a) + lean[0] * v * v, at[1] + v * height,
                                     at[2] + r * math.cos(a) + lean[1] * v * v]),
                           _unit(np.array([math.sin(a), 0.25 + v * v, math.cos(a)]))))
    return parts, ridges


def _spines(rng, ridges, length=0.9):
    bases, dirs, ups, lens, wids = [], [], [], [], []
    for p, nrm in ridges:
        for j in range(3):
            d = _unit(nrm + rng.normal(0, 0.6, 3))
            bases.append(p)
            dirs.append(d)
            u = _unit(np.cross(d, (0.3, 1.0, 0.2)))
            ups.append(u)
            lens.append(length * rng.uniform(0.6, 1.2))
            wids.append(0.12)
    return [_leaf_quads('spine', bases, dirs, ups, lens, wids, fold=0.0, droop=0.0)]


def _echeveria(rng, at, size, leaves=22, mat='succulent_blue'):
    """A rosette of thick fleshy leaves (flattened ellipsoids) in a spiral."""
    parts = []
    for k in range(leaves):
        f = k / leaves
        az = GOLDEN * k
        ln = size * (1.0 - 0.6 * f)
        elev = math.radians(10.0 + 60.0 * f)
        d = np.array([math.cos(az) * math.cos(elev), math.sin(elev), math.sin(az) * math.cos(elev)])
        side = _unit(np.cross(d, UP))
        nrm = np.cross(side, d)
        leaf = sphere(mat, (0.0, 0.0, 0.0), 1.0, 5, 8)
        m = np.column_stack([d * ln * 0.5, nrm * ln * 0.16, side * ln * 0.26])   # columns: x->d, y->nrm, z->side
        parts.append(xf(leaf, m, offset=tuple(at + d * ln * 0.45 + UP * 0.6)))
    return parts


# --- models -----------------------------------------------------------------------

def rubber_plant():
    """Rubber plant about 135 cm high in a brown glazed pot."""
    rng = np.random.default_rng(1971)
    parts, sy, sr = glazed_pot(rng, 'ceramic_brown', 34.0, 13.0, 21.0, 18.5)
    parts += grow_rubber(rng, (0.0, sy, 0.0), 95.0, 27.0, branches=0)
    parts += grow_rubber(rng, (5.0, sy, -3.0), 62.0, 24.0, branches=0, lean=8.0)
    return parts


def rubber_plant_tall():
    """Tall branched rubber plant about 190 cm high in a large brown pot."""
    rng = np.random.default_rng(1979)
    parts, sy, sr = glazed_pot(rng, 'ceramic_brown', 44.0, 16.0, 27.0, 24.0)
    parts += grow_rubber(rng, (0.0, sy, 0.0), 140.0, 30.0, branches=2)
    parts += grow_rubber(rng, (7.0, sy, 4.0), 85.0, 27.0, branches=0, lean=10.0)
    return parts


def snake_plant():
    """Snake plant about 95 cm high in a square white planter."""
    rng = np.random.default_rng(1975)
    parts, sy, inner = square_planter(rng, 'fibreglass_white', 17.0, 17.0, 32.0, r=3.0)
    parts += grow_snake(rng, (0.0, sy, 0.0), 19, 65.0, spread=(6.5, 6.5), clumps=4)
    return parts


def spider_plant_desk():
    """Desk spider plant in a cream glazed pot, about 21 cm high and 60 cm
    across its runners."""
    rng = np.random.default_rng(1973)
    parts, sy, sr = glazed_pot(rng, 'ceramic_cream', 13.0, 5.5, 8.5, 7.5, soil_drop=1.5)
    parts += grow_spider(rng, (0.0, sy, 0.0), size=0.8, leaves=30, runners=3, hang=0.0)
    return parts


def spider_plant_hanging():
    """Spider plant in an olive pot slung in a macrame hanger: about 128 cm
    from the tassel up to the ring it hangs by."""
    rng = np.random.default_rng(1976)
    pot, sy, sr = glazed_pot(rng, 'ceramic_olive', 15.0, 7.0, 11.5, 10.0, soil_drop=1.5)
    lift = 52.0
    parts = xfs(pot, offset=(0.0, lift, 0.0))
    top = lift + 15.0
    parts += grow_spider(rng, (0.0, lift + sy, 0.0), size=1.0, leaves=40, runners=5, hang=0.8)
    parts += macrame(rng, lift, top, 11.5 + 0.6, ring_y=top + 70.0)
    lowest = min(float(p.v[:, 1].min()) for p in m70.flatten(parts) if len(p.f))
    return xfs(m70.flatten(parts), offset=(0.0, -lowest, 0.0))


def macrame(rng, pot_bottom, pot_top, pot_r, ring_y):
    """A macrame plant hanger: a ring, a wrapped gathering knot, four
    sinnets of square knots, a diamond net round the pot, a gathering under
    it and a long tassel."""
    parts = []
    cord = 0.32
    ring_r = 3.5
    ring = [(ring_r * math.cos(a), ring_y - ring_r + ring_r * math.sin(a), 0.0)
            for a in np.linspace(0, 2 * math.pi, 33)[:-1]]
    parts += sweep('brass', np.array(ring), circle(0.4, 8), (0.0, 0.0, 1.0), closed=True, smooth_after=True)
    gather_top = ring_y - 2 * ring_r - 1.0
    parts.append(lathe('macrame_cord', [(0.0, gather_top - 6.0), (1.2, gather_top - 6.0), (1.8, gather_top - 5.0),
                                        (1.9, gather_top - 1.0), (1.2, gather_top), (0.0, gather_top)], 16))
    # loops of cord through the ring
    for k in range(4):
        a = math.pi * k / 4
        loop = bezier((math.cos(a) * 1.2, gather_top, math.sin(a) * 1.2), (0.0, ring_y - 2 * ring_r - 0.5, 0.0) +
                      np.array([0.0, 0.0, 0.0]), (0.0, ring_y - 0.5, 0.0), (-math.cos(a) * 1.2, gather_top,
                                                                          -math.sin(a) * 1.2), 8)
        parts += tube('macrame_cord', loop, cord, 5, caps=False)
    net_top = pot_top + 14.0
    knot_y = np.linspace(gather_top - 14.0, net_top + 4.0, 5)
    bottom = np.array([0.0, pot_bottom - 7.0, 0.0])
    for g in range(4):
        az = math.pi / 4 + g * math.pi / 2
        o = horiz(az)
        start = np.array([0.0, gather_top - 6.0, 0.0]) + o * 1.4
        reach = o * (pot_r + 1.0)
        top_pt = np.array([0.0, net_top, 0.0]) + reach * 0.95
        for c in (-1, 1):
            tw = horiz(az + math.pi / 2) * c * 0.45
            path = bezier(start + tw, start + tw + (top_pt - start) * 0.3, top_pt + tw - (top_pt - start) * 0.3,
                          top_pt + tw, 14)
            parts += tube('macrame_cord', path, cord, 5, caps=False)
        for y in knot_y:
            f = (gather_top - 6.0 - y) / (gather_top - 6.0 - net_top)
            p = start + (top_pt - start) * f
            knot = sphere('macrame_cord', (0.0, 0.0, 0.0), 1.0, 5, 8)
            side = horiz(az + math.pi / 2)
            m = np.column_stack([side * 1.3, UP * 1.0, o * 0.8])
            parts.append(xf(knot, m, offset=tuple(p)))
        # Split: each half goes to meet the next group's half on the pot.
        for c in (-1, 1):
            mid_az = az + c * math.pi / 4
            meet = np.array([0.0, pot_top - 4.0, 0.0]) + horiz(mid_az) * (pot_r + 0.5)
            belly = np.array([0.0, pot_bottom + 4.0, 0.0]) + horiz(az + c * math.pi / 4) * (pot_r - 0.5)
            path1 = bezier(top_pt + horiz(az + math.pi / 2) * c * 0.45, top_pt + UP * -3.0,
                           meet + UP * 4.0 - horiz(mid_az) * 0.0 + horiz(mid_az) * 0.6, meet, 8)
            path2 = bezier(meet, meet - UP * 5.0 + horiz(mid_az) * 0.8, belly + UP * 3.0, belly, 8)
            path3 = bezier(belly, belly - UP * 3.0, bottom + horiz(mid_az) * 1.5 + UP * 1.0,
                           bottom + horiz(mid_az) * 0.8, 6)
            parts += tube('macrame_cord', np.vstack([path1, path2[1:], path3[1:]]), cord, 5, caps=False)
            if c == 1:
                knot = sphere('macrame_cord', (0.0, 0.0, 0.0), 1.0, 5, 8)
                m = np.column_stack([horiz(mid_az + math.pi / 2) * 1.2, UP * 0.9, horiz(mid_az) * 0.7])
                parts.append(xf(knot, m, offset=tuple(meet)))
    # gathering knot under the pot and the tassel
    by = bottom[1]
    parts.append(lathe('macrame_cord', [(0.0, by - 6.0), (1.4, by - 6.0), (2.0, by - 5.0), (2.1, by - 1.0),
                                        (1.4, by + 0.4), (0.0, by + 0.4)], 16))
    for k in range(16):
        a = 2 * math.pi * k / 16 + rng.uniform(-0.1, 0.1)
        o = horiz(a)
        ln = rng.uniform(26.0, 30.0)
        p0 = np.array([0.0, by - 6.0, 0.0]) + o * 1.0
        path = bezier(p0, p0 - UP * 3.0 + o * 0.6, p0 - UP * ln * 0.6 + o * 2.5,
                      p0 - UP * ln + o * rng.uniform(2.0, 4.0), 8)
        parts += tube('macrame_cord', path, cord * 0.9, 4, caps=True)
    return parts


def yucca_cane():
    """Three yucca canes (about 180 cm overall) in a terracotta pot."""
    rng = np.random.default_rng(1978)
    parts, sy, sr = terracotta_pot(rng, 21.0, 36.0)
    parts += grow_yucca(rng, (0.0, sy, 0.0), [55.0, 85.0, 118.0])
    return parts


def dracaena_marginata():
    """Dragon tree (red-edged dracaena) about 175 cm high in a chrome
    cylinder."""
    rng = np.random.default_rng(1972)
    parts, sy, sr = cylinder_planter(rng, 'chrome', 17.0, 38.0)
    parts += grow_dracaena(rng, (0.0, sy, 0.0), [70.0, 92.0, 108.0, 122.0])
    return parts


def kentia_palm():
    """Kentia palm about 155 cm high in a wicker basket."""
    rng = np.random.default_rng(1974)
    parts, sy, sr = wicker_basket(rng, 15.0, 21.0, 34.0)
    parts += grow_palm(rng, (0.0, sy, 0.0), 9, 150.0, spread=0.6, pairs=26, leaflet=30.0, width=2.8)
    return parts


def kentia_palm_tall():
    """Tall kentia palm about 215 cm high in a big wicker basket."""
    rng = np.random.default_rng(1980)
    parts, sy, sr = wicker_basket(rng, 19.0, 26.0, 42.0)
    parts += grow_palm(rng, (0.0, sy, 0.0), 11, 205.0, spread=0.5, pairs=30, leaflet=36.0, width=3.2)
    return parts


def parlour_palm():
    """Small parlour palm for a desk, about 40 cm high in a mustard pot."""
    rng = np.random.default_rng(1970)
    parts, sy, sr = glazed_pot(rng, 'ceramic_mustard', 14.0, 6.5, 9.5, 8.5, soil_drop=1.8)
    parts += grow_palm(rng, (0.0, sy, 0.0), 11, 40.0, spread=1.1, pairs=14, leaflet=10.0, width=1.15,
                       mat='leaf_mid')
    return parts


def swiss_cheese_plant():
    """Split-leaf monstera on a moss pole, about 135 cm high, in an orange
    lacquered cylinder; its leaves spread mostly along X."""
    rng = np.random.default_rng(1977)
    parts, sy, sr = cylinder_planter(rng, 'lacquer_orange', 22.0, 40.0)
    parts += grow_monstera(rng, (0.0, sy, 0.0), 11, 110.0)
    return parts


def boston_fern():
    """Boston fern spilling from a cream pot on a walnut stand: about 120 cm
    to the top of the fronds."""
    rng = np.random.default_rng(1969)
    stand_h = 82.0
    parts = walnut_stand(stand_h, 34.0)
    pot, sy, sr = glazed_pot(rng, 'ceramic_cream', 20.0, 9.0, 14.0, 12.5)
    parts += xfs(pot, offset=(0.0, stand_h, 0.0))
    parts += grow_fern(rng, (0.0, stand_h + sy, 0.0), 64, 62.0, pairs=34, pinna=5.2)
    return parts


def umbrella_tree():
    """Umbrella tree (schefflera) about 180 cm high in a white fibreglass
    bowl planter."""
    rng = np.random.default_rng(1981)
    parts, sy, sr = bowl_planter(rng, 'fibreglass_white', 26.0, 42.0)
    parts += grow_schefflera(rng, (0.0, sy, 0.0), [95.0, 115.0, 128.0], cluster=15.0)
    return parts


def pothos_trailing():
    """Golden pothos in a small brown pot, its vines tumbling over the rim
    and trailing out along a shelf or desk (mostly to +Z)."""
    rng = np.random.default_rng(1968)
    parts, sy, sr = glazed_pot(rng, 'ceramic_brown', 15.0, 7.0, 10.0, 9.0, soil_drop=1.8)
    parts += grow_pothos(rng, (0.0, sy, 0.0), 9.5, 15.0, vines=8, leaf=8.0)
    # a few upright shoots in the middle
    for k in range(5):
        az = GOLDEN * k
        p = np.array([0.0, sy, 0.0]) + horiz(az) * 2.0
        end = p + UP * rng.uniform(6.0, 12.0) + horiz(az) * 3.0
        parts += stalk('stem_green', [p, (p + end) / 2 + UP * 1.0, end], 0.25, 0.2, 5)
        parts += _pothos_leaf(end, _unit(horiz(az) + UP * 0.5), UP, rng.uniform(7.0, 10.0), streaks(rng), rng)
    return parts


def cactus_desk():
    """Three small cacti in a terracotta pot for a desk, about 30 cm high."""
    rng = np.random.default_rng(1966)
    parts, sy, sr = terracotta_pot(rng, 9.0, 12.0)
    for at, h, r, ribs, top, lean in (((-2.5, 0, 1.0), 20.0, 2.6, 9, 0.25, (0.5, 0.3)),
                                      ((3.5, 0, -1.5), 7.0, 3.6, 13, 0.7, (0.0, 0.0)),
                                      ((1.5, 0, 4.0), 10.0, 1.9, 8, 0.4, (0.6, 0.8))):
        base = np.array([at[0], sy - 1.0, at[2]])
        body, ridges = _ribbed('cactus_green', base, h, r, ribs, depth=0.12, rows=max(int(h), 10), top_round=top,
                               lean=lean)
        parts += body
        parts += _spines(rng, ridges, 0.8)
    # a pup on the tall one
    base = np.array([-2.5 + 2.6, sy + 8.0, 1.0])
    body, ridges = _ribbed('cactus_green', base, 4.5, 1.2, 7, rows=8, top_round=0.6, lean=(1.0, 0.0))
    parts += body + _spines(rng, ridges, 0.6)
    # gravel top dressing
    for k in range(40):
        a, rr = rng.uniform(0, 2 * math.pi), sr * math.sqrt(rng.uniform(0.05, 0.85))
        parts.append(sphere('plastic_beige' if k % 3 else 'enamel_putty',
                            (rr * math.cos(a), sy + 0.6, rr * math.sin(a)), rng.uniform(0.35, 0.6), 3, 5))
    return parts


def succulent_bowl():
    """A low olive glazed bowl of echeveria rosettes and a little jade
    plant, about 22 cm high and 40 cm across."""
    rng = np.random.default_rng(1967)
    r = 19.0
    prof = [(0.0, 0.8), (8.0, 0.8), (8.4, 0.0), (9.0, 0.0), (9.4, 0.6)]
    prof += [tuple(q) for q in bezier((9.4, 0.6), (r * 0.9, 1.5), (r * 1.02, 6.0), (r, 9.0), 10)[1:]]
    prof += _rim_profile(r + 0.4, r - 1.4, 10.0, 8.5)
    parts = [lathe('ceramic_olive', prof, 56, smooth=40.0)]
    sy = 8.5
    parts += soil(rng, r - 1.5, sy, mound=1.2)
    for at, size, n, mat in (((-6.0, 0.0, -4.0), 6.5, 24, 'succulent_blue'), ((7.0, 0.0, 3.0), 5.5, 22,
                                                                               'succulent_blue'),
                             ((-1.0, 0.0, 9.0), 4.5, 18, 'cactus_green'), ((9.5, 0.0, -8.0), 3.5, 14,
                                                                            'succulent_blue'),
                             ((-11.0, 0.0, 6.0), 3.8, 15, 'leaf_greygreen')):
        parts += _echeveria(rng, np.array([at[0], sy + 0.5, at[2]]), size, n, mat)
    # A small jade plant: fleshy branches with thick round leaves.
    base = np.array([2.0, sy, -6.0])
    for k in range(4):
        az = 2 * math.pi * k / 4 + 0.4
        tip = base + horiz(az) * 4.0 + UP * rng.uniform(9.0, 13.0)
        path = bezier(base, base + UP * 4.0, tip - UP * 3.0, tip, 6)
        parts += stalk('bark', path, 0.8, 0.45, 6, caps=True)
        for j in range(6):
            p, tng = along(path, 0.4 + 0.6 * j / 6)
            for sgn in (-1, 1):
                d = _unit(np.cross(tng, horiz(j * 1.57)) * sgn + UP * 0.6)
                side = _unit(np.cross(d, UP))
                nrm = np.cross(side, d)
                leaf = sphere('cactus_green', (0.0, 0.0, 0.0), 1.0, 5, 8)
                m = np.column_stack([d * 1.6, nrm * 0.5, side * 1.1])
                parts.append(xf(leaf, m, offset=tuple(p + d * 1.6)))
    return parts


def aspidistra():
    """Cast-iron plant (aspidistra) about 70 cm high in a copper pot."""
    rng = np.random.default_rng(1965)
    parts, sy, sr = copper_pot(rng, 14.0, 26.0)
    parts += grow_aspidistra(rng, (0.0, sy, 0.0), 16, 62.0)
    return parts


def weeping_fig_small():
    """A weeping fig about 125 cm high in a mustard glazed pot."""
    rng = np.random.default_rng(1964)
    parts, sy, sr = glazed_pot(rng, 'ceramic_mustard', 30.0, 12.0, 18.0, 16.0)
    parts += grow_fig(rng, (0.0, sy, 0.0), 100.0, trunks=2, crown=0.9, leaf=5.5, density=0.85)
    return parts


def planter_trough_long():
    """A long low orange laminate trough, 150 x 40 cm and 45 cm high, of
    mixed foliage: a room divider for an office landscape (long along X)."""
    rng = np.random.default_rng(1983)
    parts, sy, (iw, idp) = square_planter(rng, 'lacquer_orange', 75.0, 20.0, 45.0, r=2.5, wall=1.8)
    parts += grow_snake(rng, (-52.0, sy, 0.0), 8, 55.0, spread=(5.0, 3.0), clumps=2)
    parts += grow_aspidistra(rng, (-22.0, sy, 0.0), 10, 50.0)
    parts += grow_schefflera(rng, (8.0, sy, 0.0), [55.0, 68.0], cluster=12.0)
    parts += grow_aspidistra(rng, (36.0, sy, 2.0), 9, 46.0)
    parts += grow_snake(rng, (60.0, sy, 0.0), 6, 50.0, spread=(4.0, 3.0), clumps=2)
    # pothos trailing over both long edges
    for x, side in ((-38.0, 1.0), (22.0, -1.0), (52.0, 1.0)):
        parts += _trough_trail(rng, x, sy, 20.0 * side, 45.0, side)
    return parts


def _trough_trail(rng, x, sy, z_edge, top, side):
    parts = []
    for k in range(2):
        start = np.array([x + rng.uniform(-6, 6), sy, z_edge * 0.6])
        rim = np.array([start[0] + rng.uniform(-4, 4), top + 1.5, z_edge + side * 1.0])
        drop = rng.uniform(12.0, 28.0)
        end = rim + np.array([rng.uniform(-8, 8), -drop, side * 2.5])
        path = np.vstack([bezier(start, start + UP * 5.0, rim + UP * 3.0 - side * np.array([0, 0, 2.0]), rim, 6),
                          bezier(rim, rim + side * np.array([0, 0, 2.5]), end + UP * 4.0, end, 8)[1:]])
        parts += stalk('stem_green', path, 0.28, 0.18, 5)
        n = max(int(len(path) * 0.8), 4)
        for j in range(n):
            p, tng = along(path, (j + 0.5) / n)
            sd = _unit(np.cross(tng, UP)) * (1 if j % 2 else -1)
            out = np.array([0.0, 0.0, side])
            if p[1] < top:
                d = _unit(-UP * 0.7 + sd * 0.6 + out * 0.3)
                up = out
                base = p + out * 1.0
            else:
                d = _unit(sd + UP * 0.4)
                up = UP
                base = p + UP * 0.8
            parts += _pothos_leaf(base, d, up, rng.uniform(6.0, 9.0), streaks(rng), rng)
    return parts


def planter_trough_tall():
    """A walnut-slat planter box 100 x 40 cm, 75 cm high, with tall snake
    plants and a dragon tree: about 175 cm overall, a planted partition
    (long along X)."""
    rng = np.random.default_rng(1984)
    parts, sy, (iw, idp) = slat_box(rng, 50.0, 20.0, 75.0)
    parts += grow_snake(rng, (-30.0, sy, 0.0), 10, 78.0, spread=(9.0, 4.0), clumps=3)
    parts += grow_dracaena(rng, (4.0, sy, 0.0), [52.0, 70.0, 86.0])
    parts += grow_snake(rng, (32.0, sy, 0.0), 9, 72.0, spread=(8.0, 4.0), clumps=3)
    return parts


PLANTS = {
    'Rubber_Plant.obj': (rubber_plant, 'Rubber plant about 135 cm high in a brown glazed pot.'),
    'Rubber_Plant_Tall.obj': (rubber_plant_tall, 'Tall branched rubber plant about 190 cm high in a brown glazed pot.'),
    'Snake_Plant.obj': (snake_plant, 'Snake plant about 95 cm high in a square white planter.'),
    'Spider_Plant_Hanging.obj': (spider_plant_hanging,
                                 'Spider plant in a macrame hanger; tassel at y 0, hang it by the ring at the top.'),
    'Spider_Plant_Desk.obj': (spider_plant_desk, 'Small spider plant with runners in a cream pot, for a desk.'),
    'Yucca_Cane.obj': (yucca_cane, 'Three yucca canes about 180 cm high in a terracotta pot.'),
    'Dracaena_Marginata.obj': (dracaena_marginata, 'Red-edged dragon tree about 175 cm high in a chrome cylinder.'),
    'Kentia_Palm.obj': (kentia_palm, 'Kentia palm about 155 cm high in a wicker basket.'),
    'Kentia_Palm_Tall.obj': (kentia_palm_tall, 'Tall kentia palm about 215 cm high in a wicker basket.'),
    'Parlour_Palm.obj': (parlour_palm, 'Small parlour palm about 40 cm high in a mustard pot, for a desk.'),
    'Swiss_Cheese_Plant.obj': (swiss_cheese_plant,
                               'Split-leaf plant about 135 cm high on a moss pole, orange planter; leaves along X.'),
    'Boston_Fern.obj': (boston_fern, 'Boston fern in a cream pot on a walnut plant stand, about 120 cm high.'),
    'Umbrella_Tree.obj': (umbrella_tree, 'Umbrella tree about 180 cm high in a white fibreglass bowl planter.'),
    'Pothos_Trailing.obj': (pothos_trailing, 'Golden pothos trailing over its pot onto a shelf (mostly to +Z).'),
    'Cactus_Desk.obj': (cactus_desk, 'Three small cacti in a terracotta pot, for a desk.'),
    'Succulent_Bowl.obj': (succulent_bowl, 'Low glazed bowl of succulents and a small jade plant.'),
    'Aspidistra.obj': (aspidistra, 'Cast-iron plant about 70 cm high in a copper pot.'),
    'Weeping_Fig_Small.obj': (weeping_fig_small, 'Weeping fig about 125 cm high in a mustard glazed pot.'),
    'Planter_Trough_Long.obj': (planter_trough_long,
                                'Orange trough 150x40 cm of mixed foliage, a low room divider, long along X.'),
    'Planter_Trough_Tall.obj': (planter_trough_tall,
                                'Walnut-slat planter 100x40x75 cm with tall plants, a planted partition, along X.'),
}


# --- writing ----------------------------------------------------------------------

def _own_library(text):
    """*text* (an OBJ by make_70s_models' writer) naming the plants' library."""
    return text.replace(f'mtllib {m70.MTL}', f'mtllib {MTL}', 1)


def obj_text(name, comment, parts):
    """The OBJ of *parts* (centimetres) in Fio units, naming the plants'
    material library beside it."""
    meshes = []
    for p in m70.flatten(parts):
        if len(p.f):
            # Leaves that would dip below the floor lie on it instead.
            v = p.v.copy()
            v[:, 1] = np.where(v[:, 1] < 0.0, 0.15 + 0.02 * np.abs(v[:, 1]) ** 0.5, v[:, 1])
            meshes.append(Mesh(p.material, v, p.n, p.f))
    text = m70.obj_text(name, comment, meshes)
    return _own_library(text.replace('# Made by tools/make_70s_models.py', '# Made by tools/make_70s_plants.py', 1))


def _used(text):
    return {line.split()[1] for line in text.splitlines() if line.startswith('usemtl ')}


def files(names=None):
    """``{file name: text}``: the plants (and make_70s_models' planters) and
    the material library they use, all in one folder."""
    out = {}
    for name, (make, comment) in PLANTS.items():
        if names is None or name in names:
            out[name] = obj_text(name, comment, make())
    for name, (make, comment) in m70.PLANTERS.items():
        if names is None or name in names:
            out[name] = _own_library(m70.obj_text(name, comment, make()))
    # The library has every material any plant uses (not only those written
    # now, so building a few never drops another's).
    used = set().union(*(_used(text) for text in out.values())) if out else set()
    used |= PLANT_MATERIALS
    out[MTL] = m70.mtl_text(used, '# Plants and planters (tools/make_70s_plants.py).')
    return out


#: The materials the plants use (checked by tests/tools/test_70s_plants.py).
PLANT_MATERIALS = {
    'bark', 'brass', 'cactus_green', 'ceramic_brown', 'ceramic_cream', 'ceramic_mustard', 'ceramic_olive', 'chrome',
    'copper', 'enamel_putty', 'fibreglass_white', 'lacquer_orange', 'leaf_cream', 'leaf_dark', 'leaf_dry',
    'leaf_fern', 'leaf_greygreen', 'leaf_light', 'leaf_mid', 'leaf_midrib', 'leaf_palm', 'leaf_red', 'leaf_rubber',
    'leaf_yellow', 'macrame_cord', 'moss', 'plastic_beige', 'plastic_black', 'recess_dark', 'soil', 'spine',
    'stem_green', 'succulent_blue', 'terracotta', 'walnut', 'walnut_dark', 'walnut_veneer', 'wicker'}


def build(out_dir=None, names=None):
    made = files(names)
    if out_dir:
        for name, text in made.items():
            path = os.path.join(out_dir, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, 'w') as handle:
                handle.write(text)
            print(path)
        return
    data = make_office_pack._read_pack(PACK)
    data.update({FOLDER + name: text.encode('utf-8') for name, text in made.items()})
    make_office_pack.write(data, PACK)
    print('%s: %s' % (PACK, ', '.join(sorted(made))))
    # Nothing of the plants stays in the 1970s pack.
    old = make_office_pack._read_pack(m70.PACK)
    stale = [n for n in old if n.startswith(OLD_MEMBERS)]
    if stale:
        for n in stale:
            del old[n]
        make_office_pack.write(old, m70.PACK)
        print('%s: removed %d old plant members' % (m70.PACK, len(stale)))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
