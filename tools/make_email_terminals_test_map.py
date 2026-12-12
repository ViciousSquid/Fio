#!/usr/bin/env python3
"""Write a generated test fixture: a deep 1970s terminal room,
rows of steel desks, each with a green terminal showing its mail
(tools/office_emails.py) -- the corporate memo, a personal message of its
own, junk, a mailbox, a reply half typed or the sign-on screen.

    python3 tools/make_email_terminals_test_map.py [--rows N] [--out PATH]

When ``--out`` is omitted, the fixture is written to the system temporary
directory. ``--rows`` controls how many desks and terminals are generated.
"""
import argparse
import json
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import make_office_floor as rooms  # noqa: E402
import office_emails  # noqa: E402

OUT = os.path.join(tempfile.gettempdir(), 'fio_Email_Terminals_Test.json')
T70 = '1970s/'
FLOOR = 16.0
CEILING = 196.0
WALL = 32.0
HALF_W = 300.0
#: Desk rows: their pitch along z, and the desks' x in a row.
ROW_PITCH = 110.0
DESK_X = (-210.0, -105.0, 105.0, 210.0)
FIRST_ROW = 140.0
DESK_TOP = 41.1
#: Small things on desks: (model, x, z off the desk's middle, yaw), from the
#: sitter's side (-z); a few per desk, picked by the desk's number.
CLUTTER = (
    ('props/Mug_Stoneware_Drip.obj', 30.0, -10.0, 30.0), ('props/Mug_Burnt_Orange.obj', -32.0, -12.0, 200.0),
    ('props/Mug_Mustard_Stained.obj', 33.0, 4.0, 95.0), ('props/Coffee_Ring_Stain.obj', 28.0, -14.0, 0.0),
    ('props/Ashtray_Glass_Amber.obj', -33.0, 6.0, 15.0), ('props/Ashtray_Melamine_Orange.obj', 34.0, 8.0, 60.0),
    ('props/Clipboard_Carbon_Set.obj', -30.0, -6.0, 168.0), ('props/Clipboard_Hardboard.obj', 31.0, -4.0, 190.0),
    ('props/Cigarette_Pack.obj', -27.0, 12.0, 20.0), ('props/Paper_Reams.obj', 32.0, 10.0, 3.0),
    ('Rotary_Phone_70s.obj', -32.0, 8.0, 160.0), ('props/Mug_Cream_Stripes.obj', -30.0, -14.0, 290.0),
)


def _box(name, lo, hi, tex, per=64.0, **extra):
    return rooms.brush(name, lo, hi, tex, uv_scale=rooms.box_tiling(lo, hi, per), **extra)


def shell(depth):
    x0, x1 = -HALF_W, HALF_W
    p = 'ET_'
    wall, carpet = T70 + 'plaster_cream.png', T70 + 'carpet_mustard.png'
    out = [
        _box(p + 'Floor', (x0 - WALL, 0.0, -WALL), (x1 + WALL, FLOOR, depth + WALL), {'top': carpet}, per=96.0),
        _box(p + 'Ceiling', (x0 - WALL, CEILING, -WALL), (x1 + WALL, CEILING + 16.0, depth + WALL),
             {'down': T70 + 'ceiling_perforated.png'}),
        _box(p + 'Wall_S', (x0, FLOOR, -WALL), (x1, CEILING, 0.0), {'north': wall}, per=128.0),
        _box(p + 'Wall_N', (x0, FLOOR, depth), (x1, CEILING, depth + WALL), {'south': wall}, per=128.0),
        _box(p + 'Wall_W', (x0 - WALL, FLOOR, -WALL), (x0, CEILING, depth + WALL), {'east': wall}, per=128.0),
        _box(p + 'Wall_E', (x1, FLOOR, -WALL), (x1 + WALL, CEILING, depth + WALL), {'west': wall}, per=128.0),
    ]
    # Rows of lit fluorescent fittings over the aisles of desks.
    k = 0
    for x in (-157.5, 157.5):
        z = 60.0
        while z + 120.0 < depth:
            out.append(_box(p + 'Lens_%d' % k, (x - 16.0, CEILING - 3.0, z), (x + 16.0, CEILING, z + 120.0),
                            {'down': T70 + 'prismatic_lens.png'}, per=32.0))
            k += 1
            z += 180.0
    return out


def furnish(things, rows):
    n = 0
    for r in range(rows):
        z = FIRST_ROW + r * ROW_PITCH
        for c, x in enumerate(DESK_X):
            name = 'ET_Desk_%d_%d' % (r, c)
            # The desk faces -z: its drawers and its sitter on the -z side.
            things.model(name, T70 + 'Steel_Desk_70s.obj', x, z, yaw=180.0)
            things.model(name + '_Terminal', T70 + 'Terminal_70s.obj', x, z + 2.0, yaw=180.0,
                         y=FLOOR + DESK_TOP, **office_emails.terminal_props(n))
            # A chair on castors: a physics prop.
            things.physics_model(name + '_Chair', T70 + 'Task_Chair_70s.obj', x + (n % 5 - 2) * 3.0, z - 42.0,
                         yaw=(n * 37) % 41 - 20.0)
            for j in range(2 + n % 2):
                model, dx, dz, yaw = CLUTTER[(n * 5 + j * 7) % len(CLUTTER)]
                model = T70 + model
                # Desk-space x and z, turned with the desk (yaw 180).
                things.model('%s_Clutter_%d' % (name, j), model, x - dx, z - dz, yaw=yaw,
                             y=FLOOR + DESK_TOP + (0.05 if 'Stain' in model else 0.0))
            n += 1
        # A pedestal ashtray in the centre aisle every other row: a shove
        # knocks it over.
        if r % 2 == 0:
            urn = ('props/Ashtray_Pedestal_Chrome.obj', 'props/Ashtray_Pedestal_Sand.obj')[r // 2 % 2]
            things.model('ET_Ashtray_%d' % r, T70 + urn, 0.0, z + ROW_PITCH / 2.0, yaw=r * 23.0)
    return n


def build(rows=10, out_path=OUT):
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    depth = FIRST_ROW + rows * ROW_PITCH + 80.0
    start = json.loads(json.dumps(next(t for t in base['things'] if t['type'] == 'playerstart')))
    start['pos'] = [0.0, 96.0, 50.0]
    start['properties'].pop('sky_image', None)
    start['properties']['angle'] = 270.0
    things = rooms.Things(prop, light)
    count = furnish(things, rows)
    # An even office light, from the fittings.
    z = 0.0
    k = 0
    while z < depth:
        things.volume('ET_Light_%d' % k, (-HALF_W, FLOOR, z), (HALF_W, CEILING, min(depth, z + 400.0)),
                      intensity=0.9, colour=(255, 246, 228))
        z += 400.0
        k += 1
    data = {k: v for k, v in base.items() if k not in ('brushes', 'things')}
    data['brushes'] = shell(depth)
    data['things'] = [start] + things.out
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    try:
        display_path = os.path.relpath(out_path, ROOT)
    except ValueError:  # Windows temp directories can be on another drive.
        display_path = os.path.abspath(out_path)
    print('%s: %d brushes, %d things, %d terminals' % (display_path, len(data['brushes']),
                                                       len(data['things']), count))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--rows', type=int, default=10)
    parser.add_argument('--out', default=OUT)
    args = parser.parse_args()
    build(args.rows, args.out)
