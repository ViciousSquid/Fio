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
    walnut, carpet = T70 + 'plaster_cream.png', T70 + 'carpet_orange.png'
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
    out += ceiling_lights(p, x0)
    out += fittings(p, cx)
    out += projector(p, cx)
    out.append(beam(p + 'Beam_Haze', cx))
    return out




#: The troffers' grid cells (x in 2' tiles from the west wall, z in 4'
#: cells from the south): two rows of three, the room's ordinary light,
#: off for the show.
TROFFERS = ((2, 1), (7, 1), (2, 3), (7, 3), (2, 5), (7, 5))
#: How far a troffer hangs below the tiles: a surface-mounted box.
TROFFER_DEPTH = 4.0


def ceiling_lights(p, x0):
    """The room's 2' x 4' fluorescent troffers, switched off: an aluminium
    box on the tiles, its frame a little proud of the prismatic lens, which
    shows the dead tubes behind it."""
    out = []
    alu = T70 + 'aluminium_satin.png'
    bottom = CEILING - TROFFER_DEPTH
    rim = 1.2
    for k, (ix, iz) in enumerate(TROFFERS):
        lx0, lz0 = x0 + ix * TILE_W, iz * GRID
        lx1, lz1 = lx0 + TILE_W, lz0 + GRID
        lens = rooms.brush(p + 'Troffer_%d' % k, (lx0 + rim, bottom + 1.0, lz0 + rim),
                           (lx1 - rim, CEILING, lz1 - rim),
                           dict({f: alu for f in rooms.FACES}, down=T70 + 'troffer_lens_off.png'),
                           uv_scale={'down': [1.0, 1.0]})
        out.append(lens)
        for j, (a, b, c, d) in enumerate(((0, rim, 0, GRID), (TILE_W - rim, TILE_W, 0, GRID),
                                          (rim, TILE_W - rim, 0, rim),
                                          (rim, TILE_W - rim, GRID - rim, GRID))):
            out.append(_box(p + 'Troffer_%d_Frame_%d' % (k, j),
                            (lx0 + a, bottom, lz0 + c), (lx0 + b, CEILING, lz0 + d), alu, per=16.0))
    return out


#: Cylinder downlights along the side walls, washing the walnut (off), in
#: the cells between the troffers: (x from the room's centre, z).
DOWNLIGHTS = tuple((sx * (HALF_W - 26.0), GRID * (k + 0.5)) for k in range(7) for sx in (-1.0, 1.0))


def stage(name, lo, hi):
    b = rooms.brush(name, lo, hi, T70 + 'aluminium_satin.png')
    b['textures']['top'] = T70 + 'ohp_sheet.png'
    return b


#: The overhead projector model's lens centre, in its own space (Fio units).
OHP_LENS = (0.0, 43.682, 4.636)
#: Its stage glass's top, above its base.
OHP_STAGE_TOP = 16.862


#: The boat table: its centre, and its top (the model's, 72 cm).
TABLE_Z = LENS_Z - OHP_LENS[2] + 20.0 - 100.0
TABLE_TOP = 40.0


def projector_origin(cx):
    """Where the projector model stands: on the north end of the table,
    its lens over the shared lens point (to within its 0.3-unit stance)."""
    return (cx - OHP_LENS[0], FLOOR + TABLE_TOP, LENS_Z - OHP_LENS[2])


def projector(p, cx):
    """What goes with the projector (itself a model, see furnish): the
    transparency on its stage glass, and the next ones beside it on the
    table in white card frames, a little askew."""
    ox, top, oz = projector_origin(cx)
    out = []
    for k in range(4):
        sx = ox - 27.0 + 0.4 * k
        out.append(_box(p + 'Slide_Stack_%d' % k, (sx, top + 0.25 * k, oz - 30.0 + 0.3 * k),
                        (sx + 13.0, top + 0.25 * (k + 1), oz - 13.0 + 0.3 * k),
                        T70 + 'laminate_white.png', per=16.0))
    st = top + OHP_STAGE_TOP
    out.append(stage(p + 'OHP_Sheet', (ox - 7.6, st + 0.02, oz - 7.6), (ox + 7.6, st + 0.12, oz + 7.6)))
    return out


#: The door into each room, in its south wall (x from the room's centre).
DOOR_X0, DOOR_X1, DOOR_H = 92.0, 142.0, 116.0


def fittings(p, cx):
    """The finish that makes a room: walnut skirting, the ceiling's angle
    trim where the tiles meet the walls, a door in a painted frame on the
    south wall and the light switch beside it, in the off position."""
    x0, x1 = cx - HALF_W, cx + HALF_W
    walnut, trim = T70 + 'walnut_panel.png', T70 + 'laminate_white.png'
    out = []
    sk = 7.0
    for name, lo, hi in (('S', (x0, FLOOR, 0.0), (x1, FLOOR + sk, 1.0)),
                         ('N', (x0, FLOOR, DEPTH - 1.0), (x1, FLOOR + sk, DEPTH)),
                         ('W', (x0, FLOOR, 0.0), (x0 + 1.0, FLOOR + sk, DEPTH)),
                         ('E', (x1 - 1.0, FLOOR, 0.0), (x1, FLOOR + sk, DEPTH))):
        if name == 'S':
            # Broken by the door.
            out.append(_box(p + 'Skirting_S0', lo, (cx + DOOR_X0 - 4.0, hi[1], hi[2]), walnut, per=48.0))
            out.append(_box(p + 'Skirting_S1', (cx + DOOR_X1 + 4.0, lo[1], lo[2]), hi, walnut, per=48.0))
            continue
        out.append(_box(p + 'Skirting_' + name, lo, hi, walnut, per=48.0))
    for name, lo, hi in (('S', (x0, CEILING - 1.0, 0.0), (x1, CEILING, 1.0)),
                         ('N', (x0, CEILING - 1.0, DEPTH - 1.0), (x1, CEILING, DEPTH)),
                         ('W', (x0, CEILING - 1.0, 0.0), (x0 + 1.0, CEILING, DEPTH)),
                         ('E', (x1 - 1.0, CEILING - 1.0, 0.0), (x1, CEILING, DEPTH))):
        out.append(_box(p + 'Ceiling_Trim_' + name, lo, hi, trim, per=32.0))
    # The door: a walnut slab in a frame, shut, a satin lever handle.
    dx0, dx1 = cx + DOOR_X0, cx + DOOR_X1
    out += [_box(p + 'Door_Frame_W', (dx0 - 4.0, FLOOR, 0.0), (dx0, FLOOR + DOOR_H + 4.0, 1.6), trim),
            _box(p + 'Door_Frame_E', (dx1, FLOOR, 0.0), (dx1 + 4.0, FLOOR + DOOR_H + 4.0, 1.6), trim),
            _box(p + 'Door_Frame_Top', (dx0, FLOOR + DOOR_H, 0.0), (dx1, FLOOR + DOOR_H + 4.0, 1.6), trim),
            _box(p + 'Door', (dx0, FLOOR, 0.0), (dx1, FLOOR + DOOR_H, 0.8),
                 T70 + 'door_walnut.png', per=DOOR_H),
            _box(p + 'Door_Rose', (dx0 + 4.0, FLOOR + 55.0, 0.8), (dx0 + 7.0, FLOOR + 58.0, 1.2),
                 T70 + 'aluminium_satin.png', per=8.0),
            _box(p + 'Door_Lever', (dx0 + 5.0, FLOOR + 56.0, 1.2), (dx0 + 13.0, FLOOR + 57.0, 2.6),
                 T70 + 'aluminium_satin.png', per=8.0),
            # The light switch: a cream plate, its rocker down (off).
            _box(p + 'Switch_Plate', (dx0 - 11.0, FLOOR + 62.0, 0.0), (dx0 - 6.0, FLOOR + 67.0, 0.5),
                 T70 + 'plaster_cream.png', per=8.0),
            _box(p + 'Switch_Rocker', (dx0 - 9.3, FLOOR + 63.0, 0.5), (dx0 - 7.7, FLOOR + 64.6, 0.9),
                 trim, per=4.0)]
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
    ('1970s/Ficus_Planter.obj', 148.0, 122.0, 130.0),
)


def downlights(things, p, cx):
    for k, (dx, z) in enumerate(DOWNLIGHTS):
        things.model(p + 'Downlight_%d' % k, '1970s/Downlight_70s.obj', cx + dx, z, y=CEILING)


def plants(things, p, cx):
    for k, (path, dx, z, yaw) in enumerate(PLANTS):
        things.model(p + 'Plant%d' % k, path, cx + dx, z, yaw=yaw)


def furnish(things, key, cx):
    p = 'PT_%s_' % key
    plants(things, p, cx)
    downlights(things, p, cx)
    # The boat table, the projector on its north end; tub chairs round it.
    tz = TABLE_Z
    things.model(p + 'Table', '1970s/Boat_Table_70s.obj', cx, tz)
    for k, (dz, dx) in enumerate(((-62.0, 50.0), (0.0, 54.0), (52.0, 50.0))):
        things.model(p + 'Chair_W%d' % k, '1970s/Tub_Swivel_Chair_70s.obj', cx - dx, tz + dz,
                     yaw=90.0 + (6.0 * k - 5.0))
        things.model(p + 'Chair_E%d' % k, '1970s/Tub_Swivel_Chair_70s.obj', cx + dx, tz + dz,
                     yaw=-90.0 + (4.0 - 5.0 * k))
    things.model(p + 'Chair_S', '1970s/Tub_Swivel_Chair_70s.obj', cx + 3.0, tz - 122.0, yaw=8.0)
    # The back wall: walnut cupboards, the clock; a whiteboard on the west.
    things.model(p + 'Cupboards', '1970s/Walnut_Cupboard_Wall_70s.obj', cx - 30.0, 16.8)
    things.model(p + 'Clock', '1970s/Wall_Clock_70s.obj', cx + 60.0, 0.0, y=FLOOR + 128.0)
    things.model(p + 'Whiteboard', '1970s/Whiteboard_70s.obj', cx - HALF_W, 190.0, y=FLOOR + 46.0,
                 yaw=90.0)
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
    ox, otop, oz = projector_origin(cx)
    things.model(p + 'Projector', '1970s/Overhead_Projector_70s.obj', ox, oz, y=otop)
    things.lamp(p + 'Stage_Glow', ox, otop + OHP_STAGE_TOP + 6.0, oz, radius=150.0,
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
    start['pos'] = [ROOMS['A'] + 60.0, 96.0, 70.0]
    start['properties'].pop('sky_image', None)
    start['properties']['angle'] = 270.0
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
