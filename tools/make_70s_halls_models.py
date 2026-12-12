#!/usr/bin/env python3
"""Make the 1970s office halls' own models and pictures into
``assets/models_1970s_halls.fiopak``.

The halls (tools/office_1970s_halls.py) are furnished mostly from the
building's 1970s pack; what they need that it has not is made here: the
deep terminal hall's long dome pendants, banks of files, card indexes, card
boxes, wire trays and phone drops; grey desks, coloured telephones and
typists' chairs with jackets over them; the control hall's communications
consoles, its two freestanding computer cabinets, perforated I-beams,
orange pipe runs, the rock face where the hall is cut into the mountain,
the round geared vault door, rotating alert beacons, the checkpoint's
turnstiles and monitors and the supervisor's chair; steel stairs, gallery
railings, shelving of binders, fanfold printout, punched-card trays, and
the operations and section blackboards written up in chalk.

Built on tools/make_70s_models.py (its shapes, writer and materials), as
tools/make_70s_plants.py is. Modelled in centimetres and written in Fio
units (times CM), Y up, standing on y 0 (hanging things hang -Y from y 0),
facing +Z unless said otherwise. Every model comes out the same each time.

The models are under ``assets/models/1970s_halls/`` with their own material
library ``office_1970s_halls.mtl`` and the pictures it maps beside it. The
halls' textures (tools/halls_pictures.py: floors, paint, steel, rock, the
control hall's wall displays, signs, notices and posters) are under
``assets/textures/1970s_halls/`` with their HD sidecars and maps
(tools/make_material_maps.py).

    python3 tools/make_70s_halls_models.py [--models] [--textures] [OUT_DIR]
    (default: both, into assets/models_1970s_halls.fiopak; with OUT_DIR the
    models, library and pictures are written there instead, loose)
"""

from __future__ import annotations

import json
import math
import os
import shutil
import subprocess
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import halls_pictures  # noqa: E402
import make_70s_models as m70  # noqa: E402
import make_office_pack  # noqa: E402
from make_70s_models import (  # noqa: E402
    Mesh, _drawer, _five_star, _unit, bezier, box, cylinder, deform, flatten, lathe, prism, rot, rotary_phone,
    sphere, steel_desk, surface, task_chair, textured_quad, tube, wind_by_normals, xf, xfs)

CM = m70.CM
MTL = 'office_1970s_halls.mtl'
FOLDER = 'assets/models/1970s_halls/'
TEXTURE_FOLDER = 'assets/textures/1970s_halls/'
PACK_NAME = 'models_1970s_halls.fiopak'
PACK = os.path.join(make_office_pack.ASSETS, PACK_NAME)
#: The halls' own materials, written into their library together with the
#: building's (theirs where a name is in both is replaced by ours, in our
#: library only).
MATERIALS = {}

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


MODELS = {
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


MODELS.update({
    'Steel_Stair_70s.obj': (steel_stair, 'Open steel stair, 12 steps up along +Z to a gallery 192 units high.'),
    'Gallery_Railing_272.obj': (gallery_railing, 'Gallery railing 272 units along X: posts, toe plate, orange rails.'),
    'Gallery_Railing_200.obj': ((lambda: gallery_railing(RAIL_SHORT)),
                                'Gallery railing 200 units along X: posts, toe plate, orange rails.'),
    'I_Beam_Perforated_1212.obj': ((lambda: perforated_beam(1212.0 / CM)),
                                   'Steel I-beam with round holes in its web, 1212 units along X.'),
    'Shelving_Binders_70s.obj': (shelving_binders, 'Grey steel shelving full of binders, files and manuals, front +Z.'),
    'Fanfold_Stack_70s.obj': (fanfold_stack, 'Stack of green-barred fanfold printout.'),
    'Punch_Card_Tray_70s.obj': (punch_card_tray, 'Steel tray of punched cards, length along Z.'),
    'Task_Chair_70s_Coat.obj': (task_chair_coat(), "Typist's swivel chair with a brown tweed jacket over its back."),
    'Task_Chair_70s_Coat_Grey.obj': (task_chair_coat('tweed_grey'), "Typist's swivel chair with a grey jacket over its back."),
})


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


MODELS.update({
    'Blackboard_Ops_70s.obj': (blackboard, 'Wall blackboard written up in chalk, oak frame and chalk ledge; back z 0, faces +Z.'),
    'Blackboard_Section_70s.obj': ((lambda: blackboard('slate_section')),
                                   "A section's wall blackboard: the backlog in chalk tallies; back z 0, faces +Z."),
})


# --- pictures and textures ----------------------------------------------------------

#: The pictures the library maps, beside it.
PICTURES = {'rock_face.png': halls_pictures.rock_hewn, 'blackboard_ops.png': halls_pictures.blackboard_ops,
            'blackboard_section.png': halls_pictures.blackboard_section}
#: The halls' textures: name -> maker.
TEXTURES = dict(halls_pictures.SURFACES)
TEXTURES.update(halls_pictures.DISPLAYS)
TEXTURES.update(halls_pictures.SIGNS)
TEXTURES.update(halls_pictures.WALL)


# --- writing ----------------------------------------------------------------------

def mtl_text(names):
    """The halls' material library: the materials in *names*, ours first."""
    library = dict(m70.MATERIALS)
    library.update(MATERIALS)
    lines = ['# The 1970s office halls (tools/make_70s_halls_models.py).']
    for name in sorted(names):
        kd, ks, ns, pr, pm = library[name][:5]
        extra = list(library[name][5]) if len(library[name]) > 5 else ['d 1.0']
        lines += ['', f'newmtl {name}', 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % ks,
                  'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm %.3f' % pm] + extra + ['illum 2']
    return '\n'.join(lines) + '\n'


def obj_text(name, comment, parts):
    """The OBJ of *parts* (centimetres) in Fio units, naming the halls' library."""
    text = m70.obj_text(name, comment, parts)
    text = text.replace('# Made by tools/make_70s_models.py', '# Made by tools/make_70s_halls_models.py', 1)
    return text.replace(f'mtllib {m70.MTL}', f'mtllib {MTL}', 1)


def _used(text):
    return {line.split()[1] for line in text.splitlines() if line.startswith('usemtl ')}


def model_files(names=None):
    """``{file name: bytes}``: the models, their library and its pictures."""
    out = {}
    for name, (make, comment) in MODELS.items():
        if names is None or name in names:
            out[name] = obj_text(name, comment, make())
    used = set().union(*(_used(text) for text in out.values())) if out else set()
    used |= set(MATERIALS)
    data = {name: text.encode('utf-8') for name, text in out.items()}
    data[MTL] = mtl_text(used).encode('utf-8')
    data.update({name: m70._png(make()) for name, make in PICTURES.items()})
    return data


def texture_files():
    """``{file name: bytes}``: the halls' textures, their HD sidecars and the
    normal and material maps baked from them (made loose under
    assets/textures/1970s_halls/ for tools/make_material_maps.py, then read
    back and the folder removed)."""
    loose = os.path.join(make_office_pack.ASSETS, 'textures', '1970s_halls')
    os.makedirs(loose, exist_ok=True)
    try:
        for name, make in TEXTURES.items():
            make().save(os.path.join(loose, name))
            stem = name[:-4]
            rough, spread, height, detail, parallax, metal = halls_pictures.MATERIAL[stem]
            with open(os.path.join(loose, stem + '.mat.json'), 'w') as handle:
                json.dump({'roughness_base': rough, 'roughness_range': spread, 'height_strength': height,
                           'detail': detail, 'parallax': parallax, 'metal': metal,
                           **halls_pictures.EXTRA.get(stem, {})}, handle, indent=2)
        subprocess.run([sys.executable, os.path.join(HERE, 'make_material_maps.py'), '--force',
                        '--only', '1970s_halls/*'], check=True, stdout=subprocess.DEVNULL)
        data = {}
        for name in sorted(os.listdir(loose)):
            with open(os.path.join(loose, name), 'rb') as handle:
                data[name] = handle.read()
        return data
    finally:
        shutil.rmtree(loose, ignore_errors=True)


def build(models=True, textures=True, out_dir=None):
    if out_dir:
        for name, blob in model_files().items():
            path = os.path.join(out_dir, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, 'wb') as handle:
                handle.write(blob)
            print(path)
        return
    data = make_office_pack._read_pack(PACK) if os.path.exists(PACK) else {}
    if models:
        data = {k: v for k, v in data.items() if not k.startswith(FOLDER)}
        data.update({FOLDER + name: blob for name, blob in model_files().items()})
    if textures:
        data = {k: v for k, v in data.items() if not k.startswith(TEXTURE_FOLDER)}
        data.update({TEXTURE_FOLDER + name: blob for name, blob in texture_files().items()})
    make_office_pack.write(data, PACK)
    print('%s: %d members (%d KB)' % (PACK, len(data), os.path.getsize(PACK) // 1024))


if __name__ == '__main__':
    args = sys.argv[1:]
    flags = {a for a in args if a.startswith('--')}
    rest = [a for a in args if not a.startswith('--')]
    both = not ({'--models', '--textures'} & flags)
    build('--models' in flags or both, '--textures' in flags or both, rest[0] if rest else None)
