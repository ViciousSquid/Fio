"""Emit the fixtures of the lights that are no entity's: the emissive
brushes' (``RenderTable``'s, by ``brush_lights_of``) and the emissive screens'
(``engine/screen_light.py``).

    QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_aux_light_fixtures.py

``colours``: ``[mean, light_colour, colour_class]``. ``groups``: random
screens and the lights they make (``group`` and ``shape``). ``maps``: shipped
maps' lights (and those of ``made``, a map of odd ones) as the editor shows them: ``{name: [brush rows, screen rows]}``,
a row being ``[position, colour, intensity, radius, size, volume, offset]``.

Writes ``fio-rs/diff/fixtures/aux_lights/cases.json``; read by
``fio-rs/crates/fio-app/tests/aux_lights.rs``.
"""
import json
import math
import os
import random
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'aux_lights')
os.chdir(REPO)
sys.path.insert(0, REPO)

import editor.things as things_module  # noqa: E402
from engine import render_table, screen_light as sl  # noqa: E402

pick = random.Random(11)
colours = []
for _ in range(300):
    top = pick.choice([0.0, 0.02, 10.0, 80.0, 255.0])
    mean = [pick.uniform(0, top) for _ in range(3)]
    if pick.random() < 0.3:
        mean = [mean[0] * pick.uniform(0.9, 1.0) for _ in range(3)]
    colours.append([mean, sl.light_colour(mean).tolist(), list(sl.colour_class(mean))])


def rows(lights):
    if lights is None:
        return []
    volumes = lights[6] if len(lights) > 6 else np.zeros((len(lights[0]), 4))
    offsets = lights[7] if len(lights) > 7 else np.zeros((len(lights[0]), 3))
    return [[list(map(float, lights[0][i])), list(map(float, lights[1][i])),
             float(lights[2][i][0]), float(lights[2][i][1]), float(lights[4][i]),
             list(map(float, volumes[i])), list(map(float, offsets[i]))]
            for i in range(len(lights[0])) if lights[3][i]]


groups = []
for case in range(40):
    screens, given = [], []
    looks = [[pick.uniform(0, 255) for _ in range(3)] for _ in range(3)]
    for i in range(pick.randint(1, 24)):
        s = sl.Screen(None, str(i), 'gui')
        turn = pick.choice([0, 0, 90, 45, 180])
        a = math.radians(turn)
        s.normal = np.array([math.sin(a), 0.0, math.cos(a)])
        s.right = np.array([math.cos(a), 0.0, -math.sin(a)])
        s.up = np.array([0.0, 1.0, 0.0])
        s.centre = np.array([pick.uniform(-300, 300), pick.choice([0.0, 0.0, 60.0, 200.0]),
                             pick.uniform(-300, 300)])
        s.width, s.height = pick.uniform(4, 60), pick.uniform(4, 40)
        s.area = s.width * s.height
        s.intensity = pick.choice([1.0, 1.0, 0.0, 2.5])
        setting = pick.choice([0.0, 0.0, 90.0])
        s.radius = setting or sl.auto_radius(s.area)
        s.colour = np.array(pick.choice(looks))
        s.cls = sl.colour_class(s.colour)
        screens.append(s)
        given.append([s.centre.tolist(), turn, s.width, s.height, s.intensity, setting,
                      s.colour.tolist()])
    lights = sl.ScreenLights()
    lights.groups = sl.group(screens, True)
    for g in lights.groups:
        sl.shape(g)
    groups.append([given, rows(lights._publish(0.0))])

def box(n, **extra):
    return {'id': f'b{n}', 'pos': [n * 200.0, 40.0, 0.0], 'size': [64, 16, 24], **extra}


FIRE = {'textures': {'north': 'effects/fire01.gif', 'top': 'effects/orb03.gif', 'south': 'curtains.png'}}
MADE = {'version': 5, 'things': [], 'brushes': [
    box(0, emissive=True, shader='Glow', tint=[255, 40, 0]),
    box(1, emissive=True, shader='Glow', colour=[0.2, 0.4, 0.9], emissive_intensity=2.5, emissive_radius=90),
    box(2, emissive=True, shader='Glow', glow_off=True),
    box(3, emissive=True, shader='Glow', emissive_intensity=0),
    box(4, emissive=True, is_water=True, water_tint=[0.1, 0.9, 0.5]),
    box(5, emissive=True, shader='Glow', hidden=True),
    box(6, emissive=True, shader='Glow'),
    box(7, shader='Glow'),
    box(8, emissive=True, **FIRE),
    box(9, emissive=True, emissive_intensity=3, emissive_radius=100, **FIRE,
        uv_scale={'north': [0.5, 0.25]}, uv_shift={'north': [0.25, 0.5]}),
    box(10, emissive=True, hidden=True, **FIRE),
    box(11, emissive=False, **FIRE),
    box(12, emissive=True, shader='Glow', is_water=True),
]}

maps = {}
for name in ['conference_room', 'Email_Terminals_Test', 'gui_screens_test', 'Office_1970s',
             'Elevator_Test', '_SHOWCASE', 'made']:
    if name == 'made':
        doc = MADE
    else:
        with open(f'maps/{name}.json', encoding='utf-8') as f:
            doc = json.load(f)
    brushes = doc['brushes']
    things = [things_module.Thing.from_dict(r) for r in doc['things']]
    now = [0.0]
    screens = sl.ScreenLights(clock=lambda: now[0])
    for _ in range(400):
        now[0] += 0.25
        lit = screens.lights(brushes, things)
        if not screens._waiting:
            break
    emissive = render_table.emissive_brushes(brushes)
    maps[name] = [rows(render_table.brush_lights_of(emissive)), rows(lit)]
    print(name, *map(len, maps[name]), 'screens', len(screens.screens), 'baked', screens.measured)

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, 'cases.json'), 'w') as f:
    json.dump({'made': MADE, 'colours': colours, 'groups': groups, 'maps': maps}, f, separators=(',', ':'))
