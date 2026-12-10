#!/usr/bin/env python3
"""Write ``maps/Projector_Test.json``: an overhead projector in a dark room,
two ways, side by side, to choose between.

Two identical 1970s meeting rooms -- walnut panelling, orange carpet, a
perforated ceiling, a long table with a projector at its end and a screen
on the far wall -- with every light off but the projector's:

* **Room A** (west): the screen glows by itself. Its picture
  (``1970s/ohp_screen.png``) is emissive; the projector's light is only the
  glow of its stage and lens.
* **Room B** (east): the screen is plain paint (``1970s/ohp_screen_lit.png``)
  and the projector lights it: a shadow-casting light at the lens whose
  cookie (``1970s/cookies/ohp_beam_pz.png``) lets light out only through
  the projected square, so the picture is lit, and so is anyone who stands
  in the beam, casting a shadow on the slide.

In both, a faint warm fill in front of the screen stands for the light the
screen throws back into the room. The geometry (throw, lens height, tilt,
keystone) is tools/ohp_slides.py's, shared with the boardroom.

    python3 tools/make_projector_test_map.py
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import make_office_floor as rooms  # noqa: E402
import ohp_slides as ohp  # noqa: E402

OUT = os.path.join(ROOT, 'maps', 'Projector_Test.json')
T70 = '1970s/'
FLOOR = 16.0
CEILING = 196.0
WALL = 32.0
#: Each room's inside: x from its centre +-HALF_W, z 0..DEPTH; the screen
#: wall's inner face is z DEPTH.
HALF_W, DEPTH = 170.0, 476.0          # 10 x 7 ceiling grid cells (2' x 4')
ROOMS = {'A': -210.0, 'B': 210.0}
#: The suspended ceiling's grid: a repeat is 4' (two 2' x 4' tiles).
GRID = 68.0
TILE_W = GRID / 2.0
#: The picture's face stands SCREEN_OFF in front of the wall.
SCREEN_Z = DEPTH - ohp.SCREEN_OFF
LENS_Z = SCREEN_Z - ohp.THROW


def _box(name, lo, hi, tex, per=64.0, **extra):
    return rooms.brush(name, lo, hi, tex, uv_scale=rooms.box_tiling(lo, hi, per), **extra)


def room(key, cx):
    """The shell, the screen and a placeholder projector of room *key*."""
    x0, x1 = cx - HALF_W, cx + HALF_W
    p = 'PT_%s_' % key
    walnut, carpet = T70 + 'walnut_panel.png', T70 + 'carpet_orange.png'
    ceiling = T70 + 'ceiling_suspended.png'
    out = [
        _box(p + 'Floor', (x0 - WALL, 0.0, -WALL), (x1 + WALL, FLOOR, DEPTH + WALL),
             {'top': carpet}, per=96.0),
        # The suspended ceiling over the room's inside only, so its T-bar
        # grid starts at the walls: GRID (4') a repeat, two 2' x 4' tiles.
        _box(p + 'Ceiling', (x0, CEILING, 0.0), (x1, CEILING + 16.0, DEPTH),
             {'down': ceiling}, per=GRID),
        _box(p + 'Wall_S', (x0, FLOOR, -WALL), (x1, CEILING, 0.0), {'north': walnut}, per=128.0),
        _box(p + 'Wall_N', (x0, FLOOR, DEPTH), (x1, CEILING, DEPTH + WALL), {'south': walnut},
             per=128.0),
        _box(p + 'Wall_W', (x0 - WALL, FLOOR, -WALL), (x0, CEILING, DEPTH + WALL),
             {'east': walnut}, per=128.0),
        _box(p + 'Wall_E', (x1, FLOOR, -WALL), (x1 + WALL, CEILING, DEPTH + WALL),
             {'west': walnut}, per=128.0),
    ]
    for b in out:
        if b['name'].endswith(('Wall_W', 'Wall_E')):
            b['uv_angle'] = {'east': 90.0, 'west': 90.0}     # boards stand upright
    # The screen: a white fabric surround on the wall, the picture on it.
    sx0, sx1, sy0, sy1 = ohp.screen_rect()
    lo_y = FLOOR + sy0
    out.append(_box(p + 'Screen_Fabric', (cx + sx0 - 10.0, lo_y - 8.0, SCREEN_Z + 1.0),
                    (cx + sx1 + 10.0, FLOOR + sy1 + 8.0, DEPTH), T70 + 'laminate_white.png'))
    picture = T70 + ('ohp_screen.png' if key == 'A' else 'ohp_screen_lit.png')
    pic = rooms.brush(p + 'Screen_Picture', (cx + sx0, lo_y, SCREEN_Z),
                      (cx + sx1, FLOOR + sy1, SCREEN_Z + 1.0),
                      {f: T70 + 'laminate_white.png' for f in rooms.FACES})
    pic['textures']['south'] = picture
    # A south face's U runs along +x, the viewer's left: flipped to read.
    pic['uv_scale'] = {'south': [-1.0, 1.0]}
    out.append(pic)
    # The roller case above it.
    out.append(_box(p + 'Screen_Roller', (cx + sx0 - 14.0, FLOOR + sy1 + 8.0, SCREEN_Z - 4.0),
                    (cx + sx1 + 14.0, FLOOR + sy1 + 16.0, DEPTH), T70 + 'aluminium_satin.png',
                    per=32.0))
    # Two 2' x 4' troffers, each in a grid cell, their prismatic lenses
    # dark (the lights are off for the show), in aluminium frames.
    for k, (ix, iz) in enumerate(((3, 2), (6, 4))):
        lx0, lz0 = x0 + ix * TILE_W, iz * GRID
        out.append(_box(p + 'Troffer_%d' % k, (lx0, CEILING - 0.6, lz0),
                        (lx0 + TILE_W, CEILING, lz0 + GRID),
                        {'down': T70 + 'prismatic_lens_off.png'}, per=16.0))
        for j, (a, b, c, d) in enumerate(((0, 1.2, 0, GRID), (TILE_W - 1.2, TILE_W, 0, GRID),
                                          (0, TILE_W, 0, 1.2), (0, TILE_W, GRID - 1.2, GRID))):
            out.append(_box(p + 'Troffer_%d_Frame_%d' % (k, j),
                            (lx0 + a, CEILING - 1.0, lz0 + c), (lx0 + b, CEILING, lz0 + d),
                            T70 + 'aluminium_satin.png', per=16.0))
    out += projector(p, cx)
    out.append(beam(p + 'Beam_Haze', cx))
    return out




def stage(name, lo, hi):
    b = rooms.brush(name, lo, hi, T70 + 'aluminium_satin.png')
    b['textures']['top'] = T70 + 'ohp_sheet.png'
    return b


def projector(p, cx):
    """A stand-in overhead projector (until the model): a grey base with
    its glowing stage on a trolley, a post and arm, the head over the stage
    with its lens at the shared lens point, aimed at the screen."""
    grey = T70 + 'aluminium_satin.png'
    lens_y = FLOOR + ohp.LENS_Y
    z = LENS_Z
    top = lens_y - 34.0                          # the trolley's top
    out = [
        _box(p + 'Trolley', (cx - 26.0, top - 2.0, z - 40.0), (cx + 26.0, top, z + 6.0),
             T70 + 'walnut_panel.png', per=48.0),
        _box(p + 'Trolley_Leg', (cx - 2.0, FLOOR, z - 19.0), (cx + 2.0, top - 2.0, z - 15.0), grey),
        _box(p + 'OHP_Base', (cx - 11.0, top, z - 28.0), (cx + 11.0, top + 15.0, z - 6.0), grey,
             per=24.0),
        _box(p + 'OHP_Post', (cx + 9.0, top + 15.0, z - 10.0), (cx + 11.0, lens_y + 6.0, z - 8.0),
             T70 + 'bronze_anodised.png'),
        _box(p + 'OHP_Arm', (cx - 1.0, lens_y + 4.0, z - 10.0), (cx + 11.0, lens_y + 6.0, z - 8.0),
             T70 + 'bronze_anodised.png'),
        _box(p + 'OHP_Head', (cx - 4.0, lens_y - 4.0, z - 8.0), (cx + 4.0, lens_y + 4.0, z - 1.0),
             grey, per=8.0),
        # The glass with the transparency on it, its top towards the room,
        # away from the screen.
        stage(p + 'OHP_Stage', (cx - 8.5, top + 15.0, z - 25.5), (cx + 8.5, top + 15.3, z - 8.5)),
        rooms.brush(p + 'OHP_Lens', (cx - 2.5, lens_y - 2.5, z - 1.0),
                    (cx + 2.5, lens_y + 2.5, z - 0.6), shader='Glow',
                    colour=[1.0, 0.97, 0.9], glow_intensity=3.0),
    ]
    return out


def beam(name, cx, density=0.55):
    """The beam in the air: a fog brush cut to the projection's frustum,
    from just before the lens to the screen, warm white and thin, its noise
    drifting like dust in the light. (Fog is not lit by lamps, so this is
    the beam drawn, not the light's: it marks where the light goes.)"""
    import numpy as np
    from engine.brush_geometry import clip_brush
    lens = np.array([cx, FLOOR + ohp.LENS_Y, LENS_Z])
    quad = [np.array([cx + x, FLOOR + y, SCREEN_Z - 0.5]) for x, y in ohp.picture_quad()]
    xs = [q[0] for q in quad] + [lens[0]]
    ys = [q[1] for q in quad] + [lens[1]]
    b = rooms.brush(name, (min(xs), min(ys), lens[2] + 4.0), (max(xs), max(ys), SCREEN_Z - 0.5),
                    'default.png', shader='Fog', fog_color=[1.0, 0.95, 0.84],
                    fog_density=density, fog_noise_scale=7.0)
    centre = sum(quad) / 4.0
    for k in range(4):
        a, c = quad[k], quad[(k + 1) % 4]
        n = np.cross(a - lens, c - lens)
        if n @ (centre - lens) > 0:
            n = -n
        n = n / np.linalg.norm(n)
        clip_brush(b, n.tolist(), float(n @ lens))
    for key in [k for k in b if k.startswith('_')]:
        del b[key]
    return b


#: Pot plants, in the 1970s pack: (model, x from the room's centre, z, yaw).
#: The two big ones stand either side of the screen, where its light finds
#: them; smaller ones by the door.
PLANTS = (
    ('1970s/Ficus_Planter.obj', -138.0, DEPTH - 44.0, 20.0),
    ('1970s/Orange_Planter.obj', 140.0, DEPTH - 40.0, 75.0),
    ('1970s/Orange_Planter.obj', -146.0, 36.0, 200.0),
    ('1970s/Ficus_Planter.obj', 144.0, 40.0, 130.0),
)


def plants(things, p, cx):
    for k, (path, dx, z, yaw) in enumerate(PLANTS):
        things.model(p + 'Plant%d' % k, path, cx + dx, z, yaw=yaw)


def furnish(things, key, cx):
    p = 'PT_%s_' % key
    plants(things, p, cx)
    tz = LENS_Z + 120.0
    things.model(p + 'Table', 'Boardroom_Table.obj', cx, tz, yaw=0.0)
    for k, dz in enumerate((-70.0, -24.0, 24.0, 70.0)):
        things.model(p + 'Chair_W%d' % k, 'Retro_Dining_Chair_Orange.obj', cx - 62.0, tz + dz,
                     yaw=90.0)
        things.model(p + 'Chair_E%d' % k, 'Retro_Dining_Chair_Orange.obj', cx + 62.0, tz + dz,
                     yaw=-90.0)
    lens = (cx, FLOOR + ohp.LENS_Y, LENS_Z)
    if key == 'B':
        # The projector's light: out through the projected square only.
        things.lamp(p + 'Beam', lens[0], lens[1], lens[2] + 0.5, radius=420.0, intensity=5.0,
                    colour=[255, 246, 228])
        beam = things.out[-1]['properties']
        beam.update({'cookie_enabled': True,
                     'cookie_texture': 'assets/textures/' + T70 + 'cookies/ohp_beam_pz.png',
                     'cookie_shadow_floor': 0.0, 'casts_shadows': True,
                     'shadow_map_size': 1024, 'shadow_softness': 0.6})
    # The stage's glow on the ceiling and the presenter: warm, short.
    things.lamp(p + 'Stage_Glow', cx, FLOOR + ohp.LENS_Y - 18.0, LENS_Z - 17.0, radius=150.0,
                intensity=0.5, colour=[255, 236, 200])
    # What the screen throws back into the room: faint, warm, wide.
    sx0, sx1, sy0, sy1 = ohp.screen_rect()
    things.lamp(p + 'Screen_Bounce', cx, FLOOR + (sy0 + sy1) / 2.0, SCREEN_Z - 60.0,
                radius=420.0, intensity=0.9, colour=[255, 240, 215])


def build(out_path=OUT):
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    start = json.loads(json.dumps(next(t for t in base['things'] if t['type'] == 'playerstart')))
    start['pos'] = [ROOMS['A'], 96.0, 40.0]
    start['properties'].pop('sky_image', None)
    start['properties']['angle'] = 0.0
    things = rooms.Things(prop, light)
    out = []
    for key, cx in ROOMS.items():
        out += room(key, cx)
        furnish(things, key, cx)
    data = {k: v for k, v in base.items() if k not in ('brushes', 'things')}
    data['brushes'] = out
    data['things'] = [start] + things.out
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    print('%s: %d brushes, %d things' % (os.path.relpath(out_path, ROOT),
                                         len(data['brushes']), len(data['things'])))


if __name__ == '__main__':
    build()
