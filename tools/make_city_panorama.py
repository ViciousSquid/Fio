#!/usr/bin/env python3
"""Paint ``assets/backgrounds/city_day_panorama.webp``: the view from an
office high in a tower, on a bright day, as a 360-degree equirectangular
panorama (the sky image a map's PlayerStart names).

The sky is ``cloudy-sky-panorama.webp``, scaled up. The city under it is
ray-cast, column by column: each building is a box standing on the street,
110 m below the eye. A column of the panorama is one direction in the
ground plane. The column meets a box at its nearest face, and the box's
top and its foot at that distance give the rows it covers. Each face is
drawn with its floors and windows, as glass, concrete or brick. A roof
under the eye is seen from above, between the box's near and far sides.
Boxes are drawn far to near. Distance mixes everything into the haze, so
the far city fades into the horizon.

The panorama's columns follow ``engine.shaders.PANORAMA_GLSL``: the middle
looks north (-Z, the conference room's south windows), a quarter in looks
west (-X, its west windows). The towers stand thickest there.

    python3 tools/make_city_panorama.py
"""
import math
import os

import numpy as np
from PIL import Image, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SKY = os.path.join(ROOT, 'assets', 'backgrounds', 'cloudy-sky-panorama.webp')
OUT = os.path.join(ROOT, 'assets', 'backgrounds', 'city_day_panorama.webp')

#: Drawn at twice the size and scaled down: the far windows would shimmer.
SIZE = (2048, 1024)
W, H = SIZE[0] * 2, SIZE[1] * 2
EYE = 110.0              # metres above the street
HAZE = np.array([0.72, 0.79, 0.88])
HAZE_RANGE = 3400.0      # metres to fade to 1/e
FLOOR_H = 3.8
BLOCK, ROAD = 110.0, 28.0

#: Facade kinds: base colour (sRGB 0..1), window colour, window width and
#: height as fractions of a bay and a floor, bay width (m), whether it is a
#: curtain wall (glass all over, thin mullions).
KINDS = [
    ('glass_blue', (0.32, 0.42, 0.50), (0.24, 0.36, 0.46), 0.92, 0.86, 1.5, True),
    ('glass_green', (0.30, 0.42, 0.42), (0.20, 0.34, 0.36), 0.92, 0.88, 1.5, True),
    ('glass_dark', (0.18, 0.21, 0.25), (0.11, 0.14, 0.18), 0.94, 0.90, 1.8, True),
    ('concrete', (0.72, 0.71, 0.68), (0.22, 0.26, 0.30), 0.55, 0.55, 3.0, False),
    ('stone', (0.80, 0.76, 0.68), (0.20, 0.24, 0.28), 0.45, 0.60, 2.6, False),
    ('brick', (0.55, 0.36, 0.28), (0.16, 0.18, 0.22), 0.42, 0.55, 2.4, False),
    ('white', (0.88, 0.88, 0.86), (0.25, 0.30, 0.36), 0.62, 0.50, 2.2, False),
]


def sky():
    img = Image.open(SKY).convert('RGB').resize((W, H), Image.BICUBIC)
    img = img.filter(ImageFilter.GaussianBlur(2.4))
    return np.asarray(img, dtype=np.float64) / 255.0


def angles():
    u = (np.arange(W) + 0.5) / W
    a = (u - 0.5) * 2.0 * math.pi          # 0: north (-Z), +pi/2: east
    v = (np.arange(H) + 0.5) / H
    elev = (0.5 - v) * math.pi
    return a, elev


def place(rng):
    """The boxes, on city blocks: (cx, cz, half_w, half_d, yaw, height,
    kind, seed), far to near. The grid is turned 17 degrees off the compass;
    the eye's own tower stands alone in the block round the origin."""
    yaw = math.radians(17.0)
    c, s = math.cos(yaw), math.sin(yaw)
    block, road = BLOCK, ROAD
    pitch = block + road
    boxes = []
    n = int(5200.0 // pitch)
    for i in range(-n, n + 1):
        for j in range(-n, n + 1):
            bx, bz = i * pitch, j * pitch
            dist = math.hypot(bx, bz)
            if dist > 5200.0 or dist < pitch * 0.9:
                continue
            a = math.atan2(bx * c - bz * s, -(bx * s + bz * c))
            # Towers thickest between west and north: the windows' view;
            # a business district two kilometres off.
            towers = 0.18 + 0.30 * max(0.0, math.cos(a + math.pi / 4.0))
            towers *= 1.0 + 1.5 * math.exp(-((dist - 1800.0) / 900.0) ** 2)
            # Big blocks split in two to four buildings, back to back.
            parts = int(rng.integers(1, 4))
            for k in range(parts):
                hw = block / 2 / (parts if parts < 3 else 2) * rng.uniform(0.75, 0.95)
                hd = block / 2 * (0.5 if parts >= 3 else 1.0) * rng.uniform(0.75, 0.95)
                ox = (k % (parts if parts < 3 else 2) - ((parts if parts < 3 else 2) - 1) / 2) * hw * 2.1
                oz = ((k // 2) - 0.5) * hd * 2.1 if parts >= 3 else 0.0
                lx, lz = bx + ox, bz + oz
                wx, wz = lx * c - lz * s, lx * s + lz * c
                tall = rng.random() < towers
                height = (rng.uniform(120.0, 320.0) if tall
                          else rng.uniform(14.0, 30.0) + rng.exponential(28.0))
                if tall:
                    kind = KINDS[rng.integers(3)]
                elif height > 70:
                    kind = KINDS[rng.integers(len(KINDS))]
                else:
                    kind = KINDS[3 + rng.integers(len(KINDS) - 3)]
                boxes.append((wx, wz, hw, hd, yaw, height, kind, int(rng.integers(1 << 30))))
    boxes.sort(key=lambda b: -math.hypot(b[0], b[1]))
    return boxes


def hit(box, a):
    """Per column (direction *a*): the distance the ray enters and leaves
    the box, the face coordinate along the entered face, and which face
    (0/1: along the box's x or its z), or inf where it misses."""
    cx, cz, hw, hd, yaw = box[:5]
    dx, dz = np.sin(a), -np.cos(a)
    c, s = math.cos(yaw), math.sin(yaw)
    # The ray in the box's frame: origin -centre, turned by -yaw.
    ox = (-cx) * c + (-cz) * s
    oz = -(-cx) * s + (-cz) * c
    rx = dx * c + dz * s
    rz = -dx * s + dz * c
    with np.errstate(divide='ignore', invalid='ignore'):
        tx1, tx2 = (-hw - ox) / rx, (hw - ox) / rx
        tz1, tz2 = (-hd - oz) / rz, (hd - oz) / rz
    tminx, tmaxx = np.minimum(tx1, tx2), np.maximum(tx1, tx2)
    tminz, tmaxz = np.minimum(tz1, tz2), np.maximum(tz1, tz2)
    t_in = np.maximum(tminx, tminz)
    t_out = np.minimum(tmaxx, tmaxz)
    miss = (t_out < t_in) | (t_out <= 0) | ~np.isfinite(t_in)
    face_x = tminx > tminz       # entered through an x face (the box's sides)
    px = ox + rx * t_in
    pz = oz + rz * t_in
    along = np.where(face_x, pz + hd, px + hw)
    t_in = np.where(miss, np.inf, t_in)
    return t_in, t_out, along, face_x


def facade(kind, seed, along, y, face_x, refl, light):
    """A box's face at *along* metres across and *y* metres up: its floors
    and bays, the panes showing *refl* (the sky they mirror), lit by
    *light* (sun or shade)."""
    _name, base, win, ww, wh, bay, curtain = kind
    rng = np.random.default_rng(seed)
    base = np.array(base) * rng.uniform(0.9, 1.06)
    win = np.array(win) * rng.uniform(0.9, 1.1)
    fy = np.mod(y, FLOOR_H) / FLOOR_H
    fx = np.mod(along, bay) / bay
    floor_n = np.floor(y / FLOOR_H)
    bay_n = np.floor(along / bay)
    in_win = (np.abs(fx - 0.5) < ww / 2) & (np.abs(fy - 0.55) < wh / 2)
    h = np.sin(floor_n * 12.9898 + bay_n * 78.233 + (seed % 1000) * 0.37) * 43758.5453
    h = h - np.floor(h)
    if curtain:
        # Mirror glass: the sky it faces, a little darker and greyer, each
        # pane a touch off true; the spandrel between floors darker glass.
        grey = refl.mean(axis=-1, keepdims=True)
        mirror = (refl * 0.6 + grey * 0.4) * 0.62
        pane = win * 0.35 + mirror * (0.94 + 0.12 * h[..., None])
        spandrel = (fy < 0.12)
        pane = np.where(spandrel[..., None], pane * 0.72, pane)
        colour = np.where(in_win[..., None], pane, base * 0.85)
    else:
        # Punched windows: dark glass with a little sky in it, blinds down
        # in some; a shadow under each window's head.
        pane = win * (0.7 + 0.6 * h[..., None]) + refl * 0.18
        blinds = (h > 0.82) & (fy > 0.55 + wh / 2 - wh * (h - 0.82) * 5.0)
        pane = np.where(blinds[..., None], base * 0.92, pane)
        head = (fy > 0.55 + wh / 2 - 0.05) & (fy <= 0.55 + wh / 2)
        pane = np.where(head[..., None], pane * 0.6, pane)
        colour = np.where(in_win[..., None], pane, base)
    return colour * light[..., None]


def street(a, elev):
    """Under the boxes: the street grid, 110 m down -- asphalt roads, pale
    pavements round the blocks -- and its distance."""
    t = EYE / np.tan(np.maximum(-elev, 1e-4))
    x, z = t * np.sin(a), -t * np.cos(a)
    yaw = math.radians(17.0)
    c, s = math.cos(yaw), math.sin(yaw)
    lx, lz = x * c + z * s, -x * s + z * c
    pitch = BLOCK + ROAD
    fx = np.abs(np.mod(lx + pitch / 2, pitch) - pitch / 2)
    fz = np.abs(np.mod(lz + pitch / 2, pitch) - pitch / 2)
    edge = np.maximum(fx, fz)
    road = edge > BLOCK / 2
    kerb = (edge > BLOCK / 2 - 5.0) & ~road
    colour = np.where(road[..., None], [0.27, 0.28, 0.30],
                      np.where(kerb[..., None], [0.62, 0.61, 0.58], [0.45, 0.46, 0.44]))
    return colour, t


def main():
    rng = np.random.default_rng(1977)
    out = sky()
    a, elev = angles()
    soft = np.asarray(Image.fromarray((out * 255).astype(np.uint8)).filter(
        ImageFilter.GaussianBlur(20)), dtype=np.float64) / 255.0
    # Below the horizon a mirror shows the city: a grey-blue haze.
    under = np.clip(-elev / 0.25, 0, 1)[:, None, None]
    soft = soft * (1 - under) + np.array([0.42, 0.46, 0.52]) * under
    # Below the horizon the base is the street, mixed into the haze.
    col_a = np.broadcast_to(a[None, :], (H, W))
    col_e = np.broadcast_to(elev[:, None], (H, W))
    below = col_e < 0.0
    ground, gt = street(col_a, col_e)
    fog = 1.0 - np.exp(-gt / HAZE_RANGE)
    ground = ground * (1 - fog[..., None]) + HAZE * fog[..., None]
    out[below] = ground[below]
    depth = np.full((H, W), np.inf)
    depth[below] = gt[below]

    tan_e = np.tan(elev)
    for box in place(rng):
        cx, cz, hw, hd, yaw, height, kind, seed = box
        t_in, t_out, along, face_x = hit(box, a)
        cols = np.nonzero(np.isfinite(t_in))[0]
        if len(cols) == 0:
            continue
        ti, to, al, fx = t_in[cols], t_out[cols], along[cols], face_x[cols]
        top = height - EYE
        # Rows: the face from its top to the street; above it, a roof seen
        # from above when the top is under the eye.
        e_top = np.arctan2(top, ti)
        e_roof = np.where(top < 0, np.arctan2(top, to), e_top)
        e_foot = np.arctan2(-EYE, ti)
        r0 = np.clip(((0.5 - e_roof / math.pi) * H).astype(int), 0, H - 1)
        r1 = np.clip(((0.5 - e_foot / math.pi) * H).astype(int) + 1, 0, H)
        rows = np.arange(r0.min(), r1.max())
        if len(rows) == 0:
            continue
        E = elev[rows][:, None]
        inside = (rows[:, None] >= r0[None, :]) & (rows[:, None] < r1[None, :])
        y = EYE + ti[None, :] * tan_e[rows][:, None]          # metres up the face
        on_face = inside & (E <= e_top[None, :] + 1e-9)
        on_roof = inside & ~on_face
        # The face's outward normal, and the sky it mirrors back.
        c, s = math.cos(yaw), math.sin(yaw)
        nx = np.where(fx, c, -s)
        nz = np.where(fx, s, c)
        dx, dz = np.sin(a[cols]), -np.cos(a[cols])
        dn = dx * nx + dz * nz
        rx, rz = dx - 2 * dn * nx, dz - 2 * dn * nz
        ar = np.arctan2(rx, -rz)
        rcol = np.clip(((ar / (2 * math.pi) + 0.5) * W).astype(int), 0, W - 1)
        refl = soft[rows][:, rcol]
        # The sun from the south-west: faces turned to it lit, the others
        # in shade.
        sun_dir = (-0.6, 0.8)
        facing = np.abs(nx * sun_dir[0] + nz * sun_dir[1])
        light = np.broadcast_to((0.68 + 0.42 * facing)[None, :], y.shape)
        colour = facade(kind, seed, np.broadcast_to(al[None, :], y.shape), y,
                        np.broadcast_to(fx[None, :], y.shape), refl, light)
        # Roofs: gravel or membrane, each its own grey.
        roof = np.array([0.50, 0.50, 0.49]) * (0.8 + 0.35 * ((seed >> 3) % 7) / 6.0)
        colour = np.where(on_roof[..., None], roof, colour)
        # A parapet line at the top edge.
        edge = on_face & (y > height - 1.2)
        colour = np.where(edge[..., None], colour * 0.8 + 0.12, colour)
        fogk = 1.0 - np.exp(-ti / HAZE_RANGE)
        colour = colour * (1 - fogk[None, :, None]) + HAZE * fogk[None, :, None]
        sub = out[rows][:, cols]
        dsub = depth[rows][:, cols]
        draw = inside & (ti[None, :] < dsub)
        sub = np.where(draw[..., None], colour, sub)
        dsub = np.where(draw, ti[None, :], dsub)
        out[np.ix_(rows, cols)] = sub
        depth[np.ix_(rows, cols)] = dsub

    # A soft brightening at the horizon (the haze lit by the sun).
    glow = np.exp(-np.abs(col_e) / 0.06) * 0.10
    out = out + glow[..., None] * HAZE
    img = Image.fromarray((np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8))
    img = img.resize(SIZE, Image.LANCZOS)
    img.save(OUT, quality=88, method=6)
    print(os.path.relpath(OUT, ROOT), img.size, os.path.getsize(OUT), 'bytes')


if __name__ == '__main__':
    main()
