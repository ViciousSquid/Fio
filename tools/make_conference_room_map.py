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

In Play the room goes slowly round a whole day, from a bright day through
the evening and the night to dawn and back (the PlayerStart's looping
``sky_cycle``, :mod:`engine.sky_cycle`): a new time of day every three and
a half minutes, the city panorama, the daylight through
the glass, the room's own lights and the HD grade changing with it. The
panoramas are made by ``tools/make_city_evening_panoramas.py``.

The LED wall lights the room in front of it in the colours it is showing
(``led_lights``: lamps that follow the picture, :mod:`engine.texture_light`),
and the linear pendant over the table gives off its warm light
(``pendant_lamps``).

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

#: Real seconds from one time of day to the next on the way down: the five
#: steps from Day to Night take a minute.
STAGE_SECONDS = 12
#: Real seconds per step on the way back up: the three steps from Night,
#: through Dawn and Morning, round to Day take another minute -- the whole
#: day, daylight to dark and back, every two minutes.
NIGHT_STAGE_SECONDS = 20
DAYLIGHT = 'Rooms/Conf_Daylight_*'
FILL = 'Rooms/Conf_Fill_*'
LED = 'Rooms/LED_Spill_*'
PENDANT = 'Rooms/Conf_Pendant_Light_*'
SUN = 'Rooms/Conf_Sun_Patch'


def _stage(name, sky, look, daylight, fill, led, pendant, sun, classic=None,
           seconds=None):
    """One keyframe: *look* the HD grade (tint, saturation, contrast,
    exposure, bloom, vignette), the lights as (colour, intensity
    multiplier) pairs for the daylight volumes and the warm ceiling fills,
    intensity multipliers for the LED wall's spills (their colour is the
    screen's) and the pendant strip's lamps (their own warm white), and the
    sun patch's (colour, intensity multiplier): the low sun's light across
    the floor and the table from the glass. *classic* is Classic's grade
    (tint, strength), which has no ``hd`` look: None, none. *seconds* is
    this keyframe's own transition time to the next, None: STAGE_SECONDS."""
    tint, saturation, contrast, exposure, bloom, vignette = look
    extra = ({} if classic is None else
             {'classic': {'tint': list(classic[0]), 'strength': classic[1]}})
    own = {} if seconds is None else {'seconds': seconds}
    return dict({
        'name': name,
        **own,
        'sky_image': 'assets/backgrounds/city_%s_panorama.webp' % sky,
        'hd': {'hd_tint': list(tint), 'hd_saturation': saturation,
               'hd_contrast': contrast, 'hd_exposure': exposure,
               'hd_bloom': bloom, 'hd_vignette': vignette},
        'lights': [
            {'match': DAYLIGHT, 'colour': list(daylight[0]), 'intensity': daylight[1]},
            {'match': FILL, 'colour': list(fill[0]), 'intensity': fill[1]},
            {'match': LED, 'intensity': led},
            {'match': PENDANT, 'intensity': pendant},
            {'match': SUN, 'colour': list(sun[0]), 'intensity': sun[1]},
        ],
    }, **extra)


#: The room's whole day, round and round: cool clean daylight (about
#: 6000 K) through the glass, the low sun warming it to golden hour (about
#: 3200 K), dusk turning it pink and violet, then evening and night with
#: the daylight gone -- a deep blue city beyond the glass and the room lit
#: by its tungsten fills (about 2800 K), the pendant strip and the LED
#: wall's coloured spill, bright enough to see all of it -- then a cool
#: pink dawn as the room's lights ease back, and a morning that becomes the
#: day again. The interior lights ramp up and down the whole way round;
#: the last keyframe changes into the first, so the loop has no seam.
SKY_CYCLE = {
    'stage_seconds': STAGE_SECONDS,
    'loop': True,
    'ease': 'smooth',
    'keyframes': [
        _stage('Day', 'day',
               ((246, 250, 255), 1.02, 1.05, 0.0, 0.10, 0.20),
               ((240, 245, 255), 1.0), ((255, 236, 214), 1.0), 1.0, 1.0,
               ((255, 246, 234), 1.0)),
        _stage('Late afternoon', 'late_afternoon',
               ((255, 250, 240), 1.05, 1.06, -0.05, 0.12, 0.21),
               ((255, 220, 172), 0.96), ((255, 228, 196), 1.15), 1.0, 1.0,
               ((255, 206, 146), 1.8),
               ((255, 226, 186), 0.35)),
        _stage('Golden hour', 'golden_hour',
               ((255, 228, 190), 1.16, 1.08, -0.14, 0.18, 0.24),
               ((255, 160, 72), 0.92), ((255, 204, 150), 1.5), 1.15, 1.15,
               ((255, 150, 60), 3.0),
               ((255, 186, 110), 0.5)),
        _stage('Dusk', 'dusk',
               ((238, 216, 242), 1.10, 1.08, -0.28, 0.24, 0.27),
               ((214, 150, 205), 0.30), ((255, 182, 112), 2.4), 1.4, 1.45,
               ((255, 128, 100), 0.35),
               ((255, 184, 200), 0.38)),
        _stage('Evening', 'evening',
               ((230, 230, 255), 1.10, 1.10, -0.26, 0.30, 0.29),
               ((110, 132, 220), 0.06), ((255, 170, 96), 4.2), 1.8, 1.85,
               ((255, 128, 100), 0.0),
               ((200, 210, 255), 0.25)),
        _stage('Night', 'night',
               ((236, 236, 255), 1.12, 1.10, -0.22, 0.32, 0.29),
               ((70, 92, 180), 0.04), ((255, 166, 92), 5.0), 2.0, 2.1,
               ((255, 128, 100), 0.0),
               ((196, 210, 255), 0.25),
               seconds=NIGHT_STAGE_SECONDS),
        _stage('Dawn', 'dawn',
               ((230, 228, 255), 1.06, 1.06, -0.24, 0.22, 0.25),
               ((176, 172, 232), 0.30), ((255, 190, 132), 3.0), 1.5, 1.55,
               ((255, 186, 170), 0.15),
               ((236, 206, 248), 0.36),
               seconds=NIGHT_STAGE_SECONDS),
        _stage('Morning', 'day',
               ((255, 246, 236), 1.04, 1.05, -0.06, 0.12, 0.21),
               ((255, 240, 226), 0.78), ((255, 226, 196), 1.3), 1.15, 1.1,
               ((255, 236, 216), 0.8),
               ((255, 240, 224), 0.2),
               seconds=NIGHT_STAGE_SECONDS),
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


#: The linear pendant over the table (rooms.conference_lights: x -412..-232
#: at z -660, its underside CONF_CEILING - 34) gives off its warm light:
#: PENDANT_LAMPS lamps in a row just under it, in its colour. (Lamps rather
#: than an emissive brush, which Classic would draw unlit, dimmer than the
#: strip looks now.) On all day; the sky cycle brings it up at night.
PENDANT_LAMPS = 3
PENDANT_X = (-412.0, -232.0)
PENDANT_Z = -660.0
PENDANT_COLOUR = [255, 219, 168]
PENDANT_INTENSITY = 0.7
PENDANT_RADIUS = 300.0


def pendant_lamps(things):
    y = rooms.CONF_CEILING - 34.0 - 6.0
    step = (PENDANT_X[1] - PENDANT_X[0]) / PENDANT_LAMPS
    for k in range(PENDANT_LAMPS):
        x = PENDANT_X[0] + step * (k + 0.5)
        things.lamp('Conf_Pendant_Light_%d' % k, x, y, PENDANT_Z, radius=PENDANT_RADIUS,
                    intensity=PENDANT_INTENSITY, colour=PENDANT_COLOUR)


#: The LED wall lights the room in front of it in the colours it is
#: showing: LED_LIGHTS lamps along it, each a little way out from its own
#: stretch of the screen and taking its colour from that stretch of the
#: picture, frame by frame (engine.texture_light). The sky cycle's
#: ``Rooms/LED_Spill_*`` entries scale them, brightest in the evening.
LED_LIGHTS = 4
LED_LIGHT_OUT = 72.0
LED_LIGHT_RADIUS = 380.0
LED_LIGHT_INTENSITY = 1.3
#: The picture is dark smoke on black: its mean colour is about a fifth of
#: full. The gain brings its brightest frames near full colour.
LED_LIGHT_GAIN = 3.2


def _along_led(distance):
    """The LED wall's face *distance* along it from its south end: the
    point and the heading of the piece there (rooms.led_wall)."""
    import math
    for (px, pz), heading, length in rooms._led_path():
        if distance <= length:
            phi = math.radians(heading)
            return (px - math.sin(phi) * distance, pz + math.cos(phi) * distance), phi
        distance -= length
    return (px - math.sin(phi) * length, pz + math.cos(phi) * length), phi


def led_lights(things):
    """Replace the LED wall's fixed blue and violet spills with lamps that
    follow the picture (see LED_LIGHTS)."""
    import math
    things.out = [t for t in things.out
                  if not t['properties'].get('name', '').startswith(rooms.PREFIX + 'LED_Spill')]
    total = sum(length for _p, _h, length in rooms._led_path())
    height = total / rooms.LED_ASPECT
    for k in range(LED_LIGHTS):
        s0, s1 = total * k / LED_LIGHTS, total * (k + 1) / LED_LIGHTS
        (x, z), phi = _along_led((s0 + s1) / 2.0)
        back = (math.cos(phi), math.sin(phi))           # into the wall
        x, z = x - back[0] * LED_LIGHT_OUT, z - back[1] * LED_LIGHT_OUT
        things.lamp('LED_Spill_%d' % k, round(x, 1), round(rooms.LED_Y0 + height * 0.45, 1),
                    round(z, 1), radius=LED_LIGHT_RADIUS, intensity=LED_LIGHT_INTENSITY,
                    colour=[255, 255, 255])
        # The stretch of the picture on this stretch of the wall (led_wall
        # lays the picture's U along the wall from its south end).
        u0, u1 = s0 / total, s1 / total
        if not rooms.LED_FLIP:
            u0, u1 = 1.0 - u1, 1.0 - u0
        things.out[-1]['properties'].update({
            'colour_from_texture': rooms.LED_TEXTURE,
            'colour_region': [round(u0, 4), 0.0, round(u1, 4), 1.0],
            'colour_gain': LED_LIGHT_GAIN,
        })


#: The low sun across the floor and the table from the glass to the
#: south-west: one round light volume, lit from just outside the corner of
#: the glass, high (Classic dims a volume lit from far away, as the
#: daylight's are). The sky cycle makes it neutral by day, deep amber at
#: golden hour and puts it out at night.
SUN_PATCH = ((-464.0, 16.0, -960.0), (-196.0, 120.0, -560.0))
SUN_SOURCE = (-520.0, 236.0, -1010.0)
SUN_PATCH_INTENSITY = 0.6


def sun_patch(things):
    lo, hi = SUN_PATCH
    things.volume('Conf_Sun_Patch', lo, hi, SUN_PATCH_INTENSITY, colour=(255, 246, 234),
                  source=SUN_SOURCE)
    things.out[-1]['properties']['falloff'] = 'round'


#: Run when the player spawns, in turn: a key tip -- the F11 keycap with
#: "Toggle Renderer", drawn as the use prompt -- and a message on the play
#: view's message line (shown for seven seconds).
NOTICES = ('tip "[F11] Toggle Renderer"', 'message "2 minute mini engine showcase"')

#: The showcase timer: a logic_timer shown on screen, started with Play as
#: the sky cycle is, so its count top left is the cycle's clock. It fires
#: (and swells) on each minute the lighting turns, its line the time of day:
#: the lighting's current stage.
SHOWCASE_TIMER_SECONDS = 60.0


def showcase_timer():
    name = 'Conf_Showcase_Timer'
    return {'type': 'logic_timer', 'pos': [-288.0, 56.0, -500.0],
            'properties': {'type': 'logic_timer', 'io_enabled': True, 'name': name,
                           'id': rooms._id(name), 'interval': SHOWCASE_TIMER_SECONDS,
                           'timer_enabled': False, 'start_on': True, 'one_shot': False,
                           'show_on_screen': True, 'screen_text': '{time_of_day}'},
            'io_connections': []}


def spawn_notices(start):
    """One LogicCommand that the spawn PlayerStart's ``OnPlayerSpawn`` runs
    once per notice, each connection's parameter one of :data:`NOTICES`'
    command lines, in order."""
    name = 'Conf_Spawn_Notices'
    pid = rooms._id(name)
    for line in NOTICES:
        start.setdefault('io_connections', []).append({
            'output': 'OnPlayerSpawn', 'target': name, 'input': 'RunCommand',
            'parameter': line, 'delay': 0.0, 'fire_once': False, 'target_id': pid})
    return [{'type': 'logic_command', 'pos': [-288.0, 40.0, -500.0],
             'properties': {'type': 'logic_command', 'io_enabled': True, 'name': name, 'id': pid,
                            'command': '', 'disabled': False},
             'io_connections': []}]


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
    led_lights(things)
    pendant_lamps(things)
    sun_patch(things)
    rooms.conference_volumes(things)
    data = {k: v for k, v in base.items() if k not in ('brushes', 'things')}
    data['brushes'] = brushes()
    data['things'] = [start] + spawn_notices(start) + [showcase_timer()] + things.out
    with open(out_path, 'w') as handle:
        json.dump(data, handle, separators=(',', ':'))
    print('%s: %d brushes, %d things' % (os.path.relpath(out_path, ROOT),
                                         len(data['brushes']), len(data['things'])))


if __name__ == '__main__':
    build()
