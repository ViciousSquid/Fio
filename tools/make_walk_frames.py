"""Make the soldiers' walk frames from their idle pictures.

Every idle picture (assets/sprites/monsters/human[/variant1]/idle_1..8.png)
draws one leg whole and the other half hidden behind it. The whole leg is cut
out at the hip and the knee and posed as both legs of a four-frame walk; the
body above the hips is the picture's own, bobbing with the step.

A soldier shooting as it walks (shoot_walk_<frame>_<view>.png) is its shooting
picture on the same legs, laid where that picture has them.

    python tools/make_walk_frames.py            # writes walk_<frame>_<view>.png
    python tools/make_walk_frames.py --out DIR  # somewhere else

frame 1..4 is once through the cycle (left foot forward, passing, right foot
forward, passing); view 1..8 is as the idle pictures'.
"""
import argparse
import math
import multiprocessing
import os

import numpy as np
from PIL import Image

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                    'assets', 'sprites', 'monsters', 'human')
SOLDIERS = ('', 'variant1')
FRAMES = 4

# Per view: the whole leg's edge towards the other leg, as (x, y) points down
# the picture; which side of it the whole leg is on; its hip, knee and ankle;
# the other leg's hip x; whether that leg is this one mirrored (seen from the
# front or back); `hand`: the hands hang down to a row, beyond an x.
LEGS = {
    '': {
        1: dict(cut=[(119, 200), (121, 250), (121, 325), (112, 384)], side=1,
                hip=(146, 218), knee=(144, 262), ankle=(142, 336), other=104, mirror=True),
        2: dict(cut=[(202, 212), (196, 234), (174, 262), (174, 384)], side=-1,
                hip=(158, 214), knee=(146, 264), ankle=(150, 336), other=142, mirror=False),
        3: dict(cut=[(230, 205), (220, 234), (195, 264), (193, 384)], side=-1,
                hip=(180, 214), knee=(160, 268), ankle=(168, 336), other=182, mirror=False),
        4: dict(cut=[(202, 212), (194, 236), (178, 264), (178, 384)], side=-1,
                hip=(158, 218), knee=(150, 270), ankle=(158, 336), other=176, mirror=False),
        5: dict(cut=[(126, 200), (127, 384)], side=-1,
                hip=(102, 216), knee=(101, 268), ankle=(101, 336), other=150, mirror=True),
        6: dict(cut=[(76, 212), (88, 236), (107, 264), (109, 384)], side=1,
                hip=(134, 216), knee=(134, 272), ankle=(126, 336), other=112, mirror=False),
        7: dict(cut=[(44, 205), (54, 234), (66, 262), (72, 384)], side=1,
                hip=(82, 214), knee=(98, 268), ankle=(92, 336), other=80, mirror=False),
        8: dict(cut=[(60, 212), (72, 234), (94, 262), (92, 384)], side=1,
                hip=(112, 214), knee=(126, 264), ankle=(122, 336), other=126, mirror=False),
    },
    'variant1': {
        1: dict(cut=[(123, 200), (126, 384)], side=1, hand=(128, 234),
                hip=(154, 222), knee=(152, 274), ankle=(152, 336), other=98, mirror=True),
        2: dict(cut=[(190, 212), (184, 240), (165, 268), (164, 384)], side=-1, hand=(90, 236),
                hip=(140, 216), knee=(126, 272), ankle=(132, 336), other=112, mirror=False),
        3: dict(cut=[(222, 210), (208, 240), (191, 268), (190, 384)], side=-1, hand=(114, 226),
                hip=(172, 220), knee=(152, 274), ankle=(162, 336), other=176, mirror=False),
        4: dict(cut=[(208, 212), (198, 245), (181, 275), (181, 384)], side=-1,
                hip=(156, 222), knee=(150, 280), ankle=(156, 336), other=176, mirror=False),
        5: dict(cut=[(136, 200), (137, 384)], side=-1,
                hip=(108, 222), knee=(108, 276), ankle=(110, 336), other=162, mirror=True),
        6: dict(cut=[(58, 212), (70, 245), (88, 275), (90, 384)], side=1,
                hip=(118, 222), knee=(116, 280), ankle=(112, 336), other=92, mirror=False),
        7: dict(cut=[(34, 210), (42, 245), (54, 280), (62, 384)], side=1, hand=(126, 232),
                hip=(80, 220), knee=(94, 276), ankle=(88, 336), other=76, mirror=False),
        8: dict(cut=[(127, 200), (129, 384)], side=1,
                hip=(158, 222), knee=(156, 274), ankle=(156, 336), other=102, mirror=False),
    },
}

TOP = 212           # where a leg's own picture starts, under the body
HIP = 226           # the body keeps what is above this row
STRIDE = 26.0       # how far a foot goes forward and back of the hip
LIFT = 20.0         # how high it comes up as it passes
BOB = 4             # how much the body rises as the legs pass
DEPTH = 0.34        # how much lower on the picture a nearer foot is
SCALE = 4           # the art's own pixels, in picture pixels


def load(path):
    a = np.asarray(Image.open(path).convert('RGBA'), dtype=np.float64) / 255.0
    a = a.copy()
    a[..., :3] *= a[..., 3:]
    return a


def over(top, under):
    return top + under * (1.0 - top[..., 3:])


def sample(img, x, y):
    """Bilinear, clear outside."""
    h, w = img.shape[:2]
    x0, y0 = np.floor(x).astype(int), np.floor(y).astype(int)
    fx, fy = (x - x0)[..., None], (y - y0)[..., None]

    def at(ix, iy):
        ok = (ix >= 0) & (iy >= 0) & (ix < w) & (iy < h)
        return img[np.clip(iy, 0, h - 1), np.clip(ix, 0, w - 1)] * ok[..., None]
    return ((at(x0, y0) * (1 - fx) + at(x0 + 1, y0) * fx) * (1 - fy)
            + (at(x0, y0 + 1) * (1 - fx) + at(x0 + 1, y0 + 1) * fx) * fy)


def bone(img, a, b, a2, b2):
    """`img` with the segment a-b laid along a2-b2, its width kept."""
    a, b, a2, b2 = (np.array(p, dtype=float) for p in (a, b, a2, b2))
    u, v = b - a, b2 - a2
    lu, lv = np.hypot(*u), max(np.hypot(*v), 1.0)
    u, v = u / lu, v / lv
    yy, xx = np.mgrid[0:img.shape[0], 0:img.shape[1]].astype(float)
    dx, dy = xx - a2[0], yy - a2[1]
    along = (dx * v[0] + dy * v[1]) * lu / lv
    across = -dx * v[1] + dy * v[0]
    return sample(img, a[0] + along * u[0] - across * u[1], a[1] + along * u[1] + across * u[0])


def hands(img, leg):
    """Where the hands hang below the hips."""
    h, w = img.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w]
    x, y = leg.get('hand', (0, 0))
    outside = xx < x if x < leg['hip'][0] else xx > x
    return outside & (yy < y)


def cut_leg(img, leg):
    """The picture's whole leg alone, from a little above the hip."""
    h, w = img.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w]
    px, py = zip(*leg['cut'])
    edge = np.interp(np.arange(h), py, px)[:, None]
    keep = (xx >= edge) if leg['side'] > 0 else (xx <= edge)
    keep &= yy >= TOP
    if 'hand' in leg:
        keep &= ~hands(img, leg)
    return img * keep[..., None]


def pixels(img):
    """As coarse as the art it is made of."""
    h, w = img.shape[:2]
    small = img.reshape(h // SCALE, SCALE, w // SCALE, SCALE, 4).mean(axis=(1, 3))
    small[small[..., 3] < 0.45] = 0.0
    solid = small[..., 3] > 0
    small[solid] /= small[solid][:, 3:]
    return small.repeat(SCALE, 0).repeat(SCALE, 1)


def pose(img, leg, view, phase, which):
    """One leg (`which` 0 the drawn one, 1 the other) at `phase` of its cycle:
    (depth towards the viewer, picture)."""
    turn = (view - 1) * math.pi / 4          # 0 seen from the front
    sideways, facing = -math.sin(turn), math.cos(turn)
    ahead = STRIDE * math.sin(phase)
    lift = LIFT * max(0.0, math.cos(phase))
    hip, knee, ankle = (np.array(p, dtype=float) for p in (leg['hip'], leg['knee'], leg['ankle']))
    if which and leg['mirror']:
        img = img[:, ::-1]
        hip, knee, ankle = (np.array([img.shape[1] - 1 - p[0], p[1]]) for p in (hip, knee, ankle))
    hip2 = hip.copy()
    if which:
        hip2[0] = leg['other']
    lean = STRIDE * 0.32
    heel = 9.0 * max(0.0, -math.sin(phase))    # the foot behind, on its toes
    knee2 = hip2 + [
        (ahead * 0.5 + lift * 0.55 + lean * 0.4 + heel * 0.6) * sideways,
        knee[1] - hip[1] - lift * 0.35 + ahead * 0.4 * DEPTH * facing]
    ankle2 = hip2 + [
        ahead * sideways,
        ankle[1] - hip[1] - lift - heel + ahead * DEPTH * facing]
    if leg['mirror']:                        # seen end on: the leg's own slant
        knee2[0], ankle2[0] = hip2[0] + knee[0] - hip[0], hip2[0] + ankle[0] - hip[0]
    yy = np.arange(img.shape[0])[:, None, None]
    thigh = bone(img * (yy <= knee[1] + 5), hip, knee, hip2, knee2)
    shin = bone(img * (yy > knee[1] - 5), knee, ankle, knee2, ankle2)
    out = over(shin, thigh)
    # The drawn leg is on the viewer's side of the body.
    beside = 0.0 if leg['mirror'] else (-14.0 if which else 14.0)
    depth = ahead * facing + beside
    shade = 0.58 + 0.42 / (1.0 + math.exp(-depth / 5.0))
    out[..., :3] *= shade
    return depth, out


def inside(img):
    """Where a leg may show: at the hips no wider than the picture's own
    outline, lower down as far out as it swings."""
    h, w = img.shape[:2]
    xx = np.arange(w)
    ok = np.ones((h, w), dtype=bool)
    for y in range(TOP, HIP + 44):
        solid = np.flatnonzero(img[y, :, 3] > 0.5)
        if len(solid):
            room = max(-4.0, (y - HIP - 10) * 0.6)
            ok[y] = (xx >= solid[0] - room) & (xx <= solid[-1] + room)
    return ok


def frame(img, leg, view, n):
    phase = math.pi / 2 + n * math.pi / 2
    whole = cut_leg(img, leg)
    legs = [pose(whole, leg, view, phase + which * math.pi, which) for which in (0, 1)]
    legs.sort(key=lambda p: p[0])
    out = over(legs[1][1], legs[0][1])
    out = pixels(out * inside(img)[..., None])
    body = img * ((np.arange(img.shape[0])[:, None] < HIP) | hands(img, leg))[..., None]
    if n % 2:
        body = np.roll(body, -BOB, axis=0)
        body[-BOB:] = 0
    return over(body, out)


def legs_of(img):
    """The trousers and boots, for finding them in another picture."""
    out = img[::2, ::2].copy()
    out[:(HIP + 14) // 2] = 0
    return out


def laid(img, size, dx, dy, step=1):
    """`img` at `size` about its feet's middle, moved by (dx, dy)."""
    h, w = img.shape[:2]
    cx, cy = w / 2, 364 / step
    yy, xx = np.mgrid[0:h, 0:w].astype(float)
    return sample(img, (xx - cx - dx / step) / size + cx, (yy - cy - dy / step) / size + cy)


def where_legs_are(idle, shoot):
    """(size, dx, dy) laying the idle picture's legs on the shooting one's."""
    a, b = legs_of(idle), shoot[::2, ::2]
    best = (1e18, None)
    tried = [(s, dx, dy) for s in (0.90, 0.95, 1.0, 1.05) for dx in range(-48, 49, 8) for dy in (-8, 0, 8)]
    for near in (None, (0.025, 4, 4), (0.0125, 2, 2)):
        if near:
            s, x, y = best[1]
            tried = [(s + i * near[0], x + j * near[1], y + k * near[2])
                     for i in (-1, 0, 1) for j in (-1, 0, 1) for k in (-1, 0, 1)]
        for t in tried:
            moved = laid(a, *t, step=2)
            row = int((HIP + 24 - 364) * t[0] + 364 + t[2]) // 2
            off = np.abs(moved[row:] - b[row:]).sum()
            if off < best[0]:
                best = (off, t)
    return best[1]


def shooting(img, place, walk, leg, n):
    """The shooting picture on walk frame `n`'s legs, laid at `place`."""
    size, dx, dy = place
    waist = (HIP - 364) * size + 364 + dy
    under = walk * ((np.arange(walk.shape[0])[:, None] >= HIP - 14) & ~hands(walk, leg))[..., None]
    under = pixels(laid(under, size, dx, dy))
    h, w = img.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w]
    x, y = leg.get('hand', (0, 0))
    x, y = (x - w / 2) * size + w / 2 + dx, (y - 364) * size + 364 + dy
    held = ((xx < x) if leg.get('hand', (0, 0))[0] < leg['hip'][0] else (xx > x)) & (yy < y)
    body = img * ((yy < waist) | held)[..., None]
    if n % 2:
        # (What it uncovers, its own picture fills.)
        under = over(under, body)
        body = np.roll(body, -BOB, axis=0)
        body[-BOB:] = 0
    return over(body, under)


def save(img, path):
    a = img[..., 3:]
    rgb = np.where(a > 0, img[..., :3] / np.maximum(a, 1e-6), 0.0)
    out = np.concatenate([rgb, a], axis=2)
    Image.fromarray((out.clip(0, 1) * 255 + 0.5).astype(np.uint8)).save(path, optimize=True)


def make(job):
    out, soldier, view = job
    leg = LEGS[soldier][view]
    img = load(os.path.join(ROOT, soldier, f'idle_{view}.png'))
    shoot = load(os.path.join(ROOT, soldier, f'shoot_{view}.png'))
    place = where_legs_are(img, shoot)
    for n in range(FRAMES):
        walk = frame(img, leg, view, n)
        save(walk, os.path.join(out, soldier, f'walk_{n + 1}_{view}.png'))
        save(shooting(shoot, place, walk, leg, n), os.path.join(out, soldier, f'shoot_walk_{n + 1}_{view}.png'))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('--out', default=ROOT)
    out = ap.parse_args().out
    for soldier in SOLDIERS:
        os.makedirs(os.path.join(out, soldier), exist_ok=True)
    with multiprocessing.Pool() as pool:
        pool.map(make, [(out, s, view) for s in SOLDIERS for view in LEGS[s]])


if __name__ == '__main__':
    main()
