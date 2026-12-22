"""Emit oracle traces of split screen's Player 2 in Play, for fio-diff.

``LogicPlayer.update_player2``: small maps written here, each played in the
real editor (headless, as ``emit_portal_cases.py``, whose helpers this uses:
the same clock, seeds and ``FioTestSession``) with a Player 2 beside the
PlayerStart, as F9 puts it, and a scripted input for each player. Player 2
faces as Player 1 does (F9 in Python has it face the other way, which the
Rust does not copy).

Cases:

* ``walk``: into walls, up steps, along a turned slab, jumps, looks past the
  pitch's limits, off the edge and down until
  put back beside the PlayerStart.
* ``swim``: into a pool, down and up in it, out of its open side.
* ``ceiling``: through an ``up`` gravity volume Player 1 stays out of, on
  its ceiling, and out again; then Player 1 goes in while Player 2 is out.
* ``bodies``: runs into drums and jumps at them, as Player 1 does.
* ``touching``: the same among drums that touch each other.
* ``door``: stands in the way of a door that closes on it, then leaves.

Python is held to the owner's rule for Rust Fio (``drums_as_cylinders``): a
drum meets other bodies as its cylinder, never as its model's mesh. Without
it drums that touch move differently from the first Soma step on.

Run from the repository root, in the oracle's environment:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_player2_fixtures.py [case ...]

Writes ``fio-rs/diff/fixtures/player2/<case>.json`` (the level is embedded).
Read by ``fio-rs/crates/fio-diff/tests/player2.rs``.
"""
import json
import os
import random
import sys

from emit_portal_cases import REPO, _box, _level, _prop, _start, _vec
from emit_soma_play_fixtures import drums_as_cylinders

OUT = os.environ.get('FIO_PLAYER2_OUT') or os.path.join(
    REPO, 'fio-rs', 'diff', 'fixtures', 'player2')

START = ((0.0, 40.0, 0.0), -90)
STILL = (0.0, 0.0, 0.0, 0.0, False)


def _walk():
    return {'version': 5, 'things': [_start(*START)], 'brushes': [
        _box('Floor', (0, -8, 200), (900, 16, 900)),
        _box('Wall', (40, 64, 420), (300, 128, 32)),
        _box('Step1', (250, 8, 200), (100, 16, 200)),
        _box('Step2', (330, 16, 200), (60, 32, 200)),
        _box('Slab', (-200, 20, 200), (200, 16, 200), rotation=[0, 0, 15]),
    ]}


def _swim():
    return {'version': 5, 'things': [_start(*START)], 'brushes': [
        _box('Shore', (0, -8, 0), (600, 16, 300)),
        _box('Bed', (0, -308, 550), (600, 16, 800)),
        _box('Side', (0, -150, 158), (600, 300, 16)),
        _box('Water', (0, -160, 550), (600, 288, 800), is_water=True, shader='Water'),
    ]}


def _ceiling():
    zone = _box('UpZone', (0, 256, 400), (400, 512, 300), is_gravity_volume=True,
                gravity_direction='up', gravity_strength=1.0, gravity_enabled=True,
                gravity_blend_time=0.0, gravity_reorient=True)
    return _level([zone, _box('Ceiling', (0, 400, 400), (800, 32, 800))],
                  [_start(*START)])


def _bodies():
    return _level([], [_start(*START)] + [
        _prop('Drum%d' % k, at, mass=2.0)
        for k, at in enumerate([(32, 24, 150), (400, 24, 260), (-70, 24, 160)])])


def _touching():
    return _level([], [_start(*START)] + [
        _prop('Drum%d' % k, at, mass=2.0)
        for k, at in enumerate([(32, 24, 150), (32, 24, 194), (400, 24, 260), (-10, 24, 160)])])


def _door():
    door = _box('Gate', (32, 64, 150), (200, 128, 16), is_door=True, door_direction='up',
                door_distance=120.0, door_speed=200.0, door_wait=-1.0, start_open=False)
    return _level([door], [_start(*START)])


#: name -> (level, ticks, Player 1's spans (from, to, keys, mouse x, mouse y),
#: Player 2's (from, to, move x, move z, look x, look y, jump), io events
#: (tick, target, input, parameter)).
CASES = {
    'walk': (_walk(), 700, [(200, 260, 'W', 3.0, 0.0)], [
        (10, 90, 0.0, 1.0, 0.0, 0.0, False), (95, 95, 0.0, 1.0, 0.0, 0.0, True),
        (100, 130, 0.7, -0.6, 0.1, 40.0, False), (131, 220, 0.0, 1.0, 0.35, -60.0, False),
        (221, 330, 0.0, 1.0, -0.2, 0.0, True), (331, 420, -1.0, 0.3, 0.0, 0.0, False),
        (421, 520, 0.0, -1.0, 0.0, 0.0, False), (521, 700, -1.0, 0.0, 0.0, 0.0, False)], []),
    'swim': (_swim(), 600, [(5, 25, 'W', 0.0, 0.0)], [
        (10, 100, 0.0, 1.0, 0.0, 0.0, False), (110, 150, 0.0, 1.0, 0.0, 15.0, False),
        (151, 260, 0.2, 1.0, 0.0, 0.0, False), (261, 300, 0.0, 0.0, 0.25, -20.0, True),
        (301, 460, 0.0, 1.0, 0.0, 0.0, True), (461, 600, 0.0, 1.0, 0.0, 0.0, False)], []),
    'ceiling': (_ceiling(), 700, [(400, 500, 'W', 0.0, 0.0)], [
        (10, 110, 0.0, 1.0, 0.0, 0.0, False), (180, 220, 0.4, 1.0, 0.1, 5.0, False),
        (221, 221, 0.0, 0.0, 0.0, 0.0, True), (280, 420, 0.0, 1.0, 0.0, 0.0, False),
        (450, 560, 0.0, -1.0, 0.0, 0.0, False)], []),
    'bodies': (_bodies(), 420, [(60, 160, 'W', 0.0, 0.0)], [
        (10, 70, 0.0, 1.0, 0.0, 0.0, False), (71, 90, 0.0, 1.0, 0.0, 0.0, True),
        (120, 200, 0.0, -1.0, 0.0, 0.0, False), (210, 330, 0.1, 1.0, 0.0, 0.0, True)], []),
    'touching': (_touching(), 420, [(60, 160, 'W', 0.0, 0.0)], [
        (10, 70, 0.0, 1.0, 0.0, 0.0, False), (71, 90, 0.0, 1.0, 0.0, 0.0, True),
        (120, 200, 0.0, -1.0, 0.0, 0.0, False), (210, 330, 0.1, 1.0, 0.0, 0.0, True)], []),
    'door': (_door(), 500, [], [
        (60, 105, 0.0, 1.0, 0.0, 0.0, False), (300, 360, 0.0, -1.0, 0.0, 0.0, False)],
        [(5, 'Gate', 'Open', ''), (130, 'Gate', 'Close', ''), (400, 'Gate', 'Close', '')]),
}


def _body(p):
    frame = p.gravity_frame
    return {
        'pos': _vec(p.pos), 'vel': _vec(p.velocity),
        'angle': float(p.angle), 'pitch': float(p.pitch),
        'flags': [bool(p.on_ground), bool(p.ducked), bool(p.in_water),
                  bool(p.swimming), bool(p.eye_underwater)],
        'camera': float(p.camera_height),
        'frame': None if frame is None else [float(c) for c in frame.down],
        'view_up': None if p.view_up is None else [float(c) for c in p.view_up],
    }


def _record(logic, things):
    runtime = logic.player_runtime
    rec = {'one': _body(runtime.player), 'two': _body(runtime.player2)}
    world = logic.session_runtime.physics_world
    rec['bodies'] = [[things.index(e), [float(c) for c in body.centre]]
                     for e, body in ((e, world.get_body(e)) for e in list(world._entities))
                     if body is not None and e in things] if world is not None else []
    doors = logic.mover_runtime._movers().doors
    rec['doors'] = [[float(c) for c in doors.pos[row]] + [int(doors.code[row])]
                    for row in range(len(doors.index))]
    return rec


def run_case(app, name, level, ticks, spans, second, events):
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from engine.player import Player
    from tests.helpers.session import FioTestSession
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D, ' ': Qt.Key_Space}
    path = os.path.join(OUT, name + '.level.json')
    with open(path, 'w') as f:
        json.dump(level, f)
    session = FioTestSession(app, path, size=(160, 120))
    os.remove(path)
    result = {'name': name, 'ticks': ticks, 'level': level, 'frames': []}
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        things = session.state.things
        session.start_play()
        logic = session.logic
        runtime = logic.player_runtime
        one = runtime.player
        at = level['things'][0]['pos']
        # QtGameView._toggle_splitscreen
        two = Player(at[0] + 32, at[2], one.angle, physics_enabled=True)
        two.pos.y = at[1]
        runtime.player2 = two
        runtime.p2_turn_sensitivity = 10.0  # whatever settings.ini says
        result['frames'].append(dict(_record(logic, things), t=0))
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            io = [[t, i, p] for (when, t, i, p) in events if when == tick]
            for target, input_name, param in io:
                logic.io_manager._execute_input(target, input_name, param, 'console')
            keys, names, mouse = set(), '', [0.0, 0.0]
            for lo, hi, held, mx, my in spans:
                if lo <= tick <= hi:
                    for ch in held:
                        keys.add(table[ch])
                        names += ch
                    mouse[0] += mx
                    mouse[1] += my
            p2 = next((s[2:] for s in second if s[0] <= tick <= s[1]), STILL)
            logic.game_state.set_p2_input(*p2)
            session.step(1, keys=keys, mouse=tuple(mouse))
            frame = _record(logic, things)
            frame['t'] = tick
            frame['in'] = {'keys': names, 'mouse': mouse, 'shoot': False, 'use': False}
            frame['p2'] = list(p2)
            if io:
                frame['io'] = io
            result['frames'].append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return result


def summary(result):
    """Where Player 2 got to, for the one running the emitter."""
    return '\n'.join('  t%d %s %s frame %s' % (
        f['t'], [round(c, 1) for c in f['two']['pos']], [int(b) for b in f['two']['flags']],
        f['two']['frame']) for f in result['frames'][::50])


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    if os.environ.get('PYTHONHASHSEED') != '0':
        print("warning: PYTHONHASHSEED is not 0", file=sys.stderr)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    drums_as_cylinders()
    os.makedirs(OUT, exist_ok=True)
    for name in sys.argv[1:] or list(CASES):
        result = run_case(app, name, *CASES[name])
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        print('%s  (%d bytes)' % (path, os.path.getsize(path)))
        print(summary(result))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
