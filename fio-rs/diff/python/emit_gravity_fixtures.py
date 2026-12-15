"""Emit oracle traces of the player in gravity volumes, for fio-diff.

Plays a map in the real editor (headless, as ``emit_trace_fixtures.trace``
does: the same clock, seeds and ``FioTestSession``) under a scripted input
-- keys and mouse per tick, and I/O inputs delivered to the volumes between
ticks (``io_manager._execute_input``, the console's way in) -- and records
every tick:

* the player: position and velocity (the float32 values PyGLM holds),
  angle, pitch, on_ground, the gravity frame's down (or null), the view's
  rolling up (or null) and the eye ``view_basis`` gives (or null);
* each gravity volume: name, enabled, down, the direction it is heading
  for, strength, scale, blending;
* the gravity volumes' outputs fired that tick, as ``"Name.Output"``.

Cases: ``maps/gui_control_test.json`` (its "GRAVITY DOWN" zone behind the
door: walk in, turn it up and back through I/O, jump on the ceiling, walk
out) and two small maps written here (a wall-gravity volume walked into
and turned about by I/O; a zero-g volume floated through). A map written
here is embedded in its fixture (``level``), so the Rust side loads the
very same document.

Run from the repository root, in the oracle's environment:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_gravity_fixtures.py

Writes ``fio-rs/diff/fixtures/gravity/<case>.json``.
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.environ.get('FIO_GRAVITY_OUT') or os.path.normpath(
    os.path.join(HERE, '..', 'fixtures', 'gravity'))

TURN = 1.0 / 0.002          # mouse units per radian of turn


def _box(name, pos, size, **extra):
    b = {'id': 'id-' + name, 'name': name, 'pos': list(pos), 'size': list(size),
         'textures': {t: 'default.png' for t in
                      ('north', 'south', 'east', 'west', 'top', 'down')}}
    b.update(extra)
    return b


def _room():
    """A closed 1024 x 512 x 1024 room, floor top at y = 0."""
    return [
        _box('Floor', (0, -16, 0), (1056, 32, 1056)),
        _box('Ceiling', (0, 528, 0), (1056, 32, 1056)),
        _box('WallE', (528, 256, 0), (32, 512, 1056)),
        _box('WallW', (-528, 256, 0), (32, 512, 1056)),
        _box('WallN', (0, 256, 528), (1056, 512, 32)),
        _box('WallS', (0, 256, -528), (1056, 512, 32)),
    ]


def _start(pos, angle):
    return {'type': 'playerstart', 'pos': list(pos),
            'properties': {'type': 'playerstart', 'name': 'Start', 'id': 'id-start',
                           'angle': angle, 'primary': True, 'io_enabled': True},
            'io_connections': []}


def _level(brushes, things):
    return {'version': 5, 'brushes': brushes, 'things': things}


def _wall_level():
    zone = _box('EastZone', (256, 256, 0), (512, 512, 1024), is_gravity_volume=True,
                gravity_direction='east', gravity_strength=1.0, gravity_enabled=True,
                gravity_blend_time=0.5, gravity_reorient=True)
    return _level(_room() + [zone], [_start((-300, 0, 0), 180.0)])


def _zero_g_level():
    zone = _box('Float', (0, 256, 256), (1024, 512, 512), is_gravity_volume=True,
                gravity_direction='down', gravity_strength=0.0, gravity_enabled=True,
                gravity_blend_time=0.0)
    return _level(_room() + [zone], [_start((0, 0, -300), 270.0)])


#: name -> (map path or level document, ticks, key spans, io events).
#: A span is (from, to, keys, mouse_x per tick); an event is
#: (tick, target, input, parameter), delivered before that tick's step.
CASES = {
    'gui_control_gravity': (
        'maps/gui_control_test.json', 900,
        [(1, 1, '', (1.5 * math.pi - math.pi) * TURN),     # face -z
         (2, 60, 'A', 0.0),                                 # beside the pillar
         (61, 185, 'W', 0.0),
         (186, 240, 'D', 0.0),                              # in line with the door
         (241, 330, 'W', 0.0),                              # through it, into the zone
         (420, 425, ' ', 0.0),                              # a jump on the ceiling
         (470, 520, 'W', 3.0),
         (640, 900, 'S', 0.0)],                             # back out of the zone
        [(2, 'door', 'Open', ''),
         (360, 'Gravity_Zone', 'SetGravity', 'up'),
         (560, 'Gravity_Zone', 'FlipGravity', ''),
         (700, 'Gravity_Zone', 'SetStrength', '2'),
         (760, 'Gravity_Zone', 'Disable', ''),
         (800, 'Gravity_Zone', 'Toggle', '')]),
    'wall_gravity': (
        _wall_level(), 900,
        [(1, 120, 'W', 0.0),                                # into the east volume
         (200, 260, 'W', 2.0),                              # walk on the wall, turning
         (300, 304, ' ', 0.0),                              # jump off it
         (420, 470, 'D', 0.0),
         (700, 760, 'S', -1.5)],
        [(350, 'EastZone', 'SetGravity', 'up'),
         (500, 'EastZone', 'FlipGravity', ''),
         (560, 'EastZone', 'SetGravity', 'west'),
         (620, 'EastZone', 'SetBlendTime', '0'),
         (640, 'EastZone', 'SetGravity', 'north'),
         (680, 'EastZone', 'SetStrength', '0'),
         (740, 'EastZone', 'SetStrength', ''),
         (800, 'EastZone', 'Disable', '')]),
    'zero_g': (
        _zero_g_level(), 600,
        [(1, 90, 'W', 0.0),                                 # float in
         (100, 140, ' ', 0.0),                              # push up
         (150, 220, 'W', 4.0),
         (230, 260, 'C', 0.0),                              # and down
         (300, 420, 'S', 0.0)],                             # back out
        [(450, 'Float', 'SetStrength', '1'),
         (520, 'Float', 'SetGravity', 'up')]),
}


def _vec(v):
    return [float(v.x), float(v.y), float(v.z)]


def _record(logic, fired):
    from engine.gravity_frame import view_basis
    player = logic.player_runtime.player
    frame = player.gravity_frame
    rec = {
        'pos': _vec(player.pos), 'vel': _vec(player.velocity),
        'angle': float(player.angle), 'pitch': float(player.pitch),
        'ground': bool(player.on_ground),
        'frame': None if frame is None else [float(c) for c in frame.down],
        'view_up': None if player.view_up is None else [float(c) for c in player.view_up],
    }
    if frame is not None or player.view_up is not None:
        eye, fwd, up = view_basis(player)
        rec['eye'] = [_vec(eye), _vec(fwd), _vec(up)]
    volumes = []
    for v in logic.gravity_runtime.volumes:
        volumes.append([v.name, bool(v.enabled), [float(c) for c in v.down],
                        [float(c) for c in v._target_down], float(v.strength),
                        float(v.scale), bool(v.blending)])
    rec['volumes'] = volumes
    rec['fired'] = list(fired)
    fired.clear()
    return rec


def run_case(app, name, level, ticks, spans, events):
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'C': Qt.Key_C}
    session = FioTestSession(app, level, size=(160, 120))
    result = {'name': name, 'ticks': ticks, 'frames': []}
    if isinstance(level, str):
        result['map'] = level
    else:
        result['level'] = level
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        session.start_play()
        logic = session.logic
        fired = []
        real_fire = logic.io_manager.fire_output

        def record(entity, output, *args, **kwargs):
            if isinstance(entity, dict) and entity.get('is_gravity_volume'):
                fired.append('%s.%s' % (entity.get('name'), output))
            return real_fire(entity, output, *args, **kwargs)

        logic.io_manager.fire_output = record
        start = _record(logic, fired)
        start['t'] = 0
        result['frames'].append(start)
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            io = [[t, i, p] for (when, t, i, p) in events if when == tick]
            for target, input_name, param in io:
                logic.io_manager._execute_input(target, input_name, param, 'console')
            keys, names, mouse = set(), '', 0.0
            for lo, hi, held, mx in spans:
                if lo <= tick <= hi:
                    for ch in held:
                        if ch not in names:
                            keys.add(table[ch])
                            names += ch
                    mouse += mx
            session.step(1, keys=keys, mouse=(mouse, 0.0))
            frame = _record(logic, fired)
            frame['t'] = tick
            frame['in'] = {'keys': names, 'mouse': [mouse, 0.0], 'shoot': False, 'use': False}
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


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    if os.environ.get('PYTHONHASHSEED') != '0':
        print("warning: PYTHONHASHSEED is not 0", file=sys.stderr)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(OUT, exist_ok=True)
    wanted = sys.argv[1:] or list(CASES)
    for name in wanted:
        level, ticks, spans, events = CASES[name]
        result = run_case(app, name, level, ticks, spans, events)
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        print('%s  (%d bytes)' % (path, os.path.getsize(path)))
        sys.stdout.flush()
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
