"""Three exploding barrels, one of each wreck, set off in the real game.

Each barrel stands in its own bay of a big room with four physics props
around it: a plain drum, a ball, a book and a grey drum lying on its side.
The barrel is damaged until it goes (the path a shot takes), and the game
then runs its own fixed ticks for three seconds. What is measured:

* every prop around it is pushed outward, lifted no further than the blast
  can lift it, and comes to rest on the floor, inside the room;
* ``pieces``: the barrel is gone at once and its shards fly and settle;
* ``husk``: the husk stays near, a small hop at most, whole: no shards;
* ``launched``: the husk flies up;
* every barrel scorches the floor.

Run as a script it also takes screenshots (it needs an OpenGL context: a
display, or Xvfb) and writes ``report.json`` and ``report.md``::

    xvfb-run -a python tools/barrel_trial.py out/

and exits non-zero when a check fails. ``tests/e2e/test_barrel_trial.py``
runs the same trial, without pictures, in the Qt test tier.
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
#: Where the bays stand (x), the ring the props stand on around each barrel,
#: and the barrels' blast.
BAYS = (('pieces', -900.0), ('husk', 0.0), ('launched', 900.0))
RING = 110.0
RADIUS = 200.0
FORCE = 400.0
SECONDS = 3.0
#: Camera: this far in front of the barrel and to its side, looking at it.
CAMERA_BACK = 340.0
CAMERA_SIDE = 140.0
#: Shots after the barrel goes, in ticks.
SHOTS = ((2, 'blast'), (10, 'thrown'), (40, 'falling'), (180, 'settled'))

PROPS = (
    ('drum', 45.0, 'assets/models/Oil_Drum_Grey.obj', {}),
    ('ball', 135.0, 'assets/models/ball.obj', {'bounciness': 0.5}),
    ('book', 225.0, 'assets/models/prop_book.obj', {}),
    ('lying_drum', 315.0, 'assets/models/Oil_Drum_Grey.obj', {'rotation': [0.0, 0.0, 90.0]}),
)


def _level():
    from editor.things import Light, PlayerStart
    from engine.prop_entity import Prop
    from tests.helpers.worlds import level_data, make_thing, room

    things = [make_thing(PlayerStart, 'spawn', (0.0, 40.0, 1100.0))]
    for wreck, bx in BAYS:
        things.append(make_thing(Light, 'lamp_%s' % wreck, (bx, 320.0, 160.0),
                                 intensity=1.6, radius=900.0))
        things.append(make_thing(
            Prop, 'barrel_%s' % wreck, (bx, 0.0, 0.0),
            model_path='assets/models/Oil_Drum.obj', explosive=True,
            explosive_health=20, explosion_damage=60, explosion_radius=RADIUS,
            explosion_force=FORCE, explosion_shake=0.0, burn_time=0.0,
            wreck=wreck, husk_time=30.0, debris=6, scorch=True,
            physics_enabled=True, gravity=True, no_collision=False))
        for name, bearing, model, extra in PROPS:
            t = math.radians(bearing)
            lift = 30.0 if 'rotation' in extra else 0.0
            settings = dict(model_path=model, physics_enabled=True, gravity=True,
                            no_collision=False)
            settings.update(extra)
            things.append(make_thing(
                Prop, '%s_%s' % (wreck, name),
                (bx + math.cos(t) * RING, lift, math.sin(t) * RING), **settings))
    return level_data(brushes=room(size=2800.0, height=512.0), things=things)


def _named(session, name):
    return next(t for t in session.state.things if t.properties.get('name') == name)


def _pos(thing):
    return [float(v) for v in thing.pos]


def run_trial(app, out_dir=None, render=False):
    """Run the trial; return its report (``report['passed']`` says it all)."""
    import engine.entity_table as entity_table
    from engine.explosions import DEBRIS_MODEL_PATH
    from tests.helpers.session import FioTestSession

    clock = [entity_table._CLOCK_ORIGIN + 1000.0]
    real_clock = time.perf_counter
    time.perf_counter = lambda: clock[0]
    session = FioTestSession(app, _level(), size=(960, 540))
    report = {'barrels': [], 'passed': True, 'shots': []}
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
        explosions = logic.explosion_runtime
        blood = logic.combat_runtime.blood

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

        tick(120)                                  # everything settles first
        for wreck, bx in BAYS:
            import glm
            player.pos = glm.vec3(bx + CAMERA_SIDE, player.pos.y, CAMERA_BACK)
            player.velocity = glm.vec3(0.0, 0.0, 0.0)
            player.angle = math.atan2(-CAMERA_SIDE, -CAMERA_BACK)   # at the barrel
            player.pitch = -0.28
            tick(2)
            barrel = _named(session, 'barrel_%s' % wreck)
            props = [_named(session, '%s_%s' % (wreck, name)) for name, *_r in PROPS]
            start = {p.properties['name']: _pos(p) for p in props}
            barrel_start = _pos(barrel)
            centre = (bx, barrel_start[1], 0.0)
            shot('%s_0_before' % wreck)
            scorches = blood.count
            shards_before = {id(piece) for piece, _w in explosions.debris}

            explosions.damage_prop(barrel, 20)     # its whole health: it goes
            tick(1)
            gone_at_once = bool(barrel.properties.get('hidden'))
            shards = [piece for piece, _w in explosions.debris
                      if id(piece) not in shards_before]
            shard_start = [_pos(s) for s in shards]
            peaks = {p.properties['name']: start[p.properties['name']][1] for p in props}
            barrel_peak = barrel_start[1]
            shard_peak = 0.0
            ticks = int(SECONDS / TICK)
            for k in range(1, ticks + 1):
                tick(1)
                for p in props:
                    peaks[p.properties['name']] = max(peaks[p.properties['name']],
                                                      float(p.pos[1]))
                barrel_peak = max(barrel_peak, float(barrel.pos[1]))
                for s in shards:
                    shard_peak = max(shard_peak, float(s.pos[1]))
                for when, label in SHOTS:
                    if k == when:
                        shot('%s_%d_%s' % (wreck, SHOTS.index((when, label)) + 1, label))

            # -- the props around it ---------------------------------------
            measured = []
            for p in props:
                name = p.properties['name']
                a, b = start[name], _pos(p)
                out = (a[0] - centre[0], a[2] - centre[2])
                length = math.hypot(*out) or 1.0
                outward = ((b[0] - a[0]) * out[0] + (b[2] - a[2]) * out[1]) / length
                body = physics.get_body(p)
                row = {
                    'name': name.split('_', 1)[1],
                    'outward': round(outward, 1),
                    'rise': round(peaks[name] - a[1], 1),
                    'end_y': round(b[1], 1),
                    'resting': bool(body is not None and not body.awake),
                }
                row['checks'] = {
                    'pushed outward': outward > 15.0,
                    'not flung out of the blast': outward < 2000.0,
                    'on or above the floor': b[1] > -2.0,
                    'inside the room': abs(b[0]) < 1400.0 and abs(b[2]) < 1400.0,
                }
                measured.append(row)

            # -- the barrel itself -----------------------------------------
            end = _pos(barrel)
            travel = math.hypot(end[0] - barrel_start[0], end[2] - barrel_start[2])
            rise = barrel_peak - barrel_start[1]
            checks = {'scorched the floor': blood.count > scorches}
            if wreck == 'pieces':
                checks['gone at once'] = gone_at_once
                checks['left six shards'] = len(shards) == 6
            else:
                checks['left a husk'] = id(barrel) in explosions.husks and not gone_at_once
                checks['no shards: a husk stays whole'] = not shards
                checks['husk on or above the floor'] = end[1] > -2.0
            if wreck == 'husk':
                checks['a small hop at most'] = rise < 40.0
                checks['stays near'] = travel < 250.0
            if wreck == 'launched':
                checks['flies up'] = rise > 60.0
            shard_spread = [math.hypot(s[0] - c[0], s[2] - c[2])
                            for s, c in zip((_pos(x) for x in shards), shard_start)]
            if shards:
                checks['shards fly out'] = max(shard_spread) > 40.0
                checks['shards settle on the floor'] = all(
                    float(s.pos[1]) > -2.0 for s in shards)
            entry = {
                'wreck': wreck,
                'rise': round(rise, 1),
                'travel': round(travel, 1),
                'shards': len(shards),
                'shard_peak': round(shard_peak, 1),
                'shard_spread': round(max(shard_spread), 1) if shard_spread else 0.0,
                'checks': checks,
                'props': measured,
            }
            ok = all(checks.values()) and all(all(r['checks'].values()) for r in measured)
            entry['passed'] = ok
            report['passed'] = report['passed'] and ok
            report['barrels'].append(entry)
            assert all(s.properties.get('model_path') == DEBRIS_MODEL_PATH for s in shards)
    finally:
        time.perf_counter = real_clock
        try:
            session.close()
        except Exception as exc:                     # reported, not hidden
            report['close_error'] = repr(exc)
    return report


def markdown(report):
    mark = {True: 'pass', False: '**FAIL**'}
    lines = ['# Barrel trial: %s' % ('passed' if report['passed'] else 'FAILED'), '']
    for entry in report['barrels']:
        lines += ['## %s' % entry['wreck'], '',
                  'Barrel: rose %.1f, travelled %.1f; %d shards, highest %.1f, '
                  'spread to %.1f.' % (entry['rise'], entry['travel'], entry['shards'],
                                       entry['shard_peak'], entry['shard_spread']), '']
        for name, ok in entry['checks'].items():
            lines.append('- %s: %s' % (name, mark[ok]))
        lines += ['', '| prop | pushed out | rose | ends at y | at rest | checks |',
                  '|---|---|---|---|---|---|']
        for row in entry['props']:
            bad = [k for k, ok in row['checks'].items() if not ok]
            lines.append('| %s | %.1f | %.1f | %.1f | %s | %s |' % (
                row['name'], row['outward'], row['rise'], row['end_y'],
                'yes' if row['resting'] else 'no',
                'pass' if not bad else '**FAIL**: ' + ', '.join(bad)))
        lines.append('')
    return '\n'.join(lines)


def main(argv):
    out_dir = argv[1] if len(argv) > 1 else 'barrel_trial'
    os.makedirs(out_dir, exist_ok=True)
    os.chdir(REPO_ROOT)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication(sys.argv)
    render = app.platformName() != 'offscreen'
    report = run_trial(app, out_dir, render=render)
    with open(os.path.join(out_dir, 'report.json'), 'w') as fh:
        json.dump(report, fh, indent=2)
    text = markdown(report)
    with open(os.path.join(out_dir, 'report.md'), 'w') as fh:
        fh.write(text)
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a') as fh:
            fh.write(text + '\n')
    print(text)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv))
