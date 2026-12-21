"""Emit savegames for fio-diff's `savegame` tests: what Python saves in the
middle of Play, and how it plays on from a save.

Run from the Python Fio repository root, as ``emit_trace_fixtures.py``:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_savegame_fixtures.py [MAP ...]

Same session, clock, seeds and scripted input as ``emit_trace_fixtures.py``.
For each map: play SAVE_AT ticks, write a delta save with
``engine.savegame.write`` to ``fio-rs/diff/fixtures/savegame/<map>.fiosave``;
then, in a new session, ``read`` it, ``restore_auto`` it and play on, writing
``<map>.after.json``::

    {"map": "maps/X.json", "saved_at_tick": N,
     "states": [{"tick": n, "save": {...a delta save of that moment...}}, ...]}

``tick`` counts the scripted input, so the first state (tick N) is the
restored session before it has moved.

With ``--rust DIR`` the saves are not made here but read from DIR, where the
Rust test wrote its own (``FIO_SAVEGAME_OUT=DIR cargo test -p fio-diff --test
savegame``): Python must accept and restore them. They are kept, with what
Python made of them, as ``rust/<map>.fiosave`` and ``rust/<map>.after.json``.
"""
import argparse
import json
import os
import random
import shutil
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'savegame'))

MAPS = ('Elevator_Test', 'Office_Floor', 'MonsterTest', 'gravity_test',
        'Lift_1970s_Test', 'Key_Test', 'portal_test_moving', 'button_test',
        'Topdown_example', 'Spawner_Test', 'conference_room',
        'Reel_To_Reel_Test', 'gui_control_test',
        'Email_Terminals_Test', 'Projector_Test')
SAVE_AT = 151
AFTER = (0, 1, 2, 3, 10, 60, 120)


class Run:
    """One Play session under a pinned clock and seeds."""

    def __init__(self, app, level):
        import time
        import numpy as np
        from tests.helpers.session import FioTestSession
        self.time = time
        self.real = time.perf_counter, time.monotonic
        self.session = FioTestSession(app, level, size=(160, 120))
        self.clock = self.real[0]() + 1000.0
        time.perf_counter = time.monotonic = lambda: self.clock
        random.seed(1234)
        np.random.seed(1234)
        self.session.publish()
        self.session.start_play()

    def play(self, first, last):
        from emit_trace_fixtures import _inputs
        for tick in range(first, last + 1):
            self.clock += 1.0 / 60.0
            keys, mouse, shoot, use, _ = _inputs(tick)
            self.session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)

    def close(self):
        self.time.perf_counter, self.time.monotonic = self.real
        try:
            self.session.close()
        except AssertionError:
            pass


def snapshot(run, name, base):
    from engine import savegame
    snap = savegame.build_snapshot(run.session.logic, map_name=name,
                                   save_mode='delta', base_level=base)
    snap['saved_at'] = '2026-12-21T10:00:00'
    return snap


def emit(app, stem, out, given=None):
    from engine import savegame
    level = 'maps/%s.json' % stem
    name = stem + '.json'
    with open(os.path.join(REPO, level), encoding='utf-8') as handle:
        base = savegame.normalize_base_level(json.load(handle))
    path = os.path.join(out, stem + '.fiosave')
    if given is None:
        run = Run(app, level)
        try:
            run.play(1, SAVE_AT)
            savegame.write(path, snapshot(run, name, base))
        finally:
            run.close()
    else:
        shutil.copyfile(os.path.join(given, stem + '.fiosave'), path)
    result = {'map': level, 'saved_at_tick': SAVE_AT, 'states': []}
    run = Run(app, level)
    try:
        report = savegame.restore_auto(run.session.logic, savegame.read(path),
                                       current_map_name=name, base_level=base)
        assert report == {'mode': 'delta', 'warning': ''}, report
        at = SAVE_AT
        for after in AFTER:
            run.play(at + 1, SAVE_AT + after)
            at = SAVE_AT + after
            snap = json.loads(json.dumps(snapshot(run, name, base),
                                         default=savegame._json_default))
            result['states'].append({'tick': at, 'save': snap})
    finally:
        run.close()
    with open(os.path.join(out, stem + '.after.json'), 'w', encoding='utf-8',
              newline='\n') as handle:
        json.dump(result, handle, separators=(',', ':'))
        handle.write('\n')
    print("%s  %d bytes" % (path, os.path.getsize(path)))
    sys.stdout.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('maps', nargs='*')
    parser.add_argument('--rust', metavar='DIR')
    parser.add_argument('--out', default=OUT)
    args = parser.parse_args()
    os.chdir(REPO)
    for path in (HERE, os.path.join(REPO, 'tools'), REPO):
        sys.path.insert(0, path)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    out = os.path.join(args.out, 'rust') if args.rust else args.out
    os.makedirs(out, exist_ok=True)
    for stem in (args.maps or MAPS):
        emit(app, stem, out, args.rust)
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
