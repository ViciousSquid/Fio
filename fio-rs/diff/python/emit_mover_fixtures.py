"""Emit per-tick mover / door / interaction state for fio-sim's mover tests.

Run from the Python Fio repository root, as ``emit_trace_fixtures.py``:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_mover_fixtures.py [--ticks N] [--out DIR] [MAP ...]

Writes ``fio-rs/diff/fixtures/movers/<map>.json``. Same session, clock, seeds
and scripted input as ``emit_trace_fixtures.py`` (imported from it). Layout::

    {"map": ..., "ticks": N,
     "movers": [brush index, ...], "doors": [brush index, ...],
     "frames": [{"t": 1,
                 "m": [[row, x, y, z, progress, forward, rot_angle], ...],
                 "d": [[row, x, y, z, progress, code, open_timer, swing_now, swing_side], ...],
                 "hud": [message, key_name], "keys": [...],
                 "ground": brush index or -1 / -2 (terrain / other)}, ...]}

A frame lists only the rows / values that changed since the frame before.
"""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'movers'))


def snapshot(session, last, tick):
    logic = session.logic
    rt = logic.mover_runtime
    table = rt._movers()
    frame = {'t': tick}
    movers, doors = table.movers, table.doors
    rows = []
    for row in range(len(movers.index)):
        rec = [row] + movers.pos[row].tolist() + [
            float(movers.progress[row]), bool(movers.forward[row]),
            float(movers.rot_angle[row])]
        if last.get(('m', row)) != rec:
            last[('m', row)] = rec
            rows.append(rec)
    if rows:
        frame['m'] = rows
    rows = []
    for row in range(len(doors.index)):
        rec = [row] + doors.pos[row].tolist() + [
            float(doors.progress[row]), int(doors.code[row]),
            float(doors.open_timer[row]), float(doors.swing_now[row]),
            float(doors.swing_side[row])]
        if last.get(('d', row)) != rec:
            last[('d', row)] = rec
            rows.append(rec)
    if rows:
        frame['d'] = rows
    inter = logic.interaction_runtime
    hud = [inter.current_hud_message, inter.current_hud_key_name]
    if last.get('hud') != hud:
        last['hud'] = hud
        frame['hud'] = hud
    keys = sorted(str(k) for k in logic.player_runtime.collected_keys)
    if last.get('keys') != keys:
        last['keys'] = keys
        frame['keys'] = keys
    player = logic.player_runtime.player
    ground = getattr(player, 'ground_object', None)
    code = -1
    if ground is not None:
        code = -2
        for i, brush in enumerate(session.state.brushes):
            if brush is ground:
                code = i
                break
    if last.get('ground') != code:
        last['ground'] = code
        frame['ground'] = code
    return frame


def trace(app, level, ticks):
    import time
    import numpy as np
    from tests.helpers.session import FioTestSession
    from emit_trace_fixtures import _inputs
    session = FioTestSession(app, level, size=(160, 120))
    result = {'map': level, 'ticks': ticks, 'frames': []}
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    last = {}
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        try:
            session.start_play()
        except AssertionError:
            return result
        rt = session.logic.mover_runtime
        result['movers'] = [i for i, _ in rt.movers]
        result['doors'] = [i for i, _ in rt.doors]
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            keys, mouse, shoot, use, _ = _inputs(tick)
            session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
            result['frames'].append(snapshot(session, last, tick))
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('maps', nargs='*')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default=OUT)
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, os.path.join(REPO, 'tools'))
    sys.path.insert(0, HERE)
    import trace_play
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(args.out, exist_ok=True)
    for level in (args.maps or trace_play.MAPS):
        result = trace(app, level, args.ticks)
        name = os.path.splitext(os.path.basename(level))[0]
        path = os.path.join(args.out, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        print("%s  (%d bytes)" % (level, os.path.getsize(path)))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
