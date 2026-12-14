"""Emit Soma fixtures: what Play start leaves of each body, and
`rigid.world_contacts` at a lattice of probe points around the bodies.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_soma_fixtures.py --out fio-rs/diff/fixtures/soma maps/_SHOWCASE.json

Read by `fio-rs/crates/fio-diff/tests/soma_start.rs`.
"""
import os, sys, json, argparse
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))


def main():
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    from engine.physics import rigid
    parser = argparse.ArgumentParser()
    parser.add_argument('--out', required=True)
    parser.add_argument('levels', nargs='+')
    args = parser.parse_args()
    app = QApplication.instance() or QApplication([])
    os.makedirs(args.out, exist_ok=True)
    for level in args.levels:
        session = FioTestSession(app, level, size=(160, 120))
        session.publish()
        things = session.state.things
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        soma._pack()
        rows = soma._rows
        bodies = []
        for i, e in enumerate(soma._entities):
            bodies.append({
                'thing': things.index(e), 'kind': int(rows.kind[i]),
                'half': rows.half[i].tolist(), 'position': rows.position[i].tolist(),
                'orientation': rows.orientation[i].tolist(), 'awake': bool(rows.awake[i]),
                'support': int(soma._support[i]), 'inactive': bool(soma._inactive[i]),
            })
        # Probe points: around each body, a lattice reaching under and beside it.
        pts = []
        steps = (-1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5)
        for i in range(len(soma._entities)):
            c, h = rows.position[i], rows.half[i]
            for a in steps:
                for b in (-3.0, -1.25, -1.0, -0.5, 0.0, 0.5):
                    for d in steps:
                        pts.append([c[0] + a * h[0], c[1] + b * h[1], c[2] + d * h[2]])
        points = np.array(pts).reshape(-1, 3)
        before = points + np.array([0.0, 1.0, 0.0])
        depth, normal = rigid.world_contacts(soma.spatial_grid, points, before)
        centres = np.repeat(rows.position, len(steps) * 6 * len(steps), axis=0)
        depth_c, normal_c = rigid.world_contacts(soma.spatial_grid, points, before, centres=centres)
        doc = {'level': level, 'bodies': bodies, 'points': points.tolist(),
               'depth': depth.tolist(), 'normal': normal.tolist(),
               'depth_centres': depth_c.tolist(), 'normal_centres': normal_c.tolist()}
        name = os.path.splitext(os.path.basename(level))[0] + '.json'
        with open(os.path.join(args.out, name), 'w') as f:
            json.dump(doc, f)
        print(level, len(bodies), 'bodies', len(pts), 'points', int((depth > 0).sum()), 'in contact',
              'awake', [b['thing'] for b in bodies if b['awake']])
        session.stop_play() if hasattr(session, 'stop_play') else None


main()
sys.stdout.flush()
os._exit(0)
