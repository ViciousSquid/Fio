"""Emit per-tick Play traces for fio-diff: ``tools/trace_play.py``, itemised.

Run from the Python Fio repository root (needs the desktop dependency set;
no GPU -- Qt's offscreen platform is enough):

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_trace_fixtures.py [--ticks N] [MAP ...]

Writes ``fio-rs/diff/fixtures/trace/<map>.json``. The session, the clock, the
seeds and the scripted input are exactly those of ``tools/trace_play.py``
(the functions are imported from it where they exist), and the same bytes are
folded into the same SHA-256, so ``digest`` and ``marks`` in a fixture are
that tool's output for the map. What this adds is the *parts*: where
``trace_play`` says only "different by tick 300", a fixture lets the Rust
side say which value diverged first, at which tick.

Fixture layout::

    {"map": "maps/X.json", "ticks": 600, "play": true,
     "digest": "<sha256 hex>", "marks": ["<16 hex>", ...],   # trace_play's
     "things": [{"cls": "Monster", "id": ..., "name": ...}, ...],
     "frames": [frame0, frame1, ...]}       # frame0: the map as loaded

A frame holds only what changed since the frame before it::

    {"t": 12,
     "in": {"keys": "WD", "mouse": [3.0, 0.0], "shoot": false, "use": false},
     "player": [x, y, z, angle, health],                # absent: unchanged
     "things": [[index, x, y, z], ...],                 # moved things only
     "monsters": [[index, angle, dead, awake, is_shooting, hidden], ...],
     "count": {"things": n, "brushes": n, "entities": n},
     "hash": {"brush_bounds": "<16 hex>", "brush_rot": ..., "brush_hidden": ...,
              "pos": ..., "<entity column>": ..., "visible": ...},
     "digest": "<16 hex>"}                  # the running digest, every frame

Floats are written by ``json`` (``repr``: shortest round trip), so every
value survives exactly; the player's position components are the float32
values PyGLM holds, read as Python floats. ``hash`` entries are SHA-256 of
exactly the bytes ``trace_play`` folds for that table column.

With ``--dump COLUMN[,COLUMN...]`` the named table columns are also written
in full per changed frame under ``"dump"`` (nested lists), for debugging one
map; such fixtures are large and are not meant to be committed.
"""
import argparse
import hashlib
import json
import os
import random
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'trace'))

BRUSH_COLUMNS = ('bounds', 'rot', 'hidden')
BRUSH_PREFIX = 'brush_'


def _short(data):
    return hashlib.sha256(data).hexdigest()[:16]


class Recorder:
    """Folds a frame into the running digest exactly as ``trace_play._digest``
    does, and itemises it."""

    def __init__(self, columns, dump=()):
        self.columns = columns
        self.dump = tuple(dump)
        self.digest = hashlib.sha256()
        self.last = {}

    def _changed(self, frame, group, key, value):
        """Record *value* under frame[group][key] when it differs from the
        last frame's."""
        if self.last.get((group, key)) != value:
            self.last[(group, key)] = value
            frame.setdefault(group, {})[key] = value

    def frame(self, session, tick, inputs=None):
        import numpy as np
        digest = self.digest
        frame = {'t': tick}
        if inputs is not None:
            frame['in'] = inputs
        logic = session.logic
        player = logic.player_runtime.player
        if player is not None:
            values = [float(player.pos.x), float(player.pos.y), float(player.pos.z),
                      float(player.angle), float(logic.player_runtime.player_health)]
            digest.update(struct.pack('<5d', *values))
            if self.last.get('player') != values:
                self.last['player'] = values
                frame['player'] = values
        elif self.last.get('player') is not None:
            self.last['player'] = None
            frame['player'] = None
        moved, monsters = [], []
        things = session.state.things
        for index, thing in enumerate(things):
            pos = thing.pos
            xyz = [float(pos[0]), float(pos[1]), float(pos[2])]
            digest.update(struct.pack('<3d', *xyz))
            key = ('thing', id(thing))
            if self.last.get(key) != (index, xyz):
                self.last[key] = (index, xyz)
                moved.append([index] + xyz)
            props = getattr(thing, 'properties', None) or {}
            if type(thing).__name__ == 'Monster':
                record = [float(props.get('angle', 0.0)), bool(props.get('dead')),
                          bool(props.get('awake')), bool(props.get('is_shooting')),
                          bool(props.get('hidden'))]
                digest.update(struct.pack('<d4?', *record))
                key = ('monster', id(thing))
                if self.last.get(key) != (index, record):
                    self.last[key] = (index, record)
                    monsters.append([index] + record)
        if moved:
            frame['things'] = moved
        if monsters:
            frame['monsters'] = monsters
        self._changed(frame, 'count', 'things', len(things))
        with session.render_state() as state:
            table, etable = state.render_table, state.entity_table
            count = int(table.count) if table is not None else 0
            self._changed(frame, 'count', 'brushes', count)
            if table is not None and table.count:
                for name in BRUSH_COLUMNS:
                    column = np.ascontiguousarray(getattr(table, name)[:table.count])
                    data = column.tobytes()
                    digest.update(data)
                    self._column(frame, BRUSH_PREFIX + name, column, data)
            count = int(etable.count) if etable is not None else 0
            self._changed(frame, 'count', 'entities', count)
            if etable is not None and etable.count:
                for name in self.columns:
                    column = np.ascontiguousarray(getattr(etable, name)[:etable.count])
                    data = column.tobytes()
                    digest.update(data)
                    self._column(frame, name, column, data)
                visible = np.ascontiguousarray(state.visible_thing_slots).astype('<i8')
                data = visible.tobytes()
                digest.update(data)
                self._column(frame, 'visible', visible, data)
        frame['digest'] = digest.hexdigest()[:16]
        return frame

    def _column(self, frame, name, column, data):
        short = _short(data)
        if self.last.get(('hash', name)) == short:
            return
        self.last[('hash', name)] = short
        frame.setdefault('hash', {})[name] = short
        if name in self.dump or name[len(BRUSH_PREFIX):] in self.dump:
            frame.setdefault('dump', {})[name] = {
                'dtype': str(column.dtype), 'shape': list(column.shape),
                'data': column.tolist()}


def _inputs(tick):
    """``trace_play``'s script for one tick, in fixture form and Qt form."""
    from PyQt5.QtCore import Qt
    keys, names = set(), ''
    if tick > 4:
        keys.add(Qt.Key_W)
        names += 'W'
    if tick % 90 > 60:
        keys.add(Qt.Key_D)
        names += 'D'
    mouse = (3.0, 0.0) if tick > 12 else (0.0, 0.0)
    shoot = tick % 23 == 0
    use = tick % 61 == 0
    fixture = {'keys': names, 'mouse': list(mouse), 'shoot': shoot, 'use': use}
    return keys, mouse, shoot, use, fixture


def trace(app, level, ticks, columns, dump=()):
    """``tools/trace_play._trace`` with every frame itemised."""
    import time
    import numpy as np
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    recorder = Recorder(columns, dump)
    result = {'map': level, 'ticks': ticks, 'play': True, 'marks': [], 'frames': []}
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        result['things'] = [
            {'cls': type(thing).__name__,
             'id': getattr(thing, 'id', None),
             'name': getattr(thing, 'name', None)}
            for thing in session.state.things]
        result['frames'].append(recorder.frame(session, 0))
        try:
            session.start_play()
        except AssertionError:
            result['play'] = False
            result['digest'] = recorder.digest.hexdigest()
            return result
        start = session.logic.player_runtime.player
        if start is not None:
            result['spawn'] = {
                'pos': [float(start.pos.x), float(start.pos.y), float(start.pos.z)],
                'angle': float(start.angle), 'pitch': float(start.pitch)}
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            keys, mouse, shoot, use, fixture = _inputs(tick)
            session.step(1, keys=keys, mouse=mouse, shoot=shoot, use=use)
            result['frames'].append(recorder.frame(session, tick, fixture))
            if tick % 100 == 0:
                result['marks'].append(recorder.digest.hexdigest()[:16])
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    result['digest'] = recorder.digest.hexdigest()
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('maps', nargs='*')
    parser.add_argument('--ticks', type=int, default=600)
    parser.add_argument('--out', default=OUT)
    parser.add_argument('--dump', default='')
    args = parser.parse_args()
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    sys.path.insert(0, os.path.join(REPO, 'tools'))
    if os.environ.get('PYTHONHASHSEED') != '0':
        print("warning: PYTHONHASHSEED is not 0; set-ordered behaviour may differ "
              "from tools/trace_play.py runs", file=sys.stderr)
    import trace_play
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(args.out, exist_ok=True)
    dump = tuple(name for name in args.dump.split(',') if name)
    for level in (args.maps or trace_play.MAPS):
        result = trace(app, level, args.ticks, trace_play.COLUMNS, dump)
        name = os.path.splitext(os.path.basename(level))[0]
        path = os.path.join(args.out, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        print("%s  %s  (%d bytes)" % (result['digest'][:16], level, os.path.getsize(path)))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
