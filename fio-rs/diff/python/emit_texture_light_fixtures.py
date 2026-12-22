"""Emit the texture lights' fixtures (``engine/texture_light.py``).

    QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_texture_light_fixtures.py

``pictures``: ``[name, region, ends, colours]`` of shipped pictures.
``tinted``: ``[frame, tint, gain, result]``. ``regions`` and ``gains``: what
odd stored values read as. ``run``: the conference room's following lights
through ``TextureLights``: ``colours`` after each step and the snapshots.

Writes ``fio-rs/diff/fixtures/texture_light/cases.json``; read by
``fio-rs/crates/fio-app/tests/texture_light.rs``.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'texture_light')
os.chdir(REPO)
sys.path.insert(0, REPO)

from engine import texture_light as tl  # noqa: E402

pictures = []
for name in ['led_smoke.gif', 'effects/fire01.gif', 'effects/orb03.gif', 'curtains.png',
             'ceiling_tile.png', 'black.jpeg', 'nothing.png', '../secret.png']:
    for region in (None, (0.0, 0.0, 0.25, 0.5), (0.9, 0.333, 0.901, 1.0)):
        f = tl.frame_colours(name, region)
        pictures.append([name, region, None if f is None else list(map(float, f.ends)),
                         None if f is None else [[float(c) for c in rgb] for rgb in f.colours]])

pick = random.Random(7)
tinted = []
for _ in range(200):
    frame = [pick.uniform(0, 255) for _ in range(3)]
    tint = [float(pick.randint(0, 255)) for _ in range(3)]
    gain = pick.choice([0.0, 0.5, 1.0, 3.2, 40.0])
    tinted.append([frame, tint, gain, tl.tinted(frame, tint, gain)])

odd = [None, 1, 'x', [], [0, 0, 1, 1], [1, 1, 0, 0], [-1, 0.12345, 0.5, 9], ['0.25', 0, '1', 1],
       [0, 0, 1], [None, 0, 1, 1], [0.1, 0.2, 0.3, 0.4, 0.5]]
regions = [[v, tl.region_of(v)] for v in odd]
gains = [[v, tl.gain_of(v)] for v in [None, 1, 0, -4, 3.2, '2.5', 'x', 1000, [1]]]




with open('maps/conference_room.json') as f:
    records = json.load(f)['things']
import editor.things as things_module  # noqa: E402
things = [things_module.Thing.from_dict(r) for r in records]
lights = tl.TextureLights()
lights.start(things)
colours = lambda: [t.properties.get('colour') for t in things]  # noqa: E731
run = []
for step in range(40):
    if step == 7:
        lights.set_tint(next(t for t in things if lights.follows(t)), (255.0, 128.0, 300.0))
    for _ in range(3):
        lights.update(1 / 120)
    run.append(colours())
    if step == 20:
        saved = json.loads(json.dumps(lights.snapshot()))
after = tl.TextureLights()
lights.stop()
after.start(things)
after.restore(saved)
restored = colours()

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, 'cases.json'), 'w') as f:
    json.dump({'pictures': pictures, 'tinted': tinted, 'regions': regions, 'gains': gains,
               'run': run, 'saved': saved, 'restored': restored}, f, separators=(',', ':'))
print(len(pictures), 'pictures', len(run), 'steps', sum(p[2] is not None for p in pictures))
