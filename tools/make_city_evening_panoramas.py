#!/usr/bin/env python3
"""Write the city panorama at six other times of day, made from the day one.

    python3 tools/make_city_evening_panoramas.py [--preview DIR]

``assets/backgrounds/city_day_panorama.webp`` (the project's own) is the
city at midday. This derives, deterministically and from it alone:

* ``city_late_afternoon_panorama.webp`` -- the light warmer and lower, the
  contrast softer;
* ``city_golden_hour_panorama.webp`` -- the sun low behind the towers, the
  sky gold to blue, amber light on the facades and in the glass;
* ``city_dusk_panorama.webp`` -- the sun down: an orange and rose horizon
  under a deepening violet-blue, the towers dark against it, offices and
  street lights coming on;
* ``city_evening_panorama.webp`` -- blue hour: a deep indigo sky over a dark
  city of lit windows, street lights along the roads and red beacons on the
  tallest towers;
* ``city_night_panorama.webp`` -- deep night: a near-black blue sky with
  stars, the city dark but for its lit windows, street lights and beacons;
* ``city_dawn_panorama.webp`` -- pre-dawn into dawn: the sun's glow on the
  other side of the sky, a cool blue sky turning pink at the horizon, the
  city's lights fading.

How it is done, with numpy and Pillow only:

1. **Sky and city.** The sky is the smooth (low local detail), blue or
   bright upper region; the buildings are detailed and grey. Each column's
   skyline is the first long run of building pixels from the top, opened so
   a stray cloud can not stand up as a building, and the edge between them
   is matted from the colours on either side, so it stays antialiased.
2. **The sky is made again** for each time: a gradient from zenith to
   horizon with a glow round the sun, and the day's clouds kept as a
   density map (how white and how unlike the blue a pixel was), lit and
   shaded in the time's colours.
3. **The city is regraded**: graded toward the time's light, its shadows
   tinted with the sky, its glass reflecting the time's horizon, darkening
   to silhouettes at dusk.
4. **Windows.** Window cells are found in the picture itself -- the small
   dark panes of the plain blocks and the cells between the mullions of the
   glass towers, as small connected regions -- so they follow the
   perspective of every facade. Each has a fixed random number: as the
   evening comes on, more of them are lit (in clusters, as offices are) in
   warm and cool whites.
5. **Street lights** glow along the edges of the roads, with pools of light
   under them, and beacons on the tallest roofs, once it is dark enough.

No brand, sign or logo is drawn. Output is 2048 x 1024 WebP, as the day one.
"""

import argparse
import os
import sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SOURCE = os.path.join(ROOT, 'assets', 'backgrounds', 'city_day_panorama.webp')
OUT_DIR = os.path.join(ROOT, 'assets', 'backgrounds')
QUALITY = 88
#: Every random choice comes from here: the same pictures every run.
SEED = 19700101

LUMA = np.array([0.2126, 0.7152, 0.0722], np.float32)


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

def to_linear(c):
    return np.power(np.clip(c, 0.0, 1.0), 2.2)


def to_display(c):
    return np.power(np.clip(c, 0.0, None), 1.0 / 2.2)


def rgb(*c):
    """A display colour (0..255) as a linear float32 triple."""
    return to_linear(np.array(c, np.float32) / 255.0)


def _box(x, r, axis, wrap):
    n = x.shape[axis]
    pad = r + 1
    if wrap:
        xp = np.concatenate([np.take(x, range(n - pad, n), axis), x,
                             np.take(x, range(0, pad), axis)], axis)
    else:
        first, last = np.take(x, [0], axis), np.take(x, [n - 1], axis)
        xp = np.concatenate([np.repeat(first, pad, axis), x, np.repeat(last, pad, axis)], axis)
    c = np.cumsum(xp, axis=axis, dtype=np.float64)
    hi = np.take(c, range(pad + r, pad + r + n), axis)
    lo = np.take(c, range(pad - r - 1, pad - r - 1 + n), axis)
    return ((hi - lo) / (2 * r + 1)).astype(np.float32)


def blur(x, sigma):
    """A near-Gaussian blur (three box passes); the panorama wraps
    left to right, its top and bottom are clamped."""
    if sigma <= 0:
        return x
    r = max(1, int(round(sigma * 1.2)))
    for _ in range(3):
        x = _box(x, r, 1, True)
        x = _box(x, r, 0, False)
    return x


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def label(mask, limit=28):
    """Connected regions (4-neighbour) of *mask* smaller than about *limit*
    pixels across: ``(labels, settled)``. Labels are flat pixel indices (-1
    off the mask); a region still unsettled after *limit* rounds (a large
    one) is marked so by *settled* being False for its pixels."""
    h, w = mask.shape
    lab = np.where(mask, np.arange(h * w, dtype=np.int64).reshape(h, w), -1)
    for _ in range(limit):
        new = lab.copy()
        both = mask[:, 1:] & mask[:, :-1]
        m = np.minimum(new[:, 1:], new[:, :-1])
        new[:, 1:] = np.where(both, m, new[:, 1:])
        new[:, :-1] = np.where(both, np.minimum(new[:, :-1], m), new[:, :-1])
        both = mask[1:, :] & mask[:-1, :]
        m = np.minimum(new[1:, :], new[:-1, :])
        new[1:, :] = np.where(both, m, new[1:, :])
        new[:-1, :] = np.where(both, np.minimum(new[:-1, :], m), new[:-1, :])
        flat = new.ravel()
        on = flat >= 0
        for _ in range(3):
            flat[on] = flat[flat[on]]
        new = flat.reshape(h, w)
        if np.array_equal(new, lab):
            lab = new
            break
        lab = new
    # A region whose pixels still disagree with a neighbour is not settled.
    bad = np.zeros(h * w, bool)
    both = mask[:, 1:] & mask[:, :-1] & (lab[:, 1:] != lab[:, :-1])
    bad[lab[:, 1:][both]] = True
    bad[lab[:, :-1][both]] = True
    both = mask[1:, :] & mask[:-1, :] & (lab[1:, :] != lab[:-1, :])
    bad[lab[1:, :][both]] = True
    bad[lab[:-1, :][both]] = True
    settled = mask & ~bad[np.maximum(lab, 0)]
    return lab, settled


def hash01(values, salt):
    """A fixed pseudo-random number in 0..1 for each integer of *values*."""
    with np.errstate(over='ignore'):
        x = (np.asarray(values, np.uint64) * np.uint64(0x9E3779B97F4A7C15)
             + np.uint64(salt) * np.uint64(0xBF58476D1CE4E5B9) + np.uint64(SEED))
        x ^= x >> np.uint64(31)
        x *= np.uint64(0x94D049BB133111EB)
        x ^= x >> np.uint64(29)
    return (x >> np.uint64(11)).astype(np.float64) / float(1 << 53)


def value_noise(h, w, cell, salt, cell_y=None):
    """Smooth noise 0..1 on a grid of *cell* by *cell_y* pixels (wrapping
    in x)."""
    cell_y = cell_y or cell
    gx = max(2, int(round(w / cell)))
    gy = h // cell_y + 2
    grid = hash01(np.arange((gx + 1) * gy), salt).reshape(gy, gx + 1).astype(np.float32)
    grid[:, -1] = grid[:, 0]
    ys = np.arange(h, dtype=np.float32) / cell_y
    xs = np.arange(w, dtype=np.float32) * gx / w
    y0, x0 = ys.astype(int), xs.astype(int)
    fy, fx = smoothstep(0, 1, ys - y0)[:, None], smoothstep(0, 1, xs - x0)[None, :]
    a = grid[y0][:, x0]
    b = grid[y0][:, x0 + 1]
    c = grid[y0 + 1][:, x0]
    d = grid[y0 + 1][:, x0 + 1]
    return (a + (b - a) * fx) * (1 - fy) + (c + (d - c) * fx) * fy


# ---------------------------------------------------------------------------
# Reading the day picture
# ---------------------------------------------------------------------------

class Day:
    """What the generator reads from the day panorama, once."""

    def __init__(self, path=SOURCE):
        image = Image.open(path).convert('RGB')
        self.display = np.asarray(image).astype(np.float32) / 255.0
        self.linear = to_linear(self.display)
        self.h, self.w = self.display.shape[:2]
        self.lum = self.display @ LUMA
        hi, lo = self.display.max(-1), self.display.min(-1)
        self.sat = (hi - lo) / np.maximum(hi, 1e-3)
        detail = np.abs(self.lum - blur(self.lum, 1.5))
        self.detail = blur(detail, 2.0)
        self.v = (np.arange(self.h, dtype=np.float32)[:, None] + 0.5) / self.h
        self.u = (np.arange(self.w, dtype=np.float32)[None, :] + 0.5) / self.w
        self._segment()
        self._clouds()
        self._windows()
        self._roads()

    # -- sky and city -------------------------------------------------------
    def _segment(self):
        h, w = self.h, self.w
        skyish = (self.detail < 0.018) & ((self.sat > 0.36)
                                          | ((self.lum > 0.58) & (self.sat < 0.34)))
        # Buildings are detailed all the way up and down (floors, mullions,
        # windows); a cloud's detail comes in patches. So "building" is
        # detail kept up over a tall narrow window.
        detailed = (self.detail > 0.010).astype(np.float32)
        dense = detailed
        for _ in range(2):
            dense = _box(_box(dense, 2, 1, True), 12, 0, False)
        busy = dense > 0.85
        # A building stands on the ground: from its top down to the horizon
        # it is (nearly) all building. The skyline is the first row that
        # starts a long run of building pixels and is followed down to the
        # horizon by mostly building -- a cloud is followed by sky.
        need = 14
        cum = np.concatenate([np.zeros((1, w)), np.cumsum(busy, 0)], 0)
        index = np.arange(h)
        rows = index[:, None]
        ahead = cum[np.minimum(index + need, h)] - cum[index]
        starts = busy & (ahead >= np.minimum(need, h - rows))
        base = int(0.52 * h)
        solid = np.concatenate([np.zeros((1, w)), np.cumsum(dense > 0.5, 0)], 0)
        to_base = ((solid[base][None, :] - solid[np.minimum(index, base)])
                   / np.maximum(base - rows, 1))
        valid = starts & ((to_base > 0.8) | (rows >= base - 12))
        line = np.where(valid.any(0), valid.argmax(0), h).astype(np.int32)
        # The tall window put the line inside the building: up to its real
        # top, while the pixel above is still building-like.
        colour_sky = (self.sat > 0.36) | ((self.lum > 0.58) & (self.sat < 0.34))
        like = ~colour_sky | (np.abs(self.lum - blur(self.lum, 0.8)) > 0.03)
        cols = np.arange(w)
        for _ in range(16):
            above = np.maximum(line - 1, 0)
            step = (line > 0) & (line < h) & like[above, cols]
            if not step.any():
                break
            line = np.where(step, above, line)
        # Opened: nothing narrower than a tower stands above its neighbours
        # (a dark cloud base would otherwise be a building) -- by a little
        # near the horizon, where the far towers are thin, and by more high
        # up, where only the near towers reach and they are wide.
        def opened(values, k):
            pad = np.concatenate([values[-k:], values, values[:k]])
            eroded = np.lib.stride_tricks.sliding_window_view(pad, 2 * k + 1).max(1)
            pad = np.concatenate([eroded[-k:], eroded, eroded[:k]])
            return np.lib.stride_tricks.sliding_window_view(pad, 2 * k + 1).min(1)
        line = opened(line, 6)
        high = int(0.40 * h)
        line = np.where(line < high, np.maximum(line, np.minimum(opened(line, 18), high)), line)
        self.skyline = line.astype(np.int32)
        rows = np.arange(h)[:, None]
        hard = (rows < self.skyline[None, :]).astype(np.float32)
        # Matting: where the edge is, how much of a pixel is sky, from the
        # sky's and the building's colours just either side of it.
        r = 3.0
        sky_sum = blur(self.display * hard[..., None], r)
        sky_w = blur(hard, r)[..., None]
        city_sum = blur(self.display * (1 - hard)[..., None], r)
        city_w = 1 - sky_w
        near = blur(hard, 0.7)
        edge = (near > 0.01) & (near < 0.99)
        band = edge & (sky_w[..., 0] > 0.02) & (city_w[..., 0] > 0.02)
        s = sky_sum / np.maximum(sky_w, 1e-4)
        c = city_sum / np.maximum(city_w, 1e-4)
        d = s - c
        t = ((self.display - c) * d).sum(-1) / np.maximum((d * d).sum(-1), 1e-4)
        alpha = np.where(band, np.clip(t, 0, 1), hard)
        # The matte only softens the edge: it may not invent sky inside a
        # building or a building in the sky.
        alpha = np.where(band, np.clip(alpha, near - 0.35, near + 0.35), alpha)
        self.sky = np.clip(alpha, 0, 1).astype(np.float32)
        self.city = 1.0 - self.sky
        # The horizon: where the distant buildings stand.
        self.horizon_v = float(np.percentile(self.skyline, 92)) / h

    # -- clouds -------------------------------------------------------------
    def _clouds(self):
        # The day's blue, by row: the median of the clearest sky pixels.
        sky = self.sky > 0.98
        clear = sky & (self.sat > 0.5)
        blue = np.zeros((self.h, 3), np.float32)
        for y in range(self.h):
            row = clear[y]
            if row.sum() > 20:
                blue[y] = np.median(self.display[y][row], 0)
            else:
                blue[y] = blue[y - 1] if y else (0.25, 0.4, 0.7)
        self.day_blue = blue
        whiteness = np.clip((0.62 - self.sat) / 0.5, 0, 1)
        lift = np.clip((self.lum - (blue @ LUMA)[:, None]) / 0.45, 0, 1)
        density = np.clip(0.65 * whiteness + 0.6 * lift, 0, 1)
        density = np.where(self.sky > 0, density, 0)
        # Not down at the horizon, where the pale distant towers are.
        up = np.clip((self.horizon_v - self.v) / self.horizon_v, 0, 1)
        density = density * smoothstep(0.03, 0.16, up)
        # Those towers instead: what differs from the day's blue there.
        apart = np.abs(self.display - blue[:, None, :]).sum(-1)
        self.distant = (np.clip((apart - 0.06) / 0.25, 0, 1)
                        * (1 - smoothstep(0.0, 0.16, up)) * self.sky).astype(np.float32)
        # Not at the edges of the buildings: a pixel there is part building.
        clear = smoothstep(0.75, 1.0, blur(self.sky, 2.5))
        self.cloud = blur(density, 0.7) * self.sky * clear
        # How lit each part of a cloud is: its brightness among clouds.
        self.cloud_light = np.clip((self.lum - 0.45) / 0.5, 0, 1)

    # -- windows ------------------------------------------------------------
    def _windows(self):
        h, w = self.h, self.w
        lum = self.lum
        local = blur(lum, 2.0)
        # The plain blocks: their panes are small dark spots on a pale wall.
        dark = (local - lum) > 0.035
        # The glass towers: a grid of thin dark mullions, the panes the
        # cells between them. A mullion is darker than the pixels either
        # side of it, across it.
        def across(axis):
            one = 0.5 * (np.roll(lum, 1, axis) + np.roll(lum, -1, axis)) - lum
            two = 0.5 * (np.roll(lum, 2, axis) + np.roll(lum, -2, axis)) - lum
            return np.maximum(one, 0.8 * two)
        mullion = (across(0) > 0.010) | (across(1) > 0.010)
        facade = (self.city > 0.99) & (self.detail > 0.02)
        # The bottom of the picture is the street in front: no windows there.
        facade &= self.v < 0.82
        found = np.zeros((h, w), bool)
        ids = np.full((h, w), -1, np.int64)
        for candidate in (dark & facade, facade & ~mullion & ~dark):
            lab, settled = label(candidate)
            ok = settled & (lab >= 0)
            labels = lab[ok]
            uniq, inverse, counts = np.unique(labels, return_inverse=True, return_counts=True)
            ys, xs = np.nonzero(ok)
            span_x = np.zeros(len(uniq))
            span_y = np.zeros(len(uniq))
            np.maximum.at(span_x, inverse, xs)
            np.maximum.at(span_y, inverse, ys)
            min_x = np.full(len(uniq), w)
            min_y = np.full(len(uniq), h)
            np.minimum.at(min_x, inverse, xs)
            np.minimum.at(min_y, inverse, ys)
            bw = span_x - min_x + 1
            bh = span_y - min_y + 1
            fill = counts / (bw * bh)
            good = ((counts >= 3) & (counts <= 160) & (bw <= 16) & (bh <= 16)
                    & (fill > 0.45) & (bw / bh < 3.5) & (bh / bw < 4.0))
            keep = good[inverse] & ~found[ys, xs]
            found[ys[keep], xs[keep]] = True
            ids[ys[keep], xs[keep]] = labels[keep]
        self.window = found
        self.window_id = ids
        # Each window's fixed numbers: whether it is lit (compared with the
        # time's share), and its colour and brightness.
        self.window_r = np.where(found, hash01(np.maximum(ids, 0), 1), 1.0).astype(np.float32)
        self.window_tone = np.where(found, hash01(np.maximum(ids, 0), 2), 0).astype(np.float32)
        self.window_level = np.where(found, hash01(np.maximum(ids, 0), 3), 0).astype(np.float32)
        # Offices light up in clusters: a slow noise biases whole floors.
        # Offices light up a floor or a few at a time: a noise long across
        # and short up and down, over one that varies building to building.
        floors = (value_noise(h, w, 46, 4, 5) * 0.55 + value_noise(h, w, 90, 5, 40) * 0.30
                  + value_noise(h, w, 12, 10, 12) * 0.15)
        self.window_bias = floors.astype(np.float32)

    # -- roads --------------------------------------------------------------
    def _roads(self):
        d = self.display
        grey = self.sat < 0.12
        asphalt = grey & (self.lum > 0.12) & (self.lum < 0.36) & (self.detail < 0.05)
        asphalt &= (self.city > 0.99) & (self.v > 0.62) & (self.v < 0.86)
        self.road = blur(asphalt.astype(np.float32), 1.0)
        # Street lights stand where a road meets the pavement beside it.
        edge = asphalt & ~np.roll(asphalt, 3, 0)
        edge &= (self.lum[np.clip(np.arange(self.h) - 3, 0, None)][:, :] > 0.4)
        ys, xs = np.nonzero(edge)
        lights = []
        taken = set()
        order = np.argsort(hash01(ys * self.w + xs, 6))
        for i in order:
            y, x = int(ys[i]), int(xs[i])
            spacing = 26 + int(60 * (y / self.h - 0.62) ** 0.5)
            key = (x // spacing, y // 14)
            if key in taken:
                continue
            taken.add(key)
            lights.append((x, y))
        self.street_lights = lights
        # Beacons: the tops of the tallest towers.
        line = self.skyline
        beacons = []
        for x in range(0, self.w, 4):
            y = int(line[x])
            lo, hi = max(0, x - 30), min(self.w, x + 31)
            if y < self.horizon_v * self.h - 120 and y == int(line[lo:hi].min()):
                if not beacons or abs(beacons[-1][0] - x) > 40:
                    beacons.append((x, y))
        self.beacons = beacons


# ---------------------------------------------------------------------------
# The times of day
# ---------------------------------------------------------------------------

#: Where the sun is across the panorama (u): low over the city in the
#: south-west, the side the conference room's daylight comes from.
SUN_U = 0.37

STAGES = {
    'late_afternoon': dict(
        haze=0.35, haze_shade=0.92,
        sun_v=0.30, sun_size=0.10, sun_glow=(255, 236, 196), glow_strength=0.55,
        zenith=(52, 98, 168), mid=(110, 150, 205), horizon=(226, 214, 200),
        horizon_height=0.12,
        cloud_lit=(255, 246, 228), cloud_shade=(150, 160, 186), cloud_opacity=0.95,
        cloud_sun=(255, 226, 170),
        light=(1.06, 0.97, 0.84), exposure=0.97, contrast=0.92, shadow=(0.92, 0.95, 1.08),
        warm_faces=(255, 214, 160), warm_amount=0.10, reflect=0.10, silhouette=0.0,
        windows=0.0, window_gain=0.5, street=0.0, beacons=0.0, city_glow=0.0, stars=0.0),
    'golden_hour': dict(
        haze=0.45, haze_shade=0.82,
        sun_v=0.405, sun_size=0.06, sun_glow=(255, 196, 110), glow_strength=1.0,
        zenith=(48, 82, 150), mid=(132, 150, 186), horizon=(250, 196, 132),
        horizon_height=0.16,
        cloud_lit=(255, 210, 150), cloud_shade=(140, 128, 150), cloud_opacity=0.95,
        cloud_sun=(255, 170, 90),
        light=(1.26, 0.86, 0.52), exposure=0.86, contrast=0.92, shadow=(0.78, 0.80, 1.05),
        warm_faces=(255, 160, 72), warm_amount=0.58, reflect=0.30, silhouette=0.12,
        windows=0.035, window_gain=0.7, street=0.0, beacons=0.0, city_glow=0.0, stars=0.0),
    'dusk': dict(
        haze=0.6, haze_shade=0.62,
        sun_v=0.47, sun_size=0.05, sun_glow=(255, 140, 70), glow_strength=1.0,
        zenith=(30, 40, 92), mid=(120, 92, 150), horizon=(248, 140, 98),
        horizon_height=0.13,
        cloud_lit=(255, 150, 120), cloud_shade=(74, 62, 104), cloud_opacity=0.92,
        cloud_sun=(255, 120, 70),
        light=(0.62, 0.50, 0.62), exposure=0.42, contrast=0.88, shadow=(0.70, 0.66, 1.0),
        warm_faces=(255, 140, 90), warm_amount=0.10, reflect=0.42, silhouette=0.55,
        windows=0.16, window_gain=1.0, street=0.85, beacons=0.8, city_glow=0.18, stars=0.0),
    'evening': dict(
        haze=0.7, haze_shade=0.55,
        sun_v=0.56, sun_size=0.05, sun_glow=(120, 90, 130), glow_strength=0.25,
        zenith=(8, 13, 36), mid=(22, 36, 82), horizon=(52, 66, 118),
        horizon_height=0.10,
        cloud_lit=(64, 70, 110), cloud_shade=(18, 22, 44), cloud_opacity=0.85,
        cloud_sun=(90, 80, 120),
        light=(0.30, 0.36, 0.56), exposure=0.24, contrast=0.9, shadow=(0.6, 0.7, 1.0),
        warm_faces=(255, 160, 110), warm_amount=0.0, reflect=0.35, silhouette=0.82,
        windows=0.22, window_gain=1.15, street=1.0, beacons=1.0, city_glow=0.30, stars=0.6),
    'night': dict(
        haze=0.75, haze_shade=0.5,
        sun_v=0.62, sun_size=0.05, sun_glow=(60, 60, 100), glow_strength=0.0,
        zenith=(3, 5, 16), mid=(8, 14, 38), horizon=(22, 30, 64),
        horizon_height=0.09,
        cloud_lit=(34, 38, 66), cloud_shade=(8, 10, 22), cloud_opacity=0.8,
        cloud_sun=(40, 40, 70),
        light=(0.20, 0.24, 0.42), exposure=0.15, contrast=0.9, shadow=(0.55, 0.65, 1.0),
        warm_faces=(255, 160, 110), warm_amount=0.0, reflect=0.25, silhouette=0.9,
        windows=0.17, window_gain=1.15, street=1.0, beacons=1.0, city_glow=0.36, stars=1.0),
    # The sun comes up on the far side of the sky from where it set.
    'dawn': dict(
        sun_u=SUN_U + 0.5,
        haze=0.55, haze_shade=0.7,
        sun_v=0.49, sun_size=0.06, sun_glow=(255, 172, 150), glow_strength=0.8,
        zenith=(36, 50, 104), mid=(116, 118, 170), horizon=(242, 176, 170),
        horizon_height=0.14,
        cloud_lit=(255, 190, 190), cloud_shade=(88, 86, 124), cloud_opacity=0.92,
        cloud_sun=(255, 160, 140),
        light=(0.60, 0.60, 0.76), exposure=0.40, contrast=0.9, shadow=(0.72, 0.74, 1.05),
        warm_faces=(255, 180, 170), warm_amount=0.08, reflect=0.38, silhouette=0.45,
        windows=0.07, window_gain=0.9, street=0.45, beacons=0.5, city_glow=0.08, stars=0.12),
}
ORDER = ('late_afternoon', 'golden_hour', 'dusk', 'evening', 'night', 'dawn')


def make_sky(day, p):
    h, w = day.h, day.w
    v, u = day.v, day.u
    hv = day.horizon_v
    # Height above the horizon, 0 at the horizon, 1 at the zenith.
    up = np.clip((hv - v) / hv, 0, 1)
    zen, mid, hor = rgb(*p['zenith']), rgb(*p['mid']), rgb(*p['horizon'])
    t1 = smoothstep(0.0, p['horizon_height'], up)[..., None]
    t2 = smoothstep(p['horizon_height'] * 0.6, 1.0, up)[..., None] ** 0.8
    colour = hor * (1 - t1) + mid * t1
    colour = colour * (1 - t2) + zen * t2
    # Round the sun: its glow, wide and warm, stronger near the horizon.
    sun_u = p.get('sun_u', SUN_U) % 1.0
    du = np.minimum(np.abs(u - sun_u), 1 - np.abs(u - sun_u)) * 2.0
    dv = (v - p['sun_v']) * 1.0
    dist = np.sqrt(du * du + dv * dv)
    glow = rgb(*p['sun_glow'])
    halo = (np.exp(-dist / (p['sun_size'] * 3.0)) * 0.55
            + np.exp(-dist / (p['sun_size'] * 0.8)) * 0.8)
    near_horizon = np.exp(-np.maximum(v - p['sun_v'], 0) * 0) * (1 - 0.5 * up)
    sun = (halo * near_horizon * p['glow_strength'])[..., None]
    # The warm band along the whole horizon is stronger on the sun's side.
    side = np.clip(1.0 - du / 0.9, 0, 1) ** 1.5
    band = (np.exp(-up / max(p['horizon_height'], 1e-3)) * side * 0.35 * p['glow_strength'])
    colour = colour + glow * (sun + band[..., None])
    # Clouds: the day's, in the time's light.
    lit = rgb(*p['cloud_lit'])
    shade = rgb(*p['cloud_shade'])
    toward = rgb(*p['cloud_sun'])
    light = day.cloud_light[..., None]
    sunny = np.clip(np.exp(-dist / 0.35), 0, 1)[..., None]
    cloud = shade + (lit - shade) * light
    cloud = cloud + (toward - cloud) * sunny * light * 0.8
    # Underlit near the horizon at dusk: the low sun from below.
    density = (day.cloud * p['cloud_opacity'])[..., None]
    colour = colour + (cloud - colour) * density
    # The distant towers in the haze: a shade of the horizon's colour.
    haze = hor * p['haze_shade']
    colour = colour + (haze - colour) * (day.distant * p['haze'])[..., None]
    # A little light from the city on low cloud and haze at night.
    if p['city_glow'] > 0:
        above = (day.horizon_v * h - np.arange(h)[:, None]).astype(np.float32)
        glow_band = np.exp(-np.clip(above, 0, None) / 110.0) * p['city_glow']
        warm = rgb(190, 120, 90)
        colour = colour + warm * (glow_band * (0.5 + day.cloud))[..., None] * 0.35
    if p['stars'] > 0:
        rng = np.random.default_rng(SEED + 7)
        n = 380
        xs = rng.integers(0, w, n)
        ys = (rng.random(n) ** 1.6 * hv * h * 0.8).astype(int)
        level = rng.random(n) ** 3 * p['stars'] * 0.16
        stars = np.zeros((h, w), np.float32)
        stars[ys, xs] = level
        stars = stars * (1 - day.cloud) * up
        colour = colour + stars[..., None] * rgb(220, 230, 255)
    return colour


def window_colours(day, p):
    """Linear light of the lit windows, and how much of each pixel is one."""
    share = p['windows']
    if share <= 0:
        return np.zeros(day.display.shape, np.float32), np.zeros(day.lum.shape, np.float32)
    # Where the floor noise is high whole floors are lit; where it is low
    # hardly a window.
    busy = 0.08 + 2.4 * smoothstep(0.38, 0.72, day.window_bias)
    lit = day.window & (day.window_r < np.clip(share * busy, 0, 0.97))
    tone = day.window_tone
    warm = rgb(255, 178, 104)
    white = rgb(255, 222, 170)
    cool = rgb(205, 226, 255)
    colour = np.where((tone < 0.42)[..., None], warm,
                      np.where((tone < 0.74)[..., None], white, cool))
    level = (0.55 + 0.6 * day.window_level) * p['window_gain']
    amount = lit.astype(np.float32)
    # Panes are a little soft at their edges and glow onto the facade.
    soft = blur(amount, 0.6)
    amount = np.maximum(amount * 0.9, soft)
    light = colour * (amount * level)[..., None]
    halo = blur(light, 2.5) * 0.35 + blur(light, 7.0) * 0.18
    return light + halo, amount


def street_lights(day, p):
    h, w = day.h, day.w
    out = np.zeros((h, w, 3), np.float32)
    if p['street'] <= 0:
        return out
    points = np.zeros((h, w), np.float32)
    pools = np.zeros((h, w), np.float32)
    sodium = np.zeros((h, w), np.float32)
    for i, (x, y) in enumerate(day.street_lights):
        on = hash01([i], 8)[0]
        if on > 0.92:
            continue
        lamp_y = max(0, y - 4)
        size = 1.0 + (y / h - 0.62) * 6.0
        level = 1.0 + size * 0.4
        target = sodium if hash01([i], 9)[0] < 0.35 else points
        target[lamp_y, x] += level
        pools[min(h - 1, y + 2), x] += level
    lamp = blur(points, 0.8) * 3.0 + blur(points, 3.0) * 1.2 + blur(points, 9.0) * 0.6
    sod = blur(sodium, 0.8) * 3.0 + blur(sodium, 3.0) * 1.2 + blur(sodium, 9.0) * 0.6
    pool = blur(pools, 6.0) * 18.0 * day.road + blur(pools, 14.0) * 10.0 * (day.v > 0.62)
    out += lamp[..., None] * rgb(255, 226, 180) + sod[..., None] * rgb(255, 170, 90)
    out += pool[..., None] * rgb(255, 196, 140) * 0.5
    # Beacons on the tallest roofs.
    if p['beacons'] > 0:
        dots = np.zeros((h, w), np.float32)
        for x, y in day.beacons:
            dots[min(h - 1, y + 2), x] = 1.0
        beacon = blur(dots, 0.7) * 6.0 + blur(dots, 3.0) * 1.5
        out += beacon[..., None] * rgb(255, 60, 50) * p['beacons']
    return out * p['street']


def make_city(day, p, sky):
    lin = day.linear
    lum = (lin @ LUMA)[..., None]
    # The time's light on the day's city, contrast eased round its middle.
    graded = lin * np.array(p['light'], np.float32) * p['exposure']
    mean = float((lin @ LUMA)[day.city > 0.5].mean())
    graded = mean * p['exposure'] + (graded - mean * p['exposure']) * p['contrast']
    graded = np.clip(graded, 0, None)
    # Shadows (the darker faces) take the sky's colour.
    dark = 1.0 - smoothstep(0.05, 0.35, lum)
    graded = graded * (1 + (np.array(p['shadow'], np.float32) - 1) * dark)
    # The brighter faces -- those facing the light -- take the low sun.
    faces = smoothstep(0.25, 0.7, lum) * p['warm_amount']
    graded = graded + rgb(*p['warm_faces']) * faces * p['exposure']
    # Glass reflects the sky near the horizon (bluish, unsaturated facades).
    glass = (smoothstep(0.05, 0.2, day.sat) * (1 - smoothstep(0.3, 0.45, day.sat))
             * (day.display[..., 2] > day.display[..., 0]))[..., None]
    rows = np.clip(np.full(day.w, int(day.horizon_v * day.h) - 30), 0, day.h - 1)
    horizon = blur(sky[rows, np.arange(day.w)][None, :, :], 6.0)
    graded = graded + (horizon * lum * 2.2 - graded) * glass * p['reflect'] * 0.6
    # Towards silhouettes: dark and coloured like the sky's shade.
    shade = rgb(*p['cloud_shade']) * 0.35
    graded = graded + (shade * (0.4 + lum) - graded) * p['silhouette']
    windows, amount = window_colours(day, p)
    graded = graded * (1 - amount[..., None] * 0.85) + windows
    return graded + street_lights(day, p)


def render(day, name):
    p = STAGES[name]
    sky = make_sky(day, p)
    city = make_city(day, p, sky)
    alpha = day.sky[..., None]
    out = city * (1 - alpha) + sky * alpha
    return (np.clip(to_display(out), 0, 1) * 255 + 0.5).astype(np.uint8)


def output_path(name, folder=OUT_DIR):
    return os.path.join(folder, 'city_%s_panorama.webp' % name)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--preview', help='also write PNG previews (and the masks) here')
    parser.add_argument('--only', choices=ORDER, help='make just this one')
    args = parser.parse_args(argv)
    day = Day()
    if args.preview:
        os.makedirs(args.preview, exist_ok=True)
        Image.fromarray((day.sky * 255).astype(np.uint8)).save(
            os.path.join(args.preview, 'mask_sky.png'))
        Image.fromarray((day.window * 255).astype(np.uint8)).save(
            os.path.join(args.preview, 'mask_windows.png'))
        Image.fromarray((np.clip(day.cloud, 0, 1) * 255).astype(np.uint8)).save(
            os.path.join(args.preview, 'mask_clouds.png'))
    for name in (args.only,) if args.only else ORDER:
        pixels = render(day, name)
        image = Image.fromarray(pixels)
        path = output_path(name)
        image.save(path, 'WEBP', quality=QUALITY, method=6)
        print('%s: %dx%d' % (os.path.relpath(path, ROOT), image.width, image.height))
        if args.preview:
            image.save(os.path.join(args.preview, name + '.png'))
    return 0


if __name__ == '__main__':
    sys.exit(main())
