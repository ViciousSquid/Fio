#!/usr/bin/env python3
"""Make a late-1970s office break room's furniture and kit, worked in, into
``assets/1970s.fiopak``.

A lime velour sofa and armchair on a dark-stained frame with slatted arms
and turned legs, a ripple-crochet throw draped over the sofa and folded on
its own, a floral scatter cushion, a wood-effect coffee table (bare, and
with the day's clutter on it), a wire-and-wood record rack of LPs, a
kitchenette run with its sink, kettle, coffee machine and drying rack, a
rounded fridge (plain, and with notes under magnets), a snack vending
machine lit up behind its glass, cafe tables and stacking chairs, a radio,
a biscuit tin, a toaster, a wall telephone, a tea-rota notice board, a
pedal bin and a tea urn; and for the lounges, offices and reading corners
round the building, beanbags in vinyl and corduroy, slumped as if just got
up from, a tall walnut bookcase, a low teak one, a chrome-and-smoked-glass
etagere and lacquered cube units -- bare, and stocked with hardbacks,
paperbacks, ring binders, box files, magazine piles and ornaments, a space
left for a trailing plant (plants live in their own pack) -- plus loose
runs and piles of books to stand on any shelf. Generic period pieces, no
makes, titles, marks or faces.

Built with tools/make_70s_models.py's shapes (lathe, sweep, tube, shells,
rounded boxes, ...), which this imports. The pictures the models wear --
velour, wood grains, laminates, the crochet, the floral print, record
sleeves, magazines, a newspaper, notes, tins, the vending machine's lit
panels, corduroy, walnut veneer, book and file spines -- are drawn here (PIL and numpy, no fonts but URW Gothic from
tools/fonts/) and packed beside the models; ``map_Kd`` names them relative
to the MTL, so they resolve inside the pack. A material with a picture and
no texture coordinates of its own gets them by box projection (see
:func:`auto_uv`).

The break room's wallpaper and carpet are drawn here too, as room textures
(``assets/textures/1970s/``): ``wallpaper_ovals.png`` (and ``_aged``),
``carpet_maroon.png`` (and ``_worn``), with their HD maps baked by
tools/make_material_maps.py as tools/make_70s_textures.py does.

Everything is modelled in centimetres and written in Fio units (times CM),
Y up, standing on y 0, centred on x and z, fronts (and a sitter's view)
towards +Z -- except the pieces that hang on or stand against a wall,
which have their back at z = 0 (each says so). The materials
(``office_1970s_breakroom.mtl``) carry HD_High's roughness and metalness
(``Pr`` / ``Pm``), emission (``Ke``) and opacity (``d``).

    python3 tools/make_70s_breakroom.py [OUT_DIR]
    (default: into assets/1970s.fiopak, the models and their pictures under
    assets/models/1970s/breakroom/, the room textures under
    assets/textures/1970s/; with OUT_DIR, loose files for preview)
"""

from __future__ import annotations

import json
import math
import os
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_office_pack  # noqa: E402
import make_70s_models as m70  # noqa: E402
from make_70s_models import (CM, Mesh, box, bezier, cylinder, flatten, lathe,  # noqa: E402
                             rot, rounded_loop, rrect, shell_patch, sphere, squircle, surface, sweep,
                             textured_quad, tube, deform, wind_by_normals,
                             transport_ups, circle)
from make_conference_textures import band_noise, to_srgb8  # noqa: E402

MTL = 'office_1970s_breakroom.mtl'
FOLDER = 'assets/models/1970s/breakroom/'
TEX_MEMBER = 'assets/textures/1970s/'
PACK = os.path.join(make_office_pack.ASSETS, '1970s.fiopak')
FONTS = os.path.join(HERE, 'fonts')

_unit = m70._unit


def xf(mesh, m=None, offset=(0.0, 0.0, 0.0), pivot=(0.0, 0.0, 0.0)):
    """make_70s_models.xf, keeping the mesh's texture coordinates."""
    out = m70.xf(mesh, m, offset, pivot)
    uv = getattr(mesh, 'uv', None)
    if uv is not None:
        out.uv = uv
    return out


def xfs(parts, m=None, offset=(0.0, 0.0, 0.0), pivot=(0.0, 0.0, 0.0)):
    return [xf(p, m, offset, pivot) for p in flatten(parts)]
_grid_faces = m70._grid_faces
_grid_normals = m70._grid_normals


# --- materials ----------------------------------------------------------------

#: name: (Kd, Ks, Ns, Pr, Pm[, extra MTL lines]) as make_70s_models' table;
#: a picture is an extra ``map_Kd`` line (see TEXTURED for its repeat).
MATERIALS = {
    # metals
    'chrome': ((0.78, 0.79, 0.80), (1.0, 1.0, 1.0), 800.0, 0.07, 1.0),
    'stainless': ((0.70, 0.70, 0.70), (0.9, 0.9, 0.9), 300.0, 0.24, 1.0),
    'stainless_brushed': ((0.62, 0.62, 0.62), (0.8, 0.8, 0.8), 160.0, 0.36, 1.0),
    'aluminium_satin': ((0.74, 0.74, 0.75), (0.8, 0.8, 0.8), 200.0, 0.32, 1.0),
    'steel_dark': ((0.16, 0.16, 0.17), (0.5, 0.5, 0.5), 120.0, 0.38, 0.85),
    'brass': ((0.78, 0.62, 0.30), (0.9, 0.8, 0.5), 300.0, 0.25, 1.0),
    'tin_silver': ((0.80, 0.79, 0.74), (0.9, 0.9, 0.9), 300.0, 0.22, 1.0),
    'wire_chrome': ((0.74, 0.75, 0.76), (1.0, 1.0, 1.0), 600.0, 0.12, 1.0),
    # plastics, rubber, enamel
    'rubber_black': ((0.035, 0.035, 0.035), (0.05, 0.05, 0.05), 8.0, 0.85, 0.0),
    'plastic_black': ((0.045, 0.045, 0.048), (0.3, 0.3, 0.3), 60.0, 0.42, 0.0),
    'bakelite_brown': ((0.16, 0.09, 0.05), (0.6, 0.6, 0.6), 200.0, 0.25, 0.0),
    'plastic_cream': ((0.90, 0.86, 0.74), (0.4, 0.4, 0.4), 120.0, 0.30, 0.0),
    'plastic_white': ((0.92, 0.91, 0.88), (0.4, 0.4, 0.4), 120.0, 0.32, 0.0),
    'plastic_orange': ((0.88, 0.40, 0.07), (0.5, 0.5, 0.5), 160.0, 0.30, 0.0),
    'plastic_brown': ((0.34, 0.19, 0.09), (0.5, 0.5, 0.5), 160.0, 0.30, 0.0),
    'plastic_avocado': ((0.50, 0.53, 0.22), (0.5, 0.5, 0.5), 160.0, 0.28, 0.0),
    'plastic_mustard': ((0.84, 0.62, 0.14), (0.5, 0.5, 0.5), 160.0, 0.30, 0.0),
    'plastic_red': ((0.74, 0.10, 0.07), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_blue': ((0.14, 0.32, 0.66), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_green': ((0.18, 0.52, 0.22), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_yellow': ((0.92, 0.78, 0.18), (0.5, 0.5, 0.5), 150.0, 0.30, 0.0),
    'plastic_translucent_green': ((0.40, 0.72, 0.30), (0.8, 0.8, 0.8), 300.0, 0.18, 0.0, ('d 0.85',)),
    'shell_orange': ((0.86, 0.38, 0.07), (0.6, 0.6, 0.6), 200.0, 0.34, 0.0),
    'shell_brown': ((0.30, 0.17, 0.08), (0.6, 0.6, 0.6), 200.0, 0.34, 0.0),
    'shell_avocado': ((0.47, 0.50, 0.20), (0.6, 0.6, 0.6), 200.0, 0.34, 0.0),
    'enamel_cream': ((0.90, 0.86, 0.72), (0.6, 0.6, 0.6), 200.0, 0.26, 0.0),
    'enamel_avocado': ((0.49, 0.52, 0.21), (0.6, 0.6, 0.6), 200.0, 0.26, 0.0),
    'enamel_orange': ((0.85, 0.40, 0.09), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'enamel_brown': ((0.30, 0.17, 0.09), (0.6, 0.6, 0.6), 200.0, 0.28, 0.0),
    'enamel_white': ((0.92, 0.92, 0.89), (0.5, 0.5, 0.5), 140.0, 0.30, 0.0),
    'gasket_grey': ((0.40, 0.40, 0.38), (0.1, 0.1, 0.1), 10.0, 0.75, 0.0),
    'recess_dark': ((0.05, 0.05, 0.05), (0.05, 0.05, 0.05), 10.0, 0.80, 0.0),
    'grille_dark': ((0.08, 0.075, 0.07), (0.2, 0.2, 0.2), 30.0, 0.60, 0.3),
    # ceramics, glass, food
    'ceramic_white': ((0.93, 0.92, 0.88), (0.8, 0.8, 0.8), 500.0, 0.12, 0.0),
    'ceramic_brown': ((0.36, 0.20, 0.10), (0.8, 0.8, 0.8), 500.0, 0.14, 0.0),
    'ceramic_orange': ((0.86, 0.42, 0.10), (0.8, 0.8, 0.8), 500.0, 0.14, 0.0),
    'ceramic_mustard': ((0.80, 0.60, 0.16), (0.8, 0.8, 0.8), 500.0, 0.14, 0.0),
    'ceramic_green': ((0.30, 0.42, 0.22), (0.8, 0.8, 0.8), 500.0, 0.14, 0.0),
    'ceramic_cream': ((0.90, 0.85, 0.70), (0.8, 0.8, 0.8), 500.0, 0.14, 0.0),
    'tea_stain': ((0.42, 0.25, 0.12), (0.3, 0.3, 0.3), 60.0, 0.40, 0.0),
    'coffee': ((0.10, 0.05, 0.025), (1.0, 1.0, 1.0), 800.0, 0.05, 0.0),
    'coffee_milky': ((0.46, 0.30, 0.18), (0.8, 0.8, 0.8), 400.0, 0.10, 0.0),
    'coffee_granules': ((0.20, 0.11, 0.05), (0.2, 0.2, 0.2), 20.0, 0.70, 0.0),
    'sugar': ((0.95, 0.94, 0.90), (0.3, 0.3, 0.3), 40.0, 0.60, 0.0),
    'glass_clear': ((0.86, 0.91, 0.91), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.22',)),
    'glass_jug': ((0.84, 0.88, 0.86), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.3',)),
    'oven_glass': ((0.05, 0.045, 0.04), (1.0, 1.0, 1.0), 900.0, 0.06, 0.0),
    'glass_amber': ((0.55, 0.30, 0.08), (1.0, 1.0, 1.0), 900.0, 0.04, 0.0, ('d 0.7',)),
    'vending_glass': ((0.80, 0.84, 0.84), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.18',)),
    'paper_white': ((0.94, 0.93, 0.89), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'paper_kraft': ((0.66, 0.52, 0.34), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'cig_filter': ((0.80, 0.56, 0.30), (0.05, 0.05, 0.05), 8.0, 0.90, 0.0),
    'ash_grey': ((0.40, 0.39, 0.37), (0.02, 0.02, 0.02), 4.0, 0.98, 0.0),
    'ash_black': ((0.07, 0.065, 0.06), (0.02, 0.02, 0.02), 4.0, 0.98, 0.0),
    'sponge_yellow': ((0.92, 0.80, 0.25), (0.05, 0.05, 0.05), 4.0, 0.95, 0.0),
    'scourer_green': ((0.16, 0.40, 0.18), (0.05, 0.05, 0.05), 4.0, 0.95, 0.0),
    'vinyl_black': ((0.03, 0.03, 0.03), (0.9, 0.9, 0.9), 400.0, 0.18, 0.0),
    'cable_white': ((0.88, 0.87, 0.83), (0.3, 0.3, 0.3), 40.0, 0.55, 0.0),
    'bin_liner': ((0.10, 0.10, 0.10), (0.6, 0.6, 0.6), 200.0, 0.35, 0.0),
    'foam_grey': ((0.55, 0.53, 0.50), (0.05, 0.05, 0.05), 4.0, 0.95, 0.0),
    'cord_brown': ((0.30, 0.17, 0.08), (0.05, 0.05, 0.05), 6.0, 0.85, 0.0),
    'felt_green': ((0.12, 0.26, 0.15), (0.02, 0.02, 0.02), 4.0, 0.98, 0.0),
    # woods (pictures)
    'wood_dark': ((0.24, 0.14, 0.08), (0.5, 0.5, 0.5), 150.0, 0.38, 0.0, ('map_Kd wood_dark.png',)),
    'wood_teak': ((0.45, 0.27, 0.14), (0.5, 0.5, 0.5), 150.0, 0.42, 0.0, ('map_Kd wood_teak.png',)),
    'wood_end': ((0.20, 0.11, 0.06), (0.3, 0.3, 0.3), 60.0, 0.55, 0.0),
    'laminate_wood': ((0.50, 0.32, 0.17), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0, ('map_Kd laminate_wood.png',)),
    'laminate_mustard': ((0.78, 0.58, 0.18), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0, ('map_Kd laminate_mustard.png',)),
    'laminate_cream': ((0.88, 0.82, 0.68), (0.6, 0.6, 0.6), 200.0, 0.30, 0.0, ('map_Kd laminate_cream.png',)),
    'cork': ((0.62, 0.45, 0.28), (0.05, 0.05, 0.05), 4.0, 0.92, 0.0, ('map_Kd cork.png',)),
    # fabrics (pictures)
    'velour_lime': ((0.62, 0.66, 0.15), (0.1, 0.1, 0.1), 10.0, 0.78, 0.0, ('map_Kd velour_lime.png',)),
    'crochet': ((0.60, 0.36, 0.22), (0.02, 0.02, 0.02), 4.0, 0.97, 0.0, ('map_Kd crochet_ripple.png',)),
    'floral': ((0.55, 0.33, 0.16), (0.05, 0.05, 0.05), 6.0, 0.90, 0.0, ('map_Kd floral_print.png',)),
    'tea_towel': ((0.85, 0.80, 0.70), (0.02, 0.02, 0.02), 4.0, 0.96, 0.0, ('map_Kd tea_towel.png',)),
    'radio_grille': ((0.20, 0.15, 0.11), (0.1, 0.1, 0.1), 10.0, 0.85, 0.0, ('map_Kd radio_grille.png',)),
    # printed paper and tin (pictures, mapped by hand)
    'lp_sleeve': ((0.55, 0.45, 0.35), (0.2, 0.2, 0.2), 30.0, 0.62, 0.0, ('map_Kd lp_sleeves.png',)),
    'magazine': ((0.60, 0.50, 0.45), (0.5, 0.5, 0.5), 120.0, 0.35, 0.0, ('map_Kd magazines.png',)),
    'newspaper': ((0.80, 0.78, 0.72), (0.02, 0.02, 0.02), 4.0, 0.95, 0.0, ('map_Kd newspaper.png',)),
    'notes': ((0.88, 0.86, 0.78), (0.03, 0.03, 0.03), 6.0, 0.92, 0.0, ('map_Kd notes_atlas.png',)),
    'tins': ((0.60, 0.25, 0.15), (0.9, 0.9, 0.9), 300.0, 0.25, 0.3, ('map_Kd tins_atlas.png',)),
    'radio_dial': ((0.85, 0.80, 0.66), (1.0, 1.0, 1.0), 600.0, 0.10, 0.0, ('map_Kd radio_dial.png',)),
    'splash_tiles': ((0.70, 0.50, 0.30), (0.9, 0.9, 0.9), 500.0, 0.12, 0.0, ('map_Kd splash_tiles.png',)),
    # the vending machine's lit parts
    'vending_header': ((0.90, 0.60, 0.25), (0.8, 0.8, 0.8), 300.0, 0.15, 0.0,
                       ('Ke 0.55 0.42 0.25', 'map_Kd vending_header.png')),
    'vending_panel': ((0.80, 0.70, 0.55), (0.8, 0.8, 0.8), 300.0, 0.15, 0.0,
                      ('Ke 0.35 0.30 0.22', 'map_Kd vending_panel.png')),
    'vending_backlight': ((0.92, 0.90, 0.84), (0.2, 0.2, 0.2), 30.0, 0.50, 0.0, ('Ke 0.9 0.86 0.74',)),
    'lamp_tube': ((0.96, 0.96, 0.92), (0.5, 0.5, 0.5), 100.0, 0.30, 0.0, ('Ke 3.0 2.9 2.6',)),
    'button_lit_amber': ((0.98, 0.70, 0.25), (0.8, 0.8, 0.8), 300.0, 0.20, 0.0, ('Ke 1.6 0.95 0.30',)),
    'button_lit_red': ((0.95, 0.25, 0.15), (0.8, 0.8, 0.8), 300.0, 0.20, 0.0, ('Ke 1.4 0.25 0.12',)),
    'pilot_red': ((0.95, 0.20, 0.12), (0.8, 0.8, 0.8), 300.0, 0.20, 0.0, ('Ke 1.2 0.2 0.1',)),
    # the snacks behind the glass (plain wrappers, no marks)
    'wrap_red': ((0.72, 0.10, 0.08), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_blue': ((0.12, 0.24, 0.60), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_purple': ((0.36, 0.14, 0.42), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_yellow': ((0.90, 0.72, 0.12), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_green': ((0.16, 0.46, 0.20), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_orange': ((0.90, 0.44, 0.08), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_brown': ((0.38, 0.20, 0.08), (0.8, 0.8, 0.8), 300.0, 0.22, 0.2),
    'wrap_silver': ((0.75, 0.75, 0.76), (1.0, 1.0, 1.0), 400.0, 0.20, 0.8),
}

#: A picture's repeat in centimetres where it is box-projected (auto_uv);
#: a material not here is mapped by hand where it has a picture at all.
TEXTURED = {'wood_dark': 60.0, 'wood_teak': 70.0, 'laminate_wood': 120.0, 'laminate_mustard': 60.0,
            'laminate_cream': 60.0, 'cork': 30.0, 'velour_lime': 45.0, 'crochet': 40.0,
            'floral': 40.0, 'tea_towel': 30.0, 'radio_grille': 12.0, 'splash_tiles': 60.0}


# --- pictures ---------------------------------------------------------------------

def srgb(c):
    """An sRGB 0..255 colour as linear 0..1."""
    return (np.asarray(c, dtype=np.float64) / 255.0) ** 2.2


def _img(lin):
    return Image.fromarray(to_srgb8(lin))


def _font(size, demi=False):
    return ImageFont.truetype(os.path.join(FONTS, 'URWGothic-Demi.otf' if demi else 'URWGothic-Book.otf'), size)


def _wrap_draw(img, draw_fn):
    """Call *draw_fn(draw, dx, dy)* for the nine wrapped copies, so what it
    draws over the edge comes back in on the other side (a seamless tile)."""
    w, h = img.size
    d = ImageDraw.Draw(img)
    for dx in (-w, 0, w):
        for dy in (-h, 0, h):
            draw_fn(d, dx, dy)


def scribble(draw, x, y, width, height, rng, ink=(30, 30, 60), pen=1, slant=0.25):
    """A line of 'handwriting' from (x, y) (its baseline), *width* long:
    looping strokes with pen lifts between words -- unreadable on purpose."""
    pos = x
    while pos < x + width - 4:
        word = rng.uniform(0.6, 2.2) * height * 2.2
        word = min(word, x + width - pos)
        n = max(int(word / max(height * 0.18, 0.6)), 4)
        pts = []
        phase = rng.uniform(0, 6.28)
        for k in range(n + 1):
            t = k / n
            px = pos + t * word
            loop = math.sin(phase + t * word / max(height * 0.45, 0.8) * math.pi)
            tall = 1.0 + (0.9 if rng.random() < 0.08 else 0.0)
            py = y - height * (0.5 + 0.5 * loop) * tall * rng.uniform(0.7, 1.0)
            px += (y - py) * slant
            pts.append((px, py))
        draw.line(pts, fill=ink, width=pen)
        pos += word + height * rng.uniform(0.8, 1.6)


def velour_lime(size=512, seed=301):
    """Lime velour: a dense fine pile, the pile's shading where it has been
    brushed different ways (crushed in patches by sitting), worn shinier
    where hands and backs rub."""
    rng = np.random.default_rng(seed)
    base = srgb((168, 176, 36))
    pile = band_noise(rng, (size, size), size / 5, size / 2, 0.0)
    crush = band_noise(rng, (size, size), 3, 14, 1.0)
    streak = band_noise(rng, (size // 16, size), 3, 40, 0.8)
    streak = np.repeat(streak, 16, axis=0)[:size]
    wear = np.clip(band_noise(rng, (size, size), 1, 4, 1.5) - 0.9, 0, None)
    v = 1.0 + 0.09 * pile + 0.045 * crush + 0.05 * streak
    out = base * v[..., None]
    # crushed pile turns olive, worn pile pale and dull
    olive = srgb((132, 138, 30))
    t = np.clip(-crush * 0.15, 0, 0.3)[..., None]
    out = out * (1 - t) + olive * t * v[..., None]
    out = out + srgb((205, 206, 140)) * np.clip(wear * 0.12, 0, 0.15)[..., None]
    return _img(out)


def _grain(size, rng, light, dark, rings=0.022, figure=0.25, pores=0.012, straight=False):
    """Wood grain running up the picture (along v): growth rings bent by a
    slow wander, a figure here and there, open pores; tiles both ways."""
    h = w = size
    y = np.arange(h)[:, None].astype(np.float64)
    x = np.arange(w)[None, :].astype(np.float64)
    heart = rng.uniform(0.3, 0.7) * w
    wander = band_noise(rng, (h, 1), 1, 3, 1.0)[:, 0][:, None] * w * (0.01 if straight else 0.03)
    arch = np.abs(y - rng.uniform(0, h)) / h
    arch = np.minimum(arch, 1.0 - arch)
    # Distance from the heart, made periodic across the width.
    dxp = np.sin(np.pi * (x - heart - wander) / w)
    depth = np.abs(dxp) * w * 0.5 + arch * w * figure
    ring = 0.5 + 0.5 * np.sin(depth / (w * rings) * 2 * np.pi + band_noise(rng, (h, w), 2, 12, 1.0) * 0.4)
    ring = ring ** 2.0
    streak = band_noise(rng, (1, w), 6, 300, 0.7)[0][None, :]
    fine = band_noise(rng, (h // 8, w), 1, 200, 0.4)
    fine = np.repeat(fine, 8, axis=0)[:h]
    v = 0.52 + 0.36 * (1 - ring) + 0.10 * streak + 0.06 * fine
    v = np.clip(v, 0, 1)
    out = dark + (light - dark) * v[..., None]
    p = rng.random((h, w)) < pores
    p = p | np.roll(p, 1, axis=0) | np.roll(p, 2, axis=0) | np.roll(p, 3, axis=0)
    return np.where(p[..., None], out * 0.7, out)


def wood_dark(size=512, seed=302):
    """Dark-stained hardwood, the sofa's frame: a deep chocolate stain the
    grain shows through, rubbed lighter in places."""
    rng = np.random.default_rng(seed)
    out = _grain(size, rng, srgb((112, 66, 36)), srgb((34, 18, 9)), rings=0.03, figure=0.12)
    rub = np.clip(band_noise(rng, (size, size), 1, 5, 1.4) - 0.8, 0, None) * 0.25
    out = out * (1 + rub[..., None])
    return _img(out)


def wood_teak(size=512, seed=303):
    """Teak-effect veneer: warm orange-brown, a tight straight grain."""
    rng = np.random.default_rng(seed)
    return _img(_grain(size, rng, srgb((178, 112, 58)), srgb((86, 46, 20)), rings=0.018, figure=0.06,
                       straight=True))


def laminate_wood(size=512, seed=304):
    """Wood-effect laminate (a printed grain, a little too regular, under a
    satin film), with cup rings and fine scratches from years of use."""
    rng = np.random.default_rng(seed)
    out = _grain(size, rng, srgb((170, 104, 54)), srgb((96, 52, 24)), rings=0.04, figure=0.18,
                 pores=0.004, straight=True)
    # Print screen: a faint regular dot pattern.
    yy, xx = np.mgrid[0:size, 0:size]
    out *= (1.0 + 0.015 * np.sin(xx * 2 * np.pi / 4) * np.sin(yy * 2 * np.pi / 4))[..., None]
    img = _img(out)
    # Cup rings (wrap round the edges) and scratches.
    layer = Image.new('L', (size, size), 0)

    def rings(d, dx, dy):
        r2 = np.random.default_rng(seed + 1)
        for _ in range(5):
            cx, cy, r = r2.uniform(0, size), r2.uniform(0, size), r2.uniform(26, 34)
            a0 = r2.uniform(0, 360)
            d.arc((cx - r + dx, cy - r + dy, cx + r + dx, cy + r + dy), a0, a0 + r2.uniform(200, 340),
                  fill=int(r2.uniform(50, 90)), width=2)
        for _ in range(40):
            x0, y0 = r2.uniform(0, size), r2.uniform(0, size)
            a = r2.uniform(0, math.pi)
            ln = r2.uniform(10, 60)
            d.line((x0 + dx, y0 + dy, x0 + dx + ln * math.cos(a), y0 + dy + ln * math.sin(a)),
                   fill=int(r2.uniform(25, 60)), width=1)
    _wrap_draw(layer, rings)
    m = np.asarray(layer.filter(ImageFilter.GaussianBlur(0.7)), dtype=np.float64)[..., None] / 255.0
    arr = np.asarray(img, dtype=np.float64)
    arr = arr * (1 - 0.35 * m) + np.array([200, 180, 150]) * 0.12 * m
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


def _speckle(size, rng, base, dark, light, fleck=0.05):
    v = band_noise(rng, (size, size), size / 8, size / 2, 0.0)
    out = srgb(base) * (1 + 0.03 * v)[..., None]
    d = rng.random((size, size)) < fleck
    lmask = rng.random((size, size)) < fleck * 0.6
    out = np.where(d[..., None], srgb(dark), out)
    out = np.where(lmask[..., None], srgb(light), out)
    blur = Image.fromarray(to_srgb8(out)).filter(ImageFilter.GaussianBlur(0.5))
    return np.asarray(blur, dtype=np.float64)


def laminate_mustard(size=256, seed=305):
    """The worktop: mustard laminate with a fine darker and paler fleck,
    and the faint grey of knife marks and wiping."""
    rng = np.random.default_rng(seed)
    arr = _speckle(size, rng, (200, 150, 46), (150, 100, 30), (226, 196, 110))
    wipe = band_noise(rng, (size, size), 1, 5, 1.2)
    arr = arr * (1 - 0.04 * np.clip(wipe, 0, None))[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


def laminate_cream(size=256, seed=306):
    """The cafe tables: oatmeal laminate flecked brown and white."""
    rng = np.random.default_rng(seed)
    arr = _speckle(size, rng, (222, 206, 172), (140, 100, 62), (246, 240, 226), fleck=0.07)
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


def cork(size=256, seed=307):
    """Cork board: compressed granules of many browns, pin holes."""
    rng = np.random.default_rng(seed)
    out = np.zeros((size, size, 3))
    cells = band_noise(rng, (size, size), size / 10, size / 3, 0.0)
    big = band_noise(rng, (size, size), 4, 20, 0.5)
    v = 0.5 + 0.18 * cells + 0.1 * big
    dark, light = srgb((96, 58, 30)), srgb((200, 150, 96))
    out = dark + (light - dark) * np.clip(v, 0, 1)[..., None]
    holes = rng.random((size, size)) < 0.002
    out = np.where(holes[..., None], out * 0.35, out)
    return _img(out)


def crochet_ripple(size=512, seed=308):
    """A ripple (chevron) crochet blanket: stripes of brown, rust, pink,
    mustard and cream zigzagging across, each two rows of treble stitches
    -- the yarn's twist, the gaps between stitches, a fuzz of fibre."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    zigs = 4                                   # points across the repeat
    period = n / zigs
    amp = period * 0.32
    tri = np.abs(((x / period) % 1.0) - 0.5) * 2.0        # 1 at the valleys, 0 at the peaks
    t = y + amp * tri                                      # along the blanket, following the chevrons
    rows_per = 2
    stripes = [(92, 50, 28), (178, 76, 36), (220, 140, 150), (214, 160, 44), (92, 50, 28),
               (232, 214, 176), (178, 76, 36), (214, 160, 44)]
    row_h = n / (len(stripes) * rows_per)
    row = np.floor(t / row_h)
    stripe = (row // rows_per).astype(int) % len(stripes)
    pal = np.array([srgb(c) for c in stripes])
    colour = pal[stripe]
    # Stitches: posts across each row, slanting with the chevron.
    st_w = n / 96.0
    slope = np.sign(((x / period) % 1.0) - 0.5) * amp * 2.0 / period
    s = x
    within = (t / row_h) % 1.0
    post = np.abs(((s / st_w) % 1.0) - 0.5) * 2.0             # 0 in a post's middle
    yarn = np.clip(1.0 - post ** 2 * 1.3, 0, 1)
    twist = 0.5 + 0.5 * np.sin((within * 3.0 + (s / st_w) * 0.5 + slope * 0.2) * 2 * np.pi)
    top_chain = np.exp(-((within - 0.92) / 0.06) ** 2)
    shade = 0.55 + 0.45 * yarn * (0.8 + 0.2 * twist) + 0.25 * top_chain
    gap = (post > 0.85) & (within > 0.15) & (within < 0.8)
    shade = np.where(gap, 0.18, shade)
    fuzz = band_noise(rng, (n, n), n / 6, n / 2, 0.0)
    out = colour * (shade * (1 + 0.06 * fuzz))[..., None]
    return _img(out)


def floral_print(size=512, seed=309):
    """A 1970s cotton print: big stylised flowers in orange, white and
    brown, with round centres, on a mid-brown ground, a fine plain weave."""
    rng = np.random.default_rng(seed)
    scale = 2
    big = size * scale
    img = Image.new('RGB', (big, big), (126, 72, 36))
    flowers = []
    for _ in range(9):
        flowers.append((rng.uniform(0, big), rng.uniform(0, big), rng.uniform(110, 160), 'big'))
    for _ in range(14):
        flowers.append((rng.uniform(0, big), rng.uniform(0, big), rng.uniform(55, 85), 'small'))
    leaves = [(rng.uniform(0, big), rng.uniform(0, big), rng.uniform(0, 360)) for _ in range(20)]

    def paint(d, dx, dy):
        for lx, ly, a in leaves:
            ca, sa = math.cos(math.radians(a)), math.sin(math.radians(a))
            pts = []
            for k in range(16):
                t = 2 * math.pi * k / 16
                u, v = 70 * math.cos(t), 22 * math.sin(t) * (1 - 0.3 * math.cos(t))
                pts.append((lx + dx + u * ca - v * sa, ly + dy + u * sa + v * ca))
            d.polygon(pts, fill=(78, 40, 18))
        for i, (fx, fy, r, kind) in enumerate(flowers):
            r2 = np.random.default_rng(seed * 100 + i)
            petals = int(r2.integers(6, 9))
            rot0 = r2.uniform(0, 360)
            if kind == 'big':
                cols = [(232, 116, 28), (246, 236, 214)] if i % 2 == 0 else [(246, 236, 214), (232, 116, 28)]
            else:
                cols = [(246, 236, 214), (200, 90, 30)]
            for layer, (col, rr) in enumerate(((cols[0], r), (cols[1], r * 0.62))):
                for k in range(petals):
                    a = math.radians(rot0 + 360.0 * k / petals + layer * 180.0 / petals)
                    px, py = fx + dx + math.cos(a) * rr * 0.55, fy + dy + math.sin(a) * rr * 0.55
                    pw, ph = rr * 0.5, rr * 0.26
                    pts = []
                    for q in range(14):
                        t = 2 * math.pi * q / 14
                        u, v = pw * math.cos(t), ph * math.sin(t)
                        pts.append((px + u * math.cos(a) - v * math.sin(a), py + u * math.sin(a) + v * math.cos(a)))
                    d.polygon(pts, fill=col, outline=(70, 36, 16))
            cr = r * 0.24
            d.ellipse((fx + dx - cr, fy + dy - cr, fx + dx + cr, fy + dy + cr), fill=(64, 32, 14))
            cr2 = cr * 0.55
            d.ellipse((fx + dx - cr2, fy + dy - cr2, fx + dx + cr2, fy + dy + cr2), fill=(210, 150, 40))
    _wrap_draw(img, paint)
    img = img.resize((size, size), Image.LANCZOS)
    arr = np.asarray(img, dtype=np.float64)
    yy, xx = np.mgrid[0:size, 0:size]
    weave = 1.0 + 0.06 * np.sin(xx * np.pi) * np.sin(yy * np.pi) + 0.03 * band_noise(rng, (size, size), 40, 200, 0)
    fade = 1.0 + 0.05 * band_noise(rng, (size, size), 1, 4, 1.0)
    arr = arr * (weave * fade)[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


def tea_towel(size=256, seed=310):
    """A cotton tea towel: cream with a red-brown check border stripe and a
    mustard stripe, a loose weave, tea stains."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    base = srgb((232, 222, 200))
    out = np.repeat(np.repeat(base[None, None, :], n, 0), n, 1)
    for (c, w, col) in ((0.12, 0.05, (150, 48, 30)), (0.2, 0.02, (210, 160, 40)),
                        (0.62, 0.05, (150, 48, 30)), (0.7, 0.02, (210, 160, 40))):
        band = np.abs((x / n) - c) < w
        out = np.where(band[..., None], out * 0.4 + srgb(col) * 0.6, out)
        band = np.abs((y / n) - c) < w
        out = np.where(band[..., None], out * 0.55 + srgb(col) * 0.45, out)
    weave = 1.0 + 0.08 * np.sin(x * np.pi * 0.9) * np.sin(y * np.pi * 0.9)
    out = out * weave[..., None]
    stain = np.clip(band_noise(rng, (n, n), 2, 8, 1.0) - 1.2, 0, None)
    out = out * (1 - 0.35 * stain[..., None]) + srgb((150, 100, 50)) * 0.3 * stain[..., None]
    return _img(out)


def radio_grille(size=128, seed=311):
    """Speaker cloth: a dark brown woven cloth with a gold thread."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    weave = 0.5 + 0.5 * np.sin(x * np.pi / 2) * np.sin(y * np.pi / 2)
    out = srgb((60, 40, 26)) * (0.7 + 0.5 * weave)[..., None]
    gold = (np.mod(x, 16) < 1.2)
    out = np.where(gold[..., None], srgb((170, 130, 60)) * (0.7 + 0.4 * weave)[..., None], out)
    out = out * (1 + 0.05 * band_noise(rng, (size, size), 2, 20, 0.5))[..., None]
    return _img(out)


# --- printed things (atlases mapped by hand) ------------------------------------

def cell_uv(rect, size):
    """The texture rectangle ((u0, v0), (u1, v1)) of the pixel box *rect*
    (x0, y0, x1, y1, from the top left) in a picture of *size* (w, h): v
    runs up the picture, as OBJ's does."""
    w, h = size
    x0, y0, x1, y1 = rect
    return ((x0 / w, 1.0 - y1 / h), (x1 / w, 1.0 - y0 / h))


def _abstract_cover(d, rect, rng, kind):
    """One record sleeve's front: abstract art in period colours, no words."""
    x0, y0, x1, y1 = rect
    w, h = x1 - x0, y1 - y0
    pal = [(236, 200, 60), (226, 110, 32), (180, 50, 36), (90, 40, 24), (40, 90, 120), (120, 160, 80),
           (230, 220, 196), (30, 26, 30), (200, 80, 120), (70, 50, 110)]

    def pick():
        return pal[int(rng.integers(0, len(pal)))]
    bg = pick()
    d.rectangle(rect, fill=bg)
    if kind == 0:          # concentric rings
        for k in range(8, 0, -1):
            r = w * 0.06 * k
            d.ellipse((x0 + w / 2 - r, y0 + h / 2 - r, x0 + w / 2 + r, y0 + h / 2 + r),
                      fill=pal[(k * 3 + int(rng.integers(0, 3))) % len(pal)])
    elif kind == 1:        # rainbow stripes bent round a corner
        for k in range(7):
            r = w * (1.1 - 0.12 * k)
            d.ellipse((x0 - r, y1 - r, x0 + r, y1 + r), fill=pal[k % len(pal)])
        d.ellipse((x0 - w * 0.2, y1 - w * 0.2, x0 + w * 0.2, y1 + w * 0.2), fill=bg)
    elif kind == 2:        # sunset: sun and horizon bands
        for k in range(10):
            d.rectangle((x0, y0 + h * k / 10, x1, y0 + h * (k + 1) / 10),
                        fill=(min(255, 120 + k * 14), max(0, 40 + k * 14), 40 + k * 4))
        r = w * 0.22
        d.ellipse((x0 + w / 2 - r, y0 + h * 0.55 - r, x0 + w / 2 + r, y0 + h * 0.55 + r), fill=(250, 220, 120))
        for k in range(5):
            yy = y0 + h * (0.62 + 0.07 * k)
            d.rectangle((x0, yy, x1, yy + h * 0.035), fill=(40, 20, 30))
    elif kind == 3:        # op-art checks
        n = 8
        for i in range(n):
            for j in range(n):
                if (i + j) % 2:
                    d.rectangle((x0 + w * i / n, y0 + h * j / n, x0 + w * (i + 1) / n, y0 + h * (j + 1) / n),
                                fill=pick() if rng.random() < 0.2 else (20, 20, 20))
    elif kind == 4:        # big triangles
        for _ in range(5):
            pts = [(x0 + rng.uniform(0, w), y0 + rng.uniform(0, h)) for _ in range(3)]
            d.polygon(pts, fill=pick())
    elif kind == 5:        # wavy bands
        cols = [pick() for _ in range(6)]
        for k in range(6):
            pts = []
            for q in range(21):
                xx = x0 + w * q / 20
                pts.append((xx, y0 + h * (0.15 * k) + h * 0.08 * math.sin(q * 0.6 + k)))
            pts += [(x1, y1), (x0, y1)]
            d.polygon(pts, fill=cols[k])
    elif kind == 6:        # grid of dots
        c = pick()
        for i in range(6):
            for j in range(6):
                r = w * 0.04 * (1 + ((i * j) % 3))
                cx, cy = x0 + w * (i + 0.5) / 6, y0 + h * (j + 0.5) / 6
                d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=c)
    else:                  # hills and a moon
        d.rectangle((x0, y0 + h * 0.6, x1, y1), fill=pick())
        d.ellipse((x0 + w * 0.6, y0 + h * 0.1, x0 + w * 0.85, y0 + h * 0.35), fill=(240, 230, 200))
        d.polygon([(x0, y0 + h * 0.7), (x0 + w * 0.3, y0 + h * 0.35), (x0 + w * 0.6, y0 + h * 0.7)], fill=pick())
    # A title block of abstract strokes (no letters).
    ty = y0 + h * rng.uniform(0.04, 0.12)
    for k in range(int(rng.integers(3, 7))):
        bw = w * rng.uniform(0.04, 0.09)
        bx = x0 + w * 0.06 + k * bw * 1.3
        d.rectangle((bx, ty, bx + bw, ty + h * 0.06), fill=(250, 245, 230) if sum(bg) < 380 else (30, 24, 20))


LP_SIZE = (512, 512)


def lp_cell(k):
    """Sleeve *k* (0..15)'s cell in lp_sleeves.png."""
    i, j = k % 4, k // 4
    return (i * 128, j * 128, (i + 1) * 128, (j + 1) * 128)


def lp_sleeves(seed=312):
    """Sixteen record sleeves, four by four: abstract fronts, then the wear
    -- the ring the record presses through the card, rubbed corners and
    edges, a yellowed tone."""
    rng = np.random.default_rng(seed)
    scale = 2
    img = Image.new('RGB', (512 * scale, 512 * scale))
    d = ImageDraw.Draw(img)
    for k in range(16):
        x0, y0, x1, y1 = (v * scale for v in lp_cell(k))
        _abstract_cover(d, (x0, y0, x1, y1), rng, k % 8)
    img = img.resize((512, 512), Image.LANCZOS)
    arr = np.asarray(img, dtype=np.float64)
    y, x = np.mgrid[0:512, 0:512].astype(np.float64)
    lx, ly = np.mod(x, 128) - 64, np.mod(y, 128) - 64
    r = np.hypot(lx, ly)
    ring = np.exp(-((r - 58) / 2.5) ** 2) * 0.22 + np.exp(-((r - 9) / 1.5) ** 2) * 0.1
    edge = np.clip(1 - (64 - np.maximum(np.abs(lx), np.abs(ly))) / 3.0, 0, 1)
    wear = ring + edge * 0.45 + np.clip(band_noise(rng, (512, 512), 4, 60, 0.5) - 1.5, 0, None) * 0.2
    paper = np.array([228, 218, 196])
    arr = arr * (1 - wear[..., None]) + paper * wear[..., None]
    arr = arr * np.array([1.0, 0.98, 0.92])
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


MAG_SIZE = (512, 512)


def mag_cell(k):
    """Magazine *k* (0..3)'s cover in magazines.png (a cover 192 wide and
    256 tall; the 64 to its right are page edges)."""
    i, j = k % 2, k // 2
    return (i * 256, j * 256, i * 256 + 192, (j + 1) * 256)


def magazines(seed=313):
    """Four magazine covers: a coloured masthead of letter-like blocks, an
    abstract picture (a car-like wedge, a garden, a room, a sunset), cover
    lines as bars; glossy and a little scuffed."""
    rng = np.random.default_rng(seed)
    img = Image.new('RGB', MAG_SIZE, (230, 226, 214))
    d = ImageDraw.Draw(img)
    heads = [(200, 40, 30), (30, 80, 150), (230, 160, 20), (40, 120, 70)]
    for k in range(4):
        x0, y0, x1, y1 = mag_cell(k)
        w, h = x1 - x0, y1 - y0
        if k == 0:
            d.rectangle((x0, y0, x1, y1), fill=(90, 150, 200))
            d.rectangle((x0, y0 + h * 0.65, x1, y1), fill=(110, 100, 90))
            d.polygon([(x0 + w * 0.1, y0 + h * 0.7), (x0 + w * 0.9, y0 + h * 0.62), (x0 + w * 0.92, y0 + h * 0.72),
                       (x0 + w * 0.12, y0 + h * 0.8)], fill=(200, 40, 30))
            for cx in (0.28, 0.75):
                d.ellipse((x0 + w * cx - 12, y0 + h * 0.76, x0 + w * cx + 12, y0 + h * 0.76 + 24), fill=(20, 20, 20))
        elif k == 1:
            d.rectangle((x0, y0, x1, y1), fill=(120, 170, 90))
            for _ in range(40):
                cx, cy, r = x0 + rng.uniform(0, w), y0 + rng.uniform(h * 0.3, h), rng.uniform(4, 12)
                d.ellipse((cx - r, cy - r, cx + r, cy + r),
                          fill=[(230, 80, 60), (250, 220, 80), (240, 240, 230)][int(rng.integers(0, 3))])
        elif k == 2:
            d.rectangle((x0, y0, x1, y1), fill=(200, 120, 50))
            d.rectangle((x0, y0 + h * 0.7, x1, y1), fill=(120, 30, 40))
            d.rounded_rectangle((x0 + w * 0.15, y0 + h * 0.5, x0 + w * 0.85, y0 + h * 0.75), 12, fill=(170, 180, 40))
            d.rectangle((x0 + w * 0.6, y0 + h * 0.25, x0 + w * 0.8, y0 + h * 0.45), fill=(240, 230, 200))
        else:
            for q in range(12):
                d.rectangle((x0, y0 + h * q / 12, x1, y0 + h * (q + 1) / 12),
                            fill=(250 - q * 8, 150 - q * 9, 60 + q * 5))
            d.ellipse((x0 + w * 0.3, y0 + h * 0.45, x0 + w * 0.7, y0 + h * 0.7), fill=(255, 230, 120))
        d.rectangle((x0, y0, x1, y0 + h * 0.18), fill=heads[k])
        bx = x0 + 8
        while bx < x1 - 20:
            bw = rng.uniform(10, 22)
            d.rectangle((bx, y0 + 8, bx + bw, y0 + h * 0.15), fill=(250, 248, 240))
            if rng.random() < 0.5:
                d.rectangle((bx + bw * 0.35, y0 + 14, bx + bw * 0.65, y0 + h * 0.12), fill=heads[k])
            bx += bw + 4
        for q in range(4):
            yy = y0 + h * (0.24 + 0.06 * q)
            d.rectangle((x0 + 8, yy, x0 + 8 + rng.uniform(30, 90), yy + 5), fill=(250, 250, 240))
        d.rectangle((x1, y0, x1 + 64, y1), fill=(236, 232, 222))
        for q in range(0, 64, 3):
            d.line((x1 + q, y0, x1 + q, y1), fill=(210, 206, 196))
    arr = np.asarray(img, dtype=np.float64)
    scuff = np.clip(band_noise(rng, (512, 512), 8, 80, 0.5) - 1.6, 0, None) * 0.25
    arr = arr * (1 - scuff[..., None]) + 240 * scuff[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


NEWS_SIZE = (384, 512)


def newspaper(seed=314):
    """A broadsheet page: a heavy masthead of abstract black strokes, a
    headline in thick bars, a halftone picture, six columns of grey lines
    (no words), on newsprint gone a little yellow; folded across the
    middle."""
    rng = np.random.default_rng(seed)
    w, h = NEWS_SIZE
    img = Image.new('RGB', (w, h), (222, 216, 198))
    d = ImageDraw.Draw(img)
    x = 20
    while x < w - 30:
        bw = rng.uniform(14, 26)
        d.rectangle((x, 14, x + bw, 52), fill=(24, 22, 20))
        d.rectangle((x + bw * 0.3, 22, x + bw * 0.6, 44), fill=(222, 216, 198))
        x += bw + 5
    d.line((12, 60, w - 12, 60), fill=(30, 30, 30), width=2)
    d.line((12, 66, w - 12, 66), fill=(30, 30, 30), width=1)
    for row in range(2):
        x = 16
        while x < w - 40:
            bw = rng.uniform(16, 46)
            d.rectangle((x, 76 + row * 30, x + bw, 98 + row * 30), fill=(20, 20, 20))
            x += bw + 9
    px0, py0, px1, py1 = 16, 140, 240, 300
    tone = band_noise(rng, (py1 - py0, px1 - px0), 1, 8, 1.2)
    for yy in range(py0, py1, 4):
        for xx in range(px0, px1, 4):
            r = float(np.clip(1.2 + 0.7 * tone[yy - py0, xx - px0], 0.2, 2.2))
            d.ellipse((xx - r + 2, yy - r + 2, xx + r + 2, yy + r + 2), fill=(30, 30, 30))
    cols = 6
    cw = (w - 24) / cols
    for c in range(cols):
        cx = 12 + c * cw
        yy = 310 if cx < 240 else 140
        while yy < h - 12:
            if rng.random() < 0.06:
                d.rectangle((cx + 3, yy, cx + cw - 6, yy + 6), fill=(40, 40, 40))
                yy += 12
                continue
            ln = cw - 8 if rng.random() > 0.12 else rng.uniform(10, cw - 8)
            d.line((cx + 3, yy, cx + 3 + ln, yy), fill=(110, 108, 100), width=2)
            yy += 5
        if c:
            d.line((cx, 140, cx, h - 12), fill=(150, 146, 136))
    arr = np.asarray(img, dtype=np.float64)
    fold = np.exp(-((np.arange(h) - h / 2) / 3.0) ** 2)[:, None, None]
    arr = arr * (1 - 0.12 * fold)
    yell = np.clip(band_noise(rng, (h, w), 1, 5, 1.0), -1, 2)[..., None]
    arr = arr * (1 + 0.03 * yell) * np.array([1.0, 0.98, 0.93])
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


NOTES_SIZE = (512, 512)
#: notes_atlas.png's pieces of paper: name -> pixel box (top-left origin).
NOTES = {
    'rota': (0, 0, 180, 256),
    'wash_up': (184, 0, 364, 128),
    'note_yellow': (368, 0, 512, 128),
    'postcard': (184, 132, 364, 256),
    'menu': (368, 132, 512, 340),
    'drawing': (0, 260, 180, 400),
    'calendar': (184, 260, 364, 512),
    'list': (0, 404, 120, 512),
    'receipt': (124, 404, 180, 512),
    'note_pink': (368, 344, 512, 512),
}


def notes_atlas(seed=315):
    """The papers pinned to the notice board and held on the fridge: a tea
    rota (a ruled grid of scribbled names and ticks), a PLEASE WASH UP sign
    with a scribbled plea under it, sticky notes, a postcard of a sunny
    bay, a takeaway menu, a child's crayon house, a calendar page, a
    shopping list, a till receipt -- the handwriting all scribble."""
    rng = np.random.default_rng(seed)
    s = 2
    img = Image.new('RGB', (NOTES_SIZE[0] * s, NOTES_SIZE[1] * s), (60, 50, 40))
    d = ImageDraw.Draw(img)

    def S(key):
        return tuple(v * s for v in NOTES[key])
    blue, black, red = (30, 40, 110), (25, 25, 30), (170, 30, 30)
    # tea rota
    x0, y0, x1, y1 = S('rota')
    d.rectangle((x0, y0, x1, y1), fill=(240, 238, 230))
    d.text((x0 + 18, y0 + 12), 'TEA ROTA', font=_font(34, True), fill=black)
    rows, cols = 9, 4
    gx0, gy0, gx1, gy1 = x0 + 14, y0 + 64, x1 - 14, y1 - 20
    for r in range(rows + 1):
        yy = gy0 + (gy1 - gy0) * r / rows
        d.line((gx0, yy, gx1, yy), fill=(60, 60, 70), width=2)
    for c in range(cols + 1):
        xx = gx0 + (gx1 - gx0) * c / cols
        d.line((xx, gy0, xx, gy1), fill=(60, 60, 70), width=2)
    for r in range(rows):
        for c in range(cols):
            cx0 = gx0 + (gx1 - gx0) * c / cols
            cy = gy0 + (gy1 - gy0) * (r + 0.72) / rows
            if c == 0 or rng.random() < 0.6:
                scribble(d, cx0 + 5, cy, (gx1 - gx0) / cols - 12, 9, rng, ink=blue if c else black, pen=2)
            elif rng.random() < 0.5:
                d.line((cx0 + 20, cy - 8, cx0 + 28, cy), fill=red, width=3)
                d.line((cx0 + 28, cy, cx0 + 44, cy - 20), fill=red, width=3)
    # wash-up sign
    x0, y0, x1, y1 = S('wash_up')
    d.rectangle((x0, y0, x1, y1), fill=(246, 242, 228))
    d.rectangle((x0 + 8, y0 + 8, x1 - 8, y1 - 8), outline=red, width=5)
    f = _font(44, True)
    for k, line in enumerate(('PLEASE', 'WASH UP')):
        tw = d.textlength(line, font=f)
        d.text(((x0 + x1) / 2 - tw / 2, y0 + 30 + k * 52), line, font=f, fill=red)
    scribble(d, x0 + 30, y1 - 40, x1 - x0 - 60, 12, rng, ink=blue, pen=3)
    scribble(d, x0 + 50, y1 - 18, x1 - x0 - 100, 10, rng, ink=blue, pen=3)
    # sticky notes
    for key, col in (('note_yellow', (246, 226, 110)), ('note_pink', (240, 170, 180))):
        x0, y0, x1, y1 = S(key)
        d.rectangle((x0, y0, x1, y1), fill=col)
        yy = y0 + 50
        while yy < y1 - 20:
            scribble(d, x0 + 14, yy, x1 - x0 - 28, 16, rng, ink=black if key == 'note_pink' else blue, pen=3)
            yy += 44
    # postcard
    x0, y0, x1, y1 = S('postcard')
    for q in range(10):
        d.rectangle((x0, y0 + (y1 - y0) * q / 20, x1, y0 + (y1 - y0) * (q + 1) / 20),
                    fill=(90 + q * 12, 160 + q * 6, 220))
    d.rectangle((x0, y0 + (y1 - y0) * 0.5, x1, y1), fill=(40, 110, 170))
    d.polygon([(x0, y1), (x0, y0 + (y1 - y0) * 0.4), (x0 + (x1 - x0) * 0.4, y0 + (y1 - y0) * 0.6),
               (x0 + (x1 - x0) * 0.5, y1)], fill=(80, 120, 50))
    d.rectangle((x0, y0 + (y1 - y0) * 0.82, x1, y1), fill=(230, 200, 140))
    d.ellipse((x1 - 90, y0 + 20, x1 - 30, y0 + 80), fill=(255, 230, 120))
    d.rectangle((x0, y0, x1, y1), outline=(250, 250, 250), width=8)
    # takeaway menu
    x0, y0, x1, y1 = S('menu')
    d.rectangle((x0, y0, x1, y1), fill=(250, 240, 200))
    d.rectangle((x0, y0, x1, y0 + 70), fill=(190, 40, 30))
    d.text((x0 + 18, y0 + 16), 'MENU', font=_font(40, True), fill=(250, 230, 120))
    yy = y0 + 96
    while yy < y1 - 20:
        d.line((x0 + 14, yy, x0 + rng.uniform(90, 200), yy), fill=(60, 30, 20), width=3)
        d.line((x1 - 50, yy, x1 - 16, yy), fill=(60, 30, 20), width=3)
        yy += 22
    # child's drawing
    x0, y0, x1, y1 = S('drawing')
    d.rectangle((x0, y0, x1, y1), fill=(244, 244, 236))
    w, h = x1 - x0, y1 - y0
    d.rectangle((x0, y1 - 40, x1, y1), fill=(90, 170, 60))
    d.rectangle((x0 + w * 0.25, y0 + h * 0.4, x0 + w * 0.6, y1 - 40), outline=(200, 40, 40), width=6)
    d.polygon([(x0 + w * 0.2, y0 + h * 0.42), (x0 + w * 0.425, y0 + h * 0.15), (x0 + w * 0.65, y0 + h * 0.42)],
              outline=(60, 60, 200), width=6)
    d.rectangle((x0 + w * 0.38, y0 + h * 0.6, x0 + w * 0.47, y1 - 40), fill=(140, 80, 30))
    d.ellipse((x1 - 90, y0 + 16, x1 - 30, y0 + 76), outline=(240, 190, 20), width=8)
    for k in range(8):
        a = k * math.pi / 4
        d.line((x1 - 60 + 40 * math.cos(a), y0 + 46 + 40 * math.sin(a),
                x1 - 60 + 55 * math.cos(a), y0 + 46 + 55 * math.sin(a)), fill=(240, 190, 20), width=5)
    # calendar
    x0, y0, x1, y1 = S('calendar')
    d.rectangle((x0, y0, x1, y1), fill=(244, 240, 232))
    d.rectangle((x0, y0, x1, y0 + (y1 - y0) * 0.45), fill=(200, 130, 50))
    d.ellipse((x0 + 60, y0 + 40, x0 + 200, y0 + 180), fill=(240, 200, 90))
    d.rectangle((x0 + 20, y0 + 150, x1 - 20, y0 + 210), fill=(120, 60, 30))
    gy0 = y0 + (y1 - y0) * 0.5
    f = _font(20)
    n = 1
    for r in range(5):
        for c in range(7):
            if n > 31:
                break
            xx, yy = x0 + 16 + c * (x1 - x0 - 32) / 7, gy0 + 10 + r * 44
            d.text((xx, yy), str(n), font=f, fill=red if c == 6 else black)
            if rng.random() < 0.12:
                d.ellipse((xx - 6, yy - 4, xx + 30, yy + 26), outline=blue, width=2)
            n += 1
    # shopping list
    x0, y0, x1, y1 = S('list')
    d.rectangle((x0, y0, x1, y1), fill=(242, 242, 236))
    for yy in range(int(y0 + 30), int(y1), 24):
        d.line((x0, yy, x1, yy), fill=(150, 170, 210))
        scribble(d, x0 + 10, yy - 3, x1 - x0 - rng.uniform(30, 90), 9, rng, ink=black, pen=2)
    # receipt
    x0, y0, x1, y1 = S('receipt')
    d.rectangle((x0, y0, x1, y1), fill=(236, 234, 226))
    for yy in range(int(y0 + 14), int(y1 - 10), 10):
        d.line((x0 + 8, yy, x0 + rng.uniform(30, 60), yy), fill=(120, 120, 140), width=3)
        d.line((x1 - 26, yy, x1 - 8, yy), fill=(120, 120, 140), width=3)
    img = img.resize(NOTES_SIZE, Image.LANCZOS)
    arr = np.asarray(img, dtype=np.float64)
    grime = np.clip(band_noise(rng, (512, 512), 2, 12, 1.0) - 0.8, 0, None) * 0.08
    arr = arr * (1 - grime[..., None]) * np.array([1.0, 0.985, 0.95])
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


TINS_SIZE = (512, 512)
#: tins_atlas.png: name -> pixel box.
TINS = {
    'tartan': (0, 0, 256, 256),        # the biscuit tin's side
    'lid': (256, 0, 512, 256),         # the biscuit tin's lid (a round picture)
    'caddy': (0, 256, 256, 384),       # the tea caddy's wrap
    'jar_label': (0, 384, 256, 512),   # the coffee jar's label
}


def tins_atlas(seed=316):
    """The printed tins: a red tartan biscuit tin and its lid's medallion
    of abstract flowers, an orange-and-brown tea caddy band, a plain jar
    label (stripes and a bean shape, no name)."""
    rng = np.random.default_rng(seed)
    img = Image.new('RGB', TINS_SIZE, (180, 140, 90))
    d = ImageDraw.Draw(img)
    x0, y0, x1, y1 = TINS['tartan']
    yy, xx = np.mgrid[0:256, 0:256]
    arr = np.zeros((256, 256, 3))
    arr[:] = (150, 24, 24)
    for (period, off, wdt, col, a) in ((64, 10, 12, (20, 60, 30), 0.7), (64, 40, 4, (230, 200, 60), 0.8),
                                       (32, 22, 3, (20, 20, 40), 0.6)):
        for coord in (xx, yy):
            band = ((coord - off) % period) < wdt
            arr = np.where(band[..., None], arr * (1 - a * 0.6) + np.array(col) * a * 0.6, arr)
    img.paste(Image.fromarray(arr.astype(np.uint8)), (x0, y0))
    x0, y0, x1, y1 = TINS['lid']
    d.rectangle((x0, y0, x1, y1), fill=(150, 24, 24))
    d.ellipse((x0 + 20, y0 + 20, x1 - 20, y1 - 20), fill=(236, 220, 180), outline=(200, 160, 40), width=8)
    for k in range(7):
        a = 2 * math.pi * k / 7
        cx, cy = (x0 + x1) / 2 + 55 * math.cos(a), (y0 + y1) / 2 + 55 * math.sin(a)
        for q in range(6):
            b = a + q * math.pi / 3
            d.ellipse((cx + 14 * math.cos(b) - 9, cy + 14 * math.sin(b) - 9,
                       cx + 14 * math.cos(b) + 9, cy + 14 * math.sin(b) + 9),
                      fill=[(220, 80, 40), (230, 170, 40), (140, 40, 60)][k % 3])
        d.ellipse((cx - 6, cy - 6, cx + 6, cy + 6), fill=(80, 40, 20))
    d.ellipse(((x0 + x1) / 2 - 22, (y0 + y1) / 2 - 22, (x0 + x1) / 2 + 22, (y0 + y1) / 2 + 22), fill=(200, 160, 40))
    x0, y0, x1, y1 = TINS['caddy']
    d.rectangle((x0, y0, x1, y1), fill=(220, 110, 30))
    d.rectangle((x0, y0, x1, y0 + 16), fill=(70, 36, 16))
    d.rectangle((x0, y1 - 16, x1, y1), fill=(70, 36, 16))
    for k in range(6):
        cx, cy = x0 + 22 + k * 43, (y0 + y1) / 2
        for q in range(8):
            b = q * math.pi / 4
            d.ellipse((cx + 14 * math.cos(b) - 8, cy + 14 * math.sin(b) - 8,
                       cx + 14 * math.cos(b) + 8, cy + 14 * math.sin(b) + 8), fill=(246, 230, 190))
        d.ellipse((cx - 8, cy - 8, cx + 8, cy + 8), fill=(110, 50, 20))
    x0, y0, x1, y1 = TINS['jar_label']
    d.rectangle((x0, y0, x1, y1), fill=(236, 222, 190))
    d.rectangle((x0, y0 + 10, x1, y0 + 30), fill=(120, 60, 24))
    d.rectangle((x0, y1 - 30, x1, y1 - 10), fill=(120, 60, 24))
    for cx in (64, 192):
        cy = (y0 + y1) / 2
        d.ellipse((x0 + cx - 26, cy - 18, x0 + cx + 26, cy + 18), fill=(90, 46, 20))
        d.arc((x0 + cx - 20, cy - 14, x0 + cx + 20, cy + 14), 200, 340, fill=(200, 150, 90), width=3)
    arr = np.asarray(img, dtype=np.float64)
    scr = np.clip(band_noise(rng, (512, 512), 10, 100, 0.4) - 2.0, 0, None) * 0.4
    arr = arr * (1 - scr[..., None]) + 200 * scr[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


DIAL_SIZE = (512, 128)


def radio_dial(seed=317):
    """The radio's tuning scale: cream glass, graduations and band numbers
    (URW Gothic), coloured band markers."""
    rng = np.random.default_rng(seed)
    w, h = DIAL_SIZE
    img = Image.new('RGB', (w, h), (232, 222, 190))
    d = ImageDraw.Draw(img)
    f = _font(14)
    col = (40, 40, 40)
    for b, y in enumerate((22, 62, 100)):
        d.line((20, y, w - 20, y), fill=col, width=1)
        for k in range(41):
            x = 20 + (w - 40) * k / 40
            d.line((x, y - (6 if k % 5 == 0 else 3), x, y), fill=col, width=1)
            if k % 5 == 0:
                d.text((x - 8, y + 2), str([55, 88, 150][b] + k * [3, 1, 8][b]), font=f, fill=col)
    for k, c in enumerate(((180, 40, 30), (40, 90, 150), (60, 120, 60))):
        d.rectangle((2, 10 + k * 40, 14, 34 + k * 40), fill=c)
    arr = np.asarray(img, dtype=np.float64) * (1 + 0.02 * band_noise(rng, (h, w), 2, 20, 0.5))[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


def splash_tiles(size=512, seed=318):
    """Glazed splashback tiles, 15 cm, four by four in a repeat: each tile a
    quarter circle in brown, orange and cream, turned so they meet in
    rings; grout lines; a little grime along the grout."""
    rng = np.random.default_rng(seed)
    n = size
    t = n // 4
    out = np.zeros((n, n, 3))
    yy, xx = np.mgrid[0:t, 0:t].astype(np.float64)
    for i in range(4):
        for j in range(4):
            cx, cy = [(t, t), (0, t), (t, 0), (0, 0)][(i % 2) + 2 * (j % 2)]
            r = (np.hypot(xx - cx, yy - cy) / t)[..., None]
            col = np.where(r < 0.45, srgb((92, 48, 22)),
                           np.where(r < 0.75, srgb((214, 112, 30)),
                                    np.where(r < 0.85, srgb((240, 200, 120)), srgb((236, 226, 200)))))
            glaze = 1 + 0.04 * rng.normal() + 0.03 * band_noise(rng, (t, t), 1, 4, 1.0)
            out[j * t:(j + 1) * t, i * t:(i + 1) * t] = col * glaze[..., None]
    y, x = np.mgrid[0:n, 0:n]
    g = np.minimum(np.minimum(x % t, t - 1 - (x % t)), np.minimum(y % t, t - 1 - (y % t)))
    out = np.where((g < 2)[..., None], srgb((150, 140, 120)), out)
    grime = np.clip(1 - g / 8.0, 0, 1) * 0.25 * np.clip(band_noise(rng, (n, n), 2, 10, 1.0) + 0.5, 0, 1)
    out = out * (1 - grime[..., None])
    return _img(out)


VEND_HEAD = (512, 128)
VEND_PANEL = (256, 512)


def vending_header(seed=319):
    """The machine's lit header: 1970s stripes swinging across in yellow,
    orange, rust and brown, SNACKS in URW Gothic, lit from behind."""
    w, h = VEND_HEAD
    s = 2
    img = Image.new('RGB', (w * s, h * s), (250, 236, 200))
    d = ImageDraw.Draw(img)
    for k, col in enumerate([(240, 190, 40), (232, 120, 30), (190, 70, 30), (100, 50, 24)]):
        pts = [(w * s * q / 40, h * s * (0.55 + 0.1 * k) + 30 * math.sin(q * 0.25 + 1.2)) for q in range(41)]
        pts += [(w * s, h * s), (0, h * s)]
        d.polygon(pts, fill=col)
    f = _font(110, True)
    tw = d.textlength('SNACKS', font=f)
    d.text((w * s * 0.5 - tw / 2 + 4, 14), 'SNACKS', font=f, fill=(100, 50, 24))
    d.text((w * s * 0.5 - tw / 2, 10), 'SNACKS', font=f, fill=(210, 90, 24))
    return img.resize((w, h), Image.LANCZOS)


def vending_panel(seed=320):
    """The selection panel: INSERT COINS, a column of six selection windows
    (a letter and a price each), COIN RETURN -- URW Gothic on cream."""
    rng = np.random.default_rng(seed)
    w, h = VEND_PANEL
    s = 2
    img = Image.new('RGB', (w * s, h * s), (228, 218, 196))
    d = ImageDraw.Draw(img)
    fb, fs, fh = _font(44, True), _font(26), _font(34, True)
    d.rectangle((20, 20, w * s - 20, 110), fill=(100, 50, 24))
    for k, line in enumerate(('INSERT', 'COINS')):
        tw = d.textlength(line, font=fh)
        d.text((w * s / 2 - tw / 2, 26 + k * 40), line, font=fh, fill=(250, 220, 140))
    for k in range(6):
        y0 = 140 + k * 100
        d.rounded_rectangle((30, y0, w * s - 30, y0 + 84), 10, fill=(250, 238, 200), outline=(120, 70, 30), width=4)
        d.text((48, y0 + 14), 'ABCDEF'[k], font=fb, fill=(190, 70, 30))
        d.text((w * s - 150, y0 + 26), '%dp' % (6 + 2 * k), font=fs, fill=(60, 40, 30))
    tw = d.textlength('COIN RETURN', font=fs)
    d.text((w * s / 2 - tw / 2, h * s - 90), 'COIN RETURN', font=fs, fill=(60, 40, 30))
    img = img.resize((w, h), Image.LANCZOS)
    arr = np.asarray(img, dtype=np.float64) * (1 + 0.02 * band_noise(rng, (h, w), 2, 40, 0.5))[..., None]
    return Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))


# --- the room: wallpaper and carpet ------------------------------------------------

def _ovals(size, rng):
    """The oval wallpaper's colour (linear), before ageing."""
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    out = np.empty((n, n, 3))
    out[:] = srgb((54, 31, 18))
    out = out * (1 + 0.04 * band_noise(rng, (n, n), 3, 30, 0.6))[..., None]
    a, b = n * 0.215, n * 0.16                  # the outer oval's half sizes
    centres = [(n * 0.25, n * 0.25), (n * 0.75, n * 0.25), (n * 0.0, n * 0.75), (n * 0.5, n * 0.75)]
    # (scale, offset up-and-right in outer half sizes, colour)
    layers = [(1.0, 0.0, (232, 184, 42)), (0.80, 0.11, (222, 118, 30)), (0.60, 0.22, (168, 68, 28)),
              (0.38, 0.34, (62, 32, 16))]
    for sc, off, col in layers:
        mx, my = rng.uniform(-1.5, 1.5), rng.uniform(-1.5, 1.5)   # misregistration
        cover = np.zeros((n, n))
        rim = np.zeros((n, n))
        for cx, cy in centres:
            for dx in (-n, 0, n):
                for dy in (-n, 0, n):
                    px = (x - (cx + dx + off * a * 0.55 + mx)) / (a * sc)
                    py = (y - (cy + dy - off * b * 0.75 + my)) / (b * sc)
                    r = np.sqrt(px * px + py * py)
                    px_r = (1.0 - r) * b * sc            # pixels inside the edge
                    cover = np.maximum(cover, np.clip(px_r / 1.2, 0, 1))
                    rim = np.maximum(rim, np.clip(1 - np.abs(px_r - 3.0) / 1.5, 0, 1))
        ink = srgb(col) * (1 + 0.06 * band_noise(rng, (n, n), 20, 200, 0.2))[..., None]
        out = out * (1 - cover[..., None]) + ink * cover[..., None]
        # a thin dark key line just inside each band's edge
        out = out * (1 - 0.35 * rim[..., None])
    grain = band_noise(rng, (n, n), n / 6, n / 2, 0.0)
    fibres = np.repeat(band_noise(rng, (n // 4, n), 30, 300, 0.4), 4, axis=0)[:n]
    return out * (1 + 0.035 * grain + 0.02 * fibres)[..., None]


def wallpaper_ovals(size=1024, seed=321):
    """Break-room wallpaper: staggered rows of big nested ovals -- yellow,
    orange, rust and a dark brown core, each inner oval shifted up and to
    the right so they look like eyes -- on dark chocolate brown; a surface
    print a touch misregistered, on grained paper. Tiles both ways."""
    return _img(_ovals(size, np.random.default_rng(seed)))


def wallpaper_ovals_aged(size=1024, seed=321):
    """The same paper years on: faded, yellowed and smoke-browned, rubbed
    pale low down, and a seam (the tile's left edge and middle) lifting,
    its edge pale where it curls, one corner peeling back."""
    out = _ovals(size, np.random.default_rng(seed))
    lum = out.mean(axis=2, keepdims=True)
    out = (out * 0.8 + lum * 0.2) * np.array([1.0, 0.95, 0.82]) * 0.92 + srgb((60, 45, 25)) * 0.06
    r2 = np.random.default_rng(seed + 7)
    stain = np.clip(band_noise(r2, (size, size), 1, 6, 1.2), -1, 2)
    out = out * (1 - 0.06 * stain)[..., None]
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    for _ in range(6):
        cx, cy = r2.uniform(0, n), r2.uniform(n * 0.55, n)
        ln, ht = r2.uniform(40, 140), r2.uniform(4, 10)
        dx = (x - cx + n / 2) % n - n / 2
        dy = (y - cy + n / 2) % n - n / 2
        m = np.exp(-(dx / ln) ** 2 - (dy / ht) ** 2) * r2.uniform(0.15, 0.3)
        out = out * (1 - m[..., None]) + srgb((150, 130, 110)) * m[..., None]
    for sx in (0, n // 2):
        dx = (x - sx + n / 2) % n - n / 2
        edge = np.exp(-(dx / 1.2) ** 2)
        shadow = np.exp(-((dx - 3) / 2.5) ** 2) * 0.35
        lift = 0.5 + 0.5 * np.clip(band_noise(r2, (n, 1), 1, 6, 1.0), -1, 1)
        out = out * (1 - (shadow * lift)[..., None]) + srgb((200, 186, 160)) * (edge * lift * 0.6)[..., None]
    py0 = n * 0.12
    reach = 60 - np.abs(y - py0) * 0.8
    tri = (x >= n / 2) & (x - n / 2 < reach)
    back = srgb((214, 200, 170)) * (0.8 + 0.2 * np.clip((x - n / 2) / 60, 0, 1))[..., None]
    shade = (x >= n / 2) & (x - n / 2 < reach + 10) & ~tri & (np.abs(y - py0) < 85)
    out = np.where(shade[..., None], out * 0.55, out)
    out = np.where(tri[..., None], back, out)
    return _img(out)


def _carpet(size, rng):
    """Maroon loop pile: rows of loops, offset row to row, a heather of
    reds and plums in the yarn."""
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    pitch = n / 128.0
    row = np.floor(y / pitch)
    loop_x = (x / pitch + 0.5 * (row % 2)) % 1.0
    loop_y = (y / pitch) % 1.0
    loop = np.clip(1 - ((loop_x - 0.5) ** 2 * 3.2 + (loop_y - 0.5) ** 2 * 2.6), 0, 1)
    heather = band_noise(rng, (n, n), n / 8, n / 2, 0.0)
    cloud = band_noise(rng, (n, n), 1, 8, 1.0)
    t = np.clip(0.5 + 0.35 * heather, 0, 1)[..., None]
    col = srgb((112, 24, 34)) * (1 - t) + srgb((84, 22, 46)) * t
    v = 0.55 + 0.55 * loop + 0.06 * cloud
    return col * v[..., None], loop


def carpet_maroon(size=512, seed=322):
    """Maroon looped carpet, the break room's (tiles both ways)."""
    return _img(_carpet(size, np.random.default_rng(seed))[0])


def carpet_maroon_worn(size=512, seed=322):
    """The same carpet where people walk: down the middle of the tile (along
    v) the loops crushed flat, paler and greyed with trodden-in dirt, a few
    dark spots; at its left and right edges it is the plain carpet, so it
    sits beside carpet_maroon.png."""
    out, loop = _carpet(size, np.random.default_rng(seed))
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    r2 = np.random.default_rng(seed + 5)
    wobble = band_noise(r2, (n, 1), 1, 4, 1.0)[:, 0][:, None] * n * 0.05
    path = np.exp(-((x - n / 2 - wobble) / (n * 0.2)) ** 4)
    path = path * (0.75 + 0.25 * np.clip(band_noise(r2, (n, n), 2, 16, 1.0), -1, 1))
    flat = out.mean(axis=2, keepdims=True)
    worn = out * (1 - 0.25 * loop[..., None]) * 0.9 + flat * 0.25 + srgb((70, 55, 45)) * 0.12
    out = out * (1 - path[..., None]) + worn * path[..., None]
    spots = np.clip(band_noise(r2, (n, n), 10, 40, 0.5) - 2.6, 0, None) * path
    return _img(out * (1 - np.clip(spots, 0, 0.6))[..., None])


#: Pictures the models wear: file -> maker (packed beside the models).
MODEL_TEXTURES = {
    'velour_lime.png': velour_lime, 'wood_dark.png': wood_dark, 'wood_teak.png': wood_teak,
    'laminate_wood.png': laminate_wood, 'laminate_mustard.png': laminate_mustard,
    'laminate_cream.png': laminate_cream, 'cork.png': cork, 'crochet_ripple.png': crochet_ripple,
    'floral_print.png': floral_print, 'tea_towel.png': tea_towel, 'radio_grille.png': radio_grille,
    'lp_sleeves.png': lp_sleeves, 'magazines.png': magazines, 'newspaper.png': newspaper,
    'notes_atlas.png': notes_atlas, 'tins_atlas.png': tins_atlas, 'radio_dial.png': radio_dial,
    'splash_tiles.png': splash_tiles, 'vending_header.png': vending_header,
    'vending_panel.png': vending_panel,
}

#: The room's textures: file -> maker (packed under assets/textures/1970s/).
ROOM_TEXTURES = {
    'wallpaper_ovals.png': wallpaper_ovals, 'wallpaper_ovals_aged.png': wallpaper_ovals_aged,
    'carpet_maroon.png': carpet_maroon, 'carpet_maroon_worn.png': carpet_maroon_worn,
}

#: HD maps for the pictures: (roughness, its range, height strength, detail,
#: parallax, metal); pictures not here are baked with emission off or as
#: printed paper.
MAP_PARAMS = {
    'wallpaper_ovals': (0.82, 0.06, 0.25, 0.6, 0.2, 0.0),
    'wallpaper_ovals_aged': (0.85, 0.08, 0.35, 0.6, 0.3, 0.0),
    'carpet_maroon': (0.95, 0.04, 1.4, 0.9, 1.5, 0.0),
    'carpet_maroon_worn': (0.93, 0.05, 1.1, 0.9, 1.2, 0.0),
    'velour_lime': (0.78, 0.10, 0.5, 0.9, 0.0, 0.0),
    'wood_dark': (0.38, 0.12, 0.4, 0.7, 0.0, 0.0),
    'wood_teak': (0.42, 0.12, 0.4, 0.7, 0.0, 0.0),
    'laminate_wood': (0.30, 0.10, 0.15, 0.6, 0.0, 0.0),
    'laminate_mustard': (0.30, 0.06, 0.1, 0.5, 0.0, 0.0),
    'laminate_cream': (0.30, 0.06, 0.1, 0.5, 0.0, 0.0),
    'cork': (0.92, 0.05, 0.9, 0.8, 0.0, 0.0),
    'crochet_ripple': (0.97, 0.03, 1.6, 0.9, 0.0, 0.0),
    'floral_print': (0.90, 0.04, 0.3, 0.8, 0.0, 0.0),
    'tea_towel': (0.96, 0.03, 0.4, 0.8, 0.0, 0.0),
    'radio_grille': (0.85, 0.05, 0.5, 0.8, 0.0, 0.0),
    'splash_tiles': (0.12, 0.05, 0.6, 0.5, 0.0, 0.0),
    'lp_sleeves': (0.62, 0.05, 0.1, 0.4, 0.0, 0.0),
    'magazines': (0.35, 0.05, 0.05, 0.3, 0.0, 0.0),
    'newspaper': (0.95, 0.03, 0.1, 0.4, 0.0, 0.0),
    'notes_atlas': (0.92, 0.03, 0.1, 0.4, 0.0, 0.0),
    'tins_atlas': (0.25, 0.05, 0.1, 0.4, 0.0, 0.3),
    'radio_dial': (0.10, 0.02, 0.0, 0.2, 0.0, 0.0),
    'vending_header': (0.15, 0.02, 0.0, 0.2, 0.0, 0.0),
    'vending_panel': (0.15, 0.02, 0.0, 0.2, 0.0, 0.0),
}
#: Extra sidecar settings: the vending machine's panels glow from within.
MAP_EXTRA = {'vending_header': {'emission_threshold': -1.0, 'emission': 1.2},
             'vending_panel': {'emission_threshold': -1.0, 'emission': 0.8}}


# --- shapes -------------------------------------------------------------------------

def bx(material, lo, hi, r=0.4, rounds=2):
    """A small rounded box, light on triangles."""
    return box(material, lo, hi, r, rounds=rounds)


def auto_uv(mesh, tile):
    """Texture coordinates for *mesh* by box projection, *tile* cm a repeat:
    each vertex takes the plane its normal faces most; v runs along the
    mesh's longest side where that lies in the plane (wood grain runs
    along a rail, up a leg), and each mesh starts at its own place in the
    picture so like parts do not match."""
    v, n = mesh.v, mesh.n
    ext = v.max(axis=0) - v.min(axis=0)
    grain = int(np.argmax(ext))
    ax = np.argmax(np.abs(n), axis=1)
    uv = np.zeros((len(v), 2))
    for a in range(3):
        sel = ax == a
        p, q = [i for i in range(3) if i != a]
        if grain in (p, q):
            vaxis = grain
            uaxis = q if grain == p else p
        else:
            uaxis, vaxis = p, q
        uv[sel] = v[sel][:, [uaxis, vaxis]] / tile
    c = v.mean(axis=0)
    off = np.modf(np.abs(np.sin(c @ np.array([12.9898, 78.233, 37.719]) + np.array([0.0, 1.7])) * 43758.5453))[0]
    mesh.uv = uv + off
    return mesh


def uv_surface(material, P, UV, flip=False):
    """A one-sided sheet through the grid *P* (nu, nv, 3) with texture
    coordinates *UV* (nu, nv, 2)."""
    P = np.asarray(P, dtype=np.float64)
    nu, nv = P.shape[:2]
    N = _grid_normals(P) * (-1.0 if flip else 1.0)
    mesh = wind_by_normals(Mesh(material, P.reshape(-1, 3), N.reshape(-1, 3), _grid_faces(nu, nv)))
    mesh.uv = np.asarray(UV, dtype=np.float64).reshape(-1, 2)
    return mesh


def uv_sheet(material, P, UV, thickness, back=None, edge=None):
    """A thin cloth or card through the grid *P*: two faces *thickness*
    apart (the back in *back*, else the same) wearing *UV*, and a square
    edge round it (in *edge*)."""
    P = np.asarray(P, dtype=np.float64)
    UV = np.asarray(UV, dtype=np.float64)
    nu, nv = P.shape[:2]
    N = _grid_normals(P)
    h = thickness / 2.0
    faces = _grid_faces(nu, nv)
    top = wind_by_normals(Mesh(material, (P + N * h).reshape(-1, 3), N.reshape(-1, 3), faces))
    bottom = wind_by_normals(Mesh(back or material, (P - N * h).reshape(-1, 3), -N.reshape(-1, 3), faces))
    top.uv = bottom.uv = UV.reshape(-1, 2)
    loop = ([(i, 0) for i in range(nu)] + [(nu - 1, j) for j in range(1, nv)]
            + [(i, nv - 1) for i in range(nu - 2, -1, -1)] + [(0, j) for j in range(nv - 2, 0, -1)])
    verts, norms, uvs = [], [], []
    for (i, j) in loop:
        ii = 1 if i == 0 else (nu - 2 if i == nu - 1 else i)
        jj = 1 if j == 0 else (nv - 2 if j == nv - 1 else j)
        b = P[i, j] - P[ii, jj]
        b = b - N[i, j] * np.dot(b, N[i, j])
        b = _unit(b) if np.linalg.norm(b) > 1e-9 else N[i, j]
        for s in (1.0, -1.0):
            verts.append(P[i, j] + N[i, j] * h * s)
            norms.append(b)
            uvs.append(UV[i, j])
    count = len(loop)
    rim_faces = []
    for q in range(count):
        q1 = (q + 1) % count
        a, b2, c, d = 2 * q, 2 * q1, 2 * q1 + 1, 2 * q + 1
        rim_faces += [(a, b2, c), (a, c, d)]
    rim = wind_by_normals(Mesh(edge or material, verts, norms, rim_faces))
    rim.uv = np.array(uvs)
    return [top, bottom, rim]


def textured_wrap(material, centre, radius, y0, y1, uv, segments=32, a0=0.0, a1=360.0):
    """The side of a cylinder (axis up through *centre*'s x, z) from *y0*
    to *y1* wearing the texture rectangle *uv* once round."""
    (u0, v0), (u1, v1) = uv
    t = np.radians(np.linspace(a0, a1, segments + 1))
    P = np.zeros((segments + 1, 2, 3))
    UV = np.zeros((segments + 1, 2, 2))
    for i, a in enumerate(t):
        for j, y in enumerate((y0, y1)):
            P[i, j] = (centre[0] + radius * math.sin(a), y, centre[2] + radius * math.cos(a))
            UV[i, j] = (u0 + (u1 - u0) * i / segments, v0 + (v1 - v0) * j)
    mesh = uv_surface(material, P, UV)
    out = P[:, 0] - np.array([centre[0], P[0, 0, 1], centre[2]])
    if np.dot(mesh.n[0], out[0]) < 0:
        mesh.n = -mesh.n
        mesh = wind_by_normals(mesh)
    return mesh


def textured_disc_uv(material, centre, radius, uv, segments=40, normal=(0.0, 1.0, 0.0)):
    """A flat round face facing up (+Y) wearing the texture rectangle *uv*."""
    (u0, v0), (u1, v1) = uv
    verts, uvs = [np.asarray(centre, dtype=np.float64)], [((u0 + u1) / 2, (v0 + v1) / 2)]
    for k in range(segments):
        t = 2 * math.pi * k / segments
        verts.append(np.asarray(centre) + (radius * math.cos(t), 0.0, -radius * math.sin(t)))
        uvs.append((u0 + (u1 - u0) * (0.5 + 0.5 * math.cos(t)), v0 + (v1 - v0) * (0.5 + 0.5 * math.sin(t))))
    faces = [(0, 1 + k, 1 + (k + 1) % segments) for k in range(segments)]
    mesh = wind_by_normals(Mesh(material, verts, np.repeat(np.asarray(normal, dtype=np.float64)[None, :],
                                                            len(verts), 0), faces))
    mesh.uv = np.array(uvs)
    return mesh


def paper(material, cell, atlas, width, curl=0.0, lift=0.0, steps=(6, 8), back='paper_white', seed=0):
    """A sheet of paper *width* cm wide wearing the atlas *cell* (its height
    follows the cell), in the XY plane facing +Z with its middle at the
    origin: *curl* lifts its bottom edge towards +Z, *lift* one top
    corner; a hair thick, its back plain."""
    x0, y0, x1, y1 = cell
    height = width * (y1 - y0) / (x1 - x0)
    nu, nv = steps[0] + 1, steps[1] + 1
    (u0, v0), (u1, v1) = cell_uv(cell, atlas)
    P = np.zeros((nu, nv, 3))
    UV = np.zeros((nu, nv, 2))
    rng = np.random.default_rng(seed)
    wav = rng.uniform(0, 6.28)
    for i in range(nu):
        a = i / (nu - 1.0)
        for j in range(nv):
            b = j / (nv - 1.0)
            z = curl * (1 - b) ** 3 + lift * (a ** 3) * (b ** 3) + 0.08 * math.sin(a * 5 + b * 3 + wav)
            P[i, j] = ((a - 0.5) * width, (b - 0.5) * height, z)
            UV[i, j] = (u0 + (u1 - u0) * a, v0 + (v1 - v0) * b)
    return uv_sheet(material, P, UV, 0.06, back=back, edge=back)


def tub(material, hw, hd, r, profile, steps=5):
    """The inside of a rounded-rectangle bowl (a sink): rings of the
    rounded rectangle *hw* x *hd* (corner *r*) brought in by *inset* at
    each (inset, y) of *profile*, top to bottom, then a flat floor; faces
    look into the bowl."""
    rings = []
    for inset, y in profile:
        loop = rounded_loop(hw - inset, hd - inset, max(r - inset, 0.5), steps)
        rings.append([(x, y, z) for x, z in loop])
    count = min(len(rr) for rr in rings)
    rings = [rr[:count] for rr in rings]
    P = np.array(rings).transpose(1, 0, 2)
    P = np.concatenate([P, P[:1]], axis=0)
    out = surface(material, P)
    mesh = out[0]
    # Faces look in (towards the bowl's middle line).
    mid = np.array([0.0, np.mean([y for _, y in profile]), 0.0])
    if np.mean(np.einsum('ij,ij->i', mesh.n, mid - mesh.v)) < 0:
        mesh.n = -mesh.n
        wind_by_normals(mesh)
    floor_y = profile[-1][1]
    loop = rings[-1]
    verts = [(0.0, floor_y, 0.0)] + list(loop)
    faces = [(0, 1 + k, 1 + (k + 1) % len(loop)) for k in range(len(loop))]
    floor = wind_by_normals(Mesh(material, verts, [(0.0, 1.0, 0.0)] * len(verts), faces))
    return [mesh, floor]


def loop_tube(material, path, radius, segments=8):
    """A round tube along the closed *path*."""
    return sweep(material, path, circle(radius, segments), up=(0.0, 1.0, 0.0), closed=True)


def cushion(material, w, d, h, r=3.5, sag=1.5, seed=0, piping=True, pipe='same', rounds=4, inner=8,
            creases=0.35, slump=0.6, bulge=1.0):
    """A boxed, piped seat cushion *w* x *d*, *h* thick: its bottom on y 0,
    centred, its front edge to +Z. The top sags where people sit (forward
    of the middle), creases run across it, the sides bulge and the whole
    slumps a little to one side; a piping cord runs round the top and
    bottom seams and is bent with it."""
    rng = np.random.default_rng(seed)
    ph = [rng.uniform(0, 6.28) for _ in range(6)]
    base = box(material, (-w / 2, 0.0, -d / 2), (w / 2, h, d / 2), r, puff=bulge, rounds=rounds, inner=inner)
    lean = rng.uniform(-1.0, 1.0)

    def shape(v):
        v = v.copy()
        x, y, z = v[:, 0], v[:, 1], v[:, 2]
        top = np.clip(y / h, 0, 1) ** 1.5
        dip = np.exp(-((x / (w * 0.32)) ** 2) - ((z - d * 0.12) / (d * 0.38)) ** 2)
        wrinkle = (np.sin(z * 0.45 + ph[0] + 0.15 * np.sin(x * 0.2 + ph[1])) * 0.6
                   + np.sin(z * 0.9 + x * 0.12 + ph[2]) * 0.4)
        wrinkle *= np.exp(-((z - d * 0.38) / (d * 0.22)) ** 2) + 0.35
        y2 = y - sag * dip * top + creases * wrinkle * top * (1 - np.abs(2 * x / w) ** 4)
        x2 = x + slump * lean * top * (1 - (2 * z / d) ** 2)
        # the front roll: worn rounder, sitting a little lower
        front = np.clip((z - d * 0.35) / (d * 0.15), 0, 1)
        y2 = y2 - 0.5 * front * top
        v[:, 0], v[:, 1] = x2, y2
        return v
    parts = [deform(base, shape)]
    if piping:
        c = r * (1 - math.cos(math.radians(45)))
        for y in (h - c, c):
            loop = rounded_loop(w / 2 - c, d / 2 - c, r - c + 0.01, 6)
            pts = []
            for i in range(len(loop)):
                p, q = loop[i], loop[(i + 1) % len(loop)]
                seg = math.hypot(q[0] - p[0], q[1] - p[1])
                k = max(int(seg / 3.0), 1)
                for t in range(k):
                    pts.append((p[0] + (q[0] - p[0]) * t / k, y, p[1] + (q[1] - p[1]) * t / k))
            path = shape(np.array([(x, yy, z) for x, yy, z in pts]))
            parts += loop_tube(material if pipe == 'same' else pipe, path, 0.6, 8)
    return parts


def turned_leg(material, top, centre=(0.0, 0.0, 0.0), scale=1.0):
    """A turned leg from the floor up to *top*: a small foot, a long taper,
    a bead and a collar under a plain top."""
    s = scale
    prof = [(0, 0.0), (1.5 * s, 0.0), (1.75 * s, 0.4), (1.6 * s, 1.2), (1.75 * s, 1.8), (2.05 * s, top * 0.55),
            (2.5 * s, top * 0.62), (2.75 * s, top * 0.66), (2.5 * s, top * 0.70), (2.1 * s, top * 0.73),
            (2.3 * s, top * 0.78), (2.55 * s, top * 0.80), (2.55 * s, top), (0, top)]
    return lathe(material, prof, 20, smooth=40.0, centre=centre)


def coil(material, centre, radius, length, turns, wire=0.25, axis=2):
    """A wire helix along +*axis* from *centre*."""
    count = int(turns * 10) + 1
    t = np.linspace(0, turns * 2 * math.pi, count)
    pts = np.zeros((count, 3))
    a, b = [i for i in range(3) if i != axis]
    pts[:, axis] = np.linspace(0, length, count)
    pts[:, a] = radius * np.cos(t)
    pts[:, b] = radius * np.sin(t)
    return tube(material, pts + np.asarray(centre), wire, 5, caps=False)


# --- cloth --------------------------------------------------------------------------

def heightfield(parts, lo, hi, res=1.0):
    """The top surface of *parts* seen from above over x, z in [*lo*,
    *hi*]: the highest point of any triangle in each *res* cell (0 where
    there is none), closed up and softened a little."""
    nx = int(math.ceil((hi[0] - lo[0]) / res)) + 1
    nz = int(math.ceil((hi[1] - lo[1]) / res)) + 1
    H = np.zeros((nz, nx))
    rng = np.random.default_rng(5)
    for mesh in flatten(parts):
        if not len(mesh.f):
            continue
        T = mesh.v[mesh.f]
        area = 0.5 * np.linalg.norm(np.cross(T[:, 1] - T[:, 0], T[:, 2] - T[:, 0]), axis=1)
        count = np.clip(np.ceil(area / (res * res * 0.25)).astype(int), 3, 400)
        idx = np.repeat(np.arange(len(T)), count)
        a, b = rng.random(len(idx)), rng.random(len(idx))
        flip = a + b > 1
        a[flip], b[flip] = 1 - a[flip], 1 - b[flip]
        pts = T[idx, 0] + (T[idx, 1] - T[idx, 0]) * a[:, None] + (T[idx, 2] - T[idx, 0]) * b[:, None]
        pts = np.vstack([pts, mesh.v])
        ix = np.round((pts[:, 0] - lo[0]) / res).astype(int)
        iz = np.round((pts[:, 2] - lo[1]) / res).astype(int)
        ok = (ix >= 0) & (ix < nx) & (iz >= 0) & (iz < nz)
        np.maximum.at(H, (iz[ok], ix[ok]), pts[ok, 1])
    # close pinholes, then soften
    pad = np.pad(H, 1, mode='edge')
    stack = [pad[1 + dz:1 + dz + nz, 1 + dx:1 + dx + nx] for dz in (-1, 0, 1) for dx in (-1, 0, 1)]
    H = np.max(stack, axis=0)
    pad = np.pad(H, 1, mode='edge')
    H = sum(pad[1 + dz:1 + dz + nz, 1 + dx:1 + dx + nx] for dz in (-1, 0, 1) for dx in (-1, 0, 1)) / 9.0
    return H, lo, res


def _sample_h(field, x, z):
    H, lo, res = field
    fx = np.clip((x - lo[0]) / res, 0, H.shape[1] - 1.001)
    fz = np.clip((z - lo[1]) / res, 0, H.shape[0] - 1.001)
    i, j = np.floor(fz).astype(int), np.floor(fx).astype(int)
    tz, tx = fz - i, fx - j
    return (H[i, j] * (1 - tx) * (1 - tz) + H[i, j + 1] * tx * (1 - tz)
            + H[i + 1, j] * (1 - tx) * tz + H[i + 1, j + 1] * tx * tz)


def drape(P0, field, steps=500, gap=0.9, seed=0, iterations=12):
    """Let the cloth grid *P0* (nu, nv, 3) fall onto the height field and
    settle: position-based dynamics with stretch, shear and bend
    constraints, a floor at the height field (plus *gap*), and friction
    where it touches."""
    rng = np.random.default_rng(seed)
    nu, nv = P0.shape[:2]
    idx = np.arange(nu * nv).reshape(nu, nv)
    pairs, stiff = [], []
    for (di, dj, k) in ((1, 0, 1.0), (0, 1, 1.0), (1, 1, 0.6), (1, -1, 0.6), (2, 0, 0.15), (0, 2, 0.15)):
        a = idx[max(0, -di):nu - max(0, di), max(0, -dj):nv - max(0, dj)]
        b = idx[max(0, -di) + di:nu - max(0, di) + di, max(0, -dj) + dj:nv - max(0, dj) + dj]
        pairs.append(np.stack([a.ravel(), b.ravel()], 1))
        stiff.append(np.full(a.size, k))
    pairs = np.vstack(pairs)
    stiff = np.concatenate(stiff)
    X = P0.reshape(-1, 3).copy()
    rest = np.linalg.norm(X[pairs[:, 0]] - X[pairs[:, 1]], axis=1)
    X += rng.normal(0, 0.3, X.shape) * np.array([1, 0, 1])
    prev = X.copy()
    both = np.concatenate([pairs[:, 0], pairs[:, 1]])
    cnt = np.maximum(np.bincount(both, minlength=len(X)), 1).astype(np.float64)
    g = np.array([0.0, -0.06, 0.0])
    for step in range(steps):
        vel = (X - prev) * 0.985
        prev = X.copy()
        X = X + vel + g
        for _ in range(iterations):
            d = X[pairs[:, 1]] - X[pairs[:, 0]]
            ln = np.linalg.norm(d, axis=1)
            corr = ((ln - rest) / np.maximum(ln, 1e-9) * 0.5 * stiff)[:, None] * d
            acc = np.stack([np.bincount(both, np.concatenate([corr[:, k], -corr[:, k]]), len(X))
                            for k in range(3)], 1)
            X = X + acc / cnt[:, None] * 1.6
            floor = _sample_h(field, X[:, 0], X[:, 2]) + gap
            # A point that would go into the side of something is held
            # where it was across, not thrown up on top of it.
            wall = X[:, 1] < floor - 3.0
            X[wall, 0] = prev[wall, 0]
            X[wall, 2] = prev[wall, 2]
            floor[wall] = _sample_h(field, X[wall, 0], X[wall, 2]) + gap
            below = X[:, 1] < floor
            X[below, 1] = floor[below]
            # friction: what touches keeps most of its place
            X[below, 0] = prev[below, 0] * 0.7 + X[below, 0] * 0.3
            X[below, 2] = prev[below, 2] * 0.7 + X[below, 2] * 0.3
        floor = _sample_h(field, X[:, 0], X[:, 2]) + gap
        touch = X[:, 1] <= floor + 0.05
        prev[touch, 1] = X[touch, 1]
        step_v = X - prev
        speed = np.linalg.norm(step_v, axis=1)
        fast = speed > 3.0
        prev[fast] = X[fast] - step_v[fast] * (3.0 / speed[fast])[:, None]
    return X.reshape(nu, nv, 3)


# --- the sofa and its kin ---------------------------------------------------------

def _rake_z(zb, y):
    """Where the sofa's raked back posts are at height *y*."""
    return zb - 0.6 - max(y - 36.0, 0.0) / 48.0 * 8.0


def _sofa(seats):
    """The lime sofa's parts (and where its seats are): a dark-stained frame
    -- turned legs, square posts, a slatted side under each flat wooden
    arm, raked back posts with a top rail and slats -- holding boxy piped
    lime velour cushions, the seats sagging where people sit, the backs
    slumped and creased."""
    cw = 77.0 if seats > 1 else 66.0
    gap = 0.6
    win = seats * cw + (seats - 1) * gap
    xa = win / 2.0 + 4.0
    W = 'wood_dark'
    zf, zb = 33.0, -34.0
    parts = []
    for sx in (-1.0, 1.0):
        x = sx * xa
        parts += [turned_leg(W, 24.0, (x, 0.0, zf)),
                  box(W, (x - 2.7, 23.6, zf - 2.7), (x + 2.7, 35.0, zf + 2.7), 0.6, rounds=2),
                  box(W, (x - 2.2, 34.6, zf - 2.2), (x + 2.2, 57.0, zf + 2.2), 0.9, rounds=2),
                  turned_leg(W, 24.0, (x, 0.0, zb))]
        ys = [24.0, 36.0, 50.0, 64.0, 76.0, 86.0]
        path = [(x, y, _rake_z(zb, y) if y > 24.0 else zb) for y in ys]
        parts += sweep(W, path, rrect(2.4, 2.6, 0.9, 2), up=(1.0, 0.0, 0.0), caps=True)
        # the arm: a flat rail, rounded, its back end let into the post
        parts.append(box(W, (x - 3.4, 56.4, _rake_z(zb, 58.0) - 1.0), (x + 3.4, 61.0, zf + 4.5), 2.0, rounds=3))
        parts.append(box(W, (x - 1.9, 25.0, zb + 2.0), (x + 1.9, 35.0, zf - 2.0), 0.6, rounds=2))
        parts.append(box(W, (x - 1.3, 8.5, zb + 2.0), (x + 1.3, 11.5, zf - 2.0), 0.5, rounds=2))
        for z in np.linspace(zb + 8.0, zf - 8.0, 5):
            parts.append(box(W, (x - 1.0, 34.6, z - 1.7), (x + 1.0, 56.8, z + 1.7), 0.5, rounds=2))
    parts += [box(W, (-xa + 2.0, 25.0, zf - 2.2), (xa - 2.0, 34.0, zf + 2.2), 0.8, rounds=3),
              box(W, (-xa + 2.0, 25.0, zb - 2.0), (xa - 2.0, 34.0, zb + 2.2), 0.8, rounds=3),
              box('recess_dark', (-xa + 2.0, 29.0, zb + 2.0), (xa - 2.0, 31.6, zf - 2.0), 0.4, rounds=1)]
    # webbing straps across the seat frame, seen in the gap under the cushions
    for k in range(seats * 3):
        xx = -win / 2.0 + (k + 0.5) * win / (seats * 3)
        parts.append(box('foam_grey', (xx - 2.5, 31.4, zb + 1.0), (xx + 2.5, 32.2, zf - 1.0), 0.2, rounds=1))
    # back rails and slats, raked with the posts
    rake = math.degrees(math.atan2(8.0, 48.0))
    for y, h in ((80.5, 3.4), (42.0, 2.6)):
        rail = box(W, (-xa, -h, -1.8), (xa, h, 1.8), 1.1, rounds=3)
        parts.append(xf(rail, rot('x', -rake), offset=(0.0, y, _rake_z(zb, y) - 0.4)))
    for xx in np.linspace(-win / 2.0 + 10.0, win / 2.0 - 10.0, 2 * seats + 1):
        slat = box(W, (xx - 2.2, -17.0, -0.8), (xx + 2.2, 17.0, 0.8), 0.5, rounds=2)
        parts.append(xf(slat, rot('x', -rake), offset=(0.0, 61.0, _rake_z(zb, 61.0) - 0.6)))
    seats_at = []
    for k in range(seats):
        xc = -win / 2.0 + cw / 2.0 + k * (cw + gap)
        seat = cushion('velour_lime', cw, 67.0, 13.0, r=3.6, sag=1.8 + 0.5 * k, seed=11 + k)
        parts += xfs(seat, offset=(xc, 31.8, 2.6))
        back = cushion('velour_lime', cw - 1.5, 40.0, 13.0, r=4.0, sag=2.2, seed=21 + k, creases=0.5, slump=1.2)
        parts += xfs(back, rot('x', 78.0 + 2.5 * k), offset=(xc, 65.0, _rake_z(zb, 65.0) + 1.6))
        seats_at.append(xc)
    return parts, seats_at, xa


def sofa_lime():
    """Two-seat sofa, about 170 cm wide and 87 high: lime velour box
    cushions with piped seams, sagging and creased with use, on a
    dark-stained wooden frame with slatted arms and turned legs. Faces +Z."""
    return _sofa(2)[0]


def armchair_lime():
    """The sofa's armchair, about 82 cm wide: one seat and one back
    cushion. Faces +Z."""
    return _sofa(1)[0]


def _ripple_sheet(width, length, nu, nv, origin, yaw, height):
    """A flat ripple blanket *width* x *length* above the floor at *height*,
    its zigzag ends cut to points, turned *yaw* degrees about Y round
    *origin*; and its texture coordinates (the stripes run along it)."""
    P = np.zeros((nu, nv, 3))
    UV = np.zeros((nu, nv, 2))
    period = width / 4.0
    m = rot('y', yaw)
    for i in range(nu):
        x = -width / 2.0 + width * i / (nu - 1.0)
        tri = abs(((x / period) % 1.0) - 0.5) * 2.0
        for j in range(nv):
            z = -length / 2.0 + length * j / (nv - 1.0)
            if j == 0:
                z += 2.5 * tri
            elif j == nv - 1:
                z -= 2.5 * (1.0 - tri)
            P[i, j] = m @ np.array([x, 0.0, z]) + np.array([origin[0], height, origin[1]])
            UV[i, j] = ((x + width / 2.0) / 40.0, (z + length / 2.0) / 40.0)
    return P, UV


def crochet_throw_draped(parts, centre, yaw=12.0, size=(100.0, 150.0), seed=3):
    """A ripple crochet blanket dropped over *parts* (its middle above
    *centre* (x, z)) and left where it fell."""
    lo = (centre[0] - 110.0, centre[1] - 110.0)
    hi = (centre[0] + 110.0, centre[1] + 110.0)
    field = heightfield(parts, lo, hi, 1.0)
    nu, nv = 30, 44
    P, UV = _ripple_sheet(size[0], size[1], nu, nv, centre, yaw, 112.0)
    P = drape(P, field, steps=420, gap=1.0, seed=seed)
    # A little lumpiness: yarn is not a sheet of rubber.
    rng = np.random.default_rng(seed)
    P[..., 1] += rng.normal(0, 0.15, P.shape[:2])
    return uv_sheet('crochet', P, UV, 0.9)


def sofa_lime_throw():
    """The sofa as it is used: a ripple crochet blanket in brown, rust,
    pink and mustard thrown over its left back and arm, folded where it
    fell, and the floral cushion leaning in the right-hand corner. Faces
    +Z."""
    parts, seats_at, xa = _sofa(2)
    pillow = floral_cushion()
    pillow = xfs(pillow, rot('y', -28.0) @ rot('x', -10.0), offset=(xa - 24.0, 43.0, -12.0))
    throw = crochet_throw_draped(parts + pillow, (-xa * 0.55, -26.0), yaw=14.0)
    return parts + pillow + throw


def floral_cushion():
    """A square scatter cushion, 42 cm, plump in the middle and thin at its
    corners, in a 1970s floral cotton (orange, white and brown flowers),
    piped round its seam. It stands on its bottom edge leaning back 15
    degrees, centred, facing +Z."""
    n = 19
    hw = hh = 21.0
    T = 7.5
    rng = np.random.default_rng(42)
    ph = rng.uniform(0, 6.28, 4)
    parts = []
    seam = None
    for side in (1.0, -1.0):
        P = np.zeros((n, n, 3))
        UV = np.zeros((n, n, 2))
        for i in range(n):
            u = -1.0 + 2.0 * i / (n - 1.0)
            for j in range(n):
                v = -1.0 + 2.0 * j / (n - 1.0)
                x = u * hw * (1.0 - 0.07 * (1.0 - v * v))
                y = v * hh * (1.0 - 0.07 * (1.0 - u * u))
                puff = max((1.0 - u * u) * (1.0 - v * v), 0.0) ** 0.55
                z = side * T * puff * (1.0 + 0.04 * math.sin(3 * u + ph[0]) * math.sin(4 * v + ph[1]))
                # a dent where it was leant on, and a crease from a corner
                z -= side * 1.0 * math.exp(-((u - 0.2) ** 2 + (v - 0.1) ** 2) / 0.15) * puff
                z += side * 0.35 * math.sin(10 * (u + v) + ph[2]) * puff * math.exp(-((u - v) ** 2) / 0.1)
                P[i, j] = (x, y, z)
                UV[i, j] = ((u + 1.0) * 0.55, (v + 1.0) * 0.55)
        mesh = uv_surface('floral', P, UV)
        if np.mean(mesh.n[:, 2]) * side < 0:
            mesh.n = -mesh.n
            wind_by_normals(mesh)
        parts.append(mesh)
        if seam is None:
            seam = np.array([P[i, 0] for i in range(n)] + [P[n - 1, j] for j in range(1, n)]
                            + [P[i, n - 1] for i in range(n - 2, -1, -1)] + [P[0, j] for j in range(n - 2, 0, -1)])
    parts += sweep('cord_brown', seam, circle(0.65, 8), up=(0.0, 0.0, 1.0), closed=True)
    parts = xfs(parts, rot('x', -15.0))
    low = min(p.v[:, 1].min() for p in parts)
    return xfs(parts, offset=(0.0, -low, 0.0))


def crochet_throw_folded():
    """The ripple crochet blanket folded on its own, about 46 x 34 cm and 8
    high: four layers folded over and over, the stripes showing round the
    folds, a little rumpled. Lies flat, centred."""
    width, depth, layers = 46.0, 34.0, 5
    pitch = 2.3
    rf = pitch / 2.0
    path = []
    for k in range(layers):
        y = 0.6 + k * pitch
        zs = np.linspace(-depth / 2.0 + rf, depth / 2.0 - rf, 14)
        if k % 2:
            zs = zs[::-1]
        path += [(y, z) for z in zs]
        if k < layers - 1:
            end = 1.0 if k % 2 == 0 else -1.0
            zc = end * (depth / 2.0 - rf)
            for a in np.linspace(-90.0, 90.0, 8)[1:-1]:
                path.append((y + rf + rf * math.sin(math.radians(a)), zc + end * rf * math.cos(math.radians(a)) * 1.6))
    path = np.array(path)
    seg = np.linalg.norm(np.diff(path, axis=0), axis=1)
    s = np.concatenate([[0.0], np.cumsum(seg)])
    nu = 24
    rng = np.random.default_rng(9)
    ph = rng.uniform(0, 6.28, 6)
    P = np.zeros((nu, len(path), 3))
    UV = np.zeros((nu, len(path), 2))
    for i in range(nu):
        x = -width / 2.0 + width * i / (nu - 1.0)
        for j, (y, z) in enumerate(path):
            layer = min(int((y - 0.6) / pitch + 0.5), layers - 1)
            bump = 0.25 * math.sin(x * 0.25 + ph[layer % 6] + z * 0.1) + 0.2 * math.sin(z * 0.3 + ph[(layer + 2) % 6])
            if layer == layers - 1:
                bump += 0.5 * math.exp(-((x - 6.0) ** 2 + (z + 4.0) ** 2) / 60.0)
            edge = abs(x) / (width / 2.0)
            P[i, j] = (x * (1.0 + 0.015 * math.sin(y + ph[1])), y + bump * (0.6 + 0.4 * edge), z)
            UV[i, j] = ((x + width / 2.0) / 40.0, s[j] / 40.0)
    return settle(uv_sheet('crochet', P, UV, 1.4))


# --- tables, the record rack, cafe seating ------------------------------------------

def slab(top, edge, hw, hd, r, y0, y1, tile, band=1.2, grain_x=True):
    """A flat rounded-rectangle top *hw* x *hd* (half sizes, corner *r*)
    from *y0* to *y1*: a face of *top* mapped flat (its grain along x,
    *tile* cm a repeat) in a rounded lipping of *edge* all round; centred."""
    loop = rrect(hw - band * 0.6, hd - band * 0.6, max(r - band * 0.6, 0.5), 6)
    yc = (y0 + y1) / 2.0
    th = (y1 - y0) / 2.0
    verts = [(0.0, y1, 0.0)] + [(x, y1, z) for x, z in loop]
    faces = [(0, 1 + k, 1 + (k + 1) % len(loop)) for k in range(len(loop))]
    face = wind_by_normals(Mesh(top, verts, [(0.0, 1.0, 0.0)] * len(verts), faces))
    V = np.array(verts)
    face.uv = (V[:, [2, 0]] if grain_x else V[:, [0, 2]]) / tile
    under = Mesh(edge, [(x, y0 + 0.05, z) for x, y, z in verts], [(0.0, -1.0, 0.0)] * len(verts),
                 [(a, c, b) for a, b, c in faces])
    under = wind_by_normals(under)
    path = [(x, yc, z) for x, z in rounded_loop(hw - band, hd - band, max(r - band, 0.5), 6)]
    lip = sweep(edge, path, rrect(band, th, min(band, th) * 0.8, 3), up=(0.0, 1.0, 0.0), closed=True)
    return [face, under] + lip


def mug(material, fill=0.6, drink='coffee', stain=True, handle_at=0.0, r=4.1, h=9.5):
    """A straight 1970s mug, *r* round and *h* tall, its handle towards
    angle *handle_at* (degrees from +Z): glazed inside and out, *fill* of
    it *drink*, a tea line above that."""
    t = 0.45
    parts = [lathe(material, [(0, 0.0), (r - 0.8, 0.0), (r - 0.4, 0.15), (r, 0.9), (r, h - 0.3), (r - 0.1, h),
                              (r - t + 0.05, h), (r - t, h - 0.4), (r - t, 1.2), (r - t - 0.8, 0.8), (0, 0.8)],
                   24, smooth=40.0)]
    if fill > 0:
        level = 0.8 + (h - 1.2) * fill
        parts.append(lathe(drink, [(0, 0.9), (r - t - 0.02, 0.9), (r - t - 0.02, level), (0, level)], 20))
        if stain:
            parts.append(lathe('tea_stain', [(r - t - 0.03, level), (r - t - 0.03, min(level + 0.6, h - 0.5))], 20))
    a = math.radians(handle_at)
    d = np.array([math.sin(a), 0.0, math.cos(a)])
    hp = [np.array([0.0, y, 0.0]) + d * (r - 0.1 + o) for y, o in
          ((h - 1.8, 0.0), (h - 1.4, 1.8), (h - 3.0, 3.1), (h * 0.5, 3.2), (2.6, 2.4), (2.0, 0.0))]
    hp = bezier(hp[0], hp[1] + (0, 0.5, 0), hp[3] + (0, 2.0, 0) + d * 0.6, hp[5], 12)
    parts += sweep(material, hp, squircle(0.55, 0.9, 3.0, 10), up=np.repeat(
        np.cross(d, (0.0, 1.0, 0.0))[None, :], len(hp), 0), caps=True)
    return parts


def teaspoon(at, yaw, tilt=0.0):
    """A stainless teaspoon lying from *at* along *yaw* degrees."""
    parts = tube('stainless', [(0.0, 0.0, 0.0), (5.0, 0.1, 0.0), (9.5, 0.35, 0.0)],
                 np.array([0.22, 0.28, 0.32]), 6)
    bowl = sphere('stainless', (12.0, 0.45, 0.0), 1.0, 6, 10)
    bowl.v = (bowl.v - (12.0, 0.45, 0.0)) * (1.7, 0.35, 1.1) + (12.0, 0.45, 0.0)
    parts.append(bowl)
    return xfs(parts, rot('y', yaw) @ rot('z', tilt), offset=at)


def cigarette_butt(at, yaw, length=3.2, bent=False):
    """A stubbed-out cigarette: a filter and a stub of paper, maybe
    crushed into a bend, ash dark at the end."""
    parts = [cylinder('cig_filter', (0.0, 0.0, 0.0), 1.6, 0.4, 8, axis=0)]
    if bent:
        stub = cylinder('paper_white', (0.0, 0.0, 0.0), length - 1.6, 0.4, 8, axis=0)
        parts.append(xf(stub, rot('z', 35.0), offset=(1.6, 0.0, 0.0)))
        tip = (1.6 + (length - 1.6) * math.cos(math.radians(35.0)), (length - 1.6) * math.sin(math.radians(35.0)))
        parts.append(sphere('ash_black', (tip[0], tip[1], 0.0), 0.42, 4, 8))
    else:
        parts.append(cylinder('paper_white', (1.6, 0.0, 0.0), length - 1.6, 0.4, 8, axis=0))
        parts.append(cylinder('ash_black', (length, 0.0, 0.0), 0.1, 0.38, 8, axis=0))
    return xfs(parts, rot('y', yaw), offset=at)


def ashtray(at):
    """A round amber glass ashtray with four stubbed-out butts, ash and a
    stray one on the rim."""
    r = 7.2
    parts = [lathe('glass_amber', [(0, 0.0), (r - 0.6, 0.0), (r, 0.6), (r, 2.6), (r - 0.3, 3.2), (r - 1.6, 3.2),
                                   (r - 2.2, 2.8), (r - 2.6, 1.3), (0, 1.1)], 32, smooth=35.0)]
    for k in range(3):
        a = 2 * math.pi * k / 3 + 0.4
        notch = box('recess_dark', (-0.5, 2.6, -0.6), (0.5, 3.3, 0.6), 0.2, rounds=1)
        parts.append(xf(notch, rot('y', math.degrees(a)), offset=((r - 0.8) * math.sin(a), 0.0, (r - 0.8) * math.cos(a))))
    ash = sphere('ash_grey', (0.0, 1.0, 0.0), 2.6, 5, 10)
    ash.v[:, 1] = 1.0 + (ash.v[:, 1] - 1.0) * 0.25
    parts.append(ash)
    rng = np.random.default_rng(77)
    for k in range(4):
        a = rng.uniform(0, 360)
        parts += cigarette_butt((math.sin(math.radians(a)) * 2.0, 1.75, math.cos(math.radians(a)) * 2.0),
                                a + 90 + rng.uniform(-30, 30), rng.uniform(2.6, 3.6), bent=k % 2 == 1)
    parts += cigarette_butt((r - 1.2, 3.5, -1.0), 200.0, 4.6)
    return xfs(parts, offset=at)


def coffee_table(clutter=False):
    """A low coffee table, 110 x 55 cm and 42 high: a wood-effect laminate
    top with rounded corners in a dark lipping, a slim apron, four splayed
    tapered legs with brass shoes, a magazine shelf below. With *clutter*,
    the break room's: magazines fanned out, a folded newspaper, an amber
    ashtray of butts, two mugs (one with a ring beside it), a teaspoon, a
    biro. Centred, long side along X."""
    W = 'wood_dark'
    parts = slab('laminate_wood', W, 55.0, 27.5, 7.0, 38.6, 41.6, 120.0)
    parts += [box(W, (-45.0, 34.0, 19.2), (45.0, 38.8, 21.0), 0.4, rounds=2),
              box(W, (-45.0, 34.0, -21.0), (45.0, 38.8, -19.2), 0.4, rounds=2),
              box(W, (-46.0, 34.0, -19.5), (-44.2, 38.8, 19.5), 0.4, rounds=2),
              box(W, (44.2, 34.0, -19.5), (46.0, 38.8, 19.5), 0.4, rounds=2)]
    parts += slab('laminate_wood', W, 44.0, 18.5, 3.0, 12.0, 13.6, 120.0, band=0.8)
    for sx in (-1.0, 1.0):
        parts.append(box(W, (sx * 47.0 - 1.0, 10.4, -21.6), (sx * 47.0 + 1.0, 12.6, 21.6), 0.4, rounds=2))
        for sz in (-1.0, 1.0):
            top = np.array([sx * 45.0, 38.8, sz * 20.0])
            foot = np.array([sx * 48.5, 0.0, sz * 23.0])
            path = [top + (foot - top) * f for f in (0.0, 0.33, 0.66, 1.0)]
            sc = [(2.3, 2.3), (2.0, 2.0), (1.7, 1.7), (1.35, 1.35)]
            parts += sweep(W, path, rrect(1.0, 1.0, 0.35, 2), up=(1.0, 0.0, 0.0), scale=sc, caps=True)
            shoe = foot + (top - foot) * (3.2 / 38.8)
            parts += tube('brass', [foot + (0.0, 0.05, 0.0), shoe], 1.45, 10)
    if not clutter:
        return settle(parts)
    y = 41.6
    rng = np.random.default_rng(1978)
    for k, (dx, dz, yaw, curl) in enumerate(((-30.0, -4.0, 12.0, 0.0), (-24.0, 3.0, 34.0, 0.0),
                                             (-33.0, 6.0, -9.0, 1.4))):
        mag = paper('magazine', mag_cell(k), MAG_SIZE, 21.0, curl=curl, lift=0.4, back='paper_white', seed=k)
        body = box('paper_white', (-10.4, -14.0, -0.55), (10.4, 14.0, -0.05), 0.15, rounds=1)
        mag = xfs(mag + [body], rot('y', yaw) @ rot('x', -90.0), offset=(dx, y + 0.6 + 0.62 * k, dz))
        parts += mag
    news = paper('newspaper', (0, 0) + NEWS_SIZE, NEWS_SIZE, 29.0, curl=1.6, lift=2.0, seed=7)
    under = paper('paper_white', (0, 0) + NEWS_SIZE, NEWS_SIZE, 29.0, curl=0.8, seed=8)
    parts += xfs(news, rot('y', 98.0) @ rot('x', -90.0), offset=(20.0, y + 0.55, -5.0))
    parts += xfs(under, rot('y', 96.0) @ rot('x', -90.0), offset=(20.3, y + 0.2, -5.2))
    parts += ashtray((6.0, y, 13.0))
    parts += xfs(mug('ceramic_brown', fill=0.55, handle_at=110.0), offset=(32.0, y, 15.0))
    parts += xfs(mug('ceramic_mustard', fill=0.15, drink='coffee_milky', handle_at=250.0), offset=(-4.0, y, -15.0))
    parts.append(lathe('tea_stain', [(4.0, y + 0.01), (4.5, y + 0.01), (4.5, y + 0.05), (4.0, y + 0.05)], 24,
                       centre=(-14.0, 0.0, -10.0)))
    parts += teaspoon((26.0, y + 0.3, 20.0), 160.0)
    parts += tube('plastic_blue', [(-12.0, y + 0.45, 18.0), (1.5, y + 0.45, 21.0)], 0.42, 6)
    parts.append(cylinder('plastic_white', (1.5, y + 0.45, 21.0), 0.8, 0.43, 6, axis=0))
    del rng
    return settle(parts)


def coffee_table_clutter():
    return coffee_table(True)


def _sleeve(k, back_k):
    """An LP sleeve standing in the YZ plane, its bottom edge on y 0: card
    edges, the picture front (+X) and another on its back."""
    s = 31.4
    parts = [box('paper_kraft', (-0.16, 0.0, -s / 2), (0.16, s, s / 2), 0.1, rounds=1),
             textured_quad('lp_sleeve', (0.17, 0.0, s / 2), (0, 0, -s), (0, s, 0), cell_uv(lp_cell(k), LP_SIZE)),
             textured_quad('lp_sleeve', (-0.17, 0.0, -s / 2), (0, 0, s), (0, s, 0), cell_uv(lp_cell(back_k), LP_SIZE))]
    return parts


def record_rack():
    """A wire-and-wood record rack, about 44 x 30 cm: a teak base on little
    turned feet, ladder ends with a carrying rail, chrome wire hoops
    standing across it, and nine LP sleeves in the slots leaning this way
    and that, one record half out of its sleeve. The sleeves face +Z (the
    rack is browsed from the front); centred."""
    T = 'wood_teak'
    parts = [box(T, (-22.0, 3.0, -15.0), (22.0, 6.5, 15.0), 0.8, rounds=2)]
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            parts.append(lathe('wood_dark', [(0, 0.0), (1.2, 0.0), (1.6, 1.4), (1.3, 3.1), (0, 3.1)], 12,
                               centre=(sx * 19.0, 0.0, sz * 12.0)))
        x = sx * 21.0
        for sz in (-1.0, 1.0):
            parts.append(box(T, (x - 1.0, 6.0, sz * 13.0 - 1.0), (x + 1.0, 30.0, sz * 13.0 + 1.0), 0.4, rounds=2))
        parts.append(box(T, (x - 1.2, 29.0, -15.5), (x + 1.2, 32.0, 15.5), 1.0, rounds=3))
        for y in (12.0, 20.0):
            parts += tube('wire_chrome', [(x, y, -12.0), (x, y, 12.0)], 0.25, 6)
    xs = np.linspace(-18.0, 18.0, 8)
    for x in xs:
        hoop = np.vstack([bezier((x, 6.4, 12.0), (x, 15.0, 12.0), (x, 22.0, 12.0), (x, 24.0, 10.0), 6),
                          bezier((x, 24.0, 10.0), (x, 25.2, 4.0), (x, 25.2, -4.0), (x, 24.0, -10.0), 8)[1:],
                          bezier((x, 24.0, -10.0), (x, 22.0, -12.0), (x, 15.0, -12.0), (x, 6.4, -12.0), 6)[1:]])
        parts += tube('wire_chrome', hoop, 0.25, 6)
    for z in (-12.0, 12.0):
        parts += tube('wire_chrome', [(-20.0, 8.0, z), (20.0, 8.0, z)], 0.22, 6)
    slots = (xs[:-1] + xs[1:]) / 2.0
    rng = np.random.default_rng(33)
    k = 0
    for i, x in enumerate(slots):
        count = 2 if i in (1, 4) else 1
        for c in range(count):
            lean = rng.uniform(-8.0, 8.0) if count == 1 else (-6.0 + 9.0 * c)
            off = -0.9 + 1.8 * c if count == 2 else 0.0
            sl = _sleeve(k % 16, (k + 9) % 16)
            lift = 0.0
            if k == 5:
                lift = 0.0
                disc = [cylinder('vinyl_black', (-0.05, 0.0, 0.0), 0.1, 15.0, 48, axis=0),
                        cylinder('paper_white', (-0.08, 0.0, 0.0), 0.16, 4.6, 24, axis=0),
                        cylinder('plastic_red', (-0.09, 0.0, 0.0), 0.18, 4.5, 24, axis=0)]
                sl += xfs(disc, offset=(0.0, 15.7 + 11.0, 1.5))
            parts += xfs(sl, rot('z', lean), offset=(x + off, 6.5 + lift, rng.uniform(-0.8, 0.8)))
            k += 1
    return xfs(parts, rot('y', 90.0))


def cafe_table():
    """A round cafe table, 70 cm across and 72 high: an oatmeal flecked
    laminate top in a satin aluminium edge band, on a chrome column and a
    low domed chrome base. Centred."""
    parts = [textured_disc_uv('laminate_cream', (0.0, 72.05, 0.0), 34.7, ((0.0, 0.0), (70 / 60.0, 70 / 60.0)), 48),
             lathe('aluminium_satin', [(33.8, 69.6), (35.0, 69.6), (35.4, 70.1), (35.4, 71.9), (35.0, 72.3),
                                       (34.5, 72.2), (34.5, 72.0)], 64, smooth=40.0),
             lathe('wood_end', [(0, 69.5), (34.0, 69.5), (34.0, 69.9), (0, 69.9)], 32),
             cylinder('chrome', (0.0, 6.0, 0.0), 63.6, 3.8, 24),
             lathe('chrome', [(0, 64.0), (4.6, 64.0), (5.0, 65.0), (10.0, 68.6), (10.0, 69.5), (0, 69.5)], 24),
             lathe('rubber_black', [(0, 0.0), (23.6, 0.0), (23.6, 0.5), (0, 0.5)], 40),
             lathe('chrome', [(0, 0.4), (24.0, 0.4), (24.4, 1.0), (23.2, 2.0), (13.0, 3.8), (6.0, 5.6), (4.4, 7.6),
                              (0, 7.6)], 48, smooth=35.0)]
    for k in range(4):
        arm = box('steel_dark', (-1.0, 67.6, 3.0), (1.0, 69.5, 26.0), 0.3, rounds=2)
        parts.append(xf(arm, rot('y', 45.0 + 90.0 * k)))
    return parts


def stacking_chair(shell='shell_orange'):
    """A stacking side chair: one moulded polypropylene shell -- a waterfall
    front, a dished seat, a back curving round the sitter -- on a chrome
    tube frame (a hoop down each side) with black glides. Faces +Z."""
    segs = [bezier((0.0, 39.0, 21.5), (0.0, 43.5, 22.6), (0.0, 45.3, 20.5), (0.0, 45.4, 16.0), 7),
            bezier((0.0, 45.4, 16.0), (0.0, 45.0, 6.0), (0.0, 44.4, -8.0), (0.0, 45.6, -15.0), 9),
            bezier((0.0, 45.6, -15.0), (0.0, 46.8, -21.0), (0.0, 50.0, -22.2), (0.0, 55.0, -22.0), 7),
            bezier((0.0, 55.0, -22.0), (0.0, 64.0, -22.0), (0.0, 74.0, -23.4), (0.0, 81.0, -26.0), 9)]
    path = np.vstack([segs[0]] + [s[1:] for s in segs[1:]])
    nu = 19
    P = np.zeros((nu, len(path), 3))
    for j, (_, y, z) in enumerate(path):
        back = float(np.clip((y - 50.0) / 8.0, 0, 1))
        seat = 1.0 - back
        hw = 22.0 - 1.0 * back - 2.5 * max((y - 70.0) / 11.0, 0.0)
        for i in range(nu):
            u = -1.0 + 2.0 * i / (nu - 1.0)
            P[i, j] = (u * hw, y + 1.6 * u * u * seat, z + 3.4 * u * u * back)
    parts = shell_patch(shell, P, 0.9, rim_steps=3)
    for sx in (-1.0, 1.0):
        leg = np.vstack([bezier((sx * 21.5, 0.6, 21.0), (sx * 21.0, 20.0, 20.0), (sx * 20.2, 36.0, 18.6),
                                (sx * 20.0, 38.6, 15.0), 10),
                         np.linspace((sx * 20.0, 38.6, 15.0), (sx * 20.0, 38.6, -12.0), 6)[1:],
                         bezier((sx * 20.0, 38.6, -12.0), (sx * 20.0, 38.6, -16.5), (sx * 20.5, 34.0, -19.0),
                                (sx * 21.5, 0.6, -22.0), 10)[1:]])
        parts += tube('chrome', leg, 1.0, 10)
        for z in (21.0, -22.0):
            parts.append(cylinder('plastic_black', (sx * 21.5, 0.0, z), 1.1, 1.2, 12))
        for z in (11.0, -9.0):
            parts.append(box('plastic_black', (sx * 20.0 - 1.4, 39.4, z - 1.6), (sx * 20.0 + 1.4, 44.6, z + 1.6),
                             0.4, rounds=2))
    return parts


# --- the kitchenette ----------------------------------------------------------------

def _door(x0, x1, y0, y1, z, handle='top', ajar=0.0, hinge='left'):
    """A teak-effect cupboard door facing +Z from *z*: a slab with a
    raised moulding inset round it and a chunky brown bakelite D handle
    (along its top, bottom or upright by its opening edge); *ajar*
    degrees open on its *hinge* side."""
    T = 'wood_teak'
    parts = [box(T, (x0, y0, z), (x1, y1, z + 1.9), 0.5, rounds=2)]
    inset = 4.0
    loop = rounded_loop((x1 - x0) / 2.0 - inset, (y1 - y0) / 2.0 - inset, 1.5, 3)
    xc, yc = (x0 + x1) / 2.0, (y0 + y1) / 2.0
    path = [(xc + a, yc + b, z + 1.95) for a, b in loop]
    parts += sweep(T, path, rrect(0.7, 0.45, 0.3, 2), up=(0.0, 0.0, 1.0), closed=True)
    zf = z + 1.9
    if handle in ('top', 'bottom'):
        hy = y1 - 5.0 if handle == 'top' else y0 + 5.0
        hx0, hx1 = xc - 7.0, xc + 7.0
        parts += [box('bakelite_brown', (hx0, hy - 1.3, zf + 2.0), (hx1, hy + 1.3, zf + 3.4), 0.6, rounds=2),
                  box('bakelite_brown', (hx0, hy - 1.1, zf - 0.1), (hx0 + 1.6, hy + 1.1, zf + 2.4), 0.4, rounds=2),
                  box('bakelite_brown', (hx1 - 1.6, hy - 1.1, zf - 0.1), (hx1, hy + 1.1, zf + 2.4), 0.4, rounds=2)]
    elif handle == 'side':
        hx = x1 - 4.5 if hinge == 'left' else x0 + 4.5
        parts += [box('bakelite_brown', (hx - 1.3, yc - 7.0, zf + 2.0), (hx + 1.3, yc + 7.0, zf + 3.4), 0.6, rounds=2),
                  box('bakelite_brown', (hx - 1.1, yc - 7.0, zf - 0.1), (hx + 1.1, yc - 5.4, zf + 2.4), 0.4, rounds=2),
                  box('bakelite_brown', (hx - 1.1, yc + 5.4, zf - 0.1), (hx + 1.1, yc + 7.0, zf + 2.4), 0.4, rounds=2)]
    if ajar:
        px = x0 if hinge == 'left' else x1
        sign = -1.0 if hinge == 'left' else 1.0
        parts = xfs(parts, rot('y', sign * ajar), pivot=(px, 0.0, z))
    return parts


def electric_kettle(at, cable_to=None):
    """A chrome dome electric kettle on black feet: a domed body, a black
    lid knob, a black bakelite handle arching over, a spout; its cable
    trailing back to *cable_to*."""
    body = lathe('chrome', [(0, 0.8), (9.6, 0.8), (10.6, 2.0), (10.9, 5.0), (10.3, 9.0), (8.6, 13.0), (6.4, 15.6),
                            (5.6, 16.4), (5.6, 17.0), (0, 17.0)], 28, smooth=50.0)
    parts = [body,
             lathe('bakelite_brown', [(0, 0.0), (9.8, 0.0), (10.2, 0.9), (0, 0.9)], 28),
             lathe('plastic_black', [(0, 16.8), (5.2, 16.8), (5.0, 17.6), (2.0, 18.4), (1.6, 19.8), (2.2, 20.6),
                                     (0, 21.2)], 20, smooth=50.0)]
    sp = bezier((0.0, 6.0, 9.0), (0.0, 8.0, 13.0), (0.0, 12.0, 14.5), (0.0, 14.5, 17.0), 8)
    parts += sweep('chrome', sp, circle(1.0, 10), scale=np.linspace(1.9, 0.9, 8), caps=True,
                   up=(1.0, 0.0, 0.0))
    hp = bezier((0.0, 13.0, -6.5), (0.0, 25.0, -5.0), (0.0, 25.0, 5.0), (0.0, 14.0, 6.0), 14)
    parts += sweep('bakelite_brown', hp, squircle(0.9, 1.3, 3.0, 12), up=(1.0, 0.0, 0.0), caps=True)
    parts.append(box('plastic_black', (-1.8, 2.5, -11.6), (1.8, 6.0, -10.0), 0.5, rounds=2))
    parts = xfs(parts, rot('y', -30.0), offset=at)
    if cable_to is not None:
        start = np.asarray(at) + rot('y', -30.0) @ np.array([0.0, 4.0, -11.6])
        end = np.asarray(cable_to)
        mid = (start + end) / 2.0
        parts += tube('cable_white', bezier(start, start + (0, -3.5, -4.0), (mid[0], at[1] + 0.4, end[2] + 4.0),
                                            end, 18), 0.35, 6)
    return parts


def coffee_machine(at):
    """A filter coffee machine: a brown plastic base with a hotplate, a
    tower at the back holding the water tank under a hood that carries the
    filter, a lit switch; its glass jug on the hotplate, half full of
    dark coffee, with a black collar and handle."""
    P = 'plastic_brown'
    parts = [box(P, (-9.5, 0.0, -10.0), (9.5, 3.0, 10.5), 1.2, rounds=2),
             lathe('steel_dark', [(0, 3.0), (7.4, 3.0), (7.4, 3.4), (0, 3.4)], 28, centre=(0.0, 0.0, 2.5)),
             box(P, (-9.5, 2.0, -10.0), (9.5, 31.0, -3.5), 1.4, rounds=2),
             box('plastic_cream', (-9.4, 21.0, -10.0), (9.4, 31.5, 9.5), 1.6, rounds=2),
             box('glass_clear', (-8.6, 8.0, -10.3), (8.6, 20.0, -9.5), 0.4, rounds=1),
             box('recess_dark', (-6.5, 19.0, -6.5), (6.5, 21.1, 7.0), 0.5, rounds=1),
             lathe('plastic_cream', [(0, 18.4), (2.5, 18.4), (6.6, 21.2), (0, 21.2)], 20, centre=(0.0, 0.0, 2.5)),
             box('pilot_red', (5.0, 1.0, 10.3), (7.5, 2.4, 10.8), 0.3, rounds=1)]
    jug = lathe('glass_jug', [(0, 3.5), (6.8, 3.5), (7.6, 4.4), (8.0, 8.0), (7.3, 12.0), (6.0, 14.6), (6.1, 16.0),
                              (6.5, 17.0)], 28, smooth=50.0, centre=(0.0, 0.0, 2.5))
    parts += [jug,
              lathe('coffee', [(0, 3.7), (6.7, 3.7), (7.4, 4.6), (7.75, 8.6), (0, 8.6)], 24, smooth=50.0,
                    centre=(0.0, 0.0, 2.5)),
              lathe('plastic_black', [(5.9, 13.8), (6.6, 13.8), (6.6, 16.6), (5.9, 16.6)], 24, centre=(0.0, 0.0, 2.5)),
              lathe('plastic_black', [(0, 16.6), (6.4, 16.6), (6.0, 17.4), (0, 17.6)], 24, centre=(0.0, 0.0, 2.5))]
    hp = bezier((0.0, 15.5, 9.0), (0.0, 16.0, 13.5), (0.0, 7.0, 14.0), (0.0, 6.5, 10.2), 10)
    parts += sweep('plastic_black', hp, squircle(0.9, 1.3, 3.0, 10), up=(1.0, 0.0, 0.0), caps=True)
    return xfs(parts, offset=at)


def instant_coffee_jar(at):
    """A glass jar of instant coffee, two-thirds full of granules, a plain
    label band (no name), a brown ribbed lid."""
    r = 5.0
    parts = [lathe('glass_clear', [(0, 0.0), (r - 0.6, 0.0), (r, 0.6), (r, 11.0), (r - 1.2, 12.0), (r - 1.2, 13.0)],
                   28, smooth=40.0),
             lathe('coffee_granules', [(0, 0.3), (r - 0.4, 0.3), (r - 0.4, 7.6), (2.0, 8.2), (0, 8.4)], 24,
                   smooth=60.0),
             textured_wrap('tins', (0.0, 0.0, 0.0), r + 0.05, 3.0, 8.0, cell_uv(TINS['jar_label'], TINS_SIZE), 28)]
    lid = [(0, 12.6), (r - 0.9, 12.6), (r - 0.9, 14.6), (0, 14.6)]
    parts.append(lathe('plastic_brown', lid, 28))
    for k in range(24):
        a = 2 * math.pi * k / 24
        parts.append(box('plastic_brown', (-0.2, 12.7, -0.2), (0.2, 14.5, 0.25), 0.05, rounds=1))
        parts[-1] = xf(parts[-1], rot('y', math.degrees(a)), offset=((r - 0.9) * math.sin(a), 0.0, (r - 0.9) * math.cos(a)))
    return xfs(parts, offset=at)


def tea_caddy(at):
    """A round tea caddy with an orange-and-brown flower band and a tin
    lid."""
    r = 5.6
    parts = [textured_wrap('tins', (0.0, 0.0, 0.0), r, 0.0, 13.0, cell_uv(TINS['caddy'], TINS_SIZE), 32),
             lathe('tin_silver', [(0, 0.0), (r, 0.0), (r, 0.2), (0, 0.2)], 32),
             lathe('tin_silver', [(0, 12.4), (r + 0.25, 12.4), (r + 0.3, 13.2), (r + 0.25, 15.0), (r - 0.2, 15.2),
                                  (0, 15.2)], 32, smooth=40.0)]
    return xfs(parts, offset=at)


def sugar_bowl(at):
    """A brown glazed sugar bowl, heaped with sugar, a teaspoon in it."""
    parts = [lathe('ceramic_brown', [(0, 0.0), (3.6, 0.0), (4.0, 0.8), (5.6, 3.0), (6.2, 6.4), (5.8, 6.6),
                                     (5.2, 3.6), (3.2, 1.4), (0, 1.2)], 24, smooth=45.0),
             lathe('sugar', [(0, 1.3), (5.0, 3.8), (5.4, 5.0), (3.0, 6.2), (0, 6.6)], 20, smooth=60.0)]
    parts += teaspoon((-1.0, 5.4, 0.0), 30.0, tilt=38.0)
    return xfs(parts, offset=at)


def washing_up_bottle(at):
    """A squeezy bottle of washing-up liquid, translucent green, a red
    pull cap; no label."""
    parts = [lathe('plastic_translucent_green', [(0, 0.0), (3.0, 0.0), (3.3, 0.6), (3.3, 15.0), (2.6, 17.5),
                                                  (1.2, 19.0), (1.2, 19.6), (0, 19.6)], 20, smooth=40.0),
             lathe('plastic_red', [(0, 19.4), (1.3, 19.4), (1.3, 20.6), (0.5, 21.6), (0, 21.8)], 12)]
    return xfs(parts, offset=at)


def sponge(at, yaw=0.0):
    """A dish sponge: yellow foam with a green scourer on top, squashed in
    the middle from use."""
    s = box('sponge_yellow', (-5.0, 0.0, -3.2), (5.0, 2.2, 3.2), 0.8, rounds=2, inner=3)
    g = box('scourer_green', (-5.0, 2.1, -3.2), (5.0, 2.9, 3.2), 0.3, rounds=2, inner=3)

    def squash(v):
        v = v.copy()
        v[:, 1] -= 0.5 * np.exp(-(v[:, 0] / 3.0) ** 2) * (v[:, 1] / 2.9)
        return v
    return xfs([deform(s, squash), deform(g, squash)], rot('y', yaw), offset=at)


def drying_rack(at):
    """A chrome wire drying rack on the drainer: a frame of wire with a row
    of plate loops, a plate standing in them, three mugs upside down on
    its rails."""
    W = 'wire_chrome'
    parts = []
    hw, hd = 19.0, 13.0
    for y in (0.6, 9.0):
        path = [(x, y, z) for x, z in rounded_loop(hw, hd, 2.0, 3)]
        parts += loop_tube(W, path, 0.22, 5)
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            parts += tube(W, [(sx * hw, 0.6, sz * hd), (sx * hw, 9.0, sz * hd)], 0.22, 5)
    for x in np.linspace(-hw + 2.0, hw - 2.0, 10):
        parts += tube(W, [(x, 9.0, -hd), (x, 9.0, hd)], 0.18, 5)
    for x in np.linspace(-hw + 4.0, -2.0, 7):
        loop = bezier((x, 0.6, -hd + 1.0), (x, 16.0, -hd + 1.0), (x, 16.0, -hd + 5.0), (x, 0.6, -hd + 5.0), 10)
        parts += tube(W, loop, 0.16, 5)
    plate = lathe('ceramic_cream', [(0, 0.0), (6.0, 0.0), (8.0, 0.4), (11.5, 1.6), (11.6, 2.0), (11.2, 1.9),
                                    (7.8, 0.8), (0, 0.6)], 32, smooth=40.0)
    parts.append(xf(plate, rot('z', -96.0), offset=(-6.5, 12.6, -hd + 3.0)))
    for k, (x, z, mat) in enumerate(((4.0, -6.0, 'ceramic_orange'), (12.5, -3.0, 'ceramic_cream'),
                                     (7.0, 6.5, 'ceramic_brown'))):
        m = mug(mat, fill=0.0, handle_at=60.0 + 70.0 * k)
        parts += xfs(m, rot('x', 180.0), offset=(x, 9.0 + 9.5 + 0.2, z))
    return xfs(parts, offset=at)


def tea_towel_on_bar(bar_centre, bar_r, width=42.0, front=26.0, back=18.0, seed=5):
    """A tea towel hung over a horizontal bar (along X): down the front
    *front* cm, over the bar, down behind *back* cm, a little skewed and
    waved."""
    rng = np.random.default_rng(seed)
    bx_, by, bz = bar_centre
    rr = bar_r + 0.35
    pts = []
    for s in np.linspace(0, 1, 10):
        pts.append((by - front + front * s, bz + rr + 0.6 * (1 - s) ** 2))
    for a in np.linspace(0, 180, 9)[1:-1]:
        t = math.radians(a)
        pts.append((by + rr * math.sin(t), bz + rr * math.cos(t)))
    for s in np.linspace(0, 1, 8):
        pts.append((by - back * s, bz - rr - 0.3 * s))
    pts = np.array(pts)
    seg = np.linalg.norm(np.diff(pts, axis=0), axis=1)
    sv = np.concatenate([[0.0], np.cumsum(seg)])
    nu = 14
    ph = rng.uniform(0, 6.28, 3)
    P = np.zeros((nu, len(pts), 3))
    UV = np.zeros((nu, len(pts), 2))
    for i in range(nu):
        u = i / (nu - 1.0)
        x = bx_ + (u - 0.5) * width
        for j, (y, z) in enumerate(pts):
            hang = max(by - y, 0.0) / 20.0
            dz = (0.7 * math.sin(u * 9.0 + ph[0]) + 0.4 * math.sin(u * 17.0 + ph[1])) * hang
            dz *= 1.0 if z > bz else -0.6
            P[i, j] = (x + 1.2 * hang * (u - 0.5), y + 1.5 * hang * (u - 0.5) * 0.6, z + dz)
            UV[i, j] = (u * width / 30.0, sv[j] / 30.0)
    return uv_sheet('tea_towel', P, UV, 0.3)


def kitchenette():
    """A wall-backed kitchenette run, 240 cm wide, its back at z = 0 and
    fronts to +Z, 215 high: teak-effect base cupboards with framed doors
    and chunky bakelite handles, a built-in cream oven (a tea towel over
    its handle), a mustard laminate worktop, a stainless inset sink and
    drainer with a mixer tap, splashback tiles, wall cupboards (one door
    left open a crack); on the worktop a chrome kettle plugged into the
    wall, a filter coffee machine with its jug half full, a sugar bowl, a
    jar of instant coffee, a tea caddy, mugs upside down on a drying rack,
    a sponge and a bottle of washing-up liquid."""
    T = 'wood_teak'
    parts = [box('recess_dark', (-119.5, 0.0, 3.0), (119.5, 10.0, 52.0), 0.3, rounds=1),
             box(T, (-120.0, 10.0, 0.0), (0.0, 86.0, 56.0), 0.4, rounds=2),
             box(T, (0.0, 10.0, 0.0), (60.0, 70.0, 56.0), 0.4, rounds=2),
             box(T, (0.0, 70.0, 0.0), (60.0, 86.0, 3.0), 0.4, rounds=2),
             box(T, (0.0, 70.0, 53.0), (60.0, 86.0, 56.0), 0.4, rounds=2),
             box(T, (60.0, 10.0, 0.0), (120.0, 86.0, 56.0), 0.4, rounds=2),
             box('recess_dark', (-119.0, 10.5, 55.8), (119.0, 85.5, 56.3), 0.2, rounds=1)]
    z = 56.2
    # A: drawer over a door; D: three drawers; C: two doors under the sink.
    parts += _door(-119.6, -60.4, 66.0, 85.4, z, 'top')
    parts += _door(-119.6, -60.4, 10.6, 65.4, z, 'top')
    parts += _door(0.4, 29.8, 10.6, 85.4, z, 'side', hinge='left')
    parts += _door(30.2, 59.6, 10.6, 85.4, z, 'side', hinge='right', ajar=4.0)
    parts += _door(60.4, 119.6, 66.0, 85.4, z, 'top')
    parts += _door(60.4, 119.6, 38.0, 65.4, z, 'top')
    parts += _door(60.4, 119.6, 10.6, 37.4, z, 'top')
    # B: the oven, a cream enamel front: a control strip, a dark glass door,
    # a chrome bar handle with the tea towel over it.
    parts += [box('enamel_cream', (-59.6, 10.6, z - 0.4), (-0.4, 85.4, z + 0.8), 0.6, rounds=2),
              box('enamel_cream', (-58.8, 12.0, z + 0.6), (-1.2, 68.0, z + 2.6), 1.4, rounds=3),
              box('oven_glass', (-52.0, 22.0, z + 2.5),
                  (-8.0, 56.0, z + 2.75), 1.0, rounds=2),
              box('steel_dark', (-58.8, 70.0, z + 0.6), (-1.2, 84.6, z + 1.6), 0.5, rounds=2)]
    for k, x in enumerate(np.linspace(-52.0, -14.0, 5)):
        parts += [cylinder('chrome', (x, 77.3, z + 1.5), 1.0, 2.4, 20, axis=2),
                  cylinder('plastic_black', (x, 77.3, z + 2.4), 1.4, 1.9, 20, axis=2),
                  box('chrome', (x - 0.25, 75.8, z + 3.7), (x + 0.25, 78.8, z + 3.95), 0.1, rounds=1)]
        parts[-1] = xf(parts[-1], rot('z', 30.0 * k - 50.0), pivot=(x, 77.3, 0.0))
    parts.append(box('pilot_red', (-8.0, 76.6, z + 1.5), (-5.8, 78.0, z + 2.0), 0.3, rounds=1))
    bar_y, bar_z = 63.0, z + 6.0
    parts += tube('chrome', [(-52.0, bar_y, bar_z), (-8.0, bar_y, bar_z)], 1.1, 14)
    for x in (-50.0, -10.0):
        parts += tube('chrome', [(x, bar_y, z + 2.4), (x, bar_y, bar_z)], 0.8, 10)
    parts += tea_towel_on_bar((-36.0, bar_y, bar_z), 1.1)
    # The worktop, cut round the sink bowl (the sink's flange covers the cut).
    wt = 'laminate_mustard'
    y0, y1 = 86.0, 90.0
    bowl = (8.0, 52.0, 13.0, 49.0)
    for lo, hi in (((-120.0, y0, 0.0), (bowl[0], y1, 62.0)), ((bowl[1], y0, 0.0), (120.0, y1, 62.0)),
                   ((bowl[0] - 0.5, y0, 0.0), (bowl[1] + 0.5, y1, bowl[2])),
                   ((bowl[0] - 0.5, y0, bowl[3]), (bowl[1] + 0.5, y1, 62.0))):
        parts.append(box(wt, lo, hi, 0.4, rounds=2))
    parts += sweep('aluminium_satin', [(-120.0, 88.0, 62.2), (120.0, 88.0, 62.2)], rrect(0.25, 2.0, 0.2, 2),
                   up=(0.0, 1.0, 0.0), caps=True)
    parts.append(box(wt, (-120.0, y1 - 0.2, 0.0), (120.0, y1 + 7.0, 1.4), 0.5, rounds=2))
    # The sink: a flange round the bowl, the bowl, a ribbed drainer.
    S = 'stainless'
    fy = y1 + 0.5
    for lo, hi in (((2.0, y1, 6.0), (bowl[0], fy, 55.0)), ((bowl[1], y1, 6.0), (104.0, fy, 9.0)),
                   ((bowl[1], y1, 52.0), (104.0, fy, 55.0)), ((2.0, y1, 6.0), (bowl[1], fy, bowl[2])),
                   ((2.0, y1, bowl[3]), (bowl[1], fy, 55.0)), ((100.0, y1, 6.0), (104.0, fy, 55.0))):
        parts.append(box(S, lo, hi, 0.25, rounds=2))
    hw, hd = (bowl[1] - bowl[0]) / 2.0, (bowl[3] - bowl[2]) / 2.0
    bcx, bcz = (bowl[0] + bowl[1]) / 2.0, (bowl[2] + bowl[3]) / 2.0
    parts += xfs(tub(S, hw + 0.3, hd + 0.3, 5.0, [(0.0, fy), (0.4, fy - 1.0), (0.6, fy - 15.0), (1.6, fy - 17.4),
                                                  (3.6, fy - 18.0)]), offset=(bcx, 0.0, bcz))
    parts += [lathe('chrome', [(0, fy - 18.0), (2.2, fy - 18.0), (2.4, fy - 17.7), (1.8, fy - 17.7), (1.6, fy - 18.6),
                               (0, fy - 18.6)], 20, centre=(bcx, 0.0, bcz + 4.0)),
              lathe('recess_dark', [(0, fy - 17.95), (1.6, fy - 17.95), (0, fy - 17.9)], 16, centre=(bcx, 0.0, bcz + 4.0)),
              box('recess_dark', (bcx - 3.0, fy - 6.0, bowl[2] + 0.25), (bcx + 3.0, fy - 4.6, bowl[2] + 0.4), 0.3, rounds=1)]
    parts += tube('chrome', bezier((bcx + 1.0, fy - 17.9, bcz + 4.0), (bcx + 4.0, fy - 17.6, bcz + 8.0),
                                   (bcx + 8.0, fy - 17.0, bcz + 6.0), (bcx + 9.0, fy - 16.9, bcz + 2.0), 10), 0.15, 5)
    parts.append(box(S, (bowl[1], y1, 9.0), (100.0, y1 + 0.25, 52.0), 0.2, rounds=1))
    for x in np.linspace(bowl[1] + 4.0, 96.0, 9):
        parts.append(box(S, (x - 0.6, y1 + 0.2, 12.0), (x + 0.6, y1 + 0.75, 49.0), 0.3, rounds=2))
    parts.append(box(S, (bowl[1] + 1.0, y1 + 0.5, 9.0), (100.0, y1 + 1.2, 10.0), 0.3, rounds=2))
    # The mixer tap on the flange behind the bowl.
    tz = 8.0
    parts += [box('chrome', (bcx - 9.0, fy, tz - 2.0), (bcx + 9.0, fy + 1.0, tz + 2.0), 0.8, rounds=2),
              lathe('chrome', [(0, fy), (1.8, fy), (1.6, fy + 5.0), (1.2, fy + 6.0), (0, fy + 6.0)], 16,
                    centre=(bcx, 0.0, tz))]
    neck = bezier((bcx, fy + 5.0, tz), (bcx, fy + 22.0, tz), (bcx, fy + 22.0, tz + 14.0), (bcx, fy + 14.0, tz + 17.0), 14)
    parts += tube('chrome', neck, 0.9, 12)
    parts.append(lathe('steel_dark', [(0, 0.0), (0.7, 0.0), (0.7, 0.3), (0, 0.3)], 10,
                       centre=(bcx, fy + 13.7, tz + 17.2)))
    for sx, cap in ((-1.0, 'plastic_red'), (1.0, 'plastic_blue')):
        hx = bcx + sx * 7.0
        parts.append(lathe('chrome', [(0, fy), (1.6, fy), (1.4, fy + 3.0), (0, fy + 3.0)], 14, centre=(hx, 0.0, tz)))
        for a in (0.0, 90.0):
            arm = box('chrome', (-3.0, fy + 3.0, -0.6), (3.0, fy + 4.2, 0.6), 0.5, rounds=2)
            parts.append(xf(arm, rot('y', a + 20.0 * sx), offset=(hx, 0.0, tz)))
        parts.append(cylinder(cap, (hx, fy + 4.2, tz), 0.3, 0.8, 12))
    # Splashback tiles and a socket with the kettle plugged in.
    parts.append(textured_quad('splash_tiles', (-120.0, 97.0, 0.3), (240.0, 0, 0), (0, 45.0, 0),
                               ((0.0, 0.0), (4.0, 0.75)), steps=(4, 1)))
    sx_, sy_ = -96.0, 112.0
    parts += [box('plastic_white', (sx_ - 7.0, sy_ - 4.0, 0.3), (sx_ + 7.0, sy_ + 4.0, 1.3), 0.4, rounds=2),
              box('plastic_white', (sx_ + 2.0, sy_ - 1.6, 1.2), (sx_ + 5.0, sy_ + 1.6, 1.7), 0.3, rounds=1),
              box('pilot_red', (sx_ + 2.8, sy_ - 0.4, 1.6), (sx_ + 4.2, sy_ + 0.4, 1.8), 0.1, rounds=1),
              box('plastic_white', (sx_ - 5.6, sy_ - 3.0, 1.2), (sx_ + 0.4, sy_ + 3.0, 4.6), 0.6, rounds=2)]
    # Wall cupboards: a carcass, four doors (one a crack open), a pelmet.
    wy0, wy1, wd = 145.0, 215.0, 33.0
    parts += [box(T, (-120.0, wy0, 0.0), (120.0, wy1, wd), 0.4, rounds=2),
              box('recess_dark', (-119.0, wy0 + 0.8, wd - 0.2), (119.0, wy1 - 0.8, wd + 0.3), 0.2, rounds=1)]
    for k in range(4):
        x0 = -120.0 + k * 60.0 + 0.4
        parts += _door(x0, x0 + 59.2, wy0 + 0.6, wy1 - 0.6, wd + 0.2, 'bottom',
                       ajar=11.0 if k == 1 else 0.0, hinge='left' if k % 2 == 0 else 'right')
    parts.append(box('enamel_cream', (-119.0, wy0 - 0.2, wd - 6.0), (119.0, wy0 + 1.0, wd - 3.0), 0.3, rounds=1))
    parts.append(box('lamp_tube', (-100.0, wy0 - 1.2, wd - 9.0), (100.0, wy0 - 0.2, wd - 7.0), 0.4, rounds=1))
    # On the worktop.
    top = y1
    parts += electric_kettle((-94.0, top, 30.0), cable_to=(sx_ - 2.6, sy_ - 3.0, 3.0))
    parts += coffee_machine((-64.0, top, 26.0))
    parts += sugar_bowl((-36.0, top, 42.0))
    parts += instant_coffee_jar((-26.0, top, 18.0))
    parts += tea_caddy((-13.0, top, 12.0))
    parts += xfs(mug('ceramic_orange', fill=0.0, handle_at=200.0), offset=(-30.0, top, 48.0))
    parts += xfs(mug('ceramic_green', fill=0.3, drink='coffee_milky', handle_at=80.0), offset=(-50.0, top, 50.0))
    parts += teaspoon((-44.0, top + 0.3, 54.0), -20.0)
    parts += drying_rack((78.0, y1 + 0.8, 31.0))
    parts += sponge((4.0, fy, 52.0), 15.0)
    parts += washing_up_bottle((55.0, fy, 8.0))
    return parts


# --- fridge and vending machine -----------------------------------------------------

def fridge(colour='enamel_cream', notes=False):
    """A late-1970s larder fridge, 140 cm tall, 55 wide, 61 deep: a
    rounded enamel cabinet and door with a grey gasket between, a long
    chrome bar handle on the left, chrome hinges, a black grille in the
    plinth -- no maker's badge. With *notes*, the door wears the office's
    life: a postcard, a child's drawing, a takeaway menu, a calendar, a
    shopping list and sticky notes under fruit and button magnets. Door
    faces +Z; centred."""
    E = colour
    parts = [box(E, (-27.5, 6.0, -30.0), (27.5, 140.0, 26.6), 4.5, rounds=4),
             box('recess_dark', (-26.0, 0.0, -28.0), (26.0, 6.5, 22.0), 0.5, rounds=1),
             box('gasket_grey', (-26.8, 7.4, 26.0), (26.8, 138.6, 27.8), 1.6, rounds=2),
             box(E, (-27.6, 7.6, 27.4), (27.6, 138.4, 31.0), 3.4, rounds=4),
             box('chrome', (-25.0, 131.5, 30.85), (25.0, 132.3, 31.2), 0.3, rounds=1)]
    for k in range(6):
        y = 1.2 + k * 0.9
        parts.append(box('plastic_black', (-24.0, y, 21.8), (24.0, y + 0.5, 23.0), 0.15, rounds=1))
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            parts.append(cylinder('plastic_black', (sx * 22.0, 0.0, sz * 20.0 - 4.0), 1.2, 1.6, 12))
    for y in (10.0, 135.0):
        parts.append(box('chrome', (26.0, y - 2.0, 25.6), (28.2, y + 2.0, 29.6), 0.5, rounds=2))
    hx = -23.5
    for y in (80.0, 118.0):
        parts.append(box('chrome', (hx - 1.2, y - 1.5, 30.6), (hx + 1.2, y + 1.5, 34.2), 0.6, rounds=2))
    parts += tube('chrome', [(hx, 79.0, 34.0), (hx, 119.0, 34.0)], 1.05, 14)
    if not notes:
        return parts
    zf = 31.1
    rng = np.random.default_rng(1977)
    items = (('postcard', 15.0, (8.0, 120.0), 6.0, 'plastic_orange'),
             ('drawing', 18.0, (-7.0, 97.0), -4.0, 'banana'),
             ('menu', 13.0, (13.0, 80.0), 3.0, 'plastic_green'),
             ('note_yellow', 8.5, (-12.0, 124.0), -8.0, None),
             ('list', 9.5, (-15.0, 70.0), 5.0, 'plastic_blue'),
             ('calendar', 15.0, (5.0, 50.0), -2.0, 'strawberry'),
             ('note_pink', 8.0, (17.0, 104.0), 12.0, None),
             ('receipt', 5.5, (-4.0, 70.0), -10.0, 'plastic_yellow'))
    for k, (key, w, (x, y), a, magnet) in enumerate(items):
        sheet = paper('notes', NOTES[key], NOTES_SIZE, w, curl=rng.uniform(0.0, 0.8), lift=rng.uniform(0.0, 1.2),
                      seed=k)
        cell = NOTES[key]
        h = w * (cell[3] - cell[1]) / (cell[2] - cell[0])
        parts += xfs(sheet, rot('z', a), offset=(x, y, zf + 0.05 * k))
        top = np.array([x, y, 0.0]) + rot('z', a) @ np.array([0.0, h / 2.0 - 1.6, 0.0])
        mz = zf + 0.4 + 0.05 * k
        if magnet == 'banana':
            path = bezier(top + (-3.0, 0.8, mz), top + (-1.0, -0.8, mz + 0.2), top + (1.0, -0.8, mz + 0.2),
                          top + (3.0, 0.8, mz), 8)
            parts += tube('plastic_yellow', path, np.array([0.4, 0.8, 0.95, 1.0, 1.0, 0.95, 0.8, 0.4]), 8)
        elif magnet == 'strawberry':
            berry = sphere('plastic_red', (top[0], top[1], mz + 0.6), 1.3, 6, 10)
            berry.v[:, 2] = mz + (berry.v[:, 2] - mz) * 0.6
            parts += [berry, box('plastic_green', (top[0] - 1.0, top[1] + 1.0, mz), (top[0] + 1.0, top[1] + 1.6, mz + 0.8),
                                 0.3, rounds=1)]
        elif magnet:
            parts.append(cylinder(magnet, (top[0], top[1], mz - 0.3), 0.8, 1.4, 16, axis=2))
    return parts


def fridge_avocado():
    return fridge('enamel_avocado')


def fridge_notes():
    return fridge('enamel_cream', notes=True)


def vending_machine():
    """A snack vending machine, 180 cm tall, 84 wide, 75 deep: a brown
    cabinet with an orange front, a lit header of swinging stripes, a big
    glass window onto four shelves of wire spirals holding plain-wrapped
    bars, packets and tubes of sweets (a few spirals sold out at the
    front), a fluorescent tube, a lit selection panel with amber push
    buttons, a coin slot and return, a delivery flap. Front +Z; centred."""
    O, B = 'enamel_orange', 'enamel_brown'
    parts = [box(B, (-42.0, 6.0, -38.0), (42.0, 180.0, -34.0), 1.5, rounds=3),
             box(B, (-42.0, 6.0, -38.0), (-38.5, 180.0, 33.2), 1.5, rounds=3),
             box(B, (14.5, 6.0, -38.0), (42.0, 180.0, 33.2), 1.5, rounds=3),
             box(B, (-42.0, 156.5, -38.0), (42.0, 180.0, 33.2), 1.5, rounds=3),
             box(B, (-42.0, 6.0, -38.0), (42.0, 59.5, 33.2), 1.5, rounds=3),
             box('recess_dark', (-40.0, 0.0, -36.0), (40.0, 6.5, 31.0), 0.4, rounds=1),
             box(O, (-42.0, 6.0, 33.0), (-38.0, 180.0, 37.0), 0.8, rounds=2),
             box(O, (-42.0, 156.0, 33.0), (42.0, 180.0, 37.0), 0.8, rounds=2),
             box(O, (14.0, 6.0, 33.0), (42.0, 156.0, 37.0), 0.8, rounds=2),
             box(O, (-42.0, 6.0, 33.0), (14.0, 60.0, 37.0), 0.8, rounds=2),
             box('stainless_brushed', (-41.5, 6.5, 36.8), (41.5, 14.0, 37.6), 0.3, rounds=2)]
    # the lit header
    parts.append(textured_quad('vending_header', (-38.0, 158.5, 37.1), (76.0, 0, 0), (0, 19.0, 0),
                               ((0.0, 0.0), (1.0, 1.0)), steps=(4, 1)))
    trim = [(a, 168.0 + b, 37.2) for a, b in rounded_loop(38.6, 10.1, 1.5, 3)]
    parts += sweep('chrome', trim, rrect(0.5, 0.6, 0.25, 2), up=(0.0, 0.0, 1.0), closed=True)
    # the window and the cabinet behind it
    wx0, wx1, wy0, wy1 = -38.0, 14.0, 60.0, 156.0
    trim = [((wx0 + wx1) / 2.0 + a, (wy0 + wy1) / 2.0 + b, 37.1) for a, b in
            rounded_loop((wx1 - wx0) / 2.0 + 0.3, (wy1 - wy0) / 2.0 + 0.3, 1.5, 3)]
    parts += sweep('chrome', trim, rrect(0.7, 0.6, 0.3, 2), up=(0.0, 0.0, 1.0), closed=True)
    parts.append(textured_quad('vending_glass', (wx0, wy0, 36.2), (wx1 - wx0, 0, 0), (0, wy1 - wy0, 0)))
    parts += [box('vending_backlight', (wx0, wy0, -31.0), (wx1, wy1, -30.0), 0.2, rounds=1),
              box('enamel_white', (wx0 - 1.0, wy0, -31.0), (wx0, wy1, 34.0), 0.2, rounds=1),
              box('enamel_white', (wx1, wy0, -31.0), (wx1 + 1.0, wy1, 34.0), 0.2, rounds=1),
              box('enamel_white', (wx0, wy1, -31.0), (wx1, wy1 + 1.0, 34.0), 0.2, rounds=1),
              cylinder('lamp_tube', (wx0 + 2.0, wy1 - 2.6, 31.0), wx1 - wx0 - 4.0, 1.3, 12, axis=0)]
    rng = np.random.default_rng(1979)
    wraps = ['wrap_red', 'wrap_blue', 'wrap_purple', 'wrap_yellow', 'wrap_green', 'wrap_orange', 'wrap_brown',
             'wrap_silver']
    for row, y0 in enumerate((wy0 + 1.0, 83.0, 106.0, 129.0)):
        parts.append(box('stainless', (wx0, y0 - 0.8, -30.0), (wx1, y0, 32.0), 0.2, rounds=1))
        parts.append(box('paper_white', (wx0 + 0.5, y0 - 2.8, 32.0), (wx1 - 0.5, y0 - 0.2, 32.4), 0.1, rounds=1))
        for c in range(5):
            x = wx0 + 5.2 + c * 10.4
            yc = y0 + 4.3
            parts += coil('wire_chrome', (x, yc, -29.0), 4.0, 59.0, 9, 0.22)
            kind = (row + c) % 3
            mat = wraps[int(rng.integers(0, len(wraps)))]
            sold = int(rng.integers(0, 4)) if rng.random() < 0.6 else 0
            for k in range(9 - sold):
                z = 30.0 - 59.0 * (k + 0.5) / 9.0 - (sold * 59.0 / 9.0)
                if z < -28.0:
                    continue
                if kind == 0:      # a chocolate bar standing up
                    parts.append(box(mat, (x - 3.6, y0 + 0.2, z - 0.7), (x + 3.6, y0 + 12.5, z + 0.7), 0.3, rounds=1))
                elif kind == 1:    # a packet of crisps, puffed
                    parts.append(box(mat, (x - 4.2, y0 + 0.2, z - 1.3), (x + 4.2, y0 + 14.0, z + 1.3), 0.6,
                                     puff=0.6, rounds=1, inner=2))
                else:              # a tube of sweets lying across
                    parts.append(cylinder(mat, (x - 4.0, y0 + 1.4, z), 8.0, 1.2, 10, axis=0))
                    parts.append(cylinder('wrap_silver', (x - 4.1, y0 + 1.4, z), 0.3, 1.1, 10, axis=0))
    # the selection panel, buttons, coins
    px0, px1, py0, py1 = 17.0, 33.0, 114.0, 146.0
    parts += [box('steel_dark', (px0 - 0.8, py0 - 0.8, 36.6), (px1 + 0.8, py1 + 0.8, 37.3), 0.3, rounds=1),
              textured_quad('vending_panel', (px0, py0, 37.35), (px1 - px0, 0, 0), (0, py1 - py0, 0))]
    for k in range(6):
        frac = (140.0 + 100.0 * k + 42.0) / 1024.0
        y = py1 - frac * (py1 - py0)
        parts.append(box('steel_dark', (34.6, y - 1.6, 36.8), (39.0, y + 1.6, 37.6), 0.3, rounds=1))
        parts.append(box('button_lit_amber', (35.1, y - 1.2, 37.4), (38.5, y + 1.2, 38.6), 0.4, rounds=2))
    parts += [box('chrome', (17.0, 96.0, 36.9), (33.0, 110.0, 37.9), 0.6, rounds=2),
              box('recess_dark', (24.6, 101.0, 37.8), (25.4, 106.5, 38.0), 0.15, rounds=1),
              cylinder('chrome', (29.5, 99.5, 37.6), 1.4, 1.5, 16, axis=2),
              box('chrome', (18.0, 82.0, 36.9), (28.0, 91.0, 37.6), 0.5, rounds=2),
              box('recess_dark', (19.0, 83.0, 33.0), (27.0, 90.0, 37.7), 0.4, rounds=1),
              cylinder('chrome', (36.5, 70.0, 36.8), 1.0, 1.3, 16, axis=2),
              box('recess_dark', (36.3, 69.2, 37.75), (36.7, 70.8, 37.85), 0.05, rounds=1),
              box('pilot_red', (35.5, 150.0, 37.0), (37.5, 151.5, 37.6), 0.2, rounds=1)]
    # the delivery flap
    parts += [box('chrome', (-31.0, 17.0, 36.8), (7.0, 35.0, 37.8), 0.6, rounds=2),
              box('recess_dark', (-29.5, 18.5, 30.0), (5.5, 33.5, 37.9), 0.4, rounds=1),
              xf(box('plastic_black', (-29.0, -14.5, -0.4), (5.0, 0.0, 0.4), 0.3, rounds=1), rot('x', 12.0),
                 offset=(0.0, 33.2, 36.6)),
              box('chrome', (-16.0, 27.0, 37.6), (-8.0, 29.0, 38.4), 0.4, rounds=2)]
    # vents low on the sides, scuffs on the kick plate
    for sx in (-1.0, 1.0):
        for k in range(8):
            z = -30.0 + k * 3.0
            parts.append(box('recess_dark', (sx * 42.0 - 0.2, 10.0, z), (sx * 42.0 + 0.2, 24.0, z + 1.2), 0.1, rounds=1))
    return parts


# --- small things -------------------------------------------------------------------

def settle(parts, floor=True, wall=False):
    """Move *parts* so their lowest point is on y 0 (*floor*) and their
    rearmost on z 0 (*wall*)."""
    parts = flatten(parts)
    lo = np.min([p.v.min(axis=0) for p in parts], axis=0)
    return xfs(parts, offset=(0.0, -lo[1] if floor else 0.0, -lo[2] if wall else 0.0))

def radio():
    """A wood-cased transistor radio, 30 x 18 x 9 cm: a teak case, a brown
    speaker cloth in a chrome bezel, a tuning dial window with a red
    needle, two knobs, band buttons on top, a chrome carrying strap and the
    telescopic aerial folded along its back. Faces +Z; centred."""
    T = 'wood_teak'
    parts = [box(T, (-15.0, 1.0, -4.5), (15.0, 18.0, 4.5), 1.4, rounds=3),
             box('plastic_black', (-14.0, 0.0, -3.8), (14.0, 1.2, 3.8), 0.4, rounds=1)]
    zf = 4.5
    parts.append(textured_quad('radio_grille', (-13.2, 2.6, zf + 0.06), (16.6, 0, 0), (0, 12.8, 0),
                               ((0.0, 0.0), (16.6 / 12.0, 12.8 / 12.0))))
    trim = [(-4.9 + a, 9.0 + b, zf + 0.2) for a, b in rounded_loop(8.5, 6.6, 1.0, 3)]
    parts += sweep('chrome', trim, rrect(0.35, 0.3, 0.12, 2), up=(0.0, 0.0, 1.0), closed=True)
    parts += [box('chrome', (4.2, 11.0, zf - 0.1), (14.0, 16.4, zf + 0.35), 0.3, rounds=2),
              textured_quad('radio_dial', (4.7, 11.5, zf + 0.37), (8.8, 0, 0), (0, 4.4, 0),
                            ((0.0, 0.0), (1.0, 1.0))),
              box('plastic_red', (8.6, 11.6, zf + 0.42), (8.8, 15.8, zf + 0.5), 0.05, rounds=1),
              box('glass_clear', (4.5, 11.3, zf + 0.55), (13.7, 16.1, zf + 0.75), 0.1, rounds=1)]
    for x in (6.6, 11.8):
        parts += [lathe('chrome', [(0, 0.0), (1.7, 0.0), (1.7, 0.6), (1.5, 1.6), (0, 1.8)], 18, smooth=40.0,
                        centre=(0.0, 0.0, 0.0))]
        parts[-1] = xf(parts[-1], rot('x', 90.0), offset=(x, 6.5, zf))
        parts.append(cylinder('plastic_black', (x, 6.5, zf + 0.3), 1.4, 1.2, 16, axis=2))
    for k in range(4):
        x = -10.0 + k * 3.0
        parts.append(box('plastic_cream', (x - 1.1, 17.6, -1.6), (x + 1.1, 18.8 - 0.5 * (k == 1), 1.6), 0.3, rounds=2))
    strap = np.vstack([bezier((-15.3, 12.0, 0.0), (-15.8, 22.0, 0.0), (-10.0, 25.0, 0.0), (0.0, 25.0, 0.0), 8),
                       bezier((0.0, 25.0, 0.0), (10.0, 25.0, 0.0), (15.8, 22.0, 0.0), (15.3, 12.0, 0.0), 8)[1:]])
    parts += sweep('chrome', strap, rrect(0.25, 1.0, 0.2, 2), up=(0.0, 0.0, 1.0), caps=True)
    for sx in (-1.0, 1.0):
        parts.append(cylinder('chrome', (sx * 15.0, 12.0, 0.0), sx * 0.6, 1.4, 14, axis=0))
    for k, (r, ln) in enumerate(((0.45, 9.0), (0.36, 9.0), (0.28, 9.0))):
        parts.append(cylinder('chrome', (-12.0 + k * 8.6, 18.6, -3.6), ln, r, 10, axis=0))
    parts.append(sphere('chrome', (14.4, 18.6, -3.6), 0.45, 5, 8))
    return parts


def biscuit_tin():
    """A round biscuit tin, 22 cm across and 9 high, in a red tartan with
    a medallion of flowers on the lid; the lid sits a touch askew.
    Centred."""
    r = 11.0
    parts = [textured_wrap('tins', (0.0, 0.0, 0.0), r, 0.3, 7.6, cell_uv(TINS['tartan'], TINS_SIZE), 40),
             lathe('tin_silver', [(0, 0.0), (r - 0.4, 0.0), (r + 0.1, 0.3), (r + 0.1, 0.5), (r, 0.6), (0, 0.6)], 40),
             lathe('tin_silver', [(r - 0.4, 7.4), (r - 0.4, 7.9), (0, 7.9)], 40)]
    lid = [textured_wrap('tins', (0.0, 0.0, 0.0), r + 0.35, 7.0, 9.0, cell_uv(TINS['tartan'], TINS_SIZE), 40),
           lathe('tin_silver', [(r + 0.25, 6.9), (r + 0.55, 7.05), (r + 0.55, 7.25), (r + 0.3, 7.3)], 40),
           lathe('tin_silver', [(r + 0.3, 8.9), (r + 0.45, 9.1), (r + 0.1, 9.25), (r - 0.2, 9.2)], 40),
           textured_disc_uv('tins', (0.0, 9.22, 0.0), r - 0.1, cell_uv(TINS['lid'], TINS_SIZE), 40)]
    parts += xfs(lid, rot('z', 2.5) @ rot('y', 25.0), offset=(0.5, 0.25, -0.2))
    return parts


def toaster():
    """A chrome two-slice toaster, 28 x 18 x 15 cm: a rounded chrome body
    between brown bakelite ends, two slots with dark insides, a lever and a
    browning knob at one end, little feet and a cable. Slots run along X;
    centred."""
    parts = [box('chrome', (-12.0, 1.4, -7.5), (12.0, 18.0, 7.5), 4.0, puff=0.3, rounds=4, inner=3)]
    for sx in (-1.0, 1.0):
        parts.append(box('bakelite_brown', (sx * 12.0 - 1.4, 1.0, -7.8), (sx * 12.0 + 1.4, 17.4, 7.8), 2.5,
                         rounds=3))
    for z in (-3.2, 3.2):
        parts += [box('recess_dark', (-10.0, 14.0, z - 1.4), (10.0, 18.2, z + 1.4), 0.5, rounds=1),
                  box('steel_dark', (-10.4, 17.6, z - 1.7), (10.4, 18.35, z - 1.3), 0.2, rounds=1),
                  box('steel_dark', (-10.4, 17.6, z + 1.3), (10.4, 18.35, z + 1.7), 0.2, rounds=1)]
    parts += [box('recess_dark', (13.3, 6.0, -0.4), (13.5, 14.0, 0.4), 0.1, rounds=1),
              box('bakelite_brown', (13.2, 12.0, -1.6), (16.4, 13.6, 1.6), 0.6, rounds=2),
              cylinder('bakelite_brown', (13.3, 5.0, 4.5), 2.2, 1.4, 16, axis=0),
              box('plastic_cream', (15.4, 4.85, 4.3), (15.55, 6.2, 4.7), 0.05, rounds=1),
              box('steel_dark', (-11.0, 0.8, -6.0), (11.0, 1.4, 6.0), 0.2, rounds=1)]
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            parts.append(cylinder('rubber_black', (sx * 10.0, 0.0, sz * 5.6), 1.0, 0.8, 10))
    parts += tube('cable_white', bezier((-13.4, 2.4, 0.0), (-17.0, 1.4, 0.0), (-17.0, 0.4, 6.0), (-24.0, 0.4, 10.0), 12),
                  0.35, 6)
    return parts


def wall_phone():
    """A wall-mounted telephone in orange plastic: a rounded body with a
    finger-wheel dial, the handset hung upright on its left side, its
    coiled cord dropping in a loop below. Its back is at z = 0, the
    bottom of the cord's loop on y 0 (the body's foot 24 cm above), centred
    across; faces +Z."""
    O = 'plastic_orange'
    y0 = 24.0
    parts = [box(O, (-8.5, y0, 0.0), (8.5, y0 + 21.0, 7.0), 2.6, puff=0.3, rounds=4, inner=3),
             box('plastic_cream', (-8.0, y0 + 0.5, 0.0), (8.0, y0 + 20.5, 0.6), 0.3, rounds=1)]
    c = np.array([2.0, y0 + 11.0, 7.0])
    dial = [cylinder('plastic_cream', (0.0, 0.0, 0.0), 0.3, 4.6, 32, axis=2),
            cylinder(O, (0.0, 0.0, 0.3), 0.45, 4.4, 32, axis=2),
            cylinder('plastic_cream', (0.0, 0.0, 0.7), 0.15, 1.6, 20, axis=2),
            cylinder('chrome', (0.0, 0.0, 0.7), 0.1, 1.9, 20, axis=2)]
    for k in range(10):
        a = math.radians(60.0 + 30.0 * k)
        dial.append(cylinder('recess_dark', (3.2 * math.cos(a), 3.2 * math.sin(a), 0.5), 0.3, 0.7, 12, axis=2))
    dial += tube('chrome', bezier((4.5, -1.4, 0.9), (5.0, -2.4, 1.4), (4.2, -3.1, 1.4), (3.6, -2.7, 0.9), 6), 0.18, 6)
    parts += xfs(dial, offset=c)
    # the handset, upright against the left side, on a hook
    parts.append(box('chrome', (-9.5, y0 + 15.0, 2.6), (-8.0, y0 + 16.4, 5.0), 0.3, rounds=2))
    hp = bezier((-11.0, y0 + 19.5, 4.6), (-12.3, y0 + 13.0, 4.6), (-12.3, y0 + 7.0, 4.6), (-11.0, y0 + 0.5, 4.6), 14)
    parts += sweep(O, hp, squircle(1.0, 1.0, 3.0, 14), up=(0.0, 0.0, 1.0), scale=[(1.2, 1.8)] * 14, caps=True)
    for y, s in ((y0 + 19.5, 1.0), (y0 + 0.5, -1.0)):
        cup = lathe(O, [(0, 0.0), (2.6, 0.0), (2.9, 0.7), (2.7, 2.3), (1.4, 3.4), (0, 3.6)], 20, smooth=50.0)
        parts.append(xf(cup, rot('z', 90.0 + 10.0 * s), offset=(-9.8, y, 4.6)))
    # the coiled cord from the handset's foot down and back up into the body
    guide = np.vstack([bezier((-11.5, y0 - 1.0, 4.6), (-12.0, 8.0, 5.0), (-8.0, 1.5, 7.0), (-3.0, 1.0, 6.0), 16),
                       bezier((-3.0, 1.0, 6.0), (2.0, 0.6, 5.0), (4.0, 10.0, 4.0), (3.0, y0 + 0.2, 3.6), 16)[1:]])
    ups = transport_ups(guide)
    tan = m70._tangents(guide, False)
    seg = np.linalg.norm(np.diff(guide, axis=0), axis=1)
    cum = np.concatenate([[0.0], np.cumsum(seg)])
    pitch = 0.5
    pts = []
    for s in np.linspace(0.0, cum[-1], int(cum[-1] / pitch * 6)):
        i = min(np.searchsorted(cum, s), len(guide) - 1)
        side = np.cross(tan[i], ups[i])
        a = 2.0 * math.pi * s / pitch
        pts.append(guide[i] + (ups[i] * math.cos(a) + side * math.sin(a)) * 0.55)
    parts += tube(O, np.array(pts), 0.21, 4, caps=False)
    return settle(xfs(parts, offset=(2.3, 0.0, 0.0)), wall=True)


def notice_rota_board():
    """A cork notice board, 90 x 60 cm in a teak frame, crowded with the
    break room's paper: the tea rota, a PLEASE WASH UP sign with a plea
    scribbled under it, a takeaway menu, a postcard, sticky notes, a
    shopping list and a receipt, held by coloured drawing pins, some
    corners curling. Its back is at z = 0, its bottom edge on y 0; faces
    +Z."""
    w, h = 90.0, 60.0
    parts = [box('cork', (-w / 2.0 + 1.0, 1.0, 0.0), (w / 2.0 - 1.0, h - 1.0, 1.4), 0.2, rounds=1)]
    loop = [(a, h / 2.0 + b, 1.2) for a, b in rounded_loop(w / 2.0 - 1.4, h / 2.0 - 1.4, 1.0, 3)]
    parts += sweep('wood_teak', loop, rrect(1.6, 1.4, 0.6, 2), up=(0.0, 0.0, 1.0), closed=True)
    zf = 1.45
    rng = np.random.default_rng(1976)
    pins = ['plastic_red', 'plastic_blue', 'plastic_yellow', 'plastic_green', 'plastic_white']
    items = (('rota', 21.0, (-28.0, 30.0), -1.5, 1),
             ('wash_up', 21.0, (0.0, 46.0), 2.0, 2),
             ('menu', 15.0, (26.0, 36.0), 4.0, 1),
             ('postcard', 15.0, (2.0, 24.0), -6.0, 1),
             ('note_yellow', 8.0, (-6.0, 11.0), 8.0, 1),
             ('note_pink', 7.5, (36.0, 12.0), -5.0, 1),
             ('list', 10.0, (16.0, 11.0), 3.0, 1),
             ('receipt', 5.0, (-12.0, 46.0), 9.0, 1),
             ('drawing', 13.0, (-34.0, 9.0), -3.0, 1))
    for k, (key, wd, (x, y), a, npins) in enumerate(items):
        cell = NOTES[key]
        ht = wd * (cell[3] - cell[1]) / (cell[2] - cell[0])
        sheet = paper('notes', cell, NOTES_SIZE, wd, curl=rng.uniform(0.0, 1.0), lift=rng.uniform(0.3, 1.8), seed=k + 20)
        parts += xfs(sheet, rot('z', a), offset=(x, y, zf + 0.06 * k))
        for p in range(npins):
            local = np.array([(-0.3 + 0.6 * p) * wd if npins > 1 else rng.uniform(-1.0, 1.0), ht / 2.0 - 1.3, 0.0])
            q = np.array([x, y, 0.0]) + rot('z', a) @ local
            mat = pins[int(rng.integers(0, len(pins)))]
            parts += [cylinder(mat, (q[0], q[1], zf + 0.5), 0.45, 0.75, 12, axis=2),
                      cylinder(mat, (q[0], q[1], zf + 0.9), 0.35, 0.45, 10, axis=2),
                      lathe(mat, [(0, 0.0), (0.45, 0.0), (0.2, 0.6), (0, 0.7)], 10)]
            parts[-1] = xf(parts[-1], rot('x', 90.0), offset=(q[0], q[1], zf + 1.25))
    for k in range(5):
        x, y = rng.uniform(-40, 40), rng.uniform(4, 56)
        parts.append(cylinder(pins[k], (x, y, zf), 0.5, 0.75, 12, axis=2))
    return settle(parts, wall=True)


def pedal_bin():
    """A pedal bin, 41 cm tall: an orange enamel drum on a black base ring,
    a chrome lid hinged at the back, a chrome foot pedal at the front, a
    black liner folded over the rim and peeping out. Pedal +Z; centred."""
    r = 13.5
    parts = [lathe('enamel_orange', [(0, 1.5), (r - 0.6, 1.5), (r, 2.4), (r, 36.0), (r - 0.3, 36.6), (0, 36.6)], 40,
                   smooth=40.0),
             lathe('plastic_black', [(0, 0.0), (r - 0.4, 0.0), (r + 0.3, 0.8), (r + 0.3, 3.0), (r - 0.2, 3.4), (0, 3.4)],
                   40, smooth=40.0)]
    ph = np.linspace(0, 2 * math.pi, 41)
    P = np.zeros((41, 3, 3))
    for i, a in enumerate(ph):
        wob = 0.35 * math.sin(7 * a) + 0.2 * math.sin(13 * a + 1.0)
        for j, (dr, y) in enumerate(((0.0, 36.6), (0.5 + wob, 36.9), (0.5 + wob * 1.4, 34.0 + 0.8 * math.sin(5 * a)))):
            P[i, j] = ((r + dr) * math.sin(a), y, (r + dr) * math.cos(a))
    parts += surface('bin_liner', P, double=True, gap=0.05)
    lid = [lathe('chrome', [(0, 39.8), (6.0, 39.6), (11.0, 38.6), (r + 0.4, 37.2), (r + 0.6, 36.6), (r + 0.3, 36.4)],
                 40, smooth=40.0),
           box('chrome', (-2.5, 35.6, -r - 1.6), (2.5, 37.4, -r + 0.4), 0.4, rounds=2)]
    parts += xfs(lid, offset=(0.0, 0.4, 0.0))
    parts += [box('chrome', (-1.2, 1.0, r - 1.0), (1.2, 2.2, r + 6.5), 0.4, rounds=2),
              box('rubber_black', (-4.0, 1.8, r + 4.0), (4.0, 3.0, r + 8.0), 0.5, rounds=2),
              box('chrome', (-1.0, 3.0, -r - 0.8), (1.0, 34.0, -r + 0.2), 0.3, rounds=2)]
    return parts


def tea_urn():
    """A stainless tea urn, about 52 cm tall: a drum on a ring of three
    black feet, two black bakelite carrying handles, a domed lid with a
    knob, a gauge glass down its front, a chrome tap with a black lever, a
    drip tray, a pilot light and a cable. Tap +Z; centred."""
    r = 15.0
    S = 'stainless'
    parts = [lathe(S, [(0, 4.0), (r - 1.0, 4.0), (r, 5.2), (r, 42.0), (r - 0.6, 43.0), (0, 43.0)], 40, smooth=40.0),
             lathe('stainless_brushed', [(r + 0.05, 20.0), (r + 0.05, 21.0)], 40),
             lathe(S, [(0, 42.6), (r - 0.4, 42.6), (r - 0.2, 43.4), (r - 2.0, 46.2), (6.0, 48.0), (0, 48.4)], 40,
                   smooth=40.0),
             lathe('bakelite_brown', [(0, 48.2), (2.0, 48.2), (2.2, 49.4), (1.2, 50.4), (2.4, 51.2), (1.6, 52.4),
                                      (0, 52.6)], 18, smooth=50.0)]
    for k in range(3):
        a = math.radians(60.0 + 120.0 * k)
        foot = lathe('bakelite_brown', [(0, 0.0), (1.8, 0.0), (1.4, 4.2), (0, 4.2)], 12)
        parts.append(xf(foot, None, offset=((r - 3.0) * math.sin(a), 0.0, (r - 3.0) * math.cos(a))))
    for sx in (-1.0, 1.0):
        hp = bezier((sx * r, 36.0, -3.0), (sx * (r + 5.0), 36.5, -3.0), (sx * (r + 5.0), 36.5, 3.0), (sx * r, 36.0, 3.0), 10)
        parts += tube('bakelite_brown', hp, 0.9, 8)
    # gauge glass, tap, drip tray
    gx = -5.0
    gz = math.sqrt(r * r - gx * gx)
    parts += [tube('glass_clear', [(gx, 10.0, gz + 1.4), (gx, 38.0, gz + 1.4)], 0.6, 10),
              tube('coffee_milky', [(gx, 10.0, gz + 1.4), (gx, 27.0, gz + 1.4)], 0.45, 8),
              box('chrome', (gx - 1.0, 8.6, gz - 0.4), (gx + 1.0, 10.4, gz + 2.4), 0.4, rounds=2),
              box('chrome', (gx - 1.0, 37.6, gz - 0.4), (gx + 1.0, 39.4, gz + 2.4), 0.4, rounds=2)]
    parts += [cylinder('chrome', (3.0, 12.0, r - 0.5), 4.0, 1.3, 16, axis=2),
              lathe('chrome', [(0, 0.0), (1.4, 0.0), (1.2, 4.0), (0.8, 4.4), (0, 4.4)], 14)]
    parts[-1] = xf(parts[-1], rot('x', 180.0), offset=(3.0, 12.6, r + 3.6))
    parts += [box('chrome', (2.0, 12.6, r + 2.2), (4.0, 15.0, r + 4.6), 0.5, rounds=2),
              xf(box('bakelite_brown', (-0.8, 0.0, -0.8), (0.8, 7.0, 0.8), 0.4, rounds=2), rot('z', -25.0),
                 offset=(3.0, 14.6, r + 3.4)),
              box(S, (-5.0, 0.0, r - 1.0), (11.0, 1.2, r + 8.0), 0.5, rounds=2),
              box('stainless_brushed', (-4.4, 1.0, r - 0.4), (10.4, 1.3, r + 7.4), 0.2, rounds=1),
              cylinder('pilot_red', (9.0, 8.0, math.sqrt(r * r - 81.0) - 0.3), 0.7, 0.6, 12, axis=2)]
    parts += tube('rubber_black', bezier((0.0, 8.0, -r + 0.3), (0.0, 6.0, -r - 6.0), (6.0, 0.4, -r - 8.0),
                                         (14.0, 0.4, -r - 14.0), 12), 0.4, 6)
    return parts


# --- the lounge: beanbags, bookshelves and what fills them ---------------------------

MATERIALS.update({
    'vinyl_orange': ((0.80, 0.30, 0.05), (0.9, 0.9, 0.9), 500.0, 0.20, 0.0),
    'vinyl_brown': ((0.24, 0.12, 0.05), (0.9, 0.9, 0.9), 500.0, 0.20, 0.0),
    'vinyl_avocado': ((0.40, 0.43, 0.14), (0.9, 0.9, 0.9), 500.0, 0.22, 0.0),
    'cord_mustard': ((0.72, 0.50, 0.12), (0.05, 0.05, 0.05), 6.0, 0.86, 0.0, ('map_Kd cord_mustard.png',)),
    'cord_brown': ((0.30, 0.17, 0.08), (0.05, 0.05, 0.05), 6.0, 0.86, 0.0, ('map_Kd cord_brown.png',)),
    'cord_avocado': ((0.40, 0.42, 0.15), (0.05, 0.05, 0.05), 6.0, 0.86, 0.0, ('map_Kd cord_avocado.png',)),
    'cord_orange': ((0.74, 0.32, 0.08), (0.05, 0.05, 0.05), 6.0, 0.86, 0.0, ('map_Kd cord_orange.png',)),
    'wood_walnut': ((0.30, 0.19, 0.11), (0.6, 0.6, 0.6), 200.0, 0.34, 0.0, ('map_Kd wood_walnut.png',)),
    'hardboard': ((0.26, 0.17, 0.10), (0.1, 0.1, 0.1), 10.0, 0.80, 0.0),
    'lacquer_orange': ((0.84, 0.33, 0.05), (1.0, 1.0, 1.0), 700.0, 0.10, 0.0),
    'lacquer_white': ((0.90, 0.89, 0.85), (1.0, 1.0, 1.0), 700.0, 0.10, 0.0),
    'glass_smoked': ((0.16, 0.13, 0.10), (1.0, 1.0, 1.0), 900.0, 0.04, 0.0, ('d 0.5',)),
    'decanter_glass': ((0.84, 0.88, 0.87), (1.0, 1.0, 1.0), 900.0, 0.03, 0.0, ('d 0.3',)),
    'whisky': ((0.55, 0.26, 0.05), (1.0, 1.0, 1.0), 900.0, 0.04, 0.0, ('d 0.75',)),
    'paper_page': ((0.86, 0.82, 0.70), (0.03, 0.03, 0.03), 6.0, 0.92, 0.0),
    'paper_page_old': ((0.80, 0.70, 0.50), (0.03, 0.03, 0.03), 6.0, 0.94, 0.0),
    'books': ((0.45, 0.30, 0.22), (0.2, 0.2, 0.2), 30.0, 0.62, 0.0, ('map_Kd book_spines.png',)),
    'binder_pvc': ((0.25, 0.25, 0.35), (0.8, 0.8, 0.8), 300.0, 0.30, 0.0, ('map_Kd book_spines.png',)),
    'glaze_brown': ((0.30, 0.16, 0.07), (1.0, 1.0, 1.0), 600.0, 0.10, 0.0),
    'glaze_orange': ((0.80, 0.36, 0.08), (1.0, 1.0, 1.0), 600.0, 0.10, 0.0),
    'glaze_green': ((0.24, 0.36, 0.16), (1.0, 1.0, 1.0), 600.0, 0.12, 0.0),
    'glaze_cream': ((0.88, 0.82, 0.66), (1.0, 1.0, 1.0), 600.0, 0.12, 0.0),
})
TEXTURED.update({'cord_mustard': 14.0, 'cord_brown': 14.0, 'cord_avocado': 14.0, 'cord_orange': 14.0,
                 'wood_walnut': 80.0})


def _corduroy(base, seed, size=256):
    """Jumbo corduroy: 32 fat wales across the picture running up it, deep
    grooves between, the pile's sheen wandering, and the wales flattened
    and paler where people have sat."""
    rng = np.random.default_rng(seed)
    x = np.arange(size)[None, :].astype(np.float64)
    rib = np.abs(np.sin(np.pi * x / 8.0)) ** 0.6
    pile = band_noise(rng, (size, size), 16, 120, 0.4)
    sheen = band_noise(rng, (size, size), 2, 10, 1.2)
    wear = np.clip(band_noise(rng, (size, size), 1, 4, 1.5) - 1.1, 0, None)
    flat = np.clip(wear * 0.45, 0, 0.4)
    v = (0.50 + 0.50 * rib) * (1 - flat) + 0.85 * flat
    v = v * (1 + 0.05 * pile + 0.07 * sheen)
    out = srgb(base) * v[..., None]
    out = out + srgb((220, 210, 180)) * np.clip(wear * 0.05, 0, 0.06)[..., None]
    return _img(out)


def cord_mustard(seed=341):
    return _corduroy((196, 140, 36), seed)


def cord_brown(seed=342):
    return _corduroy((104, 60, 30), seed)


def cord_avocado(seed=343):
    return _corduroy((118, 124, 42), seed)


def cord_orange(seed=344):
    return _corduroy((200, 92, 26), seed)


def wood_walnut(size=512, seed=345):
    """Crown-cut walnut veneer: a dark chocolate ground, paler streaks and
    the cathedral figure of the cut."""
    rng = np.random.default_rng(seed)
    out = _grain(size, rng, srgb((150, 102, 64)), srgb((46, 27, 15)), rings=0.028, figure=0.22)
    return _img(out)


BOOK_SIZE = (512, 512)
#: What each spine in book_spines.png is.
BOOK_KIND = ['hard'] * 8 + ['paper'] * 8 + ['binder'] * 3 + ['lever'] * 2 + ['boxfile'] * 2 + ['pamphlet']
_HARD = [(112, 30, 26), (30, 42, 82), (32, 72, 46), (168, 118, 70), (36, 32, 30), (186, 138, 44),
         (92, 54, 30), (214, 198, 160)]
_PAPER = [(224, 112, 32), (64, 132, 72), (232, 226, 210), (62, 112, 170), (232, 192, 48), (186, 44, 32),
          (104, 54, 112), (36, 34, 34)]
_BIND = [(26, 26, 30), (34, 64, 146), (168, 34, 30), (122, 122, 118), (42, 102, 62)]


def book_cell(k):
    """Spine *k*'s picture and the plain swatch of its cover colour beside
    it, as pixel boxes in book_spines.png: spines 0-15 are books (28 x 256),
    16-23 files (60 x 256)."""
    if k < 16:
        x = k * 32
        return (x, 0, x + 28, 256), (x + 29, 8, x + 31, 248)
    x = (k - 16) * 64
    return (x, 256, x + 60, 512), (x + 61, 264, x + 63, 504)


def _letters(d, cx, y0, y1, size, rng, fill):
    """A column of letter-like blocks down a spine (unreadable on purpose)."""
    y = y0
    while y < y1 - size:
        for _ in range(int(rng.integers(2, 8))):
            if y > y1 - size:
                break
            w = size * rng.uniform(0.55, 1.0) / 2.0
            d.rectangle((cx - w, y, cx + w, y + size * 0.8), fill=fill)
            y += size
        y += size * 0.9


def _typed(d, x0, x1, y, h, rng, ink):
    """A typed line on a label: little blocks along a baseline."""
    x = x0
    while x < x1 - h:
        for _ in range(int(rng.integers(2, 7))):
            if x > x1 - h:
                break
            d.rectangle((x, y - h, x + h * 0.6, y), fill=ink)
            x += h * 0.8
        x += h * 0.9


def book_spines(seed=346):
    """The spines of the shelves' books and files: cloth hardbacks with gilt
    bands and lettering, sun-faded paperbacks with creased spines, PVC
    ring binders and lever-arch files with typed and felt-pen labels,
    marbled box files and a kraft pamphlet box. No real titles: the
    lettering is blocks."""
    rng = np.random.default_rng(seed)
    s = 2
    img = Image.new('RGB', (BOOK_SIZE[0] * s, BOOK_SIZE[1] * s), (128, 110, 90))
    d = ImageDraw.Draw(img)
    gold = (206, 170, 84)
    for k in range(24):
        rect, sw = book_cell(k)
        x0, y0, x1, y1 = (v * s for v in rect)
        w, h = x1 - x0, y1 - y0
        cx = (x0 + x1) / 2
        kind = BOOK_KIND[k]
        if kind == 'hard':
            bg = _HARD[k]
            ink = (60, 40, 20) if k == 7 else gold
            d.rectangle((x0, y0, x1, y1), fill=bg)
            for yy in (y0 + 10 * s, y0 + 14 * s, y1 - 14 * s, y1 - 10 * s):
                d.rectangle((x0, yy, x1, yy + 1.2 * s), fill=ink)
            if k % 3 == 0:
                d.rectangle((x0 + 3 * s, y0 + 28 * s, x1 - 3 * s, y0 + 120 * s), fill=(30, 20, 14))
                _letters(d, cx, y0 + 34 * s, y0 + 114 * s, 8 * s, rng, gold)
            elif k == 7:
                for yy, c in ((y0 + 40 * s, (180, 60, 30)), (y0 + 48 * s, (60, 90, 120))):
                    d.rectangle((x0, yy, x1, yy + 6 * s), fill=c)
                _letters(d, cx, y0 + 62 * s, y0 + 150 * s, 9 * s, rng, ink)
            else:
                _letters(d, cx, y0 + 26 * s, y0 + 136 * s, 9 * s, rng, ink)
            _letters(d, cx, y0 + 156 * s, y0 + 205 * s, 6 * s, rng, ink)
            if k % 2:
                d.ellipse((cx - 5 * s, y1 - 30 * s, cx + 5 * s, y1 - 20 * s), outline=ink, width=s)
            else:
                d.rectangle((cx - 4 * s, y1 - 30 * s, cx + 4 * s, y1 - 22 * s), fill=ink)
        elif kind == 'paper':
            bg = _PAPER[k - 8]
            dark = sum(bg) < 300
            ink = (240, 236, 224) if dark or k in (8, 13) else (28, 26, 26)
            d.rectangle((x0, y0, x1, y1), fill=bg)
            band = (240, 236, 224) if k % 2 else (30, 28, 28)
            if k % 3 == 0:
                d.rectangle((x0, y0 + 20 * s, x1, y0 + 120 * s), fill=band)
                _letters(d, cx, y0 + 26 * s, y0 + 116 * s, 8 * s, rng, bg)
            else:
                _letters(d, cx, y0 + 16 * s, y0 + 150 * s, 8 * s, rng, ink)
            _letters(d, cx, y0 + 168 * s, y0 + 212 * s, 6 * s, rng, ink)
            shape = k % 3
            mk = (cx - 5 * s, y1 - 28 * s, cx + 5 * s, y1 - 18 * s)
            if shape == 0:
                d.ellipse(mk, fill=ink)
            elif shape == 1:
                d.polygon([(cx, mk[1]), (mk[2], mk[3]), (mk[0], mk[3])], fill=ink)
            else:
                d.polygon([(cx, mk[1]), (mk[2], (mk[1] + mk[3]) / 2), (cx, mk[3]), (mk[0], (mk[1] + mk[3]) / 2)],
                          fill=ink)
            for _ in range(int(rng.integers(1, 4))):
                xx = x0 + rng.uniform(0.25, 0.75) * w
                ya = y0 + rng.uniform(0.05, 0.5) * h
                d.line((xx, ya, xx + rng.uniform(-2, 2) * s, ya + rng.uniform(0.2, 0.45) * h),
                       fill=(236, 230, 214), width=s)
        elif kind in ('binder', 'lever'):
            bg = _BIND[k - 16]
            d.rectangle((x0, y0, x1, y1), fill=bg)
            for q in range(6):
                d.rectangle((x0 + w * (0.18 + q * 0.01), y0, x0 + w * (0.2 + q * 0.01), y1),
                            fill=tuple(min(255, c + 34 - q * 5) for c in bg))
            lx0, lx1 = x0 + w * 0.16, x1 - w * 0.16
            ly0, ly1 = y0 + h * (0.08 if kind == 'binder' else 0.12), y0 + h * (0.44 if kind == 'binder' else 0.4)
            d.rectangle((lx0 - 2 * s, ly0 - 2 * s, lx1 + 2 * s, ly1 + 2 * s), fill=(196, 196, 196))
            d.rectangle((lx0, ly0, lx1, ly1), fill=(236, 232, 220))
            if k % 2:
                for q in range(3):
                    _typed(d, lx0 + 3 * s, lx1 - 3 * s, ly0 + (14 + 13 * q) * s, 5 * s, rng, (40, 40, 50))
            else:
                for q in range(2):
                    scribble(d, lx0 + 3 * s, ly0 + (20 + 22 * q) * s, (lx1 - lx0) - 6 * s, 8 * s, rng,
                             ink=(20, 30, 110), pen=2 * s)
            if kind == 'lever':
                r = w * 0.2
                cy = y0 + h * 0.8
                d.ellipse((cx - r - 2 * s, cy - r - 2 * s, cx + r + 2 * s, cy + r + 2 * s), fill=(200, 200, 198))
                d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(16, 16, 18))
            else:
                d.rectangle((x0, y1 - 12 * s, x1, y1 - 9 * s), fill=tuple(int(c * 0.7) for c in bg))
        elif kind == 'boxfile':
            d.rectangle((x0, y0, x1, y1), fill=(30, 66, 46) if k == 21 else (110, 30, 28))
        else:
            d.rectangle((x0, y0, x1, y1), fill=(176, 136, 90))
            d.rectangle((x0 + w * 0.15, y0 + h * 0.1, x1 - w * 0.15, y0 + h * 0.3), fill=(236, 232, 220))
            for q in range(2):
                scribble(d, x0 + w * 0.2, y0 + h * 0.1 + (22 + 20 * q) * s, w * 0.6, 8 * s, rng, ink=(10, 10, 10),
                         pen=2 * s)
            d.ellipse((cx - w * 0.15, y0 + h * 0.75, cx + w * 0.15, y0 + h * 0.75 + w * 0.3), fill=(40, 30, 22))
        swatch = {'hard': _HARD[k % 8], 'paper': _PAPER[k % 8]}.get(kind)
        if kind in ('binder', 'lever'):
            swatch = _BIND[k - 16]
        elif kind == 'boxfile':
            swatch = (104, 104, 98)
        elif kind == 'pamphlet':
            swatch = (176, 136, 90)
        d.rectangle(tuple(v * s for v in sw), fill=swatch)
    img = img.resize(BOOK_SIZE, Image.LANCZOS)
    arr = np.asarray(img, dtype=np.float64)
    # the box files' marbling and cloth, drawn as fields
    y, x = np.mgrid[0:512, 0:512].astype(np.float64)
    warp = band_noise(rng, (512, 512), 2, 14, 1.0)
    marble = np.sin(x * 0.12 + y * 0.05 + warp * 3.0) * np.sin(y * 0.03 - x * 0.04 + warp * 2.0)
    vein = np.clip(1.0 - np.abs(marble) * 5.0, 0, 1)
    for k in (21, 22):
        (x0, y0, x1, y1), _ = book_cell(k)
        sel = (slice(y0 + 18, y1 - 18), slice(x0, x1))
        base = np.where(marble[sel] > 0.0, 70.0, 150.0)[..., None] * np.array([1.0, 1.0, 0.95])
        arr[sel] = base * (1 - 0.7 * vein[sel][..., None]) + 235 * 0.7 * vein[sel][..., None]
        lx0, lx1, ly0, ly1 = x0 + 10, x1 - 10, y0 + 40, y0 + 92
        arr[ly0 - 3:ly1 + 3, lx0 - 3:lx1 + 3] = (180, 140, 60)
        arr[ly0:ly1, lx0:lx1] = (236, 232, 220)
    lab = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))
    d = ImageDraw.Draw(lab)
    for k in (21, 22):
        (x0, y0, x1, y1), _ = book_cell(k)
        _typed(d, x0 + 14, x1 - 14, y0 + 58, 4, rng, (40, 40, 50))
        _typed(d, x0 + 14, x1 - 20, y0 + 72, 4, rng, (40, 40, 50))
        scribble(d, x0 + 14, y0 + 86, 30, 5, rng, ink=(150, 20, 20), pen=1)
    arr = np.asarray(lab, dtype=np.float64)
    cloth = band_noise(rng, (512, 512), 60, 250, 0.3)
    fade = np.clip(1.0 - (y % 256) / 120.0, 0, 1) * 0.12
    arr = arr * (1 + 0.05 * cloth[..., None])
    arr = arr * (1 - fade[..., None]) + np.array([236, 226, 200]) * fade[..., None]
    return Image.fromarray(np.clip(arr * np.array([1.0, 0.99, 0.95]), 0, 255).astype(np.uint8))


MODEL_TEXTURES.update({'cord_mustard.png': cord_mustard, 'cord_brown.png': cord_brown,
                       'cord_avocado.png': cord_avocado, 'cord_orange.png': cord_orange,
                       'wood_walnut.png': wood_walnut, 'book_spines.png': book_spines})
MAP_PARAMS.update({'cord_mustard': (0.88, 0.05, 1.0, 0.9, 0.0, 0.0), 'cord_brown': (0.88, 0.05, 1.0, 0.9, 0.0, 0.0),
                   'cord_avocado': (0.88, 0.05, 1.0, 0.9, 0.0, 0.0), 'cord_orange': (0.88, 0.05, 1.0, 0.9, 0.0, 0.0),
                   'wood_walnut': (0.34, 0.12, 0.4, 0.7, 0.0, 0.0),
                   'book_spines': (0.62, 0.10, 0.2, 0.5, 0.0, 0.0)})


# --- beanbags -----------------------------------------------------------------------

def beanbag(material, seed, cord=False):
    """A beanbag, about 95 across and 60 high, slumped as if just got up
    from: a seat hollow pressed into its top a little forward of the
    middle, the back risen behind it, the front sagged forward, creases
    fanning out of the hollow (sharp in vinyl, soft in corduroy), six
    panels joined by piped seams under a round top panel. Front +Z;
    centred, on y 0."""
    rng = np.random.default_rng(seed)
    prof = np.array([(0.4, 58.0), (14.0, 57.0), (28.0, 53.0), (39.0, 45.0), (46.0, 34.0), (49.5, 22.0),
                     (49.0, 11.0), (46.0, 3.5), (38.0, 0.5), (24.0, 0.0), (1.0, 0.0)])
    seg = np.linalg.norm(np.diff(prof, axis=0), axis=1)
    cum = np.concatenate([[0.0], np.cumsum(seg)])
    nu, nv = 56, 30
    sv = np.linspace(0.0, cum[-1], nv)
    rr = np.interp(sv, cum, prof[:, 0])
    yy = np.interp(sv, cum, prof[:, 1])
    th = np.linspace(0.0, 2 * math.pi, nu + 1)
    harm = [(n, rng.uniform(0.01, 0.035) / n ** 0.3, rng.uniform(0, 6.28)) for n in (2, 3, 5, 7)]
    sharp = 0.0 if cord else 1.0
    dx, dz = rng.uniform(-4, 4), rng.uniform(4, 9)
    nwr = int(rng.integers(7, 11))
    ph = rng.uniform(0, 6.28)
    P = np.zeros((nu + 1, nv, 3))
    for i, a in enumerate(th):
        lump = 1.0 + sum(amp * math.sin(n * a + p) for n, amp, p in harm)
        for j in range(nv):
            r, y = rr[j] * lump, yy[j]
            x, z = r * math.sin(a), r * math.cos(a)
            up = np.clip((y - 14.0) / 30.0, 0, 1)
            dist = math.hypot(x - dx, z - dz)
            y -= 31.0 * math.exp(-(dist / 23.0) ** 2) * up
            y += 11.0 * math.exp(-((z + 26.0) / 15.0) ** 2) * up * (1.0 - math.exp(-(x / 30.0) ** 2) * 0.3)
            y -= 6.0 * math.exp(-((x - dx) / 26.0) ** 2) * max(z, 0.0) / 48.0 * up
            fw = math.exp(-((y - 18.0) / 13.0) ** 2) * max(math.cos(a), 0.0)
            z += 8.0 * fw - 4.0 * up
            x *= 1.0 + 0.05 * math.exp(-((y - 26.0) / 16.0) ** 2)
            # creases fanning out of the hollow
            al = math.atan2(z - dz, x - dx)
            wave = math.sin(nwr * al + ph + 0.8 * math.sin(3 * al))
            wave = (np.sign(wave) * abs(wave) ** 0.4) if sharp else wave
            band = math.exp(-((dist - 24.0) / 9.0) ** 2) * up
            y += 1.6 * wave * band * (0.8 + 0.4 * sharp)
            # sag folds round the foot
            y += 0.6 * math.sin(a * 9 + j) * math.exp(-((y - 8.0) / 6.0) ** 2) * (0.5 + 0.5 * sharp)
            P[i, j] = (x, max(y, 0.0), z)
    circ = 2 * math.pi * 44.0
    UV = np.zeros((nu + 1, nv, 2))
    UV[..., 0] = (np.arange(nu + 1)[:, None] / nu) * circ / 14.0
    UV[..., 1] = sv[None, :] / 14.0
    mesh = uv_surface(material, P, UV)
    if np.mean(np.einsum('ij,ij->i', mesh.n, mesh.v - mesh.v.mean(axis=0))) < 0:
        mesh = uv_surface(material, P, UV, flip=True)
    n = mesh.n.reshape(nu + 1, nv, 3)
    avg = n[0] + n[-1]
    avg /= np.maximum(np.linalg.norm(avg, axis=1, keepdims=True), 1e-9)
    n[0] = n[-1] = avg
    mesh.n = n.reshape(-1, 3)
    if not cord:
        mesh.uv = None
    parts = [mesh]
    N = n
    for k in range(6):
        i = int(round(k * nu / 6.0 + nu / 12.0))
        path = P[i, 4:nv - 2] + N[i, 4:nv - 2] * 0.2
        parts += tube(material, path, 0.45, 6)
    ring = P[:-1, 4] + N[:-1, 4] * 0.2
    parts += sweep(material, ring, circle(0.45, 6), up=(0.0, 1.0, 0.0), closed=True)
    return settle(parts)


# --- books, files and ornaments -----------------------------------------------------

def flatbox(material, lo, hi, uv=None):
    """A plain six-sided box (12 triangles); with *uv*, every corner wears
    that one texture point (a swatch of plain colour)."""
    lo, hi = np.asarray(lo, dtype=np.float64), np.asarray(hi, dtype=np.float64)
    verts, norms, faces = [], [], []
    for axis in range(3):
        a, b = [i for i in range(3) if i != axis]
        for side in (0, 1):
            n = np.zeros(3)
            n[axis] = 1.0 if side else -1.0
            base = len(verts)
            for p, q in ((0, 0), (1, 0), (1, 1), (0, 1)):
                v = lo.copy()
                v[axis] = hi[axis] if side else lo[axis]
                v[a] = hi[a] if p else lo[a]
                v[b] = hi[b] if q else lo[b]
                verts.append(v)
                norms.append(n)
            faces += [(base, base + 1, base + 2), (base, base + 2, base + 3)]
    mesh = wind_by_normals(Mesh(material, verts, norms, faces))
    if uv is not None:
        mesh.uv = np.tile(np.asarray(uv, dtype=np.float64), (len(mesh.v), 1))
    return mesh


def _swatch(k):
    (u0, v0), (u1, v1) = cell_uv(book_cell(k)[1], BOOK_SIZE)
    return ((u0 + u1) / 2.0, (v0 + v1) / 2.0)


def _spine(material, k, t, h, bulge=0.0, z=0.0):
    """Spine *k*'s picture across x 0..*t*, y 0..*h*, facing +Z at *z*,
    rounded out by *bulge*."""
    (u0, v0), (u1, v1) = cell_uv(book_cell(k)[0], BOOK_SIZE)
    n = 4 if bulge else 1
    P = np.zeros((n + 1, 2, 3))
    UV = np.zeros((n + 1, 2, 2))
    for i in range(n + 1):
        f = i / n
        for j, y in enumerate((0.0, h)):
            P[i, j] = (t * f, y, z + bulge * math.sin(math.pi * f))
            UV[i, j] = (u0 + (u1 - u0) * f, v0 + (v1 - v0) * j)
    mesh = uv_surface(material, P, UV)
    if np.mean(mesh.n[:, 2]) < 0:
        mesh = uv_surface(material, P, UV, flip=True)
    return mesh


def book(k, t, h, d, old=False):
    """One book or file as spine picture *k* says, *t* thick, *h* tall,
    *d* deep: its spine at z 0 facing +Z, its left side on x 0, standing on
    y 0. Hardbacks have boards proud of the page block; paperbacks are a
    block; files have boards round a block of paper."""
    kind = BOOK_KIND[k]
    sw = _swatch(k)
    pages = 'paper_page_old' if old else 'paper_page'
    if kind == 'hard':
        b = 0.22
        return [flatbox('books', (0.0, 0.0, -d), (b, h, -0.3), sw), flatbox('books', (t - b, 0.0, -d), (t, h, -0.3), sw),
                flatbox(pages, (b, 0.3, -d + 0.3), (t - b, h - 0.3, -0.4)),
                _spine('books', k, t, h, bulge=min(0.12 * t, 0.5), z=-0.35)]
    if kind == 'paper':
        return [flatbox('books', (0.0, 0.0, -d), (t, h, 0.0), sw),
                flatbox(pages, (0.06, h - 0.02, -d + 0.05), (t - 0.06, h + 0.02, -0.08)),
                _spine('books', k, t, h, z=0.01)]
    if kind in ('binder', 'lever'):
        b = 0.3
        return [flatbox('binder_pvc', (0.0, 0.0, -d), (b, h, 0.0), sw),
                flatbox('binder_pvc', (t - b, 0.0, -d), (t, h, 0.0), sw),
                flatbox('binder_pvc', (b, 0.0, -0.4), (t - b, h, 0.0), sw),
                flatbox('paper_white', (b + 0.2, 0.8, -d + 0.6), (t - b - 0.2, h - 1.4, -0.4)),
                _spine('binder_pvc', k, t, h, z=0.01)]
    return [flatbox('books', (0.0, 0.0, -d), (t, h, 0.0), sw), _spine('books', k, t, h, z=0.01)]


_SIZES = {'hard': ((2.2, 5.0), (19.5, 25.5), (14.0, 18.0)), 'paper': ((1.3, 3.4), (17.8, 19.8), (11.0, 11.5)),
          'binder': ((4.5, 6.0), (31.5, 31.5), (28.0, 28.0)), 'lever': ((7.5, 7.5), (32.0, 32.0), (28.5, 28.5)),
          'boxfile': ((8.0, 8.0), (34.5, 34.5), (25.0, 25.0)), 'pamphlet': ((8.0, 8.0), (30.0, 30.0), (24.0, 24.0))}
_CELLS = {'hard': range(0, 8), 'paper': range(8, 16), 'binder': range(16, 19), 'lever': range(19, 21),
          'boxfile': range(21, 23), 'pamphlet': range(23, 24)}


def _pick_book(kind, rng, clear, depth):
    (t0, t1), (h0, h1), (d0, d1) = _SIZES[kind]
    k = int(rng.choice(list(_CELLS[kind])))
    t, h, d = rng.uniform(t0, t1), rng.uniform(h0, h1), rng.uniform(d0, d1)
    return k, t, min(h, clear - 1.0), min(d, depth - 1.0)


def magazine_pile(rng, n, w=29.7, d=21.0):
    """*n* magazines lying in a loose pile, *w* across and *d* deep: their
    page edges, the top one's cover. Centred on x, z; on y 0."""
    parts, y = [], 0.0
    for q in range(n):
        th = rng.uniform(0.35, 0.8)
        a = rng.uniform(-5.0, 5.0)
        off = (rng.uniform(-1.2, 1.2), 0.0, rng.uniform(-1.0, 1.0))
        mag = [flatbox('paper_white', (-w / 2, y, -d / 2), (w / 2, y + th, d / 2))]
        if q == n - 1 or rng.random() < 0.3:
            (u0, v0), (u1, v1) = cell_uv(mag_cell(int(rng.integers(0, 4))), MAG_SIZE)
            mag.append(textured_quad('magazine', (-w / 2, y + th + 0.01, -d / 2), (0, 0, d), (w, 0, 0),
                                     ((u0, v0), (u1, v1))))
        parts += xfs(mag, rot('y', a), offset=off)
        y += th
    return parts


def ornament(name, rng):
    """A shelf ornament standing on y 0, centred: 'owl' (a glazed pottery
    owl), 'vase' (a tall stoneware vase), 'bowl', 'trophy' (a chrome cup on
    a plinth), 'decanter' (cut glass, a third full), 'weight' (an amber
    glass paperweight). Returns (parts, width)."""
    if name == 'owl':
        body = lathe('glaze_brown', [(0, 0.0), (4.2, 0.0), (5.0, 3.0), (4.8, 7.0), (3.9, 10.0), (3.6, 12.0),
                                     (2.4, 13.6), (0, 14.0)], 20, smooth=60.0)
        parts = [body]
        for sx in (-1.0, 1.0):
            parts += [xf(cylinder('glaze_cream', (0.0, 0.0, 0.0), 0.4, 1.4, 14, axis=2), None,
                         offset=(sx * 1.6, 10.4, 3.4)),
                      xf(cylinder('plastic_black', (0.0, 0.0, 0.0), 0.2, 0.6, 10, axis=2), None,
                         offset=(sx * 1.6, 10.4, 3.7)),
                      lathe('glaze_brown', [(0, 0.0), (0.8, 0.0), (0, 2.0)], 8, centre=(sx * 2.2, 13.0, 0.0))]
        parts.append(lathe('glaze_orange', [(0, 0.0), (0.5, 0.0), (0, 1.2)], 8, centre=(0.0, 0.0, 0.0)))
        parts[-1] = xf(parts[-1], rot('x', 120.0), offset=(0.0, 9.4, 3.6))
        for q in range(5):
            parts.append(xf(sphere('glaze_cream', (0.0, 0.0, 0.0), 0.7, 4, 8), np.diag([1.0, 0.5, 0.4]),
                            offset=(-1.6 + 0.8 * q, 5.0 + (q % 2) * 1.2, 4.6)))
        return parts, 11.0
    if name == 'vase':
        return [lathe('glaze_orange', [(0, 0.0), (3.6, 0.0), (5.6, 4.0), (5.8, 9.0), (4.0, 15.0), (2.2, 19.0),
                                       (2.6, 23.0), (2.2, 23.2), (1.8, 19.5), (0, 19.5)], 24, smooth=60.0),
                lathe('glaze_brown', [(5.68, 6.0), (5.82, 7.0), (5.85, 8.0), (5.7, 9.5)], 24)], 13.0
    if name == 'bowl':
        return [lathe('glaze_green', [(0, 0.0), (4.0, 0.0), (8.0, 3.0), (9.0, 6.0), (8.6, 6.2), (7.4, 3.4),
                                      (0, 1.0)], 28, smooth=60.0)], 19.0
    if name == 'trophy':
        return [flatbox('wood_dark', (-4.0, 0.0, -4.0), (4.0, 4.0, 4.0)),
                flatbox('brass', (-2.5, 1.2, 4.0), (2.5, 2.8, 4.05)),
                lathe('chrome', [(0, 4.0), (2.6, 4.0), (2.6, 4.6), (0.8, 5.4), (0.6, 9.0), (1.4, 10.0),
                                 (4.2, 13.0), (4.6, 18.0), (4.3, 18.0), (0, 11.5)], 24, smooth=60.0)], 10.0
    if name == 'decanter':
        return [lathe('decanter_glass', [(0, 0.0), (4.6, 0.0), (4.8, 1.0), (4.8, 13.0), (4.2, 15.0), (1.6, 17.0),
                                         (1.6, 20.0), (2.0, 20.6), (0, 20.6)], 8, smooth=10.0),
                lathe('whisky', [(0, 0.6), (4.3, 0.6), (4.3, 6.0), (0, 6.0)], 8, smooth=10.0),
                lathe('decanter_glass', [(0, 20.4), (1.4, 20.4), (2.4, 22.0), (2.0, 24.0), (0, 24.6)], 8,
                      smooth=10.0)], 11.0
    if name == 'weight':
        return [sphere('glass_amber', (0.0, 3.0, 0.0), 3.2, 8, 14),
                xf(sphere('glaze_orange', (0.0, 0.0, 0.0), 1.4, 5, 10), np.diag([1.0, 0.4, 1.0]),
                   offset=(0.0, 2.6, 0.0))], 7.0
    raise ValueError(name)


def bookend(x, y, z0, z1, side):
    """A brass L-shaped bookend: its upright from *x* to *x* + 0.3, its
    foot (felt underneath) running 11 cm to +X (*side* 1) or -X (-1)
    under the books."""
    f0, f1 = (x, x + 11.0) if side > 0 else (x + 0.3 - 11.0, x + 0.3)
    return [flatbox('brass', (x, y, z0), (x + 0.3, y + 16.0, z1)),
            flatbox('brass', (f0, y + 0.1, z0), (f1, y + 0.25, z1)),
            flatbox('felt_green', (f0, y, z0 + 0.3), (f1, y + 0.1, z1 - 0.3))]


def stock(rng, x0, x1, y, zb, zf, clear, plan, old=False):
    """What stands on one shelf from *x0* to *x1* (standing on *y*, back at
    *zb*, front edge *zf*, *clear* of headroom), following *plan*, a list
    of (kind, amount): 'hard', 'paper', 'binder', 'lever' (a run of so many
    cm), 'boxfile', 'pamphlet' (so many), 'mags' (a pile of so many
    magazines), 'stack' (so many books lying flat), an ornament's name
    (one), 'gap' (so many cm of nothing: a trailing plant's place), 'lean'
    (the run's last book leans over), 'end' (a brass bookend). Items stop
    where the shelf does."""
    parts = []
    x = x0 + rng.uniform(0.3, 1.5)
    depth = zf - zb
    last_h = None
    for kind, amount in plan:
        if x >= x1 - 1.0:
            break
        if kind in ('hard', 'paper', 'binder', 'lever', 'boxfile', 'pamphlet'):
            limit = x + (amount if kind in ('hard', 'paper', 'binder', 'lever') else 99.0)
            count = 0
            while x < min(limit, x1):
                k, t, h, d = _pick_book(kind, rng, clear, depth)
                if x + t > x1 - 0.2:
                    break
                front = zf - rng.uniform(0.3, 2.5) if kind in ('hard', 'paper') else zf - 0.6
                parts += xfs(book(k, t, h, d, old), offset=(x, y, front))
                x += t + rng.uniform(0.0, 0.15)
                last_h = h
                count += 1
                if kind not in ('hard', 'paper', 'binder', 'lever') and count >= amount:
                    break
        elif kind == 'lean':
            if last_h is None:
                continue
            k, t, h, d = _pick_book('hard' if rng.random() < 0.6 else 'paper', rng, clear, depth)
            a = rng.uniform(12.0, 26.0)
            ra = math.radians(a)
            b = x + min(last_h * math.tan(ra), h * math.sin(ra))
            if b + t * math.cos(math.radians(a)) > x1:
                continue
            parts += xfs(book(k, t, h, d, old), rot('z', a), offset=(b, y, zf - rng.uniform(0.5, 2.0)))
            x = b + t * math.cos(math.radians(a)) + 1.0
            last_h = None
        elif kind == 'end':
            parts += bookend(x + 0.1, y, zf - 16.0, zf - 4.0, -1 if last_h else 1)
            x += 0.6
        elif kind == 'gap':
            x += amount
            last_h = None
        elif kind == 'mags':
            w, d = 29.7, min(depth - 1.0, 21.0)
            if x + w > x1:
                continue
            parts += xfs(magazine_pile(rng, amount, w, d), offset=(x + w / 2.0 + 0.5, y, zf - d / 2.0 - 1.0))
            x += w + 2.0
            last_h = None
        elif kind == 'stack':
            pile = [_pick_book('hard', rng, 99.0, depth) for _ in range(amount)]
            widest = max(h for _, _, h, _ in pile) + 1.5
            if x + widest > x1:
                continue
            yy = y
            for k, t, h, d in pile:
                one = xfs(book(k, t, h, d, old), rot('z', -90.0), offset=(0.0, t, 0.0))
                parts += xfs(one, rot('y', rng.uniform(-3.0, 3.0)),
                             offset=(x + rng.uniform(0.0, 1.5), yy, zf - rng.uniform(0.5, 2.0)))
                yy += t
            x += widest + 2.5
            last_h = None
            stack_top = yy
            if rng.random() < 0.5:
                bits, w = ornament('weight', rng)
                parts += xfs(bits, offset=(x - widest / 2.0 - 2.5, stack_top, zf - 9.0))
        else:
            bits, w = ornament(kind, rng)
            if x + w > x1:
                continue
            parts += xfs(bits, offset=(x + w / 2.0 + 1.0, y, zb + depth * 0.55))
            x += w + 3.0
            last_h = None
    return parts


# --- shelving -----------------------------------------------------------------------

PLANS = {
    'exec': [[('hard', 30), ('lean', 1), ('gap', 8), ('vase', 1), ('gap', 6), ('stack', 4)],
             [('end', 1), ('hard', 52), ('end', 1), ('gap', 6), ('owl', 1)],
             [('decanter', 1), ('gap', 6), ('hard', 40), ('lean', 1)],
             [('trophy', 1), ('gap', 4), ('hard', 26), ('lean', 1), ('stack', 3)],
             [('hard', 60), ('mags', 4)]],
    'office': [[('binder', 30), ('lever', 23)],
               [('boxfile', 4), ('pamphlet', 2), ('lean', 1)],
               [('lever', 31), ('binder', 18), ('mags', 6)],
               [('paper', 22), ('lean', 1), ('gap', 4), ('stack', 3), ('binder', 20)],
               [('boxfile', 3), ('mags', 5), ('bowl', 1)]],
    'reading': [[('paper', 46), ('lean', 1), ('gap', 6), ('mags', 7)],
                [('hard', 30), ('paper', 24), ('lean', 1), ('stack', 4)],
                [('mags', 5), ('paper', 40), ('vase', 1)],
                [('paper', 70)],
                [('hard', 44), ('lean', 1), ('bowl', 1)]],
}


def _panel(material, lo, hi, r=0.4):
    return box(material, lo, hi, r, rounds=1)


def bookcase_walnut(fill=None, seed=1977):
    """A tall walnut-veneer bookcase, 90 wide, 200 high, 32 deep: veneered
    sides and top (the top's front edge rounded over), a recessed plinth,
    five shelves on pegs, a hardboard back. *fill* names a PLANS list
    (None leaves it empty). Its back is at z = 0, centred on x, on y 0;
    faces +Z."""
    W, H, D, t = 90.0, 200.0, 32.0, 1.9
    hw = W / 2.0
    W_ = 'wood_walnut'
    parts = [_panel(W_, (-hw, 0.0, 0.0), (-hw + t, H - 2.4, D)), _panel(W_, (hw - t, 0.0, 0.0), (hw, H - 2.4, D)),
             box(W_, (-hw - 0.6, H - 2.4, 0.0), (hw + 0.6, H, D + 0.8), 0.9, rounds=2),
             _panel(W_, (-hw + t, 0.0, 2.0), (hw - t, 8.0, D - 4.0)),
             _panel(W_, (-hw + t, 8.0, 0.6), (hw - t, 10.0, D)),
             flatbox('hardboard', (-hw + t, 8.0, 0.0), (hw - t, H - 2.4, 0.6))]
    tops = [10.0 + 37.5 * q for q in range(5)]
    for y in tops[1:]:
        parts.append(_panel(W_, (-hw + t, y - t, 0.6), (hw - t, y, D - 1.0)))
        for sx in (-1.0, 1.0):
            for sz in (4.0, D - 5.0):
                parts.append(flatbox('brass', (sx * (hw - t) - 0.5 * (sx > 0), y - t - 0.5, sz),
                                     (sx * (hw - t) + 0.5 * (sx < 0), y - t, sz + 0.6)))
    if fill:
        rng = np.random.default_rng(seed)
        for q, plan in enumerate(PLANS[fill]):
            parts += stock(rng, -hw + t, hw - t, tops[q], 0.6, D - 1.0, 37.5 - t - 0.3, plan)
    return parts


def bookcase_teak_low(fill=True, seed=1978):
    """A low teak bookcase, 150 wide, 80 high, 30 deep, on short tapered
    legs: two bays either side of a middle upright, a shelf in each, the
    top a place for ornaments and a pile of magazines, with a 30 cm gap
    left at its right-hand end for a trailing plant. Its back is at z = 0,
    centred on x, on y 0; faces +Z."""
    W, H, D, t = 150.0, 80.0, 30.0, 1.8
    hw = W / 2.0
    T = 'wood_teak'
    y0 = 12.0
    parts = [_panel(T, (-hw, y0, 0.0), (-hw + t, H - 2.0, D)), _panel(T, (hw - t, y0, 0.0), (hw, H - 2.0, D)),
             _panel(T, (-t / 2, y0 + t, 0.6), (t / 2, H - 2.0, D - 0.5)),
             box(T, (-hw - 0.5, H - 2.2, 0.0), (hw + 0.5, H, D + 0.5), 0.6, rounds=2),
             _panel(T, (-hw, y0, 0.0), (hw, y0 + t, D)),
             flatbox('hardboard', (-hw + t, y0 + t, 0.0), (hw - t, H - 2.2, 0.6))]
    for sx in (-1.0, 1.0):
        for z in (3.5, D - 3.5):
            leg = lathe(T, [(0, 0.0), (1.2, 0.0), (1.9, y0 - 0.5), (2.3, y0), (0, y0)], 12)
            parts.append(xf(leg, None, offset=(sx * (hw - 5.0), 0.0, z)))
            parts.append(cylinder('brass', (sx * (hw - 5.0), 0.0, z), 0.8, 1.25, 12))
    mid = y0 + t + (H - 2.2 - y0 - t) / 2.0 + 1.0
    for sx in (-1.0, 1.0):
        parts.append(_panel(T, (min(sx * t / 2, sx * (hw - t)), mid - t, 0.6), (max(sx * t / 2, sx * (hw - t)), mid,
                                                                               D - 1.0)))
    if fill:
        rng = np.random.default_rng(seed)
        clear_lo = mid - t - (y0 + t) - 0.3
        clear_hi = H - 2.2 - mid - 0.3
        parts += stock(rng, -hw + t, -t / 2, y0 + t, 0.6, D - 1.0, clear_lo,
                       [('paper', 30), ('lean', 1), ('mags', 6), ('paper', 20)])
        parts += stock(rng, t / 2, hw - t, y0 + t, 0.6, D - 1.0, clear_lo,
                       [('hard', 36), ('stack', 3), ('paper', 30)])
        parts += stock(rng, -hw + t, -t / 2, mid, 0.6, D - 1.0, clear_hi,
                       [('hard', 24), ('paper', 26), ('lean', 1), ('bowl', 1)])
        parts += stock(rng, t / 2, hw - t, mid, 0.6, D - 1.0, clear_hi,
                       [('mags', 4), ('paper', 38), ('lean', 1)])
        parts += stock(rng, -hw + 2.0, hw - 30.0, H, 1.0, D - 1.0, 60.0,
                       [('vase', 1), ('gap', 10), ('mags', 3), ('gap', 8), ('owl', 1), ('gap', 6), ('stack', 2)])
    return parts


def etagere(fill=True, seed=1979):
    """A chrome-and-smoked-glass étagère, 80 wide, 170 high, 38 deep: four
    square chrome posts on glides, five smoked glass shelves resting on
    chrome rails. Dressed sparingly -- a few hardbacks between brass
    bookends, a decanter, an owl, a vase, a pile of books with a
    paperweight -- and its second shelf left half bare for a trailing
    plant. Its back is at z = 0, centred on x, on y 0; faces +Z."""
    W, H, D = 80.0, 170.0, 38.0
    hw = W / 2.0
    parts = []
    for sx in (-1.0, 1.0):
        for z in (1.3, D - 1.3):
            parts.append(box('chrome', (sx * (hw - 1.3) - 1.2, 1.0, z - 1.2), (sx * (hw - 1.3) + 1.2, H, z + 1.2),
                             0.4, rounds=2))
            parts.append(cylinder('plastic_black', (sx * (hw - 1.3), 0.0, z), 1.0, 1.0, 10))
    ys = [8.0, 48.0, 88.0, 128.0, H - 1.0]
    for y in ys:
        for z in (1.3, D - 1.3):
            parts.append(box('chrome', (-hw + 1.3, y - 2.4, z - 0.6), (hw - 1.3, y - 0.8, z + 0.6), 0.3, rounds=2))
        for sx in (-1.0, 1.0):
            parts.append(box('chrome', (sx * (hw - 1.3) - 0.6, y - 2.4, 1.3), (sx * (hw - 1.3) + 0.6, y - 0.8, D - 1.3),
                             0.3, rounds=2))
        parts.append(flatbox('glass_smoked', (-hw + 0.4, y - 0.8, 0.4), (hw - 0.4, y, D - 0.4)))
    if fill:
        rng = np.random.default_rng(seed)
        plans = [[('mags', 5), ('gap', 8), ('bowl', 1), ('gap', 4), ('weight', 1)],
                 [('gap', 36), ('vase', 1)],
                 [('end', 1), ('hard', 26), ('end', 1), ('gap', 8), ('owl', 1)],
                 [('decanter', 1), ('gap', 10), ('stack', 4)],
                 [('trophy', 1), ('gap', 14), ('hard', 14), ('lean', 1)]]
        for q, plan in enumerate(plans):
            parts += stock(rng, -hw + 2.6, hw - 2.6, ys[q], 2.0, D - 2.0, 37.0, plan)
    return settle(parts, wall=True)


def cube_shelves(material, cols, rows, fill=True, seed=1976):
    """A modular cube unit in gloss lacquer: *cols* x *rows* open cubes of
    38 cm, each a separate box with radiused edges stacked on the next,
    open-backed, on a recessed plinth. Filled cube by cube with books,
    files, magazine piles and ornaments, one cube left clear for a
    trailing plant. Its back is at z = 0, centred on x, on y 0; faces
    +Z."""
    c, t, D, base = 38.0, 1.8, 36.0, 6.0
    W = cols * c
    parts = [box('plastic_black', (-W / 2 + 3.0, 0.0, 3.0), (W / 2 - 3.0, base, D - 3.0), 0.3, rounds=1)]
    rng = np.random.default_rng(seed)
    menu = [[('paper', 30)], [('hard', 20), ('lean', 1)], [('mags', 6)], [('binder', 30)],
            [('vase', 1), ('gap', 4), ('weight', 1)], [('stack', 4)], [('paper', 14), ('lean', 1), ('owl', 1)],
            [('lever', 22)], [('hard', 30)], [('gap', 34)], [('boxfile', 3)], [('paper', 20), ('stack', 2)]]
    for r in range(rows):
        for q in range(cols):
            x0 = -W / 2 + q * c
            y0 = base + r * c
            for lo, hi in (((x0, y0, 0.0), (x0 + t, y0 + c, D)), ((x0 + c - t, y0, 0.0), (x0 + c, y0 + c, D)),
                           ((x0 + t, y0, 0.0), (x0 + c - t, y0 + t, D)),
                           ((x0 + t, y0 + c - t, 0.0), (x0 + c - t, y0 + c, D))):
                parts.append(box(material, lo, hi, 0.6, rounds=1))
            if fill:
                plan = menu[(r * cols + q) * 5 % len(menu)] if (r, q) != (rows - 1, cols - 1) else [('gap', 34)]
                parts += stock(rng, x0 + t, x0 + c - t, y0 + t, 0.5, D - 0.5, c - 2 * t - 0.3, plan)
    return parts


def books_row(kind, width, seed, lean=True):
    """A loose run of *kind* ('hard', 'paper', 'binder', 'lever',
    'boxfile') about *width* cm long, the last leaning over: to stand on
    any shelf. Spines face +Z; centred on x and z, on y 0."""
    rng = np.random.default_rng(seed)
    plan = [(kind, width if kind not in ('boxfile', 'pamphlet') else int(width / 8.0))]
    if lean:
        plan.append(('lean', 1))
    parts = stock(rng, 0.0, width + 40.0, 0.0, -30.0, 0.0, 40.0, plan)
    return _centre_xz(parts)


def _centre_xz(parts):
    parts = flatten(parts)
    lo = np.min([p.v.min(axis=0) for p in parts], axis=0)
    hi = np.max([p.v.max(axis=0) for p in parts], axis=0)
    return xfs(parts, offset=(-(lo[0] + hi[0]) / 2.0, -lo[1], -(lo[2] + hi[2]) / 2.0))


def magazine_pile_model(seed=1975):
    """A pile of nine magazines, A4 size, loosely squared. Centred, on
    y 0."""
    return magazine_pile(np.random.default_rng(seed), 9)


def books_stack_flat(seed=1974):
    """Five hardbacks lying in a pile, spines to +Z. Centred, on y 0."""
    rng = np.random.default_rng(seed)
    return _centre_xz(stock(rng, 0.0, 60.0, 0.0, -30.0, 0.0, 60.0, [('stack', 5)]))


MODELS = {
    'Sofa_Lime_70s.obj': (sofa_lime,
        'Lime velour two-seat sofa, about 170 cm, dark wood frame, slatted arms; faces +Z.'),
    'Sofa_Lime_70s_Throw.obj': (sofa_lime_throw,
        'The lime sofa with a ripple crochet throw and a floral cushion; faces +Z.'),
    'Armchair_Lime_70s.obj': (armchair_lime, 'Lime velour armchair to match the sofa; faces +Z.'),
    'Floral_Cushion.obj': (floral_cushion, 'Floral scatter cushion, 42 cm, on its edge leaning back; faces +Z.'),
    'Crochet_Throw_Folded.obj': (crochet_throw_folded, 'Ripple crochet blanket folded flat, 46 x 34 cm.'),
    'Coffee_Table_70s.obj': (coffee_table,
        'Coffee table 110x55 cm, wood-effect laminate top, splayed legs, shelf; long side along X.'),
    'Coffee_Table_70s_Clutter.obj': (coffee_table_clutter,
        'The coffee table with magazines, a newspaper, an ashtray, mugs; long side along X.'),
    'Record_Rack_70s.obj': (record_rack,
        'Wire-and-wood record rack of LP sleeves, 30 wide x 44 deep; sleeves face +Z.'),
    'Cafe_Table_70s.obj': (cafe_table, 'Round cafe table 70 cm, flecked laminate top, chrome pedestal; centred.'),
    'Stacking_Chair_70s.obj': (stacking_chair,
        'Stacking chair, orange moulded plastic shell on chrome legs; faces +Z.'),
    'Stacking_Chair_70s_Brown.obj': ((lambda: stacking_chair('shell_brown')),
        'Stacking chair, brown moulded plastic shell on chrome legs; faces +Z.'),
    'Stacking_Chair_70s_Avocado.obj': ((lambda: stacking_chair('shell_avocado')),
        'Stacking chair, avocado moulded plastic shell on chrome legs; faces +Z.'),
    'Kitchenette_70s.obj': (kitchenette,
        'Kitchenette run 240 cm: cupboards, oven, sink, worktop kit; back at z=0, fronts +Z.'),
    'Fridge_70s.obj': (fridge, 'Cream rounded larder fridge, 140 cm, chrome bar handle; door faces +Z.'),
    'Fridge_70s_Avocado.obj': (fridge_avocado,
        'Avocado rounded larder fridge, 140 cm, chrome bar handle; door faces +Z.'),
    'Fridge_70s_Notes.obj': (fridge_notes,
        'Cream fridge with notes, postcard and drawing under magnets; door faces +Z.'),
    'Vending_Machine_70s.obj': (vending_machine,
        'Snack vending machine, 180 cm, lit header and panel, spirals of snacks; front +Z.'),
    'Radio_70s.obj': (radio, 'Wood-cased transistor radio, 30 x 18 x 9 cm, chrome strap; faces +Z.'),
    'Biscuit_Tin.obj': (biscuit_tin, 'Round tartan biscuit tin, 22 cm, lid askew; centred.'),
    'Toaster_70s.obj': (toaster, 'Chrome two-slice toaster with bakelite ends and cable; slots along X.'),
    'Wall_Phone_70s.obj': (wall_phone,
        'Orange wall telephone, rotary dial, coiled cord; back at z=0, cord loop on y=0.'),
    'Notice_Rota_Board.obj': (notice_rota_board,
        'Cork notice board 90 x 60 cm with tea rota and notes; back at z=0, bottom on y=0.'),
    'Bin_Pedal_70s.obj': (pedal_bin, 'Orange enamel pedal bin, 41 cm, chrome lid; pedal +Z.'),
    'Water_Boiler_Urn.obj': (tea_urn, 'Stainless tea urn, about 52 cm, tap and gauge glass; tap +Z.'),
    'Beanbag_Vinyl_Orange.obj': ((lambda: beanbag('vinyl_orange', 11)),
        'Orange vinyl beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Vinyl_Brown.obj': ((lambda: beanbag('vinyl_brown', 12)),
        'Brown vinyl beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Vinyl_Avocado.obj': ((lambda: beanbag('vinyl_avocado', 13)),
        'Avocado vinyl beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Cord_Mustard.obj': ((lambda: beanbag('cord_mustard', 14, cord=True)),
        'Mustard corduroy beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Cord_Brown.obj': ((lambda: beanbag('cord_brown', 15, cord=True)),
        'Brown corduroy beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Cord_Avocado.obj': ((lambda: beanbag('cord_avocado', 16, cord=True)),
        'Avocado corduroy beanbag, slumped as if sat in; front +Z.'),
    'Beanbag_Cord_Orange.obj': ((lambda: beanbag('cord_orange', 17, cord=True)),
        'Orange corduroy beanbag, slumped as if sat in; front +Z.'),
    'Bookcase_Walnut_Tall.obj': (bookcase_walnut,
        'Tall walnut-veneer bookcase 90x200x32, empty; back at z=0, faces +Z.'),
    'Bookcase_Walnut_Tall_Executive.obj': ((lambda: bookcase_walnut('exec', 1977)),
        'Tall walnut bookcase: hardbacks, decanter, trophy, ornaments; back at z=0, faces +Z.'),
    'Bookcase_Walnut_Tall_Office.obj': ((lambda: bookcase_walnut('office', 1978)),
        'Tall walnut bookcase: binders, box files, magazines; back at z=0, faces +Z.'),
    'Bookcase_Walnut_Tall_Reading.obj': ((lambda: bookcase_walnut('reading', 1979)),
        'Tall walnut bookcase: paperbacks, hardbacks, magazines; back at z=0, faces +Z.'),
    'Bookcase_Teak_Low.obj': ((lambda: bookcase_teak_low(False)),
        'Low teak bookcase 150x80x30 on tapered legs, empty; back at z=0, faces +Z.'),
    'Bookcase_Teak_Low_Filled.obj': (bookcase_teak_low,
        'Low teak bookcase, filled, plant gap on top at right; back at z=0, faces +Z.'),
    'Etagere_Chrome_Glass.obj': ((lambda: etagere(False)),
        'Chrome and smoked-glass etagere 80x170x38, empty; back at z=0, faces +Z.'),
    'Etagere_Chrome_Glass_Dressed.obj': (etagere,
        'Chrome and smoked-glass etagere, sparsely dressed, plant gap; back at z=0, faces +Z.'),
    'Cube_Shelves_Orange.obj': ((lambda: cube_shelves('lacquer_orange', 3, 2, seed=1976)),
        'Orange lacquer cube unit 3x2 (114x82), filled; back at z=0, faces +Z.'),
    'Cube_Shelves_Orange_Empty.obj': ((lambda: cube_shelves('lacquer_orange', 3, 2, False)),
        'Orange lacquer cube unit 3x2, empty; back at z=0, faces +Z.'),
    'Cube_Shelves_White.obj': ((lambda: cube_shelves('lacquer_white', 2, 3, seed=1980)),
        'White lacquer cube unit 2x3 (76x120), filled; back at z=0, faces +Z.'),
    'Cube_Shelves_White_Empty.obj': ((lambda: cube_shelves('lacquer_white', 2, 3, False)),
        'White lacquer cube unit 2x3, empty; back at z=0, faces +Z.'),
    'Books_Hardback_Row.obj': ((lambda: books_row('hard', 50.0, 21)),
        'A run of cloth hardbacks, about 50 cm, last one leaning; spines +Z.'),
    'Books_Paperback_Row.obj': ((lambda: books_row('paper', 40.0, 22)),
        'A run of paperbacks, about 40 cm, last one leaning; spines +Z.'),
    'Ring_Binders_Row.obj': ((lambda: books_row('binder', 35.0, 23, lean=False)),
        'A run of ring binders, about 35 cm; spines +Z.'),
    'Lever_Arch_Files_Row.obj': ((lambda: books_row('lever', 30.0, 24, lean=False)),
        'A run of lever-arch files, about 30 cm; spines +Z.'),
    'Box_Files_Row.obj': ((lambda: books_row('boxfile', 32.0, 25, lean=False)), 'Four marbled box files; spines +Z.'),
    'Magazine_Pile.obj': (magazine_pile_model, 'A loose pile of nine A4 magazines; centred.'),
    'Books_Stack_Flat.obj': (books_stack_flat, 'Five hardbacks lying in a pile, spines +Z; centred.'),
}


# --- writing ----------------------------------------------------------------------

def obj_text(name, comment, parts):
    """The OBJ of *parts* (modelled in centimetres), in Fio units; a
    material with a picture and no texture coordinates gets them from
    :func:`auto_uv`."""
    lines = [f'# {comment}', '# Made by tools/make_70s_breakroom.py (Fio units, Y up).',
             '# fio:up=y', f'mtllib {MTL}', f'o {name[:-4]}']
    offset, uv_offset = 1, 1
    by_material = {}
    for part in flatten(parts):
        if len(part.f):
            if getattr(part, 'uv', None) is None and part.material in TEXTURED:
                auto_uv(part, TEXTURED[part.material])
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


def mtl_text():
    lines = ['# Late-1970s office break room (tools/make_70s_breakroom.py).']
    for name, spec in sorted(MATERIALS.items()):
        kd, ks, ns, pr, pm = spec[:5]
        extra = list(spec[5]) if len(spec) > 5 else []
        if not any(e.startswith('d ') for e in extra):
            extra = ['d 1.0'] + extra
        lines += ['', f'newmtl {name}', 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % ks,
                  'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm %.3f' % pm] + extra + ['illum 2']
    return '\n'.join(lines) + '\n'


def texture_file(name):
    """The picture *name* as PNG bytes."""
    import io
    buffer = io.BytesIO()
    maker = MODEL_TEXTURES.get(name) or ROOM_TEXTURES[name]
    maker().save(buffer, format='PNG', optimize=True)
    return buffer.getvalue()


def files(names=None):
    """{file name: text} for the models (all, or those in *names*) and the
    MTL."""
    out = {MTL: mtl_text()}
    for name, (make, comment) in MODELS.items():
        if names is None or name in names:
            out[name] = obj_text(name, comment, make())
    return out


def _bake_maps(folder, stems, label_prefix):
    """Sidecars for *stems* in *folder* (a loose assets folder) and their HD
    maps, baked by tools/make_material_maps.py."""
    import subprocess
    made = []
    for stem in stems:
        if stem not in MAP_PARAMS:
            continue
        rough, spread, height, detail, parallax, metal = MAP_PARAMS[stem]
        with open(os.path.join(folder, stem + '.mat.json'), 'w') as handle:
            json.dump({'roughness_base': rough, 'roughness_range': spread, 'height_strength': height,
                       'detail': detail, 'parallax': parallax, 'metal': metal, **MAP_EXTRA.get(stem, {})},
                      handle, indent=2)
        for suffix in ('_n.webp', '_m.webp'):
            stale = os.path.join(folder, stem + suffix)
            if os.path.exists(stale):
                os.remove(stale)
        made.append(stem)
    if made:
        subprocess.run([sys.executable, os.path.join(HERE, 'make_material_maps.py'), '--force',
                        '--root', make_office_pack.ASSETS]
                       + [arg for stem in made for arg in ('--only', label_prefix + stem + '.png')], check=True)


def build(out_dir=None, names=None, textures=True):
    """Write the models (and with *textures*, the pictures) loose into
    *out_dir*, or into the pack: the pictures written loose, their maps
    baked beside them, all packed, and the loose files removed."""
    made = files(names)
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
        for name, text in made.items():
            with open(os.path.join(out_dir, name), 'w') as handle:
                handle.write(text)
        if textures:
            for name in MODEL_TEXTURES:
                with open(os.path.join(out_dir, name), 'wb') as handle:
                    handle.write(texture_file(name))
        print('%s: %d files' % (out_dir, len(made) + (len(MODEL_TEXTURES) if textures else 0)))
        return
    import shutil
    data = make_office_pack._read_pack(PACK)
    data.update({FOLDER + name: text.encode('utf-8') for name, text in made.items()})
    if textures:
        loose = []
        for folder, member, table in ((os.path.join(make_office_pack.ASSETS, 'models', '1970s', 'breakroom'),
                                       FOLDER, MODEL_TEXTURES),
                                      (os.path.join(make_office_pack.ASSETS, 'textures', '1970s'),
                                       TEX_MEMBER, ROOM_TEXTURES)):
            os.makedirs(folder, exist_ok=True)
            for name in table:
                with open(os.path.join(folder, name), 'wb') as handle:
                    handle.write(texture_file(name))
            prefix = 'models/1970s/breakroom/' if member == FOLDER else 'textures/1970s/'
            _bake_maps(folder, [os.path.splitext(n)[0] for n in table], prefix)
            for name in table:
                stem = os.path.splitext(name)[0]
                for extra in (name, stem + '.mat.json', stem + '_n.webp', stem + '_m.webp'):
                    path = os.path.join(folder, extra)
                    if os.path.exists(path):
                        with open(path, 'rb') as handle:
                            data[member + extra] = handle.read()
                        loose.append(path)
        for path in loose:
            os.remove(path)
        for folder in (os.path.join(make_office_pack.ASSETS, 'models', '1970s', 'breakroom'),
                       os.path.join(make_office_pack.ASSETS, 'models', '1970s'),
                       os.path.join(make_office_pack.ASSETS, 'textures', '1970s')):
            if os.path.isdir(folder) and not os.listdir(folder):
                shutil.rmtree(folder)
    make_office_pack.write(data, PACK)
    print('%s: %s' % (PACK, ', '.join(sorted(made))))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
