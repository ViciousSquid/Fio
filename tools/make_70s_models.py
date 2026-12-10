#!/usr/bin/env python3
"""Make late-1970s office furniture and fittings into ``assets/1970s.fiopak``.

Typist's swivel chair, shell lounge chair, fat club chair, a celadon steel
desk, a walnut executive desk with a striped orange front, lateral files,
office-landscape partitions (straight and quarter-round), a white
workstation with an overhead bin, a beige computer terminal (a ficus and a
tropical plant in planters, too, packed with the plants by
tools/make_70s_plants.py), a water cooler, a fire extinguisher, an overhead
projector and its screen, a rotary telephone and an electric typewriter --
generic period pieces, no makes or marks.

Built like tools/make_conference_models.py (whose ``Mesh``, ``rounded_box``,
``cylinder`` and ``sphere`` this reuses): smooth rounded shapes, puffed
cushions, plus a few more shapes made here -- surfaces of revolution
(``lathe``), shapes swept along a path (``sweep``, ``tube``), thick curved
shells with rounded rims (``shell_patch``) and leaves.

Everything is modelled in centimetres and written in Fio units (times CM:
the player is 100 units, 1.8 m), Y up, standing on y 0, centred on x and z
unless its comment says otherwise. Seats face +Z (a sitter looks along +Z);
everything else has its front -- drawers, screen, taps, lens -- towards +Z,
as the office pack's models do (so a desk's user sits on its +Z side).
The materials (``office_1970s.mtl``) carry HD_High's roughness and
metalness (``Pr`` / ``Pm``).

    python3 tools/make_70s_models.py [OUT_DIR]
    (default: into assets/1970s.fiopak under assets/models/1970s/;
    with OUT_DIR, loose files for preview)
"""

from __future__ import annotations

import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_office_pack  # noqa: E402
import make_conference_models as conference  # noqa: E402
import office_paper  # noqa: E402
import ohp_slides  # noqa: E402
from make_conference_models import Mesh, cylinder, rounded_box, sphere  # noqa: E402

CM = make_office_pack.CM
MTL = 'office_1970s.mtl'
FOLDER = 'assets/models/1970s/'
PACK = os.path.join(make_office_pack.ASSETS, '1970s.fiopak')

# name: (Kd, Ks, Ns, Pr, Pm[, extra MTL lines]) -- Kd is an sRGB colour (the
# HD renderer takes it to linear light).
MATERIALS = {
    # metals
    'chrome': ((0.78, 0.79, 0.80), (1.0, 1.0, 1.0), 800.0, 0.07, 1.0),
    'aluminium_satin': ((0.74, 0.74, 0.75), (0.8, 0.8, 0.8), 200.0, 0.32, 1.0),
    'steel_dark': ((0.16, 0.16, 0.17), (0.5, 0.5, 0.5), 120.0, 0.38, 0.85),
    'brass': ((0.78, 0.62, 0.30), (0.9, 0.8, 0.5), 300.0, 0.25, 1.0),
    # plastics and rubber
    'rubber_black': ((0.035, 0.035, 0.035), (0.05, 0.05, 0.05), 8.0, 0.85, 0.0),
    'plastic_black': ((0.045, 0.045, 0.048), (0.3, 0.3, 0.3), 60.0, 0.42, 0.0),
    'plastic_cream': ((0.90, 0.87, 0.78), (0.4, 0.4, 0.4), 120.0, 0.30, 0.0),
    'fibreglass_white': ((0.93, 0.92, 0.88), (0.7, 0.7, 0.7), 300.0, 0.16, 0.0),
    'plastic_beige': ((0.84, 0.79, 0.67), (0.3, 0.3, 0.3), 80.0, 0.40, 0.0),
    'plastic_beige_dark': ((0.55, 0.51, 0.43), (0.2, 0.2, 0.2), 40.0, 0.50, 0.0),
    'plastic_charcoal': ((0.13, 0.13, 0.14), (0.3, 0.3, 0.3), 60.0, 0.45, 0.0),
    'plastic_avocado': ((0.50, 0.53, 0.22), (0.5, 0.5, 0.5), 160.0, 0.26, 0.0),
    'plastic_offwhite': ((0.91, 0.89, 0.83), (0.4, 0.4, 0.4), 120.0, 0.32, 0.0),
    'plastic_red': ((0.78, 0.10, 0.08), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_blue': ((0.12, 0.30, 0.70), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'key_dark': ((0.10, 0.095, 0.09), (0.25, 0.25, 0.25), 50.0, 0.50, 0.0),
    'key_grey': ((0.48, 0.46, 0.42), (0.25, 0.25, 0.25), 50.0, 0.50, 0.0),
    'crt_glass': ((0.045, 0.06, 0.055), (1.0, 1.0, 1.0), 900.0, 0.05, 0.0),
    # A GUI screen (engine.gui_models): a Prop with this model shows the GUI
    # it holds for 'terminal_screen' here, dark in Play when it holds none.
    # Its Ke marks it emissive: it lights the desk in its GUI's colour
    # (engine.screen_light).
    'terminal_screen': ((1.0, 1.0, 1.0), (0.3, 0.3, 0.3), 60.0, 0.15, 0.0,
                        ('d 1.0', 'map_Kd tools/gui.png', 'Ke %.2f %.2f %.2f' % ((0.3,) * 3))),
    'crt_mask': ((0.015, 0.015, 0.015), (0.05, 0.05, 0.05), 10.0, 0.80, 0.0),
    'recess_dark': ((0.05, 0.05, 0.05), (0.05, 0.05, 0.05), 10.0, 0.80, 0.0),
    'glass_clear': ((0.86, 0.91, 0.91), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.25',)),
    'bottle_blue': ((0.70, 0.84, 0.94), (1.0, 1.0, 1.0), 900.0, 0.05, 0.0, ('d 0.6',)),
    'paper_white': ((0.95, 0.95, 0.93), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'label_card': ((0.93, 0.91, 0.84), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'gauge_face': ((0.95, 0.95, 0.92), (0.6, 0.6, 0.6), 300.0, 0.10, 0.0),
    # enamels and laminates
    'enamel_celadon': ((0.66, 0.77, 0.66), (0.5, 0.5, 0.5), 140.0, 0.34, 0.0),
    'enamel_orange': ((0.87, 0.42, 0.11), (0.5, 0.5, 0.5), 140.0, 0.32, 0.0),
    'enamel_cream': ((0.91, 0.87, 0.75), (0.5, 0.5, 0.5), 140.0, 0.32, 0.0),
    'enamel_putty': ((0.74, 0.70, 0.62), (0.4, 0.4, 0.4), 120.0, 0.38, 0.0),
    'enamel_white': ((0.92, 0.92, 0.89), (0.5, 0.5, 0.5), 140.0, 0.30, 0.0),
    'enamel_grey': ((0.70, 0.71, 0.70), (0.5, 0.5, 0.5), 140.0, 0.34, 0.0),
    'enamel_grey_dark': ((0.42, 0.43, 0.43), (0.4, 0.4, 0.4), 100.0, 0.40, 0.0),
    'enamel_red': ((0.72, 0.06, 0.05), (0.7, 0.7, 0.7), 300.0, 0.22, 0.0),
    'laminate_offwhite': ((0.88, 0.86, 0.79), (0.4, 0.4, 0.4), 90.0, 0.40, 0.0),
    'laminate_white': ((0.93, 0.93, 0.90), (0.4, 0.4, 0.4), 90.0, 0.36, 0.0),
    'lacquer_orange': ((0.80, 0.34, 0.08), (0.7, 0.7, 0.7), 250.0, 0.24, 0.0),
    'lacquer_groove': ((0.30, 0.10, 0.03), (0.2, 0.2, 0.2), 30.0, 0.55, 0.0),
    'walnut': ((0.30, 0.18, 0.095), (0.5, 0.5, 0.5), 150.0, 0.32, 0.0),
    'walnut_dark': ((0.20, 0.12, 0.07), (0.4, 0.4, 0.4), 120.0, 0.34, 0.0),
    'walnut_veneer': ((0.33, 0.20, 0.11), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'laminate_taupe': ((0.62, 0.58, 0.52), (0.4, 0.4, 0.4), 90.0, 0.40, 0.0),
    'walnut_end': ((0.27, 0.15, 0.08), (0.4, 0.4, 0.4), 120.0, 0.36, 0.0),
    # fabrics
    'fabric_orange': ((0.82, 0.36, 0.08), (0.05, 0.05, 0.05), 6.0, 0.88, 0.0),
    'fabric_burnt_orange': ((0.70, 0.27, 0.06), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'velour_tan': ((0.76, 0.48, 0.22), (0.1, 0.1, 0.1), 10.0, 0.80, 0.0),
    'fabric_oatmeal': ((0.69, 0.63, 0.53), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'fabric_brown': ((0.36, 0.23, 0.14), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'fabric_olive': ((0.53, 0.52, 0.40), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'fabric_rust': ((0.76, 0.29, 0.13), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'fabric_mustard': ((0.82, 0.63, 0.17), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'board_white': ((0.95, 0.95, 0.94), (1.0, 1.0, 1.0), 500.0, 0.12, 0.0,
                    ('d 1.0', 'map_Kd whiteboard_notes.png')),
    'clock_face': ((0.96, 0.96, 0.95), (0.2, 0.2, 0.2), 30.0, 0.50, 0.0, ('d 1.0', 'map_Kd clock_face.png')),
    'screen_white': ((0.94, 0.94, 0.93), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0),
    # plants
    'leaf_dark': ((0.10, 0.27, 0.08), (0.4, 0.4, 0.4), 120.0, 0.42, 0.0),
    'leaf_mid': ((0.18, 0.38, 0.12), (0.4, 0.4, 0.4), 120.0, 0.42, 0.0),
    'leaf_light': ((0.32, 0.50, 0.17), (0.4, 0.4, 0.4), 120.0, 0.45, 0.0),
    'stem_green': ((0.36, 0.45, 0.20), (0.2, 0.2, 0.2), 30.0, 0.60, 0.0),
    'bark': ((0.40, 0.33, 0.24), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'soil': ((0.17, 0.12, 0.08), (0.02, 0.02, 0.02), 2.0, 1.00, 0.0),
    # things people leave about
    'felt_brown': ((0.30, 0.21, 0.14), (0.03, 0.03, 0.03), 4.0, 0.92, 0.0),
    'hat_band': ((0.09, 0.07, 0.06), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'water': ((0.80, 0.88, 0.90), (1.0, 1.0, 1.0), 900.0, 0.02, 0.0, ('d 0.35',)),
    'paper_crumpled': ((0.90, 0.89, 0.85), (0.05, 0.05, 0.05), 8.0, 0.92, 0.0),
    # light fittings, switched off
    'bulb_opal': ((0.88, 0.87, 0.84), (0.7, 0.7, 0.7), 300.0, 0.18, 0.0),
    'baffle_black': ((0.025, 0.025, 0.027), (0.7, 0.7, 0.7), 260.0, 0.22, 0.0),
    # more plants and planters (tools/make_70s_plants.py)
    'leaf_rubber': ((0.065, 0.14, 0.05), (0.6, 0.6, 0.6), 300.0, 0.27, 0.0),
    'leaf_midrib': ((0.50, 0.44, 0.30), (0.3, 0.3, 0.3), 60.0, 0.45, 0.0),
    'leaf_red': ((0.50, 0.11, 0.12), (0.4, 0.4, 0.4), 120.0, 0.35, 0.0),
    'leaf_yellow': ((0.80, 0.74, 0.28), (0.4, 0.4, 0.4), 120.0, 0.42, 0.0),
    'leaf_cream': ((0.88, 0.88, 0.72), (0.4, 0.4, 0.4), 120.0, 0.42, 0.0),
    'leaf_greygreen': ((0.38, 0.47, 0.30), (0.4, 0.4, 0.4), 120.0, 0.40, 0.0),
    'leaf_palm': ((0.24, 0.42, 0.13), (0.3, 0.3, 0.3), 80.0, 0.48, 0.0),
    'leaf_fern': ((0.34, 0.55, 0.15), (0.2, 0.2, 0.2), 40.0, 0.60, 0.0),
    'leaf_dry': ((0.56, 0.43, 0.24), (0.1, 0.1, 0.1), 10.0, 0.85, 0.0),
    'cactus_green': ((0.21, 0.37, 0.17), (0.3, 0.3, 0.3), 60.0, 0.55, 0.0),
    'succulent_blue': ((0.53, 0.65, 0.57), (0.3, 0.3, 0.3), 60.0, 0.55, 0.0),
    'spine': ((0.90, 0.88, 0.78), (0.2, 0.2, 0.2), 30.0, 0.60, 0.0),
    'moss': ((0.30, 0.29, 0.14), (0.02, 0.02, 0.02), 2.0, 0.98, 0.0),
    'terracotta': ((0.69, 0.37, 0.23), (0.1, 0.1, 0.1), 10.0, 0.85, 0.0),
    'ceramic_brown': ((0.32, 0.18, 0.09), (1.0, 1.0, 1.0), 700.0, 0.09, 0.0),
    'ceramic_olive': ((0.42, 0.42, 0.19), (1.0, 1.0, 1.0), 700.0, 0.09, 0.0),
    'ceramic_mustard': ((0.80, 0.57, 0.14), (1.0, 1.0, 1.0), 700.0, 0.09, 0.0),
    'ceramic_cream': ((0.89, 0.85, 0.73), (1.0, 1.0, 1.0), 700.0, 0.10, 0.0),
    'copper': ((0.80, 0.48, 0.32), (0.9, 0.6, 0.4), 300.0, 0.26, 1.0),
    'wicker': ((0.71, 0.55, 0.32), (0.1, 0.1, 0.1), 10.0, 0.78, 0.0),
    'macrame_cord': ((0.86, 0.80, 0.66), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0),
    # the overhead projector's lit parts (emission set by the map)
    'ohp_stage': ((0.95, 0.96, 0.96), (1.0, 1.0, 1.0), 900.0, 0.06, 0.0, ('d 1.0', 'Ke 2.6 2.5 2.3')),
    'ohp_lens': ((0.94, 0.95, 0.96), (1.0, 1.0, 1.0), 900.0, 0.05, 0.0, ('d 1.0', 'Ke 4.0 3.9 3.6')),
}


# --- shapes -----------------------------------------------------------------

def rot(axis, deg):
    """The 3x3 rotation of *deg* degrees about the axis 'x', 'y' or 'z'."""
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    if axis == 'x':
        return np.array([[1, 0, 0], [0, c, -s], [0, s, c]])
    if axis == 'y':
        return np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])
    return np.array([[c, -s, 0], [s, c, 0], [0, 0, 1]])


def xf(mesh, m=None, offset=(0.0, 0.0, 0.0), pivot=(0.0, 0.0, 0.0)):
    """A copy of *mesh* transformed by the linear map *m* about *pivot*, then
    moved by *offset* (normals by m's inverse transpose; a map that flips
    handedness flips the winding too)."""
    pivot = np.asarray(pivot, dtype=np.float64)
    v = mesh.v - pivot
    n = mesh.n
    f = mesh.f.copy()
    if m is not None:
        m = np.asarray(m, dtype=np.float64)
        v = v @ m.T
        n = n @ np.linalg.inv(m)
        n = n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
        if np.linalg.det(m) < 0:
            f = f[:, [0, 2, 1]]
    return Mesh(mesh.material, v + pivot + offset, n, f)


def xfs(parts, m=None, offset=(0.0, 0.0, 0.0), pivot=(0.0, 0.0, 0.0)):
    return [xf(p, m, offset, pivot) for p in parts]


def wind_by_normals(mesh):
    """Wind each triangle to face the way its vertex normals point."""
    v, f, n = mesh.v, mesh.f, mesh.n
    if not len(f):
        return mesh
    fn = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    nv = n[f[:, 0]] + n[f[:, 1]] + n[f[:, 2]]
    back = np.einsum('ij,ij->i', fn, nv) < 0.0
    mesh.f = np.where(back[:, None], f[:, [0, 2, 1]], f)
    return mesh


def resmooth(mesh):
    """Smooth vertex normals from the faces (welded across seams)."""
    mesh.n = conference._smooth_normals(mesh)
    return mesh


def _unit(a):
    a = np.asarray(a, dtype=np.float64)
    return a / np.maximum(np.linalg.norm(a, axis=-1, keepdims=True), 1e-12)


def box(material, lo, hi, r, puff=0.0, rounds=3, inner=None):
    """A rounded box between corners *lo* and *hi*."""
    lo, hi = np.asarray(lo, dtype=np.float64), np.asarray(hi, dtype=np.float64)
    if inner is None:
        inner = 6 if puff else 1
    return rounded_box(material, (lo + hi) / 2.0, (hi - lo) / 2.0, r, puff=puff,
                       rounds=rounds, inner=inner)


def lathe(material, profile, segments=32, a0=0.0, a1=360.0, smooth=50.0, centre=(0.0, 0.0, 0.0)):
    """A surface of revolution about the vertical axis through *centre*.

    *profile* is a list of (radius, y), walked with the solid on its left
    (counter-clockwise in the r-y plane); corners sharper than *smooth*
    degrees stay hard. Angle 0 is +Z, 90 is +X."""
    p = [np.asarray(q, dtype=np.float64) for q in profile]
    p = [q for i, q in enumerate(p) if i == 0 or np.linalg.norm(q - p[i - 1]) > 1e-9]
    normals = []
    for i in range(len(p) - 1):
        d = p[i + 1] - p[i]
        normals.append(np.array([d[1], -d[0]]) / np.linalg.norm(d))
    cos_limit = math.cos(math.radians(smooth))
    angles = np.radians(np.linspace(a0, a1, segments + 1))
    sin_t, cos_t = np.sin(angles), np.cos(angles)
    cx, cy, cz = centre
    verts, norms, faces = [], [], []
    count = len(normals)
    for i, n in enumerate(normals):
        ends = []
        for j, other in ((i, i - 1), (i + 1, i + 1)):
            m = n
            neighbour = other if 0 <= other < count and other != i else None
            if neighbour is not None and float(np.dot(n, normals[neighbour])) > cos_limit:
                m = _unit(n + normals[neighbour])
            if p[j][0] < 1e-6:
                m = np.array([0.0, 1.0 if m[1] >= 0 else -1.0])
            ends.append((p[j], m))
        base = len(verts)
        for (q, m) in ends:
            for k in range(segments + 1):
                verts.append((cx + q[0] * sin_t[k], cy + q[1], cz + q[0] * cos_t[k]))
                norms.append((m[0] * sin_t[k], m[1], m[0] * cos_t[k]))
        w = segments + 1
        for k in range(segments):
            a, b = base + k, base + k + 1
            c, d = base + w + k + 1, base + w + k
            faces += [(a, b, c), (a, c, d)]
    return wind_by_normals(Mesh(material, verts, norms, faces))


def _grid_faces(nu, nv, base=0):
    idx = np.arange(nu * nv).reshape(nu, nv) + base
    a, b, c, d = idx[:-1, :-1], idx[1:, :-1], idx[1:, 1:], idx[:-1, 1:]
    return np.concatenate([np.stack([a, b, c], -1).reshape(-1, 3),
                           np.stack([a, c, d], -1).reshape(-1, 3)])


def _grid_normals(P):
    pu = np.gradient(P, axis=0)
    pv = np.gradient(P, axis=1)
    n = np.cross(pu, pv)
    length = np.linalg.norm(n, axis=-1, keepdims=True)
    bad = length[..., 0] < 1e-9
    n = n / np.maximum(length, 1e-12)
    if bad.any():
        # A collapsed edge (a pole): take the mean of the good normals there.
        good = n[~bad].mean(axis=0) if (~bad).any() else np.array([0.0, 1.0, 0.0])
        n[bad] = _unit(good)
    return n


def surface(material, P, flip=False, double=False, gap=0.03):
    """A sheet through the grid of points *P* (nu, nv, 3); with *double*, a
    back face too, *gap* behind it."""
    P = np.asarray(P, dtype=np.float64)
    nu, nv = P.shape[:2]
    N = _grid_normals(P) * (-1.0 if flip else 1.0)
    faces = _grid_faces(nu, nv)
    v, n = P.reshape(-1, 3), N.reshape(-1, 3)
    out = [wind_by_normals(Mesh(material, v, n, faces))]
    if double:
        out.append(wind_by_normals(Mesh(material, v - n * gap, -n, faces)))
    return out


def shell_patch(material, P, thickness, rim_steps=4, inner_material=None):
    """A thick shell whose middle surface is the grid *P* (nu, nv, 3): two
    faces *thickness* apart joined by a half-round rim all round."""
    P = np.asarray(P, dtype=np.float64)
    nu, nv = P.shape[:2]
    N = _grid_normals(P)
    h = thickness / 2.0
    faces = _grid_faces(nu, nv)
    out = [wind_by_normals(Mesh(material, (P + N * h).reshape(-1, 3), N.reshape(-1, 3), faces)),
           wind_by_normals(Mesh(inner_material or material, (P - N * h).reshape(-1, 3),
                                -N.reshape(-1, 3), faces))]
    loop = ([(i, 0) for i in range(nu)] + [(nu - 1, j) for j in range(1, nv)]
            + [(i, nv - 1) for i in range(nu - 2, -1, -1)] + [(0, j) for j in range(nv - 2, 0, -1)])
    verts, norms = [], []
    for (i, j) in loop:
        ii = 1 if i == 0 else (nu - 2 if i == nu - 1 else i)
        jj = 1 if j == 0 else (nv - 2 if j == nv - 1 else j)
        n = N[i, j]
        b = P[i, j] - P[ii, jj]
        b = b - n * np.dot(b, n)
        b = _unit(b) if np.linalg.norm(b) > 1e-9 else np.zeros(3)
        for k in range(rim_steps + 1):
            a = math.pi * k / rim_steps
            d = n * math.cos(a) + b * math.sin(a)
            verts.append(P[i, j] + d * h)
            norms.append(_unit(d) if np.linalg.norm(d) > 1e-9 else n)
    w = rim_steps + 1
    rim_faces = []
    count = len(loop)
    for q in range(count):
        q1 = (q + 1) % count
        for k in range(rim_steps):
            a, b = q * w + k, q1 * w + k
            rim_faces += [(a, b, b + 1), (a, b + 1, a + 1)]
    out.append(wind_by_normals(Mesh(material, verts, norms, rim_faces)))
    return out


def shell_outline(material, outline, fn, thickness, rings=8, rim_steps=4, inner_material=None):
    """A thick shell over a flat 2D *outline* (a counter-clockwise loop round
    the origin) bent into 3D by *fn* ((n, 2) -> (n, 3)): rings of the
    outline shrunk to its middle, two faces *thickness* apart, a half-round
    rim along the edge."""
    o = np.asarray(outline, dtype=np.float64)
    m = len(o)
    flat = [np.zeros((1, 2))] + [o * (k / rings) for k in range(1, rings + 1)]
    flat = np.vstack(flat)
    eps = 1e-3
    P = fn(flat)
    du = fn(flat + (eps, 0.0)) - fn(flat - (eps, 0.0))
    dv = fn(flat + (0.0, eps)) - fn(flat - (0.0, eps))
    N = _unit(np.cross(du, dv))
    faces = [(0, 1 + j, 1 + (j + 1) % m) for j in range(m)]
    for k in range(1, rings):
        a0, b0 = 1 + (k - 1) * m, 1 + k * m
        for j in range(m):
            j1 = (j + 1) % m
            faces += [(a0 + j, b0 + j, b0 + j1), (a0 + j, b0 + j1, a0 + j1)]
    h = thickness / 2.0
    out = [wind_by_normals(Mesh(material, P + N * h, N, faces)),
           wind_by_normals(Mesh(inner_material or material, P - N * h, -N, faces))]
    edge = flat[-m:]
    tan = np.roll(edge, -1, axis=0) - np.roll(edge, 1, axis=0)
    out2 = _unit(np.stack([tan[:, 1], -tan[:, 0]], 1))
    B = fn(edge + out2 * eps) - fn(edge)
    Pe, Ne = P[-m:], N[-m:]
    B = _unit(B - Ne * np.einsum('ij,ij->i', B, Ne)[:, None])
    verts, norms, rim_faces = [], [], []
    for j in range(m):
        for k in range(rim_steps + 1):
            a = math.pi * k / rim_steps
            d = Ne[j] * math.cos(a) + B[j] * math.sin(a)
            verts.append(Pe[j] + d * h)
            norms.append(d)
    w = rim_steps + 1
    for j in range(m):
        j1 = (j + 1) % m
        for k in range(rim_steps):
            a, b = j * w + k, j1 * w + k
            rim_faces += [(a, b, b + 1), (a, b + 1, a + 1)]
    out.append(wind_by_normals(Mesh(material, verts, norms, rim_faces)))
    return out


def squircle(hw, hh, power=4.0, count=24):
    """A counter-clockwise superellipse loop of half sizes *hw*, *hh*."""
    pts = []
    for k in range(count):
        t = 2.0 * math.pi * k / count
        c, s = math.cos(t), math.sin(t)
        pts.append((hw * math.copysign(abs(c) ** (2.0 / power), c),
                    hh * math.copysign(abs(s) ** (2.0 / power), s)))
    return pts


def rrect(hw, hh, r, steps=4):
    """A counter-clockwise rounded rectangle of half sizes *hw*, *hh*."""
    r = min(r, hw, hh)
    pts = []
    for cx, cy, a0 in ((hw - r, -(hh - r), -90.0), (hw - r, hh - r, 0.0),
                       (-(hw - r), hh - r, 90.0), (-(hw - r), -(hh - r), 180.0)):
        for k in range(steps + 1):
            a = math.radians(a0 + 90.0 * k / steps)
            q = (cx + r * math.cos(a), cy + r * math.sin(a))
            if not pts or math.hypot(q[0] - pts[-1][0], q[1] - pts[-1][1]) > 1e-9:
                pts.append(q)
    if math.hypot(pts[0][0] - pts[-1][0], pts[0][1] - pts[-1][1]) < 1e-9:
        pts.pop()
    return pts


def _resample(loop, step):
    """The closed 2D *loop* with extra points so no edge is longer than *step*."""
    out = []
    for i, p in enumerate(loop):
        q = loop[(i + 1) % len(loop)]
        n = max(int(math.ceil(math.hypot(q[0] - p[0], q[1] - p[1]) / step)), 1)
        for k in range(n):
            out.append((p[0] + (q[0] - p[0]) * k / n, p[1] + (q[1] - p[1]) * k / n))
    return out


def circle(r, count=10):
    return [(r * math.cos(2 * math.pi * k / count), r * math.sin(2 * math.pi * k / count))
            for k in range(count)]


def _tangents(path, closed):
    path = np.asarray(path, dtype=np.float64)
    if closed:
        t = np.roll(path, -1, axis=0) - np.roll(path, 1, axis=0)
    else:
        t = np.empty_like(path)
        t[1:-1] = path[2:] - path[:-2]
        t[0] = path[1] - path[0]
        t[-1] = path[-1] - path[-2]
    return _unit(t)


def transport_ups(path):
    """An 'up' at each point of *path*, carried along it without twisting."""
    t = _tangents(path, False)
    start = np.array([0.0, 1.0, 0.0]) if abs(t[0][1]) < 0.9 else np.array([1.0, 0.0, 0.0])
    ups = []
    u = _unit(start - t[0] * np.dot(start, t[0]))
    for ti in t:
        u = u - ti * np.dot(u, ti)
        if np.linalg.norm(u) < 1e-6:
            u = np.array([1.0, 0.0, 0.0]) - ti * ti[0]
        u = _unit(u)
        ups.append(u)
    return np.array(ups)


def sweep(material, path, profile, up=(0.0, 1.0, 0.0), scale=None, closed=False,
          smooth_after=False, caps=False):
    """Sweep the counter-clockwise 2D loop *profile* along *path*.

    At each path point the profile's x runs along cross(tangent, up) and its
    y along the up as squared to the tangent; *up* is one vector or one per
    point, *scale* one (sx, sy) per point. A closed path joins up; *caps*
    closes an open one's ends with flat discs."""
    path = np.asarray(path, dtype=np.float64)
    count = len(path)
    prof = np.asarray(profile, dtype=np.float64)
    m = len(prof)
    ups = np.asarray(up, dtype=np.float64)
    if ups.ndim == 1:
        ups = np.repeat(ups[None, :], count, axis=0)
    sc = np.ones((count, 2)) if scale is None else np.asarray(scale, dtype=np.float64)
    if sc.ndim == 1:
        sc = np.stack([sc, sc], axis=1)
    t = _tangents(path, closed)
    ptan = np.roll(prof, -1, axis=0) - np.roll(prof, 1, axis=0)
    verts, norms = [], []
    rings = []
    for i in range(count):
        side = _unit(np.cross(t[i], ups[i]))
        upv = np.cross(side, t[i])
        sx, sy = sc[i]
        pts = path[i] + np.outer(prof[:, 0] * sx, side) + np.outer(prof[:, 1] * sy, upv)
        n2 = np.stack([ptan[:, 1] * sx, -ptan[:, 0] * sy], axis=1)
        n3 = _unit(np.outer(n2[:, 0], side) + np.outer(n2[:, 1], upv))
        rings.append((side, upv))
        verts.extend(pts)
        norms.extend(n3)
    faces = []
    last = count if closed else count - 1
    for i in range(last):
        i1 = (i + 1) % count
        for j in range(m):
            j1 = (j + 1) % m
            a, b, c, d = i * m + j, i * m + j1, i1 * m + j1, i1 * m + j
            faces += [(a, b, c), (a, c, d)]
    mesh = wind_by_normals(Mesh(material, verts, norms, faces))
    if smooth_after:
        resmooth(mesh)
    out = [mesh]
    if caps and not closed:
        for i, sign in ((0, -1.0), (count - 1, 1.0)):
            ring = np.asarray(verts[i * m:(i + 1) * m])
            centre = ring.mean(axis=0)
            cv = np.vstack([centre[None, :], ring])
            cn = np.repeat((t[i] * sign)[None, :], m + 1, axis=0)
            cf = [(0, 1 + j, 1 + (j + 1) % m) for j in range(m)]
            out.append(wind_by_normals(Mesh(material, cv, cn, cf)))
    return out


def tube(material, path, radius, segments=10, caps=True, up=None):
    """A round tube of *radius* (one, or one per point) along *path*."""
    path = np.asarray(path, dtype=np.float64)
    r = np.broadcast_to(np.asarray(radius, dtype=np.float64), (len(path),))
    ups = transport_ups(path) if up is None else up
    return sweep(material, path, circle(1.0, segments), ups, np.stack([r, r], 1), caps=caps)


def bezier(p0, p1, p2, p3, count=12):
    p0, p1, p2, p3 = (np.asarray(p, dtype=np.float64) for p in (p0, p1, p2, p3))
    t = np.linspace(0.0, 1.0, count)[:, None]
    return ((1 - t) ** 3) * p0 + 3 * ((1 - t) ** 2) * t * p1 + 3 * (1 - t) * t * t * p2 + t ** 3 * p3


def arc_path(centre, radius, a0, a1, count, plane='xz', y=0.0):
    """Points on an arc (degrees; in 'xz' angle 0 is +Z, 90 is +X)."""
    out = []
    for a in np.radians(np.linspace(a0, a1, count)):
        if plane == 'xz':
            out.append((centre[0] + radius * math.sin(a), y, centre[2] + radius * math.cos(a)))
        else:
            out.append((centre[0] + radius * math.cos(a), centre[1] + radius * math.sin(a), centre[2]))
    return np.array(out)


def rounded_loop(hw, hh, r, steps=6):
    """A closed rounded-rectangle path (as a 2D point list), denser at its
    corners, for sweeping a trim round."""
    pts = rrect(hw, hh, r, steps)
    out = []
    for i, p in enumerate(pts):
        q = pts[(i + 1) % len(pts)]
        out.append(p)
        length = math.hypot(q[0] - p[0], q[1] - p[1])
        extra = int(length // 12.0)
        for k in range(1, extra + 1):
            f = k / (extra + 1.0)
            out.append((p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f))
    return out


def prism(material, poly, origin, ax_u, ax_v, depth):
    """A flat-faced prism: the convex 2D polygon *poly* in the plane through
    *origin* spanned by *ax_u*, *ax_v*, raised *depth* along their normal."""
    origin, ax_u, ax_v = (np.asarray(a, dtype=np.float64) for a in (origin, ax_u, ax_v))
    w = _unit(np.cross(ax_u, ax_v))
    bottom = [origin + ax_u * u + ax_v * v for u, v in poly]
    top = [p + w * depth for p in bottom]
    verts, norms, faces = [], [], []
    base = len(verts)
    verts += top
    norms += [w] * len(top)
    faces += [(base, base + k, base + k + 1) for k in range(1, len(top) - 1)]
    centre = np.mean(bottom, axis=0)
    for k in range(len(poly)):
        k1 = (k + 1) % len(poly)
        side = _unit(np.cross(bottom[k1] - bottom[k], w))
        if np.dot(side, (bottom[k] + bottom[k1]) / 2.0 - centre) < 0:
            side = -side
        base = len(verts)
        verts += [bottom[k], bottom[k1], top[k1], top[k]]
        norms += [side] * 4
        faces += [(base, base + 1, base + 2), (base, base + 2, base + 3)]
    return wind_by_normals(Mesh(material, verts, norms, faces))


def clip_poly(poly, a, b, c):
    """The part of the convex *poly* where a*u + b*v <= c."""
    out = []
    for i in range(len(poly)):
        p, q = np.asarray(poly[i]), np.asarray(poly[(i + 1) % len(poly)])
        fp, fq = a * p[0] + b * p[1] - c, a * q[0] + b * q[1] - c
        if fp <= 0:
            out.append(p)
        if fp * fq < 0:
            out.append(p + (q - p) * (fp / (fp - fq)))
    return out


def deform(mesh, fn):
    """*mesh* with each vertex moved by *fn* (n, 3) -> (n, 3); normals
    recomputed."""
    out = Mesh(mesh.material, fn(mesh.v.copy()), mesh.n, mesh.f)
    return resmooth(out)


def textured_quad(material, origin, ax_u, ax_v, uv=((0.0, 0.0), (1.0, 1.0)), steps=(1, 1)):
    """A flat face from *origin* spanning *ax_u* by *ax_v*, facing along
    their cross product, with texture coordinates running *uv* corner to
    corner (swap u0 and u1 to mirror it)."""
    origin, ax_u, ax_v = (np.asarray(a, dtype=np.float64) for a in (origin, ax_u, ax_v))
    nu, nv = steps[0] + 1, steps[1] + 1
    a, b = np.linspace(0.0, 1.0, nu), np.linspace(0.0, 1.0, nv)
    P = origin + a[:, None, None] * ax_u + b[None, :, None] * ax_v
    n = _unit(np.cross(ax_u, ax_v))
    (u0, v0), (u1, v1) = uv
    T = np.stack(np.meshgrid(u0 + (u1 - u0) * a, v0 + (v1 - v0) * b, indexing='ij'), -1)
    mesh = wind_by_normals(Mesh(material, P.reshape(-1, 3), np.repeat(n[None, :], nu * nv, 0),
                                _grid_faces(nu, nv)))
    mesh.uv = T.reshape(-1, 2)
    return mesh


def textured_disc(material, centre, radius, normal_axis=2, segments=48):
    """A flat round face (facing +axis) with texture coordinates mapping the
    unit square onto it, centred."""
    centre = np.asarray(centre, dtype=np.float64)
    a, b = [i for i in range(3) if i != normal_axis]
    verts, uvs = [centre.copy()], [(0.5, 0.5)]
    for k in range(segments):
        t = 2.0 * math.pi * k / segments
        q = centre.copy()
        q[a] += radius * math.cos(t)
        q[b] += radius * math.sin(t)
        verts.append(q)
        uvs.append((0.5 + 0.5 * math.cos(t), 0.5 + 0.5 * math.sin(t)))
    n = np.zeros(3)
    n[normal_axis] = 1.0
    faces = [(0, 1 + k, 1 + (k + 1) % segments) for k in range(segments)]
    mesh = wind_by_normals(Mesh(material, verts, np.repeat(n[None, :], len(verts), 0), faces))
    mesh.uv = np.array(uvs)
    return mesh


def _leaf_quads(material, bases, dirs, ups, lengths, widths, fold=0.2, droop=0.12):
    """Many small double-sided leaves (four triangles each), as one mesh."""
    verts, norms, faces = [], [], []
    for p, d, u, length, width in zip(bases, dirs, ups, lengths, widths):
        d = _unit(d)
        side = _unit(np.cross(d, u))
        n = np.cross(side, d)
        mid = p + d * length * 0.42
        tip = p + d * length - n * length * droop
        left = mid - side * width / 2.0 - n * width * fold
        right = mid + side * width / 2.0 - n * width * fold
        quad = [p, left, tip, right]
        for sign, off in ((1.0, 0.0), (-1.0, -0.04)):
            base = len(verts)
            verts += [q + n * off for q in quad]
            norms += [n * sign] * 4
            if sign > 0:
                faces += [(base, base + 2, base + 1), (base, base + 3, base + 2)]
            else:
                faces += [(base, base + 1, base + 2), (base, base + 2, base + 3)]
    return wind_by_normals(Mesh(material, verts, norms, faces))


# --- shared pieces ----------------------------------------------------------

def _drawer(material, x0, x1, y0, y1, z, depth=1.3, r=0.6, card=False, lock=False):
    """A drawer front facing +Z, its back face at *z*: a panel with a
    recessed finger channel along its top (a satin lip inside a dark slot),
    optionally a label holder and a lock."""
    zf = z + depth
    ch = 2.4
    parts = [
        box(material, (x0, y0, z), (x1, y1 - ch - 0.4, zf), r),
        box(material, (x0, y1 - 0.8, z), (x1, y1, zf - 0.2), 0.35, rounds=2),
        box('recess_dark', (x0 + 0.3, y1 - ch - 0.8, z), (x1 - 0.3, y1 - 0.5, zf - 1.0), 0.2, rounds=2),
        box('aluminium_satin', (x0 + 0.5, y1 - ch - 0.7, zf - 1.05), (x1 - 0.5, y1 - ch + 0.1, zf - 0.1),
            0.3, rounds=2),
    ]
    xm = (x0 + x1) / 2.0
    if card:
        cy = y1 - ch - 4.6
        parts += [box('aluminium_satin', (xm - 4.5, cy - 1.6, zf - 0.1), (xm + 4.5, cy + 1.6, zf + 0.25), 0.15,
                      rounds=2),
                  box('label_card', (xm - 3.9, cy - 1.15, zf + 0.2), (xm + 3.9, cy + 1.15, zf + 0.3), 0.05,
                      rounds=1)]
    if lock:
        lx = x1 - 3.5
        ly = y1 - ch - 3.2
        parts += [cylinder('chrome', (lx, ly, zf - 0.2), 0.6, 1.0, 16, axis=2),
                  box('recess_dark', (lx - 0.12, ly - 0.55, zf + 0.35), (lx + 0.12, ly + 0.55, zf + 0.45), 0.05,
                      rounds=1)]
    return parts


def _caster(angle, at, height_top):
    """A black twin-wheel caster swivelled *angle* degrees, its stem at *at*
    (x, z) reaching up to *height_top*."""
    local = [
        cylinder('plastic_black', (-1.2, 2.5, 0.35), 1.4, 2.5, 18, axis=2),
        cylinder('plastic_black', (-1.2, 2.5, -1.75), 1.4, 2.5, 18, axis=2),
        cylinder('steel_dark', (-1.2, 2.5, -1.9), 3.8, 0.45, 8, axis=2),
        box('plastic_black', (-3.0, 3.0, -0.45), (1.3, 5.8, 0.45), 0.4, rounds=2),
        box('plastic_black', (-3.4, 4.7, -2.05), (1.6, 6.0, 2.05), 0.6, rounds=2),
        cylinder('chrome', (0.0, 5.9, 0.0), height_top - 5.8, 0.5, 10),
    ]
    return xfs(local, rot('y', angle), offset=(at[0], 0.0, at[1]))


def _five_star(reach, hub_top, arm_y0, arm_y1, material='chrome', caster_seed=0):
    parts = []
    rng = np.random.default_rng(caster_seed)
    prof = squircle(1.0, 1.0, 4.0, 20)
    for k in range(5):
        deg = 72.0 * k + 18.0
        path = [(3.0, arm_y0, 0.0), (reach * 0.5, (arm_y0 + arm_y1) / 2.0 + 0.2, 0.0),
                (reach - 1.0, arm_y1, 0.0), (reach + 0.2, arm_y1, 0.0), (reach + 0.9, arm_y1, 0.0),
                (reach + 1.3, arm_y1, 0.0)]
        sc = [(2.5, 1.8), (2.1, 1.5), (1.75, 1.25), (1.6, 1.15), (1.15, 0.85), (0.2, 0.2)]
        arm = sweep(material, path, prof, scale=sc, smooth_after=True)
        parts += xfs(arm, rot('y', deg))
        t = math.radians(deg)
        x, z = (reach - 0.4) * math.cos(t), -(reach - 0.4) * math.sin(t)
        parts += _caster(float(rng.uniform(0, 360)), (x, z), arm_y1 - 1.0)
    parts.append(lathe(material, [(0, arm_y0 - 3.4), (4.6, arm_y0 - 3.4), (5.6, arm_y0 - 2.0),
                                  (5.6, arm_y0 + 1.6), (4.2, hub_top - 0.6), (3.4, hub_top), (0, hub_top)],
                       32))
    return parts


# --- seating ----------------------------------------------------------------

def task_chair():
    """Typist's swivel chair: an orange seat pad on a black pan, a cream
    moulded back shell on a chrome flat-bar stem, chrome column and
    five-star base on black twin-wheel casters."""
    parts = _five_star(30.0, 13.5, 9.6, 7.2, caster_seed=7)
    parts += [
        cylinder('chrome', (0, 13.0, 0), 14.0, 2.9, 28),
        lathe('plastic_black', [(0, 26.4), (3.4, 26.4), (3.6, 27.0), (3.6, 27.8), (3.3, 28.3), (0, 28.3)], 28),
        cylinder('chrome', (0, 28.0, 0), 9.0, 2.2, 24),
        lathe('chrome', [(0, 35.0), (2.4, 35.0), (4.5, 36.4), (5.0, 37.0), (0, 37.0)], 28),
        box('steel_dark', (-11.0, 36.6, -12.0), (11.0, 38.8, 10.0), 0.6, rounds=2),
        box('steel_dark', (-5.0, 34.0, -4.0), (5.0, 36.8, 6.0), 0.8, rounds=2),
    ]
    # Height and tilt knobs: a short rod out to the right with a black knob.
    parts += [cylinder('chrome', (5.0, 35.4, 2.0), 13.0, 0.45, 10, axis=0),
              sphere('plastic_black', (18.6, 35.4, 2.0), 1.6, 10, 14),
              cylinder('chrome', (-5.0, 35.4, -1.0), -8.0, 0.4, 10, axis=0),
              cylinder('plastic_black', (-15.5, 35.4, -1.0), 2.6, 1.3, 16, axis=0)]
    # Seat: a black pan and a puffy orange pad with a rolled front edge.
    parts.append(box('plastic_black', (-21.5, 38.6, -19.0), (21.5, 41.4, 21.0), 1.4))
    pad = box('fabric_orange', (-22.8, 40.6, -20.2), (22.8, 47.6, 22.4), 3.4, puff=1.2, rounds=4, inner=8)
    parts.append(deform(pad, lambda v: v + np.stack(
        [np.zeros(len(v)), -1.2 * np.clip((v[:, 2] - 8.0) / 14.0, 0, 1) ** 2 * (v[:, 1] > 44.0),
         np.zeros(len(v))], 1)))
    # The back stem: a flat chrome bar running back under the seat and up.
    arc = [(0.0, 44.4 - 5.6 * math.cos(a), -17.0 - 5.6 * math.sin(a))
           for a in np.linspace(0.0, math.pi / 2.0, 9)]
    path = [(0.0, 38.8, -2.0), (0.0, 38.8, -10.0)] + arc + [(0.0, 52.0, -22.75), (0.0, 62.0, -23.2),
                                                             (0.0, 72.0, -23.7)]
    parts += sweep('chrome', path, rrect(0.6, 2.4, 0.5, 3), up=(1.0, 0.0, 0.0), caps=True)
    parts.append(box('chrome', (-3.6, 63.0, -24.4), (3.6, 73.0, -23.2), 0.5, rounds=2))
    # The back shell: a moulded rounded panel, curved round the sitter and
    # to the small of the back, leaning back a little.
    def bend(q):
        x, y = q[:, 0], q[:, 1] + 74.0
        th = x / 36.0
        v = (y - 60.0) / 28.0
        z = -21.2 + 36.0 * (1.0 - np.cos(th)) + 1.3 * np.sin(math.pi * v) - 0.13 * (y - 60.0)
        return np.stack([36.0 * np.sin(th), y, z], 1)
    outline = [(x * (1.0 + 0.04 * (y / 14.0)), y) for x, y in rrect(20.5, 14.0, 6.0, 6)]
    parts += shell_outline('plastic_cream', _resample(outline, 1.5), bend, 2.4, rings=10)
    return parts


def _lounge_curve(phi):
    """The lounge chair shell's section: radius and height at angle *phi*
    up from the bottom."""
    s, c = math.sin(phi), math.cos(phi)
    r = 42.0 * abs(s) ** 0.6
    y = 46.0 - 24.0 * c ** 0.8 if c > 0 else 46.0 + 50.0 * (-c) ** 0.8
    return r, y


def _lounge_point(theta, phi):
    r, y = _lounge_curve(phi)
    return (r * math.sin(theta), y, -r * math.cos(theta))


def shell_lounge_chair():
    """Swivel lounge chair: a deep cream fibreglass bucket shell, high at
    the back and sweeping down to the arms, lined with a burnt-orange
    upholstered cushion, a round seat cushion, on a chrome pedestal."""
    parts = []
    t = 3.0
    th_max = 2.3

    def phi_top(theta):
        top = 1.6 + 0.8 * ((1.0 + math.cos(theta)) / 2.0) ** 2
        f = min(max((abs(theta) - (th_max - 0.55)) / 0.55, 0.0), 1.0)
        return top - (top - 1.3) * (f * f * (3.0 - 2.0 * f))

    # The bowl under the seat, all the way round.
    phis = np.linspace(0.0, 1.25, 14)
    mid = np.array([_lounge_curve(p) for p in phis])
    tang = np.gradient(mid, axis=0)
    n2 = _unit(np.stack([tang[:, 1], -tang[:, 0]], 1))
    outer = mid + n2 * (t / 2.0 - 0.2)
    inner = mid - n2 * (t / 2.0 - 0.2)
    outer[0, 0] = inner[0, 0] = 0.0
    rim = [mid[-1] + (n2[-1] * math.cos(a) + _unit(tang[-1]) * math.sin(a)) * (t / 2.0 - 0.2)
           for a in np.linspace(0, math.pi, 7)[1:-1]]
    profile = list(outer) + rim + list(inner[::-1])
    parts.append(lathe('fibreglass_white', profile, 48, smooth=40.0))
    # The walls, open at the front.
    nu, nv = 52, 20
    P = np.zeros((nu, nv, 3))
    for i in range(nu):
        th = -th_max + 2.0 * th_max * i / (nu - 1.0)
        for j in range(nv):
            ph = 1.1 + (phi_top(th) - 1.1) * j / (nv - 1.0)
            P[i, j] = _lounge_point(th, ph)
    parts += shell_patch('fibreglass_white', P, t)
    # The upholstered liner inside the walls.
    nu, nv = 48, 18
    Q = np.zeros((nu, nv, 3))
    for i in range(nu):
        th = -th_max + 0.12 + 2.0 * (th_max - 0.12) * i / (nu - 1.0)
        for j in range(nv):
            ph = 1.05 + (phi_top(th) - 0.16 - 1.05) * j / (nv - 1.0)
            Q[i, j] = _lounge_point(th, ph)
    N = _grid_normals(Q)
    if np.mean(np.einsum('ijk,ijk->ij', N, Q - np.array([0.0, 46.0, 0.0]))) < 0:
        N = -N
    tl = 8.0
    liner = Q - N * (t / 2.0 + tl / 2.0 - 0.6)
    parts += shell_patch('fabric_burnt_orange', liner, tl, rim_steps=6)
    # The seat cushion.
    parts.append(lathe('fabric_burnt_orange',
                       [(0, 32.0), (30.0, 32.0), (35.0, 34.0), (37.6, 38.0), (37.0, 41.5), (34.0, 43.8),
                        (26.0, 45.2), (14.0, 45.8), (0, 46.0)], 48, smooth=70.0, centre=(0, 0, 2.0)))
    # Chrome pedestal: a low dished foot, a column and a swivel plate.
    parts.append(lathe('rubber_black', [(0, 0), (29.5, 0), (29.5, 0.6), (0, 0.6)], 48))
    parts.append(lathe('chrome', [(0, 0.5), (30.0, 0.5), (30.6, 1.2), (30.0, 2.1), (16.0, 4.0), (7.0, 7.6),
                                  (4.6, 10.0), (4.2, 12.0), (0, 12.0)], 48, smooth=35.0))
    parts.append(cylinder('chrome', (0, 11.0, 0), 8.0, 4.0, 28))
    parts.append(lathe('steel_dark', [(0, 18.6), (13.0, 18.6), (14.0, 19.6), (13.0, 21.0), (0, 21.6)], 32))
    return parts


def club_chair():
    """A low, fat lounge armchair in tan velour: a rounded plinth, a puffy
    roll of arms and back all in one, plump seat and back cushions; no
    legs to be seen."""
    parts = [box('recess_dark', (-38.0, 0.0, -36.0), (38.0, 3.0, 36.0), 1.0),
             box('velour_tan', (-45.0, 1.8, -42.0), (45.0, 27.0, 43.0), 11.0, puff=1.6, rounds=5)]
    # The roll: along the left arm, round the back, along the right arm.
    path, sc, pts = [], [], []
    for z in np.linspace(40.0, -12.0, 9):
        pts.append((-34.0, z, 0.0))
    for a in np.linspace(180.0, 0.0, 21)[1:-1]:
        pts.append((34.0 * math.cos(math.radians(a)), -12.0 - 22.0 * math.sin(math.radians(a)), 1.0))
    for z in np.linspace(-12.0, 40.0, 9):
        pts.append((34.0, z, 0.0))
    for x, z, back in pts:
        backness = back if back else 0.0
        if back:
            backness = min(1.0, (abs(-12.0 - z)) / 22.0) ** 0.7
        hw = 11.5 + 0.8 * backness
        top = 61.0 + 14.0 * backness
        bottom = 18.0
        path.append((x, (top + bottom) / 2.0, z))
        sc.append((hw, (top - bottom) / 2.0))
    # Domed fronts on the arms.
    def dome(end, direction, hw, hh):
        out_p, out_s = [], []
        for a in np.linspace(0.0, math.pi / 2.0, 7)[1:]:
            out_p.append(end + direction * hw * 0.9 * math.sin(a))
            f = max(math.cos(a), 0.05)
            out_s.append((hw * f ** 0.7, hh * f ** 0.25))
        return out_p, out_s
    p0, s0 = dome(np.array(path[0]), np.array([0, 0, 1.0]), *sc[0])
    p1, s1 = dome(np.array(path[-1]), np.array([0, 0, 1.0]), *sc[-1])
    path = p0[::-1] + path + p1
    sc = s0[::-1] + sc + s1
    parts += sweep('velour_tan', path, squircle(1.0, 1.0, 3.0, 28), scale=sc, smooth_after=True, caps=True)
    # Seat and back cushions.
    parts.append(box('velour_tan', (-23.5, 24.0, -21.0), (23.5, 39.0, 42.0), 6.5, puff=2.6, rounds=5, inner=8))
    back = box('velour_tan', (-22.5, 36.0, -29.0), (22.5, 70.0, -13.0), 7.5, puff=3.0, rounds=5, inner=8)
    parts.append(xf(back, rot('x', -11.0), pivot=(0.0, 37.0, -21.0)))
    return parts


# --- desks and storage ------------------------------------------------------

def steel_desk():
    """Single-pedestal steel office desk, 152 x 76 cm, 74 high: pale
    celadon enamel, an off-white laminate top in a satin metal edge, three
    drawers in the pedestal, a centre drawer and a box drawer, recessed
    channel pulls, a modesty panel at the back. Its user sits on the +Z
    side."""
    g = 'enamel_celadon'
    parts = [
        box('aluminium_satin', (-76.0, 71.2, -38.0), (76.0, 74.0, 38.0), 0.7, rounds=3),
        box('laminate_offwhite', (-75.6, 73.5, -37.6), (75.6, 74.18, 37.6), 0.3, rounds=2),
        # Pedestal (user's right, +X), left end panel, box-drawer case.
        box(g, (35.5, 1.2, -37.0), (75.0, 71.4, 36.4), 0.8),
        box(g, (-75.0, 1.2, -37.0), (-72.4, 71.4, 37.0), 0.8),
        box(g, (-72.6, 54.6, -36.5), (-38.0, 71.4, 36.4), 0.6),
        box(g, (-38.4, 62.8, -36.5), (35.8, 71.4, -34.0), 0.4),
        # Modesty panel, set in from the back.
        box(g, (-72.6, 18.0, -35.6), (35.8, 71.0, -34.2), 0.5),
        # Shadow behind the drawer fronts so their gaps read dark.
        box('recess_dark', (36.2, 8.6, 36.0), (74.3, 70.6, 36.6), 0.2, rounds=1),
        box('recess_dark', (-72.0, 55.4, 36.0), (-38.6, 70.6, 36.6), 0.2, rounds=1),
        box('recess_dark', (-37.8, 63.6, 36.0), (35.4, 70.8, 36.6), 0.2, rounds=1),
        box('recess_dark', (36.0, 1.2, 35.0), (74.5, 8.2, 35.6), 0.2, rounds=1),
    ]
    z = 36.5
    parts += _drawer(g, 36.4, 74.1, 9.0, 34.8, z, card=True)
    parts += _drawer(g, 36.4, 74.1, 35.2, 52.4, z)
    parts += _drawer(g, 36.4, 74.1, 52.8, 70.2, z, lock=True)
    parts += _drawer(g, -71.8, -38.8, 55.8, 70.2, z)
    parts += _drawer(g, -37.6, 35.0, 64.0, 70.4, z, r=0.5)
    for x in (37.5, 73.0, -74.0, -73.4):
        for zz in (-35.0, 34.4):
            parts.append(cylinder('rubber_black', (x if x > 0 else -73.7, 0.0, zz), 1.3, 1.2, 12))
    return parts


def exec_desk():
    """Walnut executive (reception) desk, 170 x 80 cm, 74 high: a thick
    walnut top and slab ends, a front panel of burnt orange in fine
    diagonal raised strips framed in walnut (facing +Z, to visitors), a
    walnut pedestal of three drawers with chrome bar pulls on the user's
    side (-Z), on a recessed black plinth."""
    parts = [
        box('walnut', (-85.0, 70.0, -40.0), (85.0, 74.0, 40.0), 1.6, rounds=4),
        box('walnut_end', (-84.0, 0.0, -38.0), (-79.6, 70.4, 37.0), 1.2, rounds=3),
        box('walnut_end', (79.6, 0.0, -38.0), (84.0, 70.4, 37.0), 1.2, rounds=3),
        box('walnut', (-79.8, 4.0, 32.6), (79.8, 70.2, 35.0), 0.6),
        box('plastic_black', (-79.0, 0.0, 27.0), (79.0, 4.5, 32.0), 0.5),
        box('plastic_black', (-79.0, 0.0, -34.0), (-41.0, 4.5, 30.0), 0.5),
    ]
    # The striped panel: a dark backing and raised diagonal orange strips.
    x0, x1, y0, y1, zb = -76.0, 76.0, 8.0, 66.0, 35.0
    parts.append(box('lacquer_groove', (x0, y0, zb - 0.2), (x1, y1, zb + 0.35), 0.15, rounds=1))
    width, height = x1 - x0, y1 - y0
    rect = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
    pitch, strip = 3.0, 2.45
    k = -int(height / pitch) - 1
    while k * pitch < width + 1:
        poly = clip_poly(rect, 1.0, -1.0, k * pitch + strip)
        poly = clip_poly(poly, -1.0, 1.0, -k * pitch) if poly else []
        if len(poly) >= 3:
            parts.append(prism('lacquer_orange', poly, (x0, y0, zb + 0.3), (1, 0, 0), (0, 1, 0), 0.35))
        k += 1
    # Walnut frame round the panel.
    for lo, hi in (((x0 - 2.0, y0 - 2.4, zb - 0.4), (x1 + 2.0, y0 + 0.2, zb + 1.1)),
                   ((x0 - 2.0, y1 - 0.2, zb - 0.4), (x1 + 2.0, y1 + 2.4, zb + 1.1)),
                   ((x0 - 2.0, y0, zb - 0.4), (x0 + 0.2, y1, zb + 1.1)),
                   ((x1 - 0.2, y0, zb - 0.4), (x1 + 2.0, y1, zb + 1.1))):
        parts.append(box('walnut', lo, hi, 0.5, rounds=2))
    # The user's pedestal on -Z, at -X (the right hand of a user facing +Z).
    parts.append(box('walnut', (-79.8, 4.0, -36.0), (-40.0, 70.2, 32.8), 0.6))
    parts.append(box('recess_dark', (-79.4, 5.0, -37.2), (-40.4, 69.6, -36.4), 0.2, rounds=1))
    parts.append(box('walnut', (-40.0, 62.0, -36.0), (79.6, 70.2, -33.0), 0.5))
    rows = [(5.4, 27.0), (27.4, 47.0), (47.4, 69.4)]
    for (a, b) in rows:
        parts.append(box('walnut', (-79.2, a, -38.6), (-40.6, b, -36.6), 0.6))
        yc = b - 5.0 if b - a > 15 else (a + b) / 2.0
        for dx in (-66.0, -54.0):
            parts.append(cylinder('chrome', (dx, yc, -38.6), -1.6, 0.45, 10, axis=2))
        parts.append(tube('chrome', [(-67.5, yc, -40.2), (-52.5, yc, -40.2)], 0.55, 12))
        parts.append(sphere('chrome', (-67.5, yc, -40.2), 0.55, 6, 12))
        parts.append(sphere('chrome', (-52.5, yc, -40.2), 0.55, 6, 12))
    # A shallow centre drawer over the knee space.
    parts.append(box('walnut', (-39.6, 62.6, -38.4), (40.0, 69.6, -36.4), 0.5))
    parts.append(tube('chrome', [(-6.0, 66.1, -39.9), (6.0, 66.1, -39.9)], 0.5, 12, caps=True))
    for dx in (-5.0, 5.0):
        parts.append(cylinder('chrome', (dx, 66.1, -38.4), -1.5, 0.4, 10, axis=2))
    return parts


def lateral_files():
    """A bank of three lateral filing cabinets, 4 drawers each, about 100 cm
    high: drawer fronts in alternating orange, cream and celadon enamel
    with recessed channel pulls and label holders, a putty carcass, a
    walnut-look top and a recessed plinth. Drawers face +Z."""
    colours = ['enamel_orange', 'enamel_cream', 'enamel_celadon']
    sec, n_sec = 76.0, 3
    half = sec * n_sec / 2.0
    parts = [box('enamel_putty', (-half, 0.0, -23.0), (half, 97.8, 21.8), 0.8),
             box('walnut', (-half - 0.8, 97.4, -23.6), (half + 0.8, 100.0, 23.4), 1.0, rounds=3),
             box('recess_dark', (-half + 1.5, 0.0, 19.0), (half - 1.5, 7.0, 22.4), 0.3, rounds=2)]
    pitch = (96.6 - 7.6) / 4.0
    for s in range(n_sec):
        xa = -half + s * sec + 1.0
        xb = xa + sec - 2.0
        parts.append(box('recess_dark', (xa - 0.2, 7.4, 21.6), (xb + 0.2, 96.8, 22.2), 0.2, rounds=1))
        for row in range(4):
            y0 = 7.6 + row * pitch
            y1 = y0 + pitch - 0.5
            colour = colours[(row + s) % 3]
            parts += _drawer(colour, xa, xb, y0, y1, 22.0, card=True, lock=(row == 3))
    return parts


# --- partitions and workstation --------------------------------------------

#: The partitions' fabric colours: model-name suffix -> material.
FABRICS = {'': 'fabric_oatmeal', '_Brown': 'fabric_brown', '_Olive': 'fabric_olive',
           '_Rust': 'fabric_rust', '_Mustard': 'fabric_mustard'}


def _panel_parts(mapping, length, height=150.0, feet=(0.2, 0.8), fabric='fabric_oatmeal', glazed_from=None):
    """An office-landscape panel: *fabric* in a rounded satin aluminium
    trim all round, on small feet. *mapping(s, y)* gives a point and the
    panel's normal at distance *s* along it. With *glazed_from*, the fabric
    stops at that height under an aluminium rail, and clear glass fills
    the frame above."""
    trim_hw, trim_hh = 1.4, 3.1
    bottom = 3.0
    inset = 3.0                     # the fabric's rounded edge stays inside the trim
    top_fabric = height - inset if glazed_from is None else glazed_from - 0.6
    ns, ny = max(int(length / 6.0), 6), max(int((top_fabric - bottom) / 6.0), 4)
    P = np.zeros((ns, ny, 3))
    for i, s in enumerate(np.linspace(inset, length - inset, ns)):
        for j, y in enumerate(np.linspace(bottom + inset, top_fabric, ny)):
            P[i, j] = mapping(s, y)[0]
    parts = shell_patch(fabric, P, 5.2, rim_steps=3)
    loop = rounded_loop((length - 2 * trim_hw) / 2.0, (height - bottom - 2 * trim_hw) / 2.0, 3.0, 5)
    path, ups = [], []
    cs, cy = length / 2.0, (height + bottom) / 2.0
    for (a, b) in loop:
        p, n = mapping(cs + a, cy + b)
        path.append(p)
        ups.append(n)
    parts += sweep('aluminium_satin', path, rrect(trim_hw, trim_hh, 1.3, 3), up=ups, closed=True)
    if glazed_from is not None:
        ss = np.linspace(trim_hw * 0.5, length - trim_hw * 0.5, max(int(length / 6.0), 2))
        rail = [mapping(s, glazed_from + 1.2)[0] for s in ss]
        rail_up = [mapping(s, glazed_from)[1] for s in ss]
        parts += sweep('aluminium_satin', rail, rrect(1.2, trim_hh, 1.1, 3), up=rail_up, caps=True)
        G = np.zeros((len(ss), 2, 3))
        for i, s in enumerate(ss):
            for j, y in enumerate((glazed_from + 2.0, height - trim_hw)):
                G[i, j] = mapping(s, y)[0]
        parts += shell_patch('glass_clear', G, 0.6, rim_steps=2)
        # A glazing bead each side of the glass along the rail and the top.
        for y in (glazed_from + 2.6, height - trim_hw * 2.0 - 0.2):
            for side in (-1.0, 1.0):
                bead = [mapping(s, y)[0] + mapping(s, y)[1] * side * 0.75 for s in ss]
                bead_up = [mapping(s, y)[1] for s in ss]
                parts += sweep('aluminium_satin', bead, rrect(0.5, 0.45, 0.2, 2), up=bead_up, caps=True)
    for f in feet:
        p, n = mapping(length * f, 0.0)
        side = _unit(np.cross(n, (0.0, 1.0, 0.0)))
        foot = [box('aluminium_satin', (-2.0, 0.6, -15.0), (2.0, 3.4, 15.0), 1.2, rounds=3),
                box('rubber_black', (-1.8, 0.0, -14.0), (1.8, 0.8, 14.0), 0.3, rounds=2)]
        m = np.stack([side, (0.0, 1.0, 0.0), n], axis=1)
        parts += xfs(foot, m, offset=p)
    return parts


def _straight(s, y):
    return np.array([s - 60.0, y, 0.0]), np.array([0.0, 0.0, 1.0])


def _arc(r):
    def mapping(s, y):
        th = s / r
        n = np.array([math.cos(th), 0.0, math.sin(th)])
        return np.array([r * math.cos(th), y, r * math.sin(th)]), n
    return mapping


def partition_panel(fabric='fabric_oatmeal'):
    """A straight office-landscape partition, 120 wide, 150 high, 6 thick:
    fabric in a rounded satin aluminium edge trim, on two feet; it stands in
    the XY plane, centred."""
    return _panel_parts(_straight, 120.0, fabric=fabric)


def partition_corner(fabric='fabric_oatmeal'):
    """A quarter-round office-landscape partition, radius 60 cm to its
    middle, 150 high: its centre of curvature at the origin, its ends at
    (60, 0) and (0, 60) in x, z -- a straight panel joins either end."""
    return _panel_parts(_arc(60.0), 60.0 * math.pi / 2.0, feet=(0.25, 0.75), fabric=fabric)


def partition_curved():
    """A big quarter-circle partition in mustard, radius 120 cm to its
    middle, 150 high, its centre of curvature at the origin (ends at
    (120, 0) and (0, 120) in x, z); two make a half round a meeting table."""
    return _panel_parts(_arc(120.0), 120.0 * math.pi / 2.0, feet=(0.12, 0.5, 0.88), fabric='fabric_mustard')


def partition_glazed():
    """A glazed office-landscape partition, 120 x 150 like the plain one:
    taupe fabric up to 80 cm, an aluminium rail, clear glass above in the
    aluminium frame; in the XY plane, centred."""
    return _panel_parts(_straight, 120.0, glazed_from=80.0)


def workstation():
    """A white panel-system workstation, 160 cm: a white work surface with
    a bullnose edge, a pedestal of three drawers, a white end panel, and an
    overhead flipper-door storage bin with a task light under it, hung on
    satin standards at the back. Its back (-Z) goes against partitions;
    its user sits on the +Z side."""
    w = 'enamel_white'
    parts = [
        box('laminate_white', (-80.0, 69.4, -37.5), (80.0, 72.6, 37.5), 1.5, rounds=4),
        box(w, (38.0, 1.0, -35.0), (78.0, 69.6, 33.0), 0.8),
        box(w, (-79.0, 1.0, -35.0), (-76.0, 69.6, 35.0), 0.8),
        box('recess_dark', (38.6, 8.6, 32.6), (77.4, 69.0, 33.2), 0.2, rounds=1),
        box('recess_dark', (38.4, 1.0, 31.0), (77.6, 8.2, 31.6), 0.2, rounds=1),
    ]
    parts += _drawer(w, 38.8, 77.2, 9.0, 36.0, 33.0, card=True)
    parts += _drawer(w, 38.8, 77.2, 36.4, 52.4, 33.0)
    parts += _drawer(w, 38.8, 77.2, 52.8, 68.6, 33.0, lock=True)
    for x in (39.5, 76.5, -77.5):
        for zz in (-33.0, 31.5):
            parts.append(cylinder('rubber_black', (x, 0.0, zz), 1.0, 1.1, 10))
    # The overhead bin.
    yb0, yb1 = 112.0, 148.0
    parts += [box(w, (-80.0, yb0, -37.5), (80.0, yb1, -1.2), 1.2),
              box('recess_dark', (-79.0, yb0 + 0.8, -1.4), (79.0, yb1 - 0.8, -0.8), 0.2, rounds=1)]
    for x0, x1 in ((-79.0, -0.3), (0.3, 79.0)):
        parts.append(box(w, (x0, yb0 + 4.2, -1.0), (x1, yb1 - 0.8, 0.6), 0.8))
        parts.append(box(w, (x0, yb0 + 0.8, -1.0), (x1, yb0 + 1.6, 0.4), 0.35, rounds=2))
        parts.append(box('recess_dark', (x0 + 0.3, yb0 + 1.4, -1.2), (x1 - 0.3, yb0 + 4.4, -0.5), 0.2,
                         rounds=1))
        parts.append(box('aluminium_satin', (x0 + 0.6, yb0 + 3.6, -0.6), (x1 - 0.6, yb0 + 4.4, 0.5), 0.3,
                         rounds=2))
        xm = (x0 + x1) / 2.0
        parts.append(cylinder('chrome', (xm, yb0 + 8.0, 0.3), 0.6, 0.9, 16, axis=2))
    # Task light under the bin.
    parts += [box(w, (-62.0, yb0 - 2.8, -33.0), (62.0, yb0 + 0.2, -20.0), 0.8),
              box('paper_white', (-60.0, yb0 - 3.0, -32.0), (60.0, yb0 - 2.6, -21.0), 0.2, rounds=1)]
    # Satin standards it hangs on, at the back of each end.
    for x in (-80.0, 80.0):
        parts.append(box('aluminium_satin', (x - 1.2, 0.0, -38.6), (x + 1.2, 150.0, -36.6), 0.4, rounds=2))
        for y in np.arange(78.0, 146.0, 5.0):
            parts.append(box('recess_dark', (x - 0.35, y, -36.7), (x + 0.35, y + 2.6, -36.5), 0.1, rounds=1))
    return parts


# --- equipment --------------------------------------------------------------

def _keys(rows, origin, frame, pitch=1.9, size=1.65, height=1.0):
    """Key caps: *rows* is a list of (offset in pitches, [(width in pitches,
    material), ...]); laid in *frame* (3x3: x along a row, y up, z toward
    the typist) from *origin*."""
    parts = []
    origin = np.asarray(origin, dtype=np.float64)
    for r, (offset, keys) in enumerate(rows):
        x = offset * pitch
        z = r * pitch
        for width, material in keys:
            w = width * pitch - (pitch - size)
            cap = box(material, (x, 0.0, z), (x + w, height, z + size), 0.35, rounds=2)
            cap = deform(cap, lambda v: v - np.stack(
                [np.zeros(len(v)), 0.12 * (1 - (2 * (v[:, 2] - z) / size - 1) ** 2) * (v[:, 1] > height * 0.8),
                 np.zeros(len(v))], 1))
            parts.append(xf(cap, frame, offset=origin))
            x += width * pitch
    return parts


#: The terminal's screen, in centimetres: 4:3.
SCREEN_W, SCREEN_H = 33.6, 25.2


def terminal():
    """A 1970s computer terminal: a boxy beige CRT housing, tapering at the
    back, a flat GUI screen (material ``terminal_screen``) in a rounded bezel, controls under it, side
    vents, and a separate low keyboard with dark keys on a
    cable. Screen faces +Z."""
    b = 'plastic_beige'
    parts = [box(b, (-23.0, 3.0, -8.0), (23.0, 41.0, 15.0), 3.0, rounds=4)]
    # Tapered back holding the tube.
    path = [(0, 22.0, -7.0), (0, 22.0, -20.0), (0, 21.5, -33.0), (0, 21.5, -34.6), (0, 21.5, -35.6),
            (0, 21.5, -36.3), (0, 21.5, -36.7)]
    sc = [(21.0, 17.0), (18.0, 15.0), (14.0, 11.5), (13.2, 10.8), (11.0, 9.0), (8.0, 6.4), (4.0, 3.0)]
    parts += sweep(b, path, rrect(1.0, 1.0, 0.25, 3), up=(0, 1, 0), scale=sc, caps=True, smooth_after=True)
    parts.append(box('plastic_beige_dark', (-19.0, 0.0, -24.0), (19.0, 3.4, 11.0), 1.0))
    # Screen: a dark mask, a flat GUI screen set into it (the whole GUI
    # texture across it, 4:3, 33.6 by 25.2 cm), a rounded bezel ring.
    cx, cy, zf = 0.0, 24.0, 15.0
    parts.append(box('crt_mask', (-17.4, cy - 13.4, zf - 0.2), (17.4, cy + 13.4, zf + 0.35), 0.3, rounds=1))
    parts.append(textured_quad('terminal_screen', (cx - SCREEN_W / 2.0, cy - SCREEN_H / 2.0, zf + 0.5),
                               (SCREEN_W, 0.0, 0.0), (0.0, SCREEN_H, 0.0)))
    loop = rounded_loop(16.2, 12.2, 3.2, 5)
    path = [(cx + a, cy + b_, zf + 0.9) for a, b_ in loop]
    parts += sweep('plastic_beige', path, rrect(1.7, 1.1, 0.8, 3), up=(0, 0, 1), closed=True)
    parts.append(box('plastic_beige_dark', (-19.6, cy - 14.8, zf - 0.4), (19.6, cy + 14.8, zf + 0.2), 1.5,
                     rounds=2))
    # Controls under the screen.
    for k, x in enumerate((12.0, 15.5, 19.0)):
        parts.append(cylinder('plastic_charcoal', (x, 6.0, zf - 0.1), 1.4, 0.9 if k else 1.1, 18, axis=2))
    parts.append(box('plastic_charcoal', (-20.0, 5.0, zf - 0.1), (-16.0, 7.4, zf + 0.8), 0.4, rounds=2))
    parts.append(sphere('plastic_red', (-13.6, 6.2, zf + 0.1), 0.45, 6, 10))
    # Side vents.
    for sx in (-1.0, 1.0):
        for k in range(9):
            zz = -5.0 + k * 1.6
            parts.append(box('recess_dark', (sx * 23.0 - 0.15, 28.0, zz), (sx * 23.0 + 0.15, 37.0, zz + 0.7),
                             0.1, rounds=1))
    # The keyboard: a low wedge in front, dark keys on it.
    kb = box(b, (-25.0, 0.0, 24.0), (25.0, 4.6, 46.0), 1.8, rounds=4)
    kb = deform(kb, lambda v: v + np.stack([np.zeros(len(v)),
                                            -1.6 * np.clip((v[:, 2] - 24.0) / 22.0, 0, 1) * (v[:, 1] > 2.0),
                                            np.zeros(len(v))], 1))
    parts.append(kb)
    parts.append(box('plastic_beige_dark', (-23.0, 0.0, 26.0), (23.0, 1.0, 44.0), 0.4, rounds=2))
    frame = rot('x', math.degrees(math.atan2(1.6, 22.0)))
    dk, gk = 'key_dark', 'key_grey'
    rows = [(0.0, [(1.0, gk)] + [(1.0, dk)] * 12 + [(1.5, gk)]),
            (0.0, [(1.5, gk)] + [(1.0, dk)] * 11 + [(1.0, gk)]),
            (0.0, [(1.75, gk)] + [(1.0, dk)] * 11 + [(1.25, gk)]),
            (0.0, [(2.25, gk)] + [(1.0, dk)] * 10 + [(1.75, gk)]),
            (3.0, [(8.0, dk)])]
    parts += _keys(rows, (-22.6, 4.15, 26.8), frame)
    pad = [(0.0, [(1.0, gk)] * 4)] * 4 + [(0.0, [(2.0, gk), (1.0, gk), (1.0, gk)])]
    parts += _keys(pad, (14.2, 4.15, 26.8), frame)
    # The cable from the keyboard to the housing.
    parts += tube('plastic_charcoal', bezier((0.0, 1.5, 24.2), (0.0, 0.8, 20.0), (4.0, 0.6, 18.0),
                                             (6.0, 0.6, 11.0), 14), 0.4, 8)
    return [p for p in parts if len(p.f)]


# --- plants -----------------------------------------------------------------

def _planter(material, r_base, r_top, height, lip=1.4, soil=None, segments=48):
    profile = [(0, 0.0), (r_base - 1.0, 0.0), (r_base, 1.0), (r_top, height - lip), (r_top + 0.3, height - 0.3),
               (r_top - 0.4, height + 0.2), (r_top - 1.4, height - 0.5), (r_top - 1.6, height - 3.0),
               (0, height - 3.0)]
    parts = [lathe(material, profile, segments, smooth=40.0)]
    top = soil if soil is not None else height - 2.5
    rs = r_top - 1.5
    parts.append(lathe('soil', [(0, top - 2.0), (rs, top - 2.0), (rs, top - 0.2), (rs * 0.6, top + 0.4),
                                (0, top + 0.7)], segments, smooth=80.0))
    return parts


def ficus_planter():
    """A tall indoor ficus, about 2.2 m: three slender braided trunks out of
    a big round white planter, branching into drooping twigs dense with
    small glossy leaves in three greens."""
    rng = np.random.default_rng(1977)
    parts = _planter('fibreglass_white', 22.0, 27.0, 46.0)
    soil_y = 44.0
    branches = []      # (path, radius0, radius1)
    twigs = []         # paths that carry leaves
    for k in range(3):
        a0 = 2.0 * math.pi * k / 3.0
        top = 125.0 + 15.0 * k
        ys = np.linspace(soil_y - 2.0, top, 22)
        path = []
        for y in ys:
            f = (y - soil_y) / (top - soil_y)
            a = a0 + 2.2 * f
            r = 2.4 * (1.0 - 0.6 * f) + 1.5 * math.sin(f * 3.0 + k)
            path.append((r * math.cos(a), y, r * math.sin(a)))
        branches.append((np.array(path), 1.8, 0.9))
        # Main branches from the trunk's upper part.
        for b in range(5):
            start = np.array(path[int(11 + 2 * b) if b < 4 else -1])
            az = a0 + b * 1.37 + rng.uniform(-0.4, 0.4)
            lean = rng.uniform(0.3, 0.65) if b < 4 else 0.15
            length = rng.uniform(55.0, 80.0) if b < 4 else 70.0
            d = np.array([math.cos(az) * lean, 1.0, math.sin(az) * lean])
            d = _unit(d)
            p1 = start + d * length * 0.4
            p2 = start + d * length * 0.75 + np.array([math.cos(az), 0, math.sin(az)]) * 10.0
            p3 = start + d * length + np.array([math.cos(az) * 16.0, -12.0, math.sin(az) * 16.0])
            bp = bezier(start, p1, p2, p3, 12)
            branches.append((bp, 0.9, 0.3))
            for t in np.linspace(0.2, 0.95, 8):
                q = bp[int(t * (len(bp) - 1))]
                az2 = az + rng.uniform(-2.2, 2.2)
                out = np.array([math.cos(az2), rng.uniform(-0.1, 0.6), math.sin(az2)])
                tl = rng.uniform(14.0, 28.0)
                tw = bezier(q, q + out * tl * 0.4 + (0, 4.0, 0), q + out * tl * 0.8,
                            q + out * tl + (0, -tl * 0.45, 0), 7)
                branches.append((tw, 0.32, 0.12))
                twigs.append(tw)
            twigs.append(bp[5:])
    for path, r0, r1 in branches:
        radii = np.linspace(r0, r1, len(path))
        parts += tube('bark', path, radii, 7 if r0 > 0.5 else 5, caps=r0 > 1.0)
    bases, dirs, ups, lengths, widths, mats = [], [], [], [], [], []
    for tw in twigs:
        seg = np.diff(tw, axis=0)
        cum = np.concatenate([[0.0], np.cumsum(np.linalg.norm(seg, axis=1))])
        for s in np.arange(1.5, cum[-1], 1.08):
            i = min(np.searchsorted(cum, s) - 1, len(seg) - 1)
            f = (s - cum[i]) / max(cum[i + 1] - cum[i], 1e-9)
            p = tw[i] + seg[i] * f
            along = _unit(seg[i])
            for side in (-1.0, 1.0):
                spin = rng.uniform(0, 2 * math.pi)
                perp = _unit(np.cross(along, (math.cos(spin), 0.3, math.sin(spin))))
                d = _unit(along * 0.5 + perp * side + np.array([0.0, -0.55, 0.0]) + rng.normal(0, 0.25, 3))
                u = _unit(np.array([0.0, 1.0, 0.0]) + rng.normal(0, 0.4, 3))
                if abs(np.dot(u, d)) > 0.95:
                    u = _unit(u + perp)
                bases.append(p)
                dirs.append(d)
                ups.append(u)
                lengths.append(rng.uniform(5.0, 7.2))
                widths.append(rng.uniform(2.2, 3.0))
                mats.append(rng.choice(3, p=[0.45, 0.35, 0.2]))
    mats = np.array(mats)
    for k, name in enumerate(('leaf_dark', 'leaf_mid', 'leaf_light')):
        sel = np.nonzero(mats == k)[0]
        parts.append(_leaf_quads(name, [bases[i] for i in sel], [dirs[i] for i in sel], [ups[i] for i in sel],
                                 [lengths[i] for i in sel], [widths[i] for i in sel]))
    return parts


def _split_leaf(material, base, direction, up, length, width):
    """A broad split tropical leaf: lobes on each side of the midrib, cut
    by slits that open towards the edge, drooping and double-sided."""
    d = _unit(direction)
    side = _unit(np.cross(d, up))
    n = np.cross(side, d)
    parts = []
    lobes = 5
    na, nt = 4, 6
    for sgn in (-1.0, 1.0):
        for k in range(lobes):
            P = np.zeros((na, nt, 3))
            for i in range(na):
                a = i / (na - 1.0)
                for j in range(nt):
                    t = j / (nt - 1.0)
                    gap = 0.035 * max(0.0, (t - 0.3) / 0.7)
                    s0 = k / lobes + (gap if k > 0 else 0.0)
                    s1 = (k + 1) / lobes - (gap if k < lobes - 1 else 0.0)
                    s = s0 + (s1 - s0) * a + 0.16 * t * t
                    s = min(s, 1.0)
                    hw = 0.5 * width * max(math.sin(math.pi * min(s * 0.92 + 0.06, 1.0)), 0.02) ** 0.75
                    hw *= 1.0 - 0.25 * s
                    pos = (base + d * (s * length) + side * (sgn * t * hw)
                           - n * (0.28 * length * s * s + 0.12 * width * t * t))
                    P[i, j] = pos
            parts += surface(material, P, double=True, gap=0.05)
    rib = [base + d * (s * length) - n * (0.28 * length * s * s) + n * 0.15 for s in np.linspace(0, 0.97, 10)]
    parts += tube('stem_green', rib, np.linspace(0.35, 0.08, 10), 5, caps=False)
    return parts


def orange_planter():
    """A cylindrical burnt-orange planter with a leafy tropical plant: broad
    split leaves on long stalks arching out of the soil."""
    rng = np.random.default_rng(1974)
    parts = [lathe('lacquer_orange', [(0, 0.0), (21.0, 0.0), (22.0, 1.0), (22.0, 45.0), (21.6, 46.0),
                                      (20.8, 45.8), (20.4, 45.0), (20.4, 42.0), (0, 42.0)], 48, smooth=40.0),
             lathe('soil', [(0, 41.5), (20.5, 41.5), (20.5, 43.4), (12.0, 44.0), (0, 44.4)], 40, smooth=80.0)]
    count = 9
    for k in range(count):
        az = 2.0 * math.pi * (k + rng.uniform(-0.25, 0.25)) / count
        out = np.array([math.cos(az), 0.0, math.sin(az)])
        rise = rng.uniform(50.0, 95.0)
        reach = rng.uniform(18.0, 34.0)
        p0 = np.array([0.0, 44.0, 0.0]) + out * rng.uniform(1.0, 4.0)
        p3 = p0 + out * reach + np.array([0.0, rise, 0.0])
        stalk = bezier(p0, p0 + (0, rise * 0.55, 0), p3 - out * reach * 0.2 + (0, rise * 0.1, 0), p3, 12)
        parts += tube('stem_green', stalk, np.linspace(0.75, 0.45, 12), 6)
        d = _unit(out * 1.0 + np.array([0.0, rng.uniform(0.0, 0.45), 0.0]))
        length = rng.uniform(32.0, 44.0)
        parts += _split_leaf('leaf_dark' if k % 3 else 'leaf_mid', p3, d, np.array([0.0, 1.0, 0.0]), length,
                             length * 0.85)
    return parts


# --- fittings ---------------------------------------------------------------

def water_cooler():
    """A floor-standing bottled water cooler: a cream enamel cabinet about
    95 cm tall with a recessed tap panel, blue (cold) and red (hot) taps
    and a drip tray, under an inverted ribbed pale-blue 19-litre bottle.
    Taps face +Z."""
    c = 'enamel_cream'
    parts = [box(c, (-15.5, 2.0, -15.5), (15.5, 92.0, 15.5), 2.0, rounds=4),
             box('plastic_beige_dark', (-14.5, 0.0, -14.5), (14.5, 2.4, 14.5), 0.8),
             box(c, (-16.0, 91.0, -16.0), (16.0, 95.0, 16.0), 1.6, rounds=4),
             lathe('plastic_beige_dark', [(0, 94.8), (9.0, 94.8), (9.6, 95.6), (8.6, 96.4), (0, 96.4)], 32)]
    # Recessed tap panel: a grey panel in a dark seam, framed by a cream
    # hood and cheeks standing out round it so it reads as an alcove.
    parts += [box('recess_dark', (-11.5, 52.0, 15.2), (11.5, 76.0, 15.6), 0.6, rounds=2),
              box('enamel_grey', (-10.7, 52.8, 15.2), (10.7, 75.2, 15.85), 0.5, rounds=2),
              box(c, (-12.8, 75.6, 14.8), (12.8, 78.2, 18.6), 1.0, rounds=3),
              box(c, (-12.8, 50.0, 14.8), (-11.3, 77.0, 18.2), 0.6, rounds=3),
              box(c, (11.3, 50.0, 14.8), (12.8, 77.0, 18.2), 0.6, rounds=3)]
    for x, mat in ((-5.0, 'plastic_blue'), (5.0, 'plastic_red')):
        parts += [cylinder('chrome', (x, 68.0, 15.0), 2.6, 1.2, 16, axis=2),
                  box(mat, (x - 1.4, 66.6, 16.8), (x + 1.4, 70.6, 19.0), 0.9, rounds=3),
                  cylinder('chrome', (x, 64.2, 16.8), 2.6, 0.55, 12)]
    # Drip tray with a grille.
    parts.append(box('enamel_grey_dark', (-11.0, 53.0, 14.0), (11.0, 55.6, 22.0), 0.8, rounds=2))
    for k in range(9):
        x = -9.0 + k * 2.25
        parts.append(box('chrome', (x - 0.4, 55.4, 14.8), (x + 0.4, 55.9, 21.2), 0.2, rounds=1))
    # Louvres low on the front.
    for k in range(6):
        y = 10.0 + k * 2.2
        parts.append(box('recess_dark', (-9.0, y, 15.3), (9.0, y + 0.8, 15.6), 0.2, rounds=1))
    # The bottle, upside down: neck in the collar, ribbed body, domed base.
    prof = [(0, 95.4), (2.6, 95.4), (2.8, 97.5), (3.0, 100.0), (6.0, 103.0), (11.5, 108.0), (13.0, 112.0)]
    for k in range(6):
        y0 = 114.0 + k * 5.6
        prof += [(13.4, y0), (13.4, y0 + 3.6), (12.9, y0 + 4.2), (12.9, y0 + 5.0)]
    prof += [(13.4, 148.0), (13.2, 150.5), (11.5, 153.0), (7.0, 154.6), (0, 155.0)]
    parts.append(lathe('bottle_blue', prof, 40, smooth=40.0))
    return parts


def fire_extinguisher():
    """A red wall-mounted fire extinguisher about 60 cm tall: a domed
    cylinder with a black head, handle and lever, a pressure gauge, a black
    hose looping down its side, on a slim steel wall bracket. Its back is at
    z = 0, so it hangs on a wall facing +Z."""
    r = 7.8
    zc = 1.6 + 1.2 + r
    parts = [lathe('enamel_red', [(0, 1.0), (r - 1.5, 1.0), (r, 2.6), (r, 42.0), (r - 1.0, 46.5),
                                  (r - 3.0, 49.2), (3.0, 50.4), (0, 50.6)], 40, smooth=40.0, centre=(0, 0, zc)),
             lathe('plastic_black', [(0, 0.0), (r - 1.2, 0.0), (r + 0.1, 1.4), (r + 0.1, 3.4), (0, 3.4)], 40,
                   centre=(0, 0, zc)),
             lathe('chrome', [(0, 50.2), (2.4, 50.2), (2.4, 53.5), (0, 53.5)], 20, centre=(0, 0, zc))]
    # Head and handles.
    parts += [box('plastic_black', (-2.6, 53.2, zc - 2.6), (2.6, 57.6, zc + 2.6), 1.0, rounds=3),
              box('plastic_black', (-11.0, 56.6, zc - 1.6), (1.0, 58.2, zc + 1.6), 0.7, rounds=3),
              xf(box('plastic_black', (-11.0, 0.0, -1.4), (1.0, 1.4, 1.4), 0.6, rounds=3), rot('z', 9.0),
                 offset=(0.0, 59.6, zc)),
              cylinder('chrome', (0.0, 58.6, zc - 1.7), 3.4, 0.35, 10, axis=2),
              tube('chrome', [(-1.0, 57.6, zc + 1.8), (-1.0, 59.8, zc + 1.8)], 0.15, 6)]
    # Gauge on the front of the head.
    parts += [cylinder('chrome', (3.0, 55.2, zc + 1.2), 1.3, 2.2, 24, axis=2),
              cylinder('gauge_face', (3.0, 55.2, zc + 2.45), 0.12, 1.85, 24, axis=2),
              box('plastic_red', (2.9, 55.1, zc + 2.55), (4.2, 55.35, zc + 2.65), 0.05, rounds=1)]
    # Hose: out of the head, looping down the side to a nozzle in a clip.
    hose = np.vstack([bezier((2.4, 55.0, zc), (8.0, 56.0, zc), (r + 3.5, 50.0, zc + 1.0),
                             (r + 2.0, 40.0, zc + 2.0), 10),
                      bezier((r + 2.0, 40.0, zc + 2.0), (r + 1.2, 24.0, zc + 3.0), (r + 3.6, 10.0, zc + 2.0),
                             (r + 1.4, 12.0, zc + 4.6), 12)[1:]])
    parts += tube('rubber_black', hose, 0.9, 10)
    parts += [cylinder('plastic_black', (r + 1.4, 12.0, zc + 4.6), 6.0, 1.15, 14),
              box('steel_dark', (r - 0.4, 15.0, zc + 3.2), (r + 3.0, 16.4, zc + 6.0), 0.4, rounds=2)]
    # A paper instruction label.
    th = np.linspace(-0.5, 0.5, 10)
    ys = np.linspace(18.0, 36.0, 6)
    P = np.array([[(math.sin(a) * (r + 0.06), y, zc + math.cos(a) * (r + 0.06)) for y in ys] for a in th])
    parts += surface('label_card', P)
    # The wall bracket: a back strap and a band round the body.
    parts += [box('steel_dark', (-2.2, 14.0, 0.0), (2.2, 44.0, 1.6), 0.4, rounds=2),
              box('steel_dark', (-4.0, 39.0, 0.0), (4.0, 44.0, 1.6), 0.4, rounds=2)]
    band = arc_path((0.0, 0.0, zc), r + 0.35, -250.0, 70.0, 40, 'xz', 0.0)
    for y in (40.0, 42.6):
        bp = band + (0, y, 0)
        parts += sweep('steel_dark', bp, rrect(0.25, 1.0, 0.2, 2), up=(0, 1, 0), caps=True)
    parts.append(box('steel_dark', (-2.0, 8.0, 0.0), (2.0, 12.0, zc - r + 0.2), 0.4, rounds=2))
    return parts


#: The overhead projector's lens centre (cm, model space, before CM), its
#: head's centre, and how far the head tilts up: as the projection does.
LENS_LOCAL = np.array([0.0, 0.0, 8.5])
HEAD_CENTRE = np.array([0.0, 77.0, 0.0])
HEAD_TILT = ohp_slides.TILT


def overhead_projector():
    """An overhead projector: a light-grey enamel base box with a darker
    tray, side vents and a rocker switch; a glass stage with corner clips;
    a charcoal post at the back right with a focus knob, an arm over the
    stage and a grey head whose lens looks forward (+Z), tilted up HEAD_TILT
    degrees (the projection's own tilt, tools/ohp_slides.py). The lens
    centre is :func:`lens_centre`."""
    parts = [box('enamel_grey_dark', (-20.0, 0.0, -20.0), (20.0, 4.0, 20.0), 1.6, rounds=3)]
    body = box('enamel_grey', (-19.0, 3.0, -19.0), (19.0, 30.0, 19.0), 2.6, rounds=4)
    parts.append(deform(body, lambda v: v * np.stack([1.0 - 0.06 * (v[:, 1] - 3.0) / 27.0, np.ones(len(v)),
                                                       1.0 - 0.06 * (v[:, 1] - 3.0) / 27.0], 1)))
    # Vent slots on the left side.
    for k in range(15):
        z = -12.0 + k * 1.7
        parts.append(box('recess_dark', (-19.3, 8.0, z), (-18.4, 22.0, z + 0.8), 0.25, rounds=1))
    parts += [box('plastic_black', (12.0, 18.0, 18.4), (16.0, 21.0, 19.4), 0.4, rounds=2),
              xf(box('plastic_black', (-1.4, -0.8, 0.0), (1.4, 0.8, 0.9), 0.3, rounds=2), rot('x', 12.0),
                 offset=(14.0, 19.5, 19.2))]
    # The stage: glass inset in the top, with dark corner clips.
    parts += [box('recess_dark', (-15.0, 29.6, -15.0), (15.0, 30.2, 15.0), 0.5, rounds=2),
              box('ohp_stage', (-14.0, 29.8, -14.0), (14.0, 30.35, 14.0), 0.2, rounds=1)]
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            corner = [(sz * 14.0, sx * 14.0), (sz * 14.0, sx * 10.4), (sz * 10.4, sx * 14.0)]
            parts.append(prism('plastic_black', corner, (0.0, 30.3, 0.0), (0, 0, 1), (1, 0, 0), 0.4))
    # Post at the back right, a focus block, an arm over the stage.
    px, pz = 15.5, -15.5
    parts += [box('plastic_charcoal', (px - 1.6, 28.0, pz - 1.6), (px + 1.6, 75.0, pz + 1.6), 0.5, rounds=2),
              box('plastic_charcoal', (px - 2.6, 44.0, pz - 2.6), (px + 2.6, 52.0, pz + 2.6), 0.8, rounds=2),
              cylinder('plastic_black', (px + 2.4, 48.0, pz), 2.0, 2.0, 20, axis=0),
              cylinder('chrome', (px + 4.4, 48.0, pz), 0.3, 1.6, 20, axis=0)]
    arm = bezier((px, 74.0, pz), (px, 80.0, pz), (6.0, 80.5, -6.0), (0.0, 77.5, 0.0), 14)
    parts += sweep('plastic_charcoal', arm, rrect(1.4, 1.4, 0.5, 3), caps=True, up=transport_ups(arm))
    # The head: a grey box, tilted up HEAD_TILT degrees, lens forward.
    head_c = HEAD_CENTRE
    m = rot('x', -HEAD_TILT)
    head = [box('enamel_grey', (-6.0, -6.0, -6.0), (6.0, 6.0, 6.0), 1.6, rounds=3),
            box('enamel_grey_dark', (-6.2, -6.3, -4.0), (6.2, -4.8, 4.0), 0.5, rounds=2)]
    ring = lathe('plastic_black', [(0, 0.0), (4.2, 0.0), (4.4, 1.0), (4.0, 2.2), (3.2, 2.4), (0, 2.4)], 32)
    head.append(xf(ring, rot('x', 90.0), offset=(0.0, 0.0, 5.6)))
    lens = lathe('ohp_lens', [(0, 0.0), (3.2, 0.0), (3.2, 0.2), (2.0, 0.55), (0, 0.7)], 32, smooth=60.0)
    head.append(xf(lens, rot('x', 90.0), offset=(0.0, 0.0, 7.9)))
    parts += xfs(head, m, offset=head_c)
    return [p for p in parts if len(p.f)]




def lens_centre():
    """The overhead projector's lens centre in Fio units."""
    return (HEAD_CENTRE + rot('x', -HEAD_TILT) @ LENS_LOCAL) * CM


def projection_screen():
    """A tripod roller projection screen, 180 x 180 cm of matte white
    fabric: a black-capped roller case at the top, a thin bottom bar, on a
    slim aluminium tripod and mast. Faces +Z."""
    top = 205.0
    sw = 180.0
    bottom = top - 4.0 - sw
    parts = [
        # The fabric, a little proud of the mast.
        surface('screen_white', [[(-sw / 2.0, bottom, 3.0), (-sw / 2.0, top - 3.0, 3.0)],
                                 [(sw / 2.0, bottom, 3.0), (sw / 2.0, top - 3.0, 3.0)]], double=True, gap=0.3),
    ]
    parts += sweep('aluminium_satin', [(-sw / 2.0 - 1.0, bottom, 2.8), (sw / 2.0 + 1.0, bottom, 2.8)],
                   rrect(1.0, 0.5, 0.4, 2), up=(0, 0, 1), caps=True)
    # The roller case at the top, with black end caps.
    case_y = top - 0.4
    parts += tube('aluminium_satin', [(-sw / 2.0 - 2.0, case_y, 2.8), (sw / 2.0 + 2.0, case_y, 2.8)], 3.4, 24,
                  caps=False)
    for sx in (-1.0, 1.0):
        x = sx * (sw / 2.0 + 2.0)
        cap = lathe('plastic_black', [(0, 0.0), (3.6, 0.0), (3.8, 1.0), (3.6, 2.6), (2.4, 3.4), (0, 3.6)], 24,
                    smooth=50.0)
        parts.append(xf(cap, rot('z', -90.0 * sx), offset=(x - sx * 0.6, case_y, 2.8)))
    # The mast and its clamp; the screen's top hook.
    parts += [cylinder('aluminium_satin', (0.0, 0.0, 0.0), top + 6.0, 1.3, 16),
              cylinder('aluminium_satin', (0.0, 62.0, 0.0), 2.0, 1.7, 16),
              box('plastic_black', (-2.2, case_y - 1.0, -2.0), (2.2, case_y + 4.6, 1.4), 0.6, rounds=2),
              box('plastic_black', (-2.0, 64.0, -2.2), (2.0, 72.0, 2.2), 0.6, rounds=2),
              box('plastic_black', (-3.0, bottom - 1.5, -1.6), (3.0, bottom + 1.0, 3.6), 0.6, rounds=2)]
    # Tripod legs from a collar.
    collar = np.array([0.0, 66.0, 0.0])
    for k in range(3):
        a = math.radians(90.0 + 120.0 * k + 180.0)
        foot = np.array([48.0 * math.cos(a), 1.4, 48.0 * math.sin(a)])
        parts += tube('aluminium_satin', [collar, foot], 1.0, 10)
        parts.append(sphere('rubber_black', foot, 1.4, 6, 10))
        mid = collar + (foot - collar) * 0.55
        parts += tube('aluminium_satin', [mid, (0.0, 33.0, 0.0)], 0.5, 8)
    return parts


def rotary_phone():
    """An avocado-green rotary desk telephone: a sloped rounded body, a
    numbered finger-wheel on its front slope, a handset on the cradle and a
    coiled cord. Dial faces +Z."""
    a = 'plastic_avocado'
    body = box(a, (-11.0, 0.6, -11.0), (11.0, 10.5, 11.0), 3.6, rounds=5, inner=4)

    def slope(v):
        w = np.clip((v[:, 2] + 11.0) / 22.0, 0.0, 1.0)
        v = v.copy()
        v[:, 2] -= 0.42 * np.maximum(v[:, 1] - 1.5, 0.0) * w
        v[:, 0] *= 1.0 - 0.08 * np.clip(v[:, 1] / 10.5, 0, 1)
        return v
    parts = [deform(body, slope), box('plastic_black', (-10.0, 0.0, -10.0), (10.0, 0.9, 10.0), 0.4, rounds=2)]
    # The dial on the front slope.
    tilt = math.degrees(math.atan(0.42))
    centre = np.array([0.0, 6.0, 11.0 - 0.42 * 4.5 + 0.1])
    m = rot('x', -tilt)
    dial = [cylinder('label_card', (0.0, 0.0, 0.0), 0.35, 5.0, 40, axis=2),
            cylinder(a, (0.0, 0.0, 0.3), 0.5, 4.8, 40, axis=2),
            cylinder('label_card', (0.0, 0.0, 0.75), 0.15, 1.7, 24, axis=2),
            cylinder('chrome', (0.0, 0.0, 0.7), 0.1, 2.0, 24, axis=2)]
    for k in range(10):
        ang = math.radians(60.0 + 30.0 * k)
        dial.append(cylinder('label_card', (3.5 * math.cos(ang), 3.5 * math.sin(ang), 0.55), 0.3, 0.75, 14, axis=2))
    dial += tube('chrome', bezier((4.9, -1.6, 0.9), (5.4, -2.6, 1.6), (4.6, -3.4, 1.6), (3.9, -2.9, 0.9), 6),
                 0.2, 6)
    parts += xfs(dial, m, offset=centre)
    # Cradle horns and switch buttons.
    for sx in (-1.0, 1.0):
        parts.append(box(a, (sx * 8.4 - 1.8, 8.0, -5.5), (sx * 8.4 + 1.8, 12.6, 0.5), 1.4, rounds=3))
        parts.append(box('label_card', (sx * 4.0 - 0.8, 9.0, -3.5), (sx * 4.0 + 0.8, 10.9, -1.5), 0.3, rounds=2))
    # Handset across the cradle.
    hp = bezier((-9.5, 13.0, -2.5), (-4.0, 14.6, -2.5), (4.0, 14.6, -2.5), (9.5, 13.0, -2.5), 14)
    parts += sweep(a, hp, squircle(1.0, 1.0, 3.0, 16), up=(0, 0, 1), scale=[(1.4, 2.2)] * 14, caps=True)
    for sx in (-1.0, 1.0):
        cup = lathe(a, [(0, 0.0), (2.9, 0.0), (3.2, 0.8), (3.0, 2.6), (1.6, 4.0), (0, 4.2)], 28, smooth=50.0)
        parts.append(xf(cup, rot('z', sx * 18.0), offset=(sx * 9.6, 9.8, -2.5)))
    # Coiled cord from the handset's end to the side of the body.
    guide = bezier((-10.6, 10.6, -2.5), (-15.0, 6.0, -2.0), (-15.0, 0.4, -8.0), (-10.4, 2.2, -9.0), 60)
    pts, ups = [], transport_ups(guide)
    tan = _tangents(guide, False)
    seg = np.linalg.norm(np.diff(guide, axis=0), axis=1)
    cum = np.concatenate([[0.0], np.cumsum(seg)])
    turns = cum[-1] / 0.42
    for s in np.linspace(0.0, cum[-1], int(turns * 8)):
        i = min(np.searchsorted(cum, s), len(guide) - 1)
        side = np.cross(tan[i], ups[i])
        ang = 2.0 * math.pi * s / 0.42
        pts.append(guide[i] + (ups[i] * math.cos(ang) + side * math.sin(ang)) * 0.55)
    parts += tube(a, np.array(pts), 0.18, 5, caps=False)
    return parts


def typewriter():
    """A generic golfball-style electric typewriter, about 50 cm wide: a
    smooth off-white body with a beige sculpted top cover, a stepped
    keyboard of dark keys, a black platen with knobs, the type ball and
    ribbon at the print point, a sheet of paper in it. Keys face the
    typist at +Z."""
    body, cover = 'plastic_offwhite', 'plastic_beige'
    base = box(body, (-25.0, 0.8, -20.0), (25.0, 10.0, 21.0), 4.0, rounds=5, inner=3)

    def deck(v):
        v = v.copy()
        f = np.clip((v[:, 2] + 2.0) / 23.0, 0.0, 1.0)
        top = v[:, 1] > 4.0
        v[:, 1] = np.where(top, 4.0 + (v[:, 1] - 4.0) * (1.0 - 0.45 * f), v[:, 1])
        return v
    parts = [deform(base, deck),
             box('plastic_charcoal', (-23.0, 0.0, -18.0), (23.0, 1.2, 19.0), 0.5, rounds=2)]
    # The top cover over the mechanism, rising to the platen and curving
    # down to the keyboard.
    hood = box(cover, (-23.5, 6.0, -18.5), (23.5, 15.5, -1.0), 4.5, rounds=5, inner=3)

    def hood_shape(v):
        v = v.copy()
        f = np.clip((v[:, 2] + 18.5) / 17.5, 0.0, 1.0)
        top = v[:, 1] > 9.0
        v[:, 1] = np.where(top, 9.0 + (v[:, 1] - 9.0) * (1.0 - 0.35 * f * f), v[:, 1])
        return v
    parts.append(deform(hood, hood_shape))
    # Platen and knobs, a paper bail, a carriage-return-free carrier.
    pz, py = -12.0, 17.0
    parts += [cylinder('plastic_black', (-21.0, py, pz), 42.0, 2.4, 32, axis=0),
              cylinder('chrome', (-24.0, py, pz), 48.0, 0.45, 10, axis=0)]
    for sx in (-1.0, 1.0):
        knob = lathe('plastic_charcoal', [(0, 0.0), (2.2, 0.0), (2.5, 0.6), (2.5, 2.4), (2.0, 3.0), (0, 3.0)], 24)
        parts.append(xf(knob, rot('z', -90.0 * sx), offset=(sx * 24.0, py, pz)))
    parts += tube('chrome', [(-17.0, py + 1.2, pz + 2.9), (17.0, py + 1.2, pz + 2.9)], 0.22, 8)
    for sx in (-17.0, 17.0):
        parts += tube('chrome', [(sx, py + 1.2, pz + 2.9), (sx, py - 0.6, pz + 1.0)], 0.22, 6)
    # The type ball on its carrier, and the ribbon cartridge behind it.
    parts += [sphere('plastic_charcoal', (2.0, py - 1.2, pz + 4.6), 1.7, 10, 16),
              box('plastic_black', (-1.0, py - 4.4, pz + 2.6), (5.0, py - 2.2, pz + 7.0), 0.6, rounds=2),
              box('recess_dark', (-12.0, 13.2, pz + 2.4), (14.0, 14.8, pz + 8.6), 0.6, rounds=2)]
    # Paper round the platen and up, leaning back, and its rest.
    nu, nv = 10, 12
    P = np.zeros((nu, nv, 3))
    for i in range(nu):
        x = -10.8 + 21.6 * i / (nu - 1.0)
        for j in range(nv):
            t = j / (nv - 1.0)
            if t < 0.3:
                a = math.radians(-50.0 + 140.0 * t / 0.3)
                P[i, j] = (x, py + 2.5 * math.sin(a), pz + 2.5 * math.cos(a))
            else:
                f = (t - 0.3) / 0.7
                P[i, j] = (x, py + 2.5 + 24.0 * f, pz - 0.85 - 6.5 * f)
    parts += surface('paper_white', P, double=True, gap=0.04)
    parts.append(xf(box(cover, (-16.0, 0.0, -0.4), (16.0, 9.0, 0.4), 0.3, rounds=2), rot('x', -14.0),
                    offset=(0.0, py + 1.6, pz - 3.4)))
    # Keys on the sloped deck: four stepped rows and a long space bar.
    slope = math.degrees(math.atan2(6.0 * 0.45, 23.0))
    frame = rot('x', slope)
    dk, gk = 'key_dark', 'key_grey'
    rows = [(0.5, [(1.0, dk)] * 12),
            (0.0, [(1.5, gk)] + [(1.0, dk)] * 11),
            (0.25, [(1.5, gk)] + [(1.0, dk)] * 10 + [(1.25, gk)]),
            (0.0, [(2.0, gk)] + [(1.0, dk)] * 10 + [(1.5, gk)]),
            (3.5, [(7.0, dk)])]
    parts += _keys(rows, (-13.2, 9.1, 5.6), frame, pitch=2.0, size=1.6, height=0.9)
    # A dark recess round the keyboard, and the on/off rocker at the right.
    parts.append(xf(box('recess_dark', (-14.2, -0.6, -0.6), (14.2, 0.2, 10.6), 0.6, rounds=2), frame,
                    offset=(0.0, 9.1, 5.6)))
    parts.append(box('plastic_charcoal', (18.0, 7.0, 4.0), (21.0, 8.6, 6.4), 0.4, rounds=2))
    return parts


def tub_swivel_chair():
    """A tub swivel armchair in burnt orange fabric: back and arms one
    continuous rounded roll (about 80 cm tall at the back, lower at the
    arms), a puffy tub base and seat cushion, a short gas column and a
    chrome five-star base on castors. Faces +Z."""
    f = 'fabric_burnt_orange'
    parts = _five_star(31.0, 12.5, 9.2, 7.0, caster_seed=11)
    parts += [cylinder('steel_dark', (0, 12.0, 0), 9.0, 2.9, 24),
              cylinder('chrome', (0, 20.5, 0), 7.5, 2.2, 24),
              box('steel_dark', (-12.0, 27.0, -12.0), (12.0, 30.0, 12.0), 0.8, rounds=2),
              cylinder('chrome', (6.0, 28.0, 6.0), 12.0, 0.4, 8, axis=0),
              sphere('plastic_black', (18.4, 28.0, 6.0), 1.3, 8, 12)]
    # The tub base under the seat.
    parts.append(lathe(f, [(0, 29.0), (31.0, 29.0), (35.5, 30.6), (37.5, 34.5), (37.5, 40.0), (35.6, 44.0),
                           (31.0, 45.4), (0, 45.6)], 48, smooth=60.0, centre=(0, 0, -1.0)))
    # The roll of back and arms, round a horseshoe.
    path, sc = [], []
    for a in np.linspace(48.0, 312.0, 45):
        back = (1.0 - math.cos(math.radians(a))) / 2.0       # 1 at the back (a = 180)
        top = 60.0 + 20.0 * back ** 1.4
        bottom = 38.0
        t = math.radians(a)
        path.append((29.5 * math.sin(t), (top + bottom) / 2.0, -1.0 + 29.5 * math.cos(t)))
        sc.append((8.2, (top - bottom) / 2.0))

    def dome(end, direction, hw, hh):
        out_p, out_s = [], []
        for k in np.linspace(0.0, math.pi / 2.0, 7)[1:]:
            out_p.append(end + direction * hw * 0.9 * math.sin(k))
            q = max(math.cos(k), 0.05)
            out_s.append((hw * q ** 0.7, hh * q ** 0.25))
        return out_p, out_s
    t0, t1 = _unit(np.array(path[0]) - path[1]), _unit(np.array(path[-1]) - path[-2])
    p0, s0 = dome(np.array(path[0]), t0, *sc[0])
    p1, s1 = dome(np.array(path[-1]), t1, *sc[-1])
    parts += sweep(f, p0[::-1] + path + p1, squircle(1.0, 1.0, 3.0, 28), scale=s0[::-1] + sc + s1,
                   smooth_after=True, caps=True)
    # Seat cushion.
    parts.append(lathe(f, [(0, 43.0), (24.0, 43.0), (27.6, 45.0), (28.6, 48.5), (27.0, 51.2), (21.0, 52.6),
                           (0, 53.2)], 40, smooth=70.0, centre=(0, 0, 4.0)))
    return parts


def boat_table():
    """A boat-shaped conference table, 360 cm long (along Z), 130 wide at
    its middle tapering to 90 at its rounded ends, 72 high: a grey-taupe
    laminate top in a thick rounded walnut edge band, on two dark walnut
    pedestal bases set well in."""
    top_y = 72.0

    def half_width(z):
        return 45.0 + 20.0 * (1.0 - (z / 170.0) ** 2)
    pts = [(half_width(z), z) for z in np.linspace(-170.0, 170.0, 35)]
    end = [(45.0 * math.cos(t), 170.0 + 10.0 * math.sin(t)) for t in np.linspace(0.0, math.pi, 13)[1:-1]]
    outline = np.array(pts + end + [(-x, -z) for x, z in pts] + [(-x, -z) for x, z in end])
    # The edge band's middle line: the outline brought in by the band's half
    # width, along its normals.
    band_r = 3.2
    tan = np.roll(outline, -1, axis=0) - np.roll(outline, 1, axis=0)
    normal = _unit(np.stack([tan[:, 1], -tan[:, 0]], 1))
    normal *= np.sign(np.einsum('ij,ij->i', normal, outline))[:, None]
    middle = outline - normal * band_r
    path = [(x, top_y - 3.3, z) for x, z in middle]
    parts = sweep('walnut', path, rrect(band_r, 3.3, 2.6, 4), up=(0, 1, 0), closed=True)
    poly = [(z, x) for x, z in middle]
    parts.append(prism('laminate_taupe', poly, (0.0, top_y - 4.0, 0.0), (0, 0, 1), (1, 0, 0), 3.85))
    for zc in (-95.0, 95.0):
        parts += [box('walnut_dark', (-30.0, top_y - 6.5, zc - 22.0), (30.0, top_y - 3.8, zc + 22.0), 1.0),
                  box('walnut_dark', (-16.0, 4.0, zc - 11.0), (16.0, top_y - 6.0, zc + 11.0), 1.6, rounds=4),
                  box('walnut_dark', (-34.0, 0.4, zc - 20.0), (34.0, 5.0, zc + 20.0), 1.6, rounds=4),
                  box('rubber_black', (-32.0, 0.0, zc - 18.0), (32.0, 0.6, zc + 18.0), 0.2, rounds=1)]
    return parts


def wall_clock():
    """A plain round office wall clock, 30 cm across: a thin black rim, a
    white face (``clock_face``, mapped for a texture), black batons and
    hands at ten past ten, a red second hand. Its back is at z = 0, its
    centre 15 cm up; it faces +Z."""
    cy, r = 15.0, 15.0
    rim = lathe('plastic_black', [(0, 0.0), (r - 0.6, 0.0), (r, 0.6), (r, 4.0), (r - 0.4, 4.4), (r - 1.0, 4.2),
                                  (r - 1.1, 1.6), (0, 1.6)], 64, smooth=40.0)
    parts = [xf(rim, rot('x', 90.0), offset=(0.0, cy, 0.0))]
    face_z = 1.65
    parts.append(textured_disc('clock_face', (0.0, cy, face_z), r - 1.05, 2, 64))
    for k in range(12):
        a = math.radians(90.0 - 30.0 * k)
        length, width = (2.6, 0.7) if k % 3 == 0 else (1.6, 0.35)
        mark = box('plastic_black', (-width / 2.0, 0.0, 0.0), (width / 2.0, length, 0.12), 0.05, rounds=1)
        radius = r - 2.2 - length
        parts.append(xf(mark, rot('z', math.degrees(a) - 90.0),
                        offset=(radius * math.cos(a), cy + radius * math.sin(a), face_z)))
    # Hands at ten past ten (angles clockwise from twelve).
    for ang, length, width, z in ((305.0, 7.8, 0.75, 0.15), (60.0, 11.4, 0.55, 0.3)):
        hand = box('plastic_black', (-width / 2.0, -1.6, 0.0), (width / 2.0, length, 0.12), 0.05, rounds=1)
        parts.append(xf(hand, rot('z', -ang), offset=(0.0, cy, face_z + z)))
    sec = box('plastic_red', (-0.12, -3.0, 0.0), (0.12, 12.0, 0.08), 0.03, rounds=1)
    parts.append(xf(sec, rot('z', -200.0), offset=(0.0, cy, face_z + 0.5)))
    parts.append(cylinder('plastic_black', (0.0, cy, face_z), 0.8, 0.6, 16, axis=2))
    parts.append(textured_disc('glass_clear', (0.0, cy, 3.9), r - 1.0, 2, 48))
    return parts


def whiteboard():
    """A wall whiteboard, 180 x 120 cm of white (``board_white``, mapped for
    a texture) in a rounded walnut frame, with a walnut pen tray holding
    two markers and a felt eraser. Its back is at z = 0, the tray's foot
    on y 0; it faces +Z."""
    w, h, y0 = 180.0, 120.0, 4.0
    parts = [box('steel_dark', (-w / 2.0 + 1.0, y0 + 1.0, 0.0), (w / 2.0 - 1.0, y0 + h - 1.0, 1.4), 0.3, rounds=1),
             textured_quad('board_white', (-w / 2.0 + 2.0, y0 + 2.0, 1.45), (w - 4.0, 0, 0), (0, h - 4.0, 0),
                           steps=(4, 3))]
    loop = rounded_loop(w / 2.0 - 1.6, h / 2.0 - 1.6, 1.8, 4)
    path = [(a, y0 + h / 2.0 + b, 1.6) for a, b in loop]
    parts += sweep('walnut', path, rrect(2.0, 1.6, 0.9, 3), up=(0, 0, 1), closed=True)
    # The pen tray: a shelf with a raised lip, on two brackets.
    parts += [box('walnut', (-w / 2.0 + 10.0, y0 - 1.0, 0.0), (w / 2.0 - 10.0, y0 + 0.6, 8.0), 0.5, rounds=2),
              box('walnut', (-w / 2.0 + 10.0, y0 - 1.0, 7.0), (w / 2.0 - 10.0, y0 + 2.2, 8.2), 0.5, rounds=2),
              box('walnut', (-w / 2.0 + 10.0, 0.0, 0.0), (-w / 2.0 + 12.0, y0, 6.0), 0.4, rounds=2),
              box('walnut', (w / 2.0 - 12.0, 0.0, 0.0), (w / 2.0 - 10.0, y0, 6.0), 0.4, rounds=2)]
    for x, mat in ((20.0, 'plastic_red'), (33.0, 'plastic_black')):
        parts.append(cylinder('plastic_offwhite', (x, y0 + 1.6, 4.0), 11.0, 0.85, 14, axis=0))
        parts.append(cylinder(mat, (x + 11.0, y0 + 1.6, 4.0), 3.2, 0.9, 14, axis=0))
    parts += [box('walnut_end', (-40.0, y0 + 0.6, 1.5), (-28.0, y0 + 3.0, 6.0), 0.5, rounds=2),
              box('fabric_oatmeal', (-39.6, y0 + 0.55, 1.9), (-28.4, y0 + 1.2, 5.6), 0.3, rounds=1)]
    return parts


def walnut_cupboard_wall():
    """A floor-to-ceiling run of walnut cupboards, 240 wide and 240 high,
    60 deep: four tall flush doors in book-matched veneer
    (``walnut_veneer``, mapped so a grain texture mirrors door to door),
    thin shadow gaps between them, small recessed finger pulls and a
    recessed black plinth. Doors face +Z."""
    w, h, d = 240.0, 240.0, 60.0
    plinth = 9.0
    parts = [box('walnut_end', (-w / 2.0, plinth, -d / 2.0), (w / 2.0, h, d / 2.0 - 2.2), 0.4),
             box('plastic_black', (-w / 2.0 + 0.5, 0.0, -d / 2.0 + 2.0), (w / 2.0 - 0.5, plinth + 0.5, d / 2.0 - 7.0),
                 0.3),
             box('recess_dark', (-w / 2.0 + 0.6, plinth + 0.3, d / 2.0 - 2.4), (w / 2.0 - 0.6, h - 0.3,
                                                                              d / 2.0 - 2.0), 0.1, rounds=1)]
    gap = 0.4
    door_w = (w - 3.0 * gap) / 4.0
    z0, z1 = d / 2.0 - 2.2, d / 2.0
    for k in range(4):
        x0 = -w / 2.0 + k * (door_w + gap)
        x1 = x0 + door_w
        parts.append(box('walnut', (x0, plinth + 0.2, z0), (x1, h - 0.2, z1 - 0.05), 0.25, rounds=2))
        uv = ((0.0, 0.0), (1.0, 1.0)) if k % 2 == 0 else ((1.0, 0.0), (0.0, 1.0))
        parts.append(textured_quad('walnut_veneer', (x0 + 0.25, plinth + 0.45, z1), (door_w - 0.5, 0, 0),
                                   (0, h - plinth - 0.9, 0), uv, steps=(1, 4)))
        # A finger pull on each door's meeting edge, at hand height.
        edge = x1 - 2.6 if k % 2 == 0 else x0 + 0.6
        parts += [box('recess_dark', (edge, 98.0, z1 - 0.6), (edge + 2.0, 114.0, z1 + 0.02), 0.4, rounds=2),
                  box('brass', (edge + 0.15, 98.2, z1 - 0.1), (edge + 1.85, 98.8, z1 + 0.06), 0.15, rounds=1)]
    return parts


# --- light fittings ---------------------------------------------------------

def downlight(shell='enamel_white'):
    """A surface-mounted cylinder downlight, switched off: a 16 cm can
    hanging 18 cm from a ceiling canopy, open below, with a ribbed black
    baffle inside and an opal lamp up in it. The origin is the ceiling: the
    can hangs down -Y from y = 0."""
    r, depth, inner = 8.0, 18.0, 7.3
    parts = [lathe(shell, [(inner, -depth - 0.2), (r - 0.2, -depth), (r, -depth + 0.4), (r, -2.2),
                           (r + 0.3, -1.8), (r + 1.5, -1.2), (r + 1.5, -0.2), (r + 1.2, 0.0), (0, 0.0)],
                   48, smooth=40.0)]
    # The baffle: stepped black rings, each a little ledge catching light.
    profile = [(0, -5.5), (inner - 0.6, -5.5)]
    y = -5.5
    while y - 1.6 > -depth:
        profile += [(inner - 0.6, y - 1.0), (inner, y - 1.1), (inner, y - 1.6)]
        y -= 1.6
    profile += [(inner, -depth - 0.2)]
    parts.append(lathe('baffle_black', profile, 48, smooth=30.0))
    # The lamp: a holder and an opal reflector bulb, cold.
    parts.append(cylinder('steel_dark', (0.0, -7.6, 0.0), 2.2, 1.6, 20))
    parts.append(lathe('bulb_opal', [(0, -14.2), (2.6, -13.9), (4.4, -12.6), (4.9, -11.0), (3.6, -9.2),
                                     (1.7, -8.2), (1.5, -7.4), (0, -7.4)], 32, smooth=60.0))
    return parts


# --- things people leave about ---------------------------------------------------

def waste_bin():
    """A round metal waste-paper bin, 26 cm across and 33 high, in orange
    enamel with a rolled rim; inside, crumpled paper heaped over the top."""
    rng = np.random.default_rng(1979)
    r, h, t = 13.0, 33.0, 0.4
    parts = [lathe('enamel_orange', [(0, 0.0), (r - 1.2, 0.0), (r - 0.9, 0.4), (r, 2.0), (r + 0.4, h - 0.8),
                                     (r + 0.9, h - 0.4), (r + 0.6, h + 0.3), (r + 0.1, h), (r - t, h - 1.0),
                                     (r - t - 0.4, 2.0 + t), (0, 2.0 + t)], 48, smooth=40.0)]
    # Balls of paper: lumpy spheres, a few above the rim.
    for k in range(14):
        a = rng.uniform(0, 2 * math.pi)
        d = rng.uniform(0.0, r - 5.0)
        y = 6.0 + k * 2.2 + rng.uniform(-1, 1)
        rad = rng.uniform(3.2, 5.0)
        ball = sphere('paper_crumpled', (d * math.cos(a), y, d * math.sin(a)), rad, 6, 9)
        bumps = rng.normal(0.0, 0.16, len(ball.v))
        c = np.array([d * math.cos(a), y, d * math.sin(a)])
        ball.v = c + (ball.v - c) * (1.0 + bumps)[:, None]
        parts.append(ball)
    return parts


def coat_stand():
    """A chrome coat stand, 178 cm: a weighted black base, a pole, an
    umbrella ring, six hooks curling out at the top with ball ends; a brown
    felt hat left on one hook."""
    parts = [lathe('plastic_black', [(0, 0.0), (22.0, 0.0), (22.5, 0.8), (21.0, 2.6), (6.0, 5.0), (2.4, 6.0),
                                     (0, 6.0)], 48, smooth=40.0),
             cylinder('chrome', (0.0, 5.0, 0.0), 168.0, 1.6, 20),
             sphere('chrome', (0.0, 175.0, 0.0), 2.6, 8, 16)]
    ring = [(14.0 * math.cos(a), 52.0, 14.0 * math.sin(a)) for a in np.linspace(0, 2 * math.pi, 33)]
    parts += tube('chrome', ring, 0.6, 8, caps=False)
    for k in range(4):
        a = k * math.pi / 2.0
        parts += tube('chrome', [(0.0, 50.0, 0.0), (14.0 * math.cos(a), 52.0, 14.0 * math.sin(a))], 0.5, 8)
    for k in range(6):
        a = k * math.pi / 3.0 + 0.3
        out = np.array([math.cos(a), 0.0, math.sin(a)])
        y0 = 166.0 if k % 2 else 158.0
        p0 = np.array([0.0, y0, 0.0])
        hook = bezier(p0, p0 + out * 8.0 + (0, -1.0, 0), p0 + out * 15.0 + (0, 2.0, 0), p0 + out * 14.0 + (0, 8.0, 0), 12)
        parts += tube('chrome', hook, 0.75, 8)
        parts.append(sphere('chrome', hook[-1], 1.4, 6, 10))
    # The hat, on the first hook, tipped.
    hat = [lathe('felt_brown', [(0, 0.0), (17.0, 0.0), (17.5, 0.5), (16.8, 1.0), (10.5, 1.2), (10.0, 9.0),
                                (8.0, 12.0), (5.5, 11.0), (2.0, 12.4), (0, 12.2)], 40, smooth=35.0),
           lathe('hat_band', [(10.55, 1.2), (10.7, 1.3), (10.45, 4.2), (10.3, 4.1)], 40)]
    a = 0.3
    at = np.array([14.0 * math.cos(a), 168.0, 14.0 * math.sin(a)])
    parts += xfs(hat, rot('z', 14.0), offset=at - (0.0, 2.0, 0.0))
    return parts


def carafe_tray():
    """A meeting-table water set: a walnut tray 34 cm across with a glass
    carafe two-thirds full and four tumblers, two of them upside down."""
    parts = [lathe('walnut', [(0, 0.0), (16.5, 0.0), (17.0, 0.4), (17.0, 2.2), (16.4, 2.4), (15.8, 1.2),
                              (0, 1.2)], 64, smooth=40.0)]
    glass = [(0, 1.2), (5.5, 1.2), (6.6, 2.2), (7.0, 6.0), (6.4, 13.0), (3.6, 19.0), (2.7, 24.0), (3.2, 26.0),
             (2.9, 26.2), (2.4, 24.2), (3.2, 19.0), (6.0, 13.0), (6.6, 6.0), (6.2, 2.4), (5.2, 1.8), (0, 1.8)]
    parts.append(lathe('glass_clear', glass, 48, smooth=30.0, centre=(-5.0, 0.0, 0.0)))
    parts.append(lathe('water', [(0, 1.9), (6.1, 2.4), (6.5, 6.0), (6.0, 12.4), (0, 12.4)], 48,
                       smooth=40.0, centre=(-5.0, 0.0, 0.0)))
    tumbler = [(0, 0.0), (3.2, 0.0), (3.6, 0.6), (4.0, 10.0), (3.75, 10.0), (3.4, 1.2), (0, 1.2)]
    for k, (x, z, up) in enumerate(((8.0, 6.0, True), (8.5, -6.0, True), (-6.0, 10.5, False), (3.5, -12.0, False))):
        tm = lathe('glass_clear', tumbler, 32, smooth=30.0)
        if not up:
            tm = xf(tm, rot('x', 180.0), offset=(0.0, 10.0, 0.0))
        parts.append(xf(tm, offset=(x, 1.2, z)))
    return parts


#: Plants made here but packed with the other plants, in
#: ``assets/models_plants.fiopak`` (tools/make_70s_plants.py writes them).
PLANTERS = {
    'Ficus_Planter.obj': (ficus_planter, 'Tall indoor ficus tree, about 2.2 m, in a round white planter.'),
    'Orange_Planter.obj': (orange_planter, 'Burnt-orange cylindrical planter with a split-leaf tropical plant.'),
}


MODELS = {
    'Task_Chair_70s.obj': (task_chair, "Typist's swivel chair: orange seat pad, cream back shell, chrome base (faces +Z)."),
    'Shell_Lounge_Chair.obj': (shell_lounge_chair, 'Swivel bucket-shell lounge chair, cream shell, burnt-orange lining (faces +Z).'),
    'Club_Chair_70s.obj': (club_chair, 'Low fat rounded club armchair in tan velour (faces +Z).'),
    'Steel_Desk_70s.obj': (steel_desk, 'Celadon steel office desk 152x76 cm, laminate top, drawers to +Z.'),
    'Exec_Desk_70s.obj': (exec_desk, 'Walnut executive desk 170x80 cm, striped orange front to +Z, drawers to -Z.'),
    'Lateral_Files_70s.obj': (lateral_files, 'Three lateral filing cabinets, 4 drawers each, orange/cream/celadon, front +Z.'),
    'Partition_Panel_70s.obj': (partition_panel, 'Office-landscape partition 120x150 cm, taupe fabric, aluminium trim, in XY.'),
    'Partition_Corner_70s.obj': (partition_corner, 'Quarter-round taupe partition, radius 60 cm, centre of curvature at origin.'),
    'Partition_Curved_70s.obj': (partition_curved, 'Quarter-circle mustard partition, radius 120 cm, centre of curvature at origin.'),
    'Partition_Glazed_70s.obj': (partition_glazed, 'Partition 120x150 cm: taupe fabric to 80 cm, glass above, in XY.'),
    'Workstation_70s.obj': (workstation, 'White workstation 160 cm with pedestal and overhead bin; back (-Z) to partitions.'),
    'Terminal_70s.obj': (terminal, 'Beige 1970s computer terminal and keyboard, screen faces +Z; '
                                   'the screen is a GUI screen (material terminal_screen).'),
    'Water_Cooler_70s.obj': (water_cooler, 'Cream bottled water cooler with a pale-blue bottle, taps to +Z.'),
    'Fire_Extinguisher.obj': (fire_extinguisher, 'Red wall-mounted fire extinguisher, back at z=0, facing +Z.'),
    'Overhead_Projector_70s.obj': (overhead_projector, 'Grey overhead projector, lens faces +Z, head tilted up %g degrees.' % HEAD_TILT),
    'Projection_Screen_70s.obj': (projection_screen, 'Tripod roller projection screen 180x180 cm, faces +Z.'),
    'Tub_Swivel_Chair_70s.obj': (tub_swivel_chair, 'Burnt-orange tub swivel armchair on a chrome five-star base (faces +Z).'),
    'Boat_Table_70s.obj': (boat_table, 'Boat-shaped conference table 360x130 cm, walnut edge, length along Z.'),
    'Wall_Clock_70s.obj': (wall_clock, 'Round office wall clock, 30 cm, back at z=0, centre 15 cm up, faces +Z.'),
    'Whiteboard_70s.obj': (whiteboard, 'Whiteboard 180x120 cm in a walnut frame, back at z=0, faces +Z.'),
    'Walnut_Cupboard_Wall_70s.obj': (walnut_cupboard_wall, 'Wall of four walnut cupboard doors, 240x240 cm, doors face +Z.'),
    'Rotary_Phone_70s.obj': (rotary_phone, 'Avocado-green rotary desk telephone, dial faces +Z.'),
    'Downlight_70s.obj': (downlight, 'Surface-mounted white cylinder downlight, off; hangs -Y from the ceiling at y 0.'),
    'Downlight_70s_Orange.obj': ((lambda: downlight('lacquer_orange')),
                                 'Surface-mounted orange cylinder downlight, off; hangs -Y from the ceiling at y 0.'),
    'Waste_Bin_70s.obj': (waste_bin, 'Orange enamel waste-paper bin, 33 cm, crumpled paper heaped in it.'),
    'Coat_Stand_70s.obj': (coat_stand, 'Chrome coat stand, 178 cm, a felt hat on one hook.'),
    'Carafe_Tray_70s.obj': (carafe_tray, 'Walnut tray with a water carafe and four glass tumblers.'),
    'Typewriter_70s.obj': (typewriter, 'Golfball-style electric typewriter, off-white and beige, keys face +Z.'),
}


for _suffix, _fabric in FABRICS.items():
    if _suffix:
        _colour = _fabric.split('_', 1)[1]
        MODELS[f'Partition_Panel_70s{_suffix}.obj'] = (
            (lambda f=_fabric: partition_panel(f)),
            f'Office-landscape partition 120x150 cm, {_colour} fabric, aluminium trim, in XY.')
        MODELS[f'Partition_Corner_70s{_suffix}.obj'] = (
            (lambda f=_fabric: partition_corner(f)),
            f'Quarter-round {_colour} partition, radius 60 cm, centre of curvature at origin.')


# --- the whole floor (tools/make_office_1970s.py) ------------------------------
#
# The reception, the lifts, the windows, the general office and the long
# hall, the records, the library and the directors: furniture, fittings
# and the things on the desks. Same conventions as above (centimetres, Y
# up, standing on y 0, fronts to +Z); fittings that hang from the ceiling
# hang -Y from y 0, and those on a wall have their backs at z 0.

MATERIALS.update({
    'bronze_satin': ((0.42, 0.30, 0.17), (0.8, 0.7, 0.5), 220.0, 0.30, 1.0),
    'bronze_dark': ((0.24, 0.17, 0.10), (0.6, 0.5, 0.4), 160.0, 0.36, 1.0),
    'leather_brown': ((0.30, 0.16, 0.08), (0.5, 0.4, 0.3), 120.0, 0.42, 0.0),
    'vinyl_orange': ((0.80, 0.36, 0.10), (0.6, 0.6, 0.6), 220.0, 0.30, 0.0),
    'envelope_buff': ((0.86, 0.76, 0.56), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_pink': ((0.95, 0.82, 0.82), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_yellow': ((0.96, 0.90, 0.60), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_blue': ((0.78, 0.86, 0.94), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'diffuser_lit': ((0.98, 0.97, 0.94), (0.3, 0.3, 0.3), 60.0, 0.40, 0.0, ('d 1.0', 'Ke 2.4 2.3 2.1')),
    'diffuser_off': ((0.80, 0.81, 0.80), (0.5, 0.5, 0.5), 120.0, 0.30, 0.0),
    'bulb_lit': ((1.0, 0.96, 0.86), (0.3, 0.3, 0.3), 60.0, 0.40, 0.0, ('d 1.0', 'Ke 4.0 3.6 3.0')),
    'exit_face': ((0.95, 0.98, 0.95), (0.3, 0.3, 0.3), 60.0, 0.40, 0.0,
                  ('d 1.0', 'map_Kd exit_sign.png', 'Ke 1.6 1.6 1.6')),
    'glass_smoked': ((0.20, 0.15, 0.11), (1.0, 1.0, 1.0), 900.0, 0.04, 0.0, ('d 0.55',)),
    'enamel_black': ((0.04, 0.04, 0.045), (0.8, 0.8, 0.8), 400.0, 0.20, 0.0),
    'enamel_bluegrey': ((0.42, 0.48, 0.52), (0.5, 0.5, 0.5), 140.0, 0.34, 0.0),
    'enamel_greygreen': ((0.45, 0.50, 0.44), (0.5, 0.5, 0.5), 140.0, 0.34, 0.0),
    'steel_cabinet': ((0.24, 0.25, 0.26), (0.5, 0.5, 0.5), 140.0, 0.36, 0.3),
    'wood_desk_dark': ((0.17, 0.10, 0.06), (0.5, 0.5, 0.5), 160.0, 0.30, 0.0),
    'linoleum_green': ((0.24, 0.33, 0.27), (0.3, 0.3, 0.3), 60.0, 0.45, 0.0),
    'teak': ((0.45, 0.26, 0.13), (0.5, 0.5, 0.5), 150.0, 0.32, 0.0),
    'book_red': ((0.52, 0.10, 0.08), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'book_blue': ((0.10, 0.18, 0.38), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'book_green': ((0.14, 0.30, 0.18), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'book_brown': ((0.36, 0.22, 0.12), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'book_cream': ((0.82, 0.76, 0.62), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'book_black': ((0.06, 0.06, 0.06), (0.2, 0.2, 0.2), 30.0, 0.6, 0.0),
    'boxfile_marble': ((0.16, 0.20, 0.16), (0.2, 0.2, 0.2), 40.0, 0.55, 0.0),
    'boxfile_red': ((0.46, 0.12, 0.10), (0.2, 0.2, 0.2), 40.0, 0.55, 0.0),
    'cardboard': ((0.62, 0.48, 0.32), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'mac_beige': ((0.66, 0.56, 0.40), (0.05, 0.05, 0.05), 8.0, 0.85, 0.0),
    'scarf_red': ((0.55, 0.12, 0.10), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'photo_sky': ((0.55, 0.70, 0.84), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'photo_sea': ((0.18, 0.38, 0.52), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'photo_sand': ((0.86, 0.76, 0.56), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'photo_grass': ((0.32, 0.48, 0.22), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'photo_figure': ((0.62, 0.30, 0.20), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'photo_figure_b': ((0.20, 0.26, 0.50), (0.6, 0.6, 0.6), 300.0, 0.15, 0.0),
    'leatherette_black': ((0.07, 0.065, 0.06), (0.3, 0.3, 0.3), 40.0, 0.55, 0.0),
    'lamp_red': ((0.85, 0.12, 0.08), (0.5, 0.5, 0.5), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 1.2 0.15 0.1')),
    'lamp_amber': ((0.95, 0.62, 0.18), (0.5, 0.5, 0.5), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 1.4 0.8 0.2')),
})


def cb(material, lo, hi):
    """A plain box, flat faces, twelve triangles: for the many small
    pieces (slats, books, envelopes) where rounding would cost too much."""
    lo, hi = np.asarray(lo, dtype=np.float64), np.asarray(hi, dtype=np.float64)
    verts, norms, faces = [], [], []
    for axis in range(3):
        a, b = [i for i in range(3) if i != axis]
        for sign in (-1.0, 1.0):
            n = np.zeros(3)
            n[axis] = sign
            base = len(verts)
            for u, v in ((0, 0), (1, 0), (1, 1), (0, 1)):
                p = np.zeros(3)
                p[axis] = hi[axis] if sign > 0 else lo[axis]
                p[a] = hi[a] if u else lo[a]
                p[b] = hi[b] if v else lo[b]
                verts.append(p)
                norms.append(n)
            faces += [(base, base + 1, base + 2), (base, base + 2, base + 3)]
    return wind_by_normals(Mesh(material, verts, norms, faces))


def _bar_pull(material, x0, x1, y, z, depth=2.2, r=0.5):
    """A bar pull: a round bar on two posts, standing *depth* off z."""
    return ([tube(material, [(x0, y, z + depth), (x1, y, z + depth)], r, 10)[0]]
            + [cylinder(material, (x, y, z), depth, r * 0.8, 8, axis=2) for x in (x0 + 1.0, x1 - 1.0)])


def reception_desk():
    """The reception desk of the photograph: 220 cm across, 76 high, a
    thick walnut top over a front of burnt orange in raised strips that
    fan out from the lower left corner like a sunburst, framed in walnut;
    a walnut end slab, the receptionist's side (-Z) a walnut return with
    a drawer pedestal. Front to +Z."""
    w, h, d = 220.0, 76.0, 80.0
    x0, x1 = -w / 2.0, w / 2.0
    parts = [box('walnut', (x0 - 2.0, h - 4.5, -d / 2.0), (x1 + 2.0, h, d / 2.0 + 3.0), 1.6, rounds=4),
             box('walnut_end', (x1 - 5.0, 0.0, -d / 2.0), (x1, h - 4.4, d / 2.0), 1.0, rounds=3),
             box('walnut_end', (x0, 0.0, -d / 2.0), (x0 + 5.0, h - 4.4, d / 2.0), 1.0, rounds=3),
             box('plastic_black', (x0 + 5.0, 0.0, d / 2.0 - 8.0), (x1 - 5.0, 5.0, d / 2.0 - 2.0), 0.5),
             box('walnut', (-40.0, 4.0, -d / 2.0 + 2.0), (x1 - 5.0, h - 4.4, -d / 2.0 + 40.0), 0.6)]
    # The fan: raised orange strips radiating from the panel's lower left.
    px0, px1, py0, py1, zb = x0 + 8.0, x1 - 8.0, 8.0, h - 9.0, d / 2.0 - 2.0
    parts.append(box('lacquer_groove', (px0, py0, zb - 0.4), (px1, py1, zb + 0.3), 0.15, rounds=1))
    width, height = px1 - px0, py1 - py0
    rect = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
    n = 34
    for k in range(n):
        a0 = math.radians(90.0 * k / n + 0.35)
        a1 = math.radians(90.0 * (k + 1) / n - 0.35)
        # The wedge between two rays from the corner: clipped by two lines.
        poly = clip_poly(rect, -math.sin(a0), math.cos(a0), 0.0)
        poly = clip_poly(poly, math.sin(a1), -math.cos(a1), 0.0) if len(poly) >= 3 else []
        if len(poly) >= 3:
            parts.append(prism('lacquer_orange', poly, (px0, py0, zb + 0.2), (1, 0, 0), (0, 1, 0), 0.4))
    for lo, hi in (((px0 - 2.5, py0 - 3.0, zb - 0.5), (px1 + 2.5, py0, zb + 1.6)),
                   ((px0 - 2.5, py1, zb - 0.5), (px1 + 2.5, py1 + 3.0, zb + 1.6)),
                   ((px0 - 2.5, py0, zb - 0.5), (px0, py1, zb + 1.6)),
                   ((px1, py0, zb - 0.5), (px1 + 2.5, py1, zb + 1.6))):
        parts.append(box('walnut', lo, hi, 0.5, rounds=2))
    # Drawers on the receptionist's side, bronze bar pulls.
    for k, (a, b) in enumerate(((6.0, 28.0), (28.4, 50.0), (50.4, 70.0))):
        parts.append(box('walnut', (x1 - 48.0, a, -d / 2.0 - 1.6), (x1 - 6.0, b, -d / 2.0 + 0.4), 0.5, rounds=2))
        parts += _bar_pull('bronze_satin', x1 - 34.0, x1 - 20.0, b - 6.0, -d / 2.0 - 1.6, depth=-2.0)
    return parts


def cube_lounge_chair(fabric='velour_tan'):
    """The reception's lounge chair: a low, deep, rounded-cube armchair, its
    arms and back one thick upholstered rim, a plump seat cushion, no legs.
    Faces +Z."""
    parts = [box('recess_dark', (-36.0, 0.0, -34.0), (36.0, 3.0, 34.0), 1.0),
             box(fabric, (-41.0, 2.0, -39.0), (41.0, 34.0, 39.0), 9.0, puff=1.6, rounds=5),
             box(fabric, (-41.0, 30.0, -39.0), (41.0, 70.0, -21.0), 9.0, puff=2.0, rounds=5),
             box(fabric, (-41.0, 30.0, -30.0), (-25.0, 56.0, 39.0), 7.5, puff=1.8, rounds=5),
             box(fabric, (25.0, 30.0, -30.0), (41.0, 56.0, 39.0), 7.5, puff=1.8, rounds=5),
             box(fabric, (-26.0, 30.0, -22.0), (26.0, 44.0, 38.0), 6.0, puff=2.4, rounds=5, inner=8)]
    back = box(fabric, (-25.0, 40.0, -24.0), (25.0, 66.0, -12.0), 5.5, puff=2.4, rounds=5, inner=8)
    parts.append(xf(back, rot('x', -8.0), pivot=(0.0, 42.0, -18.0)))
    return parts


def filing_wall():
    """A module of the reception's walnut filing wall, 240 cm wide, 110
    high, 60 deep: four columns of four deep drawers in walnut veneer, each
    with a long bronze bar pull and a card holder, on a recessed black
    plinth, a walnut top. Drawers face +Z; modules stand side by side."""
    w, h, d = 240.0, 110.0, 60.0
    parts = [box('walnut_end', (-w / 2.0, 8.0, -d / 2.0), (w / 2.0, h - 3.0, d / 2.0 - 2.0), 0.4),
             box('plastic_black', (-w / 2.0 + 0.5, 0.0, -d / 2.0 + 2.0), (w / 2.0 - 0.5, 8.5, d / 2.0 - 7.0), 0.3),
             box('walnut', (-w / 2.0 - 0.5, h - 3.2, -d / 2.0), (w / 2.0 + 0.5, h, d / 2.0 + 0.6), 0.8, rounds=3),
             cb('recess_dark', (-w / 2.0 + 0.3, 8.2, d / 2.0 - 2.1), (w / 2.0 - 0.3, h - 3.2, d / 2.0 - 1.9))]
    cols, rows = 4, 4
    cw, rh = w / cols, (h - 11.2) / rows
    for c in range(cols):
        for r in range(rows):
            x0, x1 = -w / 2.0 + c * cw + 0.3, -w / 2.0 + (c + 1) * cw - 0.3
            y0, y1 = 8.2 + r * rh + 0.3, 8.2 + (r + 1) * rh - 0.3
            parts.append(box('walnut', (x0, y0, d / 2.0 - 2.0), (x1, y1, d / 2.0), 0.3, rounds=2))
            yc = y1 - 6.0
            parts += _bar_pull('bronze_satin', (x0 + x1) / 2.0 - 16.0, (x0 + x1) / 2.0 + 16.0, yc, d / 2.0)
            parts.append(cb('bronze_satin', ((x0 + x1) / 2.0 - 4.5, yc - 6.4, d / 2.0), ((x0 + x1) / 2.0 + 4.5,
                                                                                        yc - 3.4, d / 2.0 + 0.3)))
            parts.append(cb('label_card', ((x0 + x1) / 2.0 - 3.9, yc - 6.0, d / 2.0 + 0.25),
                            ((x0 + x1) / 2.0 + 3.9, yc - 3.8, d / 2.0 + 0.35)))
    return parts


def lift_doors():
    """A lift's doors in a bronze surround, set in a wall: two satin bronze
    leaves meeting in the middle (shut), a deep bronze frame round them, a
    lit floor indicator over the opening and a call-button plate to the
    right with an up and a down button. Its back is at z 0; it stands
    out from the wall along +Z; 200 cm wide, 260 high."""
    ow, oh = 110.0, 215.0
    parts = [cb('recess_dark', (-ow / 2.0, 0.0, -1.0), (ow / 2.0, oh, 0.5))]
    for sx in (-1.0, 1.0):
        x0, x1 = sorted((0.0 + sx * 0.4, sx * ow / 2.0))
        parts.append(box('bronze_satin', (x0, 0.5, 0.5), (x1, oh, 3.0), 0.4, rounds=2))
        # A brushed vertical reveal line down each leaf.
        parts.append(cb('bronze_dark', (x0 + 6.0, 6.0, 2.95), (x0 + 6.6, oh - 6.0, 3.1)))
    # The surround: jambs, head, a sill in the floor.
    parts += [box('bronze_dark', (-ow / 2.0 - 16.0, 0.0, 0.0), (-ow / 2.0, oh + 16.0, 12.0), 1.0, rounds=3),
              box('bronze_dark', (ow / 2.0, 0.0, 0.0), (ow / 2.0 + 16.0, oh + 16.0, 12.0), 1.0, rounds=3),
              box('bronze_dark', (-ow / 2.0 - 16.0, oh, 0.0), (ow / 2.0 + 16.0, oh + 16.0, 12.0), 1.0, rounds=3),
              cb('aluminium_satin', (-ow / 2.0, 0.0, 0.0), (ow / 2.0, 0.4, 14.0))]
    # The indicator: a bronze box with lamps for floors G..6, the 4 lit.
    parts.append(box('bronze_dark', (-30.0, oh + 22.0, 0.0), (30.0, oh + 38.0, 6.0), 1.0, rounds=3))
    parts.append(cb('recess_dark', (-27.0, oh + 25.0, 5.9), (27.0, oh + 35.0, 6.2)))
    for k in range(7):
        x = -22.0 + k * 7.33
        parts.append(cylinder('lamp_amber' if k == 4 else 'bulb_opal', (x, oh + 30.0, 6.0), 0.6, 2.2, 16, axis=2))
    # The call plate.
    parts += [box('bronze_satin', (ow / 2.0 + 26.0, 95.0, 0.0), (ow / 2.0 + 40.0, 125.0, 1.4), 0.5, rounds=2),
              cylinder('plastic_cream', (ow / 2.0 + 33.0, 115.0, 1.2), 1.0, 2.2, 20, axis=2),
              cylinder('lamp_red', (ow / 2.0 + 33.0, 105.0, 1.2), 1.0, 2.2, 20, axis=2)]
    return parts


#: A window bay: the blinds are this wide (the map's mullions are as far
#: apart), and drop this far from the head.
BLIND_W, BLIND_DROP = 118.0, 200.0


def venetian_blind(lowered=1.0, tilt=20.0, seed=0):
    """A metal venetian blind for one window bay, 118 cm wide: a head rail,
    2.5 cm slats in pale aluminium lowered *lowered* of the drop and
    turned *tilt* degrees (0 open flat, 80 shut), the raised slats stacked
    tight under the head, cord ladders, a bottom rail, the pull cords and
    the tilt wand. It hangs -Y from y 0 (the window head) with its back
    at z 0, in front along +Z."""
    rng = np.random.default_rng(seed)
    w, drop = BLIND_W, BLIND_DROP
    parts = [box('enamel_white', (-w / 2.0, -5.0, 0.0), (w / 2.0, 0.0, 5.0), 0.6, rounds=2)]
    pitch = 2.2
    count = int(drop / pitch)
    down = int(count * lowered)
    stack = count - down
    y = -5.5
    for k in range(stack):
        y -= 0.35
        parts.append(cb('aluminium_satin', (-w / 2.0 + 0.5, y - 0.12, 0.6), (w / 2.0 - 0.5, y, 4.4)))
    for k in range(down):
        y -= pitch
        # A slat 2.5 deep, turned about its long axis.
        slat = cb('aluminium_satin', (-w / 2.0 + 0.5, y - 0.06, 1.25), (w / 2.0 - 0.5, y + 0.06, 3.75))
        parts.append(xf(slat, rot('x', -tilt), pivot=(0.0, y, 2.5)))
    bottom = y - 1.2
    parts.append(box('enamel_white', (-w / 2.0 + 0.3, bottom - 1.2, 1.0), (w / 2.0 - 0.3, bottom, 4.0), 0.4, rounds=2))
    for x in (-w / 2.0 + 14.0, 0.0, w / 2.0 - 14.0):
        for z in (0.9, 4.1):
            parts.append(cb('fabric_oatmeal', (x - 0.1, bottom, z - 0.05), (x + 0.1, -5.0, z + 0.05)))
    # Pull cords on the right, the wand on the left.
    cord_end = min(bottom, -95.0) - rng.uniform(0, 10)
    for dx in (0.0, 0.6):
        parts.append(cb('fabric_oatmeal', (w / 2.0 - 6.0 + dx, cord_end, 5.0), (w / 2.0 - 5.8 + dx, -3.0, 5.2)))
    parts.append(cylinder('plastic_beige', (w / 2.0 - 5.6, cord_end - 4.0, 5.1), 4.0, 0.7, 10))
    parts.append(cylinder('plastic_cream', (-w / 2.0 + 6.0, -95.0, 5.5), 92.0, 0.45, 8))
    return parts


def exit_sign_box(hanging=False):
    """An illuminated box exit sign: a white enamel box, 38 x 19 cm, its
    face the green EXIT panel (``exit_sign.png``), lit from inside. On the
    wall its back is at z 0 and the face looks along +Z; hanging, it hangs
    -Y from y 0 on two chains with a face both ways."""
    w, h, d = 38.0, 19.0, 9.0
    if not hanging:
        parts = [box('enamel_white', (-w / 2.0, 0.0, 0.0), (w / 2.0, h, d), 1.0, rounds=3),
                 textured_quad('exit_face', (-w / 2.0 + 1.5, 1.5, d + 0.05), (w - 3.0, 0, 0), (0, h - 3.0, 0))]
        return parts
    y0 = -30.0 - h
    parts = [box('enamel_white', (-w / 2.0, y0, -d / 2.0), (w / 2.0, y0 + h, d / 2.0), 1.0, rounds=3),
             textured_quad('exit_face', (-w / 2.0 + 1.5, y0 + 1.5, d / 2.0 + 0.05), (w - 3.0, 0, 0), (0, h - 3.0, 0)),
             textured_quad('exit_face', (w / 2.0 - 1.5, y0 + 1.5, -d / 2.0 - 0.05), (-(w - 3.0), 0, 0),
                           (0, h - 3.0, 0))]
    for x in (-w / 2.0 + 5.0, w / 2.0 - 5.0):
        parts.append(cylinder('chrome', (x, y0 + h, 0.0), 30.0, 0.35, 8))
        parts.append(cylinder('enamel_white', (x, -1.0, 0.0), 1.0, 2.5, 16))
    return parts


def pigeonholes():
    """The mail room's pigeonholes: a teak unit 120 wide, 100 high, 35 deep,
    six by six open boxes, envelopes and folded papers in most, a label
    strip under each row."""
    rng = np.random.default_rng(31)
    w, h, d = 120.0, 100.0, 35.0
    t = 1.2
    parts = [cb('teak', (-w / 2.0, 0.0, -d / 2.0), (w / 2.0, h, -d / 2.0 + 0.8))]
    cols, rows = 6, 6
    cw, rh = (w - t) / cols, (h - t) / rows
    for c in range(cols + 1):
        x = -w / 2.0 + c * cw
        parts.append(cb('teak', (x, 0.0, -d / 2.0), (x + t, h, d / 2.0)))
    for r in range(rows + 1):
        y = r * rh
        parts.append(cb('teak', (-w / 2.0, y, -d / 2.0), (w / 2.0, y + t, d / 2.0)))
        if r < rows:
            parts.append(cb('label_card', (-w / 2.0 + 2.0, y + t - 1.6, d / 2.0), (w / 2.0 - 2.0, y + t, d / 2.0 + 0.1)))
    for c in range(cols):
        for r in range(rows):
            if rng.random() < 0.2:
                continue
            x0 = -w / 2.0 + c * cw + t + 0.4
            y0 = r * rh + t
            for k in range(int(rng.integers(1, 5))):
                mat = ('envelope_buff', 'paper_white', 'envelope_buff', 'paper_blue', 'paper_pink')[int(rng.integers(0, 5))]
                lean = rng.uniform(-0.5, 0.5)
                ew = rng.uniform(cw * 0.6, cw - 2.0)
                hh = rng.uniform(rh * 0.3, rh * 0.8) if rng.random() < 0.5 else rng.uniform(0.3, 1.2)
                ex = x0 + rng.uniform(0, cw - t - 0.8 - ew)
                if hh < 2.0:
                    parts.append(cb(mat, (ex, y0 + k * 0.4, -d / 2.0 + 2.0), (ex + ew, y0 + k * 0.4 + 0.3,
                                                                              d / 2.0 - rng.uniform(2, 10))))
                else:
                    z = d / 2.0 - rng.uniform(4, 16)
                    p = cb(mat, (ex, y0, z), (ex + ew, y0 + hh, z + 0.3))
                    parts.append(xf(p, rot('x', lean * 10.0), pivot=(ex, y0, z)))
    return xfs(parts, None, offset=(0.0, 0.4, 0.0))


def franking_machine():
    """A franking machine: a blue-grey enamel body 45 cm long with a feed
    deck, the meter's dials in a window on top, a lever, a stack of
    letters waiting on the deck. Front +Z."""
    g = 'enamel_bluegrey'
    parts = [box(g, (-22.0, 0.0, -13.0), (14.0, 22.0, 13.0), 2.0, rounds=3),
             box(g, (14.0, 0.0, -13.0), (24.0, 9.0, 13.0), 1.2, rounds=3),
             box('steel_dark', (-24.0, 8.0, -14.0), (24.0, 10.0, 14.0), 0.6, rounds=2),
             box('enamel_grey_dark', (-18.0, 22.0, -8.0), (8.0, 27.0, 8.0), 1.2, rounds=3),
             cb('glass_clear', (-15.0, 26.9, -5.0), (5.0, 27.2, 5.0))]
    for k in range(5):
        parts.append(cylinder('gauge_face', (-12.5 + k * 4.0, 26.0, 0.0), 1.0, 1.5, 14))
    parts += [cylinder('chrome', (-22.0, 15.0, 0.0), -6.0, 0.6, 10, axis=0),
              sphere('plastic_black', (-28.5, 15.0, 0.0), 1.8, 8, 12)]
    for k in range(6):
        parts.append(cb('envelope_buff' if k % 2 else 'paper_white', (16.0 + k * 0.1, 9.0 + k * 0.5, -11.0),
                        (23.0, 9.4 + k * 0.5, 11.0 - k * 0.3)))
    return parts


def guillotine():
    """A paper guillotine: a grey-green enamel board 45 x 38 cm with a
    rule and a back fence, the long blade arm raised on its pivot, a
    black handle."""
    parts = [box('enamel_greygreen', (-22.5, 0.0, -19.0), (22.5, 2.5, 19.0), 0.6, rounds=2),
             cb('paper_white', (-20.0, 2.5, -17.0), (20.0, 2.55, 17.0)),
             cb('aluminium_satin', (-22.5, 2.5, -19.0), (22.5, 5.0, -17.6)),
             cb('steel_dark', (21.6, 2.5, -19.0), (22.5, 5.0, 19.0))]
    for k in range(20):
        parts.append(cb('recess_dark', (-20.0 + k * 2.0, 2.55, -17.0), (-19.8 + k * 2.0, 2.6, -14.0)))
    arm = [box('steel_dark', (0.0, -1.2, -0.8), (48.0, 1.6, 0.8), 0.5, rounds=2),
           box('chrome', (2.0, -2.2, 0.7), (46.0, -0.6, 1.0), 0.2, rounds=1),
           cylinder('plastic_black', (44.0, 0.0, -0.6), 12.0, 1.6, 14, axis=0)]
    parts += xfs(arm, rot('z', 38.0), offset=(-21.5, 4.5, 18.0))
    parts.append(cylinder('chrome', (-21.5, 4.5, 16.5), 3.0, 2.0, 16, axis=2))
    return parts


def radio():
    """A transistor radio, 26 cm wide, in black leatherette with a chrome
    grille and a tuning dial, a telescopic aerial half up. Front +Z."""
    parts = [box('leatherette_black', (-13.0, 0.0, -4.0), (13.0, 16.0, 4.0), 1.6, rounds=4),
             box('chrome', (-12.0, 2.0, 3.6), (2.0, 14.0, 4.2), 0.8, rounds=2),
             box('gauge_face', (4.0, 8.0, 3.8), (12.0, 14.0, 4.3), 0.4, rounds=2),
             cylinder('chrome', (8.0, 4.5, 3.5), 1.4, 1.8, 18, axis=2),
             cylinder('chrome', (-10.0, 16.0, 0.0), 4.0, 0.6, 10)]
    for k in range(9):
        parts.append(cb('recess_dark', (-11.5, 3.0 + k * 1.25, 4.15), (1.5, 3.5 + k * 1.25, 4.3)))
    parts.append(xf(cylinder('chrome', (0.0, 0.0, 0.0), 34.0, 0.3, 6), rot('z', -24.0), offset=(-10.0, 19.5, 0.0)))
    handle = arc_path((0.0, 16.0, 0.0), 9.0, 0.0, 180.0, 12, plane='xy')
    parts += tube('leatherette_black', handle, 0.6, 8)
    return parts


def fluorescent_wrap(lit=True, length=122.0):
    """A surface-mounted fluorescent fitting, the general office's: a
    white enamel batten 122 cm long and a deep opal wrap-around diffuser
    under it, its end caps; *lit* glows. It hangs -Y from y 0."""
    lens = 'diffuser_lit' if lit else 'diffuser_off'
    L = length / 2.0
    parts = [box('enamel_white', (-L, -4.0, -9.0), (L, 0.0, 9.0), 0.6, rounds=2)]
    prof = [(-8.5, -4.0), (-8.8, -6.0), (-8.0, -9.0), (-5.0, -10.8), (0.0, -11.3), (5.0, -10.8), (8.0, -9.0),
            (8.8, -6.0), (8.5, -4.0)]
    P = np.array([[(x, y, z) for z, y in prof] for x in np.linspace(-L + 2.0, L - 2.0, 3)])
    parts += surface(lens, P, double=True)
    for x0, x1 in ((-L, -L + 2.2), (L - 2.2, L)):
        parts.append(box('enamel_white', (x0, -11.0, -8.8), (x1, -3.8, 8.8), 0.8, rounds=2))
    return parts


def troffer(lit=True):
    """A 2' x 4' (60 x 120 cm) surface-mounted troffer, the corridors' and
    rooms': a shallow white box, its prismatic lens a little recessed,
    lit or dead. It hangs -Y from y 0, long along Z."""
    lens = 'diffuser_lit' if lit else 'diffuser_off'
    parts = [box('enamel_white', (-30.0, -8.0, -60.0), (30.0, 0.0, 60.0), 0.8, rounds=2),
             cb(lens, (-27.0, -8.3, -57.0), (27.0, -7.4, 57.0))]
    if lit:
        return parts
    # Dead: the tubes dark shadows behind the lens.
    for x in (-9.0, 9.0):
        parts.append(cb('recess_dark', (x - 1.5, -8.35, -55.0), (x + 1.5, -8.32, 55.0)))
    return parts


#: The door openings the casing fits: 90 x 210 cm (50 x 116.7 units), in a
#: wall WALL_CM thick.
DOOR_W, DOOR_H, WALL_CM = 90.0, 210.0, 28.8


def door_casing():
    """The frame of an office door: a hardwood lining the depth of the
    wall, a stop bead, and moulded walnut architraves on both faces; a
    hardwood threshold. Its origin is the opening's middle at the floor,
    the wall's centre plane z 0, the opening along X."""
    w, h, t = DOOR_W, DOOR_H, WALL_CM
    parts = []
    a = 8.0                      # architrave width
    for side in (-1.0, 1.0):
        z0, z1 = sorted((side * t / 2.0, side * (t / 2.0 + 1.8)))
        parts += [box('walnut_dark', (-w / 2.0 - a, 0.0, z0), (-w / 2.0, h + a, z1), 0.5, rounds=2),
                  box('walnut_dark', (w / 2.0, 0.0, z0), (w / 2.0 + a, h + a, z1), 0.5, rounds=2),
                  box('walnut_dark', (-w / 2.0 - a, h, z0), (w / 2.0 + a, h + a, z1), 0.5, rounds=2)]
    parts += [cb('walnut', (-w / 2.0 - 0.2, 0.0, -t / 2.0), (-w / 2.0 + 1.8, h, t / 2.0)),
              cb('walnut', (w / 2.0 - 1.8, 0.0, -t / 2.0), (w / 2.0 + 0.2, h, t / 2.0)),
              cb('walnut', (-w / 2.0, h - 1.8, -t / 2.0), (w / 2.0, h + 0.2, t / 2.0)),
              cb('walnut_end', (-w / 2.0, 0.0, -t / 2.0), (w / 2.0, 1.0, t / 2.0)),
              cb('walnut_dark', (-w / 2.0 + 1.8, 0.0, -1.0), (-w / 2.0 + 3.0, h - 1.8, 1.0)),
              cb('walnut_dark', (w / 2.0 - 3.0, 0.0, -1.0), (w / 2.0 - 1.8, h - 1.8, 1.0)),
              cb('walnut_dark', (-w / 2.0 + 1.8, h - 3.0, -1.0), (w / 2.0 - 1.8, h - 1.8, 1.0))]
    # Hinges on the +X jamb.
    for y in (20.0, 100.0, 185.0):
        parts.append(cylinder('brass', (w / 2.0 - 2.0, y, 1.0), 10.0, 0.7, 10))
    return parts


def fire_door_pair():
    """A pair of fire doors across a corridor, held open: a painted steel
    frame for an opening 180 x 210 cm with a transom panel over it, and two
    cream leaves swung back flat to +Z, each with a tall wired-glass vision
    panel, a push plate and a kick plate, an overhead closer arm, and a
    magnetic hold-open on the wall behind. The frame's plane is z 0, the
    opening along X, the origin its middle at the floor."""
    w, h = 180.0, 210.0
    parts = [box('enamel_cream', (-w / 2.0 - 6.0, 0.0, -4.0), (-w / 2.0, h + 6.0, 4.0), 0.6, rounds=2),
             box('enamel_cream', (w / 2.0, 0.0, -4.0), (w / 2.0 + 6.0, h + 6.0, 4.0), 0.6, rounds=2),
             box('enamel_cream', (-w / 2.0 - 6.0, h, -4.0), (w / 2.0 + 6.0, h + 6.0, 4.0), 0.6, rounds=2),
             box('enamel_cream', (-w / 2.0 - 6.0, h + 6.0, -3.0), (w / 2.0 + 6.0, h + 60.0, 3.0), 0.4, rounds=2)]
    leaf_w = w / 2.0 - 1.0
    for sx in (-1.0, 1.0):
        hinge_x = sx * (w / 2.0 - 1.0)
        leaf = [box('enamel_cream', (0.0, 1.0, -2.2), (leaf_w, h - 1.0, 2.2), 0.5, rounds=2),
                cb('aluminium_satin', (2.0, 1.0, -2.3), (leaf_w - 2.0, 26.0, 2.3)),
                cb('aluminium_satin', (leaf_w - 14.0, 95.0, -2.35), (leaf_w - 4.0, 125.0, 2.35))]
        gx0, gx1, gy0, gy1 = leaf_w * 0.3, leaf_w * 0.7, 120.0, 185.0
        leaf += [cb('recess_dark', (gx0 - 1.2, gy0 - 1.2, -2.3), (gx1 + 1.2, gy1 + 1.2, 2.3)),
                 cb('glass_clear', (gx0, gy0, -0.3), (gx1, gy1, 0.3))]
        # The wire mesh in the glass: a square grid 2.5 cm.
        for gx in np.arange(gx0, gx1, 2.5):
            leaf.append(cb('steel_dark', (gx, gy0, -0.05), (gx + 0.1, gy1, 0.05)))
        for gy in np.arange(gy0, gy1, 2.5):
            leaf.append(cb('steel_dark', (gx0, gy, -0.05), (gx1, gy + 0.1, 0.05)))
        # The leaf swung open 90 degrees, along +Z from its hinge.
        m = rot('y', -90.0 * sx) @ np.diag([-sx, 1.0, 1.0])
        parts += xfs(leaf, m, offset=(hinge_x, 0.0, 4.0))
        parts += [box('steel_dark', (hinge_x - 2.0, h - 8.0, 3.0), (hinge_x + 2.0, h - 2.0, 30.0), 0.5, rounds=2),
                  box('steel_dark', (hinge_x - sx * 12.0 - 2.0, h - 10.0, 3.0), (hinge_x - sx * 12.0 + 2.0, h - 4.0,
                                                                               10.0), 0.5, rounds=2)]
        parts.append(cb('steel_dark', (hinge_x + sx * 2.5 - 1.5, 38.0, leaf_w + 2.0),
                        (hinge_x + sx * 2.5 + 1.5, 46.0, leaf_w + 6.0)))
    return parts


def rolling_stacks(seed=5):
    """One carriage of the records hall's mobile shelving: a double-sided
    run 300 cm long, 225 high, 90 deep, in putty enamel on a base that runs
    on floor rails, six shelves each side packed with box files, bundles
    and archive boxes, an end panel with a three-spoke wheel at +X and a
    card label holder. Length along X; shelves face +Z and -Z."""
    rng = np.random.default_rng(seed)
    L, H, D = 300.0, 225.0, 90.0
    e = 'enamel_putty'
    parts = [cb(e, (-L / 2.0, 0.0, -D / 2.0), (L / 2.0, 10.0, D / 2.0)),
             cb('recess_dark', (-L / 2.0 + 1.0, 10.0, -0.6), (L / 2.0 - 1.0, H - 2.0, 0.6)),
             cb(e, (-L / 2.0, H - 2.0, -D / 2.0), (L / 2.0, H, D / 2.0))]
    for x in np.linspace(-L / 2.0, L / 2.0, 4):
        parts.append(cb(e, (x - 1.0, 0.0, -D / 2.0), (x + 1.0, H, D / 2.0)))
    # End panel and handle at +X.
    parts += [box(e, (L / 2.0, 0.0, -D / 2.0 - 1.0), (L / 2.0 + 3.0, H + 1.0, D / 2.0 + 1.0), 0.8, rounds=2),
              cb('label_card', (L / 2.0 + 2.9, 150.0, -12.0), (L / 2.0 + 3.2, 165.0, 12.0)),
              cylinder('chrome', (L / 2.0 + 3.0, 110.0, 0.0), 8.0, 2.0, 16, axis=0),
              cylinder('plastic_black', (L / 2.0 + 10.0, 110.0, 0.0), 2.5, 3.0, 16, axis=0)]
    for k in range(3):
        a = math.radians(90.0 + 120.0 * k)
        tip = (L / 2.0 + 11.0, 110.0 + 20.0 * math.sin(a), 20.0 * math.cos(a))
        parts += tube('chrome', [(L / 2.0 + 11.0, 110.0, 0.0), tip], 0.9, 8)
        parts.append(sphere('plastic_black', tip, 2.0, 8, 10))
    parts += tube('chrome', ring_yz((L / 2.0 + 11.0, 110.0, 0.0), 20.0, 30), 0.7, 8, caps=False)
    shelf_ys = np.linspace(12.0, H - 38.0, 6)
    mats = ('boxfile_marble', 'boxfile_marble', 'boxfile_red', 'cardboard', 'book_black', 'cardboard',
            'boxfile_marble', 'envelope_buff')
    for y in shelf_ys:
        parts.append(cb(e, (-L / 2.0, y - 1.5, -D / 2.0), (L / 2.0, y, D / 2.0)))
        for side in (-1.0, 1.0):
            x = -L / 2.0 + 2.0
            while x < L / 2.0 - 8.0:
                if rng.random() < 0.06:
                    x += rng.uniform(6, 20)
                    continue
                mat = mats[int(rng.integers(0, len(mats)))]
                bw = 8.0 if mat.startswith('boxfile') else rng.uniform(10, 26)
                bh = rng.uniform(26, 33) if mat.startswith('boxfile') else rng.uniform(14, 30)
                bd = rng.uniform(26, 40)
                z0, z1 = sorted((side * 1.0, side * (1.0 + bd)))
                if x + bw > L / 2.0 - 2.0:
                    break
                parts.append(cb(mat, (x, y, z0), (x + bw - 0.4, y + bh, z1)))
                if mat.startswith('boxfile'):
                    zf = z1 if side > 0 else z0
                    parts.append(cb('label_card', (x + 1.5, y + bh * 0.6, zf - 0.05), (x + bw - 1.9, y + bh * 0.8,
                                                                                    zf + 0.05)))
                x += bw
    return parts


def bookcase(seed=3):
    """A teak bookcase 90 wide, 180 high, 32 deep: five shelves of books in
    the bindings of the time, leaning, a few laid flat, a gap here and
    there. Front +Z."""
    rng = np.random.default_rng(seed)
    w, h, d = 90.0, 180.0, 32.0
    parts = [cb('teak', (-w / 2.0, 0.0, -d / 2.0), (-w / 2.0 + 2.0, h, d / 2.0)),
             cb('teak', (w / 2.0 - 2.0, 0.0, -d / 2.0), (w / 2.0, h, d / 2.0)),
             cb('teak', (-w / 2.0, 0.0, -d / 2.0), (w / 2.0, h, -d / 2.0 + 1.0)),
             cb('teak', (-w / 2.0, h - 2.0, -d / 2.0), (w / 2.0, h, d / 2.0)),
             cb('recess_dark', (-w / 2.0 + 2.0, 0.0, d / 2.0 - 3.0), (w / 2.0 - 2.0, 8.0, d / 2.0 - 2.0))]
    books = ('book_red', 'book_blue', 'book_green', 'book_brown', 'book_cream', 'book_black', 'book_brown')
    for y in np.linspace(8.0, h - 36.0, 5):
        parts.append(cb('teak', (-w / 2.0, y - 2.0, -d / 2.0), (w / 2.0, y, d / 2.0)))
        x = -w / 2.0 + 2.5
        while x < w / 2.0 - 6.0:
            if rng.random() < 0.07:
                # A few laid flat.
                for k in range(int(rng.integers(2, 5))):
                    t = rng.uniform(2.0, 3.5)
                    parts.append(cb(books[int(rng.integers(0, 7))], (x, y + k * t, -d / 2.0 + 3.0),
                                    (min(x + 22.0, w / 2.0 - 2.5), y + (k + 1) * t - 0.1, d / 2.0 - 4.0)))
                x += 24.0
                continue
            t = rng.uniform(2.0, 5.0)
            bh = rng.uniform(18.0, 28.0)
            bd = rng.uniform(15.0, 24.0)
            if x + t > w / 2.0 - 2.5:
                break
            parts.append(cb(books[int(rng.integers(0, 7))], (x, y, d / 2.0 - 3.0 - bd), (x + t - 0.15, y + bh,
                                                                                     d / 2.0 - 3.0)))
            x += t
    return parts


def side_chair(seat='vinyl_orange'):
    """A side chair: a bent chrome tube frame, a moulded seat and back in
    orange vinyl (or brown leather). Faces +Z."""
    parts = []
    for sx in (-1.0, 1.0):
        x = sx * 21.0
        path = [(x, 0.6, 22.0), (x, 0.6, -20.0), (x, 3.0, -22.0), (x, 42.0, -22.0), (x, 80.0, -26.0)]
        parts += tube('chrome', bezier(path[0], path[0], path[1], path[1], 2), 1.1, 10)
        parts += tube('chrome', bezier(path[1], (x, 0.6, -24.0), (x, 1.0, -22.0), path[2], 6), 1.1, 10)
        parts += tube('chrome', [path[2], path[3], path[4]], 1.1, 10)
        parts += tube('chrome', [(x, 0.6, 22.0), (x, 0.6, 19.0), (x, 42.0, 18.0)], 1.1, 10)
        parts.append(sphere('rubber_black', (x, 0.6, 22.0), 1.2, 6, 8))
    parts += tube('chrome', [(-21.0, 40.0, -20.0), (21.0, 40.0, -20.0)], 0.9, 8)
    parts += tube('chrome', [(-21.0, 40.0, 16.0), (21.0, 40.0, 16.0)], 0.9, 8)
    parts.append(box(seat, (-22.0, 41.0, -20.0), (22.0, 46.0, 21.0), 2.5, puff=0.8, rounds=4))
    back = box(seat, (-21.0, 56.0, -27.5), (21.0, 79.0, -23.5), 2.0, puff=0.5, rounds=4)
    parts.append(xf(back, rot('x', -6.0), pivot=(0.0, 56.0, -25.0)))
    return xfs(parts, None, offset=(0.0, 0.6, 0.0))


def bench():
    """A corridor bench, 150 cm: teak slats on a black steel frame."""
    parts = []
    for x in (-62.0, 62.0):
        parts += [cb('steel_dark', (x - 2.0, 0.0, -18.0), (x + 2.0, 42.0, -15.0)),
                  cb('steel_dark', (x - 2.0, 0.0, 15.0), (x + 2.0, 42.0, 18.0)),
                  cb('steel_dark', (x - 2.0, 38.0, -18.0), (x + 2.0, 41.0, 18.0)),
                  cb('rubber_black', (x - 2.0, 0.0, -18.0), (x + 2.0, 0.8, 18.0))]
    parts.append(cb('steel_dark', (-62.0, 36.0, -1.5), (62.0, 39.0, 1.5)))
    for k in range(5):
        z = -19.0 + k * 7.8
        parts.append(box('teak', (-75.0, 41.0, z), (75.0, 44.0, z + 6.6), 0.8, rounds=2))
    return parts


def bird_sculpture():
    """The reception's bronze: a stylised long-legged bird, a crane or a
    roadrunner, in dark patinated bronze on a walnut block. 70 cm."""
    parts = [box('walnut', (-14.0, 0.0, -10.0), (14.0, 8.0, 10.0), 0.8, rounds=3)]
    body = lathe('bronze_dark', [(0, -14.0), (3.0, -12.0), (6.0, -6.0), (7.0, 0.0), (5.5, 7.0), (2.5, 13.0), (0, 16.0)],
                 24, smooth=60.0)
    body = xf(body, rot('z', -70.0) @ np.diag([1.0, 1.0, 0.75]), offset=(0.0, 42.0, 0.0))
    parts.append(body)
    parts += tube('bronze_dark', bezier((10.0, 44.0, 0.0), (17.0, 52.0, 0.0), (18.0, 62.0, 0.0), (22.0, 66.0, 0.0), 10),
                  np.linspace(2.4, 1.4, 10), 10)
    parts += tube('bronze_dark', [(22.0, 66.0, 0.0), (34.0, 64.0, 0.0)], np.array([1.4, 0.2]), 8)
    parts += tube('bronze_dark', bezier((-12.0, 40.0, 0.0), (-20.0, 42.0, 0.0), (-26.0, 48.0, 0.0), (-30.0, 50.0, 0.0), 8),
                  np.linspace(2.0, 0.5, 8), 8)
    for sz in (-2.5, 2.5):
        parts += tube('bronze_dark', [(0.0, 36.0, sz), (-2.0, 22.0, sz * 1.6), (1.0, 8.0, sz * 2.0)], 0.8, 8)
    return parts


def photo_frame(variant=0):
    """A snapshot in a stand-up frame on a desk, 13 x 18 cm: a holiday
    view in flat colour -- sky, sea, a beach -- and two small figures far
    off, too small for faces. Its front looks +Z, leaning back."""
    w, h = 13.0, 18.0
    parts = [box('chrome' if variant % 2 else 'teak', (-w / 2.0, 0.0, -0.8), (w / 2.0, h, 0.4), 0.3, rounds=2)]
    bands = ((('photo_sky', 0.55, 1.0), ('photo_sea', 0.35, 0.55), ('photo_sand', 0.0, 0.35)),
             (('photo_sky', 0.6, 1.0), ('photo_grass', 0.0, 0.6)))[variant % 2]
    for mat, a, b in bands:
        parts.append(cb(mat, (-w / 2.0 + 1.2, 1.2 + (h - 2.4) * a, 0.4), (w / 2.0 - 1.2, 1.2 + (h - 2.4) * b, 0.5)))
    for k, (x, mat) in enumerate(((-1.5, 'photo_figure'), (1.0, 'photo_figure_b'))):
        hh = 4.0 - k * 0.8
        parts.append(cb(mat, (x - 0.5, 3.0, 0.5), (x + 0.5, 3.0 + hh, 0.55)))
        parts.append(cylinder(mat, (x, 3.0 + hh + 0.6, 0.5), 0.06, 0.6, 10, axis=2))
    parts.append(cb('glass_clear', (-w / 2.0 + 0.8, 0.8, 0.55), (w / 2.0 - 0.8, h - 0.8, 0.6)))
    parts = xfs(parts, rot('x', -12.0))
    parts.append(xf(cb('teak' if variant % 2 == 0 else 'steel_dark', (-1.0, 0.0, -7.0), (1.0, 12.0, -6.4)),
                    rot('x', 20.0), pivot=(0.0, 0.0, -6.7)))
    return xfs(parts, None, offset=(0.0, 0.2, 0.0))


def in_tray():
    """A two-tier chrome wire letter tray, IN over OUT, papers in both,
    some hanging over the front."""
    rng = np.random.default_rng(12)
    parts = []
    w, d = 26.0, 34.0
    for tier, y in enumerate((0.0, 9.0)):
        for x in (-w / 2.0, w / 2.0):
            for k in range(4):
                parts.append(cb('chrome', (x - 0.15, y + 0.5 + k * 1.5, -d / 2.0), (x + 0.15, y + 0.8 + k * 1.5, d / 2.0)))
        for z in np.linspace(-d / 2.0, d / 2.0, 9):
            parts.append(cb('chrome', (-w / 2.0, y + 0.3, z - 0.15), (w / 2.0, y + 0.6, z + 0.15)))
        parts.append(cb('chrome', (-w / 2.0, y, -d / 2.0), (w / 2.0, y + 6.0, -d / 2.0 + 0.3)))
        n = int(rng.integers(3, 14))
        for k in range(n):
            mat = ('paper_white', 'paper_white', 'paper_yellow', 'paper_pink', 'envelope_buff')[int(rng.integers(0, 5))]
            dx, dz = rng.uniform(-1.5, 1.5), rng.uniform(-1.0, 3.5)
            parts.append(cb(mat, (-10.5 + dx, y + 0.7 + k * 0.25, -14.8 + dz), (10.5 + dx, y + 0.9 + k * 0.25, 14.8 + dz)))
    for x in (-w / 2.0, w / 2.0):
        for z in (-d / 2.0, d / 2.0):
            parts.append(cb('chrome', (x - 0.3, 0.0, z - 0.3), (x + 0.3, 9.4, z + 0.3)))
    return parts


def adding_machine():
    """An electric adding machine: a beige body sloping to the keys, a
    column of square keys, a crank bar, a paper roll on its arm at the
    back with the printed tape curling out over the top."""
    b = 'plastic_beige'
    body = box(b, (-12.0, 0.0, -14.0), (12.0, 12.0, 14.0), 2.0, rounds=3)
    body = deform(body, lambda v: v - np.stack([np.zeros(len(v)), 0.35 * np.clip(v[:, 2] + 2.0, 0, None)
                                                * (v[:, 1] > 6.0), np.zeros(len(v))], 1))
    parts = [body]
    for r in range(5):
        for c in range(4):
            x, z = -9.0 + c * 3.0, 1.0 + r * 2.6
            y = 12.0 - 0.35 * (z + 2.0) + 0.1
            parts.append(box('key_grey' if c < 3 else 'plastic_red' if r == 0 else 'key_dark', (x, y, z),
                             (x + 2.2, y + 1.2, z + 2.0), 0.3, rounds=1))
    parts += [cylinder('steel_dark', (-12.0, 18.0, -12.0), 24.0, 0.6, 10, axis=0),
              cylinder('paper_white', (-5.5, 18.0, -12.0), 11.0, 4.0, 24, axis=0)]
    tape = bezier((0.0, 22.0, -12.0), (0.0, 26.0, -6.0), (0.0, 18.0, 2.0), (0.0, 8.0, 18.0), 12)
    P = np.array([[p + (dx, 0.0, 0.0) for p in tape] for dx in (-2.8, 2.8)])
    parts += surface('paper_white', P, double=True)
    return parts


def desk_kit(variant=0):
    """The small things of a desk: a stapler, a hole punch, a heavy tape
    dispenser, and (variant 1) a spike file of chits and a pen pot."""
    rng = np.random.default_rng(40 + variant)
    parts = []
    # Stapler, angled.
    st = [box('enamel_black', (-2.0, 0.0, -9.0), (2.0, 1.6, 9.0), 0.6, rounds=2),
          box('enamel_black', (-1.8, 1.8, -8.6), (1.8, 4.2, 8.6), 0.8, rounds=3),
          cb('chrome', (-1.6, 1.6, -8.0), (1.6, 1.9, 8.0))]
    parts += xfs(st, rot('y', 25.0 + variant * 40.0), offset=(-12.0, 0.0, 2.0))
    # Hole punch.
    parts += [box('enamel_grey_dark', (-4.0, 0.0, -6.0), (4.0, 3.0, 6.0), 0.8, rounds=2),
              box('chrome', (-3.5, 3.0, -5.0), (3.5, 6.0, 3.0), 1.2, rounds=3)]
    # Tape dispenser.
    parts += [box('enamel_black', (8.0, 0.0, -5.0), (13.0, 6.0, 5.0), 1.5, rounds=3),
              cylinder('glass_clear', (8.0, 5.0, 0.0), 5.0, 3.0, 20, axis=0)]
    if variant:
        parts += [cylinder('steel_dark', (4.0, 0.0, 10.0), 0.6, 4.5, 20), cylinder('chrome', (4.0, 0.6, 10.0), 14.0, 0.15, 6)]
        for k in range(int(rng.integers(6, 14))):
            mat = ('paper_white', 'paper_yellow', 'paper_pink')[k % 3]
            a = rng.uniform(0, 180)
            parts.append(xf(cb(mat, (-4.0, 0.0, -3.0), (4.0, 0.06, 3.0)), rot('y', a), offset=(4.0, 1.0 + k * 0.6, 10.0)))
        parts.append(lathe('ceramic_brown', [(0, 0.0), (3.2, 0.0), (3.6, 10.0), (3.0, 10.0), (2.8, 1.0), (0, 1.0)], 24,
                           centre=(-6.0, 0.0, 12.0)))
        for k in range(4):
            a = k * 1.6
            parts.append(xf(cylinder(('plastic_red', 'plastic_blue', 'plastic_black', 'plastic_charcoal')[k], (0.0, 0.0, 0.0), 14.0, 0.45, 6),
                            rot('z', 8.0 * math.cos(a)) @ rot('x', 8.0 * math.sin(a)),
                            offset=(-6.0 + math.cos(a), 1.0, 12.0 + math.sin(a))))
    return parts


def rolodex():
    """A rotary card file: chrome end frames and a knob, a drum of buff
    cards fanned on it, on a black base."""
    parts = [box('plastic_black', (-9.0, 0.0, -6.0), (9.0, 2.0, 6.0), 0.6, rounds=2)]
    for x in (-8.0, 8.0):
        parts.append(xf(box('chrome', (-0.4, 0.0, -1.5), (0.4, 11.0, 1.5), 0.3, rounds=1), offset=(x, 1.5, 0.0)))
    parts.append(cylinder('chrome', (-9.0, 11.0, 0.0), 18.0, 0.5, 10, axis=0))
    parts.append(cylinder('plastic_black', (9.0, 11.0, 0.0), 1.2, 1.8, 14, axis=0))
    for k in range(60):
        a = math.radians(-70.0 + k * 3.0 + (k % 5) * 0.3)
        card = cb('envelope_buff' if k % 9 else 'paper_blue', (-7.0, 0.0, -0.04), (7.0, 7.0, 0.04))
        parts.append(xf(card, rot('x', math.degrees(a) - 90.0), offset=(0.0, 11.0, 0.0)))
    return parts


def fire_bell():
    """A red fire-alarm bell on the wall: a domed gong 15 cm across over a
    round back box, the striker under it. Back at z 0, faces +Z."""
    parts = [cylinder('enamel_red', (0.0, 10.0, 0.0), 5.0, 6.0, 24, axis=2)]
    gong = lathe('enamel_red', [(0, 0.0), (7.5, 0.0), (7.8, 0.8), (7.0, 2.8), (4.0, 4.0), (0, 4.4)], 32, smooth=40.0)
    parts.append(xf(gong, rot('x', 90.0), offset=(0.0, 10.0, 5.0)))
    parts.append(cylinder('chrome', (0.0, 10.0, 9.0), 0.8, 1.2, 16, axis=2))
    parts.append(cb('steel_dark', (-0.6, 2.4, 4.0), (0.6, 4.0, 6.4)))
    return parts


def fire_call_point():
    """A break-glass fire-alarm call point: a red box 9 cm square, a white
    glass in its face with a black ring. Back at z 0, faces +Z; its
    bottom on y 0."""
    return [box('enamel_red', (-4.5, 0.0, 0.0), (4.5, 9.0, 4.0), 0.8, rounds=3),
            cb('paper_white', (-3.0, 1.5, 3.95), (3.0, 7.5, 4.1)),
            cylinder('plastic_black', (0.0, 4.5, 4.05), 0.1, 1.6, 20, axis=2),
            cylinder('paper_white', (0.0, 4.5, 4.1), 0.1, 1.2, 20, axis=2),
            cb('plastic_black', (-2.0, 0.5, 3.95), (2.0, 1.2, 4.15))]


def coat_stand_coat():
    """The chrome coat stand with a beige raincoat on one hook, hanging in
    folds, a red scarf on another and the felt hat on top."""
    parts = coat_stand()
    a = 0.3 + math.pi / 3.0 * 3
    hook = np.array([13.0 * math.cos(a), 163.0, 13.0 * math.sin(a)])
    out = np.array([math.cos(a), 0.0, math.sin(a)])
    side = np.array([-math.sin(a), 0.0, math.cos(a)])
    # The coat: a sheet hanging from the hook, widening and folding.
    rows = []
    for y in np.linspace(0.0, 1.0, 12):
        row = []
        for s in np.linspace(-1.0, 1.0, 14):
            width = 6.0 + 24.0 * y ** 0.6
            fold = 2.6 * math.sin(s * 5.0 + y * 2.0) * y
            row.append(hook + side * s * width + out * (4.0 + 6.0 * y + fold) - np.array([0, 2.0 + 108.0 * y, 0]))
        rows.append(row)
    P = np.array(rows).transpose(1, 0, 2)
    parts += surface('mac_beige', P, double=True, gap=0.4)
    b = 0.3 + math.pi / 3.0 * 1
    hook2 = np.array([13.0 * math.cos(b), 163.0, 13.0 * math.sin(b)])
    parts += tube('scarf_red', [hook2 - (0, 2.0, 0), hook2 + (2.0, -30.0, 3.0), hook2 + (3.0, -58.0, 2.0)], 2.2, 8)
    parts += tube('scarf_red', [hook2 - (0, 2.0, 0), hook2 + (-3.0, -26.0, -2.0), hook2 + (-4.0, -44.0, -3.0)], 2.2, 8)
    return parts


def exec_chair():
    """A director's high-back swivel chair in buttoned brown leather on a
    chrome five-star base, padded arms. Faces +Z."""
    L = 'leather_brown'
    parts = _five_star(33.0, 13.0, 9.6, 7.2, caster_seed=21)
    parts += [cylinder('chrome', (0, 13.0, 0), 14.0, 2.9, 24),
              box('steel_dark', (-14.0, 26.0, -14.0), (14.0, 30.0, 14.0), 0.8, rounds=2),
              box(L, (-26.0, 30.0, -22.0), (26.0, 46.0, 26.0), 5.0, puff=1.6, rounds=4, inner=6)]
    back = box(L, (-25.0, 42.0, -30.0), (25.0, 118.0, -16.0), 6.0, puff=2.6, rounds=4, inner=8)
    parts.append(xf(back, rot('x', -9.0), pivot=(0.0, 44.0, -23.0)))
    for sx in (-1.0, 1.0):
        parts += [box('chrome', (sx * 27.0 - 1.0, 30.0, -10.0), (sx * 27.0 + 1.0, 60.0, -6.0), 0.5, rounds=2),
                  box(L, (sx * 27.0 - 4.0, 58.0, -18.0), (sx * 27.0 + 4.0, 64.0, 20.0), 2.5, puff=0.5, rounds=3)]
    for y in (64.0, 82.0, 100.0):
        for x in (-12.0, 0.0, 12.0):
            p = np.array([x, y, -16.0 - 0.16 * (y - 44.0)])
            parts.append(sphere('leather_brown', tuple(p + (0, 0, 1.6)), 0.8, 6, 8))
    return parts


def smoked_glass_table():
    """A low coffee table: smoked glass on a chrome square-tube frame,
    110 x 60 cm, 40 high."""
    parts = [cb('glass_smoked', (-55.0, 38.0, -30.0), (55.0, 40.0, 30.0))]
    for x in (-52.0, 52.0):
        for z in (-27.0, 27.0):
            parts.append(box('chrome', (x - 1.5, 0.0, z - 1.5), (x + 1.5, 38.0, z + 1.5), 0.6, rounds=2))
    for z in (-27.0, 27.0):
        parts.append(box('chrome', (-52.0, 35.0, z - 1.5), (52.0, 38.0, z + 1.5), 0.6, rounds=2))
    for x in (-52.0, 52.0):
        parts.append(box('chrome', (x - 1.5, 35.0, -27.0), (x + 1.5, 38.0, 27.0), 0.6, rounds=2))
    return parts


def dome_pendant(rod=110.0, shell='enamel_black'):
    """A black enamel dome pendant, the long hall's: a 45 cm shade with a
    white inside and an opal lamp, on a steel rod *rod* cm long from a
    canopy. It hangs -Y from y 0."""
    parts = [cylinder(shell, (0.0, -2.0, 0.0), 2.0, 6.0, 20),
             cylinder('steel_dark', (0.0, -rod, 0.0), rod - 1.0, 0.6, 8)]
    y = -rod
    parts.append(lathe(shell, [(0, y + 2.0), (3.0, y + 2.0), (4.0, y - 2.0), (10.0, y - 8.0), (18.0, y - 15.0),
                                        (22.5, y - 21.0), (23.0, y - 22.0), (22.2, y - 22.0), (17.4, y - 15.6),
                                        (9.6, y - 8.8), (3.6, y - 3.0), (0, y - 3.0)], 40, smooth=40.0))
    parts.append(lathe('enamel_white', [(0, y - 3.2), (3.4, y - 3.2), (9.4, y - 9.0), (17.2, y - 15.8),
                                        (21.9, y - 21.9), (0, y - 21.9)][::-1], 40, smooth=40.0))
    parts.append(lathe('bulb_lit', [(0, y - 14.0), (3.0, y - 13.4), (4.2, y - 11.0), (3.2, y - 8.0), (1.6, y - 6.4),
                                    (0, y - 6.2)], 24, smooth=60.0))
    return parts


def filing_cabinet(drawers=4):
    """A dark grey steel filing cabinet, 4 drawers, 47 wide, 132 high, 62
    deep, label holders and handles, front +Z."""
    w, h, d = 47.0, 132.0, 62.0
    g = 'steel_cabinet'
    parts = [box(g, (-w / 2.0, 2.0, -d / 2.0), (w / 2.0, h, d / 2.0 - 1.4), 0.6, rounds=2),
             cb('recess_dark', (-w / 2.0 + 1.0, 0.0, -d / 2.0 + 1.0), (w / 2.0 - 1.0, 2.0, d / 2.0 - 3.0))]
    pitch = (h - 4.0) / drawers
    for k in range(drawers):
        y0, y1 = 3.0 + k * pitch, 3.0 + (k + 1) * pitch - 0.8
        parts.append(box(g, (-w / 2.0 + 0.6, y0, d / 2.0 - 1.6), (w / 2.0 - 0.6, y1, d / 2.0), 0.5, rounds=2))
        yc = y1 - 9.0
        parts += [cb('chrome', (-7.0, yc - 1.0, d / 2.0), (7.0, yc + 1.0, d / 2.0 + 2.2)),
                  cb('chrome', (-4.5, yc + 3.0, d / 2.0), (4.5, yc + 6.4, d / 2.0 + 0.3)),
                  cb('label_card', (-4.0, yc + 3.4, d / 2.0 + 0.3), (4.0, yc + 6.0, d / 2.0 + 0.4))]
    parts.append(cylinder('chrome', (w / 2.0 - 5.0, h - 6.0, d / 2.0 - 1.0), 1.6, 1.2, 14, axis=2))
    return parts


def filing_bank():
    """A bank of the hall's filing cabinets, four wide and back to back
    (eight), 188 x 124 cm on the floor: one model for the many banks."""
    parts = []
    cab = filing_cabinet()
    for k in range(4):
        x = -70.5 + k * 47.0
        parts += xfs(cab, None, offset=(x, 0.0, 31.0))
        parts += xfs(cab, rot('y', 180.0), offset=(x, 0.0, -31.0))
    return parts


def clerk_desk():
    """A clerk's desk of the long hall: dark-stained hardwood, 140 x 76 cm,
    74 high, two drawer pedestals with brass pulls, a green linoleum
    writing top. Its user sits on the +Z side."""
    wd = 'wood_desk_dark'
    parts = [box(wd, (-70.0, 70.0, -38.0), (70.0, 74.0, 38.0), 1.0, rounds=3),
             cb('linoleum_green', (-62.0, 74.0, -30.0), (62.0, 74.15, 30.0)),
             box(wd, (-70.0, 2.0, -36.0), (-34.0, 70.0, 36.0), 0.8),
             box(wd, (34.0, 2.0, -36.0), (70.0, 70.0, 36.0), 0.8),
             box(wd, (-34.0, 20.0, -36.0), (34.0, 70.0, -34.0), 0.6),
             box(wd, (-34.0, 62.0, -36.0), (34.0, 70.0, 36.0), 0.5)]
    for x0, x1 in ((-69.0, -35.0), (35.0, 69.0)):
        for k, (a, b) in enumerate(((4.0, 26.0), (26.5, 46.0), (46.5, 69.0))):
            parts.append(box(wd, (x0, a, 36.0), (x1, b, 37.6), 0.4, rounds=2))
            parts += _bar_pull('brass', (x0 + x1) / 2.0 - 5.0, (x0 + x1) / 2.0 + 5.0, b - 6.0, 37.6, depth=1.6, r=0.45)
    for x in (-68.0, -36.0, 36.0, 68.0):
        for z in (-34.0, 34.0):
            parts.append(cylinder('rubber_black', (x, 0.0, z), 2.0, 1.4, 10))
    return parts


def card_file():
    """A card index drawer out on a desk: an oak tray 15 x 40 cm full of
    buff cards with coloured guide tabs and a brass rod."""
    rng = np.random.default_rng(77)
    parts = [box('teak', (-8.0, 0.0, -21.0), (8.0, 12.0, 21.0), 0.5, rounds=2),
             cb('recess_dark', (-7.0, 1.0, -20.0), (7.0, 12.05, 20.0)),
             cylinder('brass', (0.0, 3.0, -21.5), 43.0, 0.3, 8, axis=2),
             cb('brass', (-2.5, 6.0, 21.0), (2.5, 9.0, 21.6))]
    for k in range(80):
        z = -19.5 + k * 0.48
        tall = rng.random() < 0.08
        mat = 'paper_blue' if tall else 'envelope_buff'
        parts.append(cb(mat, (-6.6, 1.0, z), (6.6, 13.5 + (1.4 if tall else rng.uniform(-0.3, 0.3)), z + 0.12)))
    return parts


def phone_drop():
    """A telephone wire strung from the ceiling down to a desk, as in the
    long hall's photograph: a black cord 200 cm, a ceiling rose at the top.
    It hangs -Y from y 0 (scale it in Y for other drops)."""
    parts = [cylinder('enamel_white', (0.0, -1.5, 0.0), 1.5, 3.5, 16)]
    parts += tube('plastic_black', bezier((0.0, -1.5, 0.0), (0.8, -70.0, 0.6), (-0.6, -140.0, 0.4), (0.0, -200.0, 0.0), 10),
                  0.35, 6, caps=False)
    return parts


MODELS.update({
    'Reception_Desk_70s.obj': (reception_desk, 'Reception desk 220 cm, walnut top, orange sunburst-strip front to +Z.'),
    'Cube_Lounge_Chair_70s.obj': (cube_lounge_chair, 'Low rounded-cube lounge armchair in tan velour (faces +Z).'),
    'Cube_Lounge_Chair_70s_Orange.obj': ((lambda: cube_lounge_chair('fabric_orange')),
                                         'Low rounded-cube lounge armchair in orange (faces +Z).'),
    'Filing_Wall_70s.obj': (filing_wall, 'Walnut filing wall module 240x110 cm, 16 drawers, bronze pulls, front +Z.'),
    'Lift_Doors_70s.obj': (lift_doors, 'Bronze lift doors in a surround with indicator and call plate; back at z=0.'),
    'Venetian_Blind_70s.obj': ((lambda: venetian_blind(1.0, 22.0, 1)), 'Venetian blind 118 cm, fully down, slats open; hangs -Y.'),
    'Venetian_Blind_70s_Shut.obj': ((lambda: venetian_blind(1.0, 72.0, 2)), 'Venetian blind 118 cm, down, slats shut; hangs -Y.'),
    'Venetian_Blind_70s_Half.obj': ((lambda: venetian_blind(0.5, 30.0, 3)), 'Venetian blind 118 cm, half down; hangs -Y.'),
    'Venetian_Blind_70s_Up.obj': ((lambda: venetian_blind(0.06, 10.0, 4)), 'Venetian blind 118 cm, raised; hangs -Y.'),
    'Exit_Sign_70s.obj': (exit_sign_box, 'Illuminated box EXIT sign, green face, on a wall (back z=0, faces +Z).'),
    'Exit_Sign_70s_Hanging.obj': ((lambda: exit_sign_box(True)), 'Illuminated box EXIT sign, two faces, hangs -Y.'),
    'Pigeonholes_70s.obj': (pigeonholes, 'Teak pigeonholes 6x6, envelopes and papers in them, front +Z.'),
    'Franking_Machine_70s.obj': (franking_machine, 'Blue-grey franking machine with meter dials and letters.'),
    'Guillotine_70s.obj': (guillotine, 'Paper guillotine, grey-green board, blade arm raised.'),
    'Radio_70s.obj': (radio, 'Black leatherette transistor radio with chrome grille, front +Z.'),
    'Fluorescent_Wrap_70s.obj': (fluorescent_wrap, 'Surface fluorescent fitting 122 cm, opal wrap diffuser, lit; hangs -Y.'),
    'Fluorescent_Wrap_70s_Off.obj': ((lambda: fluorescent_wrap(False)), 'Surface fluorescent fitting 122 cm, off; hangs -Y.'),
    'Troffer_70s.obj': (troffer, "Surface 2'x4' troffer, prismatic lens lit, long along Z; hangs -Y."),
    'Troffer_70s_Off.obj': ((lambda: troffer(False)), "Surface 2'x4' troffer, dead tubes; hangs -Y."),
    'Door_Casing_70s.obj': (door_casing, 'Walnut door lining and architraves for a 90x210 cm opening, wall plane z=0.'),
    'Fire_Door_Pair_70s.obj': (fire_door_pair, 'Pair of cream fire doors with wired glass, held open to +Z; frame at z=0.'),
    'Rolling_Stacks_70s.obj': (rolling_stacks, 'Mobile shelving carriage 300 cm, box files both sides, wheel at +X.'),
    'Rolling_Stacks_70s_B.obj': ((lambda: rolling_stacks(9)), 'Mobile shelving carriage 300 cm, another filling.'),
    'Bookcase_70s.obj': (bookcase, 'Teak bookcase 90x180 cm full of books, front +Z.'),
    'Bookcase_70s_B.obj': ((lambda: bookcase(8)), 'Teak bookcase 90x180 cm, other books, front +Z.'),
    'Side_Chair_70s.obj': (side_chair, 'Chrome tube side chair, orange vinyl seat and back (faces +Z).'),
    'Side_Chair_70s_Brown.obj': ((lambda: side_chair('leather_brown')), 'Chrome tube side chair in brown leather.'),
    'Bench_70s.obj': (bench, 'Corridor bench 150 cm, teak slats on a black steel frame.'),
    'Bird_Sculpture_70s.obj': (bird_sculpture, 'Stylised bronze long-legged bird on a walnut block, 70 cm.'),
    'Photo_Frame_70s.obj': (photo_frame, 'Desk photo frame: a beach view, two tiny far figures, faces +Z.'),
    'Photo_Frame_70s_B.obj': ((lambda: photo_frame(1)), 'Desk photo frame in chrome: a green field view, faces +Z.'),
    'In_Tray_70s.obj': (in_tray, 'Two-tier chrome wire letter tray full of papers.'),
    'Adding_Machine_70s.obj': (adding_machine, 'Beige electric adding machine with a paper roll, keys to +Z.'),
    'Desk_Kit_70s.obj': (desk_kit, 'Stapler, hole punch and tape dispenser.'),
    'Desk_Kit_70s_B.obj': ((lambda: desk_kit(1)), 'Stapler, hole punch, tape, a spike file of chits and a pen pot.'),
    'Rolodex_70s.obj': (rolodex, 'Rotary card file, chrome frame, buff cards.'),
    'Fire_Bell_70s.obj': (fire_bell, 'Red fire-alarm bell, back at z=0, faces +Z.'),
    'Fire_Call_Point_70s.obj': (fire_call_point, 'Red break-glass call point, back at z=0, faces +Z.'),
    'Coat_Stand_70s_Coat.obj': (coat_stand_coat, 'Chrome coat stand with a beige raincoat, a red scarf and a hat.'),
    'Exec_Chair_70s.obj': (exec_chair, "Director's high-back swivel chair in buttoned brown leather (faces +Z)."),
    'Smoked_Glass_Table_70s.obj': (smoked_glass_table, 'Low coffee table, smoked glass on chrome, 110x60 cm.'),
    'Dome_Pendant_70s.obj': (dome_pendant, 'Black enamel dome pendant on a 110 cm rod, lamp lit; hangs -Y.'),
    'Filing_Cabinet_70s.obj': (filing_cabinet, 'Dark grey steel 4-drawer filing cabinet, front +Z.'),
    'Filing_Bank_70s.obj': (filing_bank, 'Eight dark grey filing cabinets, four wide, back to back.'),
    'Clerk_Desk_70s.obj': (clerk_desk, 'Dark hardwood double-pedestal clerk desk 140 cm, green lino top; user at +Z.'),
    'Card_File_70s.obj': (card_file, 'Card index tray full of buff cards with guide tabs.'),
    'Phone_Drop_70s.obj': (phone_drop, 'Telephone wire from a ceiling rose, 200 cm; hangs -Y.'),
})


# --- back of house, and the machines -----------------------------------------

MATERIALS.update({
    'paint_pipe_orange': ((0.78, 0.34, 0.10), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0),
    'lagging_canvas': ((0.84, 0.80, 0.70), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'galv': ((0.62, 0.64, 0.64), (0.6, 0.6, 0.6), 120.0, 0.40, 0.8),
    'enamel_teal': ((0.16, 0.42, 0.42), (0.5, 0.5, 0.5), 160.0, 0.30, 0.0),
    'lamp_green': ((0.30, 0.85, 0.35), (0.5, 0.5, 0.5), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 0.3 1.3 0.35')),
    'lamp_white': ((0.98, 0.96, 0.88), (0.5, 0.5, 0.5), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 1.4 1.3 1.1')),
    'lamp_red_bright': ((0.95, 0.10, 0.06), (0.5, 0.5, 0.5), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 3.0 0.25 0.15')),
    'scope_amber': ((0.95, 0.70, 0.35), (0.6, 0.6, 0.6), 400.0, 0.10, 0.0,
                    ('d 1.0', 'map_Kd scope_sine.png', 'Ke 1.4 1.4 1.4')),
    'scope_green': ((0.70, 0.95, 0.70), (0.6, 0.6, 0.6), 400.0, 0.10, 0.0,
                    ('d 1.0', 'map_Kd scope_radar.png', 'Ke 1.4 1.4 1.4')),
    'cabinet_plate': ((0.80, 0.78, 0.70), (0.3, 0.3, 0.3), 60.0, 0.45, 0.0, ('d 1.0', 'map_Kd cabinet_plate.png')),
    'cctv_screens': ((0.85, 0.88, 0.85), (0.6, 0.6, 0.6), 400.0, 0.10, 0.0,
                     ('d 1.0', 'map_Kd cctv_bank.png', 'Ke 1.2 1.2 1.2')),
    'tape_brown': ((0.22, 0.13, 0.08), (0.4, 0.4, 0.4), 120.0, 0.35, 0.0),
    'steel_door': ((0.33, 0.36, 0.34), (0.5, 0.5, 0.5), 120.0, 0.40, 0.6),
})


def dome_pendant_white():
    """A white enamel dome pendant on a short rod, the service corridors'."""
    return dome_pendant(40.0, 'enamel_white')


def _web_cell(material, cx, yc, half, r, t, segments=16):
    """A square of web 2*half across round a hole of radius *r*, both faces."""
    parts = []
    for k in range(segments):
        a0, a1 = 2 * math.pi * k / segments, 2 * math.pi * (k + 1) / segments
        quad = []
        for a in (a0, a1):
            c, s = math.cos(a), math.sin(a)
            m = half / max(abs(c), abs(s))
            quad.append((cx + r * c, yc + r * s, cx + m * c, yc + m * s))
        poly = [(quad[0][0], quad[0][1]), (quad[1][0], quad[1][1]), (quad[1][2], quad[1][3]), (quad[0][2], quad[0][3])]
        parts.append(prism(material, poly, (0.0, 0.0, -t / 2.0), (1, 0, 0), (0, 1, 0), t))
        parts.append(prism(material, [(-u, v) for u, v in poly][::-1], (0.0, 0.0, t / 2.0), (-1, 0, 0), (0, 1, 0), t))
    return parts


def i_beam(length=300.0):
    """A dark steel I-beam across a service corridor's ceiling, 36 cm deep:
    flanges 18 cm, a web pierced with round lightening holes, bolted
    cleats at the ends. Length along X; it hangs -Y from y 0."""
    h, fw, ft, wt = 36.0, 18.0, 1.8, 1.2
    g = 'steel_dark'
    parts = [cb(g, (-length / 2.0, -ft, -fw / 2.0), (length / 2.0, 0.0, fw / 2.0)),
             cb(g, (-length / 2.0, -h, -fw / 2.0), (length / 2.0, -h + ft, fw / 2.0))]
    web = h - 2.0 * ft
    yc = -h / 2.0
    pitch = web
    n = int((length - 40.0) // pitch)
    x0 = -n * pitch / 2.0
    parts += [cb(g, (-length / 2.0, -h + ft, -wt / 2.0), (x0, -ft, wt / 2.0)),
              cb(g, (-x0, -h + ft, -wt / 2.0), (length / 2.0, -ft, wt / 2.0))]
    for k in range(n):
        parts += _web_cell(g, x0 + (k + 0.5) * pitch, yc, pitch / 2.0, web * 0.32, wt)
    for sx in (-1.0, 1.0):
        x = sx * (length / 2.0 - 8.0)
        for sz in (-1.0, 1.0):
            parts.append(cb(g, (x - 5.0, -h + ft, sz * 0.6), (x + 5.0, -ft, sz * 2.0)))
            for y in (-10.0, -26.0):
                parts.append(cylinder('steel_dark', (x, y, 2.0 if sz > 0 else -3.2), 1.2, 1.1, 6, axis=2))
    return parts


def pipe_run(length=300.0):
    """Pipes along a service corridor's ceiling: two orange-painted pipes and
    one in canvas lagging, on drop rods and strap hangers every metre, a
    flanged joint, a gate valve with its handwheel. Along X; hangs -Y from
    y 0, the pipes standing off a wall at z 0 toward +Z."""
    L = length / 2.0
    runs = [('paint_pipe_orange', 6.0, -22.0, 12.0), ('paint_pipe_orange', 3.5, -20.0, 30.0),
            ('lagging_canvas', 7.0, -40.0, 20.0)]
    parts = []
    for mat, r, y, z in runs:
        parts.append(cylinder(mat, (-L, y, z), length, r, 16, axis=0))
        for x in (-L + 40.0, L - 60.0):
            parts.append(cylinder(mat if mat != 'lagging_canvas' else 'aluminium_satin', (x, y, z), 3.0, r + 2.4, 16,
                                  axis=0))
    for x in np.arange(-L + 30.0, L, 100.0):
        parts.append(cb('steel_dark', (x - 1.5, -50.0, 2.0), (x + 1.5, -48.0, 40.0)))
        for z in (4.0, 38.0):
            parts.append(cylinder('steel_dark', (x, -50.0, z), 50.0, 0.6, 6))
        for mat, r, y, z in runs:
            if y > -45.0:
                parts += tube('steel_dark', ring_yz((x, y, z), r + 0.5, 14), 0.4, 6, caps=False)
    vx = L * 0.3
    parts += [cylinder('paint_pipe_orange', (vx - 6.0, -22.0, 12.0), 12.0, 8.5, 16, axis=0),
              cylinder('steel_dark', (vx, -22.0, 12.0 + 6.0), 18.0, 1.0, 8, axis=2)]
    parts += tube('enamel_red', arc_path((vx, -22.0, 36.0), 8.0, 0.0, 360.0, 24, plane='xy'), 0.8, 8, caps=False)
    for k in range(3):
        a = math.radians(90.0 + 120.0 * k)
        parts += tube('enamel_red', [(vx, -22.0, 36.0), (vx + 8.0 * math.cos(a), -22.0 + 8.0 * math.sin(a), 36.0)],
                      0.6, 6)
    return parts


def duct_run(length=300.0):
    """A galvanised sheet-metal duct, 60 x 40 cm, with flanged joints every
    120 cm and angle-iron hangers on drop rods. Along X; hangs -Y from y 0."""
    L = length / 2.0
    parts = [cb('galv', (-L, -60.0, -30.0), (L, -20.0, 30.0))]
    for x in np.arange(-L + 30.0, L, 120.0):
        parts.append(cb('galv', (x - 1.5, -61.5, -31.5), (x + 1.5, -18.5, 31.5)))
    for x in np.arange(-L + 70.0, L, 120.0):
        parts.append(cb('steel_dark', (x - 2.0, -63.0, -36.0), (x + 2.0, -60.0, 36.0)))
        for z in (-34.0, 34.0):
            parts.append(cylinder('steel_dark', (x, -63.0, z), 63.0, 0.6, 6))
    return parts


def vent_unit():
    """A hanging ventilation unit: a grey-green enamel cabinet 110 x 55 x 70
    with a louvred grille to +Z, an access panel, a round spigot up to the
    duct and four drop rods. It hangs -Y from y 0."""
    g = 'enamel_greygreen'
    y0, y1 = -90.0, -35.0
    parts = [box(g, (-55.0, y0, -35.0), (55.0, y1, 35.0), 1.5, rounds=2),
             cb('recess_dark', (-45.0, y0 + 8.0, 34.9), (45.0, y1 - 8.0, 35.4)),
             cylinder('galv', (25.0, y1, 0.0), 35.0, 14.0, 24),
             box(g, (-50.0, y0 + 4.0, -36.0), (10.0, y1 - 4.0, -34.6), 0.5, rounds=1)]
    for k in range(10):
        y = y0 + 10.0 + k * 3.6
        parts.append(xf(cb(g, (-44.0, y - 0.2, 34.0), (44.0, y + 0.2, 37.0)), rot('x', -35.0),
                        pivot=(0.0, y, 35.5)))
    for x in (-50.0, 50.0):
        for z in (-30.0, 30.0):
            parts.append(cylinder('steel_dark', (x, y1, z), -y1, 0.6, 6))
    for x, y in ((-48.0, y0 + 7.0), (4.0, y0 + 7.0), (-48.0, y1 - 7.0), (4.0, y1 - 7.0)):
        parts.append(cylinder('chrome', (x, y, -36.2), 0.6, 0.8, 8, axis=2))
    return parts


def louvre_vent():
    """A cream louvred vent in the dado, 60 x 30 cm: a pressed frame and
    seven slanted blades over a dark throat. Back at z 0, faces +Z."""
    e = 'enamel_cream'
    parts = [cb('recess_dark', (-27.0, 2.0, -0.5), (27.0, 28.0, 0.6)),
             box(e, (-30.0, 0.0, 0.0), (30.0, 3.0, 2.0), 0.4, rounds=2),
             box(e, (-30.0, 27.0, 0.0), (30.0, 30.0, 2.0), 0.4, rounds=2),
             box(e, (-30.0, 0.0, 0.0), (-27.0, 30.0, 2.0), 0.4, rounds=2),
             box(e, (27.0, 0.0, 0.0), (30.0, 30.0, 2.0), 0.4, rounds=2)]
    for k in range(7):
        y = 5.0 + k * 3.3
        parts.append(xf(cb(e, (-27.0, y - 0.15, 0.2), (27.0, y + 0.15, 3.4)), rot('x', -40.0), pivot=(0.0, y, 1.0)))
    return parts


def _lamp_field(parts, rng, x0, y0, cols, rows, pitch, z):
    lit = ('lamp_amber', 'lamp_amber', 'lamp_white', 'lamp_green', 'lamp_red')
    for c in range(cols):
        for r in range(rows):
            on = rng.random() < 0.45
            mat = lit[int(rng.integers(0, len(lit)))] if on else 'bulb_opal'
            parts.append(cylinder(mat, (x0 + c * pitch, y0 + r * pitch, z), 0.8, pitch * 0.32, 10, axis=2))


def ring_yz(centre, radius, count=16):
    """A closed ring of points round the X axis through *centre*."""
    a = np.linspace(0.0, 2.0 * math.pi, count + 1)
    return np.stack([np.full_like(a, centre[0]), centre[1] + radius * np.cos(a), centre[2] + radius * np.sin(a)], 1)


def computer_cabinet(variant=0, controls=True):
    """A freestanding computer cabinet, ours, 76 wide, 180 high, 70 deep:
    walnut-veneer sides and cap, a putty top panel with its scope (an
    amber trace, or a round green scope) and stencilled plate, a dark
    panel of lamps, push-buttons and knobs, and teal doors below with
    chrome handles and louvres. Front +Z."""
    rng = np.random.default_rng(90 + variant)
    w, h, d = 76.0, 180.0, 70.0
    zf = d / 2.0
    parts = [box('walnut_veneer', (-w / 2.0, 4.0, -d / 2.0), (-w / 2.0 + 3.0, h, d / 2.0), 0.6, rounds=2),
             box('walnut_veneer', (w / 2.0 - 3.0, 4.0, -d / 2.0), (w / 2.0, h, d / 2.0), 0.6, rounds=2),
             box('walnut_veneer', (-w / 2.0 - 0.5, h - 4.0, -d / 2.0 - 0.5), (w / 2.0 + 0.5, h + 1.0, d / 2.0 + 0.5), 0.8,
                 rounds=2),
             cb('recess_dark', (-w / 2.0 + 2.0, 0.0, -d / 2.0 + 3.0), (w / 2.0 - 2.0, 4.0, d / 2.0 - 4.0)),
             cb('enamel_grey_dark', (-w / 2.0 + 3.0, 4.0, -d / 2.0), (w / 2.0 - 3.0, h - 4.0, d / 2.0 - 1.0))]
    # Top panel: scope and plate.
    parts.append(box('enamel_putty', (-w / 2.0 + 3.0, 118.0, zf - 1.5), (w / 2.0 - 3.0, h - 4.0, zf), 0.5, rounds=2))
    parts.append(textured_quad('cabinet_plate', (-25.0, h - 13.0, zf + 0.05), (50.0, 0, 0), (0, 7.0, 0)))
    if variant == 0:
        parts += [box('plastic_black', (-22.0, 126.0, zf - 0.5), (10.0, 160.0, zf + 2.5), 1.2, rounds=3),
                  textured_quad('scope_amber', (-19.0, 129.0, zf + 2.0), (26.0, 0, 0), (0, 28.0, 0))]
        for k in range(4):
            parts.append(cylinder('plastic_black', (18.0 + (k % 2) * 9.0, 132.0 + (k // 2) * 14.0, zf), 2.4, 2.6, 18,
                                  axis=2))
            parts.append(cylinder('chrome', (18.0 + (k % 2) * 9.0, 132.0 + (k // 2) * 14.0, zf + 2.4), 0.3, 1.0, 12,
                                  axis=2))
    elif variant == 1:
        parts += [cylinder('chrome', (-6.0, 142.0, zf - 0.5), 3.0, 16.0, 40, axis=2),
                  cylinder('plastic_black', (-6.0, 142.0, zf + 2.4), 0.3, 14.0, 40, axis=2),
                  textured_disc('scope_green', (-6.0, 142.0, zf + 2.8), 12.5)]
        _lamp_field(parts, rng, 18.0, 126.0, 2, 8, 4.2, zf)
    # Lamp field and controls.
    if controls:
        _lamp_field(parts, rng, -w / 2.0 + 8.0, 94.0, 13, 4, 4.6, zf - 1.0)
        for k in range(10):
            mat = ('plastic_cream', 'plastic_cream', 'plastic_red', 'lamp_green', 'plastic_cream')[k % 5]
            x = -w / 2.0 + 8.0 + k * 6.3
            parts.append(box(mat, (x - 2.2, 82.0, zf - 1.0), (x + 2.2, 87.0, zf + 1.6), 0.5, rounds=2))
        for k in range(5):
            x = -26.0 + k * 13.0
            parts += [cylinder('plastic_black', (x, 76.0, zf - 1.0), 2.8, 2.0, 16, axis=2),
                      cb('label_card', (x - 3.0, 71.0, zf - 1.0), (x + 3.0, 72.6, zf - 0.9))]
    # Teal doors.
    for sx in (-1.0, 1.0):
        x0, x1 = sorted((sx * 0.4, sx * (w / 2.0 - 3.0)))
        parts.append(box('enamel_teal', (x0, 6.0, zf - 1.5), (x1, 66.0, zf + 0.5), 0.5, rounds=2))
        parts.append(cb('chrome', (sx * 4.0 - 0.6, 30.0, zf + 0.4), (sx * 4.0 + 0.6, 44.0, zf + 2.4)))
        for k in range(6):
            y = 10.0 + k * 2.2
            parts.append(cb('recess_dark', (x0 + 5.0, y, zf + 0.45), (x1 - 5.0, y + 0.9, zf + 0.55)))
    return parts


def tape_drive():
    """A tape drive in the same cabinet: two reels behind a smoked glass
    door, the vacuum columns under them, a few buttons, teal doors below."""
    w, h, d = 76.0, 180.0, 70.0
    zf = d / 2.0
    parts = flatten(computer_cabinet(2, controls=False))
    parts.append(box('enamel_putty', (-w / 2.0 + 3.0, 70.0, zf - 1.0), (w / 2.0 - 3.0, h - 4.0, zf + 0.6), 0.5,
                     rounds=2))
    for x in (-17.0, 17.0):
        parts += [cylinder('plastic_black', (x, 145.0, zf + 0.5), 2.2, 14.0, 40, axis=2),
                  cylinder('tape_brown', (x, 145.0, zf + 0.6), 1.9, 9.0 if x < 0 else 6.0, 40, axis=2),
                  cylinder('chrome', (x, 145.0, zf + 2.6), 1.0, 2.6, 16, axis=2),
                  cb('recess_dark', (x - 5.0, 90.0, zf + 0.5), (x + 5.0, 124.0, zf + 0.7))]
    parts += [cb('glass_smoked', (-w / 2.0 + 6.0, 74.0, zf + 4.0), (w / 2.0 - 6.0, h - 18.0, zf + 4.4)),
              cb('chrome', (-w / 2.0 + 5.0, 74.0, zf + 0.6), (-w / 2.0 + 6.0, h - 18.0, zf + 4.6)),
              cb('chrome', (w / 2.0 - 6.0, 74.0, zf + 0.6), (w / 2.0 - 5.0, h - 18.0, zf + 4.6))]
    for k, mat in enumerate(('lamp_white', 'plastic_cream', 'lamp_amber', 'plastic_cream', 'plastic_red')):
        parts.append(box(mat, (-20.0 + k * 9.0, 78.0, zf + 0.5), (-15.0 + k * 9.0, 83.0, zf + 2.6), 0.5, rounds=2))
    parts.append(textured_quad('cabinet_plate', (-25.0, h - 13.0, zf + 0.7), (50.0, 0, 0), (0, 7.0, 0)))
    return parts


def monitor_bank():
    """The security desk's bank of small monitors: six 9-inch CRTs, three by
    two, in a black steel frame, each showing one camera (``cctv_bank.png``),
    and a switcher of push-buttons under them. 110 wide; front +Z."""
    parts = [cb('steel_dark', (-55.0, 0.0, -18.0), (55.0, 2.0, 18.0)),
             cb('steel_dark', (-55.0, 31.0, -18.0), (55.0, 33.0, 18.0)),
             cb('steel_dark', (-55.0, 62.0, -18.0), (55.0, 64.0, 18.0))]
    for x in (-55.0, 53.0):
        parts.append(cb('steel_dark', (x, 0.0, -18.0), (x + 2.0, 64.0, 18.0)))
    for k in range(6):
        c, r = k % 3, k // 3
        cx, y0 = -36.0 + c * 36.0, 2.0 + (1 - r) * 31.0
        parts += [box('plastic_charcoal', (cx - 16.0, y0, -16.0), (cx + 16.0, y0 + 28.0, 14.0), 1.5, rounds=3),
                  cb('crt_mask', (cx - 13.0, y0 + 5.0, 13.9), (cx + 13.0, y0 + 25.0, 14.3)),
                  textured_quad('cctv_screens', (cx - 11.5, y0 + 6.5, 14.4), (23.0, 0, 0), (0, 17.0, 0),
                                uv=((c / 3.0, 0.5 * r), ((c + 1) / 3.0, 0.5 * (r + 1)))),
                  cylinder('plastic_black', (cx + 12.0, y0 + 2.5, 14.0), 0.8, 0.9, 10, axis=2)]
    for k in range(12):
        parts.append(box('plastic_cream' if k != 3 else 'lamp_amber', (-50.0 + k * 8.3, -6.0, 16.0),
                         (-45.0 + k * 8.3, -1.0, 20.0), 0.5, rounds=2))
    parts.append(cb('steel_dark', (-55.0, -8.0, 12.0), (55.0, 0.0, 22.0)))
    return [xf(p, offset=(0.0, 8.0, 0.0)) for p in flatten(parts)]


def keycard_reader():
    """A card reader by a door: a beige box 9 x 15 cm with a slot down its
    face, a red lamp lit and a green one dark. Back at z 0, faces +Z,
    bottom on y 0."""
    return [box('plastic_beige_dark', (-4.5, 0.0, 0.0), (4.5, 15.0, 4.0), 1.0, rounds=3),
            cb('recess_dark', (-0.4, 3.0, 3.9), (0.4, 11.0, 4.2)),
            cylinder('lamp_red', (-2.5, 13.0, 3.8), 0.6, 0.6, 10, axis=2),
            cylinder('bulb_opal', (2.5, 13.0, 3.8), 0.6, 0.6, 10, axis=2),
            cb('label_card', (-3.5, 1.0, 3.95), (3.5, 2.4, 4.1))]


def blast_door():
    """A heavy steel door with no name on it: a deep steel frame for an
    opening 120 x 220, a ribbed grey-green leaf, three massive hinge
    knuckles, a lever handle and a small wired vision slot, shut. Back at
    z 0 (the wall's face); it stands out along +Z."""
    s = 'steel_door'
    parts = [box(s, (-74.0, 0.0, 0.0), (-60.0, 236.0, 14.0), 1.0, rounds=2),
             box(s, (60.0, 0.0, 0.0), (74.0, 236.0, 14.0), 1.0, rounds=2),
             box(s, (-74.0, 222.0, 0.0), (74.0, 236.0, 14.0), 1.0, rounds=2),
             box(s, (-60.0, 0.5, 2.0), (60.0, 222.0, 10.0), 0.8, rounds=2),
             cb('steel_dark', (-74.0, 0.0, 0.0), (74.0, 1.0, 20.0))]
    for y in (30.0, 75.0, 120.0, 165.0, 205.0):
        parts.append(box(s, (-56.0, y - 3.0, 9.0), (56.0, y + 3.0, 12.0), 0.8, rounds=2))
    for y in (25.0, 110.0, 195.0):
        parts.append(cylinder('steel_dark', (-58.0, y, 12.0), 22.0, 4.0, 16))
    parts += [box('steel_dark', (-14.0, 150.0, 9.0), (14.0, 170.0, 12.5), 0.5, rounds=2),
              cb('recess_dark', (-12.0, 152.0, 12.4), (12.0, 168.0, 12.6)),
              cb('glass_clear', (-12.0, 152.0, 12.6), (12.0, 168.0, 12.8))]
    for k in range(5):
        parts.append(cb('steel_dark', (-12.0 + k * 6.0, 152.0, 12.65), (-11.8 + k * 6.0, 168.0, 12.75)))
    parts += [cylinder('steel_dark', (44.0, 104.0, 10.0), 6.0, 3.2, 16, axis=2),
              box('steel_dark', (30.0, 102.0, 15.0), (46.0, 106.5, 18.0), 1.0, rounds=2),
              cylinder('steel_dark', (44.0, 88.0, 10.0), 3.0, 2.0, 12, axis=2)]
    return parts


def red_lamp():
    """A caged bulkhead lamp with a red glass, lit: a cast base, a domed
    red glass and a wire guard over it, 18 cm across. Back at z 0, faces
    +Z, its bottom on y 0."""
    parts = [cylinder('steel_dark', (0.0, 0.0, 0.0), 4.0, 9.0, 24, axis=2)]
    glass = lathe('lamp_red_bright', [(0, 0.0), (7.0, 0.0), (6.6, 3.0), (5.0, 6.0), (2.6, 7.4), (0, 7.8)], 24, smooth=50.0)
    parts.append(xf(glass, rot('x', 90.0), offset=(0.0, 0.0, 4.0)))
    for k in range(4):
        a = k * 45.0
        arc = arc_path((0.0, 0.0, 4.0), 8.2, 0.0, 180.0, 10, plane='xy')
        arc = np.array([(p[0], 0.0, 4.0 + p[1]) for p in arc])
        parts += tube('steel_dark', (rot('z', a) @ (arc - (0, 0, 4.0)).T).T + (0, 0, 4.0), 0.35, 6)
    return xfs(parts, None, offset=(0.0, 9.0, 0.0))


def pneumatic_station():
    """A pneumatic-tube message station on a wall: a cream despatch unit
    with a hinged chrome mouth, destination buttons and a label strip, a
    wire basket under it with a carrier in it, and the two tubes going up
    into the ceiling (300 cm up). Back at z 0, faces +Z, on the floor."""
    e = 'enamel_cream'
    parts = [box(e, (-22.0, 100.0, 0.0), (22.0, 150.0, 28.0), 2.0, rounds=3),
             cylinder('chrome', (-8.0, 150.0, 14.0), 150.0, 4.5, 20),
             cylinder('chrome', (12.0, 150.0, 10.0), 150.0, 4.5, 20),
             cylinder('chrome', (-8.0, 136.0, 28.0), 3.0, 6.5, 24, axis=2),
             cylinder('recess_dark', (-8.0, 136.0, 30.5), 0.6, 5.0, 24, axis=2),
             box('chrome', (-15.0, 128.0, 30.6), (-1.0, 144.0, 31.8), 2.0, rounds=2)]
    for k in range(8):
        x, y = 6.0 + (k % 4) * 3.6, 140.0 - (k // 4) * 5.0
        parts.append(box('plastic_cream' if k != 2 else 'plastic_red', (x - 1.3, y - 1.3, 27.6), (x + 1.3, y + 1.3, 29.4),
                         0.4, rounds=1))
    parts.append(cb('label_card', (3.0, 124.0, 27.9), (19.0, 129.0, 28.2)))
    parts.append(cylinder('lamp_amber', (16.0, 113.0, 27.8), 0.8, 1.0, 10, axis=2))
    # The basket and a carrier in it.
    for x in np.linspace(-18.0, 18.0, 7):
        parts.append(cb('chrome', (x - 0.2, 72.0, 4.0), (x + 0.2, 84.0, 30.0)))
    for z in np.linspace(4.0, 30.0, 6):
        parts.append(cb('chrome', (-18.0, 72.0, z - 0.2), (18.0, 72.4, z + 0.2)))
    parts += [cb('chrome', (-18.0, 72.0, 0.0), (18.0, 74.0, 4.0)),
              cb('chrome', (-18.0, 83.6, 29.6), (18.0, 84.0, 30.0))]
    carrier = [cylinder('leather_brown', (-12.0, 0.0, 0.0), 24.0, 4.0, 18, axis=0),
               cylinder('chrome', (-13.0, 0.0, 0.0), 2.0, 4.4, 18, axis=0),
               cylinder('chrome', (11.0, 0.0, 0.0), 2.0, 4.4, 18, axis=0)]
    parts += xfs(carrier, rot('y', 12.0), offset=(0.0, 77.0, 16.0))
    for y in (190.0, 250.0):
        parts.append(cb('steel_dark', (-14.0, y, 0.0), (18.0, y + 3.0, 16.0)))
    return parts


def key_phone():
    """A key telephone of the period: a cream push-button set, twelve keys
    on the front slope, a row of six clear line keys across the front (one
    lit), the handset across the cradle. Keys face +Z."""
    a = 'plastic_cream'
    body = box(a, (-13.0, 0.6, -11.0), (13.0, 9.5, 11.0), 3.0, rounds=4, inner=4)

    def slope(v):
        w = np.clip((v[:, 2] + 11.0) / 22.0, 0.0, 1.0)
        v = v.copy()
        v[:, 1] -= 0.25 * np.maximum(v[:, 1] - 1.5, 0.0) * w
        return v
    parts = [deform(body, slope), box('plastic_black', (-12.0, 0.0, -10.0), (12.0, 0.9, 10.0), 0.4, rounds=2)]
    tilt = math.degrees(math.atan(0.35))
    keys = []
    for r in range(4):
        for c in range(3):
            keys.append(box('key_grey' if r < 3 else 'key_dark', (-3.6 + c * 2.6 - 1.0, -0.6, -3.0 + r * 2.3 - 0.9),
                            (-3.6 + c * 2.6 + 1.0, 0.5, -3.0 + r * 2.3 + 0.9), 0.3, rounds=1))
    parts += xfs(keys, rot('x', tilt), offset=(0.0, 7.0, 5.0))
    for k in range(6):
        x = -10.0 + k * 4.0
        parts.append(box('lamp_white' if k == 1 else 'glass_clear', (x - 1.4, 2.0, 10.4), (x + 1.4, 4.4, 11.8), 0.4,
                         rounds=2))
    hp = bezier((-11.0, 11.0, -5.0), (-5.0, 12.6, -5.0), (5.0, 12.6, -5.0), (11.0, 11.0, -5.0), 12)
    parts += sweep(a, hp, squircle(1.0, 1.0, 3.0, 14), up=(0, 0, 1), scale=[(1.4, 2.2)] * 12, caps=True)
    for sx in (-1.0, 1.0):
        parts.append(box(a, (sx * 11.0 - 3.0, 7.0, -8.5), (sx * 11.0 + 3.0, 11.2, -1.5), 1.6, rounds=3))
    return parts



def radiator(length=160.0):
    """A pressed-steel panel radiator under a window, cream, 60 cm high:
    a double panel with its vertical channels, the convector fins showing
    at the top, a valve and a lockshield at the ends, wall brackets. Its
    back 4 cm off the wall at z 0; front +Z; standing 12 cm off the floor
    on its pipes."""
    e = 'enamel_cream'
    L = length / 2.0
    parts = []
    for z0 in (4.0, 9.0):
        parts.append(box(e, (-L, 12.0, z0), (L, 72.0, z0 + 2.2), 0.8, rounds=2))
        for x in np.arange(-L + 3.0, L - 2.0, 3.4):
            parts.append(cb(e, (x - 0.6, 13.0, z0 + 2.1), (x + 0.6, 71.0, z0 + 2.6)))
    parts.append(cb('recess_dark', (-L + 1.0, 71.5, 6.2), (L - 1.0, 71.9, 9.0)))
    for x in np.arange(-L + 2.0, L - 1.0, 1.6):
        parts.append(cb(e, (x - 0.1, 66.0, 6.2), (x + 0.1, 71.9, 9.0)))
    for sx in (-1.0, 1.0):
        x = sx * (L + 4.0)
        parts += [cylinder('chrome', (x, 0.0, 8.0), 20.0, 1.1, 10),
                  cylinder('chrome', (sx * L, 18.0, 8.0), sx * 4.0, 1.6, 12, axis=0) if sx > 0 else
                  cylinder('chrome', (x, 18.0, 8.0), 4.0, 1.6, 12, axis=0),
                  cylinder('plastic_cream' if sx < 0 else 'plastic_black', (x, 20.0, 8.0), 5.0, 2.0, 14)]
        parts.append(cb('steel_dark', (sx * (L - 20.0) - 2.0, 60.0, 0.0), (sx * (L - 20.0) + 2.0, 64.0, 4.0)))
    return parts


def binder_shelf(seed=0):
    """A wall shelf 120 cm of manuals and ring binders: two steel brackets,
    a teak board, lever-arch files and ring binders in the colours of the
    time with label spines, a few manuals. Back at z 0, faces +Z, the
    brackets' feet on y 0 and the board's underside 18 cm up."""
    rng = np.random.default_rng(60 + seed)
    parts = [cb('teak', (-60.0, 0.0, 0.0), (60.0, 2.0, 26.0))]
    for x in (-44.0, 44.0):
        parts += [cb('steel_dark', (x - 1.0, -18.0, 0.0), (x + 1.0, 0.0, 1.5)),
                  cb('steel_dark', (x - 1.0, -1.5, 0.0), (x + 1.0, 0.0, 24.0))]
    mats = ('boxfile_marble', 'book_red', 'book_blue', 'book_black', 'enamel_orange', 'plastic_avocado',
            'book_cream', 'boxfile_red', 'fabric_mustard')
    x = -58.0
    while x < 56.0:
        if rng.random() < 0.08:
            x += rng.uniform(4.0, 10.0)
            continue
        mat = mats[int(rng.integers(0, len(mats)))]
        t = rng.uniform(4.0, 8.0) if rng.random() < 0.7 else rng.uniform(1.5, 3.0)
        h = rng.uniform(28.0, 32.0) if t > 3.5 else rng.uniform(22.0, 28.0)
        if x + t > 58.0:
            break
        lean = 0.0 if rng.random() < 0.85 else rng.uniform(-8.0, 8.0)
        b = [cb(mat, (x, 2.0, 2.0), (x + t - 0.2, 2.0 + h, 25.0))]
        if t > 3.5:
            b.append(cb('label_card', (x + 0.8, 2.0 + h * 0.55, 25.0), (x + t - 1.0, 2.0 + h * 0.8, 25.1)))
            b.append(cylinder('chrome', (x + t / 2.0, 2.0 + h * 0.2, 25.0), 0.2, 0.9, 10, axis=2))
        parts += xfs(b, rot('z', lean), pivot=(x, 2.0, 0.0))
        x += t
    return xfs(parts, None, offset=(0.0, 18.0, 0.0))

MODELS.update({
    'Dome_Pendant_70s_White.obj': (dome_pendant_white, 'White enamel dome pendant on a 40 cm rod, lamp lit; hangs -Y.'),
    'I_Beam_70s.obj': (i_beam, 'Dark steel I-beam 300 cm with round lightening holes, along X; hangs -Y.'),
    'Pipe_Run_70s.obj': (pipe_run, 'Orange-painted and lagged pipes on hangers, 300 cm along X, a valve; hangs -Y.'),
    'Duct_Run_70s.obj': (duct_run, 'Galvanised duct 60x40 cm, 300 cm along X, on rod hangers; hangs -Y.'),
    'Vent_Unit_70s.obj': (vent_unit, 'Hanging grey-green ventilation unit with louvred front; hangs -Y.'),
    'Louvre_Vent_70s.obj': (louvre_vent, 'Cream louvred wall vent 60x30 cm, back at z=0, faces +Z.'),
    'Computer_Cabinet_70s.obj': (computer_cabinet, 'Freestanding computer cabinet, amber scope, lamp field, teal doors.'),
    'Computer_Cabinet_70s_Scope.obj': ((lambda: computer_cabinet(1)),
                                       'Freestanding computer cabinet with a round green scope and lamp fields.'),
    'Tape_Drive_70s.obj': (tape_drive, 'Tape drive cabinet: two reels behind smoked glass, teal doors.'),
    'Monitor_Bank_70s.obj': (monitor_bank, 'Six small security monitors in a steel frame with a switcher, front +Z.'),
    'Keycard_Reader_70s.obj': (keycard_reader, 'Beige card reader with a slot and lamps; back at z=0, faces +Z.'),
    'Blast_Door_70s.obj': (blast_door, 'Heavy ribbed steel door in a deep frame, shut; back at z=0, faces +Z.'),
    'Red_Lamp_70s.obj': (red_lamp, 'Caged bulkhead lamp, red glass lit; back at z=0, faces +Z.'),
    'Pneumatic_Station_70s.obj': (pneumatic_station, 'Pneumatic-tube message station with basket and carrier, tubes up.'),
    'Radiator_70s.obj': (radiator, 'Cream double panel radiator 160 cm under a window, back 4 cm off z=0, front +Z.'),
    'Binder_Shelf_70s.obj': (binder_shelf, 'Wall shelf 120 cm of ring binders and manuals, back at z=0, faces +Z.'),
    'Binder_Shelf_70s_B.obj': ((lambda: binder_shelf(1)), 'Wall shelf 120 cm of other binders, back at z=0.'),
    'Key_Phone_70s.obj': (key_phone, 'Cream push-button key telephone with six line keys, keys face +Z.'),
})


# --- blackboards, ceiling panels, the forgotten office and the clutter ---------

MATERIALS.update({
    'chalk_notes': ((0.80, 0.80, 0.78), (0.1, 0.1, 0.1), 10.0, 0.92, 0.0, ('d 1.0', 'map_Kd chalk_notes.png')),
    'chalk_tally': ((0.80, 0.80, 0.78), (0.1, 0.1, 0.1), 10.0, 0.92, 0.0, ('d 1.0', 'map_Kd chalk_tally.png')),
    'chalk_white': ((0.93, 0.92, 0.88), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0),
    'chalk_yellow': ((0.93, 0.84, 0.48), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0),
    'felt_grey': ((0.36, 0.35, 0.33), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0),
    'oak_frame': ((0.52, 0.36, 0.20), (0.4, 0.4, 0.4), 120.0, 0.36, 0.0),
    'flip_sheet': ((0.95, 0.94, 0.90), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd flipchart_plans.png')),
    'photo_woodland': ((0.95, 0.95, 0.93), (0.6, 0.6, 0.6), 300.0, 0.20, 0.0,
                       ('d 1.0', 'map_Kd photo_woodland.png')),
    'steel_lightgrey': ((0.58, 0.59, 0.58), (0.5, 0.5, 0.5), 140.0, 0.34, 0.3),
    'manila': ((0.86, 0.74, 0.50), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'folder_green': ((0.42, 0.56, 0.38), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'boxfile_yellow': ((0.86, 0.68, 0.10), (0.3, 0.3, 0.3), 60.0, 0.45, 0.0),
    'plastic_yellow': ((0.92, 0.72, 0.06), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_orange_shell': ((0.84, 0.40, 0.10), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'mop_head': ((0.78, 0.74, 0.64), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0),
    'mirror': ((0.80, 0.82, 0.82), (1.0, 1.0, 1.0), 900.0, 0.02, 1.0),
    'brass': ((0.70, 0.52, 0.22), (0.9, 0.8, 0.5), 300.0, 0.25, 1.0),
    'umbrella_navy': ((0.08, 0.10, 0.20), (0.2, 0.2, 0.2), 30.0, 0.60, 0.0),
    'umbrella_black': ((0.03, 0.03, 0.03), (0.2, 0.2, 0.2), 30.0, 0.60, 0.0),
    'cardigan_brown': ((0.40, 0.26, 0.14), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0),
    'towel_check': ((0.80, 0.30, 0.22), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0),
})


def ground(parts):
    """*parts* moved up so their lowest point stands on y 0."""
    lo = min(float(p.v[:, 1].min()) for p in parts)
    return xfs(parts, None, offset=(0.0, -lo + 0.05, 0.0))


def blackboard(w=180.0, h=120.0, picture='chalk_notes', y0=6.0, seed=0):
    """A wall blackboard: green-black slate (*picture*, chalk on it) in a
    plain oak frame, a chalk ledge along the foot with sticks of chalk, a
    stub of yellow and a felt duster. Back at z = 0, the ledge's bracket
    feet on y 0; faces +Z."""
    rng = np.random.default_rng(seed)
    parts = [box('steel_dark', (-w / 2.0 + 1.0, y0 + 1.0, 0.0), (w / 2.0 - 1.0, y0 + h - 1.0, 1.4), 0.3, rounds=1),
             textured_quad(picture, (-w / 2.0 + 2.5, y0 + 2.5, 1.45), (w - 5.0, 0, 0), (0, h - 5.0, 0),
                           steps=(max(1, int(w / 60)), 2))]
    loop = rounded_loop(w / 2.0 - 1.6, h / 2.0 - 1.6, 0.6, 2)
    path = [(a, y0 + h / 2.0 + b, 1.6) for a, b in loop]
    parts += sweep('oak_frame', path, rrect(2.4, 1.6, 0.4, 2), up=(0, 0, 1), closed=True)
    parts += [box('oak_frame', (-w / 2.0 + 4.0, y0 - 1.0, 0.0), (w / 2.0 - 4.0, y0 + 0.8, 7.5), 0.4, rounds=2),
              box('oak_frame', (-w / 2.0 + 4.0, y0 - 1.0, 6.6), (w / 2.0 - 4.0, y0 + 2.0, 7.8), 0.4, rounds=2)]
    for x in (-w / 2.0 + 8.0, w / 2.0 - 10.0):
        parts.append(box('oak_frame', (x, 0.0, 0.0), (x + 2.0, y0, 5.5), 0.4, rounds=2))
    for k in range(4 + int(rng.integers(0, 3))):
        x = rng.uniform(-w / 2.0 + 14.0, w / 2.0 - 14.0)
        length = rng.uniform(3.0, 8.0)
        mat = 'chalk_yellow' if k == 2 else 'chalk_white'
        stick = cylinder(mat, (0.0, 0.0, 0.0), length, 0.55, 10, axis=0)
        parts.append(xf(stick, rot('y', rng.uniform(-25, 25)), offset=(x, y0 + 1.4, 3.5)))
    # The duster: a wooden back on a grey felt pad.
    dx = rng.uniform(-w / 2.0 + 20.0, -10.0)
    parts += [box('felt_grey', (dx, y0 + 0.8, 1.4), (dx + 15.0, y0 + 2.2, 6.2), 0.4, rounds=2),
              box('oak_frame', (dx + 0.6, y0 + 2.2, 1.8), (dx + 14.4, y0 + 4.6, 5.8), 0.8, rounds=2)]
    # Chalk dust along the ledge.
    parts.append(cb('chalk_white', (-w / 2.0 + 6.0, y0 + 0.81, 0.8), (w / 2.0 - 6.0, y0 + 0.86, 6.0)))
    return parts


def panel_light(w=60.0, d=60.0, lit=True):
    """A big square (or oblong) surface panel: a satin aluminium frame
    round an opal acrylic diffuser, held a little off the ceiling on four
    exposed standoff bolts. Hangs -Y from y 0."""
    lens = 'diffuser_lit' if lit else 'diffuser_off'
    hw, hd = w / 2.0, d / 2.0
    drop = 4.0
    parts = []
    for sx in (-1, 1):
        for sz in (-1, 1):
            x, z = sx * (hw - 6.0), sz * (hd - 6.0)
            parts.append(cylinder('aluminium_satin', (x, -drop - 0.5, z), drop + 0.5, 0.9, 12))
            parts.append(cylinder('chrome', (x, -drop - 0.9, z), 0.6, 1.6, 12))
            parts.append(cylinder('aluminium_satin', (x, -0.6, z), 0.6, 2.2, 12))
    t = 7.0
    parts += [box('aluminium_satin', (-hw, -drop - t, -hd), (hw, -drop - t + 1.6, hd), 0.5, rounds=2)]
    # The frame round the edge, a step down to the lens.
    for lo, hi in (((-hw, -drop - t - 0.6, -hd), (hw, -drop, -hd + 3.0)),
                   ((-hw, -drop - t - 0.6, hd - 3.0), (hw, -drop, hd)),
                   ((-hw, -drop - t - 0.6, -hd), (-hw + 3.0, -drop, hd)),
                   ((hw - 3.0, -drop - t - 0.6, -hd), (hw, -drop, hd))):
        parts.append(box('aluminium_satin', lo, hi, 0.5, rounds=2))
    parts.append(cb(lens, (-hw + 2.8, -drop - t - 0.3, -hd + 2.8), (hw - 2.8, -drop - t + 1.0, hd - 2.8)))
    if not lit:
        for x in np.linspace(-hw + 10.0, hw - 10.0, 3):
            parts.append(cb('recess_dark', (x - 1.4, -drop - t - 0.34, -hd + 6.0), (x + 1.4, -drop - t - 0.31, hd - 6.0)))
    return parts


def _cabinet_drawer(parts, g, x0, x1, y0, y1, zf, out, rng, depth=56.0, folder=False):
    """One drawer of a cabinet, *out* pulled out from the front *zf*: the
    front with its handle and card, and when open the drawer's sides and
    the tops of the suspension files in it."""
    z = zf + out
    parts.append(box(g, (x0, y0, z - 1.6), (x1, y1, z), 0.5, rounds=2))
    yc = y1 - 9.0
    parts += [cb('chrome', (-7.0, yc - 1.0, z), (7.0, yc + 1.0, z + 2.2)),
              cb('chrome', (-4.5, yc + 3.0, z), (4.5, yc + 6.4, z + 0.3)),
              cb('label_card', (-4.0, yc + 3.4, z + 0.3), (4.0, yc + 6.0, z + 0.4))]
    if out < 4.0:
        return
    top = y1 - 3.0
    parts += [cb(g, (x0 + 0.5, y0 + 1.0, z - out - 1.6), (x0 + 1.2, top, z - 1.6)),
              cb(g, (x1 - 1.2, y0 + 1.0, z - out - 1.6), (x1 - 0.5, top, z - 1.6)),
              cb(g, (x0 + 0.5, y0 + 1.0, z - out - 1.6), (x1 - 0.5, y0 + 1.6, z - 1.6)),
              cb('recess_dark', (x0 + 1.2, y0 + 1.6, z - out - 1.6), (x1 - 1.2, top - 6.0, z - 1.6))]
    zz = z - 3.0
    while zz > z - out - 1.0:
        mat = ('manila', 'folder_green', 'manila', 'paper_white')[int(rng.integers(0, 4))]
        hgt = top - 2.0 + rng.uniform(-1.5, 1.5)
        parts.append(cb(mat, (x0 + 2.0, y0 + 2.0, zz - 0.5), (x1 - 2.0, hgt, zz)))
        if rng.random() < 0.4:
            tx = rng.uniform(x0 + 4.0, x1 - 10.0)
            parts.append(cb('label_card', (tx, hgt, zz - 0.4), (tx + 6.0, hgt + 1.6, zz)))
        zz -= rng.uniform(1.2, 3.0)
    if folder:
        f = cb('manila', (-14.0, 0.0, -0.3), (14.0, 26.0, 0.3))
        parts.append(xf(f, rot('x', -28.0) @ rot('z', rng.uniform(-8, 8)),
                        offset=(rng.uniform(-4, 4), top - 8.0, z - out * 0.4)))


def filing_cabinet_open(drawers=4, seed=0, colour='steel_cabinet', height=132.0):
    """A steel filing cabinet with drawers pulled out to different amounts,
    files in them, a folder half out of one. Front +Z."""
    rng = np.random.default_rng(seed)
    w, h, d = 47.0, height, 62.0
    g = colour
    parts = [box(g, (-w / 2.0, 2.0, -d / 2.0), (w / 2.0, h, d / 2.0 - 1.4), 0.6, rounds=2),
             cb('recess_dark', (-w / 2.0 + 1.0, 0.0, -d / 2.0 + 1.0), (w / 2.0 - 1.0, 2.0, d / 2.0 - 3.0))]
    pitch = (h - 4.0) / drawers
    outs = [0.0] * drawers
    for k in rng.choice(drawers, size=max(1, drawers // 2), replace=False):
        outs[k] = float(rng.choice([8.0, 14.0, 22.0, 34.0, 44.0]))
    if drawers > 1 and max(outs[:drawers - 1]) < 6.0:
        outs[1] = 26.0
    fold = int(np.argmax(outs))
    for k in range(drawers):
        y0, y1 = 3.0 + k * pitch, 3.0 + (k + 1) * pitch - 0.8
        _cabinet_drawer(parts, g, -w / 2.0 + 0.6, w / 2.0 - 0.6, y0, y1, d / 2.0, outs[k], rng, folder=k == fold)
    parts.append(cylinder('chrome', (w / 2.0 - 5.0, h - 6.0, d / 2.0 - 1.0), 1.6, 1.2, 14, axis=2))
    return parts


def filing_bank_open(seed=0):
    """Four cabinets back to back with four more (eight), 4- and 5-drawer
    mixed, drawers out here and there. 188 x 124 cm on the floor."""
    parts = []
    for k in range(4):
        x = -70.5 + k * 47.0
        five = (k + seed) % 3 == 1
        cab = filing_cabinet_open(5 if five else 4, seed * 10 + k, 'steel_lightgrey' if five else 'steel_cabinet',
                                  160.0 if five else 132.0)
        parts += xfs(cab, None, offset=(x, 0.0, 31.0))
        cab = filing_cabinet_open(4, seed * 10 + k + 5)
        parts += xfs(cab, rot('y', 180.0), offset=(x, 0.0, -31.0))
    return parts


def archive_box(lid=True, label=True):
    """A buff archive box 40 x 26 x 32 cm with a lid over it, hand holes
    and a white label on the end (+Z)."""
    w, h, d = 26.0, 26.0, 40.0
    parts = [box('cardboard', (-w / 2.0, 0.0, -d / 2.0), (w / 2.0, h - 1.0, d / 2.0), 0.4, rounds=2)]
    if lid:
        parts.append(box('cardboard', (-w / 2.0 - 0.5, h - 6.0, -d / 2.0 - 0.5), (w / 2.0 + 0.5, h, d / 2.0 + 0.5),
                         0.4, rounds=2))
    else:
        parts.append(cb('recess_dark', (-w / 2.0 + 0.6, h - 1.2, -d / 2.0 + 0.6), (w / 2.0 - 0.6, h - 0.9, d / 2.0 - 0.6)))
    for s in (-1, 1):
        parts.append(cb('recess_dark', (-5.0, h - 10.0, s * d / 2.0 - 0.1), (5.0, h - 7.5, s * d / 2.0 + 0.1)))
    if label:
        parts.append(cb('label_card', (-8.0, 6.0, d / 2.0), (8.0, 14.0, d / 2.0 + 0.15)))
        parts += [cb('book_black', (-6.0, 11.0 - k * 2.2, d / 2.0 + 0.15), (6.0 - k * 2.5, 11.6 - k * 2.2, d / 2.0 + 0.2))
                  for k in range(3)]
    return parts


def archive_stack(seed=0, mug=False):
    """Archive boxes stacked three and two, a little askew, and on top
    (with *mug*) a mug left there."""
    rng = np.random.default_rng(seed)
    parts = []
    for col, n in enumerate((3, 2)):
        for k in range(n):
            b = archive_box(lid=True, label=k != 1)
            parts += xfs(b, rot('y', rng.uniform(-5, 5)), offset=(col * 28.0 - 14.0, k * 26.0, rng.uniform(-2, 2)))
    if mug:
        parts += [cylinder('vinyl_orange', (-14.0, 78.0, 4.0), 9.5, 4.0, 20),
                  cylinder('recess_dark', (-14.0, 87.0, 4.0), 0.6, 3.4, 20)]
        parts += tube('vinyl_orange', [(-10.2, 85.0, 4.0), (-7.4, 83.0, 4.0), (-10.2, 80.0, 4.0)], 0.6, 8)
    return parts


def archive_box_tipped(seed=4):
    """An archive box dropped on its side, the lid off beside it, its
    papers spilled out across the floor in front (+Z)."""
    rng = np.random.default_rng(seed)
    parts = xfs(ground(xfs(archive_box(lid=False), rot('x', 90.0))), None, offset=(0.0, 0.0, -8.0))
    parts += xfs([box('cardboard', (-13.5, 0.0, -20.5), (13.5, 6.0, 20.5), 0.4, rounds=2)],
                 rot('y', 32.0) @ rot('z', 180.0), offset=(40.0, 6.0, 10.0))
    for k in range(26):
        mat = ('paper_white', 'paper_white', 'manila', 'paper_yellow', 'paper_pink')[k % 5]
        x, z = rng.normal(0.0, 22.0), 18.0 + abs(rng.normal(0.0, 30.0))
        sheet = cb(mat, (-10.5, 0.0, -14.8), (10.5, 0.12, 14.8))
        parts.append(xf(sheet, rot('y', rng.uniform(0, 180)), offset=(x, 0.05 + k * 0.13, z)))
    return parts


def box_file(colour='boxfile_yellow'):
    """A lever-arch box file standing on its foot: 35 x 28 x 8 cm, a
    marbled-board yellow, the finger hole and the label on its spine
    (+Z)."""
    w, h, d = 8.0, 35.0, 28.0
    parts = [box(colour, (-w / 2.0, 0.0, -d / 2.0), (w / 2.0, h, d / 2.0), 0.3, rounds=2),
             cb('label_card', (-3.0, 18.0, d / 2.0), (3.0, 30.0, d / 2.0 + 0.1)),
             cylinder('recess_dark', (0.0, 9.0, d / 2.0 - 0.5), 0.7, 1.8, 16, axis=2),
             cylinder('chrome', (0.0, 9.0, d / 2.0 + 0.1), 0.2, 2.1, 16, axis=2)]
    return parts


def box_files_row(seed=0):
    """Five box files leaning on each other along X, mostly yellow."""
    rng = np.random.default_rng(seed)
    parts = []
    for k in range(5):
        c = ('boxfile_yellow', 'boxfile_yellow', 'boxfile_marble', 'boxfile_yellow', 'boxfile_red')[(k + seed) % 5]
        lean = 0.0 if k < 4 else 14.0
        parts += xfs(box_file(c), rot('z', -lean), offset=(k * 8.4 + (3.0 if lean else 0.0), 0.0, rng.uniform(-1, 1)))
    return ground(parts)


def waiting_chairs(n=4):
    """A row of linked waiting chairs: moulded orange shells on a chrome
    beam, two T legs with glides, a shared arm between each. Seats face
    +Z, the row along X, 54 cm a seat."""
    pitch = 54.0
    L = (n - 1) * pitch / 2.0
    parts = [box('chrome', (-L - 22.0, 34.0, -4.0), (L + 22.0, 38.0, 0.0), 1.0, rounds=2)]
    for x in (-L - 6.0, L + 6.0):
        parts += [box('chrome', (x - 1.5, 2.0, -2.0), (x + 1.5, 36.0, 1.0), 0.6, rounds=2),
                  box('chrome', (x - 1.5, 0.0, -24.0), (x + 1.5, 3.0, 24.0), 0.6, rounds=2)]
        for z in (-22.0, 22.0):
            parts.append(cylinder('rubber_black', (x, 0.0, z), 1.2, 2.2, 12))
    for k in range(n):
        x = -L + k * pitch
        P = []
        for t in np.linspace(0.0, 1.0, 9):
            row = []
            for s in np.linspace(-1.0, 1.0, 9):
                sx = s * 23.0
                curl = 2.5 * s * s
                if t < 0.5:
                    u = t / 0.5
                    row.append((x + sx, 43.0 + curl + 2.0 * u, 22.0 - 42.0 * u))
                else:
                    u = (t - 0.5) / 0.5
                    row.append((x + sx * (1.0 - 0.08 * u), 45.0 + curl + 38.0 * u, -20.0 - 6.0 * u))
            P.append(row)
        parts += surface('plastic_orange_shell', np.array(P).transpose(1, 0, 2), double=True, gap=1.0)
        parts.append(box('chrome', (x - 8.0, 38.0, -8.0), (x + 8.0, 42.0, 6.0), 0.8, rounds=2))
        if k < n - 1:
            ax = x + pitch / 2.0
            parts += [box('chrome', (ax - 1.0, 38.0, 4.0), (ax + 1.0, 62.0, 6.0), 0.5, rounds=2),
                      box('plastic_black', (ax - 2.5, 62.0, -14.0), (ax + 2.5, 64.5, 8.0), 1.0, rounds=2)]
    return parts


def flip_chart(seed=0):
    """A flip chart on a steel tripod easel: a pad of 70 x 100 cm sheets,
    the top one covered in frantic plans with a gold star, two used sheets
    flipped back over the top. Faces +Z, leaning back a little."""
    rng = np.random.default_rng(seed)
    parts = []
    tilt = 8.0
    for x in (-34.0, 34.0):
        parts += tube('steel_dark', [(x, 0.0, 10.0), (x * 0.9, 180.0, -6.0)], 1.2, 10)
    parts += tube('steel_dark', [(0.0, 0.0, -60.0), (0.0, 170.0, -8.0)], 1.2, 10)
    board = [box('enamel_white', (-37.0, 70.0, -1.4), (37.0, 176.0, 0.0), 0.4, rounds=2),
             box('steel_dark', (-38.0, 68.0, -2.0), (38.0, 71.0, 4.0), 0.5, rounds=2),
             box('steel_dark', (-38.0, 174.0, -2.0), (38.0, 178.0, 1.2), 0.5, rounds=2)]
    board.append(cb('paper_white', (-35.0, 72.0, 0.0), (35.0, 174.0, 1.0)))
    board.append(textured_quad('flip_sheet', (-35.0, 72.0, 1.05), (70.0, 0, 0), (0, 102.0, 0)))
    # Two sheets flipped back over the top.
    for k in range(2):
        pts = []
        for t in np.linspace(0.0, 1.0, 8):
            a = math.pi * t
            pts.append([(x, 174.0 + 4.0 * math.sin(a) + 0.8 * k, 1.0 - 4.0 * (1.0 - math.cos(a)) - 0.6 * k)
                        for x in (-35.0, 0.0, 35.0)])
        tail = [[(x, 174.0 - 60.0 * u - 2.0 * k, -7.0 - 0.6 * k - 2.0 * u) for x in (-35.0, 0.0, 35.0)]
                for u in np.linspace(0.1, 1.0, 5)]
        parts += surface('paper_white', np.array(pts + tail).transpose(1, 0, 2), double=True, gap=0.1)
    parts += xfs(board, rot('x', -tilt), pivot=(0.0, 68.0, 0.0))
    # Felt pens on the tray.
    for k in range(3):
        parts.append(cylinder(('plastic_red', 'plastic_black', 'enamel_bluegrey')[k],
                              (-20.0 + k * 9.0, 70.4, 1.5), 12.0, 0.8, 10, axis=0))
    return ground(parts)


def desk_lamp(lit=False):
    """A sprung, jointed desk lamp in cream enamel: a weighted round base,
    two arms and a conical shade, angled down over the work to +Z."""
    c = 'enamel_white'
    parts = [lathe(c, [(0, 0.0), (9.0, 0.0), (9.5, 1.0), (9.0, 3.0), (2.0, 4.0), (0, 4.0)], 32)]
    j1 = np.array([0.0, 4.0, 0.0])
    j2 = np.array([0.0, 38.0, -8.0])
    j3 = np.array([0.0, 52.0, 18.0])
    for a, b in ((j1, j2), (j2, j3)):
        for s in (-1.2, 1.2):
            parts += tube('steel_dark', [a + (s, 0, 0), b + (s, 0, 0)], 0.45, 8)
        parts += tube('chrome', [a + (0, 2.0, 0) + (b - a) * 0.2, b - (b - a) * 0.3], 0.35, 6)
    for j in (j2, j3):
        parts.append(cylinder('steel_dark', j - (2.0, 0, 0), 4.0, 1.4, 12, axis=0))
    shade = lathe(c, [(1.6, 0.0), (2.2, -2.0), (5.0, -6.0), (8.5, -13.0), (8.8, -14.0), (8.2, -14.0),
                      (4.6, -6.2), (1.6, -1.4)], 32)
    parts.append(xf(shade, rot('x', 50.0), offset=tuple(j3 + (0.0, 1.0, 2.0))))
    parts.append(sphere('bulb_lit' if lit else 'enamel_white', tuple(j3 + (0.0, -6.0, 7.0)), 3.0, 8, 14))
    return parts


def mop_bucket():
    """A yellow mop bucket on castors with a wringer on one end and the
    mop standing in it, its handle leaning on the wringer."""
    parts = [lathe('plastic_yellow', [(0, 4.0), (16.0, 4.0), (18.0, 30.0), (18.6, 31.0), (17.6, 31.0),
                                      (15.4, 5.2), (0, 5.2)], 32)]
    parts = xfs(parts, np.diag([1.4, 1.0, 1.0]))
    parts.append(cb('recess_dark', (-22.0, 24.0, -14.0), (22.0, 24.2, 14.0)))
    for x in (-18.0, 18.0):
        for z in (-12.0, 12.0):
            parts += [cylinder('plastic_black', (x, 0.0, z), 4.0, 2.0, 12), cylinder('steel_dark', (x, 3.6, z), 1.0, 2.6, 12)]
    parts += [box('plastic_yellow', (12.0, 26.0, -12.0), (26.0, 50.0, 12.0), 1.5, rounds=2),
              box('plastic_black', (14.0, 46.0, -10.0), (24.0, 49.0, 10.0), 0.8, rounds=2)]
    parts += tube('plastic_yellow', [(26.0, 48.0, 0.0), (40.0, 62.0, 0.0), (44.0, 76.0, 0.0)], 1.2, 10)
    parts += tube('steel_dark', [(-6.0, 8.0, 2.0), (2.0, 140.0, -4.0)], 1.3, 10)
    for k in range(14):
        a = k * 2.0 * math.pi / 14.0
        parts += tube('mop_head', [(-6.0, 14.0, 2.0), (-6.0 + 9.0 * math.cos(a), 6.0, 2.0 + 9.0 * math.sin(a))], 1.0, 6)
    return parts


def clock_at(hours=10.0, minutes=10.0, seconds=35.0):
    """The wall clock (:func:`wall_clock`) showing *hours*:*minutes*."""
    parts = wall_clock()
    # wall_clock's last pieces: hour, minute, second hands, boss, glass.
    hands = parts[-5:-2]
    body = parts[:-5] + parts[-2:]
    cy, face_z = 15.0, 1.65
    a_h = (hours % 12 + minutes / 60.0) * 30.0
    a_m = minutes * 6.0
    a_s = seconds * 6.0
    out = list(body)
    for ang, length, width, z in ((a_h, 7.8, 0.75, 0.15), (a_m, 11.4, 0.55, 0.3)):
        hand = box('plastic_black', (-width / 2.0, -1.6, 0.0), (width / 2.0, length, 0.12), 0.05, rounds=1)
        out.append(xf(hand, rot('z', -ang), offset=(0.0, cy, face_z + z)))
    sec = box('plastic_red', (-0.12, -3.0, 0.0), (0.12, 12.0, 0.08), 0.03, rounds=1)
    out.append(xf(sec, rot('z', -a_s), offset=(0.0, cy, face_z + 0.5)))
    del hands
    return out


def clock_fallen():
    """The clock come off its nail: face up on the floor, propped on its
    rim at a slant against nothing much, the glass cracked across."""
    parts = xfs(clock_at(3.0, 47.0, 12.0), rot('x', -78.0) @ rot('z', 14.0))
    parts = ground(parts)
    parts.append(xf(cb('glass_clear', (-12.0, -0.05, -0.2), (12.0, 0.05, 0.2)), rot('y', 30.0),
                    offset=(0.0, 4.6, 0.0)))
    return parts


def leaning_frame(mirror=False):
    """A big frame taken off the wall and stood on the floor against it:
    a woodland path in a white mount (or, *mirror*, a looking glass) in a
    thin dark frame, 60 x 80 cm, its top against the wall (z = 0) and its
    foot 14 cm out. Faces +Z."""
    w, h = 60.0, 80.0
    face = ([cb('mirror', (-w / 2.0 + 3.0, 3.0, 1.0), (w / 2.0 - 3.0, h - 3.0, 1.3))] if mirror else
            [textured_quad('photo_woodland', (-w / 2.0 + 3.0, 3.0, 1.3), (w - 6.0, 0, 0), (0, h - 6.0, 0)),
             cb('glass_clear', (-w / 2.0 + 3.0, 3.0, 1.5), (w / 2.0 - 3.0, h - 3.0, 1.6))])
    parts = [box('wood_desk_dark', (-w / 2.0, 0.0, 0.0), (w / 2.0, h, 1.0), 0.3, rounds=2)]
    loop = rounded_loop(w / 2.0 - 1.5, h / 2.0 - 1.5, 0.4, 2)
    parts += sweep('wood_desk_dark', [(a, h / 2.0 + b, 1.2) for a, b in loop], rrect(1.5, 1.3, 0.3, 2),
                   up=(0, 0, 1), closed=True)
    parts += face
    lean = math.degrees(math.asin(14.0 / h))
    parts = xfs(parts, rot('x', -lean), offset=(0.0, 0.0, 14.0))
    return ground(parts)


def partition_leaning():
    """A spare screen panel stood against the wall, out of use: oatmeal
    fabric over a yellow kick panel, aluminium edge, 100 x 150 cm, leaning
    with its foot out 16 cm. Faces +Z."""
    w, h = 100.0, 150.0
    parts = [box('aluminium_satin', (-w / 2.0, 0.0, -2.5), (w / 2.0, h, 2.5), 0.8, rounds=2),
             cb('fabric_oatmeal', (-w / 2.0 + 2.0, 22.0, 2.5), (w / 2.0 - 2.0, h - 2.0, 2.6)),
             cb('fabric_oatmeal', (-w / 2.0 + 2.0, 22.0, -2.6), (w / 2.0 - 2.0, h - 2.0, -2.5)),
             cb('plastic_yellow', (-w / 2.0 + 2.0, 2.0, 2.5), (w / 2.0 - 2.0, 20.0, 2.8)),
             cb('plastic_yellow', (-w / 2.0 + 2.0, 2.0, -2.8), (w / 2.0 - 2.0, 20.0, -2.5))]
    for x in (-w / 2.0 + 8.0, w / 2.0 - 8.0):
        parts.append(cylinder('aluminium_satin', (x, -6.0, 0.0), 6.0, 1.5, 12))
    lean = math.degrees(math.asin(16.0 / h))
    parts = xfs(parts, rot('x', -lean), offset=(0.0, 6.0, 19.0))
    return ground(parts)


def smoke_detector():
    """A ceiling smoke detector: a cream disc with vents and a red lamp.
    Hangs -Y from y 0."""
    parts = [lathe('plastic_offwhite', [(0, 0.0), (7.5, 0.0), (7.5, -2.0), (6.8, -3.6), (4.0, -4.2), (0, -4.2)], 32)]
    for k in range(12):
        a = k * 30.0
        parts.append(xf(cb('recess_dark', (5.0, -3.2, -0.4), (7.0, -2.0, 0.4)), rot('y', a)))
    parts.append(sphere('lamp_red', (2.5, -4.2, 0.0), 0.5, 6, 8))
    return parts


def sprinkler():
    """A brass ceiling sprinkler head with its glass bulb and deflector.
    Hangs -Y from y 0."""
    parts = [lathe('enamel_white', [(0, 0.0), (4.0, 0.0), (4.0, -0.6), (1.2, -1.2), (0, -1.2)], 24),
             cylinder('brass', (0.0, -3.0, 0.0), 2.0, 1.0, 16),
             cylinder('lamp_red', (0.0, -5.0, 0.0), 2.0, 0.35, 10)]
    parts += tube('brass', [(-1.0, -2.8, 0.0), (-1.2, -5.6, 0.0), (0.0, -6.0, 0.0), (1.2, -5.6, 0.0), (1.0, -2.8, 0.0)],
                  0.25, 6, caps=True)
    parts.append(lathe('brass', [(0, -6.0), (2.2, -6.0), (2.2, -6.3), (0, -6.3)], 24))
    return parts


def emergency_light():
    """A wall emergency light: a white box with an opal lens and a little
    green charge lamp. Back at z = 0, faces +Z."""
    return [box('plastic_offwhite', (-16.0, 0.0, 0.0), (16.0, 10.0, 6.0), 1.2, rounds=2),
            box('diffuser_off', (-14.0, 1.4, 5.0), (14.0, 8.6, 7.2), 1.2, rounds=2),
            sphere('lamp_green', (12.0, 1.0, 6.2), 0.5, 6, 8),
            cb('label_card', (-6.0, 8.8, 6.0), (6.0, 9.6, 6.1))]


def thermostat():
    """A room thermostat: a cream case, a ring dial, a little window with
    a needle. Back at z = 0, faces +Z, 5 cm up."""
    return [box('plastic_offwhite', (-4.5, 0.0, 0.0), (4.5, 12.0, 3.0), 0.8, rounds=3),
            xf(lathe('plastic_beige', [(0, 0.0), (3.2, 0.0), (3.3, 0.6), (3.0, 1.2), (0, 1.2)], 32), rot('x', 90.0),
               offset=(0.0, 7.5, 3.0)),
            cb('glass_clear', (-2.5, 1.5, 3.0), (2.5, 3.5, 3.1)),
            cb('plastic_red', (-0.1, 1.6, 2.9), (0.1, 3.2, 2.95))]


def umbrella_stand():
    """A chrome umbrella stand with two umbrellas in it, one rolled, one
    loose, and a walking stick."""
    parts = [lathe('chrome', [(0, 0.0), (11.0, 0.0), (12.0, 2.0), (11.5, 52.0), (12.5, 54.0), (11.0, 54.0),
                              (10.4, 3.0), (0, 3.0)], 32)]
    parts += tube('umbrella_navy', [(-3.0, 3.0, 1.0), (-6.0, 90.0, 3.0)], 2.2, 10)
    parts += tube('wood_desk_dark', [(-6.0, 88.0, 3.0), (-6.5, 94.0, 3.2), (-3.0, 98.0, 3.0), (0.0, 95.0, 3.0)], 1.0, 8)
    parts += tube('umbrella_black', [(3.0, 3.0, -2.0), (5.0, 50.0, -3.0), (7.0, 82.0, -4.0)], 3.4, 10)
    parts += tube('chrome', [(7.0, 82.0, -4.0), (7.5, 92.0, -4.2)], 0.6, 6)
    parts += tube('teak', [(1.0, 3.0, 4.0), (2.0, 86.0, 7.0), (5.0, 90.0, 7.0), (7.0, 87.0, 7.0)], 0.9, 8)
    return parts


def coat_hooks(seed=0):
    """A teak rail of five brass coat hooks, a cardigan and a mac on two.
    Back at z = 0, faces +Z; the rail 20 cm below its top."""
    parts = [box('teak', (-50.0, 0.0, 0.0), (50.0, 10.0, 2.0), 0.6, rounds=2)]
    for k in range(5):
        x = -40.0 + k * 20.0
        parts += tube('brass', [(x, 5.0, 2.0), (x, 4.0, 6.0), (x, 6.5, 8.0)], 0.5, 8)
        parts.append(sphere('brass', (x, 7.0, 8.0), 0.9, 6, 8))
    for x, mat, length in ((-20.0, 'cardigan_brown', 60.0), (20.0, 'mac_beige', 100.0)):
        rows = []
        for y in np.linspace(0.0, 1.0, 8):
            row = []
            for s in np.linspace(-1.0, 1.0, 10):
                width = 4.0 + 18.0 * y ** 0.5
                row.append((x + s * width, 5.0 - length * y, 6.0 + 2.0 * y + 1.6 * math.sin(s * 6.0 + y * 3.0) * y))
            rows.append(row)
        parts += surface(mat, np.array(rows).transpose(1, 0, 2), double=True, gap=0.4)
    return xfs(parts, None, offset=(0.0, length if False else 100.0, 0.0))


def kettle_tray():
    """A tea tray: a cream electric kettle with its lead, two mugs, a
    teaspoon in a jar of sugar and a checked tea towel folded beside it."""
    parts = [box('teak', (-30.0, 0.0, -18.0), (30.0, 1.2, 18.0), 0.4, rounds=2)]
    parts.append(lathe('plastic_offwhite', [(0, 1.2), (8.0, 1.2), (9.0, 6.0), (8.5, 16.0), (6.0, 20.0), (3.0, 21.0),
                                            (0, 21.0)], 32, centre=(-14.0, 0.0, 0.0)))
    parts += tube('plastic_offwhite', [(-22.5, 6.0, 0.0), (-26.0, 12.0, 0.0), (-24.0, 19.0, 0.0), (-18.0, 19.5, 0.0)],
                  1.3, 8)
    parts += tube('plastic_offwhite', [(-6.0, 12.0, 0.0), (-1.0, 16.0, 0.0)], 1.0, 8)
    parts += tube('plastic_black', [(-22.0, 3.0, -4.0), (-28.0, 1.5, -12.0), (-36.0, 0.6, -20.0)], 0.4, 6)
    for k, (x, mat) in enumerate(((6.0, 'vinyl_orange'), (16.0, 'enamel_bluegrey'))):
        parts += [cylinder(mat, (x, 1.2, 8.0), 9.5, 4.0, 20), cylinder('recess_dark', (x, 10.6, 8.0), 0.2, 3.4, 20)]
    parts += [cylinder('glass_clear', (14.0, 1.2, -8.0), 10.0, 4.0, 20),
              cylinder('paper_white', (14.0, 1.3, -8.0), 6.0, 3.6, 20)]
    parts += tube('chrome', [(14.0, 4.0, -8.0), (15.5, 15.0, -7.0)], 0.3, 6)
    parts.append(box('towel_check', (28.0, 0.0, -16.0), (48.0, 2.5, 4.0), 0.6, rounds=2))
    return parts


MODELS.update({
    'Blackboard_70s.obj': (blackboard, 'Wall blackboard 180x120 cm, slate with chalk notes, oak frame, chalk ledge; back z=0.'),
    'Blackboard_70s_Small.obj': ((lambda: blackboard(120.0, 90.0, 'chalk_notes', seed=3)),
                                 'Wall blackboard 120x90 cm, slate with chalk notes; back z=0.'),
    'Blackboard_70s_Tally.obj': ((lambda: blackboard(400.0, 100.0, 'chalk_tally', seed=5)),
                                 'Long blackboard 400x100 cm covered in chalk tally marks; back z=0.'),
    'Panel_Light_70s.obj': (panel_light, 'Square 60x60 cm surface panel light on four standoffs, lit; hangs -Y.'),
    'Panel_Light_70s_Off.obj': ((lambda: panel_light(lit=False)), 'Square 60x60 cm surface panel, off; hangs -Y.'),
    'Panel_Light_70s_Long.obj': ((lambda: panel_light(120.0, 60.0)), 'Panel light 120x60 cm (long along X), lit; hangs -Y.'),
    'Panel_Light_70s_Long_Off.obj': ((lambda: panel_light(120.0, 60.0, False)), 'Panel light 120x60 cm, off; hangs -Y.'),
    'Filing_Cabinet_70s_Open.obj': (filing_cabinet_open, '4-drawer grey filing cabinet, drawers out, a folder out; front +Z.'),
    'Filing_Cabinet_70s_Open_B.obj': ((lambda: filing_cabinet_open(4, 7)), '4-drawer filing cabinet, other drawers out.'),
    'Filing_Cabinet_70s_5D_Open.obj': ((lambda: filing_cabinet_open(5, 3, 'steel_lightgrey', 160.0)),
                                       '5-drawer light grey filing cabinet 160 cm, drawers out; front +Z.'),
    'Filing_Bank_70s_Open.obj': (filing_bank_open, 'Island of eight filing cabinets back to back, drawers out.'),
    'Filing_Bank_70s_Open_B.obj': ((lambda: filing_bank_open(1)), 'Island of eight filing cabinets, other drawers out.'),
    'Archive_Box_70s.obj': (archive_box, 'Buff archive box 40x26x26 cm with lid and label; label end +Z.'),
    'Archive_Box_70s_Stack.obj': (archive_stack, 'Archive boxes stacked three and two, askew.'),
    'Archive_Box_70s_Stack_Mug.obj': ((lambda: archive_stack(2, True)), 'Archive boxes stacked, a mug left on top.'),
    'Archive_Box_70s_Tipped.obj': (archive_box_tipped, 'Archive box dropped on its side, lid off, papers spilled to +Z.'),
    'Box_File_70s.obj': (box_file, 'Yellow lever-arch box file standing, spine +Z.'),
    'Box_Files_70s_Row.obj': (box_files_row, 'Five box files in a row along X, the last leaning.'),
    'Waiting_Chairs_70s.obj': (waiting_chairs, 'Four linked orange waiting chairs on a chrome beam, along X, seats +Z.'),
    'Flip_Chart_70s.obj': (flip_chart, 'Flip chart on a tripod easel, frantic plans and a gold star; faces +Z.'),
    'Desk_Lamp_70s.obj': (desk_lamp, 'Cream jointed desk lamp, off, shade over +Z.'),
    'Desk_Lamp_70s_On.obj': ((lambda: desk_lamp(True)), 'Cream jointed desk lamp, lit, shade over +Z.'),
    'Mop_Bucket_70s.obj': (mop_bucket, 'Yellow mop bucket on castors with wringer and mop.'),
    'Wall_Clock_70s_T0.obj': ((lambda: clock_at(9.0, 5.0, 0.0)), 'Wall clock at 9:05; back z=0.'),
    'Wall_Clock_70s_T1.obj': ((lambda: clock_at(2.0, 40.0, 20.0)), 'Wall clock at 2:40; back z=0.'),
    'Wall_Clock_70s_T2.obj': ((lambda: clock_at(6.0, 15.0, 45.0)), 'Wall clock at 6:15; back z=0.'),
    'Wall_Clock_70s_T3.obj': ((lambda: clock_at(11.0, 55.0, 5.0)), 'Wall clock at 11:55; back z=0.'),
    'Wall_Clock_70s_T4.obj': ((lambda: clock_at(4.0, 25.0, 50.0)), 'Wall clock at 4:25; back z=0.'),
    'Wall_Clock_70s_T5.obj': ((lambda: clock_at(7.0, 32.0, 30.0)), 'Wall clock at 7:32; back z=0.'),
    'Wall_Clock_70s_Fallen.obj': (clock_fallen, 'Wall clock fallen on the floor, face up, propped on its rim.'),
    'Leaning_Frame_70s.obj': (leaning_frame, 'Framed woodland print 60x80 cm in a white mount, leaning on a wall.'),
    'Leaning_Mirror_70s.obj': ((lambda: leaning_frame(True)), 'Mirror 60x80 cm in a dark frame, leaning on a wall.'),
    'Partition_Leaning_70s.obj': (partition_leaning, 'Spare oatmeal screen panel, yellow kick panel, leaning on a wall.'),
    'Smoke_Detector_70s.obj': (smoke_detector, 'Cream ceiling smoke detector; hangs -Y.'),
    'Sprinkler_70s.obj': (sprinkler, 'Brass ceiling sprinkler head; hangs -Y.'),
    'Emergency_Light_70s.obj': (emergency_light, 'Wall emergency light box with green charge lamp; back z=0.'),
    'Thermostat_70s.obj': (thermostat, 'Cream room thermostat with a ring dial; back z=0.'),
    'Umbrella_Stand_70s.obj': (umbrella_stand, 'Chrome umbrella stand, two umbrellas and a stick.'),
    'Coat_Hooks_70s.obj': (coat_hooks, 'Teak rail of five brass hooks with a cardigan and a mac; back z=0, rail at 100 cm.'),
    'Kettle_Tray_70s.obj': (kettle_tray, 'Tea tray: kettle, two mugs, sugar jar, folded tea towel.'),
})


# --- writing ----------------------------------------------------------------

def flatten(parts):
    """The meshes in *parts*, a list that may hold lists."""
    out = []
    for part in parts:
        out += flatten(part) if isinstance(part, (list, tuple)) else [part]
    return out


def obj_text(name, comment, parts):
    """The OBJ of *parts* (modelled in centimetres), in Fio units."""
    lines = [f'# {comment}', '# Made by tools/make_70s_models.py (Fio units, Y up).',
             '# fio:up=y', f'mtllib {MTL}', f'o {name[:-4]}']
    offset, uv_offset = 1, 1
    by_material = {}
    for part in flatten(parts):
        if len(part.f):
            by_material.setdefault(part.material, []).append(part)
    for material in sorted(by_material):
        faces = []
        for part in by_material[material]:
            lines += ['v %.4f %.4f %.4f' % tuple(p) for p in part.v * CM]
            lines += ['vn %.3f %.3f %.3f' % tuple(n) for n in part.n]
            uv = getattr(part, 'uv', None)
            if uv is not None:
                lines += ['vt %.4f %.4f' % tuple(t) for t in uv]
                faces.append((part.f + offset, part.f + uv_offset))
                uv_offset += len(uv)
            else:
                faces.append((part.f + offset, None))
            offset += len(part.v)
        lines.append(f'usemtl {material}')
        for block, tex in faces:
            if tex is None:
                lines += [f'f {a}//{a} {b}//{b} {c}//{c}' for a, b, c in block]
            else:
                lines += [f'f {a}/{t}/{a} {b}/{u}/{b} {c}/{w}/{c}'
                          for (a, b, c), (t, u, w) in zip(block, tex)]
    return '\n'.join(lines) + '\n'


def mtl_text(names=None, title='# Late-1970s office models (tools/make_70s_models.py).'):
    """The material library: every material, or only those in *names*."""
    lines = [title]
    for name, spec in sorted(MATERIALS.items()):
        if names is not None and name not in names:
            continue
        kd, ks, ns, pr, pm = spec[:5]
        extra = list(spec[5]) if len(spec) > 5 else ['d 1.0']
        lines += ['', f'newmtl {name}', 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % ks,
                  'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm %.3f' % pm] + extra + ['illum 2']
    return '\n'.join(lines) + '\n'


#: The pictures the MTL maps, beside it.
PICTURES = {'whiteboard_notes.png': office_paper.whiteboard_notes, 'clock_face.png': office_paper.clock_face}
PICTURES.update({'scope_sine.png': office_paper.scope_sine, 'scope_radar.png': office_paper.scope_radar,
                 'cabinet_plate.png': office_paper.cabinet_plate, 'cctv_bank.png': office_paper.cctv_bank})
PICTURES['exit_sign.png'] = office_paper.exit_sign
PICTURES.update({'chalk_notes.png': office_paper.chalk_notes, 'chalk_tally.png': office_paper.chalk_tally,
                 'flipchart_plans.png': office_paper.flipchart_plans, 'photo_woodland.png': office_paper.photo_woodland})


def _png(image):
    import io
    buf = io.BytesIO()
    image.save(buf, 'PNG', optimize=True)
    return buf.getvalue()


def files(names=None):
    out = {MTL: mtl_text()}
    out.update({name: _png(make()) for name, make in PICTURES.items()})
    for name, (make, comment) in MODELS.items():
        if names is None or name in names:
            out[name] = obj_text(name, comment, make())
    return out


def build(out_dir=None, names=None):
    made = files(names)
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
        for name, text in made.items():
            with open(os.path.join(out_dir, name), 'wb') as handle:
                handle.write(text if isinstance(text, bytes) else text.encode('utf-8'))
            print(os.path.join(out_dir, name))
        return
    data = make_office_pack._read_pack(PACK)
    data.update({FOLDER + name: text if isinstance(text, bytes) else text.encode('utf-8')
                 for name, text in made.items()})
    make_office_pack.write(data, PACK)
    print('%s: %s' % (PACK, ', '.join(sorted(made))))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
