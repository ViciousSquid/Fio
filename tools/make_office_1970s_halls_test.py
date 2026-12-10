#!/usr/bin/env python3
"""Write ``maps/Office_1970s_Halls_Test.json``: the halls of the 1970s
office building (tools/office_1970s_halls.py) behind a small vestibule, to
walk round them on their own.

    python3 tools/make_office_1970s_halls_test.py

The vestibule is a plain lobby south of the halls' entrance wall, with the
PlayerStart in it facing the doorway, and a stair up to the mezzanine door.
The city panorama is the sky; the PlayerStart carries the halls' HD sun
(office_1970s_halls.SUN), low in the west-south-west.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
sys.path.insert(0, ROOT)
import make_office_floor as rooms  # noqa: E402
import office_1970s_halls as halls  # noqa: E402

OUT = os.path.join(ROOT, 'maps', 'Office_1970s_Halls_Test.json')
ORIGIN = (0.0, 0.0, 0.0)
#: The vestibule, south of the entrance wall (z < 0).
VX, VZ0 = 260.0, -420.0
START = (0.0, 60.0, -300.0)


def vestibule(k):
    """A lobby before the halls: quarry floor, plaster walls, a stair to the
    mezzanine door along its west wall and a landing before the door."""
    y_top = halls.DEEP_CEIL
    k.box('Vest_Floor', (-VX - 24.0, -16.0, VZ0 - 24.0), (VX + 24.0, 0.0, 0.0),
          {'*': 'kick_dark', 'top': 'quarry_tile'}, 67.7)
    k.box('Vest_Roof', (-VX - 24.0, y_top, VZ0 - 24.0), (VX + 24.0, y_top + 24.0, 0.0),
          {'*': 'concrete_board', 'down': 'paint_white'}, 128.0)
    k.box('Vest_Wall_S', (-VX - 24.0, 0.0, VZ0 - 24.0), (VX + 24.0, y_top, VZ0), 'plaster_pale', 128.0)
    k.box('Vest_Wall_W', (-VX - 24.0, 0.0, VZ0), (-VX, y_top, 0.0), 'plaster_pale', 128.0)
    k.box('Vest_Wall_E', (VX, 0.0, VZ0), (VX + 24.0, y_top, 0.0), 'plaster_pale', 128.0)
    halls.lining(k, 'Vest_Line_S', 'x', VZ0, 1, -VX, VX, 0.0)
    halls.lining(k, 'Vest_Line_E', 'z', VX, -1, VZ0, 0.0, 0.0)
    # Landing before the mezzanine door, and the stair up to it from the
    # south, along the west wall: twelve steps.
    hw = halls.DOOR_W / 2.0
    y = halls.MEZZANINE
    k.box('Vest_Landing', (-VX, y - 12.0, -130.0), (hw + 20.0, y, 0.0),
          {'*': 'steel_dark', 'top': 'vinyl_mottled'}, 67.7)
    halls.rail_brushes(k, 'Vest_Landing_Rail', 'x', -VX + 140.0, hw + 20.0, -130.0)
    halls.rail_brushes(k, 'Vest_Landing_Rail2', 'z', -130.0, -2.0, hw + 20.0)
    run = 22.0
    for i in range(12):
        z1 = -130.0 - i * run
        k.box('Vest_Step%d' % i, (-VX, 0.0, z1 - run), (-VX + 140.0, y - i * 16.0, z1),
              {'*': 'steel_dark', 'top': 'vinyl_mottled'}, 32.0)
    k.volume('Vest_Light', (-VX, 0.0, VZ0), (VX, y_top, 0.0), 0.55, (255, 236, 210), (0.0, 360.0, -200.0))
    k.fixed('Vest_Lamp0', 'Pendant_Dome_White_70s.obj', 120.0, y_top, -200.0)
    k.fixed('Vest_Lamp1', 'Pendant_Dome_White_70s.obj', -100.0, y_top, -60.0)
    k.plant('Vest_Plant', 'Ficus_Planter.obj', 200.0, 0.0, -360.0, 30.0)
    k.face('Vest_Sign', (-60.0, 150.0, -1.0), (60.0, 180.0, 0.0), 'south', 'sign_operations')


def build(out_path=OUT):
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    start = json.loads(json.dumps(next(t for t in base['things'] if t['type'] == 'playerstart')))
    start['pos'] = list(START)
    start['properties']['sky_image'] = rooms.SKY_IMAGE
    start['properties']['angle'] = 270.0
    start['properties'].update(halls.SUN)
    things = rooms.Things(prop, light)
    brushes = halls.build(things, ORIGIN)
    k = halls.Kit(things, ORIGIN)
    k.names = set(halls.LAST.names)
    vestibule(k)
    data = {key: v for key, v in base.items() if key not in ('brushes', 'things')}
    data['mass_unit'] = 'kg'
    data['brushes'] = brushes + k.brushes
    data['things'] = [start] + things.out
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    print('%s: %d brushes, %d things, %d terminals' % (os.path.relpath(out_path, ROOT), len(data['brushes']),
                                                       len(data['things']), halls.LAST.terminals))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else OUT)
