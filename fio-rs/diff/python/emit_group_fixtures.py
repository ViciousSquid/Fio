"""Emit per-tick brush-group state (engine/logic_groups.py) for fio-diff's
``brush_groups`` test.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_group_fixtures.py [--ticks N]

Writes ``fio-rs/diff/fixtures/groups/<case>.json``. Each case is a map, an
optional player position set just after Play starts, and inputs fired (by
name, as the console's ``ent_fire``) before a tick; no keys are held. Layout::

    {"map": ..., "ticks": N, "player": [x, y, z] or null,
     "fires": [[tick, name, input, parameter], ...],
     "brushes": [brush index, ...],      # every grouped brush, in map order
     "things": [thing index, ...],       # every grouped thing
     "frames": [{"t": 1,
                 "b": [[i, x, y, z, angle], ...],   # position_of, spin angle
                 "e": [[i, x, y, z], ...],          # thing positions
                 "m": [[i, cx, cy, cz, ax, ay, az, angle] or [i], ...],
                     # each carried or turning model's collision proxy
                     # (CarriedModels.runtime_entries, by thing index;
                     # [i]: where it was built)
                 "p": [x, y, z], "ground": brush index or -1 / -2}, ...]}

A frame lists only what changed since the frame before.
"""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'groups'))

CASES = {
    'brush_groups': ('fio-rs/diff/maps/brush_groups.json', None,
                     [[5, 'Gate', 'Open', ''], [5, 'Slide', 'Open', '']]),
    # The player riding a turning model (Rotate on) off its pivot: its
    # collision proxy turns, and carries them round.
    'brush_groups_turner': ('fio-rs/diff/maps/brush_groups.json', [-180.0, 94.0, -250.0], []),
    'Lift_1970s_Test': ('maps/Lift_1970s_Test.json', [0.0, 66.0, -64.0],
                        [[5, 'Lift', 'SetPathTarget', 'Lift_F2'], [5, 'Lift_Go', 'Trigger', '']]),
    'Elevator_Test': ('maps/Elevator_Test.json', [0.0, 50.0, 400.0],
                      [[5, 'Lift', 'SetPathTarget', 'Floor2'], [5, 'Lift_Go', 'Trigger', '']]),
}


def _grouped(props):
    return isinstance(props, dict) and str(props.get('brush_group') or '').strip() != ''


def snapshot(session, last, tick, brushes, things):
    from engine import brush_placement
    logic = session.logic
    table = logic.mover_runtime._movers()
    state = session.state
    frame = {'t': tick}
    rows = []
    for i in brushes:
        brush = state.brushes[i]
        spin = brush_placement.runtime_spin(brush)
        rec = [i] + [float(v) for v in table.position_of(brush)] + [
            float(spin[3]) if spin is not None else 0.0]
        if last.get(('b', i)) != rec:
            last[('b', i)] = rec
            rows.append(rec)
    if rows:
        frame['b'] = rows
    rows = []
    for i in things:
        rec = [i] + [float(v) for v in state.things[i].pos[:3]]
        if last.get(('e', i)) != rec:
            last[('e', i)] = rec
            rows.append(rec)
    if rows:
        frame['e'] = rows
    models = logic.mover_runtime.groups.models
    entries = models.runtime_entries
    rows = []
    for item in models._carried:
        proxy, thing = item[0], item[1]
        i = next(k for k, t in enumerate(state.things) if t is thing)
        entry = entries.get(id(proxy))
        rec = [i] + ([float(v) for v in entry[1]] if entry is not None else [])
        if last.get(('m', i)) != rec:
            last[('m', i)] = rec
            rows.append(rec)
    if rows:
        frame['m'] = rows
    player = logic.player_runtime.player
    p = [float(player.pos.x), float(player.pos.y), float(player.pos.z)]
    if last.get('p') != p:
        last['p'] = p
        frame['p'] = p
    ground = getattr(player, 'ground_object', None)
    code = -1
    if ground is not None:
        code = -2
        for i, brush in enumerate(state.brushes):
            if brush is ground:
                code = i
                break
    if last.get('ground') != code:
        last['ground'] = code
        frame['ground'] = code
    return frame


def trace(app, level, at, fires, ticks):
    import time
    import glm
    import numpy as np
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    state = session.state
    brushes = [i for i, b in enumerate(state.brushes) if _grouped(b)]
    things = [i for i, t in enumerate(state.things) if _grouped(getattr(t, 'properties', None))]
    result = {'map': level, 'ticks': ticks, 'player': at, 'fires': fires,
              'brushes': brushes, 'things': things, 'frames': []}
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    last = {}
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        session.start_play()
        logic = session.logic
        if at is not None:
            player = logic.player_runtime.player
            player.pos = glm.vec3(*at)
            player.velocity = glm.vec3(0.0)
        for tick in range(1, ticks + 1):
            for t, name, inp, param in fires:
                if t == tick:
                    entity = state.find_entity_by_name(name)
                    target_id = (entity.properties.get('id', '') if hasattr(entity, 'properties')
                                 else entity.get('id', ''))
                    logic.io_manager._execute_input(name, inp, param, 'console', target_id=target_id)
            clock[0] += 1.0 / 60.0
            session.step(1)
            result['frames'].append(snapshot(session, last, tick, brushes, things))
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('cases', nargs='*')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default=OUT)
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, os.path.join(REPO, 'tools'))
    sys.path.insert(0, HERE)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(args.out, exist_ok=True)
    for name in (args.cases or list(CASES)):
        level, at, fires = CASES[name]
        result = trace(app, level, at, fires, args.ticks)
        path = os.path.join(args.out, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        print("%s  (%d bytes)" % (name, os.path.getsize(path)))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
