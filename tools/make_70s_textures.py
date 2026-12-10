#!/usr/bin/env python3
"""Make the 1970s office floor's textures, after the period photographs the
floor is built from, and pack them: ``assets/1970s.fiopak``, its members
under ``assets/textures/1970s/`` (a brush names them ``1970s/<file>``).

* ``walnut_panel.png`` -- walnut veneer wall panelling: four boards across a
  repeat (120 cm, 66.7 units), each its own flitch, the grain running up
  the board with a cathedral figure here and there, open pores, a shallow
  dark V-groove between boards.
* ``carpet_orange.png`` -- burnt-orange cut-pile carpet: dense fine pile,
  tufts catching the light, the shading a pile gets where it is brushed
  different ways (64 units a repeat).
* ``carpet_hex.png`` -- a woven tan and brown carpet of hexagons in outline,
  the reception's (64 units a repeat, two hexagons across).
* ``carpet_mustard.png`` -- mustard-gold cut pile, the open-plan office's.
* ``plaster_cream.png`` -- warm cream emulsion on plaster, a faint roller
  stipple (128 units a repeat).
* ``laminate_white.png`` -- the desk tops: off-white laminate with a fine
  pebble grain.
* ``steel_green.png`` -- the desks' stove-enamelled steel, pale celadon.

Every image tiles both ways. Each is written loose into
``assets/textures/1970s/``, its HD maps are baked beside it
(tools/make_material_maps.py, with the sidecar's parameters), and the
folder is packed and removed -- a loose copy would override its member.
``--keep-loose`` leaves the folder; naming files makes only those.

    python3 tools/make_70s_textures.py [--keep-loose] [name.png ...]
"""
import math
import os
import sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from make_conference_textures import TEXTURES, band_noise, to_srgb8  # noqa: E402
import make_office_pack  # noqa: E402
import office_paper as paper  # noqa: E402

FOLDER = os.path.join(TEXTURES, '1970s')
PACK = os.path.join(os.path.dirname(TEXTURES), '1970s.fiopak')
MEMBER = 'assets/textures/1970s/'

#: HD material parameters: (roughness, its range, height strength, detail,
#: parallax, metal).
MATERIAL = {
    'walnut_panel': (0.42, 0.18, 0.9, 0.7, 1.0, 0.0),
    'carpet_orange': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'carpet_hex': (0.95, 0.05, 1.4, 0.8, 1.5, 0.0),
    'carpet_mustard': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'plaster_cream': (0.85, 0.08, 0.4, 0.8, 0.5, 0.0),
    'laminate_white': (0.38, 0.08, 0.2, 0.7, 0.0, 0.0),
    'steel_green': (0.33, 0.06, 0.2, 0.6, 0.0, 0.25),
    'ceiling_perforated': (0.9, 0.05, 1.0, 0.8, 1.0, 0.0),
    'prismatic_lens': (0.3, 0.05, 0.6, 0.9, 0.0, 0.0),
    'fabric_taupe': (0.95, 0.04, 0.8, 0.9, 0.8, 0.0),
    'brick_brown': (0.85, 0.1, 1.8, 0.5, 2.5, 0.0),
    'aluminium_satin': (0.3, 0.05, 0.15, 0.5, 0.0, 0.9),
    'bronze_anodised': (0.32, 0.06, 0.15, 0.5, 0.0, 0.85),
    'door_walnut': (0.45, 0.15, 0.6, 0.7, 0.5, 0.0),
    'ceiling_suspended': (0.92, 0.05, 0.5, 0.6, 0.0, 0.0),
    'prismatic_lens_off': (0.3, 0.05, 0.6, 0.9, 0.0, 0.0),
    'troffer_lens_off': (0.3, 0.05, 0.6, 0.9, 0.0, 0.0),
    'corkboard': (0.9, 0.05, 0.7, 0.8, 0.4, 0.0),
    'print_circles': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'print_arcs': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'legal_pad': (0.85, 0.04, 0.1, 0.5, 0.0, 0.0),
    'typed_memo': (0.85, 0.04, 0.1, 0.5, 0.0, 0.0),
    'calendar_sheet': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'ceiling_diffuser': (0.4, 0.05, 1.2, 0.6, 0.8, 0.0),
    'return_grille': (0.4, 0.05, 1.2, 0.6, 0.8, 0.0),
    'wall_socket': (0.35, 0.05, 0.6, 0.5, 0.3, 0.0),
    'rubber_black': (0.7, 0.05, 0.1, 0.4, 0.0, 0.0),
    'pencil_yellow': (0.35, 0.05, 0.1, 0.4, 0.0, 0.0),
    'ohp_screen': (0.85, 0.0, 0.0, 0.0, 0.0, 0.0),
    'ohp_screen_lit': (0.85, 0.0, 0.0, 0.0, 0.0, 0.0),
    'ohp_sheet': (0.2, 0.0, 0.0, 0.0, 0.0, 0.0),
    # The whole floor (tools/make_office_1970s.py).
    'ceiling_linear': (0.35, 0.06, 0.6, 0.6, 0.3, 0.6),
    'vinyl_tiles': (0.45, 0.2, 0.3, 0.7, 0.0, 0.0),
    'carpet_oatmeal': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'carpet_brown': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'carpet_avocado': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'carpet_rust': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'hessian_wall': (0.92, 0.05, 1.0, 0.9, 0.8, 0.0),
    'terrazzo': (0.18, 0.08, 0.2, 0.6, 0.0, 0.0),
    'galvanised': (0.32, 0.08, 0.15, 0.5, 0.0, 0.85),
    'soffit_dark': (0.9, 0.05, 0.6, 0.6, 0.3, 0.0),
    'door_walnut_kick': (0.45, 0.15, 0.6, 0.7, 0.5, 0.0),
    'plaster_faded': (0.85, 0.08, 0.4, 0.8, 0.5, 0.0),
    'cork_tiles': (0.9, 0.05, 1.0, 0.9, 0.8, 0.0),
    'laminate_teak': (0.4, 0.1, 0.3, 0.7, 0.0, 0.0),
    'enamel_putty': (0.4, 0.05, 0.1, 0.5, 0.0, 0.0),
    'room_plates': (0.4, 0.05, 0.4, 0.6, 0.0, 0.0),
    'signs_70s': (0.35, 0.05, 0.2, 0.5, 0.0, 0.0),
    'floor_directory': (0.8, 0.05, 0.6, 0.6, 0.0, 0.0),
    'floor_plan': (0.6, 0.04, 0.1, 0.5, 0.0, 0.0),
    'wall_planner': (0.6, 0.04, 0.1, 0.5, 0.0, 0.0),
    'access_hatch': (0.4, 0.05, 0.6, 0.6, 0.0, 0.0),
    'card_index': (0.85, 0.05, 0.6, 0.8, 0.0, 0.0),
    'blotter': (0.9, 0.04, 0.1, 0.5, 0.0, 0.0),
    'exit_sign': (0.3, 0.0, 0.0, 0.0, 0.0, 0.0),
    'rota': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'holiday_sheet': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'price_list': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'requisition_form': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_travel': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_coast': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_tidy': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_safety': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_energy': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'painting_field': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'painting_stripes': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'poster_conference': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'cartoon_strip': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'calendar_1979': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'corkboard_b': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'corkboard_c': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'ledger_page': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    'quarry_tiles': (0.7, 0.15, 0.7, 0.7, 0.0, 0.0),
    'paint_orange': (0.3, 0.05, 0.1, 0.4, 0.0, 0.0),
    'paint_grey_dark': (0.5, 0.05, 0.1, 0.4, 0.0, 0.0),
    'paint_teal': (0.3, 0.05, 0.1, 0.4, 0.0, 0.0),
    'paint_beige': (0.7, 0.05, 0.2, 0.5, 0.0, 0.0),
    'rock_bare': (0.85, 0.15, 1.6, 0.9, 1.0, 0.0),
    'concrete_board': (0.85, 0.08, 0.5, 0.7, 0.0, 0.0),
    'steel_plate': (0.45, 0.1, 0.4, 0.6, 0.0, 0.4),
    'corkboard_d': (0.8, 0.04, 0.1, 0.5, 0.0, 0.0),
    **{name: (0.8, 0.04, 0.1, 0.5, 0.0, 0.0) for name in paper.CAMPAIGN},
}
#: Extra sidecar settings: the light panels' lens glows in HD_High.
MATERIAL.update({
    'terrazzo_polished': (0.08, 0.05, 0.15, 0.5, 0.0, 0.0),
    'lino_greygreen': (0.16, 0.08, 0.15, 0.6, 0.0, 0.0),
    'plaster_sage': (0.85, 0.08, 0.4, 0.8, 0.5, 0.0),
    'carpet_ochre_grid': (0.95, 0.05, 1.4, 0.9, 1.5, 0.0),
    'paving_slabs': (0.8, 0.1, 0.8, 0.8, 0.6, 0.0),
    'door_numbers': (0.4, 0.1, 0.3, 0.6, 0.3, 0.0),
    'photo_woodland': (0.3, 0.05, 0.1, 0.5, 0.0, 0.0),
    'wall_calendar': (0.85, 0.05, 0.2, 0.6, 0.0, 0.0),
    'chalk_notes': (0.9, 0.05, 0.2, 0.6, 0.0, 0.0),
    'flipchart_plans': (0.9, 0.05, 0.2, 0.6, 0.0, 0.0),
})

EXTRA = {'prismatic_lens': {'emission_threshold': -1.0, 'emission': 1.6},
         'ohp_screen': {'emission_threshold': -1.0, 'emission': 3.0},
         'ohp_sheet': {'emission_threshold': -1.0, 'emission': 9.0},
         'exit_sign': {'emission_threshold': -1.0, 'emission': 2.2}}


def srgb(c):
    """An sRGB 0..255 colour as linear 0..1."""
    return (np.asarray(c, dtype=np.float64) / 255.0) ** 2.2


# --- walnut -------------------------------------------------------------------

def walnut_panel(size=1024, boards=4, seed=71):
    rng = np.random.default_rng(seed)
    h = w = size
    y = np.arange(h)[:, None].astype(np.float64)
    x = np.arange(w)[None, :].astype(np.float64)
    bw = w / boards
    out = np.zeros((h, w, 3))
    light = srgb((150, 98, 58))
    dark = srgb((48, 27, 14))
    for k in range(boards):
        x0 = k * bw
        lx = x - x0                                   # 0..bw across the board
        cols = (x >= x0) & (x < x0 + bw)
        # Growth rings, seen as streaks up the board: a ring's distance from
        # the board's own heart, bent by a slow wander up it; a cathedral
        # arch where the cut passes over the heart.
        heart = rng.uniform(0.2, 0.8) * bw
        wander = band_noise(rng, (h, 1), 1, 3, 1.0)[:, 0][:, None] * bw * 0.025
        arch = np.abs(y - rng.uniform(0, h)) / h
        arch = np.minimum(arch, 1.0 - arch)            # periodic in y
        depth = np.abs(lx - heart - wander) + arch * bw * rng.uniform(0.12, 0.3)
        rings = depth / (bw * rng.uniform(0.018, 0.03))
        ring = 0.5 + 0.5 * np.sin(rings * 2 * np.pi + band_noise(rng, (h, w), 2, 12, 1.0) * 0.35)
        ring = ring ** 2.2                             # thin dark latewood
        streak = band_noise(rng, (1, w), 6, 300, 0.7)[0][None, :]
        fine = band_noise(rng, (h // 8, w), 1, 200, 0.4)
        fine = np.repeat(fine, 8, axis=0)[:h]
        tone = rng.uniform(-0.12, 0.12)
        v = 0.50 + 0.38 * (1 - ring) + 0.10 * streak + 0.06 * fine + tone
        v = np.clip(v, 0, 1)
        colour = dark + (light - dark) * v[..., None]
        out = np.where(cols[..., None], colour, out)
    # Pores: tiny dark dashes along the grain.
    pores = rng.random((h, w)) < 0.010
    pores = pores | np.roll(pores, 1, axis=0) | np.roll(pores, 2, axis=0)
    out = np.where(pores[..., None], out * 0.72, out)
    # V-grooves between boards (and at the repeat's edge).
    gx = np.mod(x, bw)
    groove = np.minimum(gx, bw - gx)
    shade = np.clip(groove / 3.0, 0.0, 1.0) * 0.75 + 0.25
    out = out * shade[..., None]
    return Image.fromarray(to_srgb8(out))


# --- carpets --------------------------------------------------------------------

def _pile(rng, size, colour, spread=0.10):
    """Cut pile in *colour* (sRGB): tufts, their tips, and broad shading
    where the pile lies different ways."""
    tuft = band_noise(rng, (size, size), size / 6, size / 2, 0.0)
    tips = np.clip(band_noise(rng, (size, size), size / 4, size / 2, 0.0), 0, None)
    shading = band_noise(rng, (size, size), 1, 6, 1.0)
    # Heather: flecks of darker and lighter yarn a few tufts across. Unlike
    # the tufts they survive the smaller mip levels, so the pile still reads
    # as carpet across a room instead of smearing into a few broad patches
    # (which, foreshortened on a floor, look stretched).
    heather = band_noise(rng, (size, size), size / 40, size / 12, 0.0)
    flecks = np.clip(np.abs(heather) - 1.3, 0, None) * np.sign(heather)
    base = srgb(colour)
    v = 1.0 + spread * tuft + 0.08 * tips + 0.025 * shading + 0.035 * heather + 0.05 * flecks
    return base * v[..., None]


def carpet_orange(size=512, seed=72):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (196, 92, 26))))


def carpet_mustard(size=512, seed=73):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (176, 136, 52))))


def carpet_hex(size=512, seed=74):
    """Hexagons in outline, two across the repeat, a woven loop pile."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    # A hexagon grid two across: columns of flat-topped hexagons.
    r = n / 4.0 / 0.866                               # circumradius
    cx = n / 2.0                                       # column pitch along x
    pitch_y = n / 2.0                                  # row pitch
    best = np.full((n, n), np.inf)
    for i in range(-1, 4):
        for j in range(-1, 4):
            hx = i * cx / 1.0
            hy = j * pitch_y + (pitch_y / 2.0 if i % 2 else 0.0)
            dx, dy = np.abs(x - hx), np.abs(y - hy)
            # Hexagon distance (pointy sides left and right).
            d = np.maximum(dx * 0.866 + dy * 0.5, dy)
            best = np.minimum(best, d)
    edge = np.abs(best - pitch_y / 2.0 * 0.92)
    line = np.clip(1.0 - (edge - 6.0) / 3.0, 0.0, 1.0)
    inner = np.abs(best - pitch_y / 2.0 * 0.62)
    line2 = np.clip(1.0 - (inner - 3.0) / 2.5, 0.0, 1.0)
    field = _pile(rng, n, (196, 160, 118), spread=0.08)
    brown = _pile(rng, n, (104, 64, 34), spread=0.08)
    rust = _pile(rng, n, (160, 84, 38), spread=0.08)
    out = field * (1 - line[..., None]) + brown * line[..., None]
    out = out * (1 - line2[..., None]) + rust * line2[..., None]
    # Loops: a fine weave.
    weave = 1.0 + 0.05 * np.sin(x * 2 * np.pi / 4.0) * np.sin(y * 2 * np.pi / 4.0)
    return Image.fromarray(to_srgb8(out * weave[..., None]))


# --- walls, desks ------------------------------------------------------------------

def plaster_cream(size=512, seed=75):
    rng = np.random.default_rng(seed)
    stipple = band_noise(rng, (size, size), 40, 160, 0.3)
    cloud = band_noise(rng, (size, size), 1, 6, 1.0)
    v = 1.0 + 0.025 * stipple + 0.02 * cloud
    return Image.fromarray(to_srgb8(srgb((226, 212, 184)) * v[..., None]))


def laminate_white(size=256, seed=76):
    rng = np.random.default_rng(seed)
    pebble = band_noise(rng, (size, size), 30, 120, 0.2)
    v = 1.0 + 0.02 * pebble
    return Image.fromarray(to_srgb8(srgb((228, 224, 210)) * v[..., None]))


def steel_green(size=256, seed=77):
    rng = np.random.default_rng(seed)
    orange_peel = band_noise(rng, (size, size), 20, 80, 0.4)
    cloud = band_noise(rng, (size, size), 1, 5, 1.0)
    v = 1.0 + 0.015 * orange_peel + 0.02 * cloud
    return Image.fromarray(to_srgb8(srgb((170, 186, 150)) * v[..., None]))


def ceiling_perforated(size=512, seed=78):
    """Two 60 cm acoustic tiles across a repeat (64 units): warm white,
    perforated in a grid of small holes with a fissured face, a recessed
    reveal at each tile's edge where it sits in the grid."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    tile = n / 2.0
    tx, ty = np.mod(x, tile), np.mod(y, tile)
    edge = np.minimum(np.minimum(tx, tile - tx), np.minimum(ty, tile - ty))
    pitch = tile / 24.0
    hx, hy = np.mod(tx - tile / 48.0, pitch) - pitch / 2.0, np.mod(ty - tile / 48.0, pitch) - pitch / 2.0
    hole = np.hypot(hx, hy) < pitch * 0.17
    fissure = np.clip(band_noise(rng, (n, n), 30, 120, 0.3), 1.6, None) - 1.6
    v = np.ones((n, n)) * (1.0 + 0.02 * band_noise(rng, (n, n), 2, 10, 1.0))
    v = v * (1.0 - 0.18 * fissure) * np.where(hole, 0.55, 1.0)
    grid = edge < 3.0
    v = np.where(grid, 0.80, v)
    v = np.where((edge >= 3.0) & (edge < 5.0), 0.9, v)
    return Image.fromarray(to_srgb8(srgb((232, 224, 204)) * v[..., None]))


def ceiling_suspended(size=512, seed=91):
    """A suspended ceiling: two 2' x 4' lay-in tiles side by side across a
    repeat (4' square, 68 units), in a white enamelled T-bar grid. The
    tiles are fissured mineral fibre -- worm-like grooves and pinholes in
    an off-white face -- and sit a little above the bars, so a thin shadow
    runs inside each bar's edge."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    # Tiles 2' wide (x, half the repeat) by 4' long (y, the whole repeat).
    tx = np.mod(x, n / 2.0)
    ty = y
    ex = np.minimum(tx, n / 2.0 - tx)
    ey = np.minimum(ty, n - ty)
    edge = np.minimum(ex, ey)
    bar = 6.0                                   # half a 1" T-bar, in pixels
    # Fissures: thin, wandering grooves (ridges of band-passed noise).
    from PIL import ImageFilter
    a = band_noise(rng, (n, n), 22, 90, 0.4)
    mask = band_noise(rng, (n, n), 6, 30, 0.8)
    fissure = np.clip(1.0 - np.abs(a) / 0.13, 0, 1) ** 2 * np.clip((mask + 0.3) * 1.5, 0, 1)
    fissure = np.asarray(Image.fromarray((fissure * 255).astype(np.uint8)).filter(
        ImageFilter.GaussianBlur(0.6)), dtype=np.float64) / 255.0
    pin = (rng.random((n, n)) < 0.0035).astype(np.float64)
    pin = np.asarray(Image.fromarray((pin * 255).astype(np.uint8)).filter(
        ImageFilter.GaussianBlur(0.7)), dtype=np.float64) / 255.0
    v = 1.0 + 0.025 * band_noise(rng, (n, n), 2, 16, 1.0) + 0.02 * band_noise(rng, (n, n), 40, 160, 0.5)
    v = v * (1.0 - 0.35 * fissure) * (1.0 - 0.4 * np.clip(pin * 2.5, 0, 1))
    tile = srgb((226, 222, 210)) * v[..., None]
    # The tile's shadow just inside the bar, and the bar itself.
    shadow = np.clip(1.0 - (edge - bar) / 5.0, 0, 1) * (edge >= bar)
    tile = tile * (1.0 - 0.28 * shadow)[..., None]
    enamel = srgb((240, 238, 232)) * (1.0 - 0.10 * np.clip(np.abs(edge - bar / 2) / bar, 0, 1))[..., None]
    out = np.where((edge < bar)[..., None], enamel, tile)
    return Image.fromarray(to_srgb8(out))


def prismatic_lens_off(size=256, seed=79):
    """The prismatic diffuser with its tubes off: the same little pyramids,
    a cool grey-white, not glowing."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    p = 6.0
    fx, fy = np.abs(np.mod(x, p) - p / 2) / (p / 2), np.abs(np.mod(y, p) - p / 2) / (p / 2)
    facet = 0.80 + 0.20 * (1.0 - np.maximum(fx, fy))
    v = facet * (1.0 + 0.01 * band_noise(rng, (n, n), 2, 8, 1.0))
    return Image.fromarray(to_srgb8(srgb((196, 198, 196)) * v[..., None]))


def troffer_lens_off(width=256, height=512, seed=83):
    """One whole 2' x 4' troffer lens with its tubes off, mapped once over
    the fitting (U across it, V along it): the fine prismatic pyramids in a
    cool grey-white, and behind the diffuser, faintly, what is in the box --
    two dead tubes along its length with their dark lampholders at the
    ends, the ballast channel between them, a little dust and a shadow
    where the lens meets its frame."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:height, 0:width].astype(np.float64)
    p = 6.0
    fx, fy = np.abs(np.mod(x, p) - p / 2) / (p / 2), np.abs(np.mod(y, p) - p / 2) / (p / 2)
    v = 0.80 + 0.20 * (1.0 - np.maximum(fx, fy))
    u, w = x / width, y / height
    # The tubes, seen through a diffuser: soft dark bands, slightly bluish.
    shadow = np.zeros_like(u)
    for c in (0.31, 0.69):
        band = np.exp(-((u - c) / 0.045) ** 2)
        ends = np.clip((w - 0.035) / 0.02, 0, 1) * np.clip((0.965 - w) / 0.02, 0, 1)
        shadow += 0.16 * band * ends
        # Lampholders: short darker blocks at each end of a tube.
        holder = np.exp(-((u - c) / 0.06) ** 2) * (np.exp(-((w - 0.03) / 0.012) ** 2)
                                                  + np.exp(-((w - 0.97) / 0.012) ** 2))
        shadow += 0.22 * holder
    # The ballast channel down the middle, and a cross-strap at mid-length.
    shadow += 0.07 * np.exp(-((u - 0.5) / 0.07) ** 2)
    shadow += 0.05 * np.exp(-((w - 0.5) / 0.01) ** 2) * np.exp(-((u - 0.5) / 0.35) ** 2)
    # The frame's shadow at the edges, dust gathered in them.
    edge = np.minimum(np.minimum(u, 1 - u) * width, np.minimum(w, 1 - w) * height)
    shadow += 0.22 * np.exp(-edge / 7.0)
    dust = band_noise(rng, (height, width), 2, 24, 1.0)
    v = v * (1.0 - shadow) * (1.0 + 0.025 * dust)
    tint = srgb((200, 203, 204))
    return Image.fromarray(to_srgb8(tint * v[..., None]))


def _solid(colour, gloss_noise=0.03, seed=7):
    """A plain painted or moulded colour, barely varied."""
    def make(size=64):
        rng = np.random.default_rng(seed)
        v = 1.0 + gloss_noise * band_noise(rng, (size, size), 2, 8, 1.0)
        return Image.fromarray(to_srgb8(srgb(colour) * v[..., None]))
    return make


def prismatic_lens(size=256, seed=79):
    """A fluorescent fitting's prismatic diffuser, lit from behind: a fine
    grid of little pyramids, brighter over the tubes."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    p = 6.0
    fx, fy = np.abs(np.mod(x, p) - p / 2) / (p / 2), np.abs(np.mod(y, p) - p / 2) / (p / 2)
    facet = 0.86 + 0.14 * (1.0 - np.maximum(fx, fy))
    tubes = 0.88 + 0.12 * np.cos((x / n) * 2 * np.pi * 2) ** 2
    v = facet * tubes * (1.0 + 0.01 * band_noise(rng, (n, n), 2, 8, 1.0))
    return Image.fromarray(to_srgb8(srgb((255, 246, 226)) * v[..., None]))


def fabric_taupe(size=512, seed=80):
    """Partition fabric: an oatmeal-taupe hopsack weave, slubby."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    weave = (np.sin(x * 2 * np.pi / 4.0) * np.sin(y * 2 * np.pi / 4.0))
    slub_x = np.repeat(band_noise(rng, (1, n), 10, 120, 0.5), n, axis=0)
    slub_y = np.repeat(band_noise(rng, (n, 1), 10, 120, 0.5), n, axis=1)
    v = 1.0 + 0.06 * weave + 0.04 * slub_x + 0.04 * slub_y + 0.03 * band_noise(rng, (n, n), 1, 6, 1.0)
    return Image.fromarray(to_srgb8(srgb((168, 150, 128)) * v[..., None]))


def brick_brown(size=1024, seed=81):
    """Brown wire-cut brick in stretcher bond, recessed pale mortar: eight
    courses and four bricks across a repeat (about 90 cm, 50 units)."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    rows, cols = 8, 4
    bh, bw = n / rows, n / cols
    r = np.floor(y / bh)
    xs = x + (r % 2) * bw / 2.0
    c = np.floor(xs / bw) % cols
    ly, lx = np.mod(y, bh), np.mod(xs, bw)
    mortar = (ly < 9) | (lx < 9)
    ids = (r * cols + c).astype(int)
    tone = rng.uniform(0.78, 1.15, rows * cols)[ids]
    hue = rng.uniform(-0.06, 0.06, rows * cols)[ids]
    base = srgb((118, 66, 44))
    grain = band_noise(rng, (n, n), 40, 200, 0.3)
    pits = band_noise(rng, (n, n), 60, 250, 0.0) > 2.2
    wire = np.repeat(band_noise(rng, (n, 1), 100, 400, 0.0), n, axis=1)
    v = tone * (1.0 + 0.05 * grain + 0.04 * wire) * np.where(pits, 0.7, 1.0)
    rgb = base * v[..., None]
    rgb[..., 0] *= 1.0 + hue
    rgb[..., 2] *= 1.0 - hue
    mortar_c = srgb((150, 138, 118)) * (1.0 + 0.06 * grain)[..., None]
    rgb = np.where(mortar[..., None], mortar_c * 0.8, rgb)
    return Image.fromarray(to_srgb8(rgb))


def aluminium_satin(size=256, seed=82):
    rng = np.random.default_rng(seed)
    brush = np.repeat(band_noise(rng, (size, 1), 20, 120, 0.0), size, axis=1)
    v = 1.0 + 0.04 * brush + 0.02 * band_noise(rng, (size, size), 1, 6, 1.0)
    return Image.fromarray(to_srgb8(srgb((196, 196, 192)) * v[..., None]))


def bronze_anodised(size=256, seed=83):
    rng = np.random.default_rng(seed)
    brush = np.repeat(band_noise(rng, (size, 1), 20, 120, 0.0), size, axis=1)
    v = 1.0 + 0.05 * brush + 0.03 * band_noise(rng, (size, size), 1, 6, 1.0)
    return Image.fromarray(to_srgb8(srgb((84, 62, 42)) * v[..., None]))


def door_walnut(seed=84):
    """A flush walnut-veneered door, 72 by 140 units, one book-matched leaf;
    a brass lever handle and rose at its left, at hand height. Both faces of
    a leaf map U the same way, so the handle is at the same end from either
    side (the hinge at the other)."""
    w, h = 256, 512
    wood = walnut_panel(512, boards=2, seed=seed).resize((w, h), Image.LANCZOS)
    img = np.asarray(wood, dtype=np.float64) / 255.0
    img = img ** 2.2
    y, x = np.mgrid[0:h, 0:w].astype(np.float64)
    # A shallow shadow line round the edge (the leaf's arris).
    edge = np.minimum(np.minimum(x, w - 1 - x), np.minimum(y, h - 1 - y))
    img = img * (0.75 + 0.25 * np.clip(edge / 4.0, 0, 1))[..., None]
    brass = srgb((196, 152, 72))
    cy = h * (1.0 - 0.52)                  # hand height, about 95 cm
    rose = np.hypot(x - w * 0.11, y - cy) < w * 0.045
    lever = (np.abs(y - cy) < h * 0.008) & (x > w * 0.11) & (x < w * 0.30)
    knob = np.hypot(x - w * 0.30, y - cy) < h * 0.008
    metal = rose | lever | knob
    shine = 0.75 + 0.5 * np.clip(1.0 - np.abs(y - cy + 2.0) / (h * 0.01), 0, 1)
    img = np.where(metal[..., None], brass * shine[..., None], img)
    # Its shadow on the veneer, below and right.
    shadow = np.roll(np.roll(metal, 3, axis=0), 2, axis=1) & ~metal
    img = np.where(shadow[..., None], img * 0.6, img)
    return Image.fromarray(to_srgb8(img))


# --- the whole floor (tools/make_office_1970s.py) ---------------------------------

def ceiling_linear(size=512, seed=201):
    """A linear strip ceiling, the general office's: narrow off-white
    enamelled aluminium strips with dark open joints between, four strips
    to the repeat (68 units, 4'), the faint ribbing of each strip's
    rolled edges."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    pitch = n / 4.0
    u = np.mod(y, pitch)
    joint = u < pitch * 0.09
    rib = 1.0 - 0.06 * np.exp(-((u - pitch * 0.13) / 3.0) ** 2) - 0.06 * np.exp(-((u - pitch * 0.96) / 3.0) ** 2)
    v = rib * (1.0 + 0.015 * band_noise(rng, (n, n), 2, 12, 1.0))
    v = np.where(joint, 0.22, v)
    return Image.fromarray(to_srgb8(srgb((236, 232, 220)) * v[..., None]))


def vinyl_tiles(size=512, seed=202):
    """Thermoplastic floor tiles, 12" square (four across a 68-unit
    repeat): marbled oatmeal and a few brown, laid at random, a
    dark hairline at the joints, scuffs and wax build-up."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    tiles = 4
    t = n / tiles
    ix, iy = np.floor(x / t).astype(int), np.floor(y / t).astype(int)
    light, dark = srgb((206, 192, 160)), srgb((140, 104, 70))
    pick = rng.random((tiles, tiles)) < 0.22
    base = np.where(pick[iy, ix][..., None], dark, light)
    marble = band_noise(rng, (n, n), 6, 60, 0.6)
    streak = band_noise(rng, (n, n), 2, 10, 1.0)
    v = 1.0 + 0.07 * marble + 0.04 * streak
    tone = rng.uniform(0.94, 1.06, (tiles, tiles))[iy, ix]
    out = base * (v * tone)[..., None]
    jx, jy = np.mod(x, t), np.mod(y, t)
    joint = (np.minimum(jx, t - jx) < 1.2) | (np.minimum(jy, t - jy) < 1.2)
    out = np.where(joint[..., None], out * 0.6, out)
    scuff = np.clip(band_noise(rng, (n, n), 20, 90, 0.3) - 1.8, 0, 1)
    out = out * (1.0 - 0.25 * scuff)[..., None]
    return Image.fromarray(to_srgb8(out))


def carpet_oatmeal(size=512, seed=203):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (196, 184, 158), spread=0.08)))


def carpet_brown(size=512, seed=204):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (104, 68, 44))))


def carpet_avocado(size=512, seed=205):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (118, 122, 58))))


def carpet_rust(size=512, seed=206):
    rng = np.random.default_rng(seed)
    return Image.fromarray(to_srgb8(_pile(rng, size, (150, 70, 36))))


def hessian_wall(size=512, seed=207):
    """Hessian wallcovering in oatmeal: a coarse open weave, slubs in both
    directions; the reception's and the directors' walls."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    weave = np.sin(x * 2 * np.pi / 6.0) * np.sin(y * 2 * np.pi / 6.0)
    slub_x = np.repeat(band_noise(rng, (1, n), 8, 90, 0.4), n, axis=0)
    slub_y = np.repeat(band_noise(rng, (n, 1), 8, 90, 0.4), n, axis=1)
    v = 1.0 + 0.09 * weave + 0.06 * slub_x + 0.06 * slub_y + 0.03 * band_noise(rng, (n, n), 1, 6, 1.0)
    return Image.fromarray(to_srgb8(srgb((190, 166, 124)) * v[..., None]))


def terrazzo(size=512, seed=208):
    """Polished terrazzo for the lift lobby: cream ground, chips of brown,
    rust, white and grey marble."""
    rng = np.random.default_rng(seed)
    n = size
    out = np.ones((n, n, 3)) * srgb((214, 204, 184))
    out *= (1.0 + 0.03 * band_noise(rng, (n, n), 2, 10, 1.0))[..., None]
    img = Image.fromarray(to_srgb8(out))
    from PIL import ImageDraw
    d = ImageDraw.Draw(img)
    cols = [(120, 74, 48), (170, 92, 52), (240, 236, 226), (130, 126, 118), (70, 54, 44), (200, 170, 130)]
    for _ in range(2600):
        cx, cy = rng.uniform(0, n), rng.uniform(0, n)
        r = rng.uniform(1.0, 5.5) if rng.random() < 0.9 else rng.uniform(6, 10)
        c = cols[int(rng.integers(0, len(cols)))]
        pts = [(cx + r * math.cos(a) * rng.uniform(0.6, 1.2), cy + r * math.sin(a) * rng.uniform(0.6, 1.2))
               for a in np.linspace(0, 2 * math.pi, 7)[:-1]]
        for ox in (-n, 0, n):
            for oy in (-n, 0, n):
                d.polygon([(px + ox, py + oy) for px, py in pts], fill=c)
    return img


def galvanised(size=256, seed=209):
    """Galvanised sheet steel, the ducts': spangle in grey crystals."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    pts = rng.uniform(0, n, (90, 2))
    tones = rng.uniform(0.86, 1.1, 90)
    d = np.full((n, n), np.inf)
    idx = np.zeros((n, n), int)
    for k, (px, py) in enumerate(pts):
        dx = np.minimum(np.abs(x - px), n - np.abs(x - px))
        dy = np.minimum(np.abs(y - py), n - np.abs(y - py))
        dd = dx * dx + dy * dy
        closer = dd < d
        d = np.where(closer, dd, d)
        idx = np.where(closer, k, idx)
    v = tones[idx] * (1.0 + 0.02 * band_noise(rng, (n, n), 4, 40, 0.5))
    return Image.fromarray(to_srgb8(srgb((168, 170, 170)) * v[..., None]))


def soffit_dark(size=256, seed=210):
    """The structural soffit over the open ceiling: concrete painted a
    dull dark grey, its shuttering boards just showing."""
    rng = np.random.default_rng(seed)
    n = size
    boards = np.repeat(rng.uniform(0.9, 1.08, (1, 4)), n // 4, axis=1)
    v = boards * (1.0 + 0.05 * band_noise(rng, (n, n), 2, 30, 0.7))
    return Image.fromarray(to_srgb8(srgb((70, 68, 66)) * v[..., None]))


def door_walnut_kick(seed=84):
    """The office door (door_walnut) worn: an aluminium kick plate across
    its foot, scuffed, and a darker patch round the handle."""
    img = np.asarray(door_walnut(seed), dtype=np.float64) / 255.0
    img = img ** 2.2
    h, w = img.shape[:2]
    rng = np.random.default_rng(seed + 1)
    y, x = np.mgrid[0:h, 0:w].astype(np.float64)
    plate = y > h * 0.9
    alu = srgb((180, 180, 176)) * (1.0 + 0.03 * band_noise(rng, (h, w), 10, 60, 0.0))[..., None]
    scuff = np.clip(band_noise(rng, (h, w), 20, 120, 0.2) - 1.4, 0, 1)
    alu = alu * (1.0 - 0.35 * scuff)[..., None]
    img = np.where(plate[..., None], alu, img)
    img[(np.abs(y - h * 0.9) < 1.5)] *= 0.5
    grime = np.exp(-((x - w * 0.12) ** 2 + (y - h * 0.48) ** 2) / (2 * (w * 0.08) ** 2))
    img *= (1.0 - 0.18 * grime)[..., None]
    return Image.fromarray(to_srgb8(img))


def plaster_faded(size=256, seed=75):
    """Where a picture hung for years: the cream paint unfaded, a touch
    paler and cleaner than the wall round it."""
    rng = np.random.default_rng(seed)
    v = 1.0 + 0.02 * band_noise(rng, (size, size), 40, 160, 0.3)
    return Image.fromarray(to_srgb8(srgb((236, 226, 202)) * v[..., None]))


def cork_tiles(size=512, seed=211):
    """Cork wall tiles, 30 cm, the library's: dark baked cork, granular,
    each tile a slightly different tone."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    t = n / 2.0
    ix, iy = np.floor(x / t).astype(int), np.floor(y / t).astype(int)
    tone = rng.uniform(0.85, 1.12, (2, 2))[iy, ix]
    gran = rng.normal(0, 1, (n, n))
    v = tone * (1.0 + 0.10 * gran + 0.06 * band_noise(rng, (n, n), 20, 100, 0.3))
    out = srgb((128, 82, 46)) * v[..., None]
    jx, jy = np.mod(x, t), np.mod(y, t)
    joint = (np.minimum(jx, t - jx) < 1.0) | (np.minimum(jy, t - jy) < 1.0)
    out = np.where(joint[..., None], out * 0.55, out)
    return Image.fromarray(to_srgb8(out))


def laminate_teak(size=512, seed=212):
    """Teak-grain laminate, the general office's desk tops and the
    reception's walnut-look counter: warm orange-brown, a straight grain."""
    rng = np.random.default_rng(seed)
    n = size
    grain = np.repeat(band_noise(rng, (1, n), 20, 240, 0.6), n, axis=0)
    fine = band_noise(rng, (n // 8, n), 1, 200, 0.4)
    fine = np.repeat(fine, 8, axis=0)[:n]
    v = 1.0 + 0.12 * grain + 0.05 * fine
    return Image.fromarray(to_srgb8(srgb((150, 92, 50)) * v[..., None]))


def enamel_putty(size=64, seed=213):
    return _solid((190, 178, 156), seed=seed)(size)


# --- the boardroom's overhead projector (tools/ohp_slides.py) ---------------------

def ohp_screen():
    """The screen's picture: the transparency on the glass, thrown by the
    overhead projector, keystoned."""
    import ohp_slides
    return ohp_slides.screen_still()


def ohp_sheet():
    """The transparency lying on the projector's lit stage."""
    import ohp_slides
    return ohp_slides.stage_still()


def _cookie(facing):
    def make():
        import ohp_slides
        return ohp_slides.beam_cookie(facing)
    return make



# --- back of house ------------------------------------------------------------

def quarry_tiles(size=512, seed=221):
    """Red-brown quarry tiles, 6" square (eight across a 68-unit repeat), in
    grey cement joints; each tile a shade off, a few darker, worn paler
    down the middle of a walkway."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    tiles = 8
    t = n / tiles
    ix, iy = np.floor(x / t).astype(int), np.floor(y / t).astype(int)
    base = srgb((146, 70, 44))
    tone = rng.uniform(0.82, 1.12, (tiles, tiles))
    tone[rng.random((tiles, tiles)) < 0.12] *= 0.72
    v = 1.0 + 0.06 * band_noise(rng, (n, n), 8, 80, 0.5) + 0.04 * band_noise(rng, (n, n), 60, 200, 0.0)
    out = base * (v * tone[iy, ix])[..., None]
    jx, jy = np.mod(x, t), np.mod(y, t)
    edge = np.minimum(np.minimum(jx, t - jx), np.minimum(jy, t - jy))
    out = np.where((edge < 2.2)[..., None], srgb((96, 92, 84)) * v[..., None], out)
    out = np.where(((edge >= 2.2) & (edge < 4.0))[..., None], out * 0.85, out)
    return Image.fromarray(to_srgb8(out))


def _paint(rng, size, colour, peel=0.02):
    v = 1.0 + peel * band_noise(rng, (size, size), 30, 120, 0.3) + 0.02 * band_noise(rng, (size, size), 1, 6, 1.0)
    return Image.fromarray(to_srgb8(srgb(colour) * v[..., None]))


def paint_orange(size=256, seed=222):
    """Gloss burnt orange, the service corridors' dado band."""
    return _paint(np.random.default_rng(seed), size, (178, 82, 34))


def paint_grey_dark(size=256, seed=223):
    """Dark grey eggshell, the kick base."""
    return _paint(np.random.default_rng(seed), size, (62, 62, 62), 0.04)


def paint_teal(size=256, seed=224):
    """Teal gloss, the lower walls of the security corridor."""
    return _paint(np.random.default_rng(seed), size, (48, 112, 108))


def paint_beige(size=256, seed=225):
    """Pale beige emulsion, the walls above."""
    return _paint(np.random.default_rng(seed), size, (214, 200, 170))


def rock_bare(size=512, seed=226):
    """Bare rock where the wall gives out: grey-brown, fissured, wet in
    places, drill marks."""
    rng = np.random.default_rng(seed)
    n = size
    big = band_noise(rng, (n, n), 2, 16, 1.2)
    mid = band_noise(rng, (n, n), 16, 80, 0.8)
    fine = band_noise(rng, (n, n), 80, 250, 0.0)
    crack = np.clip(1.0 - np.abs(band_noise(rng, (n, n), 3, 12, 1.0)) * 6.0, 0, 1)
    v = 1.0 + 0.22 * big + 0.12 * mid + 0.06 * fine - 0.5 * crack ** 3
    wet = np.clip(band_noise(rng, (n, n), 1, 5, 1.0) - 0.6, 0, 1)
    col = srgb((104, 98, 88)) * (1.0 - 0.3 * wet)[..., None] + srgb((70, 60, 48)) * (0.2 * wet)[..., None]
    return Image.fromarray(to_srgb8(col * np.clip(v, 0.2, 2.0)[..., None]))


def concrete_board(size=512, seed=227):
    """Board-marked concrete, the basement's soffit and the plant room."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    boards = 6
    t = n / boards
    tone = rng.uniform(0.92, 1.06, boards)[np.floor(y / t).astype(int) % boards]
    grain = band_noise(rng, (n, n // 8), 4, 40, 0.5)
    grain = np.repeat(grain, 8, axis=1)
    v = tone * (1.0 + 0.03 * grain + 0.05 * band_noise(rng, (n, n), 20, 160, 0.2))
    joint = np.mod(y, t) < 2.0
    v = np.where(joint, v * 0.8, v)
    return Image.fromarray(to_srgb8(srgb((150, 146, 138)) * v[..., None]))


def steel_plate(size=256, seed=228):
    """Heavy painted steel in grey-green, rivets round the edge of a plate."""
    rng = np.random.default_rng(seed)
    n = size
    v = 1.0 + 0.03 * band_noise(rng, (n, n), 20, 80, 0.4) + 0.04 * band_noise(rng, (n, n), 1, 6, 1.0)
    out = srgb((84, 92, 86)) * v[..., None]
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    for k in range(8):
        c = (k + 0.5) * n / 8
        for cx, cy in ((c, 8), (c, n - 8), (8, c), (n - 8, c)):
            r = np.hypot(x - cx, y - cy)
            out = np.where((r < 4.5)[..., None], out * (1.3 - 0.1 * r / 4.5)[..., None], out)
    seam = (np.minimum(x, n - x) < 1.5) | (np.minimum(y, n - y) < 1.5)
    out = np.where(seam[..., None], out * 0.5, out)
    return Image.fromarray(to_srgb8(out))

# --- the daylit building: polished floors, sage plaster, numbered doors -----------

def terrazzo_polished(size=1024, seed=231):
    """Terrazzo ground fine and polished for the reception hall: a warm
    cream matrix, small chips of brown, rust, white and grey marble (a few
    larger), the odd brass divider strip at the edge of a bay."""
    rng = np.random.default_rng(seed)
    n = size
    out = np.ones((n, n, 3)) * srgb((222, 212, 192))
    out *= (1.0 + 0.035 * band_noise(rng, (n, n), 2, 10, 1.0) + 0.02 * band_noise(rng, (n, n), 20, 80, 0.3))[..., None]
    img = Image.fromarray(to_srgb8(out))
    from PIL import ImageDraw
    d = ImageDraw.Draw(img)
    cols = [(128, 82, 54), (176, 98, 56), (244, 240, 232), (136, 132, 124), (82, 64, 52), (206, 178, 140),
            (236, 228, 214)]
    for _ in range(14000):
        cx, cy = rng.uniform(0, n), rng.uniform(0, n)
        r = rng.uniform(0.8, 3.0) if rng.random() < 0.93 else rng.uniform(4.0, 7.0)
        c = cols[int(rng.integers(0, len(cols)))]
        pts = [(cx + r * math.cos(a) * rng.uniform(0.6, 1.2), cy + r * math.sin(a) * rng.uniform(0.6, 1.2))
               for a in np.linspace(0, 2 * math.pi, 6)[:-1]]
        for ox in (-n, 0, n):
            for oy in (-n, 0, n):
                if -12 < cx + ox < n + 12 and -12 < cy + oy < n + 12:
                    d.polygon([(px + ox, py + oy) for px, py in pts], fill=c)
    a = np.asarray(img, dtype=np.float64)
    a[:3, :] = a[:3, :] * 0.4 + np.array([196, 152, 72]) * 0.6
    a[:, :3] = a[:, :3] * 0.4 + np.array([196, 152, 72]) * 0.6
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def lino_greygreen(size=512, seed=232):
    """Sheet linoleum, pale grey-green and marbled, waxed to a dull shine:
    a seam across the repeat, scuffs and a darker worn path."""
    rng = np.random.default_rng(seed)
    n = size
    marble = band_noise(rng, (n, n), 4, 40, 0.7)
    fine = band_noise(rng, (n, n), 60, 200, 0.3)
    v = 1.0 + 0.06 * marble + 0.02 * fine
    out = srgb((176, 188, 170)) * v[..., None]
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    out = np.where((np.abs(x - n * 0.5) < 0.8)[..., None], out * 0.8, out)
    scuff = np.clip(band_noise(rng, (n, n), 16, 80, 0.3) - 1.7, 0, 1)
    out = out * (1.0 - 0.22 * scuff)[..., None]
    return Image.fromarray(to_srgb8(out))


def plaster_sage(size=512, seed=233):
    """Painted plaster in a pale sage, olive-cream: a fine roller stipple,
    soft clouding, a few faint scuffs low down."""
    rng = np.random.default_rng(seed)
    stipple = band_noise(rng, (size, size), 40, 160, 0.3)
    cloud = band_noise(rng, (size, size), 1, 6, 1.0)
    v = 1.0 + 0.022 * stipple + 0.025 * cloud
    return Image.fromarray(to_srgb8(srgb((204, 206, 176)) * v[..., None]))


def carpet_ochre_grid(size=512, seed=234):
    """Mustard-ochre loop pile in a fine woven grid, a worn, flattened
    path through it, a few stains."""
    rng = np.random.default_rng(seed)
    n = size
    pile = _pile(rng, n, (184, 142, 54), spread=0.07)
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    pitch = n / 32.0
    grid = (np.minimum(np.mod(x, pitch), pitch - np.mod(x, pitch)) < 1.2) | \
           (np.minimum(np.mod(y, pitch), pitch - np.mod(y, pitch)) < 1.2)
    pile = np.where(grid[..., None], pile * 0.82, pile)
    wear = np.clip(band_noise(rng, (n, n), 1, 4, 1.0) * 0.5 + 0.5, 0, 1)
    pile = pile * (1.0 - 0.08 * wear)[..., None] + srgb((200, 180, 130)) * (0.06 * wear)[..., None]
    for _ in range(4):
        cx, cy, r = rng.uniform(0, n), rng.uniform(0, n), rng.uniform(6, 18)
        m = np.hypot(x - cx, y - cy) < r * (1 + 0.3 * band_noise(rng, (n, n), 4, 12, 0.5))
        pile = np.where(m[..., None], pile * 0.86, pile)
    return Image.fromarray(to_srgb8(pile))


def paving_slabs(size=512, seed=235):
    """Pale concrete paving slabs on a roof terrace, two across, weathered,
    the joints dark and mossy."""
    rng = np.random.default_rng(seed)
    n = size
    y, x = np.mgrid[0:n, 0:n].astype(np.float64)
    t = n / 2.0
    ix, iy = np.floor(x / t).astype(int), np.floor(y / t).astype(int)
    tone = rng.uniform(0.9, 1.08, (2, 2))[iy, ix]
    grit = band_noise(rng, (n, n), 60, 220, 0.4)
    stain = band_noise(rng, (n, n), 2, 12, 1.0)
    out = srgb((178, 174, 162)) * (tone * (1.0 + 0.05 * grit + 0.06 * stain))[..., None]
    jx, jy = np.mod(x, t), np.mod(y, t)
    joint = (np.minimum(jx, t - jx) < 2.5) | (np.minimum(jy, t - jy) < 2.5)
    out = np.where(joint[..., None], out * 0.45 + srgb((60, 70, 40)) * 0.15, out)
    return Image.fromarray(to_srgb8(out))


#: The numbered doors: room numbers 401..448 in an 8 x 6 atlas, a door to
#: a cell (see door_numbers).
DOOR_NUMBERS = (8, 6, 401)


def door_numbers(cell=(160, 320)):
    """Flush doors, painted a warm grey-white, each its room number stencilled
    big at head height in black; a steel kick plate, a finger plate and a
    lever handle. Cell k (left to right, top down) is room 401 + k."""
    from PIL import ImageDraw
    cols, rows, first = DOOR_NUMBERS
    w, h = cell
    out = Image.new('RGB', (w * cols, h * rows))
    rng = np.random.default_rng(236)
    font = paper.gothic(int(w * 0.34), demi=True)
    for k in range(cols * rows):
        base = srgb((222, 222, 212)) * (1.0 + 0.015 * band_noise(rng, (h, w), 10, 60, 0.4))[..., None]
        yy, xx = np.mgrid[0:h, 0:w].astype(np.float64)
        edge = np.minimum(np.minimum(xx, w - 1 - xx), np.minimum(yy, h - 1 - yy))
        base = base * (0.8 + 0.2 * np.clip(edge / 3.0, 0, 1))[..., None]
        grime = np.clip(1.0 - np.abs(xx - w * 0.12) / (w * 0.12), 0, 1) * np.clip(1.0 - np.abs(yy - h * 0.52) / (h * 0.2), 0, 1)
        base = base * (1.0 - 0.10 * grime)[..., None]
        img = Image.fromarray(to_srgb8(base))
        d = ImageDraw.Draw(img)
        # Kick plate and finger plate.
        d.rectangle((4, int(h * 0.9), w - 4, h - 3), fill=(150, 152, 150))
        d.rectangle((int(w * 0.05), int(h * 0.36), int(w * 0.14), int(h * 0.48)), fill=(170, 172, 170))
        # The lever, at hand height by the free edge.
        cy = int(h * 0.52)
        d.ellipse((int(w * 0.07), cy - 6, int(w * 0.15), cy + 6), fill=(120, 120, 118))
        d.rectangle((int(w * 0.11), cy - 2, int(w * 0.32), cy + 2), fill=(150, 150, 148))
        # The number, stencilled: drawn, then cut by the stencil's bridges.
        text = str(first + k)
        box = d.textbbox((0, 0), text, font=font)
        tw, th = box[2] - box[0], box[3] - box[1]
        tx, ty = (w - tw) / 2 - box[0], h * 0.17 - box[1]
        layer = Image.new('L', (w, h), 0)
        ImageDraw.Draw(layer).text((tx, ty), text, fill=255, font=font)
        m = np.asarray(layer, dtype=np.float64) / 255.0
        for j in range(len(text)):
            bx = (w - tw) / 2 + tw * (j + 0.5) / len(text)
            m[:, int(bx - 1):int(bx + 2)] *= np.where((yy[:, :1] > ty + th * 0.42) & (yy[:, :1] < ty + th * 0.58), 0.0, 1.0)
        m = m * (0.85 + 0.15 * rng.random((h, w)))
        a = np.asarray(img, dtype=np.float64)
        a = a * (1.0 - m[..., None]) + np.array([28, 28, 30]) * m[..., None]
        out.paste(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)), ((k % cols) * w, (k // cols) * h))
    return out


MAKERS = {
    'walnut_panel.png': walnut_panel,
    'carpet_orange.png': carpet_orange,
    'carpet_hex.png': carpet_hex,
    'carpet_mustard.png': carpet_mustard,
    'plaster_cream.png': plaster_cream,
    'laminate_white.png': laminate_white,
    'steel_green.png': steel_green,
    'ceiling_perforated.png': ceiling_perforated,
    'prismatic_lens.png': prismatic_lens,
    'prismatic_lens_off.png': prismatic_lens_off,
    'troffer_lens_off.png': troffer_lens_off,
    # Paperwork and wall things (tools/office_paper.py).
    'corkboard.png': paper.corkboard,
    'print_circles.png': paper.print_circles,
    'print_arcs.png': paper.print_arcs,
    'legal_pad.png': paper.legal_pad,
    'typed_memo.png': paper.typed_memo,
    'calendar_sheet.png': paper.calendar_sheet,
    'ceiling_diffuser.png': paper.ceiling_diffuser,
    'return_grille.png': paper.return_grille,
    'wall_socket.png': paper.wall_socket,
    'rubber_black.png': _solid((22, 21, 22)),
    'pencil_yellow.png': _solid((226, 176, 34)),
    'ceiling_suspended.png': ceiling_suspended,
    'fabric_taupe.png': fabric_taupe,
    'brick_brown.png': brick_brown,
    'aluminium_satin.png': aluminium_satin,
    'bronze_anodised.png': bronze_anodised,
    'door_walnut.png': door_walnut,
    # The same picture twice: glowing by itself (an emissive screen), and as
    # plain paint the projector's own light (a cookie light) brings up.
    'ohp_screen.png': ohp_screen,
    'ohp_screen_lit.png': ohp_screen,
    'ohp_sheet.png': ohp_sheet,
    # The whole floor (tools/make_office_1970s.py).
    'ceiling_linear.png': ceiling_linear,
    'vinyl_tiles.png': vinyl_tiles,
    'carpet_oatmeal.png': carpet_oatmeal,
    'carpet_brown.png': carpet_brown,
    'carpet_avocado.png': carpet_avocado,
    'carpet_rust.png': carpet_rust,
    'hessian_wall.png': hessian_wall,
    'terrazzo.png': terrazzo,
    'galvanised.png': galvanised,
    'soffit_dark.png': soffit_dark,
    'door_walnut_kick.png': door_walnut_kick,
    'plaster_faded.png': plaster_faded,
    'cork_tiles.png': cork_tiles,
    'laminate_teak.png': laminate_teak,
    'enamel_putty.png': enamel_putty,
    'room_plates.png': paper.room_plates,
    'signs_70s.png': paper.signs_70s,
    'exit_sign.png': paper.exit_sign,
    'floor_directory.png': paper.floor_directory,
    'floor_plan.png': paper.floor_plan,
    'wall_planner.png': paper.wall_planner,
    'access_hatch.png': paper.access_hatch,
    'card_index.png': paper.card_index,
    'blotter.png': paper.blotter,
    'rota.png': paper.rota,
    'holiday_sheet.png': paper.holiday_sheet,
    'price_list.png': paper.price_list,
    'requisition_form.png': paper.requisition_form,
    'poster_travel.png': paper.poster_travel,
    'poster_coast.png': paper.poster_coast,
    'poster_tidy.png': paper.poster_tidy,
    'poster_safety.png': paper.poster_safety,
    'poster_energy.png': paper.poster_energy,
    'painting_field.png': paper.painting_field,
    'painting_stripes.png': paper.painting_stripes,
    'poster_conference.png': paper.poster_conference,
    'cartoon_strip.png': paper.cartoon_strip,
    'calendar_1979.png': paper.calendar_1979,
    'corkboard_b.png': paper.corkboard_b,
    'corkboard_c.png': paper.corkboard_c,
    'ledger_page.png': paper.ledger_page,
    'corkboard_d.png': paper.corkboard_d,
    **{name + '.png': paper.poster_maker(name) for name in paper.CAMPAIGN},
    'terrazzo_polished.png': terrazzo_polished,
    'lino_greygreen.png': lino_greygreen,
    'plaster_sage.png': plaster_sage,
    'carpet_ochre_grid.png': carpet_ochre_grid,
    'paving_slabs.png': paving_slabs,
    'door_numbers.png': door_numbers,
    'photo_woodland.png': paper.photo_woodland,
    'wall_calendar.png': paper.wall_calendar,
    'chalk_notes.png': paper.chalk_notes,
    'flipchart_plans.png': paper.flipchart_plans,
    'quarry_tiles.png': quarry_tiles,
    'paint_orange.png': paint_orange,
    'paint_grey_dark.png': paint_grey_dark,
    'paint_teal.png': paint_teal,
    'paint_beige.png': paint_beige,
    'rock_bare.png': rock_bare,
    'concrete_board.png': concrete_board,
    'steel_plate.png': steel_plate,
    # The projector light's beam, one per way it can face (no maps: the
    # folder is "cookies").
    'cookies/ohp_beam_pz.png': _cookie('+z'),
    'cookies/ohp_beam_nz.png': _cookie('-z'),
    'cookies/ohp_beam_px.png': _cookie('+x'),
    'cookies/ohp_beam_nx.png': _cookie('-x'),
}

#: Members of earlier packs no longer made.
STALE = tuple(stem + suffix for stem in ('slides_70s', 'ohp_show', 'ohp_show_lit', 'ohp_stage')
              for suffix in ('.gif', '.mat.json', '_n.webp', '_m.webp'))


def pack(keep_loose=False):
    """Every file in the folder into the pack (members kept when not loose),
    then the folder away unless *keep_loose*."""
    import shutil
    data = make_office_pack._read_pack(PACK)
    for name in STALE:
        data.pop(MEMBER + name, None)
    for top, _dirs, files in os.walk(FOLDER):
        for name in sorted(files):
            rel = os.path.relpath(os.path.join(top, name), FOLDER).replace(os.sep, '/')
            with open(os.path.join(top, name), 'rb') as handle:
                data[MEMBER + rel] = handle.read()
    make_office_pack.write(data, PACK)
    print('%s: %d members (%d KB)' % (PACK, len(data), os.path.getsize(PACK) // 1024))
    if not keep_loose:
        shutil.rmtree(FOLDER)


def main(only=(), keep_loose=False):
    import json
    import subprocess
    os.makedirs(FOLDER, exist_ok=True)
    made = []
    for name, make in MAKERS.items():
        if only and name not in only:
            continue
        path = os.path.join(FOLDER, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        made_image = make()
        if name.endswith('.gif'):
            frames, durations = made_image
            frames[0].save(path, save_all=True, append_images=frames[1:], duration=durations,
                           loop=0, optimize=False, disposal=1)
        else:
            made_image.save(path)
        print('%s (%d KB)' % (path, os.path.getsize(path) // 1024))
        stem = os.path.splitext(name)[0]
        if stem not in MATERIAL:
            continue        # not a surface: no sidecar, no maps (a GIF so stays plain paint)
        rough, spread, height, detail, parallax, metal = MATERIAL[stem]
        with open(os.path.join(FOLDER, stem + '.mat.json'), 'w') as handle:
            json.dump({'roughness_base': rough, 'roughness_range': spread,
                       'height_strength': height, 'detail': detail,
                       'parallax': parallax, 'metal': metal, **EXTRA.get(stem, {})},
                      handle, indent=2)
        # Rewritten without a "generated" block, the sidecar would make old
        # maps look hand-made (never re-baked): they go, and are baked anew.
        for suffix in ('_n.webp', '_m.webp'):
            stale = os.path.join(FOLDER, stem + suffix)
            if os.path.exists(stale):
                os.remove(stale)
        made.append(name)
    for name in STALE:
        if os.path.exists(os.path.join(FOLDER, name)):
            os.remove(os.path.join(FOLDER, name))
    if made:
        subprocess.run([sys.executable, os.path.join(HERE, 'make_material_maps.py'), '--force']
                       + [arg for name in made for arg in ('--only', '1970s/' + name)], check=True)
    pack(keep_loose)


if __name__ == '__main__':
    args = sys.argv[1:]
    keep = '--keep-loose' in args
    main(tuple(a for a in args if a != '--keep-loose'), keep)
