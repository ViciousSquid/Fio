"""Debug aid for the monster lane: run ``tools/trace_play.py``'s session and
print the monster AI's internals per tick (states, table modes, combat).

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_monsters.py [--ticks N] [--out FILE] MAP

Writes one JSON line per tick. Not a fixture emitter: nothing is committed.
"""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))


def _plain(value):
    import numpy as np
    if isinstance(value, dict):
        return {str(k): _plain(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [_plain(v) for v in value]
    if isinstance(value, (np.floating, np.integer, np.bool_)):
        return value.item()
    if isinstance(value, (int, float, str, bool)) or value is None:
        return value
    return repr(value)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('map')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default='-')
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, HERE)
    import time
    import numpy as np
    from PyQt5.QtWidgets import QApplication
    import emit_trace_fixtures as etf
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    session = FioTestSession(app, args.map, size=(160, 120))
    out = sys.stdout if args.out == '-' else open(args.out, 'w')
    real = time.perf_counter, time.monotonic
    clock = [real[0]() + 1000.0]
    time.perf_counter = time.monotonic = lambda: clock[0]
    random.seed(1234)
    np.random.seed(1234)
    session.publish()
    session.start_play()
    logic = session.logic
    ai = logic.monster_ai
    for tick in range(1, args.ticks + 1):
        clock[0] += 1.0 / 60.0
        keys, mouse, shoot, use, _ = etf._inputs(tick)
        session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
        pr = logic.player_runtime
        combat = logic.combat_runtime
        rec = {'t': tick, 'notarget': pr.notarget, 'health': pr.player_health,
               'armor': pr.player_armor, 'dead': pr.player_dead,
               'path': ai.table.path,
               'noise': len(combat._gunfire_events),
               'proj': int(getattr(combat._monster_projectiles, 'count', 0)),
               'weapon': _plain(getattr(combat, 'current_weapon', None)),
               'rand': random.getstate()[1][-1],
               'monsters': []}
        for i, thing in enumerate(session.state.things):
            if type(thing).__name__ != 'Monster':
                continue
            st = ai.monster_states.get(id(thing))
            row = ai.table.row_of.get(id(thing))
            rec['monsters'].append({
                'i': i, 'pos': [float(v) for v in thing.pos],
                'props': _plain({k: v for k, v in thing.properties.items()
                                 if k in ('angle', 'dead', 'awake', 'is_shooting', 'hidden',
                                          'alert_icon', 'health', '_vel_y', '_aggro_target',
                                          'disabled')}),
                'state': _plain(st),
                'mode': int(ai.table.mode[row]) if row is not None and row < ai.table.count else None,
                'stuck': _plain(ai._chase_stuck.get(id(thing)))})
        out.write(json.dumps(rec) + '\n')
    out.flush()
    time.perf_counter, time.monotonic = real
    os._exit(0)


if __name__ == '__main__':
    main()
