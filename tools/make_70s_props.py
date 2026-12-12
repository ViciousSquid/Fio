#!/usr/bin/env python3
"""Make late-1970s office desk props into ``assets/1970s.fiopak``.

Coffee mugs (speckled stoneware with a drip glaze, glossy burnt orange,
mustard, avocado, cream with brown bands, a flower-band mug, a tall diner
mug, smoked glass, a speckled enamel camping mug), a cup and saucer, a
coffee-ring stain and a coffee set on a tray; hardboard, plastic and
aluminium clipboards with spring clips and printed forms; glass, brass,
copper, melamine, ceramic, chrome, beanbag and pedestal ashtrays with
cigarette butts and ash; a cigarette packet and a box of matches. Generic
period pieces: no makes, marks or brands.

Built with the shapes of tools/make_70s_models.py, plus a few made here: a
surface of revolution with any angles, a warp of each point, and texture
coordinates (``revolve``), a strip swept with its own cross-section at each
point (``strip``), a flat plate with a hole (``holed_plate``) and a warp
that carries normals with it (``warp``). The printed forms, the mug glazes,
the packet and the matchbox label are small pictures drawn here with PIL
and packed beside the models.

Everything is modelled in centimetres and written in Fio units (times CM),
Y up, resting on y 0, centred on x and z. Mug handles point to +X. A
clipboard lies flat with its clip towards -Z (the top of the page away from
someone sitting at +Z); the hanging one stands in XY with its back at
z = 0, facing +Z. The materials are in ``office_1970s_props.mtl`` (HD_High's
roughness and metalness in ``Pr`` / ``Pm``, the ember's glow in ``Ke``).

    python3 tools/make_70s_props.py [OUT_DIR]
    (default: into assets/1970s.fiopak under assets/models/1970s/props/;
    with OUT_DIR, loose files for preview)
"""

from __future__ import annotations

import io
import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_70s_models as m70  # noqa: E402
import make_office_pack  # noqa: E402
from make_70s_models import (CM, FOLDER, MATERIALS, PACK, Mesh, bezier, box, circle,  # noqa: E402
                             cylinder, flatten, rot, rrect, sphere, surface, textured_quad, tube,
                             wind_by_normals)

MTL = 'office_1970s_props.mtl'
PROPS_FOLDER = FOLDER + 'props/'
FONT_DIR = os.path.join(HERE, 'fonts')


def _copy(name):
    return MATERIALS[name]


def _tex(name, kd):
    """The start of a textured material's entry: *kd* is its colour where
    the texture *name* is not drawn (the texture stands in for it)."""
    assert name in TEXTURES, name
    return (kd,)


TEXTURES = ('prop_stoneware_drip.png', 'prop_mug_flower.png', 'prop_enamel_speckle.png',
            'prop_form_requisition.png', 'prop_form_pink.png', 'prop_form_yellow.png',
            'prop_form_ledger.png', 'prop_form_checklist.png', 'prop_cigarette_pack.png',
            'prop_matchbox.png', 'prop_out_of_order.png', 'prop_copy_spoiled.png', 'prop_ream_wrapper.png')

# name: (Kd, Ks, Ns, Pr, Pm[, extra MTL lines]) -- as make_70s_models.
PROP_MATERIALS = {
    # metals
    'chrome': _copy('chrome'),
    'aluminium_satin': _copy('aluminium_satin'),
    'steel_dark': _copy('steel_dark'),
    'brass': _copy('brass'),
    'copper': ((0.80, 0.47, 0.32), (0.9, 0.7, 0.6), 250.0, 0.30, 1.0),
    'steel_satin': ((0.70, 0.70, 0.71), (0.8, 0.8, 0.8), 250.0, 0.22, 1.0),
    'steel_black_enamel': ((0.035, 0.035, 0.038), (0.6, 0.6, 0.6), 200.0, 0.28, 0.2),
    'foil_silver': ((0.82, 0.82, 0.80), (1.0, 1.0, 1.0), 300.0, 0.30, 1.0),
    # plastics, rubber, fabric
    'plastic_black': _copy('plastic_black'),
    'recess_dark': _copy('recess_dark'),
    'rubber_black': _copy('rubber_black'),
    'plastic_cream': _copy('plastic_cream'),
    'plastic_orange': ((0.86, 0.38, 0.07), (0.5, 0.5, 0.5), 160.0, 0.28, 0.0),
    'plastic_brown': ((0.27, 0.15, 0.075), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_clear': ((0.88, 0.90, 0.90), (1.0, 1.0, 1.0), 600.0, 0.06, 0.0, ('d 0.45',)),
    'plastic_blue': ((0.08, 0.16, 0.55), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'ink_blue': ((0.05, 0.09, 0.40), (0.3, 0.3, 0.3), 60.0, 0.40, 0.0),
    'melamine_orange': ((0.88, 0.40, 0.07), (0.8, 0.8, 0.8), 400.0, 0.14, 0.0),
    'melamine_brown': ((0.29, 0.16, 0.075), (0.8, 0.8, 0.8), 400.0, 0.15, 0.0),
    'fabric_corduroy': ((0.40, 0.24, 0.12), (0.03, 0.03, 0.03), 4.0, 0.95, 0.0),
    'fabric_bean_orange': ((0.74, 0.31, 0.08), (0.03, 0.03, 0.03), 4.0, 0.93, 0.0),
    # ceramics and glazes
    'stoneware_drip': _tex('prop_stoneware_drip.png', (0.62, 0.48, 0.34)) + (
        (0.7, 0.7, 0.7), 260.0, 0.18, 0.0, ('d 1.0', 'map_Kd prop_stoneware_drip.png')),
    'glaze_brown_dark': ((0.22, 0.11, 0.05), (0.9, 0.9, 0.9), 400.0, 0.10, 0.0),
    'glaze_burnt_orange': ((0.80, 0.32, 0.07), (0.9, 0.9, 0.9), 500.0, 0.08, 0.0),
    'glaze_mustard': ((0.80, 0.59, 0.13), (0.9, 0.9, 0.9), 400.0, 0.12, 0.0),
    'glaze_avocado': ((0.42, 0.46, 0.15), (0.9, 0.9, 0.9), 400.0, 0.12, 0.0),
    'glaze_cream': ((0.92, 0.88, 0.75), (0.9, 0.9, 0.9), 400.0, 0.11, 0.0),
    'glaze_brown': ((0.34, 0.17, 0.075), (0.9, 0.9, 0.9), 400.0, 0.11, 0.0),
    'glaze_white': ((0.93, 0.93, 0.90), (0.9, 0.9, 0.9), 500.0, 0.09, 0.0),
    'glaze_flower': _tex('prop_mug_flower.png', (0.90, 0.80, 0.68)) + (
        (0.9, 0.9, 0.9), 500.0, 0.09, 0.0, ('d 1.0', 'map_Kd prop_mug_flower.png')),
    'glaze_buff': ((0.87, 0.81, 0.67), (0.8, 0.8, 0.8), 350.0, 0.14, 0.0),
    'glaze_oatmeal': ((0.78, 0.70, 0.56), (0.6, 0.6, 0.6), 200.0, 0.24, 0.0),
    'porcelain_cream': ((0.95, 0.92, 0.84), (1.0, 1.0, 1.0), 600.0, 0.07, 0.0),
    'clay_unglazed': ((0.60, 0.49, 0.37), (0.05, 0.05, 0.05), 6.0, 0.85, 0.0),
    'clay_unglazed_light': ((0.83, 0.77, 0.67), (0.05, 0.05, 0.05), 6.0, 0.85, 0.0),
    'enamel_speckle': _tex('prop_enamel_speckle.png', (0.18, 0.24, 0.40)) + (
        (0.9, 0.9, 0.9), 400.0, 0.12, 0.0, ('d 1.0', 'map_Kd prop_enamel_speckle.png')),
    'enamel_rim_black': ((0.04, 0.045, 0.06), (0.9, 0.9, 0.9), 400.0, 0.12, 0.0),
    'enamel_chip': ((0.09, 0.085, 0.08), (0.4, 0.4, 0.4), 60.0, 0.55, 0.6),
    'enamel_orange': ((0.86, 0.40, 0.10), (0.7, 0.7, 0.7), 300.0, 0.20, 0.0),
    # glass
    'glass_smoke': ((0.30, 0.20, 0.12), (1.0, 1.0, 1.0), 900.0, 0.04, 0.0, ('d 0.6',)),
    'glass_amber': ((0.80, 0.45, 0.12), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.6',)),
    'glass_clear': ((0.86, 0.91, 0.90), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.25',)),
    # coffee
    'coffee': ((0.05, 0.025, 0.011), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0),
    'coffee_milky': ((0.50, 0.32, 0.18), (0.8, 0.8, 0.8), 500.0, 0.07, 0.0),
    'coffee_dregs': ((0.16, 0.08, 0.035), (0.8, 0.8, 0.8), 500.0, 0.10, 0.0),
    'coffee_stain_dry': ((0.38, 0.21, 0.10), (0.1, 0.1, 0.1), 20.0, 0.60, 0.0),
    'coffee_stain': ((0.48, 0.30, 0.15), (0.1, 0.1, 0.1), 20.0, 0.60, 0.0, ('d 0.3',)),
    'coffee_stain_edge': ((0.30, 0.16, 0.07), (0.1, 0.1, 0.1), 20.0, 0.55, 0.0, ('d 0.65',)),
    # paper and clipboards
    'hardboard': ((0.36, 0.21, 0.11), (0.4, 0.4, 0.4), 90.0, 0.48, 0.0),
    'hardboard_back': ((0.45, 0.31, 0.19), (0.05, 0.05, 0.05), 6.0, 0.92, 0.0),
    'paper_white': ((0.94, 0.94, 0.91), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_pink': ((0.97, 0.80, 0.83), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_yellow': ((0.97, 0.92, 0.62), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'carbon_paper': ((0.04, 0.04, 0.06), (0.3, 0.3, 0.3), 40.0, 0.40, 0.0),
    'paper_form': _tex('prop_form_requisition.png', (0.90, 0.90, 0.88)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_form_requisition.png')),
    'paper_form_pink': _tex('prop_form_pink.png', (0.95, 0.78, 0.81)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_form_pink.png')),
    'paper_form_yellow': _tex('prop_form_yellow.png', (0.95, 0.90, 0.60)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_form_yellow.png')),
    'paper_ledger': _tex('prop_form_ledger.png', (0.90, 0.91, 0.88)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_form_ledger.png')),
    'paper_checklist': _tex('prop_form_checklist.png', (0.90, 0.90, 0.86)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_form_checklist.png')),
    'pencil_yellow': ((0.93, 0.70, 0.10), (0.6, 0.6, 0.6), 200.0, 0.26, 0.0),
    'wood_cedar': ((0.80, 0.60, 0.42), (0.05, 0.05, 0.05), 6.0, 0.80, 0.0),
    'graphite': ((0.13, 0.13, 0.14), (0.5, 0.5, 0.5), 80.0, 0.40, 0.4),
    'eraser_pink': ((0.88, 0.50, 0.48), (0.05, 0.05, 0.05), 6.0, 0.85, 0.0),
    # smoking
    'cig_paper': ((0.94, 0.93, 0.90), (0.05, 0.05, 0.05), 8.0, 0.82, 0.0),
    'cork_tipping': ((0.80, 0.54, 0.29), (0.2, 0.2, 0.2), 30.0, 0.62, 0.0),
    'filter_end': ((0.90, 0.86, 0.74), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0),
    'char_black': ((0.06, 0.05, 0.045), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'ash_grey': ((0.47, 0.46, 0.44), (0.02, 0.02, 0.02), 4.0, 0.97, 0.0),
    'ash_dark': ((0.30, 0.29, 0.28), (0.02, 0.02, 0.02), 4.0, 0.97, 0.0),
    'ember': ((0.85, 0.28, 0.05), (0.1, 0.1, 0.1), 10.0, 0.80, 0.0, ('d 1.0', 'Ke 2.2 0.55 0.08')),
    'sand': ((0.80, 0.72, 0.56), (0.02, 0.02, 0.02), 4.0, 0.98, 0.0),
    'pack_print': _tex('prop_cigarette_pack.png', (0.85, 0.55, 0.35)) + (
        (0.5, 0.5, 0.5), 120.0, 0.35, 0.0, ('d 1.0', 'map_Kd prop_cigarette_pack.png')),
    'pack_card': ((0.93, 0.91, 0.86), (0.5, 0.5, 0.5), 120.0, 0.38, 0.0),
    'pack_band': ((0.72, 0.27, 0.07), (0.5, 0.5, 0.5), 120.0, 0.38, 0.0),
    'matchbox_label': _tex('prop_matchbox.png', (0.85, 0.55, 0.20)) + (
        (0.1, 0.1, 0.1), 20.0, 0.70, 0.0, ('d 1.0', 'map_Kd prop_matchbox.png')),
    'matchbox_card': ((0.86, 0.80, 0.64), (0.05, 0.05, 0.05), 6.0, 0.85, 0.0),
    'striker': ((0.30, 0.20, 0.14), (0.02, 0.02, 0.02), 4.0, 0.98, 0.0),
    'match_wood': ((0.88, 0.76, 0.52), (0.05, 0.05, 0.05), 6.0, 0.80, 0.0),
    'match_head': ((0.60, 0.07, 0.05), (0.3, 0.3, 0.3), 40.0, 0.50, 0.0),
    # photocopiers and paper
    'enamel_beige': ((0.84, 0.78, 0.64), (0.5, 0.5, 0.5), 120.0, 0.36, 0.0),
    'enamel_brown': ((0.32, 0.19, 0.10), (0.5, 0.5, 0.5), 120.0, 0.38, 0.0),
    'enamel_brown_dark': ((0.13, 0.085, 0.055), (0.4, 0.4, 0.4), 90.0, 0.45, 0.0),
    'enamel_grey': _copy('enamel_grey'),
    'plastic_beige': _copy('plastic_beige'),
    'plastic_beige_dark': _copy('plastic_beige_dark'),
    'key_dark': _copy('key_dark'),
    'panel_brown': ((0.11, 0.075, 0.05), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0),
    'platen_glass': ((0.07, 0.10, 0.10), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0),
    'cover_pad': ((0.90, 0.90, 0.87), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0),
    'button_green': ((0.16, 0.52, 0.24), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'button_red': ((0.70, 0.10, 0.07), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'lamp_green': ((0.30, 0.90, 0.35), (0.6, 0.6, 0.6), 300.0, 0.20, 0.0, ('d 1.0', 'Ke 0.25 1.6 0.35')),
    'lamp_amber': ((1.00, 0.62, 0.15), (0.6, 0.6, 0.6), 300.0, 0.20, 0.0, ('d 1.0', 'Ke 1.8 0.9 0.1')),
    'lamp_red': ((1.00, 0.20, 0.12), (0.6, 0.6, 0.6), 300.0, 0.20, 0.0, ('d 1.0', 'Ke 2.0 0.25 0.12')),
    'lamp_off': ((0.30, 0.10, 0.08), (0.6, 0.6, 0.6), 300.0, 0.20, 0.0),
    'tape_clear': ((0.93, 0.91, 0.82), (0.8, 0.8, 0.8), 300.0, 0.20, 0.0, ('d 0.5',)),
    'note_out_of_order': _tex('prop_out_of_order.png', (0.96, 0.92, 0.66)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_out_of_order.png')),
    'copy_spoiled': _tex('prop_copy_spoiled.png', (0.60, 0.60, 0.58)) + (
        (0.05, 0.05, 0.05), 8.0, 0.90, 0.0, ('d 1.0', 'map_Kd prop_copy_spoiled.png')),
    'ream_wrapper': _tex('prop_ream_wrapper.png', (0.90, 0.86, 0.78)) + (
        (0.3, 0.3, 0.3), 40.0, 0.70, 0.0, ('d 1.0', 'map_Kd prop_ream_wrapper.png')),
    'ream_side': ((0.93, 0.92, 0.88), (0.2, 0.2, 0.2), 30.0, 0.75, 0.0),
    'ream_band': ((0.78, 0.34, 0.08), (0.2, 0.2, 0.2), 30.0, 0.70, 0.0),
}

# --- shapes -----------------------------------------------------------------

_unit = m70._unit


def _alpha(material):
    """The MTL ``d`` (opacity) of one of PROP_MATERIALS."""
    spec = PROP_MATERIALS[material]
    for line in (spec[5] if len(spec) > 5 else ()):
        if line.startswith('d '):
            return float(line.split()[1])
    return 1.0


def compact(mesh):
    """*mesh* without the vertices no face uses (texture coordinates kept)."""
    used = np.unique(mesh.f)
    remap = -np.ones(len(mesh.v), dtype=np.int64)
    remap[used] = np.arange(len(used))
    out = Mesh(mesh.material, mesh.v[used], mesh.n[used], remap[mesh.f])
    uv = getattr(mesh, 'uv', None)
    if uv is not None:
        out.uv = np.asarray(uv)[used]
    return out


def place(parts, m=None, offset=(0.0, 0.0, 0.0), pivot=(0.0, 0.0, 0.0)):
    """make_70s_models.xf over a list (or one mesh), keeping texture coordinates."""
    single = isinstance(parts, Mesh)
    out = []
    for p in flatten([parts]):
        q = m70.xf(p, m, offset, pivot)
        if getattr(p, 'uv', None) is not None:
            q.uv = p.uv
        out.append(q)
    return out[0] if single else out


def warp(parts, fn, eps=1e-3):
    """*parts* with each point moved by *fn* ((n, 3) -> (n, 3)), normals
    carried by its Jacobian, so hard edges stay hard."""
    out = []
    for p in flatten([parts]):
        v = p.v
        cols = []
        for k in range(3):
            d = np.zeros(3)
            d[k] = eps
            cols.append((fn(v + d) - fn(v - d)) / (2.0 * eps))
        jac = np.stack(cols, axis=2)                      # (n, 3, 3): d out_i / d in_k
        inv_t = np.linalg.inv(jac).transpose(0, 2, 1)
        n = _unit(np.einsum('nij,nj->ni', inv_t, p.n))
        q = Mesh(p.material, fn(v), n, p.f)
        if getattr(p, 'uv', None) is not None:
            q.uv = p.uv
        if np.linalg.det(jac[0]) < 0:
            q.f = q.f[:, [0, 2, 1]]
        out.append(wind_by_normals(q))
    return out


def _grid_normals_wrap(P, wrap_v):
    """Normals of the grid *P* (nu, nv, 3) by central differences, the v
    direction joined round when *wrap_v* (its last column repeating its first)."""
    pu = np.gradient(P, axis=0)
    if wrap_v:
        core = P[:, :-1]
        pv_core = np.roll(core, -1, axis=1) - np.roll(core, 1, axis=1)
        pv = np.concatenate([pv_core, pv_core[:, :1]], axis=1)
    else:
        pv = np.gradient(P, axis=1)
    return np.cross(pu, pv)


def revolve(material, profile, angles=None, segments=48, smooth=50.0, point_fn=None, flat=False,
            v_fn=None, u_offset=0.0, mat_fn=None, centre=(0.0, 0.0, 0.0), u_scale=1.0):
    """A surface of revolution about the vertical axis through *centre*.

    *profile* is a list of (radius, y) walked with the solid on its left,
    as make_70s_models.lathe; corners sharper than *smooth* degrees stay
    hard. *angles* (degrees, 0 at +Z, 90 at +X) default to *segments*
    even steps round. *point_fn* (r, y, phi_radians) -> (r, y) moves the
    points (arrays) before normals are taken, for notches, flutes and
    squared plans. *flat* gives each face its own normal (cut glass).
    *v_fn* (y) gives a texture v (u runs round from *u_offset*). *mat_fn*
    (segment index) -> material splits the faces by profile segment.
    Returns a list of meshes."""
    p = [np.asarray(q, dtype=np.float64) for q in profile]
    p = [q for i, q in enumerate(p) if i == 0 or np.linalg.norm(q - p[i - 1]) > 1e-9]
    p = np.array(p)
    if angles is None:
        angles = np.linspace(0.0, 360.0, segments + 1)
    angles = np.asarray(angles, dtype=np.float64)
    wrap = abs(angles[-1] - angles[0] - 360.0) < 1e-6
    phi = np.radians(angles)
    d = np.diff(p, axis=0)
    seg_n = _unit(np.stack([d[:, 1], -d[:, 0]], 1))
    cos_limit = math.cos(math.radians(smooth))
    runs, start = [], 0
    for i in range(1, len(p) - 1):
        if float(np.dot(_unit(d[i - 1]), _unit(d[i]))) < cos_limit:
            runs.append((start, i))
            start = i
    runs.append((start, len(p) - 1))
    out = {}
    cx, cy, cz = centre
    for i0, i1 in runs:
        q = p[i0:i1 + 1]
        m = len(q)
        R = np.repeat(q[:, :1], len(phi), axis=1)
        Y = np.repeat(q[:, 1:2], len(phi), axis=1)
        PHI = np.repeat(phi[None, :], m, axis=0)
        if point_fn is not None:
            R, Y = point_fn(R.copy(), Y.copy(), PHI)
        P = np.stack([cx + R * np.sin(PHI), cy + Y, cz + R * np.cos(PHI)], axis=-1)
        N = _grid_normals_wrap(P, wrap)
        # The profile's own outward normal at each point, to orient and to
        # stand in where the grid collapses (an axis point).
        n2 = np.zeros((m, 2))
        for k in range(m):
            segs = [s for s in (i0 + k - 1, i0 + k) if i0 <= s < i1]
            n2[k] = _unit(sum(seg_n[s] for s in segs))
        E = np.stack([n2[:, :1] * np.sin(PHI), np.repeat(n2[:, 1:2], len(phi), 1), n2[:, :1] * np.cos(PHI)], -1)
        length = np.linalg.norm(N, axis=-1)
        sign = 1.0 if np.sum(np.einsum('ijk,ijk->ij', N, E)) >= 0 else -1.0
        N = np.where((length > 1e-9 * max(1.0, length.max()))[..., None],
                     sign * N / np.maximum(length, 1e-30)[..., None], E)
        faces = m70._grid_faces(m, len(phi))
        strip = np.tile(np.repeat(np.arange(m - 1), len(phi) - 1), 2) + i0
        verts, norms = P.reshape(-1, 3), N.reshape(-1, 3)
        uv = None
        if v_fn is not None:
            U = PHI / (2.0 * math.pi) * u_scale + u_offset
            uv = np.stack([U, v_fn(Y)], -1).reshape(-1, 2)
        groups = {}
        for s in np.unique(strip):
            mat = mat_fn(int(s)) if mat_fn else material
            groups.setdefault(mat, []).append(strip == s)
        for mat, masks in groups.items():
            sel = np.any(masks, axis=0)
            f = faces[sel]
            if flat:
                fv = verts[f].reshape(-1, 3)
                fn = np.cross(fv[1::3] - fv[0::3], fv[2::3] - fv[0::3])
                ref = norms[f].sum(axis=1)
                fn = _unit(np.where((np.einsum('ij,ij->i', fn, ref) < 0)[:, None], -fn, fn))
                mesh = Mesh(mat, fv, np.repeat(fn, 3, axis=0), np.arange(len(fv)).reshape(-1, 3))
                if uv is not None:
                    mesh.uv = uv[f].reshape(-1, 2)
            else:
                mesh = Mesh(mat, verts, norms, f)
                if uv is not None:
                    mesh.uv = uv
                mesh = compact(mesh)
            out.setdefault(mat, []).append(wind_by_normals(mesh))
    return [mesh for meshes in out.values() for mesh in meshes]


def strip(material, path, ups, loops, closed_path=False, caps=False):
    """A tube along *path* whose cross-section at each point is its own
    counter-clockwise 2D loop (*loops*, all the same length), x along
    cross(tangent, up) and y along the up squared to the tangent."""
    path = np.asarray(path, dtype=np.float64)
    count = len(path)
    ups = np.asarray(ups, dtype=np.float64)
    if ups.ndim == 1:
        ups = np.repeat(ups[None, :], count, axis=0)
    t = m70._tangents(path, closed_path)
    rings = []
    for i in range(count):
        side = _unit(np.cross(t[i], ups[i]))
        upv = np.cross(side, t[i])
        lp = np.asarray(loops[i], dtype=np.float64)
        rings.append(path[i] + np.outer(lp[:, 0], side) + np.outer(lp[:, 1], upv))
    P = np.array(rings)                                   # (count, m, 3)
    core = P
    pu = np.roll(core, -1, axis=1) - np.roll(core, 1, axis=1)
    pv = np.gradient(core, axis=0)
    N = np.cross(pu, pv)
    out_dir = core - path[:, None, :]
    sign = 1.0 if np.sum(np.einsum('ijk,ijk->ij', N, out_dir)) >= 0 else -1.0
    N = _unit(N * sign)
    P = np.concatenate([P, P[:, :1]], axis=1)              # close the loop
    Nt = np.concatenate([N, N[:, :1]], axis=1)
    m1 = P.shape[1]
    faces = m70._grid_faces(count, m1)
    if closed_path:
        extra = []
        a = (count - 1) * m1
        for j in range(m1 - 1):
            extra += [(a + j, j, j + 1), (a + j, j + 1, a + j + 1)]
        faces = np.vstack([faces, extra])
    out = [wind_by_normals(Mesh(material, P.reshape(-1, 3), Nt.reshape(-1, 3), faces))]
    if caps and not closed_path:
        for i, s in ((0, -1.0), (count - 1, 1.0)):
            ring = P[i, :-1]
            c = ring.mean(axis=0)
            cv = np.vstack([c[None, :], ring])
            cn = np.repeat((t[i] * s)[None, :], len(cv), 0)
            k = len(ring)
            out.append(wind_by_normals(Mesh(material, cv, cn, [(0, 1 + j, 1 + (j + 1) % k) for j in range(k)])))
    return out


def plate_loop(hw, ht, edge_steps=3):
    """The cross-section of a flat plate *2 hw* wide and *2 ht* thick with
    round edges, counter-clockwise, as (n, 2): always 4 + 2 * edge_steps
    points, so loops of different widths line up."""
    pts = []
    for k in range(edge_steps + 2):
        a = -math.pi / 2.0 + math.pi * k / (edge_steps + 1)
        pts.append((hw - ht + ht * math.cos(a), ht * math.sin(a)))
    for k in range(edge_steps + 2):
        a = math.pi / 2.0 + math.pi * k / (edge_steps + 1)
        pts.append((-(hw - ht) + ht * math.cos(a), ht * math.sin(a)))
    return np.array(pts)


def holed_plate(material, outer, inner, y0, y1):
    """A flat plate between heights *y0* and *y1* in XZ: the convex loop
    *outer* with the loop *inner* cut through it. Both are (n, 2) arrays of
    (x, z), counter-clockwise seen from above, of the same length, point k
    of one facing point k of the other."""
    outer, inner = np.asarray(outer, float), np.asarray(inner, float)
    n = len(outer)
    verts, norms, faces = [], [], []

    def add(vs, ns, fs):
        b = len(verts)
        verts.extend(vs)
        norms.extend(ns)
        faces.extend([(b + a, b + c, b + e) for a, c, e in fs])
    for y, s in ((y1, 1.0), (y0, -1.0)):
        vs = [(x, y, z) for x, z in outer] + [(x, y, z) for x, z in inner]
        fs = []
        for k in range(n):
            k1 = (k + 1) % n
            fs += [(k, k1, n + k1), (k, n + k1, n + k)]
        add(vs, [(0, s, 0)] * (2 * n), fs)
    for loop, sgn in ((outer, 1.0), (inner, -1.0)):
        c = loop.mean(axis=0)
        for k in range(n):
            k1 = (k + 1) % n
            a, b = loop[k], loop[k1]
            e = b - a
            nrm = np.array([e[1], 0.0, -e[0]])
            nrm = _unit(nrm)
            mid = (a + b) / 2.0 - c
            if np.dot(nrm[[0, 2]], mid) * sgn < 0:
                nrm = -nrm
            add([(a[0], y0, a[1]), (b[0], y0, b[1]), (b[0], y1, b[1]), (a[0], y1, a[1])], [nrm] * 4,
                [(0, 1, 2), (0, 2, 3)])
    return wind_by_normals(Mesh(material, verts, norms, faces))


def disc(material, centre, radius, segments=24, y_up=True):
    """A flat round face facing +Y (or -Y)."""
    c = np.asarray(centre, float)
    verts = [c] + [c + (radius * math.sin(2 * math.pi * k / segments), 0.0,
                        radius * math.cos(2 * math.pi * k / segments)) for k in range(segments)]
    n = (0.0, 1.0 if y_up else -1.0, 0.0)
    faces = [(0, 1 + k, 1 + (k + 1) % segments) for k in range(segments)]
    return wind_by_normals(Mesh(material, verts, [n] * len(verts), faces))


def _smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _noise1(phi, seed, terms=5):
    """A smooth periodic noise of the angle *phi* (radians), about -1..1."""
    rng = np.random.default_rng(seed)
    out = np.zeros_like(phi, dtype=np.float64)
    for k in range(1, terms + 1):
        out += rng.uniform(-1, 1) / k * np.cos(k * phi + rng.uniform(0, 2 * math.pi))
    return out


def _notches(notches, width, depth, top, soft=0.35):
    """A point_fn cutting round-bottomed rests (cigarette notches) into a
    rim whose top is at *top*: *notches* is a list of angles (degrees)."""
    angs = np.radians(np.asarray(notches, float))

    def fn(R, Y, PHI):
        for a in angs:
            dphi = np.angle(np.exp(1j * (PHI - a)))
            dist = np.abs(R * np.sin(dphi))
            front = np.cos(dphi) > 0
            u = np.clip(dist / width, 0.0, 1.0)
            groove = top - depth * np.sqrt(np.maximum(1.0 - u ** 2, 0.0))
            groove = np.where(dist < width, groove, np.inf)
            # A soft shoulder so the cut eases into the rim.
            shoulder = top - depth * 0.12 * (1.0 - _smoothstep(width, width + soft, dist))
            target = np.minimum(groove, np.where(dist < width + soft, shoulder, np.inf))
            Y = np.where(front & (Y > target), target, Y)
        return R, Y
    return fn


def _angles_with(segments, dense_at, half_width_deg, extra):
    """*segments* even angles round, plus *extra* more within
    *half_width_deg* of each of the *dense_at* angles."""
    a = list(np.linspace(0.0, 360.0, segments + 1))
    for c in dense_at:
        a += list(c + np.linspace(-half_width_deg, half_width_deg, extra))
    a = np.mod(np.array(a), 360.0)
    a = np.unique(np.round(a, 6))
    return np.concatenate([a, [a[0] + 360.0]])


def _squarish(half_x, half_z, power):
    """A point_fn that stretches a revolve of unit radius to a superellipse
    plan *half_x* by *half_z*."""
    def fn(R, Y, PHI):
        s, c = np.abs(np.sin(PHI)), np.abs(np.cos(PHI))
        rho = 1.0 / ((s / half_x) ** power + (c / half_z) ** power) ** (1.0 / power)
        return R * rho, Y
    return fn


def _chain(*fns):
    def fn(R, Y, PHI):
        for f in fns:
            R, Y = f(R, Y, PHI)
        return R, Y
    return fn


# --- textures ---------------------------------------------------------------

INK = (28, 44, 128)
PRINT = (34, 70, 84)


def _font(size, bold=False):
    from PIL import ImageFont
    name = 'URWGothic-Demi.otf' if bold else 'URWGothic-Book.otf'
    return ImageFont.truetype(os.path.join(FONT_DIR, name), size)


def _scribble(draw, x, y, w, h, rng, colour=INK, width=2):
    """Handwriting-like pen strokes in the box at (x, y) of *w* by *h* px:
    words of loops and humps on a slightly wandering baseline."""
    cx = x
    base = y + h * 0.72
    slope = rng.uniform(-0.03, 0.03)
    while cx < x + w - 8:
        word = min(rng.uniform(14, 46), x + w - cx)
        pts = []
        steps = int(word / 1.6) + 2
        freq = rng.uniform(0.45, 0.7)
        phase = rng.uniform(0, 6.28)
        for k in range(steps):
            px = cx + word * k / (steps - 1)
            hump = math.sin(px * freq + phase)
            tall = 2.3 if rng.random() < 0.08 else 1.0
            py = base + (px - x) * slope - h * 0.28 * tall * max(hump, -0.3) + rng.normal(0, 0.5)
            px += 1.6 * math.cos(px * freq + phase)
            pts.append((px, py))
        draw.line(pts, fill=colour, width=width, joint='curve')
        if rng.random() < 0.3:                       # a crossbar
            tx = cx + rng.uniform(0.2, 0.8) * word
            draw.line([(tx - 4, base - h * 0.35), (tx + 5, base - h * 0.38)], fill=colour, width=width)
        cx += word + rng.uniform(5, 10)


def _greek(draw, x, y, w, size, colour, rng):
    """Small print as dashes (too small to read)."""
    cx = x
    while cx < x + w - 4:
        word = min(rng.uniform(size * 1.2, size * 4.2), x + w - cx)
        draw.rectangle([cx, y, cx + word, y + max(size * 0.45, 1)], fill=colour)
        cx += word + size * 0.6


def _paper(size, tint, seed):
    """A paper ground: *tint* with faint fibre mottling."""
    from PIL import Image
    rng = np.random.default_rng(seed)
    w, h = size
    noise = rng.normal(0.0, 1.0, (h // 4 + 2, w // 4 + 2))
    noise = np.kron(noise, np.ones((4, 4)))[:h, :w]
    fine = rng.normal(0.0, 1.0, (h, w))
    img = np.array(tint, float)[None, None, :] + (noise * 2.2 + fine * 1.6)[..., None]
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))


def _mix(a, b, t):
    return tuple(int(x * (1 - t) + y * t) for x, y in zip(a, b))


def tex_form(kind, tint=(240, 240, 233), ink=INK, seed=1):
    """A printed office form, 512 x 662 px (a US letter page), part filled
    in by hand: 'requisition', 'ledger' or 'checklist'."""
    from PIL import ImageDraw
    rng = np.random.default_rng(seed)
    W, H = 512, 662
    img = _paper((W, H), tint, seed)
    d = ImageDraw.Draw(img)
    pr = PRINT
    light = _mix(pr, tint, 0.65)
    shade = _mix(pr, tint, 0.88)
    m = 28
    if kind == 'requisition':
        d.text((m, 30), 'PURCHASE REQUISITION', font=_font(25, True), fill=pr)
        _greek(d, m, 64, 250, 7, light, rng)
        d.rectangle([W - m - 110, 26, W - m, 58], outline=pr, width=2)
        d.text((W - m - 104, 34), 'No.', font=_font(14), fill=pr)
        d.text((W - m - 72, 30), '04127', font=_font(20, True), fill=(170, 40, 36))
        y = 86
        for row in (('DEPARTMENT', 'DATE'), ('CHARGE TO ACCOUNT', 'DATE REQUIRED'),
                    ('SUGGESTED SUPPLIER', 'TELEPHONE')):
            x = m
            for label, wide in zip(row, (300, W - 2 * m - 300)):
                d.rectangle([x, y, x + wide, y + 40], outline=pr, width=1)
                d.text((x + 4, y + 2), label, font=_font(9), fill=pr)
                _scribble(d, x + 8, y + 14, wide * rng.uniform(0.45, 0.8), 22, rng, ink)
                x += wide
            y += 40
        y += 16
        cols = [m, m + 52, m + 300, m + 372, W - m]
        d.rectangle([m, y, W - m, y + 20], fill=shade, outline=pr)
        for x0, label in zip(cols, ('QTY', 'DESCRIPTION', 'UNIT', 'AMOUNT')):
            d.text((x0 + 5, y + 4), label, font=_font(11, True), fill=pr)
        y += 20
        rows = 13
        for r in range(rows):
            d.line([(m, y + 22 * (r + 1)), (W - m, y + 22 * (r + 1))], fill=light, width=1)
            if r < 6:
                _scribble(d, cols[0] + 10, y + 22 * r + 3, 22, 17, rng, ink)
                _scribble(d, cols[1] + 8, y + 22 * r + 3, rng.uniform(110, 230), 17, rng, ink)
                _scribble(d, cols[3] + 10, y + 22 * r + 3, 60, 17, rng, ink)
        for x0 in cols:
            d.line([(x0, y - 20), (x0, y + 22 * rows)], fill=pr, width=1)
        d.rectangle([m, y - 20, W - m, y + 22 * rows], outline=pr, width=2)
        y += 22 * rows + 12
        d.rectangle([cols[3], y, W - m, y + 30], outline=pr, width=2)
        d.text((cols[2] + 8, y + 8), 'TOTAL', font=_font(12, True), fill=pr)
        _scribble(d, cols[3] + 10, y + 6, 70, 20, rng, ink)
        y += 48
        for label in ('REQUESTED BY', 'APPROVED BY'):
            d.line([(m + 110, y + 22), (m + 330, y + 22)], fill=pr, width=1)
            d.text((m, y + 10), label, font=_font(10), fill=pr)
            _scribble(d, m + 120, y, 150, 24, rng, ink, width=2)
            y += 36
        _greek(d, m, H - 12, W - 2 * m, 5, light, rng)
    elif kind == 'ledger':
        green, pencil = (52, 110, 72), (40, 40, 46)
        lg = _mix(green, tint, 0.7)
        d.text((m, 26), 'WEEKLY TIME RECORD', font=_font(20, True), fill=green)
        _greek(d, m, 54, 200, 7, lg, rng)
        cols = [m, m + 66, m + 250, m + 306, m + 362, m + 418, W - m]
        top = 84
        for r in range(26):
            yy = top + 21 * r
            if r % 2 == 0:
                d.rectangle([m, yy, W - m, yy + 21], fill=_mix(green, tint, 0.94))
            d.line([(m, yy), (W - m, yy)], fill=lg, width=1)
            if 1 <= r < 15:
                _scribble(d, cols[0] + 6, yy + 3, 40, 15, rng, pencil)
                _scribble(d, cols[1] + 6, yy + 3, rng.uniform(60, 170), 15, rng, pencil)
                for c0 in cols[2:5]:
                    if rng.random() < 0.7:
                        _scribble(d, c0 + 10, yy + 3, 30, 15, rng, pencil)
        for x0 in cols:
            d.line([(x0, top), (x0, top + 21 * 26)], fill=green, width=2 if x0 in (m, W - m) else 1)
        for x0, label in zip(cols, ('DATE', 'JOB / DESCRIPTION', 'IN', 'OUT', 'HRS', 'CODE')):
            d.text((x0 + 4, top + 4), label, font=_font(10, True), fill=green)
        d.line([(m, top + 21 * 26), (W - m, top + 21 * 26)], fill=green, width=2)
        _greek(d, m, H - 40, W - 2 * m, 6, lg, rng)
    else:                                                      # checklist
        d.text((m, 28), 'DAILY CHECK LIST', font=_font(24, True), fill=pr)
        d.line([(m, 64), (W - m, 64)], fill=pr, width=3)
        y = 84
        for r in range(15):
            d.rectangle([m, y + 3, m + 16, y + 19], outline=pr, width=2)
            if r < 11 and rng.random() < 0.85:
                d.line([(m + 2, y + 10), (m + 7, y + 17), (m + 20, y - 2)], fill=ink, width=3)
            _greek(d, m + 28, y + 9, rng.uniform(160, 330), 8, pr, rng)
            d.line([(m + 28, y + 26), (W - m, y + 26)], fill=light, width=1)
            if r < 11 and rng.random() < 0.4:
                _scribble(d, W - m - 120, y + 2, 100, 20, rng, ink)
            y += 31
        d.text((m, y + 16), 'CHECKED BY', font=_font(11), fill=pr)
        d.line([(m + 90, y + 30), (m + 300, y + 30)], fill=pr, width=1)
        _scribble(d, m + 100, y + 6, 140, 24, rng, ink)
    return img


def tex_carbon(tint, seed):
    """The second or third part of a carbon-copy set: the requisition form
    on tinted paper, filled in through the carbon (soft, purplish)."""
    from PIL import ImageFilter
    img = tex_form('requisition', tint=tint, ink=(52, 40, 96), seed=seed)
    return img.filter(ImageFilter.GaussianBlur(0.6))


def _wrap_dist(a, b, period):
    d = np.abs(a - b) % period
    return np.minimum(d, period - d)


def _speckle(img, rng, count, sizes, probs, colours, wrap_y=False):
    """Scatter *count* round specks over the float image *img* (H, W, 3),
    wrapping round in x (and y): *colours* is ((rgb, strength, chance),
    (rgb, strength)), the first taken with that chance."""
    H, W = img.shape[:2]
    for _ in range(count):
        cx, cy = rng.uniform(0, W), rng.uniform(0, H)
        r = rng.choice(sizes, p=probs)
        x0, x1 = int(cx - r - 2), int(cx + r + 3)
        y0, y1 = max(int(cy - r - 2), 0), min(int(cy + r + 3), H)
        if wrap_y:
            ys = np.arange(int(cy - r - 2), int(cy + r + 3)) % H
        else:
            ys = np.arange(y0, y1)
        xs = np.arange(x0, x1) % W
        dy = (ys if not wrap_y else np.arange(int(cy - r - 2), int(cy + r + 3)))[:, None] - cy
        dx = np.arange(x0, x1)[None, :] - cx
        a = np.clip(1.2 - np.hypot(dx, dy) / r, 0, 1)[..., None]
        pick = colours[0] if rng.random() < colours[0][2] else colours[1]
        col, strength = pick[0], pick[1]
        a = a * strength
        patch = img[np.ix_(ys, xs)]
        img[np.ix_(ys, xs)] = patch * (1 - a) + np.asarray(col, float) * a
    return img


def tex_stoneware():
    """Speckled oatmeal stoneware under a dark brown glaze poured from the
    rim, running down in drips, thin and honey-coloured where it breaks.
    512 x 256, wrapping round; the top row is the rim."""
    from PIL import Image, ImageFilter
    rng = np.random.default_rng(71)
    W, H = 512, 256
    x = np.arange(W)[None, :].astype(float)
    y = np.arange(H)[:, None].astype(float)
    low = np.kron(rng.normal(0, 1, (8, 16)), np.ones((32, 32)))
    low_img = Image.fromarray(((low - low.min()) / np.ptp(low) * 255).astype(np.uint8)).filter(
        ImageFilter.GaussianBlur(14))
    low = np.asarray(low_img, float) / 255.0 - 0.5
    img = np.array([204, 182, 146], float)[None, None, :] * (1.0 + 0.10 * low[..., None])
    img = _speckle(img, rng, 1500, [0.7, 1.0, 1.4, 2.0], [0.5, 0.3, 0.15, 0.05],
                   [((70, 48, 34), 0.85, 0.85), ((236, 226, 205), 0.8)])
    # The glaze's cover, drawn 4x over and blurred: a wavy edge about 40%
    # down and runs of glaze below it, narrowing, each ending in a bead.
    from PIL import ImageDraw
    k = 4
    mask = Image.new('L', (W * k, H * k), 0)
    md = ImageDraw.Draw(mask)
    edge = []
    for px in range(0, W * k + 1, 4):
        t = px / (W * k) * 2 * math.pi
        e = H * (0.36 + 0.035 * math.sin(3 * t + 1.0) + 0.018 * math.sin(7 * t + 2.0)
                 + 0.008 * math.sin(19 * t)) * k
        edge.append((px, e))
    md.polygon([(0, 0)] + edge + [(W * k, 0)], fill=255)
    for _ in range(11):
        cx = rng.uniform(0, W) * k
        length = rng.uniform(12, 62) * k
        width = rng.uniform(6.0, 13.0) * k
        top = H * 0.30 * k
        wob = rng.uniform(-1.0, 1.0) * k
        for shift in (-W * k, 0, W * k):
            x0 = cx + shift
            pts_l, pts_r = [], []
            for j in range(13):
                f = j / 12.0
                w = width * (1.0 - 0.45 * f) * 0.5
                xm = x0 + wob * math.sin(f * 3.0)
                pts_l.append((xm - w, top + length * f))
                pts_r.append((xm + w, top + length * f))
            md.polygon(pts_l + pts_r[::-1], fill=255)
            bead = width * 0.42
            xm = x0 + wob * math.sin(3.0)
            md.ellipse([xm - bead, top + length - bead, xm + bead, top + length + bead * 1.2], fill=255)
    mask = mask.resize((W, H), Image.LANCZOS)
    cover = np.asarray(mask.filter(ImageFilter.GaussianBlur(0.8)), float)[..., None] / 255.0
    thick = np.asarray(mask.filter(ImageFilter.GaussianBlur(5.0)), float) / 255.0
    glaze_dark = np.array([52, 27, 12], float)
    glaze_thin = np.array([164, 100, 44], float)
    glaze = glaze_thin + (glaze_dark - glaze_thin) * np.clip(thick * 1.25, 0, 1)[..., None] ** 1.5
    glaze = glaze * (1.0 + 0.12 * low[..., None])
    glaze = _speckle(glaze, rng, 500, [0.6, 1.0], [0.7, 0.3], [((24, 12, 6), 0.6, 0.6), ((180, 120, 60), 0.5)])
    img = img * (1 - cover) + glaze * cover
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))


def tex_mug_flower():
    """White glaze with a band of brown and orange stripes and stylised
    orange daisies round the middle; 768 x 256, wrapping round, the top row
    is the rim."""
    from PIL import Image, ImageDraw
    W, H = 768, 256
    img = Image.new('RGB', (W, H), (238, 236, 226))
    d = ImageDraw.Draw(img)
    brown, orange, mustard, cream = (92, 46, 20), (214, 96, 24), (222, 160, 40), (246, 230, 196)

    def band(v0, v1, col):
        d.rectangle([0, int(H * (1 - v1)), W, int(H * (1 - v0))], fill=col)
    band(0.73, 0.79, brown)
    band(0.69, 0.71, orange)
    band(0.35, 0.37, orange)
    band(0.27, 0.33, brown)
    cy = H * (1 - 0.53)
    for k in range(6):
        cx = k * W / 6 + W / 12
        for p in range(8):
            a = 2 * math.pi * p / 8
            px, py = cx + 17 * math.cos(a), cy + 17 * math.sin(a)
            d.ellipse([px - 11, py - 11, px + 11, py + 11], fill=orange)
        d.ellipse([cx - 13, cy - 13, cx + 13, cy + 13], fill=cream)
        d.ellipse([cx - 9, cy - 9, cx + 9, cy + 9], fill=brown)
        mx = (cx + W / 12) % W
        d.ellipse([mx - 7, cy - 7, mx + 7, cy + 7], fill=mustard)
        d.ellipse([mx - 3, cy - 3, mx + 3, cy + 3], fill=brown)
    return img


def tex_enamel_speckle():
    """Graniteware: deep blue enamel with white speckles, tiling both ways."""
    from PIL import Image
    rng = np.random.default_rng(5)
    W = H = 256
    x = np.arange(W)[None, :].astype(float)
    y = np.arange(H)[:, None].astype(float)
    img = np.ones((H, W, 3)) * np.array([30, 48, 92], float)
    img *= 1.0 + 0.08 * (np.sin(x / W * 2 * math.pi * 3) * np.cos(y / H * 2 * math.pi * 2))[..., None]
    img = _speckle(img, rng, 1100, [0.6, 0.9, 1.3, 1.8], [0.45, 0.3, 0.18, 0.07],
                   [((225, 230, 238), 0.85, 0.7), ((150, 170, 200), 0.7)], wrap_y=True)
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))


def tex_cigarette_pack():
    """The face of a plain cigarette packet, 256 x 384 (no name or mark):
    cream card, a brown crown band, an orange roundel with rings and a
    chevron, thin stripes at the foot."""
    from PIL import ImageDraw
    W, H = 256, 384
    img = _paper((W, H), (240, 232, 214), 9)
    d = ImageDraw.Draw(img)
    brown, orange, gold, cream = (86, 40, 18), (206, 92, 22), (196, 150, 64), (246, 228, 200)
    d.rectangle([0, 0, W, 92], fill=brown)
    d.rectangle([0, 92, W, 98], fill=gold)
    cx, cy = W / 2, 200
    d.ellipse([cx - 70, cy - 70, cx + 70, cy + 70], fill=orange)
    d.ellipse([cx - 58, cy - 58, cx + 58, cy + 58], outline=cream, width=3)
    d.ellipse([cx - 50, cy - 50, cx + 50, cy + 50], outline=brown, width=2)
    d.polygon([(cx - 34, cy + 16), (cx, cy - 22), (cx + 34, cy + 16), (cx + 22, cy + 16), (cx, cy - 6),
               (cx - 22, cy + 16)], fill=cream)
    rng = np.random.default_rng(3)
    _greek(d, 46, 296, W - 92, 9, brown, rng)
    _greek(d, 70, 316, W - 140, 7, brown, rng)
    for k, col in enumerate((orange, brown, orange)):
        d.rectangle([0, H - 34 + k * 9, W, H - 30 + k * 9], fill=col)
    return img


def tex_matchbox():
    """A matchbox top label, 256 x 176: an orange and yellow sunburst round
    a brown disc with a cream flower, in a brown border (no words)."""
    from PIL import Image, ImageDraw
    W, H = 256, 176
    img = Image.new('RGB', (W, H), (226, 120, 30))
    d = ImageDraw.Draw(img)
    cx, cy = W / 2, H / 2
    for k in range(24):
        a0 = 2 * math.pi * k / 24
        a1 = a0 + math.pi / 24
        d.polygon([(cx, cy), (cx + 300 * math.cos(a0), cy + 300 * math.sin(a0)),
                   (cx + 300 * math.cos(a1), cy + 300 * math.sin(a1))], fill=(242, 182, 52))
    d.ellipse([cx - 44, cy - 44, cx + 44, cy + 44], fill=(96, 42, 18))
    for p in range(6):
        a = 2 * math.pi * p / 6
        px, py = cx + 18 * math.cos(a), cy + 18 * math.sin(a)
        d.ellipse([px - 12, py - 12, px + 12, py + 12], fill=(246, 230, 196))
    d.ellipse([cx - 9, cy - 9, cx + 9, cy + 9], fill=(226, 120, 30))
    d.rectangle([3, 3, W - 4, H - 4], outline=(96, 42, 18), width=6)
    return img


def tex_out_of_order():
    """A page torn off a yellow lined pad, 256 x 320, lettered by hand in
    black felt pen: OUT OF ORDER, underlined, and a scrawled line under it."""
    from PIL import Image, ImageDraw
    W, H = 256, 320
    img = _paper((W, H), (246, 234, 150), 21)
    d = ImageDraw.Draw(img)
    for y in range(52, H, 22):
        d.line([(0, y), (W, y)], fill=(150, 170, 200), width=1)
    d.line([(34, 0), (34, H)], fill=(210, 120, 120), width=1)
    rng = np.random.default_rng(22)
    pen = (22, 22, 26)
    for line, (text, y, size) in enumerate((('OUT OF', 64, 54), ('ORDER', 136, 56))):
        layer = Image.new('L', (W * 2, 140), 0)  # wide, then cropped
        ld = ImageDraw.Draw(layer)
        x = 22
        for ch in text:
            f = _font(int(size * rng.uniform(0.92, 1.06)), True)
            ld.text((x, 30 + rng.uniform(-4, 4)), ch, font=f, fill=255)
            x += ld.textlength(ch, font=f) + rng.uniform(1, 6)
        layer = layer.rotate(rng.uniform(-4, 3), resample=Image.BICUBIC, center=(W // 2, 70)).crop((0, 0, W, 140))
        img.paste(Image.new('RGB', (W, 140), pen), (0, y - 40), layer)
    d.line([(32, 214), (120, 218), (226, 210)], fill=pen, width=5, joint='curve')
    _scribble(d, 40, 236, 170, 26, rng, pen, width=3)
    _scribble(d, 40, 266, 120, 26, rng, pen, width=3)
    # The torn top edge.
    edge = [(x, 4 + 3 * math.sin(x * 0.4) + rng.uniform(0, 3)) for x in range(0, W + 8, 8)]
    d.polygon([(0, 0)] + edge + [(W, 0)], fill=(255, 255, 255))
    return img


def tex_copy_spoiled():
    """A spoiled photocopy, 512 x 662: the requisition copied too dark,
    grey toner fog heavy at the edges, black bands where the cover was
    open, and drum streaks running down it."""
    from PIL import Image, ImageFilter
    rng = np.random.default_rng(31)
    src = tex_form('requisition', seed=11).convert('L').filter(ImageFilter.GaussianBlur(0.9))
    a = np.asarray(src, float)
    a = 70 + (a - 70) * 0.75
    H, W = a.shape
    y = np.arange(H)[:, None]
    x = np.arange(W)[None, :]
    fog = 60 * (np.exp(-x / 60.0) + np.exp(-(W - x) / 50.0)) + 25 * np.exp(-(H - y) / 90.0)
    a = a - fog - rng.normal(0, 9, a.shape)
    for _ in range(9):
        cx = rng.uniform(0, W)
        a -= rng.uniform(20, 70) * np.exp(-((x - cx) / rng.uniform(0.6, 2.5)) ** 2)
    a[:, :18] = 25 + rng.normal(0, 6, (H, 18))
    a[H - 26:, :] = 30 + rng.normal(0, 6, (26, W))
    a = np.clip(a, 0, 255)
    return Image.fromarray(np.stack([a, a, a * 0.98], -1).astype(np.uint8))


def tex_ream_wrapper():
    """The top of a ream of paper's wrapper, 512 x 256: white paper with an
    orange and brown band and the plain wording 500 SHEETS / BOND / 8 1/2 x 11
    (no maker's name)."""
    from PIL import ImageDraw
    W, H = 512, 256
    img = _paper((W, H), (240, 238, 230), 41)
    d = ImageDraw.Draw(img)
    brown, orange = (96, 46, 20), (212, 98, 26)
    d.rectangle([0, 92, W, 164], fill=orange)
    d.rectangle([0, 84, W, 90], fill=brown)
    d.rectangle([0, 166, W, 172], fill=brown)
    d.text((40, 104), '500 SHEETS', font=_font(40, True), fill=(250, 244, 230))
    d.text((330, 112), 'BOND 20', font=_font(30, True), fill=(250, 244, 230))
    d.text((40, 30), '8 1/2 x 11', font=_font(30), fill=brown)
    d.text((40, 196), 'FOR COPIERS AND DUPLICATORS', font=_font(18), fill=brown)
    rng = np.random.default_rng(42)
    _greek(d, 330, 40, 140, 7, brown, rng)
    return img


def texture_images():
    """``{file name: PIL image}`` of every texture the props use."""
    return {
        'prop_stoneware_drip.png': tex_stoneware(),
        'prop_mug_flower.png': tex_mug_flower(),
        'prop_enamel_speckle.png': tex_enamel_speckle(),
        'prop_form_requisition.png': tex_form('requisition', seed=11),
        'prop_form_pink.png': tex_carbon((244, 206, 212), 11),
        'prop_form_yellow.png': tex_carbon((246, 232, 160), 11),
        'prop_form_ledger.png': tex_form('ledger', tint=(236, 240, 230), seed=12),
        'prop_form_checklist.png': tex_form('checklist', seed=13),
        'prop_cigarette_pack.png': tex_cigarette_pack(),
        'prop_matchbox.png': tex_matchbox(),
        'prop_out_of_order.png': tex_out_of_order(),
        'prop_copy_spoiled.png': tex_copy_spoiled(),
        'prop_ream_wrapper.png': tex_ream_wrapper(),
    }


def texture_bytes():
    out = {}
    for name, img in texture_images().items():
        buf = io.BytesIO()
        img.save(buf, 'PNG', optimize=True)
        out[name] = buf.getvalue()
    return out


# --- cups and mugs ----------------------------------------------------------

def vessel_profile(r_out, H, wall, base, foot=0.32, fillet=0.6, samples=12, breaks=(), r_in=None,
                   recess=0.2, rim_steps=7):
    """The (radius, y) profile of a cup or mug of height *H* whose outside
    radius at height y is *r_out(y)*: a foot ring with a recessed middle, the
    outside wall, a round rim *wall* thick, the inside wall (*r_in(y)*, by
    default *wall* in from the outside) and a filleted floor at *base*.
    Returns (points, kinds): kinds[i] names segment i -- 'foot', 'out',
    'rim', 'in' or 'floor' -- with its middle height."""
    if r_in is None:
        def r_in(y):
            return r_out(y) - wall
    pts, kinds = [], []

    def add(p, kind):
        pts.append((float(p[0]), float(p[1])))
        kinds.append(kind)
    c = foot
    xc = r_out(c) - c
    add((0.0, recess), 'foot')
    add((xc - 0.55, recess), 'foot')
    add((xc - 0.38, 0.0), 'foot')
    for a in np.radians(np.linspace(-90.0, 0.0, 5)):
        add((xc + c * math.cos(a), c + c * math.sin(a)), 'out')
    top = H - wall / 2.0
    ys = sorted(set(np.round(np.linspace(c, top, samples), 5)) | {float(b) for b in breaks if c < b < top})
    for y in ys[1:]:
        add((r_out(y), y), 'out')
    rc = r_out(top) - wall / 2.0
    for a in np.radians(np.linspace(0.0, 180.0, rim_steps + 2))[1:]:
        add((rc + wall / 2.0 * math.cos(a), top + wall / 2.0 * math.sin(a)), 'rim')
    lo = base + fillet
    ys = sorted(set(np.round(np.linspace(lo, top, samples), 5)) | {float(b) for b in breaks if lo < b < top})
    for y in reversed(ys[:-1]):
        add((r_in(y), y), 'in')
    xf_ = r_in(lo) - fillet
    for a in np.radians(np.linspace(0.0, -90.0, 5))[1:]:
        add((xf_ + fillet * math.cos(a), lo + fillet * math.sin(a)), 'in')
    add((0.0, base), 'floor')
    mids = [(kinds[i], (pts[i][1] + pts[i + 1][1]) / 2.0) for i in range(len(pts) - 1)]
    return pts, mids


def handle_path(r_out, y_top, y_bot, reach, sink=0.3, count=26, droop=0.0, shape=0.55):
    """A mug handle's centre line in the XY plane, from the wall at *y_top*
    out *reach* beyond it and back into the wall at *y_bot*."""
    xt, xb = r_out(y_top) - sink, r_out(y_bot) - sink
    xr = max(xt, xb) + sink + reach
    h = y_top - y_bot
    return bezier((xt, y_top, 0.0), (xr + reach * shape * 0.2, y_top + h * 0.28, 0.0),
                  (xr + reach * shape * 0.25, y_bot - h * 0.18 - droop, 0.0), (xb, y_bot, 0.0), count)


def handle(material, path, thick, width, flare=0.35, segments=14, flat=False):
    """A handle swept along *path* (in the XY plane): an oval *thick* in the
    plane and *width* across, swelling by *flare* where it meets the wall."""
    count = len(path)
    t = np.linspace(0.0, 1.0, count)
    f = 1.0 + flare * (np.exp(-t / 0.09) + np.exp(-(1.0 - t) / 0.09))
    if flat:
        loops = [plate_loop(width / 2.0 * fi, thick / 2.0, 3) for fi in f]
        loops = [lp[:, ::-1] * (1, 1) for lp in loops]
        # x across the plane's normal (z), y in the plane.
        loops = [np.stack([lp[:, 1], lp[:, 0]], 1)[::-1] for lp in loops]
        return strip(material, path, (0.0, 0.0, 1.0), loops, caps=True)
    loops = [np.array(circle(1.0, segments)) * (thick / 2.0 * fi, width / 2.0 * fi) for fi in f]
    return strip(material, path, (0.0, 0.0, 1.0), loops, caps=True)


def liquid(material, r_in, level, segments=56, centre=(0.0, 0.0, 0.0), bottom=None):
    """A drink's surface at *level* inside a wall of radius *r_in(y)*, with a
    meniscus where it meets the wall; with *bottom*, the whole body of it
    down to that height (for a glass)."""
    r = r_in(level)
    prof = [(r - 0.02, level - 0.35)]
    if bottom is not None:
        prof = [(0.0, bottom)] + [(r_in(y) - 0.03, y) for y in np.linspace(bottom + 0.25, level - 0.05, 8)]
        prof[1] = (r_in(bottom + 0.25) - 0.28, bottom)
    prof += [(r - 0.02, level + 0.05), (r - 0.12, level + 0.015), (r - 0.3, level), (0.0, level)]
    return revolve(material, prof, segments=segments, smooth=70.0, centre=centre)


def mug(outer, inner=None, *, H=9.4, R=4.1, wall=0.42, base=0.8, shape='straight', taper=0.0,
        handle_style='c', handle_mat=None, drink=None, level=None, foot_mat='clay_unglazed',
        bands=(), textured=False, stain=None, flutes=0, segments=56, reach=2.9, centre=(0.0, 0.0, 0.0),
        rim_mat=None, handle_thick=0.85, handle_width=1.35):
    """A mug *H* tall and *R* in radius, its handle to +X: *outer* glaze
    outside (and inside unless *inner*), an unglazed foot ring, optional
    bands of other glazes outside ((y0, y1, material), ...), a drink
    (*drink* material, at *level* below the rim), a dried coffee line
    inside (*stain*: the height it was drunk down from) and the dregs."""
    if shape == 'straight':
        def r_out(y):
            return R - taper * (1.0 - y / H) + 0.12 * math.sin(math.pi * min(y / H, 1.0))
    elif shape == 'belly':
        def r_out(y):
            f = y / H
            return R * (0.86 + 0.20 * math.sin(math.pi * (0.15 + 0.7 * f)) - 0.06 * f)
    elif shape == 'barrel':
        def r_out(y):
            f = min(max(y / H, 0.0), 1.0)
            return R * (0.90 + 0.10 * math.sqrt(min(f / 0.12, 1.0)) - 0.035 * (2 * f - 1) ** 2) - 0.02
    else:
        raise ValueError(shape)
    inner = inner or outer
    breaks = [b for y0, y1, _ in bands for b in (y0, y1)]
    if stain:
        breaks += [stain - 0.25, stain, stain + 0.05]
    if drink:
        breaks += [H - level]
    prof, mids = vessel_profile(r_out, H, wall, base, breaks=breaks)

    def mat_fn(s):
        kind, y = mids[s]
        if kind == 'foot':
            return foot_mat
        if kind == 'rim':
            return rim_mat or outer
        if kind == 'out':
            for y0, y1, mat in bands:
                if y0 <= y <= y1:
                    return mat
            return outer
        if stain and kind == 'in' and stain - 0.25 <= y <= stain + 0.05:
            return 'coffee_stain_dry'
        return inner
    point_fn = None
    if flutes:
        def point_fn(Rr, Y, PHI):
            out_side = Rr > 0
            k = np.clip(Y / 1.2, 0, 1) * np.clip((H - 0.8 - Y) / 1.0, 0, 1)
            return Rr + out_side * 0.07 * k * np.cos(flutes * PHI) * (Rr >= r_out(H / 2) - wall * 0.5), Y
    parts = revolve(outer, prof, segments=segments, mat_fn=mat_fn, point_fn=point_fn,
                    v_fn=(lambda Y: Y / H) if textured else None, u_offset=0.75, centre=centre)
    if handle_style:
        if handle_style == 'c':
            path = handle_path(r_out, H - 1.7, 2.0, reach)
        elif handle_style == 'd':
            path = handle_path(r_out, H - 1.4, 1.6, reach, shape=0.2)
        elif handle_style == 'ear':
            path = handle_path(r_out, H - 1.0, H * 0.35, reach, shape=0.9, droop=0.3)
        else:
            raise ValueError(handle_style)
        parts += place(handle(handle_mat or outer, path, handle_thick, handle_width), offset=centre)
    r_in = (lambda y: r_out(y) - wall)
    if drink:
        see_through = _alpha(outer) < 1.0
        parts += liquid(drink, r_in, H - level, segments, centre,
                        bottom=base + 0.02 if see_through else None)
    elif stain is not None:
        parts += liquid('coffee_dregs', r_in, base + 0.12, segments, centre)
    return parts


def mug_stoneware():
    """Speckled oatmeal stoneware with a dark brown glaze run down from the
    rim in drips (textured), brown inside, black coffee in it."""
    return mug('stoneware_drip', 'glaze_brown_dark', H=9.2, R=4.25, wall=0.5, shape='belly', textured=True,
               drink='coffee', level=1.3, rim_mat='glaze_brown_dark', handle_mat='glaze_brown_dark',
               handle_thick=1.0, handle_width=1.5)


def mug_burnt_orange():
    """Glossy burnt-orange mug, cream inside, empty and clean."""
    return mug('glaze_burnt_orange', 'glaze_cream', H=9.5, R=4.0)


def mug_mustard():
    """Mustard mug, emptied: a dried coffee line inside and the dregs."""
    return mug('glaze_mustard', H=9.0, R=4.15, shape='barrel', stain=6.3, reach=2.6)


def mug_avocado():
    """Avocado-green mug of milky coffee."""
    return mug('glaze_avocado', 'glaze_cream', H=9.6, R=4.0, drink='coffee_milky', level=1.6)


def mug_cream_stripes():
    """Cream mug with two brown bands near the rim, black coffee."""
    return mug('glaze_cream', H=9.4, R=4.1, bands=((6.9, 7.5, 'glaze_brown'), (7.9, 8.2, 'glaze_brown')),
               drink='coffee', level=1.8)


def mug_flower_band():
    """White mug with an orange-and-brown band of stripes and daisies
    (textured), empty."""
    return mug('glaze_flower', 'glaze_white', H=9.4, R=4.0, textured=True, foot_mat='clay_unglazed_light',
               handle_mat='glaze_white', rim_mat='glaze_white')


def mug_diner():
    """Tall heavy tapered diner mug in buff glaze, narrow at the foot, a
    thick D handle, half full of coffee."""
    return mug('glaze_buff', H=11.2, R=4.3, taper=0.75, wall=0.62, base=1.1, handle_style='d',
               drink='coffee', level=2.6, foot_mat='clay_unglazed_light', reach=2.4, handle_thick=1.05,
               handle_width=1.6)


def mug_smoked_glass():
    """Smoked brown glass mug with faint flutes and a heavy base, black
    coffee showing through."""
    return mug('glass_smoke', H=9.6, R=4.0, wall=0.38, base=1.1, foot_mat='glass_smoke', drink='coffee',
               level=1.5, flutes=14, reach=2.8, handle_thick=0.95, handle_width=1.25)



def surface_patch(material, centre, normal, tangent, size, thick=0.03, seed=0, rings=3, segments=10):
    """A small flat irregular patch (an enamel chip, an ash smudge) lying on
    a surface at *centre*, facing *normal*: a squashed sphere *size*
    (half-lengths along *tangent* and across) and *thick* proud."""
    rng = np.random.default_rng(seed)
    blob = sphere(material, (0.0, 0.0, 0.0), 1.0, rings, segments)
    k = rng.uniform(0.6, 1.0, 3)
    wob = rng.uniform(0, 2 * math.pi, 2)

    def shape(v):
        a = np.arctan2(v[:, 2], v[:, 0])
        r = 1.0 + 0.25 * np.sin(2 * a + wob[0]) * k[0] + 0.15 * np.sin(3 * a + wob[1]) * k[1]
        return np.stack([v[:, 0] * r * size[0], v[:, 1] * thick, v[:, 2] * r * size[1]], 1)
    blob = warp(blob, shape)[0]
    n = _unit(np.asarray(normal, float))
    t = _unit(np.asarray(tangent, float) - n * np.dot(tangent, n))
    b = np.cross(t, n)
    m = np.stack([t, n, b], axis=1)                      # local x, y, z -> t, n, b
    return place(blob, m, offset=centre)


def enamel_camp_mug():
    """Speckled blue enamel (graniteware) camping mug: thin straight steel
    walls, a black rolled rim, a black strap handle riveted on, a few
    chips showing the dark steel, empty."""
    H, R, t = 8.0, 4.3, 0.12
    prof, kinds = [], []

    def add(p, k):
        prof.append(p)
        kinds.append(k)
    add((0.0, 0.16), 'out')
    add((R - 0.55, 0.16), 'out')
    add((R - 0.35, 0.0), 'out')
    add((R - 0.2, 0.0), 'out')
    for a in np.radians(np.linspace(-90, 0, 4))[1:]:
        add((R - 0.2 + 0.2 * math.cos(a), 0.2 + 0.2 * math.sin(a)), 'out')
    for y in np.linspace(0.4, H - 0.25, 8):
        add((R, y), 'out')
    rc, rr = (R + 0.02, H - 0.19), 0.19
    for a in np.radians(np.linspace(-40, 250, 12)):
        add((rc[0] + rr * math.cos(a), rc[1] + rr * math.sin(a)), 'rim')
    for y in np.linspace(H - 0.4, 0.45, 8):
        add((R - t, y), 'in')
    for a in np.radians(np.linspace(0, -90, 4))[1:]:
        add((R - t - 0.2 + 0.2 * math.cos(a), 0.45 + 0.2 * math.sin(a)), 'in')
    add((0.0, 0.25), 'in')
    parts = revolve('enamel_speckle', prof, segments=56, smooth=60.0,
                    mat_fn=lambda s: 'enamel_rim_black' if kinds[s] == 'rim' else 'enamel_speckle',
                    v_fn=lambda Y: Y / 8.6, u_scale=3.0)
    # The strap handle, riveted top and bottom.
    path = bezier((R - 0.05, H - 1.2, 0.0), (R + 3.6, H - 0.9, 0.0), (R + 3.2, 1.6, 0.0), (R - 0.05, 2.0, 0.0), 24)
    strap = plate_loop(0.75, 0.07, 2)
    strap = np.stack([strap[:, 1], strap[:, 0]], 1)[::-1]
    parts += strip('enamel_rim_black', path, (0.0, 0.0, 1.0), [strap] * len(path), caps=True)
    for y in (H - 1.2, 2.0):
        parts.append(place(sphere('steel_dark', (0, 0, 0), 0.22, 4, 10), np.diag([0.5, 1, 1]),
                           offset=(R + 0.1, y, 0.0)))
        parts.append(place(sphere('steel_dark', (0, 0, 0), 0.2, 4, 10), np.diag([0.5, 1, 1]),
                           offset=(R - t - 0.02, y, 0.0)))
    # Chips: at the rim, by the base and on the side.
    for k, (ang, y, sz) in enumerate(((200.0, H - 0.45, (0.35, 0.22)), (320.0, 0.6, (0.5, 0.3)),
                                      (25.0, 5.2, (0.18, 0.14)), (150.0, 1.1, (0.22, 0.16)))):
        a = math.radians(ang)
        n = np.array([math.sin(a), 0.0, math.cos(a)])
        tangent = (0.0, 1.0, 0.0) if k % 2 else np.cross(n, (0, 1, 0))
        parts.append(surface_patch('enamel_chip', n * R + (0, y, 0), n, tangent, sz, 0.025, seed=k))
    return parts


def saucer(material, radius=7.2, well=3.3, foot_mat='clay_unglazed_light', centre=(0.0, 0.0, 0.0),
           band=None, segments=56):
    """A saucer *radius* across with a flat well of *well* radius for the
    cup's foot. Returns (meshes, height of the well floor)."""
    s = radius / 7.2
    prof = [(0.0, 0.18), (3.9 * s, 0.18), (4.05 * s, 0.0), (4.45 * s, 0.0), (4.6 * s, 0.15),
            (5.6 * s, 0.55), (6.6 * s, 1.05), (7.05 * s, 1.35), (radius, 1.55), (radius - 0.06, 1.68),
            (radius - 0.22, 1.66), (6.4 * s, 1.30), (5.2 * s, 0.98), (4.2 * s, 0.78), (well, 0.66),
            (well - 0.3, 0.62), (0.0, 0.62)]

    def mat_fn(i):
        if i < 4:
            return foot_mat
        if band and 7 <= i <= 10:
            return band
        return material
    return revolve(material, prof, segments=segments, smooth=40.0, mat_fn=mat_fn, centre=centre), 0.62


def teaspoon(material='steel_satin'):
    """A teaspoon 12 cm long lying along -Z from its bowl at the origin
    (the bowl's lowest point on y 0)."""
    bowl_prof = [(0.0, 0.0), (0.45, 0.04), (0.8, 0.16), (0.98, 0.33), (1.0, 0.42), (0.95, 0.45),
                 (0.78, 0.32), (0.42, 0.14), (0.0, 0.10)]
    bowl = revolve(material, bowl_prof, segments=28, smooth=70.0)
    bowl = warp(bowl, lambda v: v * np.array([0.68, 1.0, 1.0]))
    path = bezier((0.0, 0.40, -0.85), (0.0, 0.62, -3.5), (0.0, 0.85, -7.0), (0.0, 1.05, -10.5), 16)
    loops = []
    for k in range(len(path)):
        f = k / (len(path) - 1.0)
        w = 0.22 + 0.25 * f ** 1.5 + 0.08 * math.exp(-((f - 0.05) / 0.05) ** 2)
        loops.append(plate_loop(w, 0.06, 2))
    handle_ = strip(material, path, (0.0, 1.0, 0.0), loops, caps=True)
    end = place(sphere(material, (0, 0, 0), 1.0, 5, 12), np.diag([0.47, 0.06, 0.5]),
                offset=path[-1] + np.array([0.0, 0.0, -0.4]))
    return bowl + handle_ + [end]


def _flare(y0, y1, lo, hi=1.0, power=0.6):
    """A warp scaling x and z from *lo* at height *y0* to *hi* at *y1*."""
    def fn(v):
        f = lo + (hi - lo) * np.clip((v[:, 1] - y0) / (y1 - y0), 0, 1) ** power
        return np.stack([v[:, 0] * f, v[:, 1], v[:, 2] * f], 1)
    return fn


def cup_and_saucer():
    """A cream porcelain cup and saucer with brown rims, black coffee in the
    cup and a teaspoon on the saucer; the handle to +X."""
    parts, well = saucer('porcelain_cream', band='glaze_brown', segments=48)
    cup = mug('porcelain_cream', H=6.3, R=4.3, wall=0.28, base=0.5, handle_style=None, rim_mat='glaze_brown',
              drink='coffee', level=1.0, foot_mat='clay_unglazed_light', segments=48)
    cup = warp(cup, _flare(0.0, 6.3, 0.62))
    rf = 4.3 * (0.62 + 0.38 * (4.6 / 6.3) ** 0.6)
    path = bezier((rf * 0.97 - 0.15, 5.2, 0.0), (rf + 2.6, 5.9, 0.0), (rf + 1.6, 2.4, 0.0),
                  (4.3 * (0.62 + 0.38 * (2.6 / 6.3) ** 0.6) - 0.2, 2.6, 0.0), 22)
    cup += handle('porcelain_cream', path, 0.55, 0.8)
    parts += place(cup, offset=(0.0, well, 0.0))
    # The teaspoon's bowl in the saucer by the cup, its handle out over the rim.
    a = math.radians(25.0)
    d = np.array([math.sin(a), 0.0, math.cos(a)])
    parts += place(teaspoon(), rot('y', 205.0) @ rot('x', 11.0), offset=d * 4.6 + (0.0, 0.88, 0.0))
    return parts


def mug_on_saucer():
    """A glossy brown mug of black coffee on its matching saucer."""
    parts, well = saucer('glaze_brown', radius=8.0, foot_mat='clay_unglazed')
    parts += mug('glaze_brown', 'glaze_cream', H=8.8, R=3.9, drink='coffee', level=1.4,
                 centre=(0.0, well, 0.0), shape='belly', reach=2.6)
    return parts


def coffee_ring_stain():
    """The ring a wet coffee mug leaves on a desk, about 8 cm across, and
    the arc of a second one: a faint fill inside a darker dried edge, lying
    on y 0 (translucent; set it a hair above a desk top)."""
    parts = []
    for k, (cx, cz, r, a0, a1) in enumerate(((0.0, 0.0, 4.0, 0.0, 360.0), (2.6, -1.4, 3.9, 200.0, 330.0))):
        def pfn(R, Y, PHI, k=k):
            return R * (1.0 + 0.025 * _noise1(PHI, 40 + k)), Y
        ang = np.linspace(a0, a1, 97 if a1 - a0 >= 360 else 40)
        y = 0.012 + 0.002 * k
        parts += revolve('coffee_stain_edge', [(r + 0.04, y), (r - 0.22, y)], angles=ang, point_fn=pfn,
                         centre=(cx, 0.0, cz))
        if k == 0:
            parts += revolve('coffee_stain', [(r - 0.2, 0.01), (r * 0.5, 0.01), (0.0, 0.01)], angles=ang,
                             point_fn=pfn, centre=(cx, 0.0, cz))
    parts += revolve('coffee_stain_edge', [(0.45, 0.012), (0.0, 0.012)], segments=24, centre=(-4.9, 0.0, 2.1),
                     point_fn=lambda R, Y, P: (R * (1 + 0.15 * _noise1(P, 9)), Y))
    return parts


def thermos_jug(centre=(0.0, 0.0, 0.0)):
    """A 1970s vacuum coffee jug, 25 cm tall: an orange body between a brown
    base band and shoulder collar, a cream push-button lid with its pouring
    lip to -X, a brown handle to +X."""
    prof = [(0.0, 0.0), (5.9, 0.0), (6.3, 0.25), (6.45, 0.9), (6.45, 2.0), (6.3, 2.2), (6.3, 2.5),
            (6.35, 6.0), (6.3, 11.0), (6.15, 15.5), (6.0, 17.2), (6.1, 17.5), (6.1, 19.4), (5.6, 20.0),
            (5.3, 20.2), (5.2, 20.9), (4.6, 22.2), (3.6, 23.0), (2.2, 23.4), (2.0, 23.5), (2.0, 24.4),
            (1.7, 24.8), (0.0, 24.85)]
    mids = [(prof[i][1] + prof[i + 1][1]) / 2 for i in range(len(prof) - 1)]

    def mat_fn(i):
        y = mids[i]
        if y < 2.25 or 17.3 < y < 20.1:
            return 'plastic_brown'
        if y > 20.1:
            return 'plastic_cream'
        return 'plastic_orange'
    parts = revolve('plastic_orange', prof, segments=56, smooth=35.0, mat_fn=mat_fn, centre=centre)
    lip = bezier((-4.2, 21.8, 0.0), (-5.6, 21.9, 0.0), (-6.6, 21.4, 0.0), (-7.0, 21.0, 0.0), 8)
    loops = [np.array(circle(1.0, 12)) * (0.5 - 0.2 * k / 7.0, 1.3 - 0.4 * k / 7.0) for k in range(8)]
    parts += place(strip('plastic_cream', lip, (0.0, 0.0, 1.0), loops, caps=True), offset=centre)
    path = bezier((5.6, 18.6, 0.0), (11.5, 19.5, 0.0), (11.0, 8.0, 0.0), (6.0, 6.5, 0.0), 28)
    parts += place(handle('plastic_brown', path, 1.5, 2.3, flare=0.3), offset=centre)
    return parts


def coffee_tray():
    """A desk coffee set: a brown melamine tray 44 x 30 cm with an orange
    vacuum jug, two mugs (one with coffee) and a teaspoon."""
    b = 15.0
    prof = [(0.0, 0.0), (14.0, 0.0), (14.5, 0.15), (15.0, 2.1), (14.95, 2.3), (14.75, 2.35), (14.55, 2.2),
            (14.0, 0.75), (13.6, 0.47), (13.2, 0.42), (0.0, 0.42)]
    prof = [(r / b, y) for r, y in prof]
    parts = revolve('melamine_brown', prof, angles=np.linspace(0, 360, 97), smooth=40.0,
                    point_fn=_squarish(22.0, 15.0, 7.0))
    floor = 0.42
    parts += thermos_jug(centre=(-12.0, floor, -2.5))
    parts += place(mug('glaze_burnt_orange', 'glaze_cream', H=9.5, R=4.0, drink='coffee', level=1.7,
                       segments=36), rot('y', -30.0), offset=(4.0, floor, -6.0))
    parts += place(mug('glaze_burnt_orange', 'glaze_cream', H=9.5, R=4.0, segments=36), rot('y', 20.0),
                   offset=(9.5, floor, 5.5))
    parts += place(teaspoon(), rot('y', 100.0), offset=(-1.5, floor, 8.5))
    return parts


# --- clipboards -------------------------------------------------------------

def rounded_slab(material, half_x, half_z, y0, y1, power=10.0, edge=None, top_mat=None, bottom_mat=None,
                 segments=64):
    """A flat slab between *y0* and *y1*, a superellipse *half_x* by
    *half_z* in plan, its edge rounded (*edge*, default half the thickness)."""
    t = y1 - y0
    e = min(edge if edge is not None else t / 2.0, t / 2.0)
    b = half_z
    prof = [(0.0, y0), (b - e * 1.2, y0)]
    for a in np.radians(np.linspace(-90, 0, 4))[1:]:
        prof.append((b - e + e * math.cos(a), y0 + e + e * math.sin(a)))
    for a in np.radians(np.linspace(0, 90, 4))[1:] if t > 2 * e + 1e-6 else np.radians(np.linspace(0, 90, 4))[1:]:
        prof.append((b - e + e * math.cos(a), y1 - e + e * math.sin(a)))
    prof += [(b - e * 1.2, y1), (0.0, y1)]
    prof = [(r / b, y) for r, y in prof]
    n = len(prof) - 1

    def mat_fn(i):
        if i == 0 and bottom_mat:
            return bottom_mat
        if i == n - 1 and top_mat:
            return top_mat
        return material
    corner = math.degrees(math.atan2(half_x, half_z))
    angles = _angles_with(segments, [corner, 180 - corner, 180 + corner, 360 - corner], 12, 11)
    return revolve(material, prof, angles=angles, smooth=60.0, point_fn=_squarish(half_x, half_z, power),
                   mat_fn=mat_fn)


def sheet(top_mat, back_mat, x0, x1, z0, z1, y, lift=None, angle=0.0, wave=0.04, seed=0, steps=(10, 14)):
    """A sheet of paper lying at height *y* over x0..x1, z0..z1 (its top edge
    at z0, under the clip), turned *angle* degrees about its top edge's
    middle, a faint ripple, and a corner curling up: *lift* is
    (corner 'br' or 'bl', height, reach)."""
    rng = np.random.default_rng(seed)
    nu, nv = steps
    xs = np.linspace(x0, x1, nu)
    zs = np.linspace(z1, z0, nv)                        # v runs bottom (+z) to top (-z)
    X, Z = np.meshgrid(xs, zs, indexing='ij')
    ph = rng.uniform(0, 6.28, 2)
    fz = np.clip((Z - z0) / (z1 - z0), 0, 1)            # 0 under the clip, 1 at the bottom
    Y = y + wave * fz * (np.sin(X * 0.45 + ph[0]) * np.sin(Z * 0.3 + ph[1]))
    if lift:
        corner, h, reach = lift
        cx = x1 if corner == 'br' else x0
        d = (np.abs(X - cx) + np.abs(Z - z1)) / reach
        t = np.clip(1.0 - d, 0.0, 1.0)
        Y = Y + h * t ** 2.2
    P = np.stack([X, Y, Z], -1)
    c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
    pivot = np.array([(x0 + x1) / 2.0, 0.0, z0])
    rel = P - pivot
    P = pivot + np.stack([rel[..., 0] * c + rel[..., 2] * s, rel[..., 1], -rel[..., 0] * s + rel[..., 2] * c], -1)
    top = surface(top_mat, P)[0]
    U, V = np.meshgrid(np.linspace(0, 1, nu), np.linspace(0, 1, nv), indexing='ij')
    top.uv = np.stack([U, V], -1).reshape(-1, 2)
    back = surface(back_mat, P - np.array([0.0, 0.012, 0.0]), flip=True)[0]
    return [top, back]


def spring_clip(material, board_top, paper_top, lip_lift=0.0, width=9.6, z_hinge=-13.6, plate_mat=None):
    """A clipboard's spring clip, its jaw biting towards +Z: a base plate
    riveted to the board, the hinge roll, a curved jaw coming down on the
    paper at about z -9.8 with a turned-up lip, and a lever rising back
    past the board's top edge to a tab with a hanging hole."""
    top = board_top
    hy = top + 0.45
    parts = [box(plate_mat or material, (-width / 2 + 0.3, top - 0.02, z_hinge - 1.9),
                 (width / 2 - 0.3, top + 0.1, z_hinge + 0.6), 0.05, rounds=2)]
    for sx in (-1.0, 1.0):
        parts.append(place(sphere(material, (0, 0, 0), 1.0, 5, 12), np.diag([0.36, 0.14, 0.36]),
                           offset=(sx * (width / 2 - 1.3), top + 0.1, z_hinge - 1.0)))
    parts.append(cylinder(material, (-width / 2 + 0.6, hy, z_hinge), width - 1.2, 0.36, 18, axis=0))
    for sx in (-1.0, 1.0):                                # coil ends of the spring
        parts.append(cylinder('steel_dark', (sx * (width / 2 - 0.6) - (0.5 if sx > 0 else 0.0), hy, z_hinge), 0.5,
                              0.3, 14, axis=0))
    lip_y = paper_top + 0.1 + lip_lift
    jaw = bezier((0.0, lip_y + 0.28, -9.35), (0.0, lip_y + 0.05, -9.55), (0.0, lip_y - 0.02, -9.9),
                 (0.0, lip_y + 0.08, -10.3), 5)
    arch = bezier((0.0, lip_y + 0.08, -10.3), (0.0, top + 1.15 + lip_lift * 0.5, -11.6),
                  (0.0, hy + 0.75, z_hinge + 0.6), (0.0, hy + 0.42, z_hinge), 10)
    lever = bezier((0.0, hy + 0.42, z_hinge), (0.0, hy + 0.36, z_hinge - 0.5), (0.0, top + 1.3, -14.9),
                   (0.0, top + 1.75, -15.7), 10)
    path = np.vstack([jaw, arch[1:], lever[1:]])
    count = len(path)
    t = m70._tangents(path, False)
    ups = np.stack([np.zeros(count), -t[:, 2], t[:, 1]], 1)        # in the YZ plane, square to the path
    ups = np.where(ups[:, 1:2] < 0, -ups, ups)
    loops = []
    for k in range(count):
        f = k / (count - 1.0)
        if f < 0.62:
            w = width / 2.0 * (0.94 + 0.06 * math.sin(math.pi * min(f / 0.62, 1.0)))
        else:
            g = (f - 0.62) / 0.38
            w = width / 2.0 * (1.0 - 0.36 * _smoothstep(0.0, 0.5, g)) - 0.2 * g
        loops.append(plate_loop(w, 0.055, 2))
    parts += strip(material, path, ups, loops, caps=True)
    # The tab with the hanging hole, carrying on along the lever.
    tan = _unit(path[-1] - path[-3])
    n = _unit(np.cross(tan, (1.0, 0.0, 0.0)))
    if n[1] < 0:
        n = -n
    hw = loops[-1][:, 0].max()
    outer = np.array(m70.squircle(hw, 1.5, 3.0, 28))
    inner = np.array(circle(0.55, 28))
    tab = holed_plate(material, outer, inner, -0.055, 0.055)
    m = np.stack([np.array([-1.0, 0.0, 0.0]), n, tan], axis=1)
    centre = path[-1] + tan * 1.0
    parts.append(place(tab, m, offset=centre))
    return parts


def pencil(length=15.0, r=0.38):
    """A yellow hexagonal pencil along +X from its eraser at the origin:
    a pink eraser in a ridged aluminium ferrule, the sharpened wood cone
    with its scalloped edge and the graphite point. Centred on y = 0."""
    L = length
    prof = [(0.0, 0.0), (0.26, 0.02), (0.31, 0.12), (0.32, 0.7)]
    ridges = [(0.35, 0.75), (0.355, 0.8)]
    for k in range(4):
        y = 0.85 + 0.2 * k
        ridges += [(0.37, y), (0.345, y + 0.1)]
    prof += ridges + [(0.37, 1.7), (0.37, 1.75), (r, 1.76), (r, L - 2.0)]
    prof += [(r * (1 - f) + 0.075 * f, L - 2.0 + 1.62 * f) for f in np.linspace(0.08, 1.0, 6)]
    prof += [(0.04, L - 0.12), (0.0, L)]
    mids = [(prof[i][1] + prof[i + 1][1]) / 2 for i in range(len(prof) - 1)]

    def mat_fn(i):
        y = mids[i]
        if y < 0.72:
            return 'eraser_pink'
        if y < 1.76:
            return 'aluminium_satin'
        if y < L - 2.0:
            return 'pencil_yellow'
        if y < L - 0.38:
            return 'wood_cedar'
        return 'graphite'

    def hexed(R, Y, PHI):
        d = np.mod(PHI, math.pi / 3.0) - math.pi / 6.0
        poly = r * math.cos(math.pi / 6.0) / np.cos(d)
        return np.where(Y > 1.755, np.minimum(R, poly), R), Y
    parts = revolve('pencil_yellow', prof, angles=np.linspace(0.0, 360.0, 37), smooth=40.0, point_fn=hexed,
                    mat_fn=mat_fn)
    return place(parts, rot('z', -90.0))


def biro(length=14.6):
    """A stick biro along +X from its end plug at the origin: a clear
    hexagonal barrel with the blue ink tube inside, a blue plug, a clear
    cone and a brass point. Centred on y = 0."""
    L = length
    r = 0.4
    prof = [(0.0, 0.0), (0.27, 0.0), (0.3, 0.1), (0.3, 0.45), (r, 0.5), (r, L - 2.2)]
    prof += [(r * (1 - f) + 0.14 * f, L - 2.2 + 1.7 * f) for f in np.linspace(0.1, 1.0, 5)]
    prof += [(0.11, L - 0.45), (0.08, L - 0.1), (0.0, L)]
    mids = [(prof[i][1] + prof[i + 1][1]) / 2 for i in range(len(prof) - 1)]

    def mat_fn(i):
        y = mids[i]
        if y < 0.48:
            return 'plastic_blue'
        if y > L - 0.5:
            return 'brass'
        return 'plastic_clear'

    def hexed(R, Y, PHI):
        d = np.mod(PHI, math.pi / 3.0) - math.pi / 6.0
        poly = r * math.cos(math.pi / 6.0) / np.cos(d)
        return np.where((Y > 0.49) & (Y < L - 2.1), np.minimum(R, poly), R), Y
    parts = revolve('plastic_clear', prof, angles=np.linspace(0.0, 360.0, 25), smooth=40.0, point_fn=hexed,
                    mat_fn=mat_fn)
    parts.append(cylinder('ink_blue', (0.0, 0.45, 0.0), L - 1.2, 0.1, 10))
    return place(parts, rot('z', -90.0))


PAGE = (21.6, 27.9)


def clipboard(board='hardboard', clip='chrome', pages=(), half=(11.5, 16.0), thick=0.32, power=10.0,
              back='hardboard_back', tucked=None, clip_width=9.6, seed=0):
    """A clipboard lying flat, its clip at -Z: a board *half* (x, z) in
    half-size with rounded corners, sheets of paper under the clip (*pages*,
    bottom first: (front, back, dx, dz, angle, lift)), and optionally a
    pencil or biro tucked under the jaw (*tucked*: 'pencil' or 'biro')."""
    parts = rounded_slab(board, half[0], half[1], 0.0, thick, power=power, edge=min(thick / 2.0, 0.12),
                         bottom_mat=back)
    y = thick + 0.02
    pw, ph = PAGE
    z_top = -12.9
    for k, (front, back_mat, dx, dz, ang, lift) in enumerate(pages):
        parts += sheet(front, back_mat, -pw / 2 + dx, pw / 2 + dx, z_top + dz, z_top + dz + ph, y, lift, ang,
                       seed=seed)
        y += 0.03
    lip_lift = 0.0
    if tucked:
        maker = pencil if tucked == 'pencil' else biro
        thing = maker()
        lip_lift = 0.74
        parts += place(thing, rot("y", 2.0), offset=(-9.4, y + 0.39, -10.15))
    parts += spring_clip(clip, thick, y, lip_lift=lip_lift, width=clip_width)
    return parts


def _pages(top, under, lift=('br', 1.4, 7.0), carbons=False):
    """Page specs: *under* (a list of front materials) then *top*, each a
    little askew; the top one and the one under it curl at a corner."""
    out = []
    rng = np.random.default_rng(len(under) * 7 + 3)
    for i, front in enumerate(under):
        back_mat = {'paper_form_pink': 'paper_pink', 'paper_form_yellow': 'paper_yellow',
                    'carbon_paper': 'carbon_paper'}.get(front, 'paper_white')
        if carbons:
            dx, dz, ang = (0.25 * (i + 1), 0.15 * (i + 1), 0.0)
        else:
            dx, dz, ang = rng.uniform(-0.25, 0.25), rng.uniform(-0.1, 0.2), rng.uniform(-0.8, 0.8)
        this_lift = (lift[0], lift[1] * 0.55, lift[2] * 0.9) if i == len(under) - 1 and lift else None
        out.append((front, back_mat, dx, dz, ang, this_lift))
    out.append((top, 'paper_white', 0.0, 0.0, 0.0, lift))
    return out


def clipboard_hardboard():
    """Brown hardboard clipboard, chrome clip, a purchase requisition on
    top of three more forms, its corner curling up."""
    return clipboard(pages=_pages('paper_form', ['paper_ledger', 'paper_checklist', 'paper_ledger']), seed=1)


def clipboard_carbon_set():
    """Hardboard clipboard with a black clip holding a carbon-copy set:
    the white form on top, carbons between pink and yellow copies, each
    showing a few millimetres at the edge."""
    under = ['paper_form_yellow', 'carbon_paper', 'paper_form_pink', 'carbon_paper']
    return clipboard(clip='steel_black_enamel', pages=_pages('paper_form', under, ('br', 1.8, 8.0), carbons=True),
                     seed=2)


def clipboard_pencil():
    """Hardboard clipboard, chrome clip, a daily check list with a yellow
    pencil tucked under the clip."""
    return clipboard(pages=_pages('paper_checklist', ['paper_ledger'], ('bl', 1.0, 6.0)), tucked='pencil', seed=3)


def clipboard_orange():
    """Orange plastic clipboard with rounder corners and a brown plastic
    clip, a time record on it."""
    return clipboard(board='plastic_orange', back='plastic_orange', clip='plastic_brown', thick=0.42, power=6.0,
                     pages=_pages('paper_ledger', ['paper_ledger', 'paper_ledger'], ('br', 1.1, 6.0)), seed=4)


def clipboard_aluminium():
    """Thin satin aluminium clipboard, chrome clip, a requisition and a
    clear stick biro under the clip."""
    return clipboard(board='aluminium_satin', back='aluminium_satin', thick=0.16,
                     pages=_pages('paper_form', ['paper_checklist'], ('br', 0.9, 6.0)), tucked='biro', seed=5)


def clipboard_hanging():
    """A hardboard clipboard hung on a wall hook by its clip's hole: upright
    in XY with its back at z = 0, the clip at the top, facing +Z."""
    parts = clipboard(pages=_pages('paper_ledger', ['paper_checklist', 'paper_ledger'], ('br', 1.6, 8.0)), seed=6)
    return place(parts, rot('x', 90.0), offset=(0.0, 16.0, 0.0))


# --- smoking ----------------------------------------------------------------

def _dir(deg):
    """The unit vector in XZ at *deg* (0 at +Z, 90 at +X), as revolve's angles."""
    a = math.radians(deg)
    return np.array([math.sin(a), 0.0, math.cos(a)])


def cigarette(length, filter_len=2.2, r=0.39, end='burnt', ash=0.0, crushed=0.0, seed=0):
    """A filter cigarette along +X from its filter end at the origin, centred
    on y = 0, *length* to the burnt end: a cream filter face, cork tipping,
    white paper, a charred ring and either a dark burnt end ('burnt'), a
    grey ash column *ash* long ('ash') or that with a glowing ring under
    it ('lit'). *crushed* (0..1) bends and flattens the burnt end the way a
    stubbed-out butt is."""
    L = length
    prof = [(0.0, 0.0), (r - 0.05, 0.0), (r - 0.01, 0.03), (r, 0.08), (r, filter_len * 0.5), (r, filter_len),
            (r, filter_len + 0.01)]
    prof += [(r, y) for y in np.linspace(filter_len + 0.4, L - 0.2, max(int((L - filter_len) / 0.8), 1))]
    prof += [(r * 0.97, L - 0.07), (r * 0.9, L)]
    kinds = ['filter'] * 3 + ['tip'] * 3 + ['paper'] * (len(prof) - 8) + ['char']
    if end == 'burnt':
        prof += [(r * 0.6, L + 0.06), (r * 0.25, L + 0.05), (0.0, L + 0.02)]
        kinds += ['char', 'ashd', 'ashd']
    else:
        a0 = L + (0.12 if end == 'lit' else 0.0)
        prof += [(r * 0.92, a0)]
        kinds += ['ember' if end == 'lit' else 'char']
        rng = np.random.default_rng(seed)
        for y in np.linspace(a0 + 0.2, a0 + ash - 0.2, 5):
            prof.append((r * rng.uniform(0.88, 0.97), y))
            kinds.append('ash')
        prof += [(r * 0.8, a0 + ash), (r * 0.4, a0 + ash + 0.08), (0.0, a0 + ash + 0.06)]
        kinds += ['ash', 'ash', 'ash']
    mats = {'filter': 'filter_end', 'tip': 'cork_tipping', 'paper': 'cig_paper', 'char': 'char_black',
            'ashd': 'ash_dark', 'ash': 'ash_grey', 'ember': 'ember'}

    def mat_fn(i):
        return mats[kinds[min(i, len(kinds) - 1)]]
    parts = revolve('cig_paper', prof, segments=12, smooth=45.0, mat_fn=mat_fn)
    parts = place(parts, rot('z', -90.0))
    if crushed:
        rng = np.random.default_rng(seed + 100)
        side = rng.choice([-1.0, 1.0])
        k0 = filter_len * 0.8

        def squash(v):
            v = v.copy()
            f = np.clip((v[:, 0] - k0) / max(L - k0, 1e-6), 0, 1)
            v[:, 1] *= 1.0 - 0.55 * crushed * f
            v[:, 2] = v[:, 2] * (1.0 + 0.35 * crushed * f) + side * crushed * 0.9 * f ** 2
            v[:, 1] -= crushed * 0.25 * f ** 1.5
            v[:, 0] -= crushed * 0.6 * f ** 2
            return v
        parts = warp(parts, squash)
    return parts


def lay(parts, at, heading, tilt=0.0, roll=0.0):
    """*parts* (modelled along +X, centred on y 0) turned *roll* about their
    length, tipped *tilt* degrees (the far end up), headed *heading*
    degrees (as revolve's angles) and moved to *at*."""
    m = rot('y', heading - 90.0) @ rot('z', tilt) @ rot('x', roll)
    return place(parts, m, offset=at)


def scatter_butts(rng, count, floor_y, reach, centre=(0.0, 0.0, 0.0), r=0.39, lit=False, keep_out=None):
    """*count* stubbed-out butts lying on a floor at *floor_y* within *reach*
    of *centre*, not on top of each other, some crushed."""
    out, spots = [], []
    tries = 0
    while len(spots) < count and tries < 400:
        tries += 1
        rad = reach * math.sqrt(rng.uniform(0.0, 1.0))
        ang = rng.uniform(0, 360)
        p = np.array(centre, float) + _dir(ang) * rad
        if any(np.linalg.norm(p - q) < 1.6 for q in spots):
            continue
        if keep_out is not None and keep_out(p):
            continue
        spots.append(p)
        length = rng.uniform(3.0, 4.6)
        crushed = rng.choice([0.0, 0.0, 0.6, 1.0])
        heading = rng.uniform(0, 360)
        cig = cigarette(length, crushed=crushed, seed=int(rng.integers(1000)))
        # Centre the butt on its spot.
        start = p - _dir(heading) * length / 2.0
        start[1] = floor_y + r * (1.0 - 0.4 * crushed) - 0.02
        roll = rng.choice([0.0, 180.0]) if crushed else rng.uniform(0, 360)
        out += lay(cig, start, heading, tilt=rng.uniform(-3, 3), roll=roll)
    return out


def ash_smudges(rng, count, floor_y, reach, centre=(0.0, 0.0, 0.0), size=(0.35, 1.0)):
    """Grey and dark ash smudges and flecks on a floor at *floor_y*."""
    out = []
    for k in range(count):
        rad = reach * math.sqrt(rng.uniform(0.0, 1.0))
        p = np.array(centre, float) + _dir(rng.uniform(0, 360)) * rad + (0.0, floor_y, 0.0)
        s = rng.uniform(*size)
        mat = 'ash_grey' if k % 2 else 'ash_dark'
        out.append(surface_patch(mat, p, (0, 1, 0), _dir(rng.uniform(0, 360)), (s, s * rng.uniform(0.5, 0.9)),
                                 thick=0.05 + 0.04 * rng.uniform(), seed=int(rng.integers(10000))))
    return out


def _polygon(n, threshold):
    """A point_fn squaring the points beyond *threshold* radius to an *n*-sided
    polygon (their radius its corner radius)."""
    def fn(R, Y, PHI):
        d = np.mod(PHI, 2 * math.pi / n) - math.pi / n
        poly = math.cos(math.pi / n) / np.cos(d)
        w = _smoothstep(threshold - 0.3, threshold, R)
        return R * (1.0 + (poly - 1.0) * w), Y
    return fn


def glass_ashtray(material, butts=0, lit=False, seed=0):
    """A heavy round cut-glass ashtray 15 cm across and 4.2 high: a
    sixteen-sided faceted outside, a broad flat top with three cigarette
    rests cut through it and a deep round bowl."""
    rests = [90.0, 210.0, 330.0]
    facets = 16
    angles = np.unique(np.concatenate([np.linspace(0, 360, facets * 4 + 1)[:-1],
                                       _angles_with(8, rests, 7.0, 13)[:-1]]))
    angles = np.concatenate([angles, [angles[0] + 360.0]])
    top = 4.2
    notch = _notches(rests, 0.55, 1.0, top, soft=0.3)
    outside = [(0.0, 0.0), (6.0, 0.0), (6.5, 0.12), (6.9, 0.55), (7.4, 1.4), (7.5, 2.6), (7.5, 3.9),
               (7.42, 4.15), (7.3, top)]
    parts = revolve(material, outside, angles=angles, smooth=20.0, flat=True,
                    point_fn=_chain(_polygon(facets, 6.6), notch))
    inside = [(7.3, top), (5.6, top), (5.35, top - 0.08), (5.15, top - 0.3), (4.6, 3.2), (3.9, 2.0), (3.3, 1.5),
              (2.6, 1.32), (0.0, 1.3)]
    parts += revolve(material, inside, angles=angles, smooth=35.0, point_fn=_chain(_polygon(facets, 7.2), notch))
    # A star cut under the base, seen through the glass.
    parts += revolve(material, [(5.4, 0.02), (4.0, 0.2), (0.0, 0.32)], segments=24, flat=True,
                     point_fn=lambda R, Y, P: (R, Y + 0.04 * (1.0 + np.cos(12 * P)) * (R / 5.4)))
    rng = np.random.default_rng(seed)
    floor = 1.3
    if butts:
        parts += scatter_butts(rng, butts, floor, 2.2)
        parts += ash_smudges(rng, 6, floor, 2.6)
    if lit:
        d = _dir(rests[0])
        cig = cigarette(6.0, end='lit', ash=1.6, seed=seed)
        # Filter outside, the ash end over the bowl, resting in the rest.
        start = d * 9.3 + (0.0, top - 1.0 + 0.39, 0.0)
        parts += lay(cig, start, rests[0] + 180.0, tilt=-6.0)
    return parts


def ashtray_glass_amber():
    """Heavy smoked-amber cut-glass ashtray, 15 cm, three rests; four
    stubbed-out butts, ash, and a lit cigarette with a long ash in a rest."""
    return glass_ashtray('glass_amber', butts=4, lit=True, seed=1)


def ashtray_glass_clear():
    """The same heavy cut-glass ashtray in clear glass, emptied but for a
    smear of ash and one butt."""
    return glass_ashtray('glass_clear', butts=1, seed=2)


def metal_bowl_ashtray(material, radius=7.0, depth=3.0, rests=(0.0, 120.0, 240.0), hammered=False, butts=3,
                       seed=0):
    """A spun metal bowl ashtray: a shallow round bowl of thin sheet with a
    rolled rim and pressed cigarette rests, on a small foot ring."""
    R, H, t = radius, depth, 0.1
    prof = [(0.0, 0.25), (2.4, 0.25), (2.6, 0.0), (2.9, 0.0), (3.1, 0.2)]
    for f in np.linspace(0.0, 1.0, 9)[1:]:
        a = math.radians(90.0 * f)
        prof.append((3.1 + (R - 3.1) * math.sin(a), 0.2 + (H - 0.4) * (1 - math.cos(a))))
    rr = 0.22
    cx, cy = R - rr + 0.1, H - rr
    for a in np.radians(np.linspace(-20, 230, 9)):
        prof.append((cx + rr * math.cos(a), cy + rr * math.sin(a)))
    inner = []
    for f in np.linspace(1.0, 0.0, 9):
        a = math.radians(90.0 * f)
        inner.append((3.1 - t + (R - 3.1 - t) * math.sin(a), 0.2 + t + (H - 0.4 - t) * (1 - math.cos(a))))
    prof += inner[1:] + [(0.0, 0.2 + t)]
    angles = _angles_with(64, rests, 8.0, 13)
    fns = [_notches(rests, 0.55, 0.75, H, soft=0.4)]
    if hammered:
        def hammer(Rr, Y, PHI):
            dimple = np.cos(18 * PHI + 2.0 * np.sin(Y * 3)) * np.cos(Y * 7.0)
            return Rr + 0.05 * dimple * np.clip(Rr / R, 0, 1) * (Y > 0.3), Y
        fns.insert(0, hammer)
    parts = revolve(material, prof, angles=angles, smooth=50.0, point_fn=_chain(*fns))
    rng = np.random.default_rng(seed)
    floor = 0.2 + t
    if butts:
        parts += scatter_butts(rng, butts, floor + 0.05, 2.4)
    parts += ash_smudges(rng, 5, floor + 0.02, 2.8)
    return parts


def ashtray_brass_bowl():
    """Spun brass bowl ashtray, 14 cm, rolled rim with three rests, three
    butts and ash in it."""
    return metal_bowl_ashtray('brass', butts=3, seed=3)


def ashtray_copper_hammered():
    """Hammered copper bowl ashtray, 16 cm, four rests, a little ash."""
    return metal_bowl_ashtray('copper', radius=8.0, depth=2.8, rests=(45.0, 135.0, 225.0, 315.0), hammered=True,
                              butts=1, seed=4)


def ashtray_melamine():
    """Glossy orange melamine ashtray, 13 cm: thick walls rounding over to a
    fat lip with three rests, a cone down to a small flat floor, one
    crushed butt."""
    rests = [30.0, 150.0, 270.0]
    H = 3.4
    prof = [(0.0, 0.0), (5.0, 0.0), (5.6, 0.25), (6.2, 1.2), (6.5, 2.4), (6.55, 3.0), (6.35, 3.35), (5.9, H),
            (5.3, 3.25), (4.9, 2.9), (3.6, 1.5), (2.4, 0.95), (2.0, 0.9), (0.0, 0.9)]
    parts = revolve('melamine_orange', prof, angles=_angles_with(56, rests, 8.0, 13), smooth=40.0,
                    point_fn=_notches(rests, 0.55, 0.9, H, soft=0.35))
    rng = np.random.default_rng(5)
    parts += scatter_butts(rng, 1, 0.9, 1.0)
    parts += ash_smudges(rng, 4, 0.9, 1.8)
    return parts


def ashtray_ceramic_square():
    """Square stoneware ashtray, 13 cm, dark brown glaze outside and an
    oatmeal glaze inside, a rest in the middle of each side; full of butts
    and ash."""
    rests = [0.0, 90.0, 180.0, 270.0]
    H = 3.6
    b = 6.5
    prof = [(0.0, 0.2), (5.2, 0.2), (5.5, 0.0), (5.9, 0.0), (6.2, 0.3), (6.45, 1.5), (b, 3.2), (6.4, 3.5),
            (6.15, H), (5.6, H - 0.1), (5.25, 3.3), (4.9, 2.2), (4.6, 1.25), (4.2, 1.0), (0.0, 1.0)]
    kinds = ['foot', 'foot', 'foot', 'out', 'out', 'out', 'out', 'out', 'in', 'in', 'in', 'in', 'in', 'in']
    prof = [(r / b, y) for r, y in prof]

    def mat_fn(i):
        return {'foot': 'clay_unglazed', 'out': 'glaze_brown', 'in': 'glaze_oatmeal'}[kinds[i]]
    angles = _angles_with(64, rests + [45.0, 135.0, 225.0, 315.0], 8.0, 13)
    parts = revolve('glaze_brown', prof, angles=angles, smooth=40.0, mat_fn=mat_fn,
                    point_fn=_chain(_squarish(b, b, 7.0), _notches(rests, 0.55, 0.85, H, soft=0.35)))
    rng = np.random.default_rng(6)
    parts += scatter_butts(rng, 5, 1.0, 3.0)
    parts += ash_smudges(rng, 9, 1.0, 3.6, size=(0.5, 1.6))
    # A little heap of ash.
    parts.append(place(sphere('ash_grey', (0, 0, 0), 1.0, 5, 12), np.diag([1.3, 0.35, 1.0]),
                       offset=(-1.6, 1.0, 1.7)))
    return parts


def ashtray_spinner():
    """Push-down spinning desk ashtray, closed: an orange enamel drum 13 cm
    across, a chrome lid sloping in to a chrome spinner plate with four
    curved slots, and the black plunger knob on its stem; two rests in the
    lid's rim."""
    rests = [0.0, 180.0]
    body = [(0.0, 0.0), (5.9, 0.0), (6.3, 0.15), (6.5, 0.6), (6.5, 5.0), (6.4, 5.2), (6.2, 5.2)]
    parts = revolve('enamel_orange', body, segments=64, smooth=40.0)
    parts += revolve('chrome', [(6.1, 4.6), (6.25, 5.1), (6.6, 5.4), (6.7, 5.9), (6.55, 6.15), (6.2, 6.1),
                                (5.0, 5.75), (3.4, 5.2), (3.2, 5.05), (3.1, 4.9)],
                     angles=_angles_with(64, rests, 8.0, 13), smooth=40.0,
                     point_fn=_notches(rests, 0.55, 0.6, 6.15, soft=0.3))
    # The spinner plate, slotted.
    parts += revolve('chrome', [(3.12, 4.9), (3.1, 5.0), (0.0, 5.05)], segments=48)
    for k in range(4):
        a0 = 90.0 * k + 10.0
        path = np.array([(r * math.sin(math.radians(a0 + 50 * f)), 5.06, r * math.cos(math.radians(a0 + 50 * f)))
                         for f, r in zip(np.linspace(0, 1, 8), np.linspace(1.3, 2.7, 8))])
        loops = [np.array([(0.32, -0.01), (0.32, 0.01), (-0.32, 0.01), (-0.32, -0.01)])] * 8
        parts += strip('recess_dark', path, (0.0, 1.0, 0.0), [lp[[0, 1, 2, 3]] for lp in loops], caps=True)
    parts += [cylinder('chrome', (0.0, 5.0, 0.0), 2.4, 0.3, 14),
              lathe_knob('plastic_black', 7.3)]
    return parts


def lathe_knob(material, y0, r=1.15):
    """A round black plunger knob sitting at *y0*."""
    prof = [(0.0, y0), (0.55, y0), (r, y0 + 0.4), (r * 1.02, y0 + 0.95), (r * 0.8, y0 + 1.5), (0.0, y0 + 1.7)]
    return revolve(material, prof, segments=28, smooth=70.0)


def ashtray_beanbag():
    """Beanbag ashtray: a squashed round orange fabric bag 19 cm across with
    a brown piped seam round its middle, slumped and wrinkled, holding a
    shallow aluminium dish with three rests, two butts in it."""
    R, H = 9.0, 5.2
    prof = [(0.0, 0.0)]
    for a in np.radians(np.linspace(-90, 50, 12))[1:]:
        prof.append((R * 0.92 * (math.cos(a) ** 0.7), H * 0.5 + H * 0.5 * math.sin(a) * (0.95 if a > 0 else 1.0)))
    prof += [(7.2, H * 0.97), (6.4, H)]
    prof += [(6.0, H - 0.5), (4.5, H - 1.0), (0.0, H - 1.2)]

    def wrinkle(Rr, Y, PHI):
        n = 0.035 * _noise1(PHI * 3.0, 7) + 0.025 * np.sin(PHI * 9.0 + Y * 1.3)
        sag = 1.0 + 0.04 * np.cos(PHI * 2.0 + 0.5)
        return Rr * (1.0 + n) * sag, Y * (1.0 - 0.04 * np.cos(PHI * 3.0)) * (Y > 0.01) + Y * (Y <= 0.01)
    parts = revolve('fabric_bean_orange', prof, segments=64, smooth=70.0, point_fn=wrinkle)
    piping = np.array([(R * 0.92 * (1.0 + 0.035 * _noise1(np.array([a * 3.0]), 7)[0] + 0.025 * math.sin(a * 9.0 +
                        H * 0.5 * 1.3)) * (1.0 + 0.04 * math.cos(a * 2.0 + 0.5)) * math.sin(a),
                        H * 0.5 * (1.0 - 0.04 * math.cos(a * 3.0)),
                        R * 0.92 * (1.0 + 0.035 * _noise1(np.array([a * 3.0]), 7)[0] + 0.025 * math.sin(a * 9.0 +
                        H * 0.5 * 1.3)) * (1.0 + 0.04 * math.cos(a * 2.0 + 0.5)) * math.cos(a))
                       for a in np.linspace(0, 2 * math.pi, 73)])
    parts += sweep_ring('fabric_corduroy', piping, 0.22)
    # The dish sitting in the bag's top.
    rests = [60.0, 180.0, 300.0]
    top = H + 1.3
    dish = [(0.0, H - 0.3), (4.8, H - 0.3), (6.0, H + 0.4), (6.7, top - 0.15), (6.8, top), (6.6, top + 0.02),
            (5.8, H + 0.55), (4.6, H - 0.15), (0.0, H - 0.15)]
    parts += revolve('aluminium_satin', dish, angles=_angles_with(56, rests, 8.0, 13), smooth=40.0,
                     point_fn=_notches(rests, 0.5, 0.6, top, soft=0.3))
    rng = np.random.default_rng(8)
    parts += scatter_butts(rng, 2, H - 0.15, 2.6)
    parts += ash_smudges(rng, 5, H - 0.15, 3.2)
    return parts


def sweep_ring(material, path, radius, segments=8):
    """A round tube along the closed *path* (its last point repeating its first)."""
    path = np.asarray(path, float)[:-1]
    loops = [np.array(circle(radius, segments))] * len(path)
    return strip(material, path, (0.0, 1.0, 0.0), loops, closed_path=True)


def _pedestal_base(column_r, column_mat, column_top, base_mat='steel_black_enamel'):
    """A floor stand's weighted round base, 30 cm across, and its column."""
    prof = [(0.0, 0.0), (14.4, 0.0), (15.0, 0.3), (15.0, 0.9), (14.4, 1.4), (11.0, 2.9), (6.0, 3.9), (3.2, 4.3),
            (2.4, 4.5), (0.0, 4.5)]
    parts = revolve(base_mat, prof, segments=64, smooth=40.0)
    parts.append(cylinder(column_mat, (0.0, 4.2, 0.0), column_top - 4.2, column_r, 28))
    parts += revolve('chrome', [(column_r + 0.6, 4.4), (column_r + 0.6, 5.4), (column_r + 0.2, 5.9),
                                (column_r - 0.01, 5.9)], segments=32, smooth=50.0)
    return parts


def ashtray_pedestal():
    """Floor-standing chrome pedestal ashtray for a lobby or corridor, 62 cm
    tall: a heavy black enamel base, a chrome column and a chrome bowl
    28 cm across with a lift-out black dish and four rests; a few butts."""
    rests = [45.0, 135.0, 225.0, 315.0]
    parts = _pedestal_base(1.4, 'chrome', 53.0)
    y0 = 52.0
    bowl = [(0.0, y0), (3.0, y0), (6.0, y0 + 1.6), (11.0, y0 + 5.5), (13.6, y0 + 8.0), (14.0, y0 + 9.0),
            (13.9, y0 + 9.5), (13.5, y0 + 9.6), (13.3, y0 + 9.3), (12.9, y0 + 8.4), (11.4, y0 + 7.0)]
    parts += revolve('chrome', bowl, angles=_angles_with(64, rests, 6.0, 13), smooth=40.0,
                     point_fn=_notches(rests, 0.6, 1.0, y0 + 9.6, soft=0.4))
    dish = [(11.5, y0 + 7.0), (11.0, y0 + 6.6), (7.0, y0 + 4.2), (5.5, y0 + 4.0), (0.0, y0 + 4.0)]
    parts += revolve('steel_black_enamel', dish, segments=48, smooth=40.0)
    rng = np.random.default_rng(9)
    parts += scatter_butts(rng, 4, y0 + 4.0, 4.5)
    parts += ash_smudges(rng, 6, y0 + 4.0, 5.0)
    return parts


def ashtray_sand_urn():
    """Lobby sand urn on a stand, 61 cm tall: a black base, a brown enamel
    column and a drum 26 cm across with a chrome rim, its top filled with
    raked sand and butts stuck in it."""
    parts = _pedestal_base(3.2, 'enamel_orange', 47.0, base_mat='plastic_brown')
    y0, y1 = 46.0, 60.0
    drum = [(0.0, y0), (12.4, y0), (13.0, y0 + 0.6), (13.0, y1 - 0.8)]
    parts += revolve('plastic_brown', drum, segments=64, smooth=40.0)
    parts += revolve('chrome', [(13.0, y1 - 1.0), (13.3, y1 - 0.8), (13.3, y1 + 0.3), (13.05, y1 + 0.55),
                                (12.4, y1 + 0.5), (12.2, y1 + 0.2), (12.2, y1 - 0.6)], segments=64, smooth=40.0)
    sand_y = y1 - 0.5

    def raked(Rr, Y, PHI):
        x, z = Rr * np.sin(PHI), Rr * np.cos(PHI)
        bumps = 0.12 * np.sin(x * 1.1 + 0.4) * np.sin(z * 0.9) + 0.05 * np.sin(z * 4.0 + np.sin(x))
        return Rr, Y + bumps * np.clip((12.2 - Rr) / 1.5, 0, 1) - 0.25 * np.clip((Rr - 11.0) / 1.2, 0, 1) ** 2
    prof = [(12.25, sand_y - 0.3)] + [(r, sand_y) for r in np.linspace(12.2, 0.0, 14)]
    parts += revolve('sand', prof, segments=64, smooth=80.0, point_fn=raked)
    rng = np.random.default_rng(10)
    for k in range(6):
        p = _dir(rng.uniform(0, 360)) * rng.uniform(2.0, 9.5)
        length = rng.uniform(3.2, 4.6)
        cig = cigarette(length, crushed=0.0 if k % 2 else 0.4, seed=k)
        # Filter end up, the burnt end pushed into the sand.
        parts += lay(cig, p + (0.0, sand_y + length * 0.55, 0.0), rng.uniform(0, 360), tilt=-rng.uniform(50, 80))
    parts += ash_smudges(rng, 5, sand_y + 0.08, 9.0, size=(0.4, 1.0))
    return parts


def cigarette_pack():
    """An opened flip-top packet of cigarettes, 5.5 x 2.2 x 8.8 cm, standing
    on its base, printed face to +Z (no name or mark): the lid flipped back
    on its hinge, the card collar and torn foil inside, twenty filters in
    three staggered rows and one pulled up."""
    w, d, h = 5.5, 2.2, 8.8
    cut = h - 1.9
    parts = [box('pack_card', (-w / 2, 0.0, -d / 2), (w / 2, cut, d / 2), 0.08, rounds=2),
             textured_quad('pack_print', (-w / 2 + 0.06, 0.06, d / 2 + 0.004), (w - 0.12, 0, 0), (0, cut - 0.12, 0),
                           uv=((0.0, 0.0), (1.0, 0.78))),
             textured_quad('pack_print', (w / 2 - 0.06, 0.06, -d / 2 - 0.004), (-(w - 0.12), 0, 0),
                           (0, cut - 0.12, 0), uv=((0.0, 0.0), (1.0, 0.78)))]
    # The card collar standing up past the cut, the foil torn back over it.
    parts.append(box('pack_card', (-w / 2 + 0.1, cut - 1.0, d / 2 - 0.2), (w / 2 - 0.1, cut + 0.55, d / 2 - 0.08),
                     0.03, rounds=1))
    parts.append(box('foil_silver', (-w / 2 + 0.15, cut - 0.6, -d / 2 + 0.06), (w / 2 - 0.15, cut + 0.75,
                                                                                -d / 2 + 0.14), 0.03, rounds=1))
    parts.append(place(box('foil_silver', (-w / 2 + 0.3, 0.0, -0.04), (w / 2 - 0.3, 1.1, 0.04), 0.02, rounds=1),
                       rot('x', -35.0), offset=(0.0, cut + 0.7, -d / 2 + 0.1)))
    # Filters: three staggered rows, 7-6-7, one pulled half out.
    down = rot('z', -90.0)                           # the filter end up
    for row, z in enumerate((-0.68, 0.0, 0.68)):
        n = 6 if row == 1 else 7
        for k in range(n):
            x = (k - (n - 1) / 2.0) * 0.77
            out = 2.2 if (row == 1 and k == 2) else 0.0
            length = 8.0 if out else 2.6
            parts += place(cigarette(length, end='burnt'), down, offset=(x, cut + 0.45 + out, z))
    # The lid, flipped back on its hinge at the back of the cut.
    lid = [box('pack_card', (-w / 2, cut, -d / 2), (w / 2, h, d / 2), 0.08, rounds=2),
           textured_quad('pack_print', (-w / 2 + 0.06, cut + 0.02, d / 2 + 0.004), (w - 0.12, 0, 0),
                         (0, 1.82, 0), uv=((0.0, 0.78), (1.0, 1.0)))]
    parts += place(lid, rot('x', -112.0), pivot=(0.0, cut, -d / 2))
    return parts


def matchbox():
    """A box of matches, 5.3 x 3.6 x 1.6 cm, its printed label up (a
    sunburst, no words), the tray pushed out towards +X with the red heads
    showing, brown striker sides, and a spent match beside it."""
    w, d, h = 5.3, 3.6, 1.6
    t = 0.08
    sleeve = [box('matchbox_card', (-w / 2, 0.0, -d / 2), (w / 2, h, -d / 2 + t), 0.03, rounds=1),
              box('matchbox_card', (-w / 2, 0.0, d / 2 - t), (w / 2, h, d / 2), 0.03, rounds=1),
              box('matchbox_card', (-w / 2, 0.0, -d / 2), (w / 2, t, d / 2), 0.03, rounds=1),
              box('matchbox_card', (-w / 2, h - t, -d / 2), (w / 2, h, d / 2), 0.03, rounds=1)]
    parts = sleeve
    parts.append(textured_quad('matchbox_label', (-w / 2 + 0.05, h + 0.004, d / 2 - 0.05), (w - 0.1, 0, 0),
                               (0, 0, -(d - 0.1))))
    for z in (-d / 2 - 0.004, d / 2 + 0.004):
        sgn = -1 if z < 0 else 1
        parts.append(box('striker', (-w / 2 + 0.15, 0.2, z - 0.01 if sgn > 0 else z - 0.0),
                         (w / 2 - 0.15, h - 0.2, z + 0.01), 0.005, rounds=1))
    # The tray, pushed out 2.4 cm.
    ox = 2.4
    tray = [box('matchbox_card', (-w / 2 + ox, t, -d / 2 + t + 0.02), (w / 2 + ox, t + 0.06, d / 2 - t - 0.02), 0.02,
                rounds=1)]
    for z in (-d / 2 + t + 0.02, d / 2 - t - 0.08):
        tray.append(box('matchbox_card', (-w / 2 + ox, t, z), (w / 2 + ox, h - t - 0.05, z + 0.06), 0.02, rounds=1))
    tray.append(box('matchbox_card', (w / 2 + ox - 0.06, t, -d / 2 + t), (w / 2 + ox, h - t - 0.05, d / 2 - t),
                    0.02, rounds=1))
    parts += tray
    for k in range(14):
        row, col = divmod(k, 7)
        z = -d / 2 + 0.45 + col * 0.42
        y = t + 0.2 + row * 0.24
        flip = (k % 3 == 0)
        x0 = -w / 2 + ox + 0.15
        parts.append(box('match_wood', (x0, y - 0.09, z - 0.09), (x0 + 4.7, y + 0.09, z + 0.09), 0.02, rounds=1))
        hx = x0 + 4.7 if not flip else x0
        if hx > w / 2 - 0.2:
            parts.append(place(sphere('match_head', (0, 0, 0), 1.0, 4, 8), np.diag([0.3, 0.15, 0.15]),
                               offset=(hx, y, z)))
    # A spent match beside the box.
    spent = [box('match_wood', (0.0, 0.0, -0.09), (3.2, 0.18, 0.09), 0.02, rounds=1),
             box('char_black', (3.2, 0.0, -0.1), (4.4, 0.18, 0.1), 0.03, rounds=1),
             place(sphere('char_black', (0, 0, 0), 1.0, 4, 8), np.diag([0.28, 0.13, 0.14]), offset=(4.5, 0.09, 0.0))]
    parts += place(spent, rot('y', -25.0), offset=(-3.0, 0.0, 3.2))
    return parts


# --- photocopiers and paper -------------------------------------------------

def _frame(origin, ex, ey):
    """A placement for parts modelled in a local frame: local x along *ex*,
    y along *ey*, z along their cross product (out of the face)."""
    ex, ey = _unit(np.asarray(ex, float)), _unit(np.asarray(ey, float))
    ez = np.cross(ex, ey)
    return np.stack([ex, ey, ez], axis=1), np.asarray(origin, float)


def vent_slats(material, x0, x1, y0, count, pitch, z, height=0.6, depth=0.3, axis='z'):
    """Louvred vent slots on a flat face: *count* dark slots *pitch* apart
    from *y0* up, between x0 and x1, the face at *z* (on a +Z face, or a
    +/-X face when *axis* is 'x', where x0/x1 run along Z and *z* is the
    face's x)."""
    parts = []
    for k in range(count):
        y = y0 + k * pitch
        if axis == 'z':
            parts.append(box(material, (x0, y, z - depth), (x1, y + height, z + 0.04), 0.1, rounds=1))
        else:
            s = 1.0 if z > 0 else -1.0
            lo, hi = sorted((z - s * depth, z + s * 0.04))
            parts.append(box(material, (lo, y, x0), (hi, y + height, x1), 0.1, rounds=1))
    return parts


def paper_stack(x0, x1, z0, z1, y0, count, top='paper_white', rng=None, skew=0.6, thick=0.012, mat='paper_white'):
    """A neat-ish pile of loose sheets: one block for the pile and a few
    thin top sheets a little askew, the top one textured with *top*."""
    rng = rng or np.random.default_rng(0)
    h = count * thick
    parts = [box(mat, (x0, y0, z0), (x1, y0 + h, z1), 0.03, rounds=1)]
    cx, cz = (x0 + x1) / 2.0, (z0 + z1) / 2.0
    y = y0 + h
    for k in range(3):
        a = math.radians(rng.uniform(-skew, skew) * 3)
        dx, dz = rng.uniform(-skew, skew), rng.uniform(-skew, skew)
        y += 0.02
        hw, hd = (x1 - x0) / 2.0, (z1 - z0) / 2.0
        ex = np.array([math.cos(a), 0.0, -math.sin(a)])
        ez = np.array([math.sin(a), 0.0, math.cos(a)])
        origin = np.array([cx + dx, y, cz + dz]) - ex * hw + ez * hd
        material = top if k == 2 else mat
        q = textured_quad(material, origin, ex * 2 * hw, -ez * 2 * hd, steps=(1, 1))
        parts.append(q)
    return parts


def _copier_panel(base, width, depth, slope, lamps):
    """The control panel: a sloping dark brown face (local frame) with a big
    green print button, chunky cream and orange keys, a copies dial with
    its tick ring and pointer, a counter window and indicator lamps."""
    local = [box('panel_brown', (0.0, 0.0, -0.4), (width, depth, 0.0), 0.15, rounds=2)]
    # Big print button and a red stop button.
    local += [box('button_green', (width - 7.5, 2.0, -0.1), (width - 1.5, 6.0, 1.0), 0.45, rounds=3),
              box('button_red', (width - 7.5, 7.5, -0.1), (width - 4.6, 9.6, 0.8), 0.4, rounds=3)]
    # A row of chunky keys.
    for k in range(4):
        mat = 'plastic_orange' if k == 3 else 'plastic_cream'
        local.append(box(mat, (1.5 + k * 3.0, 2.2, -0.1), (3.9 + k * 3.0, 4.6, 0.9), 0.35, rounds=3))
    # The copies dial: a cream disc with ticks, a black fluted knob, a pointer.
    dc = np.array([5.6, 9.8, 0.0])
    local.append(place(cylinder('plastic_cream', (0, 0, 0), 0.2, 3.4, 40, axis=2), offset=dc))
    for k in range(20):
        a = math.radians(-135.0 + 270.0 * k / 19.0)
        tick = box('key_dark', (-0.08, 2.6, 0.18), (0.08, 3.2 if k % 5 else 3.3, 0.26), 0.02, rounds=1)
        local.append(place(tick, rot('z', -math.degrees(a)), offset=dc))
    knob = revolve('plastic_black', [(0.0, 0.0), (2.1, 0.0), (2.15, 0.2), (1.95, 1.3), (1.7, 1.5), (0.0, 1.55)],
                   segments=24, smooth=40.0, point_fn=lambda R, Y, P: (R * (1.0 + 0.04 * np.cos(12 * P)
                                                                                 * (R > 1.0)), Y))
    local += place(knob, rot('x', 90.0), offset=dc + (0.0, 0.0, 0.2))
    local.append(place(box('plastic_cream', (-0.15, 0.0, 0.0), (0.15, 1.6, 0.12), 0.04, rounds=1),
                       rot('z', -40.0), offset=dc + (0.0, 0.0, 1.75)))
    # Counter window.
    local += [box('key_dark', (10.0, 8.6, -0.1), (16.0, 11.0, 0.15), 0.2, rounds=2),
              box('platen_glass', (10.4, 9.0, 0.1), (15.6, 10.6, 0.2), 0.1, rounds=1)]
    for k in range(4):
        local.append(box('cover_pad', (10.9 + k * 1.2, 9.3, 0.18), (11.6 + k * 1.2, 10.3, 0.22), 0.03, rounds=1))
    # Indicator lamps.
    for k, mat in enumerate(lamps):
        local.append(place(sphere(mat, (0, 0, 0), 0.45, 5, 12), np.diag([1.0, 1.0, 0.6]),
                           offset=(width - 1.6 - k * 1.5, depth - 1.6, 0.05)))
    m, o = _frame(base, (1.0, 0.0, 0.0), (0.0, math.sin(math.radians(slope)), -math.cos(math.radians(slope))))
    return place(local, m, offset=o)


def _taped_note(origin, ex, ey, w=12.0, h=15.0):
    """The OUT OF ORDER note taped to a face: the page, a little askew, and
    two strips of clear tape over its top corners."""
    ex, ey = _unit(np.asarray(ex, float)), _unit(np.asarray(ey, float))
    n = np.cross(ex, ey)
    o = np.asarray(origin, float) + n * 0.03
    parts = [textured_quad('note_out_of_order', o, ex * w, ey * h)]
    for sx in (0.0, 1.0):
        c = o + ex * w * sx + ey * h + n * 0.02
        a = math.radians(-35.0 if sx else 35.0)
        tx = ex * math.cos(a) + ey * math.sin(a)
        ty = -ex * math.sin(a) + ey * math.cos(a)
        parts.append(textured_quad('tape_clear', c - tx * 2.5 - ty * 0.9, tx * 5.0, ty * 1.8))
    return parts


def console_copier(cover_angle=0.0, out_of_order=False):
    """A floor-standing console copier, 110 x 68 cm and 100 cm high, front to
    +Z: beige enamel over a dark brown plinth, a brown band round the
    waist, twin cabinet doors, vents, the platen under a hinged document
    cover (lifted *cover_angle* degrees), the control panel at the right,
    a paper cassette out of the left side and an output bin with copies
    on the right."""
    W, D = 55.0, 34.0                      # half width and half depth
    top = 98.0
    parts = [box('enamel_brown_dark', (-W + 3.0, 0.0, -D + 3.0), (W - 3.0, 9.0, D - 3.0), 0.8, rounds=2),
             box('enamel_beige', (-W, 8.0, -D), (W, 70.0, D), 1.6, rounds=3),
             box('enamel_brown', (-W - 0.2, 69.0, -D - 0.2), (W + 0.2, 75.0, D + 0.2), 1.0, rounds=3),
             box('enamel_beige', (-W, 74.0, -D), (W, top, D), 1.8, rounds=3)]
    # Cabinet doors on the front, with shadow gaps and recessed pulls.
    for x0, x1 in ((-W + 2.0, -0.4), (0.4, W - 2.0)):
        parts.append(box('enamel_beige', (x0, 11.0, D - 0.4), (x1, 66.0, D + 0.5), 0.5, rounds=2))
        px = x1 - 4.0 if x0 < 0 else x0 + 1.5
        parts += [box('recess_dark', (px, 56.0, D + 0.1), (px + 2.5, 63.0, D + 0.55), 0.5, rounds=2),
                  box('aluminium_satin', (px + 0.3, 56.3, D + 0.3), (px + 2.2, 57.0, D + 0.6), 0.2, rounds=1)]
    parts.append(box('recess_dark', (-0.4, 11.0, D - 0.3), (0.4, 66.0, D + 0.2), 0.1, rounds=1))
    # Vents: louvres low on the front's kick strip and on both ends.
    parts += vent_slats('recess_dark', -W + 6.0, W - 6.0, 2.6, 4, 1.4, D - 2.95, height=0.55)
    for sx in (-1.0, 1.0):
        parts += vent_slats('recess_dark', -D + 8.0, D - 8.0, 78.0, 6, 1.6, sx * W, height=0.6, axis='x')
        parts += vent_slats('recess_dark', -D + 6.0, -D + 22.0, 16.0, 12, 1.6, sx * W, height=0.6, axis='x')
    # The top deck: platen glass in an aluminium frame.
    gx0, gx1, gz0, gz1 = -W + 6.0, 18.0, -D + 6.0, D - 9.0
    parts += [box('aluminium_satin', (gx0 - 1.2, top - 0.2, gz0 - 1.2), (gx1 + 1.2, top + 0.3, gz1 + 1.2), 0.3,
                  rounds=2),
              box('platen_glass', (gx0, top - 0.1, gz0), (gx1, top + 0.35, gz1), 0.05, rounds=1),
              box('key_dark', (gx0 - 1.0, top + 0.3, gz0 - 1.0), (gx1 + 1.0, top + 0.5, gz0), 0.1, rounds=1)]
    # The document cover, hinged at the back.
    hinge = np.array([0.0, top + 0.5, -D + 2.5])
    cover = [box('plastic_beige_dark', (gx0 - 3.0, top + 0.5, -D + 2.5), (gx1 + 3.0, top + 3.0, D - 5.0), 1.0,
                 rounds=3),
             box('cover_pad', (gx0 - 0.5, top + 0.45, gz0 - 0.5), (gx1 + 0.5, top + 0.6, gz1 + 0.5), 0.1, rounds=1),
             box('enamel_brown', (gx0 + 10.0, top + 2.4, D - 6.2), (gx1 - 10.0, top + 3.6, D - 4.4), 0.5, rounds=2)]
    if cover_angle:
        cover = place(cover, rot('x', -cover_angle), pivot=hinge)
    parts += cover
    for x in (gx0 + 8.0, gx1 - 8.0):
        parts.append(box('chrome', (x - 2.0, top - 0.2, -D + 0.8), (x + 2.0, top + 2.8, -D + 4.0), 0.4, rounds=2))
    # Control panel at the right, sloping up to the back.
    parts.append(box('enamel_beige', (gx1 + 5.0, top - 1.0, -D + 6.0), (W - 2.0, top + 3.5, D - 4.0), 1.2, rounds=3))
    lamps = ['lamp_green', 'lamp_amber', 'lamp_red' if out_of_order else 'lamp_off']
    parts += _copier_panel((gx1 + 6.0, top + 3.2, D - 5.0), W - 2.0 - (gx1 + 7.0), 22.0, 12.0, lamps)
    # Paper cassette out of the left side, loaded with blank paper.
    cy = 60.0
    cas = [box('plastic_beige_dark', (-W - 26.0, cy, -15.0), (-W + 1.0, cy + 1.0, 15.0), 0.4, rounds=2),
           box('plastic_beige_dark', (-W - 26.0, cy, -15.0), (-W - 24.5, cy + 4.0, 15.0), 0.4, rounds=2),
           box('plastic_beige_dark', (-W - 26.0, cy, -15.0), (-W + 1.0, cy + 3.0, -14.0), 0.3, rounds=2),
           box('plastic_beige_dark', (-W - 26.0, cy, 14.0), (-W + 1.0, cy + 3.0, 15.0), 0.3, rounds=2)]
    cas += paper_stack(-W - 23.5, -W + 0.5, -13.9, 13.9, cy + 1.0, 180)
    parts += place(cas, rot('z', -6.0), pivot=(-W, cy, 0.0))
    # Output bin on the right, angled, with a stack of copies in it.
    oy = 66.0
    out = [box('plastic_beige_dark', (W - 1.0, oy, -16.0), (W + 30.0, oy + 0.8, 16.0), 0.4, rounds=2),
           box('plastic_beige_dark', (W + 28.5, oy, -16.0), (W + 30.0, oy + 5.0, 16.0), 0.4, rounds=2)]
    for z in (-16.0, 15.0):
        out.append(box('plastic_beige_dark', (W - 1.0, oy, z), (W + 30.0, oy + 3.5, z + 1.0), 0.3, rounds=2))
    rng = np.random.default_rng(14)
    out += paper_stack(W + 2.0, W + 27.6, -14.0, 13.9, oy + 0.8, 60, top='paper_form', rng=rng, skew=1.0)
    parts += place(out, rot('z', 8.0), pivot=(W, oy, 0.0))
    if out_of_order:
        parts += _taped_note((-W + 12.0, 40.0, D + 0.55), (1.0, 0.0, 0.1), (0.05, 1.0, 0.0))
        parts += _taped_note((gx0 + 18.0, top + 3.05, D - 9.0), (1.0, 0.0, 0.0), (0.0, 0.0, -1.0), 10.0, 12.5)
    return parts


def copier_console():
    """Console copier, beige and brown, document cover closed."""
    return console_copier()


def copier_console_open():
    """Console copier with its document cover lifted, the platen glass bare."""
    return console_copier(cover_angle=72.0)


def copier_console_out_of_order():
    """Console copier with an OUT OF ORDER note taped to its door and
    another on its cover, the red fault lamp lit."""
    return console_copier(out_of_order=True)


def copier_desktop():
    """A desktop copier, 64 x 46 x 27 cm, on a grey steel stand with a shelf
    of paper reams: beige body, brown document cover, controls at the
    front right, a paper cassette out of the left side and an output tray
    on the right. Front to +Z."""
    sw, sd, sh = 36.0, 28.0, 66.0
    parts = [box('enamel_grey', (-sw, sh - 3.0, -sd), (sw, sh, sd), 0.6, rounds=2),
             box('enamel_grey', (-sw, 8.0, -sd), (sw, 10.5, sd), 0.5, rounds=2),
             box('enamel_grey', (-sw, 8.0, -sd), (sw, sh, -sd + 1.5), 0.4, rounds=2)]
    for sx in (-1.0, 1.0):
        parts.append(box('enamel_grey', (sx * sw - (1.5 if sx > 0 else 0.0), 3.0, -sd),
                         (sx * sw + (0.0 if sx > 0 else 1.5), sh, sd), 0.4, rounds=2))
        for sz in (-1.0, 1.0):
            parts.append(cylinder('rubber_black', (sx * (sw - 3.0), 0.0, sz * (sd - 3.0)), 3.0, 1.6, 16))
    parts += vent_slats('recess_dark', -sd + 6.0, sd - 6.0, 30.0, 8, 1.8, -sw, height=0.6, axis='x')
    # Reams on the shelf.
    for k, x in enumerate((-20.0, 4.0)):
        parts += place(ream(), rot('y', 90.0 + 3.0 * k), offset=(x + 7.0, 10.5, 2.0))
    # The copier.
    y0 = sh
    W, D, H = 32.0, 23.0, 26.0
    parts += [box('enamel_brown_dark', (-W + 2.0, y0, -D + 2.0), (W - 2.0, y0 + 1.5, D - 2.0), 0.4, rounds=2),
              box('plastic_beige', (-W, y0 + 1.0, -D), (W, y0 + H, D), 2.0, rounds=3),
              box('enamel_brown', (-W - 0.1, y0 + 9.0, -D - 0.1), (W + 0.1, y0 + 10.5, D + 0.1), 0.5, rounds=2)]
    parts += vent_slats('recess_dark', -D + 5.0, D - 5.0, y0 + 13.0, 5, 1.6, W, height=0.55, axis='x')
    top = y0 + H
    gx0, gx1, gz0, gz1 = -W + 3.0, 12.0, -D + 3.0, D - 6.0
    parts += [box('aluminium_satin', (gx0 - 0.8, top - 0.3, gz0 - 0.8), (gx1 + 0.8, top + 0.2, gz1 + 0.8), 0.2,
                  rounds=2),
              box('plastic_brown', (gx0 - 1.5, top + 0.2, gz0 - 1.5), (gx1 + 1.5, top + 2.2, gz1 + 1.5), 0.8,
                  rounds=3)]
    parts.append(box('plastic_beige', (gx1 + 3.0, top - 0.5, -D + 3.0), (W - 1.5, top + 1.5, D - 1.5), 0.8,
                     rounds=3))
    parts += _copier_panel((gx1 + 3.5, top + 1.4, D - 2.0), W - 2.0 - (gx1 + 3.5), 16.0, 8.0,
                           ['lamp_green', 'lamp_amber'])
    # Cassette out of the left, output tray to the right.
    cy = y0 + 4.0
    cas = [box('plastic_beige_dark', (-W - 18.0, cy, -12.0), (-W + 1.0, cy + 0.8, 12.0), 0.3, rounds=2),
           box('plastic_beige_dark', (-W - 18.0, cy, -12.0), (-W - 16.8, cy + 3.0, 12.0), 0.3, rounds=2)]
    cas += paper_stack(-W - 16.5, -W + 0.5, -10.8, 10.8, cy + 0.8, 120)
    parts += cas
    oy = y0 + 6.0
    out = [box('plastic_beige_dark', (W - 1.0, oy, -12.0), (W + 22.0, oy + 0.7, 12.0), 0.3, rounds=2),
           box('plastic_beige_dark', (W + 20.8, oy, -12.0), (W + 22.0, oy + 3.5, 12.0), 0.3, rounds=2)]
    out += paper_stack(W + 1.5, W + 20.5, -10.8, 10.8, oy + 0.7, 25, top='paper_ledger',
                       rng=np.random.default_rng(15), skew=0.8)
    parts += place(out, rot('z', 10.0), pivot=(W, oy, 0.0))
    return parts


def ream(wrapped=True):
    """A ream of letter paper, 21.6 x 27.9 x 5 cm, in its wrapper: the
    printed top (500 SHEETS), a band round its sides. Long side along X."""
    w, d, h = 27.9, 21.6, 5.0
    parts = [box('ream_side', (-w / 2, 0.0, -d / 2), (w / 2, h, d / 2), 0.35, rounds=2),
             textured_quad('ream_wrapper', (-w / 2 + 0.3, h + 0.004, d / 2 - 0.3), (w - 0.6, 0, 0),
                           (0, 0, -(d - 0.6)))]
    parts.append(box('ream_band', (-w / 2 - 0.03, 1.7, -d / 2 - 0.03), (w / 2 + 0.03, 3.3, d / 2 + 0.03), 0.3,
                     rounds=2))
    return parts


def paper_reams():
    """A stack of four reams of copier paper, a little askew, and a fifth
    opened on top: its wrapper torn back, the paper showing."""
    parts = []
    rng = np.random.default_rng(16)
    y = 0.0
    for k in range(4):
        parts += place(ream(), rot('y', rng.uniform(-4, 4)), offset=(rng.uniform(-0.8, 0.8), y,
                                                                    rng.uniform(-0.8, 0.8)))
        y += 5.0
    # The opened ream: paper block with sheet edges, the wrapper as a tray
    # round its lower half, and the torn-off flap lying back.
    w, d = 27.9, 21.6
    top = [box('paper_white', (-w / 2 + 0.2, 0.0, -d / 2 + 0.2), (w / 2 - 0.2, 4.7, d / 2 - 0.2), 0.1, rounds=1),
           box('ream_side', (-w / 2, 0.0, -d / 2), (w / 2, 2.2, d / 2), 0.3, rounds=2),
           box('ream_band', (-w / 2 - 0.03, 1.2, -d / 2 - 0.03), (w / 2 + 0.03, 2.1, d / 2 + 0.03), 0.2, rounds=1)]
    top += sheet('paper_white', 'paper_white', -w / 2 + 0.3, w / 2 - 0.3, -d / 2 + 0.3, d / 2 - 0.3, 4.72,
                 lift=('br', 0.5, 6.0), steps=(8, 6))
    flap = surface('ream_wrapper', _crumple(np.random.default_rng(17), w * 0.9, d * 0.6, 7, 5, 0.6))[0]
    flap.uv = np.stack(np.meshgrid(np.linspace(0, 1, 7), np.linspace(0.3, 1.0, 5), indexing='ij'),
                       -1).reshape(-1, 2)
    top += place([flap], rot('x', 8.0), offset=(0.0, 2.6, d / 2 + 0.5 * d * 0.6))
    parts += place(top, rot('y', 6.0), offset=(0.6, y, 0.3))
    return parts


def _crumple(rng, w, d, nu, nv, amount):
    """A grid (nu, nv, 3) of a sheet *w* by *d* lying around y 0, crumpled."""
    # z runs from +Z to -Z so the grid faces up and a texture reads from +Z.
    X, Z = np.meshgrid(np.linspace(-w / 2, w / 2, nu), np.linspace(d / 2, -d / 2, nv), indexing='ij')
    Y = amount * (rng.uniform(0.3, 1.0, X.shape) + 0.6 * np.sin(X * 0.5 + rng.uniform(0, 6))
                  * np.sin(Z * 0.6 + rng.uniform(0, 6)))
    Y -= Y.min()
    return np.stack([X + rng.normal(0, amount * 0.3, X.shape), Y, Z + rng.normal(0, amount * 0.3, Z.shape)], -1)


def ream_wrapper():
    """A torn-off ream wrapper dropped on the floor, opened out, creased and
    crumpled, printed side up."""
    rng = np.random.default_rng(18)
    P = _crumple(rng, 36.0, 27.0, 12, 9, 0.9)
    top = surface('ream_wrapper', P)[0]
    top.uv = np.stack(np.meshgrid(np.linspace(0, 1, 12), np.linspace(0, 1, 9), indexing='ij'), -1).reshape(-1, 2)
    back = surface('ream_side', P - (0.0, 0.03, 0.0), flip=True)[0]
    parts = [top, back]
    return place(parts, offset=(0.0, 0.03, 0.0))


def paper_ball(seed, r=3.2):
    """A crumpled ball of paper."""
    rng = np.random.default_rng(seed)
    ball = sphere('paper_white', (0, 0, 0), 1.0, 8, 12)
    k = rng.uniform(0, 6, 6)

    def crush(v):
        a = np.arctan2(v[:, 2], v[:, 0])
        b = np.arccos(np.clip(v[:, 1], -1, 1))
        f = 1.0 + 0.16 * np.sin(5 * a + k[0]) * np.sin(4 * b + k[1]) + 0.1 * np.sin(9 * a + 7 * b + k[2])
        return v * f[:, None] * r
    out = warp(ball, crush)
    lo = min(q.v[:, 1].min() for q in out)
    return place(out, offset=(0.0, -lo, 0.0))


def spoiled_copies():
    """Spoiled copies on the floor by a copier: four sheets, dark smudged
    copies among them, lying skewed and curling, and two screwed-up balls of
    paper. About 70 x 50 cm."""
    parts = []
    specs = [('copy_spoiled', -14.0, -6.0, 20.0, ('br', 1.6, 9.0)), ('paper_form', 6.0, 3.0, -35.0, None),
             ('copy_spoiled', 14.0, -12.0, 60.0, ('bl', 2.4, 10.0)), ('copy_spoiled', -4.0, 12.0, -8.0,
                                                                          ('br', 3.0, 9.0))]
    pw, ph = PAGE
    for k, (mat, x, z, ang, lift) in enumerate(specs):
        y = 0.08 + 0.16 * k
        s = sheet(mat, 'paper_white', -pw / 2, pw / 2, -ph / 2, ph / 2, y, lift, 0.0, wave=0.06, seed=k)
        parts += place(s, rot('y', ang), offset=(x, 0.0, z))
    parts += place(paper_ball(1), offset=(26.0, 0.0, 10.0))
    parts += place(paper_ball(2, 2.6), offset=(-28.0, 0.0, 14.0))
    return parts


MODELS = {
    # mugs and coffee
    'Mug_Stoneware_Drip.obj': (mug_stoneware, 'Speckled stoneware mug, brown drip glaze, black coffee; 9 cm, handle to +X.'),
    'Mug_Burnt_Orange.obj': (mug_burnt_orange, 'Glossy burnt-orange mug, cream inside, empty; 9.5 cm, handle to +X.'),
    'Mug_Mustard_Stained.obj': (mug_mustard, 'Mustard mug, drunk: dried coffee line and dregs; 9 cm, handle to +X.'),
    'Mug_Avocado_Milky.obj': (mug_avocado, 'Avocado-green mug of milky coffee; 9.6 cm, handle to +X.'),
    'Mug_Cream_Stripes.obj': (mug_cream_stripes, 'Cream mug with two brown bands, black coffee; 9.4 cm, handle to +X.'),
    'Mug_Flower_Band.obj': (mug_flower_band, 'White mug with an orange and brown daisy band, empty; handle to +X.'),
    'Mug_Diner_Tall.obj': (mug_diner, 'Tall tapered buff diner mug, half full; 11.2 cm, handle to +X.'),
    'Mug_Smoked_Glass.obj': (mug_smoked_glass, 'Smoked brown glass mug of black coffee; 9.6 cm, handle to +X.'),
    'Mug_Enamel_Camp.obj': (enamel_camp_mug, 'Blue speckled enamel camping mug, black rim, chipped, empty; handle +X.'),
    'Mug_On_Saucer.obj': (mug_on_saucer, 'Glossy brown mug of coffee on its saucer (16 cm); handle to +X.'),
    'Cup_And_Saucer.obj': (cup_and_saucer, 'Cream porcelain cup and saucer, brown rims, coffee and a teaspoon; handle +X.'),
    'Coffee_Ring_Stain.obj': (coffee_ring_stain, 'Translucent coffee ring stain decal, 8 cm, on y 0 (lift it a hair).'),
    'Coffee_Tray_Set.obj': (coffee_tray, 'Brown melamine tray 44x30 cm: orange vacuum jug, two mugs, a teaspoon.'),
    # clipboards
    'Clipboard_Hardboard.obj': (clipboard_hardboard, 'Hardboard clipboard 23x32 cm, chrome clip to -Z, forms, curled corner.'),
    'Clipboard_Carbon_Set.obj': (clipboard_carbon_set, 'Hardboard clipboard, black clip to -Z, white/pink/yellow carbon set.'),
    'Clipboard_Pencil.obj': (clipboard_pencil, 'Hardboard clipboard, chrome clip to -Z, check list, pencil under the clip.'),
    'Clipboard_Plastic_Orange.obj': (clipboard_orange, 'Orange plastic clipboard, brown clip to -Z, time record sheets.'),
    'Clipboard_Aluminium.obj': (clipboard_aluminium, 'Aluminium clipboard, chrome clip to -Z, a requisition and a biro.'),
    'Clipboard_Hanging.obj': (clipboard_hanging, 'Hardboard clipboard hung upright: back at z=0, clip at top, faces +Z.'),
    # ashtrays and smoking
    'Ashtray_Glass_Amber.obj': (ashtray_glass_amber, 'Amber cut-glass ashtray 15 cm, butts, ash, a lit cigarette in a rest.'),
    'Ashtray_Glass_Clear.obj': (ashtray_glass_clear, 'Clear cut-glass ashtray 15 cm, one butt and a smear of ash.'),
    'Ashtray_Brass_Bowl.obj': (ashtray_brass_bowl, 'Spun brass bowl ashtray 14 cm, three rests, butts and ash.'),
    'Ashtray_Copper_Hammered.obj': (ashtray_copper_hammered, 'Hammered copper bowl ashtray 16 cm, four rests, a butt.'),
    'Ashtray_Melamine_Orange.obj': (ashtray_melamine, 'Glossy orange melamine ashtray 13 cm, three rests, one crushed butt.'),
    'Ashtray_Ceramic_Square.obj': (ashtray_ceramic_square, 'Square brown stoneware ashtray 13 cm, four rests, full of butts.'),
    'Ashtray_Spinner.obj': (ashtray_spinner, 'Push-down spinning ashtray 13 cm, orange drum, chrome lid, closed.'),
    'Ashtray_Beanbag.obj': (ashtray_beanbag, 'Beanbag ashtray: orange fabric bag 18 cm, aluminium dish, two butts.'),
    'Ashtray_Pedestal_Chrome.obj': (ashtray_pedestal, 'Chrome floor-standing pedestal ashtray, 62 cm tall, 30 cm base.'),
    'Ashtray_Pedestal_Sand.obj': (ashtray_sand_urn, 'Lobby sand urn on a stand, 62 cm tall, butts stuck in the sand.'),
    'Cigarette_Pack.obj': (cigarette_pack, 'Plain opened flip-top cigarette packet standing, 8.8 cm, print to +Z.'),
    'Matchbox.obj': (matchbox, 'Box of matches 5.3x3.6 cm, tray pushed out to +X, a spent match beside it.'),
    # photocopiers and paper
    'Copier_Console.obj': (copier_console, 'Console photocopier 110x68x100 cm, beige and brown, cover closed, front +Z.'),
    'Copier_Console_Open.obj': (copier_console_open, 'Console photocopier, document cover lifted over the platen, front +Z.'),
    'Copier_Console_Out_Of_Order.obj': (copier_console_out_of_order,
                                        'Console photocopier with OUT OF ORDER notes, red lamp lit, front +Z.'),
    'Copier_Desktop_Stand.obj': (copier_desktop, 'Desktop photocopier on a grey steel stand with reams, 97 cm, front +Z.'),
    'Paper_Reams.obj': (paper_reams, 'Stack of four wrapped reams of letter paper and an opened one, 25 cm high.'),
    'Ream_Wrapper.obj': (ream_wrapper, 'Torn-open ream wrapper crumpled on the floor, 36x27 cm.'),
    'Spoiled_Copies.obj': (spoiled_copies, 'Spoiled photocopies and paper balls on the floor, about 60x55 cm.'),
}


# --- writing ----------------------------------------------------------------

def obj_text(name, comment, parts):
    """The OBJ of *parts* (modelled in centimetres), in Fio units."""
    text = m70.obj_text(name, comment, parts)
    return text.replace('# Made by tools/make_70s_models.py', '# Made by tools/make_70s_props.py', 1).replace(
        f'mtllib {m70.MTL}\n', f'mtllib {MTL}\n', 1)


def mtl_text():
    lines = ['# Late-1970s office desk props (tools/make_70s_props.py).']
    for name, spec in sorted(PROP_MATERIALS.items()):
        kd, ks, ns, pr, pm = spec[:5]
        extra = list(spec[5]) if len(spec) > 5 else ['d 1.0']
        lines += ['', f'newmtl {name}', 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % ks,
                  'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm %.3f' % pm] + extra + ['illum 2']
    return '\n'.join(lines) + '\n'


def files(names=None):
    """``{file name: bytes}``: the MTL, the textures and each model's OBJ."""
    out = {MTL: mtl_text().encode('utf-8')}
    out.update(texture_bytes())
    for name, (make, comment) in MODELS.items():
        if names is None or name in names:
            out[name] = obj_text(name, comment, make()).encode('utf-8')
    return out


def build(out_dir=None, names=None):
    made = files(names)
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
        for name, data in made.items():
            with open(os.path.join(out_dir, name), 'wb') as handle:
                handle.write(data)
            print(os.path.join(out_dir, name))
        return
    data = make_office_pack._read_pack(PACK)
    if names is None:                       # a full build: drop props since removed
        data = {k: v for k, v in data.items() if not k.startswith(PROPS_FOLDER)}
    data.update({PROPS_FOLDER + name: payload for name, payload in made.items()})
    make_office_pack.write(data, PACK)
    print('%s: %s' % (PACK, ', '.join(sorted(made))))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
