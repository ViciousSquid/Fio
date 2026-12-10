"""An overhead projector's show: the transparencies, the picture they throw
on a screen, and the beam of light that throws it.

One geometry is shared by everything here and by the maps that use it
(tools/make_projector_test_map.py, the 1970s boardroom): the projector's
lens sits LENS_Y above the floor and THROW in front of the screen,
facing it square on; its head tilts TILT degrees up, so the picture lands
higher on the wall and, as on any real overhead projector, a little wider
at the top than the bottom (keystone). :func:`picture_quad` is that
trapezoid on the screen plane; the slides are warped into it
(:func:`screen_frames`), and the beam cookie (:func:`beam_cookie`) lets the
projector's light out only through it.

The transparencies are what a 1978 presenter would lay on the glass:
period lettering in URW Gothic (tools/fonts), an agenda, coloured film charts,
a felt-tip growth line. Dark ink and coloured film stop the lamp's light;
the clear acetate lets it all through, so the "paper" is the lamp itself.
"""

from __future__ import annotations

import math
import os

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONTS = os.path.join(HERE, 'fonts')

# --- the shared geometry (map units; a 100-unit player) ------------------------

#: The lens's height above the floor (projector on a 72 cm table).
LENS_Y = 84.0
#: From the lens to the screen, horizontally (about 3.5 m).
THROW = 195.0
#: The head's tilt upwards, degrees.
TILT = 11.0
#: Half the projected square's angular size, degrees (the lens's field).
HALF_FIELD = 13.5
#: The screen's surface stands this far in front of the wall behind it.
SCREEN_OFF = 3.0

#: The slide's pixel size, and the screen texture's (its picture plus the
#: unlit margin round the keystoned trapezoid).
SLIDE = 512
SCREEN_W, SCREEN_H = 512, 512


def _dir(tilt_deg, ax, ay):
    """A ray out of the head, tilted *tilt_deg* up, at the image-plane
    tangent offsets *ax*, *ay* (right, up). Forward is +Z, up is +Y."""
    t = math.radians(tilt_deg)
    fwd = np.array([0.0, math.sin(t), math.cos(t)])
    up = np.array([0.0, math.cos(t), -math.sin(t)])
    right = np.array([1.0, 0.0, 0.0])
    d = fwd + ax * right + ay * up
    return d / np.linalg.norm(d)


def picture_quad():
    """The projected square's corners on the screen plane, relative to the
    point on the floor below the lens: ``[(x, y), ...]`` for top-left,
    top-right, bottom-right, bottom-left, x to the right as the audience
    looks at the screen, y the height above the floor. The screen plane is
    THROW ahead."""
    k = math.tan(math.radians(HALF_FIELD))
    out = []
    for ax, ay in ((-k, k), (k, k), (k, -k), (-k, -k)):
        d = _dir(TILT, ax, ay)
        s = THROW / d[2]
        out.append((d[0] * s, LENS_Y + d[1] * s))
    return out


def screen_rect(margin=6.0):
    """The screen brush's face: the trapezoid's bounding box plus *margin*
    each side, ``(x0, x1, y0, y1)`` in the same frame as picture_quad."""
    q = picture_quad()
    xs, ys = [p[0] for p in q], [p[1] for p in q]
    return (min(xs) - margin, max(xs) + margin, min(ys) - margin, max(ys) + margin)


# --- fonts --------------------------------------------------------------------

#: URW Gothic, the decade's round geometric sans: every word on every slide.
_FONT_FILES = {
    'book': 'URWGothic-Book.otf',
    'book_oblique': 'URWGothic-BookOblique.otf',
    'demi': 'URWGothic-Demi.otf',
    'demi_oblique': 'URWGothic-DemiOblique.otf',
}


def font(kind, size):
    return ImageFont.truetype(os.path.join(FONTS, _FONT_FILES[kind]), size)


# --- the transparencies -------------------------------------------------------

LAMP = (255, 248, 232)          # the bare lamp through clear acetate
INK = (34, 26, 22)
FILM = {'orange': (232, 112, 40), 'mustard': (236, 184, 52), 'brown': (128, 72, 36),
        'avocado': (138, 156, 64), 'teal': (40, 112, 136), 'red': (196, 58, 40)}


def _wobble(points, rng, amount=1.6):
    """A felt-tip line: a hand never draws it straight."""
    out = []
    for x, y in points:
        out.append((x + rng.normal(0, amount), y + rng.normal(0, amount)))
    return out


def _film(d, box, colour):
    """A rectangle of coloured film, its edge cut a hair darker."""
    d.rectangle(box, fill=colour)
    d.rectangle(box, outline=tuple(int(c * 0.75) for c in colour), width=2)


def transparencies():
    """The deck, each SLIDE x SLIDE RGB as the lamp shows it. No real
    company, product or person."""
    rng = np.random.default_rng(1978)
    S = SLIDE
    out = []

    def blank():
        im = Image.new('RGB', (S, S), LAMP)
        return im, ImageDraw.Draw(im)

    # 1. Title: Letraset headline over the decade's three stripes.
    im, d = blank()
    for k, c in enumerate(('orange', 'mustard', 'brown')):
        y = 300 + k * 30
        d.rectangle([0, y, S, y + 22], fill=FILM[c])
    d.text((40, 70), 'Annual', font=font('demi_oblique', 92), fill=FILM['brown'])
    d.text((44, 178), 'REVIEW', font=font('demi', 78), fill=INK)
    d.text((300, 420), '1978', font=font('demi', 52), fill=INK)
    out.append(im)

    # 2. Agenda.
    im, d = blank()
    d.text((40, 36), 'AGENDA', font=font('demi', 64), fill=INK)
    d.line(_wobble([(40, 116), (300, 114)], rng, 0.8), fill=FILM['red'], width=5)
    items = ('1.  Minutes of last meeting', '2.  Results for the year',
             '3.  Market position', '4.  New office systems', '5.  Outlook 1979-80',
             '6.  Any other business')
    for k, line in enumerate(items):
        d.text((46, 150 + k * 52), line, font=font('book', 30), fill=INK)
    out.append(im)

    # 3. Turnover: bars of coloured film.
    im, d = blank()
    d.text((36, 26), 'Turnover', font=font('demi', 64), fill=INK)
    d.text((40, 108), 'MILLIONS  1974-1978', font=font('demi', 24), fill=FILM['brown'])
    values = (38, 47, 55, 71, 88)
    base = 450
    for k, v in enumerate(values):
        x0 = 56 + k * 88
        _film(d, [x0, base - v * 3.2, x0 + 62, base],
              FILM['orange'] if k == 4 else FILM['mustard'])
        d.text((x0 + 4, base + 12), str(1974 + k), font=font('book', 22), fill=INK)
        d.text((x0 + 14, base - v * 3.2 - 30), str(v), font=font('demi', 22), fill=INK)
    d.line([40, base, S - 30, base], fill=INK, width=4)
    out.append(im)

    # 4. Market share: a pie of film.
    im, d = blank()
    d.text((36, 26), 'Market Share', font=font('demi', 58), fill=INK)
    start = -90
    shares = ((41, 'orange', 'US'), (23, 'mustard', 'B'), (19, 'avocado', 'C'), (17, 'teal', 'D'))
    box = [96, 130, 416, 450]
    for share, c, label in shares:
        end = start + share * 3.6
        d.pieslice(box, start, end, fill=FILM[c], outline=INK, width=3)
        mid = math.radians((start + end) / 2)
        lx, ly = 256 + math.cos(mid) * 105, 290 + math.sin(mid) * 105
        text = '%d%%' % share
        f = font('demi', 30)
        w = d.textlength(text, font=f)
        d.text((lx - w / 2, ly - 16), text, font=f, fill=INK)
        start = end
    out.append(im)

    # 5. Growth: a felt-tip line on squared acetate.
    im, d = blank()
    for g in range(40, S, 32):
        d.line([g, 120, g, 470], fill=(206, 214, 222), width=1)
    for g in range(120, 471, 32):
        d.line([20, g, S - 20, g], fill=(206, 214, 222), width=1)
    d.text((36, 22), 'Growth!', font=font('demi_oblique', 70), fill=FILM['red'])
    pts = [(50 + k * 52, 440 - (k ** 1.7) * 7.5 - (k % 3) * 9) for k in range(9)]
    pts = _wobble(pts, rng, 2.4)
    d.line(pts, fill=(28, 70, 150), width=8, joint='curve')
    tip = pts[-1]
    d.polygon([(tip[0] + 20, tip[1] - 22), (tip[0] - 14, tip[1] - 6), (tip[0] + 4, tip[1] + 14)],
              fill=(28, 70, 150))
    out.append(im)

    # 6. The new office: a terminal on every desk.
    im, d = blank()
    d.text((36, 30), 'THE OFFICE', font=font('demi', 40), fill=INK)
    d.text((36, 84), 'OF TOMORROW', font=font('demi', 40), fill=FILM['orange'])
    # A terminal, drawn in brown film: screen, keyboard.
    _film(d, [150, 190, 362, 360], FILM['mustard'])
    d.rectangle([174, 210, 338, 330], fill=(24, 40, 30))
    for k, line in enumerate(('READY.', '> RUN PAYROLL', '> _')):
        d.text((184, 220 + k * 34), line, font=font('book', 25), fill=(120, 220, 120))
    d.polygon([(120, 380), (392, 380), (420, 440), (92, 440)], fill=FILM['brown'])
    for row in range(3):
        for col in range(12):
            x = 110 + col * 25 + row * 6
            y = 388 + row * 16
            d.rectangle([x, y, x + 18, y + 11], fill=LAMP)
    out.append(im)

    # 7. Questions.
    im, d = blank()
    for k, c in enumerate(('orange', 'mustard', 'brown')):
        r = 300 - k * 40
        d.ellipse([256 - r, 600 - r, 256 + r, 600 + r], outline=FILM[c], width=26)
    d.text((70, 120), 'Questions?', font=font('demi_oblique', 80), fill=INK)
    out.append(im)
    return out


# --- what the screen shows ------------------------------------------------------

def _stage(slide):
    """The slide as the projector throws it: the stage's square aperture
    with its four dark corner clips, a warm, hot-centred lamp falling off
    to the edges, the lens's soft focus, and the overhead projector's
    give-away: a faint blue-and-amber fringe at the edge of the field."""
    a = np.asarray(slide.filter(ImageFilter.GaussianBlur(0.7)), dtype=np.float64) / 255.0
    h, w = a.shape[:2]
    y, x = np.mgrid[0:h, 0:w]
    u, v = (x - w / 2) / (w / 2), (y - h / 2) / (h / 2)
    r = np.hypot(u, v)
    a = a * (1.0 - 0.22 * r ** 2)[..., None]
    edge = np.maximum(np.abs(u), np.abs(v))
    fringe = np.clip((edge - 0.94) / 0.06, 0, 1)
    a = a * (1 - fringe[..., None] * np.array([0.35, 0.12, 0.0]))     # amber rim
    a[..., 2] = np.where(edge > 0.985, a[..., 2] * 0.6 + 0.25, a[..., 2])  # blue edge
    clip = 26
    for cx, cy in ((0, 0), (w, 0), (0, h), (w, h)):
        tri = (np.abs(x - cx) + np.abs(y - cy)) < clip
        a[tri] = 0.03
    return np.clip(a, 0, 1)


def _warp_to_screen(img):
    """The stage image (SLIDE square) warped into the keystoned trapezoid
    on the screen texture (SCREEN_W x SCREEN_H covering screen_rect); black
    outside it."""
    x0, x1, y0, y1 = screen_rect()
    quad = picture_quad()

    def px(p):
        return ((p[0] - x0) / (x1 - x0) * SCREEN_W, (y1 - p[1]) / (y1 - y0) * SCREEN_H)

    dst = [px(p) for p in quad]                  # TL, TR, BR, BL on the texture
    src = [(0, 0), (SLIDE, 0), (SLIDE, SLIDE), (0, SLIDE)]
    # PIL's PERSPECTIVE maps output pixels to input: solve for the 8 terms.
    A, B = [], []
    for (X, Y), (u, v) in zip(dst, src):
        A.append([X, Y, 1, 0, 0, 0, -u * X, -u * Y]); B.append(u)
        A.append([0, 0, 0, X, Y, 1, -v * X, -v * Y]); B.append(v)
    coeffs = np.linalg.solve(np.array(A), np.array(B))
    im = Image.fromarray((img * 255 + 0.5).astype(np.uint8))
    # Supersampled for clean edges.
    big = im.transform((SCREEN_W * 2, SCREEN_H * 2), Image.PERSPECTIVE,
                       tuple(coeffs / np.array([2, 2, 1, 2, 2, 1, 2, 2])),
                       Image.BICUBIC, fillcolor=(0, 0, 0))
    return big.resize((SCREEN_W, SCREEN_H), Image.LANCZOS)


def screen_frames(hold_ms=7000, swap_ms=450):
    """The show on the screen, as GIF frames and durations: each
    transparency held *hold_ms*, then the bare lamp for *swap_ms* while the
    presenter lifts one sheet off the glass and lays the next."""
    frames, durations = [], []
    bare = _warp_to_screen(_stage(Image.new('RGB', (SLIDE, SLIDE), LAMP)))
    for slide in transparencies():
        frames.append(_warp_to_screen(_stage(slide)))
        durations.append(hold_ms)
        frames.append(bare)
        durations.append(swap_ms)
    # A palette per frame (a frame is held for seconds, so its dither never
    # flickers): every film colour survives.
    return [f.quantize(colors=255, method=Image.Quantize.MEDIANCUT) for f in frames], durations


def _on_glass(slide, size=256):
    """A transparency lying on the lit stage, as someone standing over the
    projector sees it: the Fresnel glass glowing under it, hottest in the
    middle, the four dark corner clips. The sheet reads the right way up to
    the presenter, who sits at the projector facing the room; the head's
    lens and mirror turn it so the screen reads too."""
    a = np.asarray(slide.resize((size, size), Image.LANCZOS), dtype=np.float64) / 255.0
    y, x = np.mgrid[0:size, 0:size]
    u, v = (x - size / 2) / (size / 2), (y - size / 2) / (size / 2)
    r = np.hypot(u, v)
    a = a * (1.0 - 0.12 * r ** 2)[..., None]
    # The Fresnel lens's faint rings.
    rings = 0.03 * np.cos(r * 60.0) * (r < 1.0)
    a = a * (1.0 + rings)[..., None]
    clip = size // 16
    for cx, cy in ((0, 0), (size, 0), (0, size), (size, size)):
        a[(np.abs(x - cx) + np.abs(y - cy)) < clip] = 0.04
    return Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8))


#: The transparency on the glass: the deck's title sheet.
SHEET = 0


def screen_still(index=SHEET):
    """The screen's picture of one transparency (keystoned, on the black
    of the unlit screen round it)."""
    return _warp_to_screen(_stage(transparencies()[index]))


def stage_still(index=SHEET):
    """One transparency lying on the lit stage (see :func:`_on_glass`).
    On a top face an image's top lies towards -z (checked in a capture):
    the sheet's top points away from the screen, as the presenter lays it."""
    return _on_glass(transparencies()[index])


def stage_frames(hold_ms=7000, swap_ms=450):
    """The stage's glass through the show, in step with
    :func:`screen_frames`: each transparency on it while it is shown, and
    the bare glass while the sheets are swapped."""
    frames, durations = [], []
    bare = _on_glass(Image.new('RGB', (SLIDE, SLIDE), LAMP))
    for slide in transparencies():
        frames.append(_on_glass(slide))
        durations.append(hold_ms)
        frames.append(bare)
        durations.append(swap_ms)
    # On a top face, an image's top lies towards -z (checked in a capture):
    # the sheet's top points away from the screen, as the presenter lays it.
    return [f.quantize(colors=255, method=Image.Quantize.MEDIANCUT) for f in frames], durations


# --- the beam ------------------------------------------------------------------

def beam_cookie(facing='+z', size=512):
    """The projector light's cookie: an octahedral direction map
    (engine.light_cookies) that is white where a direction leaves the lens
    through the projected square, and black everywhere else, so the light
    lights the screen's picture, and anything standing in the beam, and
    nothing else. *facing* is the world axis the projector looks along
    ('+z', '-z', '+x' or '-x'); the cookie is fixed to world axes."""
    k = math.tan(math.radians(HALF_FIELD))
    t = math.radians(TILT)
    fwd = np.array([0.0, math.sin(t), math.cos(t)])
    up = np.array([0.0, math.cos(t), -math.sin(t)])
    right = np.array([1.0, 0.0, 0.0])
    # World direction -> projector frame (+z forward) for the facing.
    rot = {'+z': lambda d: d,
           '-z': lambda d: d * np.array([-1, 1, -1]),
           '+x': lambda d: np.stack([-d[..., 2], d[..., 1], d[..., 0]], -1),
           '-x': lambda d: np.stack([d[..., 2], d[..., 1], -d[..., 0]], -1)}[facing]
    n = size * 2                                  # supersampled
    v, u = np.mgrid[0:n, 0:n]
    px = (u + 0.5) / n * 2 - 1
    pz = (v + 0.5) / n * 2 - 1
    y = -(1 - np.abs(px) - np.abs(pz))            # the centre is straight down
    upper = y > 0
    sx, sz = np.where(px >= 0, 1.0, -1.0), np.where(pz >= 0, 1.0, -1.0)
    x = np.where(upper, (1 - np.abs(pz)) * sx, px)
    z = np.where(upper, (1 - np.abs(px)) * sz, pz)
    d = np.stack([x, y, z], -1)
    d /= np.linalg.norm(d, axis=-1, keepdims=True)
    d = rot(d)
    f = d @ fwd
    a_x = (d @ right) / np.maximum(f, 1e-6)
    a_y = (d @ up) / np.maximum(f, 1e-6)
    inside = (f > 0) & (np.abs(a_x) <= k) & (np.abs(a_y) <= k)
    # A warm lamp, hot in the middle like the picture.
    r2 = (a_x / k) ** 2 + (a_y / k) ** 2
    lum = np.where(inside, 1.0 - 0.15 * r2, 0.0)
    rgb = np.stack([lum, lum * 0.97, lum * 0.9], -1)
    img = Image.fromarray((np.clip(rgb, 0, 1) * 255 + 0.5).astype(np.uint8))
    return img.resize((size, size), Image.LANCZOS)
