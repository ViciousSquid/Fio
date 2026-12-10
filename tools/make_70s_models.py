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
    'terminal_screen': ((1.0, 1.0, 1.0), (0.3, 0.3, 0.3), 60.0, 0.15, 0.0, ('d 1.0', 'map_Kd tools/gui.png')),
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


# === The halls' models (tools/office_1970s_halls.py) ============================
# A block of its own, so other additions to this file merge round it: the
# deep terminal hall's dome pendants, filing-cabinet banks, card files,
# wire trays and phone drops; the control hall's consoles, its two
# freestanding computer cabinets, the perforated I-beams, the pipe runs,
# the rock face where the hall is cut into the mountain, the round vault
# door, alert beacons, the security checkpoint's turnstiles and monitors,
# and the supervisor's chair. Centimetres, as everything here.

MATERIALS.update({
    'enamel_desk_grey': ((0.33, 0.34, 0.33), (0.5, 0.5, 0.5), 140.0, 0.36, 0.0),
    'enamel_gunmetal': ((0.21, 0.22, 0.22), (0.5, 0.5, 0.5), 140.0, 0.36, 0.1),
    'enamel_teal': ((0.16, 0.42, 0.42), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'enamel_vault': ((0.52, 0.50, 0.43), (0.6, 0.6, 0.6), 160.0, 0.34, 0.2),
    'linoleum_dark': ((0.20, 0.18, 0.16), (0.4, 0.4, 0.4), 80.0, 0.42, 0.0),
    'steel_machined': ((0.62, 0.62, 0.61), (1.0, 1.0, 1.0), 400.0, 0.22, 1.0),
    'steel_beam': ((0.19, 0.21, 0.20), (0.4, 0.4, 0.4), 80.0, 0.48, 0.4),
    'pipe_orange': ((0.78, 0.36, 0.10), (0.6, 0.6, 0.6), 160.0, 0.32, 0.0),
    'enamel_black': ((0.035, 0.035, 0.037), (0.9, 0.9, 0.9), 400.0, 0.18, 0.0),
    'shade_inner_lit': ((0.95, 0.93, 0.86), (0.5, 0.5, 0.5), 100.0, 0.30, 0.0, ('d 1.0', 'Ke 0.30 0.27 0.21')),
    'bulb_lit': ((1.0, 0.96, 0.86), (0.2, 0.2, 0.2), 30.0, 0.30, 0.0, ('d 1.0', 'Ke 2.40 2.10 1.60')),
    'bulb_off': ((0.86, 0.85, 0.82), (0.4, 0.4, 0.4), 60.0, 0.25, 0.0),
    'lamp_red': ((0.96, 0.22, 0.14), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 1.10 0.14 0.06')),
    'lamp_amber': ((1.0, 0.72, 0.22), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 1.10 0.62 0.12')),
    'lamp_green': ((0.45, 0.95, 0.50), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 0.30 0.95 0.36')),
    'lamp_white': ((0.97, 0.96, 0.90), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 0.85 0.85 0.74')),
    'lamp_blue': ((0.45, 0.65, 1.0), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 0.25 0.45 1.00')),
    'lamp_off': ((0.30, 0.27, 0.24), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0),
    'crt_amber_screen': ((0.10, 0.05, 0.02), (1.0, 1.0, 1.0), 900.0, 0.06, 0.0, ('d 1.0', 'Ke 0.10 0.045 0.012')),
    'crt_amber_trace': ((1.0, 0.62, 0.18), (0.2, 0.2, 0.2), 20.0, 0.40, 0.0, ('d 1.0', 'Ke 1.60 0.80 0.16')),
    'scope_face': ((0.04, 0.08, 0.05), (1.0, 1.0, 1.0), 900.0, 0.06, 0.0, ('d 1.0', 'Ke 0.012 0.05 0.022')),
    'scope_trace': ((0.40, 1.0, 0.50), (0.2, 0.2, 0.2), 20.0, 0.40, 0.0, ('d 1.0', 'Ke 0.40 1.40 0.55')),
    'cctv_screen': ((0.55, 0.60, 0.62), (1.0, 1.0, 1.0), 900.0, 0.06, 0.0, ('d 1.0', 'Ke 0.34 0.38 0.42')),
    'beacon_red': ((0.80, 0.07, 0.05), (1.0, 1.0, 1.0), 800.0, 0.08, 0.0, ('d 0.85',)),
    'beacon_lamp': ((1.0, 0.30, 0.20), (0.2, 0.2, 0.2), 20.0, 0.40, 0.0, ('d 1.0', 'Ke 3.00 0.40 0.20')),
    'leather_black': ((0.055, 0.048, 0.044), (0.6, 0.6, 0.6), 220.0, 0.34, 0.0),
    'rock_granite': ((1.0, 1.0, 1.0), (0.1, 0.1, 0.1), 10.0, 0.85, 0.0, ('d 1.0', 'map_Kd rock_face.png')),
    'card_tab_red': ((0.80, 0.20, 0.14), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'card_tab_blue': ((0.25, 0.42, 0.70), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_manila': ((0.86, 0.76, 0.54), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
})


def _recolour(parts, mapping):
    """*parts* with their materials swapped by *mapping*."""
    out = []
    for p in flatten(parts):
        q = Mesh(mapping.get(p.material, p.material), p.v, p.n, p.f)
        if getattr(p, 'uv', None) is not None:
            q.uv = p.uv
        out.append(q)
    return out


def steel_desk_grey():
    """The steel desk in the hall's dark grey enamel with a dark linoleum
    top, as the reference photograph's rows of desks."""
    return _recolour(steel_desk(), {'enamel_celadon': 'enamel_desk_grey', 'laminate_offwhite': 'linoleum_dark'})


def _phone(material):
    return lambda: _recolour(rotary_phone(), {'plastic_avocado': material})


#: How far the pendants hang (cm): the hall's long-rod domes, the short ones.
PENDANT_LONG = 306.0
PENDANT_SHORT = 72.0


def dome_pendant(drop, shell='enamel_black', lit=True):
    """A dome pendant: an enamel dome shade 46 cm across, white inside, an
    opal lamp lit in it, on a steel rod from a ceiling canopy *drop* cm
    above the shade's rim. The origin is the ceiling: it hangs down -Y."""
    rim = -drop
    r, h = 23.0, 19.0
    parts = [lathe(shell, [(r, rim), (r + 0.6, rim + 0.4), (r - 0.2, rim + 3.0), (r - 4.0, rim + 10.0),
                           (r - 11.0, rim + 16.0), (4.0, rim + h), (2.2, rim + h + 3.0), (0, rim + h + 3.0)],
                   40, smooth=40.0),
             lathe('shade_inner_lit' if lit else 'enamel_white',
                   [(0, rim + h - 0.6), (3.8, rim + h - 0.6), (r - 11.2, rim + 15.4),
                    (r - 4.3, rim + 9.5), (r - 0.6, rim + 2.6), (r - 0.5, rim + 0.2)],
                   40, smooth=40.0),
             lathe('bulb_lit' if lit else 'bulb_off',
                   [(0, rim + 2.5), (3.0, rim + 2.8), (5.2, rim + 4.5), (5.6, rim + 7.0),
                    (4.0, rim + 9.6), (2.0, rim + 11.0), (0, rim + 11.2)], 24, smooth=60.0),
             cylinder('steel_dark', (0.0, rim + 11.0, 0.0), h - 9.0, 2.0, 16),
             cylinder(shell, (0.0, rim + h + 2.5, 0.0), -rim - h - 4.0, 0.9, 10),
             lathe(shell, [(0, -4.5), (5.5, -4.5), (6.0, -3.6), (6.0, 0.0), (0, 0.0)], 24, smooth=40.0)]
    return parts


def filing_bank():
    """A bank of vertical filing cabinets back to back: four 4-drawer
    cabinets each side, 38 cm wide, 132 high, gunmetal enamel, card
    holders and bar pulls on every drawer, a dark plinth, the odd drawer
    pulled out an inch."""
    g = 'enamel_gunmetal'
    w, d, h = 38.0, 71.0, 132.0
    n = 4
    half = w * n / 2.0
    parts = [box(g, (-half, 3.0, -d), (half, h - 0.6, d), 0.6),
             box('plastic_black', (-half + 1.0, 0.0, -d + 3.0), (half - 1.0, 3.2, d - 3.0), 0.3, rounds=2),
             box(g, (-half - 0.3, h - 1.6, -d - 0.3), (half + 0.3, h, d + 0.3), 0.5, rounds=2)]
    rng = np.random.default_rng(31)
    pitch = (h - 6.0) / 4.0
    for side in (1.0, -1.0):
        m = rot('y', 0.0 if side > 0 else 180.0)
        fronts = []
        for k in range(n):
            x0 = -half + k * w + 0.6
            x1 = x0 + w - 1.2
            fronts.append(box('recess_dark', (x0 - 0.3, 3.4, d - 0.4), (x1 + 0.3, h - 1.8, d + 0.1), 0.2, rounds=1))
            for row in range(4):
                y0 = 4.0 + row * pitch
                y1 = y0 + pitch - 0.6
                z = d + (2.5 if rng.random() < 0.12 else 0.0)
                xm = (x0 + x1) / 2.0
                fronts += [box(g, (x0, y0, z - 1.0), (x1, y1, z + 0.6), 0.4, rounds=1),
                           box('aluminium_satin', (xm - 4.5, y1 - 9.0, z + 0.5), (xm + 4.5, y1 - 5.6, z + 0.8), 0.1,
                               rounds=1),
                           box('label_card', (xm - 3.9, y1 - 8.6, z + 0.75), (xm + 3.9, y1 - 6.0, z + 0.85), 0.05,
                               rounds=1),
                           box('chrome', (xm - 6.5, y1 - 13.5, z + 1.8), (xm + 6.5, y1 - 12.3, z + 2.6), 0.4, rounds=1)]
                for dx in (-6.0, 6.0):
                    fronts.append(box('chrome', (xm + dx - 0.5, y1 - 13.4, z + 0.5), (xm + dx + 0.5, y1 - 12.4, z + 2.0),
                                      0.2, rounds=1))
        parts += xfs(fronts, m)
    return parts


def card_index_cabinet():
    """A card-index cabinet: sixty small drawers, six across and ten high,
    in putty enamel on a plinth, each with a cup pull and a label card;
    a few drawers left open with the cards showing."""
    g = 'enamel_putty'
    cols, rows = 6, 10
    dw, dh = 14.0, 9.4
    w, d = cols * dw + 3.0, 48.0
    h = rows * dh + 10.0
    parts = [box(g, (-w / 2, 7.0, -d / 2), (w / 2, h, d / 2), 0.6),
             box('plastic_black', (-w / 2 + 1, 0.0, -d / 2 + 2), (w / 2 - 1, 7.2, d / 2 - 2), 0.3, rounds=2),
             box('recess_dark', (-w / 2 + 1.2, 8.0, d / 2 - 0.4), (w / 2 - 1.2, h - 1.2, d / 2 + 0.1), 0.2, rounds=1)]
    rng = np.random.default_rng(32)
    for c in range(cols):
        for r in range(rows):
            x0 = -w / 2 + 1.5 + c * dw + 0.3
            y0 = 8.5 + r * dh
            out = 9.0 if rng.random() < 0.06 else 0.0
            z = d / 2 + out
            parts.append(box(g, (x0, y0, z - 1.2), (x0 + dw - 0.6, y0 + dh - 0.6, z), 0.3, rounds=2))
            parts.append(box('label_card', (x0 + 3.0, y0 + 5.0, z - 0.05), (x0 + dw - 3.6, y0 + 7.4, z + 0.15), 0.05,
                             rounds=1))
            parts.append(box('chrome', (x0 + 4.0, y0 + 1.6, z), (x0 + dw - 4.6, y0 + 3.4, z + 1.0), 0.4, rounds=2))
            if out:
                parts.append(box(g, (x0 + 0.3, y0 + 0.3, z - out - 1.2), (x0 + dw - 0.9, y0 + 5.5, z - 1.2), 0.2,
                                 rounds=1))
                for k in range(8):
                    zz = z - 2.0 - k * 1.0
                    parts.append(box('paper_white', (x0 + 1.0, y0 + 0.8, zz - 0.2), (x0 + dw - 1.6, y0 + 8.5, zz),
                                     0.05, rounds=1))
    return parts


def card_file_box():
    """A desk card file: an open steel box of index cards, a few coloured
    tab cards standing taller, a guide rod through them."""
    parts = [box('enamel_desk_grey', (-8.0, 0.0, -14.0), (8.0, 8.5, 14.0), 0.5, rounds=2),
             box('recess_dark', (-7.4, 1.0, -13.4), (7.4, 8.6, 13.4), 0.3, rounds=1)]
    rng = np.random.default_rng(33)
    z = -12.5
    while z < 12.0:
        tab = rng.random()
        mat = 'card_tab_red' if tab < 0.06 else 'card_tab_blue' if tab < 0.12 else 'label_card'
        top = 12.6 if mat != 'label_card' else 11.6 + rng.uniform(-0.3, 0.3)
        parts.append(box(mat, (-6.8, 1.0, z), (6.8, top, z + 0.25), 0.05, rounds=1))
        z += 0.55
    parts.append(tube('chrome', [(0.0, 3.0, -14.5), (0.0, 3.0, 14.5)], 0.25, 8))
    return parts


def wire_tray():
    """A two-tier wire letter tray, black-coated, with paperwork in both:
    a crooked stack of sheets and a manila folder."""
    parts = []
    w, d = 26.0, 34.0
    for y in (0.6, 7.6):
        for x in np.linspace(-w / 2, w / 2, 9):
            parts += tube('plastic_black', [(x, y, -d / 2), (x, y, d / 2)], 0.25, 6)
        for z in (-d / 2, d / 2):
            parts += tube('plastic_black', [(-w / 2, y + 2.0, z), (w / 2, y + 2.0, z)], 0.28, 6)
            parts += tube('plastic_black', [(-w / 2, y, z), (w / 2, y, z)], 0.28, 6)
        for x in (-w / 2, w / 2):
            parts += tube('plastic_black', [(x, y + 2.0, -d / 2), (x, y + 2.0, d / 2)], 0.28, 6)
    for x in (-w / 2, w / 2):
        for z in (-d / 2 + 1.0, d / 2 - 1.0):
            parts += tube('plastic_black', [(x, 0.0, z), (x, 10.0, z)], 0.3, 6)
    rng = np.random.default_rng(34)
    for tier, y in enumerate((0.9, 7.9)):
        for k in range(10 if tier == 0 else 6):
            dx, dz = rng.uniform(-0.8, 0.8, 2)
            parts.append(box('paper_white', (-10.5 + dx, y + k * 0.12, -14.8 + dz), (10.5 + dx, y + k * 0.12 + 0.08,
                                                                                    14.8 + dz), 0.02, rounds=1))
    parts.append(box('paper_manila', (-11.4, 2.3, -15.2), (11.0, 2.5, 15.6), 0.05, rounds=1))
    return parts


#: The phone drop: from a desk top up to the ceiling (cm), and how far it leans.
CORD_RISE = 646.0
CORD_LEAN = (70.0, -40.0)


def phone_cord_drop():
    """A telephone line strung from the ceiling down to a desk, as in the
    reference photograph: a dark cord with a slight sag, a ceiling rose at
    its top and a junction block where it lands on the desk."""
    top = np.array([CORD_LEAN[0], CORD_RISE, CORD_LEAN[1]])
    pts = []
    for t in np.linspace(0.0, 1.0, 48):
        p = top * t
        sag = 6.0 * math.sin(math.pi * t)
        pts.append(p + np.array([-sag * 0.3, -sag, 0.0]))
    parts = tube('plastic_charcoal', np.array(pts), 0.45, 6)
    parts.append(box('plastic_cream', (-2.5, 0.0, -2.0), (2.5, 2.6, 2.0), 0.5, rounds=2))
    parts.append(lathe('plastic_cream', [(0, CORD_RISE - 2.6), (3.5, CORD_RISE - 2.6), (4.0, CORD_RISE - 1.6),
                                          (4.0, CORD_RISE), (0, CORD_RISE)], 20, smooth=40.0,
                       centre=(CORD_LEAN[0], 0.0, CORD_LEAN[1])))
    return parts


def _on_panel(parts, origin, ax_u, ax_v):
    """*parts* made in a panel's own frame (x along it, y up it, z out of
    it) moved onto the panel at *origin* spanning *ax_u*, *ax_v*."""
    u, v = _unit(ax_u), _unit(ax_v)
    n = np.cross(u, v)
    m = np.stack([u, v, n], axis=1)
    return xfs(flatten(parts), m, offset=origin)


def _lamp_field(x0, y0, cols, rows, pitch, size, rng, lit=0.55, palette=None):
    """A field of square lamps (panel frame), most lit in the palette's
    colours, the rest dark."""
    palette = palette or ['lamp_white', 'lamp_amber', 'lamp_green', 'lamp_red']
    weights = [0.45, 0.3, 0.17, 0.08][:len(palette)]
    weights = np.array(weights) / np.sum(weights)
    parts = [box('recess_dark', (x0 - 1.0, y0 - 1.0, -0.2), (x0 + cols * pitch + 1.0 - (pitch - size),
                                                               y0 + rows * pitch + 1.0 - (pitch - size), 0.2), 0.2,
                 rounds=1)]
    for r in range(rows):
        for c in range(cols):
            mat = palette[rng.choice(len(palette), p=weights)] if rng.random() < lit else 'lamp_off'
            x, y = x0 + c * pitch, y0 + r * pitch
            parts.append(box(mat, (x, y, 0.0), (x + size, y + size, 0.7), 0.2, rounds=1))
    return parts


def comms_console():
    """A communications console section, 180 cm: a steel desk in teal and
    putty on two pedestals, a laminate writing top, and a raked panel at
    its back with a lamp field, a row of illuminated push-buttons, two
    meters and a small round scope. The operator sits at +Z; the front
    60 cm of the top is clear for a terminal."""
    rng = np.random.default_rng(41)
    t, p = 'enamel_teal', 'enamel_putty'
    parts = [box(t, (-90.0, 0.0, -55.0), (-62.0, 72.0, 52.0), 0.8),
             box(t, (62.0, 0.0, -55.0), (90.0, 72.0, 52.0), 0.8),
             box(p, (-62.0, 14.0, -53.0), (62.0, 72.0, -50.0), 0.5),
             box('aluminium_satin', (-91.0, 71.4, -56.0), (91.0, 74.0, 56.0), 0.8, rounds=3),
             box('laminate_offwhite', (-90.6, 73.6, -55.6), (90.6, 74.3, 55.6), 0.3, rounds=2),
             box('plastic_black', (-89.0, 0.0, -53.0), (-63.0, 4.0, 50.0), 0.4, rounds=2),
             box('plastic_black', (63.0, 0.0, -53.0), (89.0, 4.0, 50.0), 0.4, rounds=2)]
    for sx in (-1.0, 1.0):
        x0, x1 = (sx * 62.0, sx * 90.0) if sx > 0 else (-90.0, -62.0)
        for k, (a, b) in enumerate(((6.0, 30.0), (31.0, 50.0), (51.0, 70.0))):
            parts += _drawer(p, x0 + 1.0, x1 - 1.0, a, b, 52.0, card=(k == 0))
    # The raked panel: its face from (z -22, y 76) back to (z -50, y 128).
    lo = np.array([-90.0, 74.2, -22.0])
    top = np.array([-90.0, 128.0, -50.0])
    ax_v = top - lo
    length = float(np.linalg.norm(ax_v))
    side = [(-22.0, 74.2), (-50.0, 128.0), (-55.0, 128.0), (-55.0, 74.2)]
    for x in (-90.0, 89.0):
        parts.append(prism(t, side, (x, 0.0, 0.0), (0, 0, 1), (0, 1, 0), 1.0))
    parts.append(box(t, (-90.0, 128.0, -56.0), (90.0, 131.0, -46.0), 0.8, rounds=2))
    parts.append(box(t, (-90.0, 74.0, -55.0), (90.0, 128.0, -51.0), 0.6))
    face = [box('enamel_putty', (0.0, 0.0, -1.2), (180.0, length, 0.0), 0.4, rounds=2)]
    face += _lamp_field(6.0, 22.0, 22, 7, 3.4, 2.2, rng)
    # Illuminated push-buttons along the bottom.
    for k in range(18):
        mat = ['lamp_white', 'lamp_amber', 'lamp_green', 'lamp_red', 'lamp_blue', 'lamp_off'][k % 6 if k % 4 else 5]
        x = 6.0 + k * 4.2
        face.append(box('recess_dark', (x - 0.4, 6.0, -0.1), (x + 3.6, 10.4, 0.3), 0.2, rounds=1))
        face.append(box(mat, (x, 6.4, 0.0), (x + 3.2, 10.0, 1.6), 0.4, rounds=2))
    # Meters and the scope on the right half.
    for k, x in enumerate((96.0, 118.0)):
        face.append(box('plastic_black', (x, 30.0, -0.2), (x + 18.0, 46.0, 1.2), 0.6, rounds=2))
        face.append(box('gauge_face', (x + 1.5, 32.0, 1.0), (x + 16.5, 44.0, 1.4), 0.2, rounds=1))
        ang = math.radians(-30 + 50 * k)
        face += tube('plastic_black', [(x + 9.0, 33.0, 1.6), (x + 9.0 + 10 * math.sin(ang), 33.0 + 10 * math.cos(ang),
                                                              1.6)], 0.2, 6)
    face.append(cylinder('plastic_black', (154.0, 38.0, -0.2), 2.0, 11.0, 32, axis=2))
    face.append(cylinder('scope_face', (154.0, 38.0, 1.6), 0.3, 9.2, 32, axis=2))
    trace = [(154.0 + x, 38.0 + 4.0 * math.sin(x * 0.7) * math.exp(-abs(x) * 0.05), 2.1) for x in np.linspace(-8, 8, 40)]
    face += tube('scope_trace', trace, 0.25, 5)
    for k in range(6):
        face.append(cylinder('plastic_charcoal', (96.0 + k * 9.0, 12.0, 0.0), 1.8, 2.2, 16, axis=2))
        face.append(box('chrome', (95.6 + k * 9.0, 11.0, 1.7), (96.4 + k * 9.0, 14.6, 2.2), 0.2, rounds=1))
    parts += _on_panel(face, lo, (1.0, 0.0, 0.0), ax_v)
    return [q for q in flatten(parts) if len(q.f)]


def processor_cabinet():
    """A freestanding message-switching processor of our own design, 240 cm
    across and 180 high: a walnut frame of three bays. Left, teal steel
    doors with louvres. Middle, the operator's panel: a round-cornered
    amber CRT showing a trace, a round scope, and rows of coloured square
    push-buttons, some lit, with a key switch. Right, two small tape reels
    behind a window over a teal door."""
    rng = np.random.default_rng(42)
    W, H, D = 240.0, 180.0, 75.0
    w = 'walnut'
    parts = [box(w, (-W / 2, 172.0, -D / 2), (W / 2, H, D / 2), 1.2, rounds=3),
             box('plastic_black', (-W / 2 + 3, 0.0, -D / 2 + 3), (W / 2 - 3, 6.0, D / 2 - 3), 0.5, rounds=2),
             box(w, (-W / 2, 6.0, -D / 2), (-W / 2 + 5.0, 172.0, D / 2), 1.0, rounds=3),
             box(w, (W / 2 - 5.0, 6.0, -D / 2), (W / 2, 172.0, D / 2), 1.0, rounds=3),
             box('enamel_putty', (-W / 2 + 5, 6.0, -D / 2), (W / 2 - 5, 172.0, D / 2 - 3.0), 0.5)]
    for x in (-42.0, 42.0):
        parts.append(box(w, (x - 2.5, 6.0, D / 2 - 4.0), (x + 2.5, 172.0, D / 2 + 0.5), 0.8, rounds=2))
    zf = D / 2 - 2.5

    def teal_door(x0, x1, y0, y1):
        out = [box('enamel_teal', (x0, y0, zf - 0.5), (x1, y1, zf + 1.0), 0.6, rounds=2)]
        for k in range(12):
            yy = y1 - 12.0 - k * 2.4
            if yy < y1 - 40:
                break
            out.append(box('recess_dark', (x0 + 6, yy, zf + 0.9), (x1 - 6, yy + 1.0, zf + 1.1), 0.2, rounds=1))
        out.append(box('chrome', (x1 - 6.0, (y0 + y1) / 2 - 8, zf + 1.0), (x1 - 4.0, (y0 + y1) / 2 + 8, zf + 3.0),
                       0.6, rounds=2))
        return out
    parts += teal_door(-114.0, -79.0, 8.0, 170.0)
    parts += teal_door(-78.0, -45.0, 8.0, 170.0)
    parts += teal_door(45.0, 114.0, 8.0, 92.0)
    # Right bay: the reels behind a window.
    parts.append(box('enamel_putty', (45.0, 94.0, zf - 1.0), (114.0, 170.0, zf + 0.6), 0.5))
    parts.append(box('crt_mask', (49.0, 100.0, zf + 0.3), (110.0, 166.0, zf + 0.7), 0.3, rounds=1))
    for x in (64.0, 92.0):
        reel = [cylinder('aluminium_satin', (0.0, 0.0, 0.0), 0.8, 12.0, 36, axis=2),
                cylinder('plastic_charcoal', (0.0, 0.0, 0.8), 0.6, 9.5, 36, axis=2),
                cylinder('chrome', (0.0, 0.0, 1.2), 0.8, 2.4, 16, axis=2)]
        parts += xfs(reel, offset=(x, 140.0, zf + 0.7))
    parts.append(box('glass_clear', (49.0, 100.0, zf + 3.2), (110.0, 166.0, zf + 3.5), 0.1, rounds=1))
    parts.append(box('enamel_teal', (52.0, 106.0, zf + 0.7), (107.0, 118.0, zf + 2.0), 0.4, rounds=2))
    # Middle bay: the panel.
    x0, x1 = -40.0, 40.0
    parts.append(box('enamel_cream', (x0, 8.0, zf - 0.6), (x1, 170.0, zf + 0.8), 0.6))
    # The CRT: a round-cornered screen in a dark bezel.
    cy = 140.0
    parts.append(box('plastic_charcoal', (-26.0, cy - 20.0, zf + 0.5), (26.0, cy + 20.0, zf + 3.5), 6.0, rounds=4))
    nu, nv = 20, 14
    P = np.zeros((nu, nv, 3))
    for i in range(nu):
        for j in range(nv):
            x = -21.0 + 42.0 * i / (nu - 1)
            y = -15.5 + 31.0 * j / (nv - 1)
            P[i, j] = (x, cy + y, zf + 3.6 + 0.8 * (1 - (x / 24) ** 2) * (1 - (y / 18) ** 2))
    scr = surface('crt_amber_screen', P)
    # Round the screen's corners: drop the grid corners into the bezel.
    parts += scr
    for sx in (-1, 1):
        for sy in (-1, 1):
            parts.append(box('plastic_charcoal', (sx * 21.5 - 4.5, cy + sy * 16.0 - 4.5, zf + 3.4),
                             (sx * 21.5 + 4.5, cy + sy * 16.0 + 4.5, zf + 4.9), 3.5, rounds=3))
    for k, (amp, f, ph) in enumerate(((7.0, 0.42, 0.0), (3.0, 1.1, 1.0), (5.0, 0.2, 2.0))):
        pts = [(x, cy + (k - 1) * 9.0 + amp * math.sin(f * x + ph) * 0.6, zf + 4.6) for x in np.linspace(-19, 19, 60)]
        parts += tube('crt_amber_trace', pts, 0.32, 5)
    # The round scope and its knobs.
    parts.append(cylinder('plastic_charcoal', (-22.0, 101.0, zf + 0.6), 3.0, 12.0, 32, axis=2))
    parts.append(cylinder('scope_face', (-22.0, 101.0, zf + 3.5), 0.4, 10.0, 32, axis=2))
    pts = [(-22.0 + 8.0 * math.cos(t), 101.0 + 4.5 * math.sin(2 * t), zf + 4.0) for t in np.linspace(0, 2 * math.pi, 50)]
    parts += tube('scope_trace', pts, 0.28, 5)
    for k in range(4):
        parts.append(cylinder('plastic_black', (2.0 + k * 9.0, 104.0, zf + 0.6), 2.6, 2.4, 16, axis=2))
        parts.append(box('chrome', (1.6 + k * 9.0, 103.0, zf + 3.1), (2.4 + k * 9.0, 106.6, zf + 3.6), 0.2, rounds=1))
    # Rows of square push-buttons.
    colours = ['lamp_white', 'lamp_amber', 'lamp_red', 'lamp_green', 'lamp_blue']
    for r in range(4):
        for c in range(8):
            x = -34.0 + c * 8.6
            y = 50.0 + r * 9.0
            lit = rng.random() < 0.5
            mat = colours[(r + c * 3) % 5] if lit else 'lamp_off'
            parts.append(box('recess_dark', (x - 0.5, y - 0.5, zf + 0.6), (x + 6.5, y + 6.5, zf + 1.0), 0.3, rounds=1))
            parts.append(box(mat, (x, y, zf + 0.6), (x + 6.0, y + 6.0, zf + 2.6), 0.6, rounds=2))
    parts.append(box('aluminium_satin', (-34.0, 20.0, zf + 0.6), (34.0, 42.0, zf + 1.4), 0.4, rounds=2))
    parts.append(cylinder('chrome', (24.0, 31.0, zf + 1.2), 1.6, 3.2, 24, axis=2))
    parts.append(box('recess_dark', (23.6, 29.0, zf + 2.7), (24.4, 33.0, zf + 2.9), 0.1, rounds=1))
    for k in range(6):
        parts.append(box('plastic_black', (-30.0 + k * 7.0, 26.0, zf + 1.2), (-26.0 + k * 7.0, 36.0, zf + 2.4), 0.5,
                         rounds=2))
    return [q for q in flatten(parts) if len(q.f)]


def register_console():
    """A second machine of our own design, a store and register console:
    a cream enamel cabinet with a dark fascia, its sloping top a field of
    register lamps in rows, each with its chrome toggle under it, rotary
    selectors, and a paper-tape reader on a shelf at its side."""
    rng = np.random.default_rng(43)
    c = 'enamel_cream'
    parts = [box(c, (-80.0, 6.0, -35.0), (80.0, 100.0, 30.0), 1.0),
             box('plastic_black', (-77.0, 0.0, -32.0), (77.0, 6.2, 27.0), 0.5, rounds=2),
             box('walnut_dark', (-82.0, 100.0, -37.0), (82.0, 103.0, 32.0), 1.0, rounds=3)]
    side = [(-35.0, 103.0), (30.0, 103.0), (12.0, 140.0), (-35.0, 140.0)]
    for x in (-80.0, 79.0):
        parts.append(prism(c, side, (x, 0.0, 0.0), (0, 0, 1), (0, 1, 0), 1.0))
    parts.append(box(c, (-80.0, 103.0, -35.0), (80.0, 140.0, -30.0), 0.6))
    parts.append(box(c, (-81.0, 140.0, -37.0), (81.0, 143.0, 13.5), 0.8, rounds=2))
    lo = np.array([-79.0, 103.0, 30.0])
    hi = np.array([-79.0, 140.0, 12.0])
    ax_v = hi - lo
    length = float(np.linalg.norm(ax_v))
    face = [box('plastic_charcoal', (0.0, 0.0, -1.0), (158.0, length, 0.0), 0.4, rounds=2)]
    for r in range(4):
        for k in range(18):
            x = 8.0 + k * 8.0 + (k // 6) * 2.0
            y = 6.0 + r * 9.5
            mat = ('lamp_white' if r % 2 == 0 else 'lamp_amber') if rng.random() < 0.5 else 'lamp_off'
            face.append(cylinder('chrome', (x + 1.5, y + 5.0, 0.0), 0.5, 1.3, 14, axis=2))
            face.append(cylinder(mat, (x + 1.5, y + 5.0, 0.4), 0.6, 1.0, 14, axis=2))
            face += tube('chrome', [(x + 1.5, y + 1.2, 0.0), (x + 1.5, y + 2.4, 2.2)], 0.3, 6)
    parts += _on_panel(face, lo, (1.0, 0.0, 0.0), ax_v)
    # The fascia: rotary selectors and a row of push-buttons.
    zf = 30.0
    parts.append(box('plastic_charcoal', (-76.0, 62.0, zf - 0.4), (76.0, 96.0, zf + 0.6), 0.4, rounds=2))
    for k in range(6):
        x = -64.0 + k * 14.0
        parts.append(cylinder('aluminium_satin', (x, 84.0, zf + 0.4), 0.5, 5.0, 24, axis=2))
        parts.append(cylinder('plastic_black', (x, 84.0, zf + 0.6), 2.2, 2.6, 6, axis=2))
        for t in range(8):
            a = math.radians(-120 + t * 30)
            parts.append(box('label_card', (x + 4.2 * math.sin(a) - 0.2, 84.0 + 4.2 * math.cos(a) - 0.2, zf + 0.9),
                             (x + 4.2 * math.sin(a) + 0.2, 84.0 + 4.2 * math.cos(a) + 0.2, zf + 1.0), 0.05, rounds=1))
    for k in range(10):
        mat = ['lamp_green', 'lamp_red', 'lamp_white', 'lamp_amber', 'lamp_off'][k % 5]
        parts.append(box(mat, (-64.0 + k * 9.0, 66.0, zf + 0.5), (-58.0 + k * 9.0, 72.0, zf + 2.4), 0.6, rounds=2))
    parts.append(box('plastic_charcoal', (20.0, 66.0, zf + 0.5), (70.0, 76.0, zf + 1.2), 0.4, rounds=2))
    for k in range(5):
        parts.append(box('lamp_green' if k else 'lamp_amber', (22.0 + k * 9.6, 68.0, zf + 1.1),
                         (29.0 + k * 9.6, 74.0, zf + 1.4), 0.2, rounds=1))
    # Kick panels with louvres.
    for k in range(8):
        parts.append(box('recess_dark', (-70.0, 14.0 + k * 3.0, zf - 0.1), (70.0, 15.2 + k * 3.0, zf + 0.15), 0.2,
                         rounds=1))
    # The paper-tape reader on a shelf at the right.
    parts.append(box('aluminium_satin', (80.0, 88.0, -20.0), (112.0, 90.0, 20.0), 0.4, rounds=2))
    parts += tube('aluminium_satin', [(108.0, 88.0, 18.0), (82.0, 50.0, 18.0)], 0.8, 8)
    parts.append(box('enamel_putty', (84.0, 90.0, -14.0), (108.0, 104.0, 14.0), 1.0, rounds=3))
    parts.append(box('recess_dark', (84.5, 96.0, -14.2), (107.5, 98.0, 14.2), 0.2, rounds=1))
    for k in range(2):
        z = -9.0 + k * 18.0
        parts.append(cylinder('paper_manila', (96.0, 104.0, z), 1.4, 7.0, 32))
        parts.append(cylinder('plastic_black', (96.0, 105.3, z), 0.3, 2.0, 16))
    for k in range(10):
        parts.append(box('paper_manila', (85.0 + k * 0.4, 97.0 - k * 4.6, 13.0), (87.4 + k * 0.4, 97.4 - k * 4.6, 15.4),
                         0.05, rounds=1))
    return [q for q in flatten(parts) if len(q.f)]


#: The perforated I-beam: its length (cm, the halls' span between walls)
#: and its depth.
BEAM_LENGTH = 1352.0 / CM
BEAM_DEPTH = 60.0


def _holed_web(x0, x1, y0, y1, t, r, cx, cy, material, segments=28):
    """A web plate x0..x1, y0..y1, *t* thick (in z, centred), with a round
    hole of radius *r* at (cx, cy), and the hole's lining."""
    corners = [math.atan2(y1 - cy, x1 - cx), math.atan2(y1 - cy, x0 - cx), math.atan2(y0 - cy, x0 - cx),
               math.atan2(y0 - cy, x1 - cx)]
    angles = sorted(set([2 * math.pi * k / segments - math.pi for k in range(segments)] + corners))
    ring_in, ring_out = [], []
    for a in angles:
        c, s = math.cos(a), math.sin(a)
        ring_in.append((cx + r * c, cy + r * s))
        tx = ((x1 if c > 0 else x0) - cx) / c if abs(c) > 1e-9 else 1e9
        ty = ((y1 if s > 0 else y0) - cy) / s if abs(s) > 1e-9 else 1e9
        k = min(tx, ty)
        ring_out.append((cx + k * c, cy + k * s))
    out = []
    m = len(angles)
    for z, sign in ((t / 2.0, 1.0), (-t / 2.0, -1.0)):
        verts, faces = [], []
        for i in range(m):
            verts += [(ring_in[i][0], ring_in[i][1], z), (ring_out[i][0], ring_out[i][1], z)]
        for i in range(m):
            j = (i + 1) % m
            a, b, c, d = 2 * i, 2 * i + 1, 2 * j + 1, 2 * j
            faces += [(a, b, c), (a, c, d)]
        norms = [(0.0, 0.0, sign)] * len(verts)
        out.append(wind_by_normals(Mesh(material, verts, norms, faces)))
    verts, norms, faces = [], [], []
    for i in range(m):
        x, y = ring_in[i]
        n = (-(x - cx) / r, -(y - cy) / r, 0.0)
        verts += [(x, y, t / 2.0), (x, y, -t / 2.0)]
        norms += [n, n]
    for i in range(m):
        j = (i + 1) % m
        faces += [(2 * i, 2 * i + 1, 2 * j + 1), (2 * i, 2 * j + 1, 2 * j)]
    out.append(wind_by_normals(Mesh(material, verts, norms, faces)))
    return out


def perforated_beam(length=BEAM_LENGTH, depth=BEAM_DEPTH):
    """A deep steel I-beam with round lightening holes along its web, painted
    dark, with bolted end plates and web stiffeners every few holes. It
    runs along X, centred, standing on y 0."""
    m = 'steel_beam'
    fw, ft, wt = 26.0, 2.2, 1.4
    half = length / 2.0
    parts = [box(m, (-half, 0.0, -fw / 2), (half, ft, fw / 2), 0.3, rounds=1),
             box(m, (-half, depth - ft, -fw / 2), (half, depth, fw / 2), 0.3, rounds=1)]
    pitch = 62.0
    n = int((length - 80.0) // pitch)
    start = -n * pitch / 2.0
    parts.append(box(m, (-half, ft, -wt / 2), (start, depth - ft, wt / 2), 0.1, rounds=1))
    parts.append(box(m, (start + n * pitch, ft, -wt / 2), (half, depth - ft, wt / 2), 0.1, rounds=1))
    for k in range(n):
        x0 = start + k * pitch
        parts += _holed_web(x0, x0 + pitch, ft, depth - ft, wt, 17.0, x0 + pitch / 2, depth / 2, m)
        if k % 4 == 0:
            for z in (-1.0, 1.0):
                za, zb = sorted((z * wt / 2, z * (fw / 2 - 1.0)))
                parts.append(box(m, (x0 - 0.6, ft, za), (x0 + 0.6, depth - ft, zb), 0.1, rounds=1))
    for x in (-half, half - 1.6):
        parts.append(box(m, (x, 0.0, -fw / 2 - 2), (x + 1.6, depth + 1.0, fw / 2 + 2), 0.2, rounds=1))
        for y in (8.0, depth / 2, depth - 8.0):
            for z in (-9.0, 9.0):
                parts.append(cylinder('steel_dark', (x - 0.8 if x < 0 else x + 1.6, y, z), 0.8, 1.6, 6, axis=0))
    return parts


#: The orange pipe run: its length (cm) and how far below the ceiling it hangs.
PIPE_LENGTH = 320.0 / CM
PIPE_HANG = 34.0


def pipe_run():
    """Exposed services under a ceiling, 320 units long along X: two orange
    pipes and a dark conduit on hanger rods and strap clamps, flanged at
    each end and in the middle, a valve wheel on the big pipe. The origin
    is the ceiling; it hangs down -Y."""
    half = PIPE_LENGTH / 2.0
    parts = []
    runs = [('pipe_orange', -22.0, 6.0, -8.0), ('pipe_orange', -14.0, 3.6, 10.0), ('plastic_charcoal', -12.0, 1.4,
                                                                                   22.0)]
    for mat, y, r, z in runs:
        parts.append(cylinder(mat, (-half, y, z), 2 * half, r, 20, axis=0))
        if mat == 'pipe_orange':
            for x in (-half + 1.0, 0.0, half - 3.0):
                parts.append(cylinder(mat, (x, y, z), 2.0, r + 2.2, 20, axis=0))
                for k in range(6):
                    a = 2 * math.pi * k / 6
                    parts.append(cylinder('steel_dark', (x - 0.4, y + (r + 1.3) * math.sin(a), z + (r + 1.3) * math.cos(a)),
                                          2.8, 0.5, 6, axis=0))
    for x in np.linspace(-half + 40.0, half - 40.0, 4):
        parts.append(cylinder('steel_dark', (x, -PIPE_HANG + 4.0, 0.0), PIPE_HANG - 4.0, 0.6, 8))
        parts.append(box('steel_dark', (x - 1.5, -PIPE_HANG + 2.0, -18.0), (x + 1.5, -PIPE_HANG + 4.0, 26.0), 0.3,
                         rounds=1))
        parts.append(cylinder('steel_dark', (x, -1.0, 0.0), 1.0, 3.0, 12))
    # A valve on the big pipe.
    vx = half * 0.35
    parts.append(cylinder('pipe_orange', (vx, -22.0 + 6.0, -8.0), 10.0, 2.0, 12))
    wheel = [(vx + 7.0 * math.cos(t), -22.0 + 16.5, -8.0 + 7.0 * math.sin(t)) for t in np.linspace(0, 2 * math.pi, 25)]
    parts += tube('enamel_red', wheel, 0.7, 6, caps=False)
    for t in (0.0, 2.1, 4.2):
        parts += tube('enamel_red', [(vx, -5.5, -8.0), (vx + 7 * math.cos(t), -5.5, -8.0 + 7 * math.sin(t))], 0.5, 6)
    # The ends of the run reach the ceiling (-1) and stop at its y.
    for p in flatten(parts):
        p.v = p.v.copy()
        p.v[:, 1] = np.minimum(p.v[:, 1], 0.0)
    return parts


#: The rock face's size (cm): the control hall's end wall.
ROCK_W, ROCK_H = 1352.0 / CM, 640.0 / CM


def rock_face(seed=51):
    """Rough-hewn granite where the hall is cut into the mountain: a sheet
    of rock ROCK_W by ROCK_H in XY, bulging out towards +Z by up to 90 cm
    in broken facets, drill-hole half-barrels running up it, mapped with
    the granite. Its back is at z 0 and its foot at y 0."""
    rng = np.random.default_rng(seed)
    nx, ny = 150, 72
    xs = np.linspace(-ROCK_W / 2, ROCK_W / 2, nx)
    ys = np.linspace(0.0, ROCK_H, ny)
    X, Y = np.meshgrid(xs, ys, indexing='ij')
    from make_conference_textures import band_noise as _bn
    big = _bn(rng, (nx, ny), 1, 6, 1.2)
    mid = _bn(rng, (nx, ny), 5, 20, 0.6)
    small = _bn(rng, (nx, ny), 16, 50, 0.2)
    facets = np.floor(big * 2.5 + mid * 0.6) / 2.5
    Z = 45.0 + 22.0 * facets + 8.0 * mid + 2.5 * small
    drill = (np.cos(X / 70.0 * 2 * math.pi) > 0.94) * 4.0
    Z = np.clip(Z - drill, 4.0, 95.0)
    edge = np.minimum.reduce([np.clip((X + ROCK_W / 2) / 40.0, 0, 1), np.clip((ROCK_W / 2 - X) / 40.0, 0, 1),
                              np.clip(Y / 20.0, 0, 1), np.clip((ROCK_H - Y) / 30.0, 0, 1)])
    Z = Z * (0.25 + 0.75 * edge)
    P = np.stack([X, Y, Z], axis=-1)
    mesh = surface('rock_granite', P)[0]
    mesh.uv = np.stack([(X / 300.0).ravel(), (Y / 300.0).ravel()], axis=1)
    return [mesh]


def vault_door():
    """A huge round vault door, sealed: a stepped steel frame ring 600 cm
    across set in the wall, the door within it a thick disc of greige
    enamel ringed by machined gear teeth, twenty-four locking bolts run
    out into the frame, a six-spoke hand wheel on its hub, the great hinge
    at its right with its pins, and a drive pinion meshing the teeth at
    the top. Its back is at z 0, its foot at y 0; it faces +Z."""
    R = 300.0
    cy = R
    to_z = rot('x', 90.0)

    def disc(profile, material, segments=96):
        return xf(lathe(material, profile, segments, smooth=30.0), to_z, offset=(0.0, cy, 0.0))
    # Built facing -Z (lathe's axis turned onto Z, depths negative), then
    # mirrored to face +Z at the end.
    parts = [disc([(R - 30.0, -36.0), (R - 6.0, -36.0), (R, -30.0), (R, 0.0), (R - 36.0, 0.0), (R - 36.0, -24.0),
                   (R - 30.0, -30.0)], 'enamel_vault'),
             disc([(R - 40.0, -24.0), (R - 36.0, -24.0), (R - 36.0, 0.0), (R - 40.0, 0.0)], 'recess_dark')]
    # The door: stepped disc faces.
    door = [(R - 41.0, -2.0), (R - 41.0, -44.0), (R - 52.0, -48.0), (R - 120.0, -48.0), (R - 124.0, -54.0),
            (R - 190.0, -54.0), (R - 194.0, -50.0), (60.0, -50.0), (56.0, -58.0), (0.0, -58.0)]
    parts.append(disc(list(reversed(door)) + [(0.0, -2.0)], 'enamel_vault'))
    # Gear teeth round the door's rim (in front of the frame's reveal).
    teeth = 72
    for k in range(teeth):
        a = 2 * math.pi * (k + 0.5) / teeth
        tooth = box('steel_machined', (-4.2, R - 64.0, -54.0), (4.2, R - 52.0, -47.0), 0.8, rounds=2)
        parts.append(xf(tooth, rot('z', math.degrees(a)), offset=(0.0, cy, 0.0)))
    parts.append(disc([(R - 68.0, -55.0), (R - 64.0, -55.0), (R - 64.0, -47.0), (R - 68.0, -47.0)], 'steel_machined'))
    # Locking bolts run out into the frame.
    for k in range(24):
        a = 2 * math.pi * k / 24
        bolt = cylinder('steel_machined', (0.0, R - 48.0, -22.0), 30.0, 7.0, 16)
        parts.append(xf(bolt, rot('z', math.degrees(a)), offset=(0.0, cy, 0.0)))
    # Rivets on the middle step.
    for ring_r, count in ((R - 157.0, 48), (R - 85.0, 64)):
        for k in range(count):
            a = 2 * math.pi * k / count
            parts.append(sphere('steel_machined', (ring_r * math.cos(a), cy + ring_r * math.sin(a), -54.5 if ring_r < R - 120
                                                   else -48.5), 2.2, 4, 8))
    # The hub and its hand wheel.
    parts.append(disc([(0.0, -90.0), (14.0, -90.0), (14.0, -72.0), (30.0, -72.0), (54.0, -66.0), (54.0, -58.0),
                       (0.0, -58.0)], 'steel_machined', 48))
    rim = [(96.0 * math.cos(t), cy + 96.0 * math.sin(t), -104.0) for t in np.linspace(0, 2 * math.pi, 73)]
    parts += tube('steel_machined', rim, 4.5, 12, caps=False)
    for k in range(6):
        a = 2 * math.pi * k / 6 + 0.26
        parts += tube('steel_machined', [(10.0 * math.cos(a), cy + 10.0 * math.sin(a), -88.0),
                                         (96.0 * math.cos(a), cy + 96.0 * math.sin(a), -104.0)], 3.2, 10)
        parts.append(sphere('enamel_red', (96.0 * math.cos(a), cy + 96.0 * math.sin(a), -110.0), 4.0, 6, 10))
    # The hinge at the right, three knuckles on a pin.
    hx = R + 6.0
    for k, (y0, y1) in enumerate(((cy - 190.0, cy - 110.0), (cy - 40.0, cy + 40.0), (cy + 110.0, cy + 190.0))):
        parts.append(cylinder('steel_machined', (hx, y0, -60.0), y1 - y0, 22.0, 32))
        parts.append(box('enamel_vault', (R - 110.0, y0 + 8.0, -62.0), (hx, y1 - 8.0, -40.0), 2.0, rounds=2))
    parts.append(cylinder('steel_machined', (hx, cy - 200.0, -60.0), 400.0, 9.0, 24))
    # The drive pinion at the top, in a housing.
    parts.append(xf(cylinder('steel_machined', (0.0, 0.0, -48.0), 10.0, 28.0, 36, axis=2), offset=(0.0, cy + R - 26.0,
                                                                                                  0.0)))
    parts.append(box('enamel_vault', (-40.0, cy + R - 10.0, -64.0), (40.0, 2 * R, -2.0), 4.0, rounds=3))
    # Hazard bands on the frame's foot: two blocks the door would sit on.
    for sx in (-1.0, 1.0):
        parts.append(box('enamel_vault', (sx * 140.0 - 40.0, 0.0, -50.0), (sx * 140.0 + 40.0, 30.0, 0.0), 2.0,
                         rounds=2))
    parts = [p for p in flatten(parts) if len(p.f)]
    return xfs(parts, np.diag([1.0, 1.0, -1.0]))


def alert_beacon(lit=True):
    """A rotating alert beacon: a dark cast base and a red glass dome with
    its mirror inside, a lamp at the mirror's focus (lit or not). It stands
    on y 0; turned about Y it sweeps its beam round."""
    parts = [lathe('steel_dark', [(0, 0.0), (9.0, 0.0), (9.0, 1.2), (8.0, 2.0), (8.0, 6.0), (0, 6.0)], 32, smooth=40.0),
             lathe('beacon_red', [(0, 6.0), (7.6, 6.0), (7.6, 16.0), (7.0, 22.0), (4.0, 24.6), (0, 25.0)], 32,
                   smooth=50.0),
             cylinder('chrome', (0.0, 6.0, 0.0), 11.0, 0.8, 10)]
    parts.append(box('chrome', (-5.0, 8.0, -3.6), (5.0, 20.0, -3.0), 1.0, rounds=2))
    parts.append(sphere('beacon_lamp' if lit else 'bulb_opal', (0.0, 14.0, -1.2), 2.2, 8, 12))
    if lit:
        parts.append(box('beacon_lamp', (-5.5, 9.0, 6.6), (5.5, 19.0, 7.5), 1.2, rounds=2))
    return parts


def turnstile():
    """A security turnstile, waist high: a brushed steel pedestal 70 cm
    long along Z, a three-armed rotor at its +X side with one arm level
    across the lane, and a pass reader on its top with its slot and a
    green lamp. Lane along Z, at +X."""
    s = 'aluminium_satin'
    parts = [box(s, (-14.0, 0.0, -35.0), (14.0, 92.0, 35.0), 2.0, rounds=3),
             box('plastic_black', (-14.5, 0.0, -35.5), (14.5, 4.0, 35.5), 1.0, rounds=2),
             box('plastic_black', (-12.0, 92.0, -30.0), (12.0, 96.0, 18.0), 1.0, rounds=2),
             box('plastic_charcoal', (-8.0, 96.0, -24.0), (8.0, 104.0, 0.0), 1.5, rounds=3),
             box('recess_dark', (-5.0, 103.6, -20.0), (5.0, 104.3, -6.0), 0.2, rounds=1),
             sphere('lamp_green', (0.0, 100.0, 0.5), 1.2, 6, 10),
             sphere('lamp_off', (4.0, 100.0, 0.5), 1.2, 6, 10)]
    # The rotor, its axis tilted 45 degrees out of the pedestal.
    hub_at = np.array([14.0, 82.0, 0.0])
    axis = _unit(np.array([1.0, -1.0, 0.0]))
    parts.append(xf(cylinder('chrome', (0.0, 0.0, 0.0), 10.0, 6.0, 24), rot('z', -135.0), offset=hub_at))
    start = hub_at + axis * 9.0
    for k in range(3):
        # The arms on a cone round the axis, the first level across the lane.
        a = math.radians(120.0 * k)
        d = np.array([1.0, 0.0, 0.0])
        d = (d * math.cos(a) + np.cross(axis, d) * math.sin(a) + axis * np.dot(axis, d) * (1 - math.cos(a)))
        parts += tube('chrome', [start, start + d * 50.0], 1.6, 12)
        parts.append(sphere('chrome', start + d * 50.0, 1.9, 6, 10))
    return parts


def cctv_monitors():
    """The checkpoint's closed-circuit monitors: four small grey-screened
    sets in a steel frame, two over two, their screens lit a cold grey."""
    parts = [box('enamel_gunmetal', (-38.0, 0.0, -20.0), (38.0, 64.0, 18.0), 1.0, rounds=2)]
    for r in range(2):
        for c in range(2):
            x, y = -36.0 + c * 37.0, 2.0 + r * 31.0
            parts.append(box('plastic_charcoal', (x, y, -18.0), (x + 35.0, y + 29.0, 20.0), 2.0, rounds=3))
            parts.append(box('crt_mask', (x + 4.0, y + 5.0, 19.6), (x + 27.0, y + 25.0, 20.3), 0.5, rounds=2))
            nu, nv = 8, 8
            P = np.zeros((nu, nv, 3))
            for i in range(nu):
                for j in range(nv):
                    xx = x + 5.0 + 21.0 * i / (nu - 1)
                    yy = y + 6.0 + 18.0 * j / (nv - 1)
                    P[i, j] = (xx, yy, 20.4 + 0.6 * (1 - ((i / (nu - 1)) * 2 - 1) ** 2) * (1 - ((j / (nv - 1)) * 2 - 1) ** 2))
            parts += surface('cctv_screen', P)
            for k in range(2):
                parts.append(cylinder('plastic_black', (x + 31.0, y + 8.0 + k * 9.0, 19.8), 1.2, 1.4, 12, axis=2))
    return parts


def supervisor_chair():
    """The supervisor's chair: a big high-backed swivel in buttoned black
    leather, padded arms, on a polished five-star base. Faces +Z."""
    L = 'leather_black'
    parts = _five_star(36.0, 30.0, 8.0, 6.0, caster_seed=7)
    parts.append(cylinder('chrome', (0.0, 28.0, 0.0), 14.0, 2.6, 20))
    parts.append(box('plastic_black', (-22.0, 40.0, -22.0), (22.0, 44.0, 22.0), 1.0, rounds=2))
    parts.append(box(L, (-30.0, 43.0, -26.0), (30.0, 56.0, 30.0), 6.0, puff=2.5))
    back = box(L, (-32.0, 50.0, -36.0), (32.0, 128.0, -18.0), 9.0, puff=3.0)
    back = deform(back, lambda v: v + np.stack([np.zeros(len(v)), np.zeros(len(v)),
                                                -0.10 * np.clip(v[:, 1] - 50.0, 0, None) - 0.004 * v[:, 0] ** 2], 1))
    parts.append(back)
    for y in (70.0, 90.0, 110.0):
        for x in (-16.0, 0.0, 16.0):
            z = -18.0 - 0.10 * (y - 50.0) + 2.2 - 0.004 * x * x
            parts.append(sphere(L, (x, y, z), 1.2, 4, 8))
    for sx in (-1.0, 1.0):
        parts.append(box(L, (sx * 34.0 - 6.0, 62.0, -20.0), (sx * 34.0 + 6.0, 72.0, 26.0), 4.0, puff=1.0))
        parts.append(box('chrome', (sx * 34.0 - 1.5, 48.0, 14.0), (sx * 34.0 + 1.5, 62.5, 18.0), 0.8, rounds=2))
        parts.append(box('chrome', (sx * 34.0 - 1.5, 48.0, -18.0), (sx * 34.0 + 1.5, 62.5, -14.0), 0.8, rounds=2))
    return parts


HALLS_MODELS = {
    'Steel_Desk_70s_Grey.obj': (steel_desk_grey, 'Grey steel office desk 152x76 cm, dark lino top, drawers to +Z.'),
    'Rotary_Phone_70s_Black.obj': (_phone('plastic_black'), 'Black rotary desk telephone, dial faces +Z.'),
    'Rotary_Phone_70s_Red.obj': (_phone('plastic_red'), 'Red rotary desk telephone, dial faces +Z.'),
    'Rotary_Phone_70s_Cream.obj': (_phone('plastic_cream'), 'Cream rotary desk telephone, dial faces +Z.'),
    'Pendant_Dome_Black_70s.obj': ((lambda: dome_pendant(PENDANT_LONG)),
                                   'Black enamel dome pendant on a long rod, lit; hangs -Y from the ceiling at y 0.'),
    'Pendant_Dome_Black_70s_Off.obj': ((lambda: dome_pendant(PENDANT_LONG, lit=False)),
                                       'Black enamel dome pendant on a long rod, switched off; hangs -Y from y 0.'),
    'Pendant_Dome_White_70s.obj': ((lambda: dome_pendant(PENDANT_SHORT, 'enamel_white')),
                                   'White enamel dome pendant on a short rod, lit; hangs -Y from the ceiling at y 0.'),
    'File_Bank_70s.obj': (filing_bank, 'Bank of 4-drawer vertical files, four each side back to back, drawers +Z and -Z.'),
    'Card_Index_Cabinet_70s.obj': (card_index_cabinet, 'Card-index cabinet of sixty small drawers, drawers face +Z.'),
    'Card_File_Box_70s.obj': (card_file_box, 'Open desk box of index cards with tab cards, length along Z.'),
    'Wire_Tray_70s.obj': (wire_tray, 'Two-tier black wire letter tray with papers in it, length along Z.'),
    'Phone_Cord_Drop_70s.obj': (phone_cord_drop, 'Telephone line from a desk top (y 0) up to a ceiling rose, leaning +X -Z.'),
    'Comms_Console_70s.obj': (comms_console, 'Communications console 180 cm: desk and raked lamp panel; operator at +Z.'),
    'Processor_Cabinet_70s.obj': (processor_cabinet, 'Freestanding computer cabinet in a walnut frame: amber CRT, scope, '
                                                     'push-buttons, teal doors; faces +Z.'),
    'Register_Console_70s.obj': (register_console, 'Cream register console: lamp registers and toggles, tape reader; '
                                                   'faces +Z.'),
    'I_Beam_Perforated.obj': (perforated_beam, 'Steel I-beam with round holes in its web, the halls\' span, along X.'),
    'Pipe_Run_Orange_70s.obj': (pipe_run, 'Orange pipes and a conduit on hangers, 320 units along X; hangs -Y from y 0.'),
    'Rock_Face.obj': (rock_face, 'Rough-hewn granite face in XY bulging to +Z, the control hall\'s end wall.'),
    'Vault_Door_Round.obj': (vault_door, 'Huge round geared vault door in its frame, sealed; faces +Z.'),
    'Alert_Beacon_70s.obj': (alert_beacon, 'Red rotating alert beacon, lit; stands on y 0.'),
    'Alert_Beacon_70s_Off.obj': ((lambda: alert_beacon(False)), 'Red rotating alert beacon, off; stands on y 0.'),
    'Turnstile_70s.obj': (turnstile, 'Security turnstile with pass reader; lane along Z at +X.'),
    'CCTV_Monitors_70s.obj': (cctv_monitors, 'Four closed-circuit monitors in a steel frame, screens +Z.'),
    'Supervisor_Chair_70s.obj': (supervisor_chair, 'High-backed black leather swivel chair (faces +Z).'),
}
MODELS.update(HALLS_MODELS)

# --- the halls' fittings: stairs, railings, blinds, shelving and what lies about ---

MATERIALS.update({
    'steel_tread': ((0.36, 0.37, 0.36), (0.6, 0.6, 0.6), 160.0, 0.40, 0.7),
    'paint_yellow': ((0.86, 0.66, 0.10), (0.5, 0.5, 0.5), 140.0, 0.36, 0.0),
    'blind_beige': ((0.80, 0.75, 0.62), (0.6, 0.6, 0.6), 200.0, 0.30, 0.4),
    'binder_red': ((0.62, 0.12, 0.08), (0.3, 0.3, 0.3), 60.0, 0.50, 0.0),
    'binder_blue': ((0.14, 0.22, 0.42), (0.3, 0.3, 0.3), 60.0, 0.50, 0.0),
    'binder_green': ((0.22, 0.34, 0.20), (0.3, 0.3, 0.3), 60.0, 0.50, 0.0),
    'binder_black': ((0.06, 0.06, 0.06), (0.3, 0.3, 0.3), 60.0, 0.50, 0.0),
    'board_grey': ((0.55, 0.53, 0.48), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'fanfold_green': ((0.80, 0.88, 0.80), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'tweed_brown': ((0.34, 0.26, 0.18), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'tweed_grey': ((0.36, 0.36, 0.34), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'emergency_lens': ((0.95, 0.95, 0.90), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0, ('d 1.0', 'Ke 0.25 0.25 0.22')),
})

#: The steel stair: rise and run (cm), its width, and its twelve steps.
STAIR_RISE, STAIR_RUN, STAIR_WIDTH, STAIR_STEPS = 192.0 / CM, 264.0 / CM, 64.0 / CM, 12


def steel_stair():
    """An open steel stair from a hall's floor to its gallery, 12 steps up
    along +Z: channel stringers, chequer-plate treads with yellow nosings
    and no risers, round handrails on posts both sides. Its foot is at
    z 0, y 0; the top tread is level with the gallery at STAIR_RISE."""
    h, g = STAIR_RISE / STAIR_STEPS, STAIR_RUN / STAIR_STEPS
    w = STAIR_WIDTH / 2.0
    s = h / g
    parts = []
    top0 = -(h + 4.0) / s
    bot0 = (24.0 - h) / s
    yb = h - 24.0 + STAIR_RUN * s
    stringer = [(top0, 0.0), (bot0, 0.0), (STAIR_RUN, yb), (STAIR_RUN, STAIR_RISE + 4.0),
                ((STAIR_RISE - h) / s, STAIR_RISE + 4.0)]
    for x in (w + 5.0, -w):
        parts.append(prism('steel_beam', stringer, (x, 0.0, 0.0), (0, 0, 1), (0, 1, 0), 5.0))
    for i in range(STAIR_STEPS):
        y = (i + 1) * h
        parts.append(box('steel_tread', (-w, y - 3.0, i * g), (w, y, (i + 1) * g + 1.0), 0.4, rounds=1))
        parts.append(box('paint_yellow', (-w + 0.5, y - 3.2, i * g - 0.2), (w - 0.5, y + 0.15, i * g + 4.0), 0.3,
                         rounds=1))
        for k in range(int(2 * w // 6)):
            x = -w + 4.0 + k * 6.0
            parts.append(box('steel_tread', (x, y - 0.05, i * g + 6.0), (x + 3.0, y + 0.35, (i + 1) * g - 3.0), 0.15,
                             rounds=1))
    for x in (w + 2.5, -w - 2.5):
        posts = []
        for i in (0, 4, 8, 11):
            y = (i + 1) * h
            z = i * g + g / 2.0
            parts.append(cylinder('steel_beam', (x, y, z), 92.0, 2.0, 12))
            posts.append((x, y + 92.0, z))
        rail = [np.array(posts[0]) + (0.0, -h * 1.2, -g * 1.2)] + posts[:-1] + [posts[-1],
                                                                                 (x, posts[-1][1], STAIR_RUN)]
        parts += tube('pipe_orange', [tuple(p) for p in rail], 2.4, 12)
        mid = [(p[0], p[1] - 46.0, p[2]) for p in rail]
        parts += tube('pipe_orange', [tuple(p) for p in mid[1:-1]], 1.6, 10)
    return parts


#: The gallery railing between two columns (cm), and a short one for a
#: stair's landing bay.
RAIL_LONG, RAIL_SHORT = 272.0 / CM, 200.0 / CM


def gallery_railing(length=RAIL_LONG):
    """A gallery's railing, *length* along X, centred: square dark steel
    posts on a hazard-yellow toe plate, a round orange top rail at 107 cm
    and a middle rail."""
    half = length / 2.0
    parts = [box('paint_yellow', (-half, 0.0, -0.6), (half, 12.0, 0.6), 0.2, rounds=1)]
    n = max(2, int(round(length / 100.0)))
    for k in range(n + 1):
        x = -half + 3.0 + (length - 6.0) * k / n
        parts.append(box('steel_beam', (x - 2.5, 0.0, -2.5), (x + 2.5, 104.0, 2.5), 0.6, rounds=2))
    parts += tube('pipe_orange', [(-half, 107.0, 0.0), (half, 107.0, 0.0)], 3.0, 14)
    parts += tube('pipe_orange', [(-half + 3.0, 56.0, 0.0), (half - 3.0, 56.0, 0.0)], 1.8, 10)
    for x in (-half, half):
        parts.append(sphere('pipe_orange', (x, 107.0, 0.0), 3.0, 6, 12))
    return parts


def venetian_blind(width=60.0 / CM, drop=50.0 / CM):
    """A venetian blind, beige aluminium slats tilted half open, a head rail,
    ladder tapes and the pull cord with its acorn. It hangs -Y from its head
    at y 0, centred on x, in the XY plane."""
    half = width / 2.0
    parts = [box('blind_beige', (-half - 1.0, -4.0, -2.5), (half + 1.0, 0.0, 2.5), 0.8, rounds=2)]
    y = -6.0
    tilt = rot('x', 35.0)
    while y > -drop + 3.0:
        slat = box('blind_beige', (-half, -0.15, -2.3), (half, 0.15, 2.3), 0.12, rounds=1)
        parts.append(xf(slat, tilt, offset=(0.0, y, 0.0)))
        y -= 3.2
    parts.append(box('blind_beige', (-half, y - 1.2, -1.8), (half, y + 0.4, 1.8), 0.6, rounds=2))
    for x in (-half * 0.7, 0.0, half * 0.7):
        for z in (-2.4, 2.4):
            parts.append(box('label_card', (x - 0.6, y, z - 0.05), (x + 0.6, 0.0, z + 0.05), 0.02, rounds=1))
    parts += tube('label_card', [(half - 4.0, -3.0, 2.8), (half - 4.0, -drop - 18.0, 2.8)], 0.18, 5)
    parts.append(sphere('walnut', (half - 4.0, -drop - 19.5, 2.8), 1.2, 6, 10))
    return parts


def shelving_binders(seed=61):
    """Grey slotted-angle steel shelving, 90 cm, six shelves of ring binders,
    lever-arch files, box files and manuals, some leaning, a stack of
    printout on the top. Front +Z."""
    rng = np.random.default_rng(seed)
    W, D, H = 90.0, 38.0, 200.0
    parts = []
    for x in (-W / 2, W / 2 - 3.5):
        for z in (-D / 2, D / 2 - 3.5):
            parts.append(box('enamel_grey', (x, 0.0, z), (x + 3.5, H, z + 3.5), 0.3, rounds=1))
            for y in np.arange(8.0, H, 5.0):
                parts.append(box('recess_dark', (x + 1.2, y, z + 3.45 if z > 0 else z - 0.05),
                                 (x + 2.3, y + 2.0, z + 3.55 if z > 0 else z + 0.05), 0.1, rounds=1))
    shelves = [6.0, 42.0, 78.0, 114.0, 150.0, 186.0]
    for y in shelves:
        parts.append(box('enamel_grey', (-W / 2, y - 1.5, -D / 2), (W / 2, y, D / 2), 0.3, rounds=1))
    mats = ['binder_red', 'binder_blue', 'binder_green', 'binder_black', 'board_grey', 'paper_manila']
    for y in shelves[:-1]:
        x = -W / 2 + 4.0
        while x < W / 2 - 10.0:
            kind = rng.random()
            mat = mats[rng.integers(0, len(mats))]
            if kind < 0.6:
                t, h, d = 7.5, 31.5, 28.0
            elif kind < 0.85:
                t, h, d = rng.uniform(2.0, 4.0), rng.uniform(21.0, 29.0), 22.0
            else:
                t, h, d = 9.0, 26.0, 33.0
            h = min(h, 33.0)
            if x + t > W / 2 - 4.0:
                break
            lean = rng.random() < 0.08
            b = box(mat, (0.0, 0.0, -d / 2), (t, h, d / 2), 0.4, rounds=1)
            label = box('label_card', (1.0, h * 0.55, d / 2 - 0.05), (t - 1.0, h * 0.8, d / 2 + 0.1), 0.05, rounds=1)
            ring = cylinder('recess_dark', (t / 2, h * 0.3, d / 2 - 0.1), 0.3, min(1.4, t / 3), 10, axis=2)
            piece = [b, label, ring] if t > 5.0 else [b, label]
            m = rot('z', -12.0) if lean else None
            parts += xfs(piece, m, offset=(x + (2.0 if lean else 0.0), y, D / 2 - d / 2 - 2.0))
            x += t + (6.0 if lean else rng.uniform(0.0, 0.6))
            if rng.random() < 0.06:
                x += rng.uniform(4.0, 14.0)
    for k in range(14):
        parts.append(box('fanfold_green' if k % 2 else 'paper_white', (-30.0, 186.0 + k * 0.5, -14.0),
                         (8.0, 186.5 + k * 0.5, 14.0), 0.05, rounds=1))
    return parts


def fanfold_stack(seed=62):
    """A stack of fanfold printout, green-barred, on the floor or a desk:
    the folds showing at the ends, the top sheet torn off crooked."""
    rng = np.random.default_rng(seed)
    parts = []
    y = 0.0
    for k in range(40):
        dx = rng.uniform(-0.4, 0.4)
        parts.append(box('fanfold_green' if k % 3 else 'paper_white', (-19.0 + dx, y, -14.0), (19.0 + dx, y + 0.45, 14.0),
                         0.2, rounds=1))
        y += 0.45
    top = box('fanfold_green', (-19.0, y, -14.0), (19.0, y + 0.1, 14.0), 0.05, rounds=1)
    parts.append(xf(top, rot('y', 7.0), offset=(1.0, 0.0, 0.5)))
    for k in range(5):
        parts.append(box('recess_dark', (-19.4, 0.4 + k * 3.8, -12.5), (-19.0, 0.8 + k * 3.8, 12.5), 0.05, rounds=1))
    return parts


def punch_card_tray(seed=63):
    """A long steel tray of punched cards, two coloured guide cards and a
    follower block at the back."""
    rng = np.random.default_rng(seed)
    parts = [box('enamel_desk_grey', (-5.0, 0.0, -24.0), (5.0, 6.0, 24.0), 0.4, rounds=2),
             box('recess_dark', (-4.4, 1.0, -23.4), (4.4, 6.1, 23.4), 0.2, rounds=1)]
    z = -22.0
    while z < 18.0:
        mat = 'card_tab_red' if rng.random() < 0.03 else 'paper_manila'
        parts.append(box(mat, (-4.1, 1.0, z), (4.1, 9.3, z + 0.18), 0.03, rounds=1))
        z += 0.5
    parts.append(box('enamel_desk_grey', (-4.2, 1.0, z + 0.5), (4.2, 7.5, z + 3.0), 0.4, rounds=2))
    return parts


def _jacket(material):
    """A suit jacket hung over a task chair's back shell."""
    rng = np.random.default_rng(64)
    nu, nv = 18, 26
    P = np.zeros((nu, nv, 3))
    for i in range(nu):
        x = -23.0 + 46.0 * i / (nu - 1)
        for j in range(nv):
            t = j / (nv - 1.0)
            # Down the front of the shell, over its top and down its back.
            if t < 0.3:
                y, z = 78.0 + (t / 0.3) * 12.0, -19.0 - (t / 0.3) * 1.2
            elif t < 0.45:
                a = (t - 0.3) / 0.15 * math.pi
                y, z = 90.0 + 2.6 * math.sin(a), -20.2 - 4.4 * (1 - math.cos(a)) / 2.0
            else:
                y, z = 90.0 - (t - 0.45) / 0.55 * 50.0, -24.6 - (t - 0.45) * 6.0
            bend = 36.0 * (1.0 - math.cos(x / 36.0))
            P[i, j] = (x * (1.0 + 0.1 * max(0.0, 0.5 - t)), y, z + bend + rng.uniform(-0.2, 0.2) - (1.4 if t > 0.45 else 0.0))
    parts = surface(material, P, double=True, gap=0.8)
    for sx in (-1.0, 1.0):
        sleeve = bezier((sx * 22.0, 88.0, -24.0), (sx * 26.0, 70.0, -26.0), (sx * 24.0, 55.0, -27.0),
                        (sx * 23.0, 44.0, -26.0), 12)
        parts += tube(material, sleeve, 3.6, 10)
    return parts


def task_chair_coat(material='tweed_brown'):
    return lambda: task_chair() + _jacket(material)


def emergency_light():
    """A wall-mounted maintained emergency light: a cream box with two
    lamp heads and a small lit lens, back at z 0, faces +Z."""
    parts = [box('plastic_cream', (-16.0, 0.0, 0.0), (16.0, 10.0, 7.0), 1.2, rounds=2),
             box('emergency_lens', (-6.0, 1.5, 6.6), (6.0, 6.0, 7.4), 0.6, rounds=2),
             box('label_card', (-14.0, 7.0, 6.8), (14.0, 9.0, 7.1), 0.1, rounds=1)]
    for sx in (-1.0, 1.0):
        head = [lathe('plastic_cream', [(0, 0.0), (3.6, 0.0), (4.2, 5.0), (0, 5.0)], 20, smooth=40.0),
                cylinder('bulb_opal', (0.0, 5.0, 0.0), 0.3, 3.6, 20)]
        parts += xfs(head, rot('x', 120.0), offset=(sx * 11.0, 2.0, 7.0))
    return xfs(parts, offset=(0.0, 4.4, 0.0))


def fire_bell():
    """A red fire alarm bell on its back plate, with a break-glass call
    point under it. Back at z 0, faces +Z, foot at y 0."""
    parts = [box('enamel_red', (-7.0, 0.0, 0.0), (7.0, 14.0, 4.0), 0.6, rounds=2),
             box('glass_clear', (-4.5, 3.0, 3.9), (4.5, 11.0, 4.4), 0.2, rounds=1),
             box('label_card', (-3.6, 4.0, 3.8), (3.6, 10.0, 4.0), 0.1, rounds=1),
             box('steel_dark', (-6.0, 26.0, 0.0), (6.0, 38.0, 1.5), 0.6, rounds=2)]
    gong = lathe('enamel_red', [(0, 0.0), (10.0, 0.0), (11.0, 1.0), (11.0, 5.5), (10.2, 6.0), (0, 6.0)], 40,
                 smooth=50.0)
    parts.append(xf(gong, rot('x', 90.0), offset=(0.0, 32.0, 1.5)))
    parts.append(sphere('chrome', (0.0, 32.0, 8.0), 1.6, 6, 10))
    return parts


HALLS_MODELS_2 = {
    'Steel_Stair_70s.obj': (steel_stair, 'Open steel stair, 12 steps up along +Z to a gallery 192 units high.'),
    'Gallery_Railing_272.obj': (gallery_railing, 'Gallery railing 272 units along X: posts, toe plate, orange rails.'),
    'Gallery_Railing_200.obj': ((lambda: gallery_railing(RAIL_SHORT)),
                                'Gallery railing 200 units along X: posts, toe plate, orange rails.'),
    'I_Beam_Perforated_1212.obj': ((lambda: perforated_beam(1212.0 / CM)),
                                   'Steel I-beam with round holes in its web, 1212 units along X.'),
    'Venetian_Blind_70s.obj': (venetian_blind, 'Beige venetian blind 60 units wide, half open; hangs -Y from its head.'),
    'Shelving_Binders_70s.obj': (shelving_binders, 'Grey steel shelving full of binders, files and manuals, front +Z.'),
    'Fanfold_Stack_70s.obj': (fanfold_stack, 'Stack of green-barred fanfold printout.'),
    'Punch_Card_Tray_70s.obj': (punch_card_tray, 'Steel tray of punched cards, length along Z.'),
    'Task_Chair_70s_Coat.obj': (task_chair_coat(), "Typist's swivel chair with a brown tweed jacket over its back."),
    'Task_Chair_70s_Coat_Grey.obj': (task_chair_coat('tweed_grey'), "Typist's swivel chair with a grey jacket over its back."),
    'Emergency_Light_70s.obj': (emergency_light, 'Wall-mounted twin-head emergency light, back at z 0, faces +Z.'),
    'Fire_Bell_70s.obj': (fire_bell, 'Red fire bell over a break-glass call point, back at z 0, faces +Z.'),
}
MODELS.update(HALLS_MODELS_2)
HALLS_MODELS.update(HALLS_MODELS_2)


# Blackboards: every board in the building is slate, never a whiteboard.
MATERIALS.update({
    'slate_ops': ((0.80, 0.80, 0.80), (0.08, 0.08, 0.08), 8.0, 0.88, 0.0, ('d 1.0', 'map_Kd blackboard_ops.png')),
    'slate_section': ((0.80, 0.80, 0.80), (0.08, 0.08, 0.08), 8.0, 0.88, 0.0,
                      ('d 1.0', 'map_Kd blackboard_section.png')),
    'oak_frame': ((0.42, 0.27, 0.14), (0.3, 0.3, 0.3), 60.0, 0.55, 0.0),
    'chalk_white': ((0.92, 0.91, 0.86), (0.02, 0.02, 0.02), 4.0, 0.97, 0.0),
    'chalk_yellow': ((0.90, 0.80, 0.40), (0.02, 0.02, 0.02), 4.0, 0.97, 0.0),
    'felt_grey': ((0.30, 0.30, 0.31), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0),
})


def blackboard(material='slate_ops'):
    """A wall blackboard, 240 x 120 cm of green-black slate written on in
    chalk (*material*, mapped for its picture), in a plain oak frame, with
    an oak chalk ledge holding sticks of chalk, a stub or two and a felt
    duster on its wooden back. Back at z = 0, the ledge's brackets on
    y 0; it faces +Z."""
    w, h, y0 = 240.0, 120.0, 6.0
    parts = [box('oak_frame', (-w / 2.0, y0, 0.0), (w / 2.0, y0 + h, 1.6), 0.3, rounds=1),
             textured_quad(material, (-w / 2.0 + 4.0, y0 + 4.0, 1.65), (w - 8.0, 0, 0), (0, h - 8.0, 0),
                           steps=(4, 2))]
    for lo, hi in (((-w / 2.0, y0, 1.6), (w / 2.0, y0 + 4.0, 3.2)),
                   ((-w / 2.0, y0 + h - 4.0, 1.6), (w / 2.0, y0 + h, 3.2)),
                   ((-w / 2.0, y0 + 4.0, 1.6), (-w / 2.0 + 4.0, y0 + h - 4.0, 3.2)),
                   ((w / 2.0 - 4.0, y0 + 4.0, 1.6), (w / 2.0, y0 + h - 4.0, 3.2))):
        parts.append(box('oak_frame', lo, hi, 0.4, rounds=2))
    # The ledge: a shelf with a lip on three brackets.
    parts += [box('oak_frame', (-w / 2.0 + 2.0, y0 - 1.2, 0.0), (w / 2.0 - 2.0, y0, 9.0), 0.4, rounds=2),
              box('oak_frame', (-w / 2.0 + 2.0, y0 - 1.2, 8.0), (w / 2.0 - 2.0, y0 + 1.4, 9.2), 0.4, rounds=2)]
    for x in (-w / 2.0 + 14.0, 0.0, w / 2.0 - 16.0):
        parts.append(box('oak_frame', (x, 0.0, 0.0), (x + 2.0, y0 - 1.2, 7.0), 0.3, rounds=1))
    for x, length, mat in ((-60.0, 8.0, 'chalk_white'), (-48.0, 3.5, 'chalk_white'), (-40.0, 8.0, 'chalk_yellow'),
                           (52.0, 5.0, 'chalk_white'), (70.0, 2.5, 'chalk_white')):
        parts.append(cylinder(mat, (x, y0 + 0.55, 4.5), length, 0.55, 10, axis=0))
    parts += [box('walnut_end', (8.0, y0 + 1.6, 1.8), (22.0, y0 + 4.4, 7.2), 0.5, rounds=2),
              box('felt_grey', (8.3, y0, 2.1), (21.7, y0 + 1.7, 6.9), 0.3, rounds=1)]
    return parts


HALLS_MODELS_3 = {
    'Blackboard_70s.obj': (blackboard, 'Wall blackboard written up in chalk, oak frame and chalk ledge; back z 0, faces +Z.'),
    'Blackboard_70s_Section.obj': ((lambda: blackboard('slate_section')),
                                   "A section's wall blackboard: the backlog in chalk tallies; back z 0, faces +Z."),
}
MODELS.update(HALLS_MODELS_3)
HALLS_MODELS.update(HALLS_MODELS_3)
# === end of the halls' models ======================================================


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
PICTURES = {'whiteboard_notes.png': office_paper.whiteboard_notes, 'clock_face.png': office_paper.clock_face,
            # The halls' rock face (tools/halls_pictures.py).
            'rock_face.png': lambda: __import__('halls_pictures').rock_hewn(),
            'blackboard_ops.png': lambda: __import__('halls_pictures').blackboard_ops(),
            'blackboard_section.png': lambda: __import__('halls_pictures').blackboard_section()}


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
