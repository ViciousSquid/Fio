#!/usr/bin/env python3
"""Write ``maps/conference_room.json``: the modern conference room on its
own -- glass from floor to ceiling on two sides with the city outside, dark
brick, a black marble floor, a giant curved LED wall in the north-east
corner with smoke drifting over it, the boardroom table and black leather
sofas.

It is the room as it was first built off ``maps/Office_Floor.json``
(the corridor is going 1970s; this one stays as it is). The pieces come
from ``tools/make_office_floor.py``: the room, its north wall and
door (locked: there is no corridor behind it here), its east wall, the
furniture and the lights. The PlayerStart stands inside the door.

In Play the room goes slowly from a bright day to the evening (the
PlayerStart's ``sky_cycle``, :mod:`engine.sky_cycle`): a new time of day
every three and a half minutes, the city panorama, the daylight through
the glass, the room's own lights and the HD grade changing with it. The
panoramas are made by ``tools/make_city_evening_panoramas.py``.

    python3 tools/make_conference_room_map.py
"""
import copy
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import make_office_floor as rooms  # noqa: E402

OUT = os.path.join(ROOT, 'maps', 'conference_room.json')
#: The pieces of the corridor's south wall that close the room's north side:
#: the wall either side of the doorway, its lintel, threshold and casing.
NORTH_WALL = ('South_Wall_0', 'South_Wall_1', 'Lintel_0', 'Threshold_0', 'Casing_0')

#: Real seconds from one time of day to the next: the whole day-to-evening
#: change takes four of them, a quarter of an hour.
STAGE_SECONDS = 210
DAYLIGHT = 'Rooms/Conf_Daylight_*'
FILL = 'Rooms/Conf_Fill_*'
LED = 'Rooms/LED_Spill_*'


def _stage(name, sky, look, daylight, fill, led):
    """One keyframe: *look* the HD grade (tint, saturation, contrast,
    exposure, bloom, vignette), the lights as (colour, intensity
    multiplier) pairs for the daylight volumes, the warm ceiling fills and
    the LED wall's spills."""
    tint, saturation, contrast, exposure, bloom, vignette = look
    return {
        'name': name,
        'sky_image': 'assets/backgrounds/city_%s_panorama.webp' % sky,
        'hd': {'hd_tint': list(tint), 'hd_saturation': saturation,
               'hd_contrast': contrast, 'hd_exposure': exposure,
               'hd_bloom': bloom, 'hd_vignette': vignette},
        'lights': [
            {'match': DAYLIGHT, 'colour': list(daylight[0]), 'intensity': daylight[1]},
            {'match': FILL, 'colour': list(fill[0]), 'intensity': fill[1]},
            {'match': LED, 'intensity': led},
        ],
    }


#: The room from a bright working day to the evening: cool clean daylight
#: through the glass, then the low sun warming it, dusk turning it pink and
#: violet, and an evening in which the daylight has gone and the room is lit
#: by its warm ceiling fills, the LED wall's blue and violet spill and the
#: city's lights outside, under a cooler, darker grade.
SKY_CYCLE = {
    'stage_seconds': STAGE_SECONDS,
    'loop': False,
    'ease': 'smooth',
    'keyframes': [
        _stage('Day', 'day',
               ((246, 250, 255), 1.02, 1.05, 0.0, 0.10, 0.20),
               ((236, 243, 255), 1.0), ((255, 236, 214), 1.0), 1.0),
        _stage('Late afternoon', 'late_afternoon',
               ((255, 250, 240), 1.05, 1.06, -0.05, 0.12, 0.21),
               ((255, 242, 222), 0.92), ((255, 232, 204), 1.1), 1.0),
        _stage('Golden hour', 'golden_hour',
               ((255, 232, 200), 1.12, 1.08, -0.15, 0.18, 0.24),
               ((255, 192, 122), 0.72), ((255, 214, 170), 1.3), 1.1),
        _stage('Dusk', 'dusk',
               ((238, 216, 242), 1.06, 1.08, -0.35, 0.24, 0.28),
               ((218, 150, 205), 0.30), ((255, 204, 160), 1.6), 1.35),
        _stage('Evening', 'evening',
               ((214, 224, 255), 0.98, 1.12, -0.35, 0.32, 0.32),
               ((120, 140, 220), 0.05), ((255, 196, 148), 2.4), 2.2),
    ],
}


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
    start['properties']['sky_cycle'] = copy.deepcopy(SKY_CYCLE)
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
