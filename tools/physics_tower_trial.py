"""A tower of physics brushes blown over, in the real game.

Eight wooden crates -- each a brush made prop_physics
(:mod:`engine.physics.brush_body`), every one a little different in size,
so every one weighs what its size makes it -- stand stacked in a big room.
An explosive oil barrel stands at the tower's foot. It is set alight (its
health shot away: a fixed fuse), burns, and explodes, knocking the bottom
of the tower out; the game runs its own fixed ticks throughout. The barrel
is a husk (it stays, whole); ``run_trial(app, wreck='pieces')`` has one
that breaks into shards instead. What is measured:

* the tower stood still before the blast (it was built to stand), and
  while the barrel burned beside it;
* the blast throws the crates and they tumble -- turned, not just slid;
* they come to rest on the floor, inside the room, drawn where their
  bodies are;
* after play every crate is back where it was built.

Run as a script it also takes screenshots (it needs an OpenGL context: a
display, or Xvfb), writes the level to ``maps/physics_test.json`` to
open in the editor, and writes ``report.json``::

    xvfb-run -a python tools/physics_tower_trial.py out/
"""

import json
import math
import os
import sys
import time

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if REPO_ROOT not in sys.path:
    sys.path.insert(0, REPO_ROOT)

TICK = 1.0 / 60.0
MAP_PATH = os.path.join(REPO_ROOT, 'maps', 'physics_test.json')
TEXTURE = 'WoodenCrate_512.jpg'
#: The crates bottom to top: (width, height, depth, x and z offsets): a
#: little different each, a little off centre.
CRATES = (
    (76.0, 64.0, 72.0, 0.0, 0.0),
    (70.0, 60.0, 74.0, 3.0, -2.0),
    (66.0, 66.0, 64.0, -2.0, 3.0),
    (72.0, 56.0, 66.0, 2.0, 1.0),
    (60.0, 62.0, 62.0, -3.0, -2.0),
    (64.0, 54.0, 58.0, 1.0, 2.0),
    (56.0, 58.0, 60.0, -1.0, -3.0),
    (52.0, 52.0, 54.0, 2.0, 1.0),
)
#: The barrel at the tower's foot, a little to one side; how long it burns
#: and how hard it goes.
BARREL_AT = (-78.0, 0.0, 34.0)
BURN_TIME = 2.5
BLAST_RADIUS = 300.0
BLAST_FORCE = 420.0
SECONDS = 4.0
#: Where the player stands to watch (x, z) and how far up they look.
CAMERA = (130.0, 440.0, 0.32)
#: Shots after it catches fire, then after the blast, in ticks.
BURN_SHOTS = ((40, 'burning'),)
SHOTS = ((3, 'blast'), (12, 'thrown'), (30, 'tumbling'), (60, 'falling'), (230, 'settled'))


def _tower():
    from engine.physics import brush_body
    from tests.helpers.worlds import box_brush
    from engine import brush_geometry as bg
    crates, y = [], 0.0
    for k, (w, h, d, ox, oz) in enumerate(CRATES):
        crate = box_brush('crate_%d' % k, (ox, y + h * 0.5, oz), (w, h, d))
        crate['textures'] = {tag: TEXTURE for tag in bg.FACE_TAGS}
        brush_body.make(crate)
        crates.append(crate)
        y += h
    return crates


def level(wreck='husk'):
    """The room, the tower and the barrel: a husk (it stays, whole), or with
    *wreck* ``'pieces'`` one that breaks and throws six shards."""
    from editor.things import Light, PlayerStart
    from engine.prop_entity import Prop
    from tests.helpers.worlds import level_data, make_thing, room
    things = [
        make_thing(PlayerStart, 'spawn', (0.0, 40.0, 560.0)),
        make_thing(Light, 'lamp', (200.0, 600.0, 300.0), intensity=1.8, radius=1600.0),
        make_thing(Light, 'fill', (-300.0, 300.0, -200.0), intensity=0.8, radius=1200.0),
        make_thing(Prop, 'barrel', BARREL_AT, model_path='assets/models/Oil_Drum.obj',
                   explosive=True, explosive_health=20, explosion_damage=0,
                   explosion_radius=BLAST_RADIUS, explosion_force=BLAST_FORCE,
                   explosion_shake=0.0, burn_time=BURN_TIME, fuse='fixed',
                   wreck=wreck, husk_time=30.0, debris=6, scorch=True,
                   physics_enabled=True, gravity=True, no_collision=False),
    ]
    return level_data(brushes=room(size=2000.0, height=768.0) + _tower(), things=things)


def _crates(session):
    return [b for b in session.state.brushes if str(b.get('name', '')).startswith('crate_')]


def run_trial(app, out_dir=None, render=False, wreck='husk'):
    """Run the trial; return its report (``report['passed']``). *wreck*: the
    barrel's (:func:`level`)."""
    import glm
    import numpy as np
    import engine.entity_table as entity_table
    from engine import brush_placement
    from tests.helpers.session import FioTestSession

    clock = [entity_table._CLOCK_ORIGIN + 1000.0]
    real_clock = time.perf_counter
    time.perf_counter = lambda: clock[0]
    session = FioTestSession(app, level(wreck), size=(1280, 720))
    report = {'passed': True, 'wreck': wreck, 'shots': [], 'crates': []}
    try:
        try:
            session.view.sysmon.set_active(False)
        except AttributeError:
            pass
        session.start_play()
        logic = session.logic
        physics = logic.session_runtime.physics_world
        if physics is None:
            raise RuntimeError('physics is off: the trial needs it')
        player = logic.player_runtime.player

        def tick(n=1):
            for _ in range(n):
                clock[0] += TICK
                session.step(1)

        def shot(name):
            if not render or out_dir is None:
                return
            from PIL import Image
            session.publish()
            session.paint()
            path = os.path.join(out_dir, name + '.png')
            Image.fromarray(session.paint()).save(path)
            report['shots'].append(os.path.basename(path))

        def look():
            player.pos = glm.vec3(CAMERA[0], player.pos.y, CAMERA[1])
            player.velocity = glm.vec3(0.0, 0.0, 0.0)
            player.angle = math.atan2(-CAMERA[0], -CAMERA[1])    # at the tower
            player.pitch = CAMERA[2]

        crates = _crates(session)
        authored = [list(brush_placement.world_box(c)[:3]) for c in crates]
        look()
        tick(60)                                  # it stands
        look()
        tick(1)
        before = [list(brush_placement.world_box(c)[:3]) for c in crates]
        stood = max(math.dist(a, b) for a, b in zip(authored, before))
        shot('0_before')

        barrel = next(t for t in session.state.things
                      if t.properties.get('name') == 'barrel')
        explosions = logic.explosion_runtime
        explosions.damage_prop(barrel, 20)         # its health gone: it catches
        burned = 0
        while id(barrel) in explosions.burning:
            look()
            tick(1)
            burned += 1
            for when, label in BURN_SHOTS:
                if burned == when:
                    shot('1_%s' % label)
            if burned > int((BURN_TIME + 1.0) / TICK):
                raise RuntimeError('the barrel never went off')
        during = [list(brush_placement.world_box(c)[:3]) for c in crates]
        stood_burning = max(math.dist(a, b) for a, b in zip(before, during))
        report['burned_seconds'] = round(burned * TICK, 2)
        before = during
        turned_most = [0.0] * len(crates)
        for k in range(1, int(SECONDS / TICK) + 1):
            look()
            tick(1)
            for n, c in enumerate(crates):
                spin = brush_placement.runtime_spin(c)
                if spin is not None:
                    turned_most[n] = max(turned_most[n], float(spin[3]))
            for when, label in SHOTS:
                if k == when:
                    shot('%d_%s' % (SHOTS.index((when, label)) + 2, label))

        for n, c in enumerate(crates):
            entity = c.get('_physics_entity')
            body = physics.get_body(entity)
            box = brush_placement.world_bounds(c)
            centre = list(brush_placement.world_box(c)[:3])
            moved = math.dist(before[n], centre)
            row = {
                'name': c['name'],
                'mass': round(float(entity.properties['mass']), 2),
                'moved': round(moved, 1),
                'turned_most': round(turned_most[n], 1),
                'end': [round(v, 1) for v in centre],
                'drawn_at_body': bool(np.allclose(centre, body.centre, atol=0.5)),
                'resting': not body.awake,
            }
            row['checks'] = {
                'thrown': moved > 40.0,
                'on or above the floor': box[1] > -2.0,
                'inside the room': abs(centre[0]) < 1000.0 and abs(centre[2]) < 1000.0,
                'drawn where its body is': row['drawn_at_body'],
            }
            report['crates'].append(row)
        report['stood_before_blast'] = round(stood, 2)
        report['tumbled'] = sum(1 for t in turned_most if t > 45.0)
        checks = {
            'the tower stood before the blast': stood < 2.0,
            'and while the barrel burned': stood_burning < 2.0,
            'most crates tumbled (turned over 45 degrees)': report['tumbled'] >= len(crates) // 2,
        }
        session.stop_play()
        after = [list(brush_placement.world_box(c)[:3]) for c in _crates(session)]
        checks['back where built after play'] = all(
            math.dist(a, b) < 1e-6 for a, b in zip(authored, after))
        report['checks'] = checks
        report['passed'] = all(checks.values()) and all(
            all(r['checks'].values()) for r in report['crates'])
    finally:
        time.perf_counter = real_clock
        try:
            session.close()
        except Exception as exc:                     # reported, not hidden
            report['close_error'] = repr(exc)
    return report


def save_map(path=MAP_PATH):
    with open(path, 'w') as fh:
        json.dump(level(), fh, indent=1)
    return path


def main(argv):
    out_dir = argv[1] if len(argv) > 1 else 'physics_tower_trial'
    os.makedirs(out_dir, exist_ok=True)
    os.chdir(REPO_ROOT)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication(sys.argv)
    save_map()
    render = app.platformName() != 'offscreen'
    report = run_trial(app, out_dir, render=render)
    with open(os.path.join(out_dir, 'report.json'), 'w') as fh:
        json.dump(report, fh, indent=2)
    print(json.dumps(report, indent=2))
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv))
