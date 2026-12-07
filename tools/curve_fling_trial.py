"""Physics objects flung at a curve, in the real game: they hit it.

A Bevel -- a curved wall, a quarter arc 256 high -- stands in a big room. A
physics Prop is thrown at the middle of its concave face, in Play, through
the game's own fixed ticks, and its path is measured against the curve:

* ``ball`` and ``drum``: the curve collides (Collision on, as made). The
  body must never pass the curved surface -- its centre stays on the
  thrower's side -- and it must be turned back: it ends on that side,
  moving away from the wall or at rest at its foot.
* ``control``: the same ball and throw with the curve's Collision off
  (Properties > Collision). It must fly straight through. This is what makes
  the first two mean something: the measurement can see a body pass through.

Run as a script it also takes screenshots (it needs an OpenGL context: a
display, or Xvfb) and writes ``report.json`` and ``report.md``::

    xvfb-run -a python tools/curve_fling_trial.py out/

and exits non-zero when a check fails.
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
#: The curve's box: a Bevel from it runs from (-128, 128) round the corner at
#: (128, 128) to (128, -128) (x, z), its concave face towards -x, -z.
CURVE_LO = (-128.0, 0.0, -128.0)
CURVE_HI = (128.0, 256.0, 128.0)
#: Where on the face the throw is aimed (height), from how far, how fast.
AIM_HEIGHT = 110.0
THROW_FROM = 520.0
SPEED = 900.0
SECONDS = 2.5
#: The scenarios: name, model, the curve's Collision, extra Prop settings.
SCENARIOS = (
    ('ball', 'assets/models/ball.obj', True, {'bounciness': 0.5}),
    ('drum', 'assets/models/Oil_Drum_Grey.obj', True, {}),
    # However heavy a body is, the curve stops it: a curve is world
    # geometry, which nothing pushes aside.
    ('heavy_drum', 'assets/models/Oil_Drum_Grey.obj', True, {'mass': 5000.0}),
    ('heaviest_ball', 'assets/models/ball.obj', True,
     {'bounciness': 0.5, 'mass': 1.0e7}),
    ('control', 'assets/models/ball.obj', False, {'bounciness': 0.5}),
)
#: The curve's texture: one that shows its shape in the screenshots.
CURVE_TEXTURE = 'foxhex.jpg'
#: Shots after the throw, in ticks.
SHOTS = ((0, 'thrown'), (14, 'at_the_wall'), (30, 'after'), (120, 'later'))


def _curve(solid):
    from engine import patch_geometry, patch_tools
    curve = patch_tools.shape_curve('bevel', CURVE_LO, CURVE_HI, texture=CURVE_TEXTURE)
    curve['name'] = 'curved_wall'
    patch_geometry.set_solid(curve, solid)
    return curve


def _aim(curve):
    """The point of the curve's surface the throw is aimed at, and the unit
    normal there towards the thrower (x, z). A curve draws one side, the
    side its normals face, so the throw comes from that side (here the
    convex one) where the camera can see the face it meets."""
    import numpy as np
    from engine import patch_geometry
    verts, normals = patch_geometry.collision_triangles(curve)
    centres = verts.mean(axis=1)
    # The middle of the arc: u = 0.5.
    mid = 0.25 * np.array([-128.0, 128.0]) + 0.5 * np.array([128.0, 128.0]) \
        + 0.25 * np.array([128.0, -128.0])
    target = np.array([mid[0], AIM_HEIGHT, mid[1]])
    normal = np.array([1.0, 0.0, 1.0]) / math.sqrt(2.0)
    # Check the mesh agrees: the triangle nearest the aim faces the thrower.
    nearest = int(np.argmin(np.linalg.norm(centres - target, axis=1)))
    facing = float(np.dot(normals[nearest], normal))
    return target, normal, facing


def _level(name, model, solid, extra):
    from editor.things import Light, PlayerStart
    from engine.prop_entity import Prop
    from tests.helpers.worlds import level_data, make_thing, room
    curve = _curve(solid)
    target, normal, _facing = _aim(curve)
    start = target + normal * THROW_FROM
    things = [
        make_thing(PlayerStart, 'spawn', (-900.0, 40.0, 300.0)),
        make_thing(Light, 'lamp', (-300.0, 400.0, -300.0), intensity=1.8, radius=1600.0),
        # Lighting the curved face the throw meets.
        make_thing(Light, 'face_lamp', (float(target[0] + normal[0] * 260.0), 220.0,
                                        float(target[2] + normal[2] * 260.0)),
                   intensity=2.4, radius=900.0),
        make_thing(Prop, 'projectile', (float(start[0]), float(start[1]), float(start[2])),
                   model_path=model, physics_enabled=True, gravity=True,
                   no_collision=False, **extra),
    ]
    return level_data(brushes=room(size=2400.0, height=600.0) + [curve], things=things)


def _named(session, name):
    return next(t for t in session.state.things if t.properties.get('name') == name)


def run_scenario(app, name, model, solid, extra, out_dir=None, render=False):
    """Throw one body at the curve; return what happened."""
    import glm
    import numpy as np
    import engine.entity_table as entity_table
    from tests.helpers.session import FioTestSession

    clock = [entity_table._CLOCK_ORIGIN + 1000.0]
    real_clock = time.perf_counter
    time.perf_counter = lambda: clock[0]
    session = FioTestSession(app, _level(name, model, solid, extra), size=(960, 540))
    entry = {'scenario': name, 'model': os.path.basename(model),
             'curve_collides': solid, 'shots': []}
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
        curve = next(b for b in session.state.brushes if b.get('name') == 'curved_wall')
        target, normal, facing = _aim(curve)
        entry['mesh_faces_the_throw'] = round(facing, 3)
        proxies = [b for b in logic.collision_runtime.world_collision_brushes()
                   if b.get('_curve_collision') is not None]
        entry['curve_collision_proxies'] = len(proxies)

        def tick(n=1):
            for _ in range(n):
                clock[0] += TICK
                session.step(1)

        def shot(label):
            if not render or out_dir is None:
                return
            from PIL import Image
            session.publish()
            session.paint()
            path = os.path.join(out_dir, '%s_%s.png' % (name, label))
            Image.fromarray(session.paint()).save(path)
            entry['shots'].append(os.path.basename(path))

        # The camera: behind the thrower and to one side, looking at the
        # curved face the body is thrown at.
        side = np.array([normal[2], 0.0, -normal[0]])
        eye = target + normal * 400.0 + side * 280.0
        player.pos = glm.vec3(float(eye[0]), float(player.pos.y), float(eye[2]))
        look = target + normal * 120.0 - eye
        player.angle = math.atan2(look[0], look[2])
        player.pitch = -0.05
        player.velocity = glm.vec3(0.0, 0.0, 0.0)
        tick(2)

        prop = _named(session, 'projectile')
        body = physics.get_body(prop)
        if body is None:
            raise RuntimeError('the projectile has no physics body')
        # Thrown so that, falling under gravity, it reaches the aim point.
        start = np.array([float(v) for v in body.centre])
        gap = target - start
        flight = THROW_FROM / SPEED
        g = abs(float(physics.gravity))
        velocity = gap / flight
        velocity[1] = (gap[1] + 0.5 * g * flight * flight) / flight
        physics.wake(prop, velocity=tuple(float(v) for v in velocity))
        entry['thrown_at'] = [round(float(v), 1) for v in velocity]

        from engine import patch_geometry
        faces, face_normals = patch_geometry.collision_triangles(curve)
        face_centres = faces.mean(axis=1)

        def side_of(p):
            """How far the centre is in front of the curved face, measured
            from the face's own triangle nearest it (seen from above);
            negative is behind it. Not from the plane through the aim
            point: a body rolling round a convex curve falls behind that
            plane while still in front of the curve."""
            p = np.asarray(p, dtype=np.float64)
            i = int(np.argmin(np.linalg.norm((face_centres - p)[:, [0, 2]], axis=1)))
            return float(np.dot(p - faces[i, 0], face_normals[i]))

        start_side = side_of(start)
        deepest = start_side
        closest_track = []
        speed_track = []                       # how fast into the wall
        ticks = int(SECONDS / TICK)
        for k in range(0, ticks + 1):
            if k:
                tick(1)
            c = np.array([float(v) for v in body.centre])
            s = side_of(c)
            deepest = min(deepest, s)
            closest_track.append(round(s, 1))
            speed_track.append(round(float(-np.dot(
                np.array([float(v) for v in body.velocity]), normal)), 1))
            for when, label in SHOTS:
                if k == when:
                    shot('%d_%s' % (SHOTS.index((when, label)) + 1, label))
        end = np.array([float(v) for v in body.centre])
        end_v = np.array([float(v) for v in body.velocity])
        half = np.array([float(v) for v in body.half_extents])
        reach = float(np.min(half))            # the body's thinnest half-width
        entry.update({
            'start_in_front': round(start_side, 1),
            'deepest': round(deepest, 1),
            'end_in_front': round(side_of(end), 1),
            'end_speed_into_wall': round(float(-np.dot(end_v, normal)), 1),
            'end_y': round(float(end[1]), 1),
            'half_width': round(reach, 1),
            'track': closest_track,
            'speed_into_wall': speed_track,
            'resting': bool(not body.awake),
        })
        if solid:
            checks = {
                "the curve has a collision mesh in Play": len(proxies) == 1,
                "the mesh faces the throw": facing > 0.9,
                # Its centre never gets past the surface: at worst it sinks
                # a little into it (half its thinnest width).
                "never passes through the curve": deepest > -0.5 * reach,
                "ends on the thrower's side": side_of(end) > 0.0,
                "turned back, or at rest at its foot":
                    float(np.dot(end_v, normal)) >= -1.0,
                "on or above the floor": float(end[1]) > -2.0,
            }
        else:
            checks = {
                "no collision mesh with Collision off": len(proxies) == 0,
                "flies straight through": side_of(end) < -200.0,
            }
        entry['checks'] = checks
        entry['passed'] = all(checks.values())
    finally:
        time.perf_counter = real_clock
        try:
            session.close()
        except Exception as exc:                     # reported, not hidden
            entry['close_error'] = repr(exc)
    return entry


def run_trial(app, out_dir=None, render=False):
    report = {'scenarios': [], 'passed': True}
    for name, model, solid, extra in SCENARIOS:
        entry = run_scenario(app, name, model, solid, extra, out_dir, render)
        report['scenarios'].append(entry)
        report['passed'] = report['passed'] and entry['passed']
    return report


def markdown(report):
    mark = {True: 'pass', False: '**FAIL**'}
    lines = ['# Curve fling trial: %s' % ('passed' if report['passed'] else 'FAILED'), '',
             '"In front" is how far the body\'s centre is in front of the curved '
             'face (from the face\'s nearest triangle); negative is behind it.', '',
             '| throw | curve collides | starts in front | deepest | ends in front '
             '| ends at y | at rest |', '|---|---|---|---|---|---|---|']
    for e in report['scenarios']:
        lines.append('| %s (%s) | %s | %.1f | %.1f | %.1f | %.1f | %s |' % (
            e['scenario'], e['model'], 'yes' if e['curve_collides'] else 'no',
            e['start_in_front'], e['deepest'], e['end_in_front'], e['end_y'],
            'yes' if e['resting'] else 'no'))
    lines.append('')
    for e in report['scenarios']:
        lines += ['## %s' % e['scenario'], '']
        for check, ok in e['checks'].items():
            lines.append('- %s: %s' % (check, mark[ok]))
        lines.append('')
    return '\n'.join(lines)


def main(argv):
    out_dir = argv[1] if len(argv) > 1 else 'curve_fling_trial'
    os.makedirs(out_dir, exist_ok=True)
    out_dir = os.path.abspath(out_dir)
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
    print(text)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv))
