"""Draw the monsters as the Overhead camera sees them, from straight above.

``top_idle``, ``top_walk_1..4``, ``top_shoot``, ``top_shoot_walk_1..4`` and
``top_dead`` ``.png`` in
each soldier's folder under ``assets/sprites/monsters`` (a flying monster has
no legs, so no walk), 128 x 128, facing up as ``topdown/player1.png`` does.

Each is a little figure of balls and tapered limbs, lit from the upper left,
seen from above at the size it is drawn, in the colours of the monster's own
pictures.

    python tools/make_overhead_sprites.py
"""

from __future__ import annotations

import os

import numpy as np
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FOLDER = os.path.join(ROOT, 'assets', 'sprites', 'monsters')
SIZE = 128
#: Samples a pixel, each way.
FINE = 4

SKIN = (196, 132, 92)
GREY = (74, 74, 80)
GUN = (58, 58, 64)
BLOOD = (128, 10, 8)
FLASH = (255, 214, 96)


class Figure:
    """A height field of coloured solids seen from above (y down the image)."""

    def __init__(self, seed):
        n = SIZE * FINE
        at = (np.arange(n) + 0.5) / FINE - SIZE / 2
        self.x, self.y = np.meshgrid(at, at)
        self.z = np.full((n, n), -np.inf)
        self.rgb = np.zeros((n, n, 3))
        self.glow = np.zeros((n, n), bool)
        rng = np.random.default_rng(seed)
        coarse = rng.random((SIZE, SIZE))
        self.grain = np.kron(coarse, np.ones((FINE, FINE)))
        self.rng = rng

    def _put(self, z, rgb, glow=False):
        over = z > self.z
        self.z[over] = z[over]
        self.rgb[over] = np.broadcast_to(np.asarray(rgb, float), self.rgb.shape)[over]
        self.glow[over] = glow

    def ball(self, at, radii, rgb, turn=0.0, lumps=None, glow=False):
        c, s = np.cos(turn), np.sin(turn)
        dx, dy = self.x - at[0], self.y - at[1]
        u, v = (dx * c + dy * s) / radii[0], (-dx * s + dy * c) / radii[1]
        d = 1.0 - u * u - v * v
        z = np.where(d > 0, at[2] + radii[2] * np.sqrt(np.maximum(d, 0)), -np.inf)
        if lumps is not None:
            z = z + lumps
        self._put(z, rgb, glow)

    def limb(self, a, b, ra, rb, rgb, glow=False):
        """A tapered limb from `a` to `b`."""
        a, b = np.asarray(a, float), np.asarray(b, float)
        run = b[:2] - a[:2]
        t = ((self.x - a[0]) * run[0] + (self.y - a[1]) * run[1]) / max(run @ run, 1e-6)
        t = np.clip(t, 0, 1)
        r = ra + (rb - ra) * t
        d2 = (self.x - a[0] - run[0] * t) ** 2 + (self.y - a[1] - run[1] * t) ** 2
        z = np.where(d2 < r * r, a[2] + (b[2] - a[2]) * t + np.sqrt(np.maximum(r * r - d2, 0)), -np.inf)
        self._put(z, rgb, glow)

    def stain(self, where, rgb, strength):
        """`rgb` over what is drawn at `where`."""
        k = (where & np.isfinite(self.z))[..., None] * strength
        self.rgb = self.rgb * (1 - k) + np.asarray(rgb, float) * k

    def spots(self, count, box, radius, rgb, strength=0.85):
        """Splashes at random in `box` (x0, y0, x1, y1)."""
        for _ in range(count):
            x, y = self.rng.uniform(box[0], box[2]), self.rng.uniform(box[1], box[3])
            r = radius * self.rng.uniform(0.5, 1.2)
            edge = r * (0.7 + 0.6 * self.grain)
            self.stain((self.x - x) ** 2 + (self.y - y) ** 2 < edge ** 2, rgb, strength)

    def picture(self):
        solid = np.isfinite(self.z)
        z = np.where(solid, self.z, 0.0)
        gy, gx = np.gradient(z, 1.0 / FINE)
        n = np.stack([-gx, -gy, np.ones_like(z)], -1)
        n /= np.linalg.norm(n, axis=-1, keepdims=True)
        light = np.array([-0.45, -0.55, 0.70])
        light /= np.linalg.norm(light)
        lit = 0.34 + 0.86 * np.clip(n @ light, 0, 1)
        # Under something higher: darker.
        shade = np.zeros_like(z)
        for r in (3, 7):
            for dx, dy in ((r, 0), (-r, 0), (0, r), (0, -r)):
                high = np.roll(z, (dy * FINE, dx * FINE), (0, 1)) - z
                shade += np.clip(high / 14.0, 0, 1) / 8
        lit = lit * (1 - 0.62 * shade) * (0.90 + 0.20 * self.grain)
        # A few flat tones, as the painted ones have.
        lit = np.round(lit * 9) / 9
        rgb = np.where(self.glow[..., None], self.rgb, self.rgb * lit[..., None])
        n = SIZE
        fold = lambda a: a.reshape(n, FINE, n, FINE, -1).mean((1, 3))
        cover = fold(solid.astype(float)[..., None])
        colour = fold(rgb * solid[..., None]) / np.maximum(cover, 1e-6)
        inside = cover[..., 0] >= 0.5
        # The dark outline.
        pad = np.pad(inside, 1)
        rim = inside & ~(pad[:-2, 1:-1] & pad[2:, 1:-1] & pad[1:-1, :-2] & pad[1:-1, 2:])
        glows = fold(self.glow.astype(float)[..., None])[..., 0] > 0.5
        colour[rim & ~glows] *= 0.35
        out = np.zeros((n, n, 4), np.uint8)
        out[..., :3] = np.clip(colour, 0, 255)
        out[..., 3] = inside * 255
        return Image.fromarray(out, 'RGBA')


SOLDIERS = {
    'human': dict(shirt=(46, 138, 44), trousers=(40, 116, 38), boots=(134, 122, 92), glove=SKIN, arm=SKIN,
                  helmet=(150, 136, 104), pack=(126, 116, 84)),
    'human/variant1': dict(shirt=(62, 62, 68), trousers=(58, 58, 64), boots=(48, 48, 54), glove=(168, 22, 18),
                           arm=SKIN, helmet=None, pack=None),
}


def soldier(look, pose, seed):
    f = Figure(seed)
    if pose == 'dead':
        return fallen(f, look)
    # How far each leg is ahead: a step, passing, the other step, passing.
    step = {'walk_1': 1.0, 'walk_2': 0.28, 'walk_3': -1.0, 'walk_4': -0.28}.get(pose.removeprefix('shoot_'), 0.0)
    for side in (-1, 1):
        s = step * side
        hip, foot = (side * 14, 6, 14), (side * 13, 4 - 37 * s, 7 - 3 * abs(s))
        f.limb(hip, foot, 12, 10, look['trousers'])
        f.limb((foot[0], foot[1] + 3, foot[2]), (foot[0], foot[1] - 11, foot[2] - 1), 9.5, 8, look['boots'])
    sway = 3.0 * step
    # The body: chest, shoulders, what is on its back.
    f.ball((0, 5, 34), (35, 18, 17), look['shirt'], turn=0.05 * step)
    f.ball((0, 14, 32), (24, 13, 15), look['shirt'])
    if look['pack']:
        f.ball((-9, 20, 41), (10, 12, 12), look['pack'])
        f.ball((9, 20, 41), (10, 12, 12), look['pack'])
        f.limb((-17, -6, 47), (-15, 14, 48), 3, 3, look['pack'])
        f.limb((17, -6, 47), (15, 14, 48), 3, 3, look['pack'])
    else:
        f.limb((-15, 22, 38), (15, 22, 38), 3.5, 3.5, (140, 118, 58))
        f.spots(5, (-22, 4, 20, 24), 6, BLOOD)
    if pose.startswith('shoot'):
        gun = ((8, -14, 40), (4, -56, 40))
        hands = ((9, -24, 42), (2, -40, 42))
        elbows = ((40, -10, 38), (-33, -22, 38))
    else:
        gun = ((27, -14 + sway, 37), (-24, -37 + sway, 38))
        hands = ((21, -19 + sway, 41), (-9, -31 + sway, 41))
        elbows = ((45, -8 + sway, 36), (-41, -14 + sway, 36))
    f.limb(*gun, 5.5, 3, GUN)
    mid = [(a + 2 * b) / 3 for a, b in zip(*gun)]
    f.limb(gun[0], mid, 6.5, 5, (72, 62, 54))
    for side, hand, elbow in ((1, hands[0], elbows[0]), (-1, hands[1], elbows[1])):
        shoulder = (side * 35, 2 + side * sway * 0.5, 38)
        f.limb(shoulder, elbow, 11, 9, look['arm'])
        f.ball(shoulder, (14, 14, 14), look['shirt'])
        f.limb(elbow, hand, 9, 7, look['arm'])
        f.ball((*hand[:2], hand[2] + 1), (8, 8, 8), look['glove'])
    if look['helmet']:
        f.ball((0, -3, 53), (17.5, 19, 17), look['helmet'])
        f.limb((-9, -17, 56), (9, -17, 56), 4.5, 4.5, (66, 82, 92))
        f.limb((0, -9, 66), (0, 11, 65), 4, 4, tuple(int(v * 0.86) for v in look['helmet']))
        f.ball((-17, 0, 52), (5, 8, 8), look['pack'])
        f.ball((17, 0, 52), (5, 8, 8), look['pack'])
    else:
        f.ball((-15.5, -2, 52), (4, 5, 5), SKIN)
        f.ball((15.5, -2, 52), (4, 5, 5), SKIN)
        f.ball((0, -3, 53), (15.5, 18, 17), (212, 146, 104))
        f.ball((0, -19, 52), (4, 5, 6), SKIN)
        f.spots(3, (-9, -16, 9, 6), 3.4, BLOOD, 0.7)
        f.spots(7, (-46, -20, 46, 0), 3.5, BLOOD, 0.8)
    if pose.startswith('shoot'):
        f.ball((4, -59, 41), (6, 5, 5), FLASH, glow=True)
        f.ball((4, -59, 47), (3, 4, 3), (255, 248, 214), glow=True)
    return f.picture()


def pool(f, wide):
    """A flat pool of blood, ragged at the edge."""
    turn = np.arctan2(f.y, f.x)
    edge = 1 + 0.10 * np.sin(3 * turn + 1) + 0.08 * np.sin(7 * turn) + 0.05 * np.sin(13 * turn + 2)
    r = np.hypot(f.x / wide[0], f.y / wide[1])
    f._put(np.where(r < edge, -6.0 + 1.5 * np.sqrt(np.clip(edge - r, 0, 1)), -np.inf), BLOOD)


def fallen(f, look):
    """On its back, arms and legs thrown out."""
    pool(f, (44, 50))
    for side in (-1, 1):
        knee = (side * 20, 34, 6)
        f.limb((side * 11, 14, 10), knee, 11, 9, look['trousers'])
        f.limb(knee, (side * (25 if side < 0 else 14), 51, 6), 9, 8, look['boots'])
        elbow = (side * 42, (-14 if side < 0 else 2), 7)
        f.limb((side * 24, -16, 12), elbow, 10, 8, look['arm'])
        f.limb(elbow, (side * (50 if side < 0 else 40), (-32 if side < 0 else 20), 6), 8, 6, look['arm'])
        f.ball((side * (50 if side < 0 else 40), (-33 if side < 0 else 22), 6), (7, 7, 7), look['glove'])
    f.ball((0, 0, 8), (27, 25, 14), look['shirt'])
    f.limb((-18, 16, 12), (18, 16, 12), 5, 5, (140, 118, 58))
    f.ball((0, -37, 9), (14, 16, 13), look['helmet'] or (212, 146, 104))
    if look['helmet']:
        f.limb((-7, -40, 16), (7, -40, 16), 6, 6, (66, 82, 92))
    f.limb((34, 38, 0), (52, -4, 0), 4, 3, GUN)
    f.spots(9, (-20, -18, 20, 18), 6, BLOOD, 0.9)
    f.spots(5, (-34, -44, 34, 44), 4, BLOOD, 0.9)
    return f.picture()


FLYERS = {
    'flying': dict(body=(208, 18, 16), lip=(206, 122, 116), eye=(56, 170, 40)),
    'flying/variant1': dict(body=(38, 52, 190), lip=(120, 128, 206), eye=(160, 164, 40)),
}
HORN = (176, 176, 182)


def flyer(look, pose, seed):
    f = Figure(seed)
    dead = pose == 'dead'
    flat = 0.35 if dead else 1.0
    if dead:
        pool(f, (55, 52))
    # Warts: the nearest of scattered bumps.
    lumps = np.zeros_like(f.x)
    for i in range(90):
        r, a = 48 * np.sqrt((i + 0.5) / 90), i * 2.39996
        d = np.hypot(f.x - r * np.cos(a), f.y - r * np.sin(a)) / 7.4
        lumps = np.maximum(lumps, 3.4 * np.sqrt(np.clip(1 - d * d, 0, 1)))
    # The jaw in front, under the brow: lips and teeth.
    open_ = 5 if pose == 'shoot' else 0
    if not dead:
        f.ball((0, -35 - open_, 22), (31, 17, 14), look['lip'])
        for x in (-24, -15, -5, 5, 15, 24):
            y = -50 - open_ + abs(x) * 0.42
            f.limb((x, y + 5, 26), (x, y - 3, 22), 3, 1, (222, 214, 196))
    f.ball((0, 4, 30 * flat), (46, 45, 38 * flat), look['body'], lumps=lumps)
    if not dead:
        f.ball((0, -31, 46), (10, 8, 9), (228, 226, 204))
        f.ball((0, -35, 50), (5.5, 5, 6), look['eye'])
        f.ball((0, -37, 54), (2.4, 2.4, 3), (10, 14, 8))
        if pose == 'shoot':
            f.ball((0, -52, 30), (10, 8, 8), (120, 255, 96), glow=True)
            f.ball((0, -53, 38), (5, 4, 4), (232, 255, 220), glow=True)
    for side in (-1, 1):
        for root, bend, tip, r in (
            ((24, -18, 58), (36, -26, 72), (34, -42, 84), 7.5),
            ((36, 4, 50), (50, -2, 58), (57, -13, 64), 6.0),
            ((22, 22, 56), (31, 33, 68), (30, 46, 74), 6.0),
        ):
            k = [(side * p[0], p[1], p[2] * (0.5 if dead else 1)) for p in (root, bend, tip)]
            f.limb(k[0], k[1], r, r * 0.7, HORN)
            f.limb(k[1], k[2], r * 0.7, 1.2, (206, 206, 212))
    if dead:
        f.spots(16, (-40, -36, 40, 40), 8, BLOOD, 0.8)
    return f.picture()


def main():
    for seed, (name, look) in enumerate(SOLDIERS.items()):
        for pose in ('idle', 'walk_1', 'walk_2', 'walk_3', 'walk_4', 'shoot', 'dead',
                     'shoot_walk_1', 'shoot_walk_2', 'shoot_walk_3', 'shoot_walk_4'):
            soldier(look, pose, seed).save(os.path.join(FOLDER, name, f'top_{pose}.png'), optimize=True)
    for seed, (name, look) in enumerate(FLYERS.items(), 10):
        for pose in ('idle', 'shoot', 'dead'):
            flyer(look, pose, seed).save(os.path.join(FOLDER, name, f'top_{pose}.png'), optimize=True)


if __name__ == '__main__':
    main()
