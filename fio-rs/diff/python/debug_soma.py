"""Debug: print Soma's bodies at Play start and per tick for one map.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_soma.py maps/_SHOWCASE.json [ticks]
"""
import os, sys, random, json
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))
sys.path.insert(0, HERE)

def main():
    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    from emit_trace_fixtures import _inputs
    app = QApplication.instance() or QApplication([])
    level = sys.argv[1]
    ticks = int(sys.argv[2]) if len(sys.argv) > 2 else 5
    session = FioTestSession(app, level, size=(160, 120))
    real = time.perf_counter, time.monotonic
    clock = [real[0]() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234); np.random.seed(1234)
    session.publish()
    things = session.state.things
    before = [list(map(float, t.pos)) for t in things]
    session.start_play()
    logic = session.logic
    soma = logic.session_runtime.physics_world
    print('physics_world', type(soma).__name__ if soma is not None else None)
    print('cutscene', bool(logic.cutscene_runtime.state), (logic.cutscene_runtime.state or {}).get('duration'))
    def dump(tag):
        if soma is None: return
        soma._pack()
        rows = soma._rows
        for i, e in enumerate(soma._entities):
            idx = things.index(e) if e in things else -1
            print(tag, 'row', i, 'thing', idx, type(e).__name__, getattr(e, 'name', None),
                  'kind', int(rows.kind[i]), 'half', rows.half[i].tolist(), 'off', soma._offset[i].tolist(),
                  'q', rows.orientation[i].tolist(), 'pos', rows.position[i].tolist(),
                  'vel', rows.velocity[i].tolist(), 'awake', bool(rows.awake[i]),
                  'phys', bool(soma._physics_enabled[i]), 'solid', bool(soma._solid[i]),
                  'inactive', bool(soma._inactive[i]), 'falls', bool(rows.falls[i]),
                  'mass', float(soma._mass[i]), 'mesh', bool(soma._meshed[i]),
                  'support', int(soma._support[i]), 'epos', list(map(float, e.pos)),
                  'erot', e.properties.get('rotation'))
    dump('start')
    for i, t in enumerate(things):
        now = list(map(float, t.pos))
        if now != before[i]:
            print('moved-at-start', i, before[i], now)
    for tick in range(1, ticks + 1):
        clock[0] += 1.0 / 60.0
        keys, mouse, shoot, use, fixture = _inputs(tick)
        session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        if soma is not None:
            rows = soma._rows
            aw = np.flatnonzero(rows.awake).tolist()
            print('tick', tick, 'steps', soma.physics_steps, 'awake', aw, 'held', getattr(logic.prop_runtime, 'held', None) is not None,
                  'cs', bool(logic.cutscene_runtime.state))
            for i in aw:
                print('   ', i, rows.position[i].tolist(), rows.velocity[i].tolist(), rows.orientation[i].tolist())
    dump('end')
    time.perf_counter, time.monotonic = real
main()
sys.stdout.flush()
os._exit(0)
