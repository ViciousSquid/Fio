"""Debug aid for the entity-table lane: the trace run of
``emit_trace_fixtures.py`` with, per frame, which of the two double-buffered
``EntityTable``s was published and how its sprite / model intern tables grew.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/debug_entity_interns.py --out DIR [--ticks N] [MAP ...]

Writes ``DIR/<map>.interns.json``: ``{"frames": [{"t", "table", "count",
"sprites": [new recipes...], "models": [new recipes...], "sprite_len",
"model_len"}]}`` (only frames where something grew or the table is first
seen). Not a fixture; nothing reads it but a person.
"""
import argparse
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))


def trace(app, level, ticks):
    import time
    import numpy as np
    from tests.helpers.session import FioTestSession
    import emit_trace_fixtures as emit
    session = FioTestSession(app, level, size=(160, 120))
    out = {'map': level, 'frames': []}
    tables = {}
    seen = {}

    def record(tick):
        with session.render_state() as state:
            etable = state.entity_table
            key = tables.setdefault(id(etable), len(tables))
            s0, m0 = seen.get(key, (0, 0))
            sprites, models = etable._sprite_recipes, etable._model_recipes
            if key not in seen or len(sprites) != s0 or len(models) != m0:
                out['frames'].append({
                    't': tick, 'table': key, 'count': int(etable.count),
                    'generation': int(etable.generation),
                    'full_reconciles': int(etable.full_reconciles),
                    'sprite_len': len(sprites), 'model_len': len(models),
                    'sprites': [repr(r) for r in sprites[s0:]],
                    'models': [repr(r) for r in models[m0:]],
                    'visible_is_all': bool(state.visible_thing_slots is etable.all_slots)})
            seen[key] = (len(sprites), len(models))

    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        record(0)
        try:
            session.start_play()
        except AssertionError:
            return out
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            keys, mouse, shoot, use, _ = emit._inputs(tick)
            session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
            record(tick)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('maps', nargs='*')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', required=True)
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
        with open(os.path.join(args.out, name + '.interns.json'), 'w') as handle:
            json.dump(result, handle, indent=1)
        print(level, len(result['frames']))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
