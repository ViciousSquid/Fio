#!/usr/bin/env python3
"""The pictures of the 1970s office's halls (tools/office_1970s_halls.py):
floors, paint, steel and rock for the brushes, and the control hall's
back-lit wall displays -- a lamp-matrix world map with its routing lines,
the traffic charts, the bank of world-time clocks, the master status board
and the circuit board -- and a few signs.

Packed by tools/make_70s_halls_models.py into
``assets/models_1970s_halls.fiopak`` as ``1970s_halls/<name>.png``. Every picture is drawn
here, deterministic from its seed: no real company, product or person.
Lettering is URW Gothic (tools/fonts); typed text FreeMono.
"""
from __future__ import annotations

import math

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

from make_conference_textures import band_noise, to_srgb8
import office_paper as paper

gothic = paper.gothic


def srgb(c):
    return (np.asarray(c, dtype=np.float64) / 255.0) ** 2.2


def _img(linear):
    return Image.fromarray(to_srgb8(linear))


def _paint(colour, size=256, seed=1, peel=0.015, cloud=0.025, scuff=0.0):
    """Gloss paint on plaster or steel: an orange-peel stipple, a soft
    cloud, and (with *scuff*) darker scuffs low down."""
    rng = np.random.default_rng(seed)
    v = 1.0 + peel * band_noise(rng, (size, size), 20, 90, 0.4) + cloud * band_noise(rng, (size, size), 1, 6, 1.0)
    if scuff:
        marks = np.clip(band_noise(rng, (size, size), 8, 40, 0.6) - 1.8, 0, None)
        v *= 1.0 - scuff * marks
    return _img(srgb(colour) * v[..., None])


# --- floors -------------------------------------------------------------------

def quarry_tile(size=512, n=4, seed=301):
    """Red-brown quarry tiles, 12" square, n x n to a repeat: each tile its
    own shade of fired clay, flecked, its edges a little rounded, in a grey
    cement joint; worn paler along the middle."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    t = size / n
    tx, ty = np.mod(x, t), np.mod(y, t)
    ix, iy = (x // t).astype(int), (y // t).astype(int)
    shades = rng.uniform(0.82, 1.12, (n, n))
    hue = rng.uniform(-1, 1, (n, n))
    base = srgb((150, 66, 42))
    tile = base[None, None, :] * shades[iy, ix][..., None]
    tile[..., 0] *= 1.0 + 0.06 * hue[iy, ix]
    tile[..., 1] *= 1.0 - 0.05 * hue[iy, ix]
    fleck = band_noise(rng, (size, size), 60, 220, 0.2)
    cloud = band_noise(rng, (size, size), 2, 14, 1.0)
    tile *= (1.0 + 0.05 * fleck + 0.07 * cloud)[..., None]
    edge = np.minimum(np.minimum(tx, t - tx), np.minimum(ty, t - ty))
    bevel = np.clip(edge / 4.0, 0, 1) ** 0.5
    tile *= (0.72 + 0.28 * bevel)[..., None]
    joint = edge < 2.2
    grout = srgb((98, 92, 84)) * (1.0 + 0.1 * fleck[..., None])
    out = np.where(joint[..., None], grout, tile)
    return _img(out)


def vinyl_mottled(size=512, n=4, seed=302):
    """Vinyl-asbestos floor tiles, 12" square, n x n to a repeat: a putty
    ground marbled with grey and brown streaks, alternate tiles laid turned
    (the streaks run the other way) and a shade apart, scuffed."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    t = size / n
    ix, iy = (x // t).astype(int), (y // t).astype(int)
    turned = (ix + iy) % 2 == 1
    streak_a = band_noise(rng, (size, size // 8), 3, 40, 0.8)
    streak_a = np.repeat(streak_a, 8, axis=1)
    streak_a = np.roll(streak_a, 3, axis=1)
    streak_b = streak_a.T
    streak = np.where(turned, streak_b, streak_a)
    marble = np.clip(np.abs(streak) - 1.1, 0, None)
    shade = rng.uniform(0.9, 1.06, (n, n))[iy, ix]
    ground = srgb((176, 166, 146))
    dark = srgb((92, 86, 76))
    m = np.clip(marble * 1.4, 0, 1)[..., None]
    c = ground * (1 - m) + dark * m
    chips = np.clip(band_noise(rng, (size, size), 80, 250, 0.1) - 2.0, 0, None)
    c *= (shade * (1.0 - 0.15 * chips) * (1.0 + 0.04 * band_noise(rng, (size, size), 1, 6, 1.0)))[..., None]
    tx, ty = np.mod(x, t), np.mod(y, t)
    edge = np.minimum(np.minimum(tx, t - tx), np.minimum(ty, t - ty))
    c *= np.where(edge < 1.2, 0.78, 1.0)[..., None]
    scuff = np.clip(band_noise(rng, (size, size), 6, 30, 0.7) - 2.0, 0, None)
    c *= (1.0 - 0.12 * scuff)[..., None]
    return _img(c)


# --- walls ----------------------------------------------------------------------

def paint_white(size=256, seed=303):
    return _paint((224, 222, 212), size, seed, peel=0.012, cloud=0.03)


def plaster_pale(size=512, seed=304):
    """The walls above the dado: pale warm plaster, a roller stipple, faint
    grime in clouds."""
    return _paint((214, 210, 194), size, seed, peel=0.02, cloud=0.04)


def dado_orange(size=256, seed=305):
    return _paint((178, 82, 30), size, seed, peel=0.02, cloud=0.03, scuff=0.15)


def dado_teal(size=256, seed=306):
    return _paint((40, 104, 104), size, seed, peel=0.02, cloud=0.03, scuff=0.15)


def kick_dark(size=256, seed=307):
    return _paint((46, 36, 30), size, seed, peel=0.02, cloud=0.05, scuff=0.25)


def steel_dark(size=256, seed=308):
    """Dark grey-green painted steel: the beams, stair strings and rails."""
    return _paint((52, 56, 54), size, seed, peel=0.03, cloud=0.05, scuff=0.2)


def steel_orange(size=256, seed=309):
    return _paint((190, 88, 28), size, seed, peel=0.03, cloud=0.04, scuff=0.1)


def steel_teal(size=256, seed=310):
    return _paint((46, 112, 112), size, seed, peel=0.03, cloud=0.04, scuff=0.1)


def cream_enamel(size=256, seed=311):
    return _paint((222, 210, 176), size, seed, peel=0.015, cloud=0.03)


def hazard_stripe(size=256, seed=312):
    """Yellow and black diagonal stripes, worn at the edges of the stripes;
    two stripes to a repeat, so it tiles."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    phase = np.mod((x + y) / size * 2.0, 1.0)
    yellow = srgb((222, 172, 24))
    black = srgb((22, 20, 18))
    s = np.where(phase < 0.5, 1.0, 0.0)[..., None]
    c = yellow * s + black * (1 - s)
    wear = np.clip(band_noise(rng, (size, size), 10, 60, 0.4) - 1.4, 0, None)
    c = c * (1.0 - 0.25 * wear[..., None]) + srgb((90, 84, 70)) * 0.25 * np.clip(wear, 0, 1)[..., None]
    return _img(c)


def duct_galv(size=256, seed=313):
    """Galvanised sheet: the spangle of the zinc, a standing seam across
    the repeat, a line of rivets beside it."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    spangle = band_noise(rng, (size, size), 10, 40, 0.0)
    v = 1.0 + 0.06 * np.round(spangle * 2) / 2 + 0.04 * band_noise(rng, (size, size), 1, 5, 1.0)
    seam = np.abs(x - size * 0.5) < 3
    v = np.where(seam, 1.15, v)
    v = np.where(np.abs(x - size * 0.5 - 4) < 1.5, 0.75, v)
    rivet = (np.hypot(np.mod(y, 32) - 16, x - size * 0.5 - 12) < 2.2)
    v = np.where(rivet, 1.2, v)
    return _img(srgb((150, 152, 150)) * v[..., None])


def concrete_board(size=512, seed=314):
    """Board-marked concrete: the grain of the shuttering boards, their
    joints, blowholes and a damp stain."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    boards = 6
    b = (y // (size / boards)).astype(int)
    grain = np.repeat(band_noise(rng, (size, size // 16), 2, 30, 0.6), 16, axis=1)
    v = 1.0 + 0.04 * grain + rng.uniform(-0.04, 0.04, boards)[b] + 0.05 * band_noise(rng, (size, size), 1, 6, 1.0)
    joint = np.abs(np.mod(y, size / boards)) < 2
    v = np.where(joint, 0.8, v)
    holes = np.clip(band_noise(rng, (size, size), 100, 250, 0.0) - 2.6, 0, None)
    v *= 1.0 - 0.4 * np.clip(holes, 0, 1)
    return _img(srgb((128, 126, 120)) * v[..., None])


def rock_hewn(size=512, seed=315):
    """Rough-hewn granite where the hall is cut into the mountain: grey
    with feldspar flecks, drill-hole half-barrels running up it, fractured
    faces in light and shade, damp dark streaks."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    big = band_noise(rng, (size, size), 1, 8, 1.4)
    mid = band_noise(rng, (size, size), 8, 40, 0.8)
    fine = band_noise(rng, (size, size), 60, 250, 0.1)
    facets = np.round(big * 3.0) / 3.0
    v = 0.78 + 0.12 * facets + 0.08 * mid + 0.05 * fine
    drill = np.exp(-((np.mod(x, size / 4) - size / 8) / 3.0) ** 2) * (big > -0.3)
    v -= 0.18 * drill
    streak = np.clip(np.repeat(band_noise(rng, (size, 32), 1, 12, 0.7), size // 32, axis=1), 0, None)
    v *= 1.0 - 0.12 * streak
    flecks = (fine > 2.1)
    c = srgb((118, 114, 108)) * v[..., None]
    c[flecks] = srgb((196, 170, 150))
    return _img(c)


def terrazzo_dark(size=512, seed=316):
    """The control hall's floor: dark green-black terrazzo, chips of white,
    grey and rust marble in it, ground and polished to a shine, brass
    dividing strips in a 1.2 m grid."""
    rng = np.random.default_rng(seed)
    v = 1.0 + 0.06 * band_noise(rng, (size, size), 2, 12, 1.0)
    out = srgb((40, 46, 42)) * v[..., None]
    for colour, n, r0, r1 in (((200, 198, 190), 2600, 1.0, 3.2), ((120, 124, 118), 3000, 1.0, 3.5),
                              ((150, 80, 50), 700, 1.0, 2.6), ((20, 22, 20), 1600, 1.5, 4.0)):
        ys, xs = rng.uniform(0, size, n), rng.uniform(0, size, n)
        rs = rng.uniform(r0, r1, n)
        yy, xx = np.mgrid[0:size, 0:size]
        for y, x, r in zip(ys, xs, rs):
            y0, y1, x0, x1 = int(max(0, y - r - 1)), int(min(size, y + r + 2)), int(max(0, x - r - 1)), \
                int(min(size, x + r + 2))
            m = (yy[y0:y1, x0:x1] - y) ** 2 + (xx[y0:y1, x0:x1] - x) ** 2 < r * r
            out[y0:y1, x0:x1][m] = srgb(colour) * rng.uniform(0.85, 1.1)
    out[:3, :] = srgb((176, 140, 70))
    out[:, :3] = srgb((176, 140, 70))
    return _img(out)


def vent_louvre(width=256, height=128):
    """A cream louvred vent grille: a pressed frame and nine slanted blades,
    the dark of the duct between them."""
    a = np.zeros((height, width, 3))
    yy, xx = np.mgrid[0:height, 0:width].astype(np.float64)
    cream = np.array([214, 204, 172])
    rim = 10
    inside = (xx > rim) & (xx < width - rim) & (yy > rim) & (yy < height - rim)
    a[:] = cream
    blades = 9
    pitch = (height - 2 * rim) / blades
    ty = np.mod(yy - rim, pitch) / pitch
    blade = np.clip(1.0 - ty * 1.6, 0.0, 1.0)
    shade = np.where(ty < 0.62, 0.55 + 0.5 * blade, 0.10 + 0.1 * ty)
    a = np.where(inside[..., None], cream * shade[..., None], a)
    edge = np.minimum(np.minimum(xx, width - 1 - xx), np.minimum(yy, height - 1 - yy))
    a[(edge > rim - 3) & (edge <= rim) & ~inside] *= 0.7
    a[edge < 2] *= 0.85
    for sx in (rim / 2, width - rim / 2):
        for sy in (rim / 2, height - rim / 2):
            a[np.hypot(xx - sx, yy - sy) < 2.5] = (150, 150, 150)
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


# --- the displays -------------------------------------------------------------------

#: The world, roughly, as (longitude, latitude) outlines: enough for a lamp
#: matrix of 1970s display panels, no more.
LAND = [
    [(-168, 65), (-160, 71), (-140, 70), (-120, 72), (-95, 73), (-80, 73), (-65, 62), (-55, 52), (-66, 45),
     (-70, 42), (-76, 35), (-81, 31), (-80, 25), (-83, 29), (-90, 30), (-97, 27), (-97, 21), (-92, 18),
     (-88, 21), (-87, 16), (-83, 10), (-79, 9), (-80, 7), (-86, 12), (-92, 15), (-105, 20), (-110, 24),
     (-112, 31), (-117, 32), (-124, 40), (-124, 48), (-130, 55), (-140, 60), (-150, 60), (-158, 57), (-165, 60)],
    [(-120, 74), (-80, 74), (-70, 80), (-90, 82), (-115, 78)],
    [(-73, 78), (-60, 82), (-30, 83), (-20, 75), (-22, 70), (-40, 65), (-43, 60), (-50, 62), (-55, 68), (-60, 76)],
    [(-80, 9), (-75, 11), (-62, 10), (-52, 5), (-35, -5), (-38, -13), (-40, -22), (-48, -26), (-53, -34),
     (-58, -38), (-65, -41), (-68, -50), (-70, -54), (-75, -50), (-74, -40), (-71, -30), (-70, -18), (-76, -14),
     (-81, -5), (-80, 0), (-78, 5)],
    [(-10, 36), (-9, 43), (-2, 43.5), (-4, 48), (-1, 49.5), (2, 51), (5, 53), (8, 54), (9, 57), (11, 58), (5, 59),
     (5, 62), (10, 64), (14, 67), (18, 70), (25, 71), (30, 70), (40, 67), (44, 68), (55, 70), (70, 73), (80, 73),
     (100, 77), (115, 74), (140, 73), (160, 70), (180, 69), (180, 65), (172, 62), (163, 58), (160, 53), (156, 51),
     (150, 59), (140, 54), (135, 44), (128, 40), (126, 35), (122, 31), (122, 26), (118, 24), (110, 20), (108, 16),
     (109, 12), (105, 9), (104, 1), (101, 3), (98, 8), (98, 16), (94, 17), (92, 22), (88, 22), (80, 15), (77, 8),
     (73, 17), (72, 22), (67, 25), (57, 25), (56, 27), (50, 30), (48, 29), (51, 24), (56, 26), (59, 22), (52, 16),
     (44, 12), (43, 17), (39, 21), (35, 28), (34, 31), (36, 36), (30, 36), (27, 37), (26, 40), (23, 40), (24, 37),
     (22, 37), (20, 40), (19, 42), (13, 45), (16, 41), (18, 40), (16, 38), (15, 40), (12, 42), (9, 44), (3, 43),
     (0, 39), (-2, 37), (-6, 36)],
    [(-5, 50), (1, 51), (2, 53), (-2, 56), (-2, 58), (-5, 58.5), (-6, 56), (-3, 54), (-5, 52)],
    [(-10, 52), (-6, 52), (-6, 55), (-8, 55)],
    [(-24, 64), (-14, 64), (-14, 66), (-22, 66.5)],
    [(-17, 21), (-13, 28), (-10, 30), (-6, 36), (10, 37), (11, 33), (20, 31), (30, 31), (32, 31), (35, 28),
     (39, 21), (43, 12), (51, 12), (48, 5), (40, -3), (40, -15), (35, -24), (32, -29), (27, -34), (20, -35),
     (18, -31), (15, -26), (12, -17), (14, -10), (9, -1), (9, 4), (5, 6), (-2, 5), (-8, 4), (-13, 8), (-17, 14)],
    [(44, -25), (47, -25), (50, -15), (49, -12), (44, -17)],
    [(114, -22), (114, -34), (118, -35), (124, -33), (131, -31), (137, -35), (140, -38), (147, -39), (150, -37),
     (153, -28), (153, -25), (146, -19), (142, -11), (141, -17), (136, -15), (137, -12), (130, -11), (126, -14),
     (122, -17)],
    [(172, -34), (175, -37), (178, -38), (175, -41), (172, -41)],
    [(172, -41), (174, -42), (171, -46), (167, -46), (168, -44)],
    [(130, 31), (132, 34), (135, 34), (140, 35), (141, 38), (142, 41), (140, 41), (139, 38), (136, 36), (132, 35)],
    [(140, 42), (145, 43), (145, 44.5), (142, 45.5)],
    [(95, 5), (98, 4), (106, -6), (104, -6), (100, -2)],
    [(109, 2), (114, 5), (119, 6), (118, 1), (116, -4), (110, -3)],
    [(105, -6), (115, -8), (114, -8.8), (106, -7)],
    [(131, -1), (141, -3), (150, -10), (143, -9), (138, -8), (132, -4)],
    [(120, 18), (122, 18), (126, 7), (122, 7)],
    [(-85, 22), (-74, 20), (-77, 20), (-84, 21.5)],
]
SEAS = [
    [(-95, 60), (-85, 55), (-80, 58), (-78, 62), (-88, 64), (-94, 62)],
    [(28, 41), (28, 46), (33, 46), (38, 47), (41, 42), (36, 41.5)],
    [(47, 37), (49, 46), (53, 47), (54, 41), (54, 37)],
    [(10, 54), (14, 56), (18, 60), (22, 65), (25, 65), (30, 60), (24, 58), (21, 57), (20, 54)],
]

#: Network nodes: (code, longitude, latitude).
NODES = [('LDN', -0.1, 51.5), ('NYC', -74, 40.7), ('CHI', -87.6, 41.9), ('SFO', -122.4, 37.8),
         ('MEX', -99, 19.4), ('RIO', -43, -22.9), ('BUE', -58.4, -34.6), ('PAR', 2.3, 48.9),
         ('FRA', 8.7, 50.1), ('ROM', 12.5, 41.9), ('STO', 18, 59.3), ('CAI', 31.2, 30),
         ('LAG', 3.4, 6.5), ('JNB', 28, -26.2), ('THR', 51.4, 35.7), ('BOM', 72.8, 19),
         ('SIN', 103.8, 1.3), ('HKG', 114.2, 22.3), ('TYO', 139.7, 35.7), ('SYD', 151.2, -33.9),
         ('ANC', -149.9, 61.2), ('HNL', -157.9, 21.3), ('REK', -21.9, 64.1), ('NBO', 36.8, -1.3)]
ROUTES = [('LDN', 'NYC'), ('NYC', 'CHI'), ('CHI', 'SFO'), ('SFO', 'HNL'), ('HNL', 'TYO'), ('LDN', 'PAR'),
          ('PAR', 'FRA'), ('FRA', 'ROM'), ('FRA', 'STO'), ('ROM', 'CAI'), ('CAI', 'THR'), ('THR', 'BOM'),
          ('BOM', 'SIN'), ('SIN', 'HKG'), ('HKG', 'TYO'), ('SIN', 'SYD'), ('NYC', 'RIO'), ('RIO', 'BUE'),
          ('NYC', 'MEX'), ('LDN', 'LAG'), ('LAG', 'JNB'), ('CAI', 'NBO'), ('NBO', 'JNB'), ('LDN', 'REK'),
          ('REK', 'NYC'), ('SFO', 'ANC'), ('ANC', 'TYO'), ('MEX', 'SFO'), ('JNB', 'BOM')]
#: Where a node's label goes, where the default (above right) is crowded.
LABEL_AT = {'LDN': (-70, -40), 'PAR': (-62, 6), 'FRA': (16, -6), 'NYC': (14, 4), 'CHI': (-30, -44),
            'ROM': (16, -4)}
#: The circles that are not network nodes.
TARGETS = [(-42.0, 27.0), (166.6, 19.3), (-149.4, -17.5)]


def _glow(im, radius=6, amount=1.0):
    """*im* with a soft bloom of itself added, as a lit panel glows."""
    a = np.asarray(im, dtype=np.float64)
    b = np.asarray(im.filter(ImageFilter.GaussianBlur(radius)), dtype=np.float64)
    c = np.asarray(im.filter(ImageFilter.GaussianBlur(radius * 4)), dtype=np.float64)
    return Image.fromarray(np.clip(a + amount * (0.8 * b + 0.6 * c), 0, 255).astype(np.uint8))


def _panel_frame(d, w, h, title, sub='', colour=(206, 196, 160)):
    """A display's frame: a dark bezel, a title strip in Gothic capitals."""
    d.rectangle((0, 0, w - 1, h - 1), outline=(70, 70, 66), width=6)
    f = gothic(int(h * 0.045) if h > 600 else int(h * 0.07), demi=True)
    d.text((28, 14), title, fill=colour, font=f)
    if sub:
        fs = gothic(int(h * 0.03) if h > 600 else int(h * 0.045))
        box = d.textbbox((0, 0), sub, font=fs)
        d.text((w - 28 - (box[2] - box[0]), 20), sub, fill=(150, 146, 120), font=fs)


def world_map(width=2048, height=1024, seed=320, alert=False):
    """The routing display: a lamp-matrix world on dark glass, the network's
    lines in amber between glowing node rings, and three red circles over
    open ocean that are not nodes and carry no label."""
    W, H = width, height
    top, bottom = 96, 80
    mh = H - top - bottom
    lat0, lat1 = 80.0, -64.0

    def to_px(lon, lat):
        return ((lon + 180.0) / 360.0 * W, top + (lat0 - lat) / (lat0 - lat1) * mh)

    mask = Image.new('L', (W, H), 0)
    md = ImageDraw.Draw(mask)
    for poly in LAND:
        md.polygon([to_px(*p) for p in poly], fill=255)
    for poly in SEAS:
        md.polygon([to_px(*p) for p in poly], fill=0)
    m = np.asarray(mask) > 127
    im = Image.new('RGB', (W, H), (8, 12, 14))
    d = ImageDraw.Draw(im)
    # Graticule, faint.
    for lon in range(-180, 181, 30):
        x, _ = to_px(lon, 0)
        d.line((x, top, x, top + mh), fill=(20, 34, 34), width=2)
    for lat in range(-60, 81, 20):
        _, y = to_px(0, lat)
        d.line((0, y, W, y), fill=(20, 34, 34), width=2)
    # The lamp matrix: a lamp every `cell` pixels, lit over land.
    cell = 12
    rng = np.random.default_rng(seed)
    for gy in range(top + cell // 2, top + mh, cell):
        for gx in range(cell // 2, W, cell):
            if m[gy, gx]:
                k = rng.uniform(0.75, 1.0)
                c = (int(70 * k), int(170 * k), int(150 * k))
                d.ellipse((gx - 4, gy - 4, gx + 4, gy + 4), fill=c)
            else:
                d.ellipse((gx - 2, gy - 2, gx + 2, gy + 2), fill=(16, 26, 28))
    nodes = {code: to_px(lon, lat) for code, lon, lat in NODES}
    # Routes: amber arcs bowed towards the pole.
    for a, b in ROUTES:
        (x0, y0), (x1, y1) = nodes[a], nodes[b]
        if abs(x1 - x0) > W / 2:
            continue
        mx, my = (x0 + x1) / 2, (y0 + y1) / 2
        bow = -0.12 * math.hypot(x1 - x0, y1 - y0)
        pts = []
        for t in np.linspace(0, 1, 40):
            px = (1 - t) ** 2 * x0 + 2 * (1 - t) * t * mx + t * t * x1
            py = (1 - t) ** 2 * y0 + 2 * (1 - t) * t * (my + bow) + t * t * y1
            pts.append((px, py))
        d.line(pts, fill=(255, 70, 40) if alert else (236, 150, 40), width=6 if alert else 4, joint='curve')
    f = gothic(26, demi=True)
    for code, (x, y) in nodes.items():
        d.ellipse((x - 15, y - 15, x + 15, y + 15), outline=(255, 214, 120), width=4)
        d.ellipse((x - 6, y - 6, x + 6, y + 6), fill=(255, 236, 180))
        dx, dy = LABEL_AT.get(code, (18, -34))
        d.text((x + dx, y + dy), code, fill=(240, 214, 150), font=f)
    for lon, lat in TARGETS:
        x, y = to_px(lon, lat)
        if alert:
            d.ellipse((x - 30, y - 30, x + 30, y + 30), fill=(255, 60, 40))
            for r in (110, 150, 190):
                d.ellipse((x - r, y - r, x + r, y + r), outline=(200, 40, 30), width=3)
        for r, wdt in ((60, 4), (40, 3), (18, 3)):
            d.ellipse((x - r, y - r, x + r, y + r), outline=(230, 52, 36), width=wdt)
        d.line((x - 78, y, x - 24, y), fill=(230, 52, 36), width=3)
        d.line((x + 24, y, x + 78, y), fill=(230, 52, 36), width=3)
        d.line((x, y - 78, x, y - 24), fill=(230, 52, 36), width=3)
        d.line((x, y + 24, x, y + 78), fill=(230, 52, 36), width=3)
    if alert:
        _panel_frame(d, W, H, 'ALL STATIONS  -  FINAL INSTRUCTION', 'DISPLAY 1    TRANSMITTING    DO NOT LEAVE YOUR POST',
                     colour=(255, 90, 60))
    else:
        _panel_frame(d, W, H, 'MESSAGE ROUTING  -  WORLD NETWORK', 'DISPLAY 1    ROUTES LIVE  29    NODES  24')
    fs = gothic(28)
    legend = [((255, 214, 120), 'NODE'), ((236, 150, 40), 'TRUNK ROUTE'), ((70, 170, 150), 'LAND'),
              ((230, 52, 36), 'SEE SUPERVISOR')]
    x = 40
    for colour, text in legend:
        d.rectangle((x, H - 56, x + 30, H - 30), fill=colour)
        d.text((x + 44, H - 62), text, fill=(190, 184, 150), font=fs)
        x += 100 + d.textlength(text, font=fs)
    return _glow(im, 5, 0.9)


def traffic_board(width=1024, height=512, seed=321):
    """Traffic charts: messages an hour by region as amber bars, and the
    day's total against the forecast as a green line."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (10, 12, 12))
    d = ImageDraw.Draw(im)
    _panel_frame(d, width, height, 'MESSAGE TRAFFIC', 'MSGS / HR  x 1000')
    f = gothic(22)
    regions = ['N.AM', 'S.AM', 'EUR', 'AFR', 'M.E.', 'ASIA', 'PAC', 'POLAR']
    x0, y0, x1, y1 = 60, 90, 500, 440
    for k in range(6):
        y = y1 - k * (y1 - y0) / 5
        d.line((x0, y, x1, y), fill=(36, 44, 40), width=2)
        d.text((x0 - 40, y - 12), '%d' % (k * 4), fill=(150, 150, 120), font=f)
    bw = (x1 - x0) / len(regions)
    for k, name in enumerate(regions):
        v = rng.uniform(0.25, 0.95) if name != 'POLAR' else 0.08
        bx = x0 + k * bw + 8
        for s in range(int(v * 20)):
            yy = y1 - (s + 1) * (y1 - y0) / 20
            d.rectangle((bx, yy + 3, bx + bw - 16, yy + (y1 - y0) / 20 - 2), fill=(236, 150, 40))
        d.text((bx + 2, y1 + 10), name, fill=(170, 166, 130), font=gothic(18))
    # The day's line chart.
    gx0, gy0, gx1, gy1 = 560, 90, 990, 440
    for k in range(7):
        x = gx0 + k * (gx1 - gx0) / 6
        d.line((x, gy0, x, gy1), fill=(36, 44, 40), width=2)
        d.text((x - 16, gy1 + 10), '%02d' % (k * 4), fill=(150, 150, 120), font=f)
    for k in range(6):
        y = gy1 - k * (gy1 - gy0) / 5
        d.line((gx0, y, gx1, y), fill=(36, 44, 40), width=2)
    pts, fc = [], []
    for k in range(25):
        t = k / 24.0
        base = 0.3 + 0.45 * math.sin(math.pi * max(0.0, t - 0.2) / 0.8) ** 2
        fc.append((gx0 + t * (gx1 - gx0), gy1 - base * (gy1 - gy0)))
        if t <= 0.62:
            pts.append((gx0 + t * (gx1 - gx0), gy1 - (base + rng.uniform(-0.05, 0.08)) * (gy1 - gy0)))
    for a, b in zip(fc[::2], fc[1::2]):
        d.line((a, b), fill=(120, 120, 100), width=3)
    d.line(pts, fill=(90, 230, 120), width=5, joint='curve')
    x, y = pts[-1]
    d.ellipse((x - 9, y - 9, x + 9, y + 9), outline=(140, 255, 170), width=3)
    d.text((gx0 + 10, gy0 + 6), 'TODAY', fill=(90, 230, 120), font=f)
    d.text((gx0 + 110, gy0 + 6), 'FORECAST', fill=(140, 140, 120), font=f)
    return _glow(im, 4, 0.8)


CLOCKS = [('HONOLULU', -10), ('SAN FRANCISCO', -8), ('NEW YORK', -5), ('LONDON', 0), ('MOSCOW', 3),
          ('BOMBAY', 5.5), ('HONG KONG', 8), ('TOKYO', 9)]


def world_clocks(width=2048, height=320, utc=(14, 37)):
    """The bank of world-time clocks: eight white dials back-lit behind a
    dark fascia, each with its city under it, all at the same instant."""
    im = Image.new('RGB', (width, height), (14, 14, 14))
    d = ImageDraw.Draw(im)
    n = len(CLOCKS)
    cw = width / n
    f = gothic(26, demi=True)
    r = min(cw, height) * 0.36
    for k, (city, off) in enumerate(CLOCKS):
        cx, cy = cw * (k + 0.5), height * 0.44
        d.ellipse((cx - r - 8, cy - r - 8, cx + r + 8, cy + r + 8), fill=(50, 50, 48))
        d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(238, 236, 224))
        for t in range(60):
            a = math.radians(t * 6)
            r0 = r * (0.80 if t % 5 == 0 else 0.88)
            d.line((cx + r0 * math.sin(a), cy - r0 * math.cos(a), cx + r * 0.95 * math.sin(a),
                    cy - r * 0.95 * math.cos(a)), fill=(30, 30, 30), width=4 if t % 5 == 0 else 2)
        minutes = (utc[0] * 60 + utc[1] + off * 60) % 720
        ha = math.radians(minutes / 2.0)
        ma = math.radians((minutes % 60) * 6.0)
        d.line((cx, cy, cx + r * 0.5 * math.sin(ha), cy - r * 0.5 * math.cos(ha)), fill=(20, 20, 20), width=9)
        d.line((cx, cy, cx + r * 0.78 * math.sin(ma), cy - r * 0.78 * math.cos(ma)), fill=(20, 20, 20), width=6)
        sa = math.radians(k * 41 % 360)
        d.line((cx, cy, cx + r * 0.85 * math.sin(sa), cy - r * 0.85 * math.cos(sa)), fill=(200, 40, 30), width=2)
        d.ellipse((cx - 7, cy - 7, cx + 7, cy + 7), fill=(20, 20, 20))
        box = d.textbbox((0, 0), city, font=f)
        d.text((cx - (box[2] - box[0]) / 2, height * 0.86 - 14), city, fill=(226, 214, 170), font=f)
    return _glow(im, 4, 0.5)


def _seven_seg(d, x, y, h, text, colour, dim=(22, 11, 7)):
    """Seven-segment digits (and colons) from *x*, *h* tall."""
    segs = {'0': 'abcdef', '1': 'bc', '2': 'abged', '3': 'abgcd', '4': 'fgbc', '5': 'afgcd', '6': 'afgedc',
            '7': 'abc', '8': 'abcdefg', '9': 'abcdfg', '-': 'g', ' ': ''}
    w = h * 0.55
    t = h * 0.11
    for ch in text:
        if ch == ':':
            for yy in (y + h * 0.3, y + h * 0.7):
                d.rectangle((x + t * 0.5, yy - t / 2, x + t * 1.5, yy + t / 2), fill=colour)
            x += t * 3
            continue
        on = segs.get(ch, '')
        geo = {'a': (x + t, y, x + w - t, y + t), 'g': (x + t, y + h / 2 - t / 2, x + w - t, y + h / 2 + t / 2),
               'd': (x + t, y + h - t, x + w - t, y + h), 'f': (x, y + t, x + t, y + h / 2 - t / 2),
               'b': (x + w - t, y + t, x + w, y + h / 2 - t / 2), 'e': (x, y + h / 2 + t / 2, x + t, y + h - t),
               'c': (x + w - t, y + h / 2 + t / 2, x + w, y + h - t)}
        for s, r in geo.items():
            d.rectangle(r, fill=colour if s in on else dim)
        x += w + t * 2.2
    return x


def status_board(width=1024, height=512, seed=322, alert=False):
    """The master status board: the schedule clock counting down in big
    red-orange digits, and under it the programme's stages, each with its
    lamp -- most steady green, one amber, the last ones dark."""
    im = Image.new('RGB', (width, height), (10, 10, 10))
    d = ImageDraw.Draw(im)
    _panel_frame(d, width, height, 'MASTER SCHEDULE', 'SEQUENCE 7    HOLD : NONE' if not alert else
                 'SEQUENCE 7    HOLD : RELEASED', colour=(255, 90, 60) if alert else (206, 196, 160))
    f = gothic(24)
    d.text((60, 92), 'TIME TO COMPLETION', fill=(170, 160, 130), font=f)
    _seven_seg(d, 60, 130, 120, '00:00:59' if alert else '41:17:22', (255, 84, 30))
    d.text((60 + 640, 150), 'HRS  MIN  SEC', fill=(150, 140, 110), font=gothic(22))
    stages = [('NETWORK TEST', 'g'), ('RELAY STATIONS', 'g'), ('OFFSHORE LINKS', 'g'), ('POWER TRANSFER', 'g'),
              ('ORBITAL RELAY', 'g' if alert else 'a'), ('FINAL INSTRUCTION', 'r' if alert else '-'),
              ('PHASE 2', '-'), ('PHASE 3', '-')]
    fs = gothic(22, demi=True)
    for k, (name, st) in enumerate(stages):
        col, row = k // 4, k % 4
        x, y = 60 + col * 470, 290 + row * 50
        lamp = {'g': (90, 230, 110), 'a': (255, 176, 40), 'r': (255, 50, 30), '-': (40, 36, 30)}[st]
        d.ellipse((x, y, x + 26, y + 26), fill=lamp)
        d.text((x + 44, y - 2), name, fill=(206, 196, 160) if st != '-' else (110, 104, 90), font=fs)
        d.text((x + 330, y - 2), {'g': 'COMPLETE', 'a': 'IN HAND', 'r': 'EXECUTING', '-': ''}[st], fill=lamp, font=f)
    return _glow(im, 4, 0.8)


def circuit_board(width=1024, height=512, seed=323):
    """A lamp board of the trunk circuits: 6 rows of 12 labelled lamps,
    green in service, amber busy, the odd red out of service."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (12, 12, 12))
    d = ImageDraw.Draw(im)
    _panel_frame(d, width, height, 'TRUNK CIRCUITS', 'IN SERVICE  66 / 72')
    f = gothic(16)
    for r in range(6):
        for c in range(12):
            x, y = 50 + c * 80, 100 + r * 66
            p = rng.random()
            col = (90, 230, 110) if p < 0.62 else (255, 176, 40) if p < 0.9 else (236, 50, 36)
            d.rectangle((x, y, x + 54, y + 30), fill=col)
            d.rectangle((x, y, x + 54, y + 30), outline=(30, 30, 30), width=2)
            d.text((x + 6, y + 34), 'CCT %02d' % (r * 12 + c + 1), fill=(150, 146, 120), font=f)
    return _glow(im, 3, 0.7)


# --- signs ----------------------------------------------------------------------------

def _sign(lines, width=512, height=128, ground=(236, 230, 210), ink=(34, 30, 28), band=None, seed=330):
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), ground)
    d = ImageDraw.Draw(im)
    if band:
        d.rectangle((0, 0, width, height * 0.22), fill=band)
    total = len(lines)
    for k, (text, size, demi) in enumerate(lines):
        f = gothic(size, demi)
        box = d.textbbox((0, 0), text, font=f)
        y = height * (0.22 if band else 0.0) + (height * (0.78 if band else 1.0)) * (k + 0.5) / total
        d.text(((width - (box[2] - box[0])) / 2 - box[0], y - (box[3] - box[1]) / 2 - box[1]), text, fill=ink, font=f)
    d.rectangle((2, 2, width - 3, height - 3), outline=tuple(int(c * 0.6) for c in ground), width=3)
    return paper._paper_grain(im, rng, 3.0)


def sign_message_hall():
    return _sign([('MESSAGE HALL', 54, True), ('SECTIONS  A  -  L', 30, False)], band=(178, 82, 30))


def sign_restricted():
    return _sign([('RESTRICTED AREA', 50, True), ('PASS HOLDERS ONLY BEYOND THIS POINT', 24, False)],
                 band=(40, 104, 104))


def sign_operations():
    return _sign([('OPERATIONS', 56, True), ('GALLERY LEVEL  -  SUPERVISOR', 26, False)], band=(178, 82, 30))


def sign_no_admittance():
    return _sign([('NO ADMITTANCE', 54, True), ('DOOR 7 IS TO REMAIN SEALED', 26, False)],
                 ground=(222, 172, 24), ink=(20, 18, 16))


def sign_present_pass():
    return _sign([('PLEASE PRESENT', 40, True), ('YOUR PASS', 52, True)], height=160, band=(40, 104, 104))


def sign_section(letter):
    def make():
        return _sign([(letter, 96, True)], width=128, height=128, ground=(30, 30, 28), ink=(232, 224, 200))
    return make


#: name -> maker, for make_70s_textures.py.
SURFACES = {
    'quarry_tile.png': quarry_tile, 'vinyl_mottled.png': vinyl_mottled, 'paint_white.png': paint_white,
    'plaster_pale.png': plaster_pale, 'dado_orange.png': dado_orange, 'dado_teal.png': dado_teal,
    'kick_dark.png': kick_dark, 'steel_dark.png': steel_dark, 'steel_orange.png': steel_orange,
    'steel_teal.png': steel_teal, 'cream_enamel.png': cream_enamel, 'hazard_stripe.png': hazard_stripe,
    'duct_galv.png': duct_galv, 'concrete_board.png': concrete_board, 'rock_hewn.png': rock_hewn,
    'vent_louvre.png': vent_louvre, 'terrazzo_dark.png': terrazzo_dark,
}
DISPLAYS = {
    'display_world_map.png': world_map, 'display_traffic.png': traffic_board,
    'display_clocks.png': world_clocks, 'display_status.png': status_board,
    'display_circuits.png': circuit_board,
    'display_world_map_alert.png': lambda: world_map(alert=True),
    'display_status_alert.png': lambda: status_board(alert=True),
}
SIGNS = {
    'sign_message_hall.png': sign_message_hall, 'sign_restricted.png': sign_restricted,
    'sign_operations.png': sign_operations, 'sign_no_admittance.png': sign_no_admittance,
    'sign_present_pass.png': sign_present_pass,
}
SIGNS.update({'sign_section_%s.png' % c: sign_section(c) for c in 'ABCDEFGHIJKL'})
#: HD material parameters, as make_70s_textures.MATERIAL's.
MATERIAL = {
    'quarry_tile': (0.55, 0.15, 1.2, 0.7, 1.0, 0.0),
    'vinyl_mottled': (0.35, 0.12, 0.3, 0.6, 0.2, 0.0),
    'paint_white': (0.5, 0.08, 0.3, 0.6, 0.2, 0.0),
    'plaster_pale': (0.8, 0.08, 0.4, 0.8, 0.4, 0.0),
    'dado_orange': (0.32, 0.08, 0.2, 0.6, 0.0, 0.0),
    'dado_teal': (0.32, 0.08, 0.2, 0.6, 0.0, 0.0),
    'kick_dark': (0.35, 0.08, 0.2, 0.6, 0.0, 0.0),
    'steel_dark': (0.4, 0.1, 0.2, 0.6, 0.0, 0.3),
    'steel_orange': (0.36, 0.1, 0.2, 0.6, 0.0, 0.2),
    'steel_teal': (0.36, 0.1, 0.2, 0.6, 0.0, 0.2),
    'cream_enamel': (0.3, 0.06, 0.2, 0.6, 0.0, 0.0),
    'hazard_stripe': (0.45, 0.1, 0.2, 0.6, 0.0, 0.0),
    'duct_galv': (0.35, 0.12, 0.3, 0.6, 0.0, 0.8),
    'concrete_board': (0.9, 0.06, 1.2, 0.8, 1.0, 0.0),
    'rock_hewn': (0.85, 0.1, 2.5, 0.6, 3.0, 0.0),
    'vent_louvre': (0.4, 0.05, 1.2, 0.6, 0.8, 0.0),
    'terrazzo_dark': (0.12, 0.08, 0.2, 0.5, 0.0, 0.0),
}
for _name in list(DISPLAYS) + list(SIGNS):
    MATERIAL[_name[:-4]] = (0.35 if _name.startswith('display') else 0.7, 0.0, 0.0, 0.0, 0.0, 0.0)
#: The displays glow (HD_High).
EXTRA = {name[:-4]: {'emission_threshold': -1.0, 'emission': 2.4} for name in DISPLAYS}
#: The clock faces are white: lit as brightly as the rest they burn out.
EXTRA['display_clocks']['emission'] = 0.8


# --- what is pinned and hung on the walls ---------------------------------------------------

def wall_planner(width=1024, height=512, seed=340):
    """A 1979 year planner: twelve months down, the days across, weekends
    shaded, coloured stickers and marker runs for leave and shifts."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 242, 232))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, 54), fill=(178, 82, 30))
    d.text((20, 8), '1979  YEAR PLANNER', fill=(250, 240, 220), font=gothic(38, True))
    months = 'JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC'.split()
    x0, y0 = 70, 66
    cw, rh = (width - x0 - 10) / 37.0, (height - y0 - 10) / 12.0
    f = gothic(15, True)
    first = [1, 4, 4, 0, 2, 5, 0, 3, 6, 1, 4, 6]
    days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    for m in range(12):
        y = y0 + m * rh
        d.text((10, y + rh * 0.25), months[m], fill=(60, 50, 40), font=f)
        for k in range(37):
            x = x0 + k * cw
            dd = k - first[m]
            fill = (214, 206, 186) if k % 7 in (5, 6) else (248, 246, 238)
            if not 0 <= dd < days[m]:
                fill = (200, 196, 186)
            d.rectangle((x, y, x + cw, y + rh), fill=fill, outline=(170, 160, 150))
        for _ in range(rng.integers(2, 5)):
            a = rng.integers(0, 30)
            b = a + rng.integers(2, 9)
            c = [(220, 60, 40), (40, 110, 180), (60, 150, 70), (230, 170, 30)][rng.integers(0, 4)]
            yy = y + rh * rng.uniform(0.3, 0.7)
            d.line((x0 + a * cw, yy, x0 + b * cw, yy), fill=c, width=5)
        for _ in range(rng.integers(1, 4)):
            k = rng.integers(0, 37)
            c = [(220, 60, 40), (40, 110, 180), (240, 200, 40)][rng.integers(0, 3)]
            cx, cy = x0 + (k + 0.5) * cw, y + rh / 2
            d.ellipse((cx - 6, cy - 6, cx + 6, cy + 6), fill=c)
    return paper._paper_grain(im, rng, 2.0)


def duty_rota(width=512, height=384, seed=341):
    """A typed duty rota for the section, columns of initials by shift,
    hand-amended in biro."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (240, 238, 226))
    d = ImageDraw.Draw(im)
    d.text((24, 14), 'DUTY ROTA  -  MESSAGE HALL', fill=(40, 38, 40), font=gothic(26, True))
    f = paper.typewriter(16)
    for c, name in enumerate(['WEEK', 'EARLY', 'LATE', 'NIGHT', 'RELIEF']):
        d.text((24 + c * 96, 60), name, fill=(50, 48, 50), font=f)
    d.line((20, 82, width - 20, 82), fill=(60, 60, 60), width=2)
    letters = list('ABCDEFGHJKLMNPRSTW')
    for r in range(12):
        y = 92 + r * 23
        d.text((24, y), '%02d' % (r + 1), fill=(56, 54, 58), font=f)
        for c in range(1, 5):
            ini = rng.choice(letters) + '.' + rng.choice(letters) + '.'
            d.text((24 + c * 96, y), ini, fill=(56, 54, 58), font=f)
            if rng.random() < 0.08:
                d.line((20 + c * 96, y + 9, 84 + c * 96, y + 9), fill=paper.BIRO_BLUE, width=2)
                paper.scribble_word(d, 30 + c * 96, y + 4, 40, 10, rng, paper.BIRO_BLUE, 1)
    return paper._paper_grain(im, rng, 3.0)


def org_chart(width=512, height=384, seed=342):
    """The section's organisation chart: boxes and lines, typed names
    pasted in, the top box blacked out."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 242, 234))
    d = ImageDraw.Draw(im)
    d.text((20, 12), 'OPERATIONS  -  ORGANISATION', fill=(40, 38, 40), font=gothic(24, True))
    f = paper.typewriter(13)
    levels = [[256], [128, 384], [64, 192, 320, 448]]
    ys = [70, 170, 280]
    for li, xs in enumerate(levels):
        for i, x in enumerate(xs):
            y = ys[li]
            d.rectangle((x - 54, y, x + 54, y + 50), outline=(50, 50, 50), width=2,
                        fill=(40, 40, 40) if li == 0 else (250, 248, 240))
            if li == 0:
                continue
            for k in range(2):
                txt = ''.join(rng.choice(list('ABCDEFGHIKLMNOPRSTUW'), rng.integers(4, 9)))
                d.text((x - 46, y + 8 + k * 18), txt, fill=(50, 50, 52), font=f)
            parent = levels[li - 1][i // 2]
            d.line((x, y, x, y - 20), fill=(50, 50, 50), width=2)
            d.line((parent, y - 20, x, y - 20), fill=(50, 50, 50), width=2)
            d.line((parent, y - 20, parent, ys[li - 1] + 50), fill=(50, 50, 50), width=2)
    return paper._paper_grain(im, rng, 3.0)


def _poster(title, sub, colours, seed, motif='eye'):
    rng = np.random.default_rng(seed)
    w, h = 384, 512
    im = Image.new('RGB', (w, h), colours[0])
    d = ImageDraw.Draw(im)
    cx, cy = w / 2, h * 0.36
    if motif == 'eye':
        for k, c in enumerate(colours[1:4]):
            r = 150 - k * 40
            d.ellipse((cx - r, cy - r * 0.55, cx + r, cy + r * 0.55), fill=c)
        d.ellipse((cx - 34, cy - 34, cx + 34, cy + 34), fill=(24, 20, 18))
    elif motif == 'key':
        for k in range(6):
            d.rectangle((40 + k * 50, 60, 70 + k * 50, 60 + 50 + k * 24), fill=colours[1 + k % 3])
        d.ellipse((cx - 50, cy - 10, cx + 50, cy + 90), outline=(24, 20, 18), width=16)
        d.rectangle((cx - 8, cy + 80, cx + 8, cy + 150), fill=(24, 20, 18))
    else:
        for k in range(8):
            d.pieslice((cx - 150, cy - 150, cx + 150, cy + 150), k * 45, k * 45 + 30, fill=colours[1 + k % 3])
        d.ellipse((cx - 50, cy - 50, cx + 50, cy + 50), fill=colours[0])
    fb = gothic(32, True)
    for k, line in enumerate(title):
        box = d.textbbox((0, 0), line, font=fb)
        d.text(((w - box[2] + box[0]) / 2, h * 0.70 + k * 40), line, fill=(244, 236, 214), font=fb)
    fs = gothic(14)
    box = d.textbbox((0, 0), sub, font=fs)
    d.text(((w - box[2] + box[0]) / 2, h * 0.93), sub, fill=(230, 214, 180), font=fs)
    return paper._paper_grain(im, rng, 3.0)


def poster_security():
    return _poster(['SECURITY IS', "EVERYONE'S CONCERN"], 'REPORT ANYTHING UNUSUAL TO YOUR SUPERVISOR',
                   [(64, 46, 34), (214, 104, 38), (222, 168, 48), (238, 228, 204)], 343, 'eye')


def poster_clear_desk():
    return _poster(['A CLEAR DESK', 'IS A SAFE DESK'], 'LOCK ALL FILES AWAY AT THE END OF EACH SHIFT',
                   [(36, 70, 70), (222, 168, 48), (214, 104, 38), (170, 70, 36)], 344, 'key')


def poster_punctual():
    return _poster(['EVERY MESSAGE', 'ON TIME'], 'THE NETWORK DEPENDS ON YOU',
                   [(110, 40, 26), (222, 168, 48), (238, 228, 204), (214, 104, 38)], 345, 'sun')


def throughput_chart(width=512, height=384, seed=346):
    """A hand-kept chart on graph paper: weekly throughput in pencil, the
    target ruled across in red biro."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (238, 240, 228))
    d = ImageDraw.Draw(im)
    for x in range(0, width, 10):
        d.line((x, 0, x, height), fill=(176, 206, 196) if x % 50 else (130, 176, 166), width=1)
    for y in range(0, height, 10):
        d.line((0, y, width, y), fill=(176, 206, 196) if y % 50 else (130, 176, 166), width=1)
    d.text((20, 10), 'WEEKLY THROUGHPUT  -  SECTION C', fill=(40, 38, 40), font=gothic(22, True))
    d.line((40, 330, 490, 330), fill=(40, 40, 40), width=2)
    d.line((40, 330, 40, 60), fill=(40, 40, 40), width=2)
    d.line((40, 120, 490, 120), fill=paper.RED_PEN, width=2)
    pts = []
    v = 260.0
    for k in range(30):
        v = min(320, max(110, v - rng.uniform(-14, 22)))
        pts.append((40 + k * 15, v))
    d.line(pts, fill=(60, 60, 70), width=3)
    for p in pts:
        d.ellipse((p[0] - 3, p[1] - 3, p[0] + 3, p[1] + 3), fill=(60, 60, 70))
    return paper._paper_grain(im, rng, 2.0)


def fire_notice(width=256, height=352, seed=347):
    """The fire action notice by each fire point."""
    rng = np.random.default_rng(seed)
    im = Image.new('RGB', (width, height), (244, 242, 236))
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, width, 64), fill=(186, 34, 28))
    d.text((18, 12), 'FIRE ACTION', fill=(250, 244, 236), font=gothic(34, True))
    lines = ['ON DISCOVERING A FIRE', 'SOUND THE ALARM', 'CALL THE SWITCHBOARD  222', '',
             'ON HEARING THE ALARM', 'LEAVE BY THE NEAREST EXIT', 'DO NOT USE THE LIFTS',
             'DO NOT STOP FOR BELONGINGS', '', 'ASSEMBLY POINT', 'NORTH CAR PARK']
    for k, line in enumerate(lines):
        d.text((18, 80 + k * 23), line, fill=(40, 36, 34), font=gothic(15, k in (0, 4, 9)))
    return paper._paper_grain(im, rng, 2.5)


def cable_trunking(size=128, seed=348):
    """Cream steel cable trunking: the lid's rolled edges, a joint."""
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:size, 0:size].astype(np.float64)
    v = 1.0 + 0.02 * band_noise(rng, (size, size), 4, 30, 0.5)
    v = np.where((y < 8) | (y > size - 8), 0.86, v)
    v = np.where(np.abs(x - size / 2) < 1.5, 0.7, v)
    return _img(srgb((214, 206, 180)) * v[..., None])


WALL = {
    'wall_planner.png': wall_planner, 'duty_rota.png': duty_rota, 'org_chart.png': org_chart,
    'poster_security.png': poster_security, 'poster_clear_desk.png': poster_clear_desk,
    'poster_punctual.png': poster_punctual, 'throughput_chart.png': throughput_chart,
    'fire_notice.png': fire_notice,
}
SURFACES['cable_trunking.png'] = cable_trunking
MATERIAL['cable_trunking'] = (0.4, 0.06, 0.3, 0.6, 0.0, 0.0)
for _name in WALL:
    MATERIAL[_name[:-4]] = (0.8, 0.04, 0.1, 0.5, 0.0, 0.0)


# --- blackboards ----------------------------------------------------------------

def _chalk(size, seed, draw_fn):
    """A green-black slate written on in chalk: *draw_fn(d)* draws the
    writing in white on a mask; the strokes are broken by the slate's grain,
    old wiped writing ghosts under the new, the duster's swirls cloud it."""
    w, h = size
    rng = np.random.default_rng(seed)
    base = srgb((34, 44, 38)) * (1.0 + 0.05 * band_noise(rng, (h, w), 2, 20, 0.8))[..., None]
    # Ghosts of wiped writing and the duster's arcs.
    ghost = Image.new('L', (w, h), 0)
    g = ImageDraw.Draw(ghost)
    for _ in range(18):
        x, y = rng.uniform(0, w), rng.uniform(0, h)
        r = rng.uniform(40, 160)
        g.arc((x - r, y - r * 0.5, x + r, y + r * 0.5), rng.uniform(0, 360), rng.uniform(0, 360) + 120,
              fill=int(rng.uniform(20, 45)), width=int(rng.uniform(18, 40)))
    for _ in range(10):
        x, y = rng.uniform(0, w * 0.9), rng.uniform(0, h * 0.95)
        g.text((x, y), ''.join(rng.choice(list('ABCDEFGHKLMNRST0123456789')) for _ in range(6)),
               fill=40, font=gothic(int(rng.uniform(22, 40))))
    ghost = np.asarray(ghost.filter(ImageFilter.GaussianBlur(6)), dtype=np.float64) / 255.0
    mask = Image.new('L', (w, h), 0)
    draw_fn(ImageDraw.Draw(mask), rng)
    m = np.asarray(mask.filter(ImageFilter.GaussianBlur(0.7)), dtype=np.float64) / 255.0
    grain = np.clip(0.55 + 0.6 * band_noise(rng, (h, w), 60, 200, 0.5), 0, 1)
    chalk = m * grain
    white = srgb((226, 228, 214))
    out = base * (1 - 0.35 * ghost[..., None]) + white * 0.35 * ghost[..., None] * 0.5
    out = out * (1 - chalk[..., None]) + white * chalk[..., None] * 0.92
    return _img(out)


def _hand(d, rng, xy, text, size, fill=255):
    """Chalk lettering, each letter a little off the line, as written."""
    x, y = xy
    f = gothic(size)
    for ch in text:
        d.text((x, y + rng.uniform(-size * 0.06, size * 0.06)), ch, fill=fill, font=f)
        x += d.textlength(ch, font=f) + rng.uniform(-0.5, 1.5)
    return x


def _tally(d, rng, x, y, n, h=30):
    for k in range(n):
        g, i = divmod(k, 5)
        if i < 4:
            x0 = x + g * 64 + i * 11 + rng.uniform(-1.5, 1.5)
            d.line((x0, y + rng.uniform(-2, 2), x0 + rng.uniform(-3, 3), y + h), fill=255, width=4)
        else:
            x0 = x + g * 64
            d.line((x0 - 6, y + h * 0.7, x0 + 42, y + h * 0.2), fill=255, width=4)


def blackboard_ops(width=1024, height=512, seed=360):
    """The control hall's blackboard: the shift's relay plan, operators'
    tallies of traffic held, a sketch of a station's coverage, DO NOT ERASE."""
    def draw(d, rng):
        _hand(d, rng, (40, 26), 'SHIFT B   0600 - 1400', 44)
        d.line((40, 82, 520, 86), fill=255, width=4)
        rows = [('RELAY 1', 'OK'), ('RELAY 2', 'OK'), ('RELAY 3', 'DOWN 0412  ENG.'),
                ('RELAY 4', 'CHECK HOURLY'), ('ORBITAL', '?? SEE SUPERVISOR')]
        for k, (a, b) in enumerate(rows):
            y = 110 + k * 52
            _hand(d, rng, (48, y), a, 34)
            _hand(d, rng, (230, y), b, 34)
            if b == 'OK':
                d.line((470, y + 20, 484, y + 34), fill=255, width=5)
                d.line((484, y + 34, 512, y), fill=255, width=5)
        _hand(d, rng, (600, 26), 'TRAFFIC HELD', 40)
        for k, (who, n) in enumerate((('J.M.', 17), ('R.T.', 9), ('D.K.', 23), ('P.W.', 12))):
            y = 96 + k * 58
            _hand(d, rng, (600, y), who, 32)
            _tally(d, rng, 700, y + 4, n)
        # A sketch: a circle and its arrows.
        d.ellipse((640, 360, 760, 470), outline=255, width=4)
        d.line((700, 360, 700, 470), fill=255, width=3)
        d.line((640, 415, 760, 415), fill=255, width=3)
        for a in (0.3, 2.0, 4.1):
            x1, y1 = 700 + 150 * math.cos(a), 415 + 90 * math.sin(a)
            d.line((700 + 62 * math.cos(a), 415 + 55 * math.sin(a), x1, y1), fill=255, width=3)
        _hand(d, rng, (790, 400), 'D-DAY + 3 ?', 34)
        _hand(d, rng, (48, 420), 'DO NOT ERASE', 46)
        d.line((48, 476, 360, 472), fill=255, width=4)
    return _chalk((width, height), seed, draw)


def blackboard_section(width=1024, height=512, seed=361):
    """A section's blackboard in the message hall: the backlog by desk,
    tallies, a note about Saturday overtime, a doodle."""
    def draw(d, rng):
        _hand(d, rng, (40, 26), 'SECTION D  -  BACKLOG', 44)
        d.line((40, 82, 560, 80), fill=255, width=4)
        for k, (desk, n) in enumerate((('DESK 1', 14), ('DESK 2', 6), ('DESK 3', 21), ('DESK 4', 11),
                                       ('DESK 5', 3), ('DESK 6', 18))):
            y = 104 + k * 50
            _hand(d, rng, (48, y), desk, 32)
            _tally(d, rng, 200, y + 2, n, 28)
        _hand(d, rng, (640, 40), 'OVERTIME SAT.', 38)
        _hand(d, rng, (640, 92), 'SEE MR. K', 38)
        _hand(d, rng, (640, 170), 'PRIORITY:', 34)
        _hand(d, rng, (660, 220), 'ALL OUTBOUND', 32)
        _hand(d, rng, (660, 266), 'BEFORE 1600', 32)
        d.line((640, 312, 940, 308), fill=255, width=3)
        _hand(d, rng, (640, 400), 'THANK YOU', 36)
        d.ellipse((880, 400, 940, 460), outline=255, width=3)
        d.ellipse((896, 416, 904, 424), fill=255)
        d.ellipse((916, 416, 924, 424), fill=255)
        d.arc((894, 420, 926, 448), 20, 160, fill=255, width=3)
    return _chalk((width, height), seed, draw)
