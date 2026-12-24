"""Emit Big World savegames (one delta per streaming cell) for fio-diff's
`savegame` tests, from both kinds of Python session, and what Python makes of
Rust's.

Run from the Python Fio repository root, as ``emit_trace_fixtures.py``:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_bigworld_save_fixtures.py

``bigworld/ram.fiosave`` and ``bigworld/disk.fiosave``: the shipped streamed
map played with the world kept in memory (Python's default) and with
``disk_streaming`` on, the same things done to it (``play``), saved by
``LogicSession.save_session``.

With ``--rust DIR`` the saves are Rust's (``FIO_SAVEGAME_OUT=DIR cargo test -p
fio-diff --test savegame``, which writes ``DIR/bigworld.fiosave``): each kind
of session loads it with ``LogicSession.load_session``, walks through every
cell that changed so a disk session has read them all, and saves again.
``bigworld/rust.fiosave`` is what was given, ``bigworld/rust.<kind>.fiosave``
what Python then saved.
"""
import argparse
import json
import os
import shutil
import sys
from types import SimpleNamespace

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'savegame', 'bigworld'))
MAP = 'BigWorld_streaming_test.json'
KINDS = ('ram', 'disk')
FAR = (-5060.4, 260.0, 5131.9)      # grunt_1's cell


def level(kind):
    with open(os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'maps', MAP), encoding='utf-8') as handle:
        data = json.load(handle)
    for thing in data['things']:
        if thing['type'] == 'bigworldsettings':
            thing['properties']['disk_streaming'] = kind == 'disk'
    return data


def nearest(state, at, count):
    """The ids of the *count* plain brushes nearest *at*."""
    def away(b):
        return sum((b['pos'][i] - at[i]) ** 2 for i in (0, 2))
    plain = [b for b in state.brushes if not b.get('is_door')]
    return [b['id'] for b in sorted(plain, key=lambda b: (away(b), b['id']))[:count]]


def service_of(run, kind):
    """The session's Big World service, which must be *kind*'s."""
    service = run.session.logic.plugins.services.get('bigworld')
    assert type(service).__name__ == {
        'ram': 'BigWorldSession', 'disk': 'DiskStreamingSession'}[kind], service
    if kind == 'disk':
        # The monster AI reads `tiers.near_rect`, which Python's disk session
        # has not (its Play dies on the first monster tick without this).
        service.tiers = SimpleNamespace(near_rect=None)
    return service


def play(run):
    """Something changed in the first cells, a jump far away (they stream
    out), something changed there."""
    session = run.session
    logic, state = session.logic, session.state
    named = lambda name: next(t for t in state.things if t.properties.get('name') == name)
    brush = lambda bid: next(b for b in state.brushes if b['id'] == bid)
    run.play(1, 20)
    near = nearest(state, (0.0, 0.0, 0.0), 2)
    brush(near[0])['hidden'] = True
    brush(near[1])['tint'] = [0.25, 0.5, 0.75]
    named('grunt_28').properties['health'] = 7
    named('grunt_19').properties['dead'] = True
    named('grunt_19').properties['health'] = 0
    run.play(21, 24)
    for i, v in enumerate(FAR):
        logic.player_runtime.player.pos[i] = v
    run.play(25, 40)
    brush(nearest(state, FAR, 1)[0])['hidden'] = True
    named('grunt_1').properties['health'] = 11
    run.play(41, 44)


def emit(app, kind, out):
    from emit_savegame_fixtures import Run
    run = Run(app, level(kind))
    try:
        service_of(run, kind)
        play(run)
        ok, said = run.session.logic.session_runtime.save_session(
            os.path.join(out, kind + '.fiosave'), map_name=MAP)
        assert ok and 'delta/bigworld' in said, said
        print(kind, said)
    finally:
        run.close()


def take(app, kind, out):
    from emit_savegame_fixtures import Run
    path = os.path.join(out, 'rust.fiosave')
    run = Run(app, level(kind))
    try:
        logic = run.session.logic
        service = service_of(run, kind)
        run.play(1, 2)
        ok, said = logic.session_runtime.load_session(path, map_name=MAP)
        assert ok and '\u2014' not in said, said
        print(kind, said)
        with open(path, encoding='utf-8') as handle:
            cells = json.load(handle)['cell_deltas']
        for key in cells:
            x, z = (int(v) * 512.0 + 256.0 for v in key.split(','))
            service.tick(player_pos=(x, 0.0, z))
        ok, said = logic.session_runtime.save_session(
            os.path.join(out, 'rust.%s.fiosave' % kind), map_name=MAP)
        assert ok, said
    finally:
        run.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--rust', metavar='DIR')
    parser.add_argument('--out', default=OUT)
    args = parser.parse_args()
    os.chdir(REPO)
    for path in (HERE, os.path.join(REPO, 'tools'), REPO):
        sys.path.insert(0, path)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(args.out, exist_ok=True)
    if args.rust:
        shutil.copyfile(os.path.join(args.rust, 'bigworld.fiosave'),
                        os.path.join(args.out, 'rust.fiosave'))
    for kind in KINDS:
        (take if args.rust else emit)(app, kind, args.out)
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
