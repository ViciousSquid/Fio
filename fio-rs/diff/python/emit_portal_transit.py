"""Emit an oracle trace of Portal_Test in which the player goes through portals.

The shipped trace script (``tools/trace_play.py``'s W/D/mouse pattern) never
takes the player through an aperture on ``maps/Portal_Test.json``.  This
emitter runs the very same recorder (``emit_trace_fixtures.trace``) with a
different scripted input -- the keys held per tick are given on the command
line as ``FROM-TO:KEYS[:MOUSEX]`` spans -- so the Rust portal transit can be
held against the Python one.

    python fio-rs/diff/python/emit_portal_transit.py \
        --out fio-rs/diff/fixtures/portals --name Portal_Test_transit \
        --ticks 400 maps/Portal_Test.json 1-400:A

Run from the repository root, in the oracle's environment
(``PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen``).
"""
import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import emit_trace_fixtures as etf  # noqa: E402


def make_inputs(spans):
    def _inputs(tick):
        from PyQt5.QtCore import Qt
        table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
                 ' ': Qt.Key_Space, 'C': Qt.Key_C}
        keys, names, mouse = set(), '', (0.0, 0.0)
        for lo, hi, held, mx in spans:
            if lo <= tick <= hi:
                for ch in held:
                    if ch in table and ch not in names:
                        keys.add(table[ch])
                        names += ch
                mouse = (mouse[0] + mx, 0.0)
        fixture = {'keys': names, 'mouse': list(mouse), 'shoot': False, 'use': False}
        return keys, mouse, False, False, fixture
    return _inputs


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('map')
    parser.add_argument('spans', nargs='+')
    parser.add_argument('--ticks', type=int, default=400)
    parser.add_argument('--out', required=True)
    parser.add_argument('--name', required=True)
    args = parser.parse_args()
    spans = []
    for text in args.spans:
        parts = text.split(':')
        lo, hi = parts[0].split('-')
        spans.append((int(lo), int(hi), parts[1], float(parts[2]) if len(parts) > 2 else 0.0))
    os.chdir(etf.REPO)
    sys.path.insert(0, etf.REPO)
    sys.path.insert(0, os.path.join(etf.REPO, 'tools'))
    import trace_play
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    etf._inputs = make_inputs(spans)
    result = etf.trace(app, args.map, args.ticks, trace_play.COLUMNS, ())
    os.makedirs(args.out, exist_ok=True)
    path = os.path.join(args.out, args.name + '.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(result, handle, separators=(',', ':'))
        handle.write('\n')
    print("%s  %s  (%d bytes)" % (result['digest'][:16], args.map, os.path.getsize(path)))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
