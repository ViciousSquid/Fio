#!/usr/bin/env python3
"""Write ``maps/conference_room.json``: the modern conference room on its
own -- glass from floor to ceiling on two sides with the city outside, dark
brick, a black marble floor, a giant curved LED wall in the north-east
corner with smoke drifting over it, the boardroom table and black leather
sofas.

It is the room as it was first built off ``maps/Office_Corridor.json``
(the corridor is going 1970s; this one stays as it is). The pieces come
from ``tools/make_office_corridor_rooms.py``: the room, its north wall and
door (locked: there is no corridor behind it here), its east wall, the
furniture and the lights. The PlayerStart stands inside the door.

    python3 tools/make_conference_room_map.py
"""
import copy
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import make_office_corridor_rooms as rooms  # noqa: E402

OUT = os.path.join(ROOT, 'maps', 'conference_room.json')
#: The pieces of the corridor's south wall that close the room's north side:
#: the wall either side of the doorway, its lintel, threshold and casing.
NORTH_WALL = ('South_Wall_0', 'South_Wall_1', 'Lintel_0', 'Threshold_0', 'Casing_0')


def brushes():
    out = []
    for b in rooms.south_wall() + rooms.machine_room():
        name = b['name'][len(rooms.PREFIX):]
        if name.startswith(NORTH_WALL) or name == 'S360_Wall_W':
            out.append(rooms.conference_brick(b))
    door = next(b for b in rooms.doors() if b['name'] == rooms.PREFIX + 'Door_S0')
    door['door_locked'] = True
    out.append(door)
    return out + rooms.conference_room() + rooms.conference_lights([])


def build(out_path=OUT):
    with open(rooms.MAP) as handle:
        base = json.load(handle)
    prop, light = rooms.load_templates(base)
    start = copy.deepcopy(next(t for t in base['things'] if t['type'] == 'playerstart'))
    start['pos'] = [-288.0, 96.0, -500.0]
    start['properties']['sky_image'] = rooms.SKY_IMAGE
    things = rooms.Things(prop, light)
    rooms.conference_furnish(things)
    rooms.conference_volumes(things)
    data = {k: v for k, v in base.items() if k not in ('brushes', 'things')}
    data['brushes'] = brushes()
    data['things'] = [start] + things.out
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    print('%s: %d brushes, %d things' % (os.path.relpath(out_path, ROOT),
                                         len(data['brushes']), len(data['things'])))


if __name__ == '__main__':
    build()
