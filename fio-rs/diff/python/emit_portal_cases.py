"""Emit oracle traces of what goes through portals in Play, for fio-diff.

``emit_portal_transit.py`` holds the player's own transit on Portal_Test
against the oracle; this emitter holds the rest of ``engine/logic_portals.py``
(with ``engine/gravity_frame.py::carry_view_through``): small maps written
here, each played in the real editor (headless, as
``emit_gravity_fixtures.py`` does: the same clock, seeds and
``FioTestSession``) under a scripted input -- keys, mouse, use and shoot per
tick, entity inputs delivered between ticks, and projectiles added to the
store before a tick -- recording every tick:

* the player: position and velocity (PyGLM's float32), angle, pitch,
  on_ground, the gravity frame's down and the view's rolling up (or null);
* the portals' outputs fired that tick (``"Name.Output"``) and each
  portal's active state;
* the plugin events ``portal_transit``, ``portal_exit_push`` and
  ``portal_body_transit`` emitted that tick (an entity as its thing index);
* the noise monsters hear (``_gunfire_events``: position, source,
  loudness);
* the projectile store (float32 position and velocity per row);
* the monsters' positions, and each physics body's centre and velocity;
* the Prop the player holds (its thing index, or null).

Cases:

* ``rolled_pair``: a wall portal into one rolled on its side: the whole
  view goes through (``carry_view_through``), upside down for a moment, and
  rolls back round to the world's up.
* ``floor_exit``: a wall portal into a floor portal: out moving up, the
  view pitched, falling back in and out of the wall portal again.
* ``gravity_exit``: the exit stands in an ``up`` gravity volume: the frame
  taken at once (``take_player``), the view rolled round to the ceiling.
* ``outputs_push_noise``: an ``auto_open`` pair (OnEnabled / OnDisabled),
  OnTeleport wired to Disable its partner later, OnPlayerEnter; a monster in
  the way at the exit is pushed out (``portal_exit_push``, knocked back by
  the monster AI); the transit is heard at both ends.
* ``projectiles``: projectiles fired into a wall pair and a floor pair, one
  fast enough to be swept, one beside the aperture.
* ``held_carry``: the player picks up a drum behind them and backs through
  a pair with it held out in front: the body goes through with them
  (``_carry_held_through``); then walks on carrying it (the hands' reach
  through a portal, ``_hands_through_portal``, is asked every tick).

Run from the repository root, in the oracle's environment:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_portal_cases.py [case ...]

Writes ``fio-rs/diff/fixtures/portals/cases/<case>.json`` (the level is
embedded, so the Rust side loads the very same document). Read by
``fio-rs/crates/fio-diff/tests/portal_cases.rs``.
"""
import json
import math
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.environ.get('FIO_PORTAL_OUT') or os.path.normpath(
    os.path.join(HERE, '..', 'fixtures', 'portals', 'cases'))

EVENTS = ('portal_transit', 'portal_exit_push', 'portal_body_transit')
DRUM = "assets/models/Oil_Drum.obj"


def _box(name, pos, size, **extra):
    b = {'id': 'id-' + name, 'name': name, 'pos': list(pos), 'size': list(size),
         'textures': {t: 'default.png' for t in
                      ('north', 'south', 'east', 'west', 'top', 'down')}}
    b.update(extra)
    return b


def _start(pos, angle):
    return {'type': 'playerstart', 'pos': list(pos),
            'properties': {'type': 'playerstart', 'name': 'Start', 'id': 'id-start',
                           'angle': angle, 'primary': True, 'io_enabled': True},
            'io_connections': []}


def _portal(name, pos, target, rotation, width=200, height=256, io=(), **over):
    p = {"type": "portal", "name": name, "id": "id-" + name,
         "portal_target": target, "width": width, "height": height,
         "rotation": list(rotation), "angle": rotation[0], "active": True,
         "color": [255, 255, 255], "show_rim": False, "parent_mover": "",
         "parent_offset": [0, 0, 0], "parent_local_pos": None, "parent_local_yaw": 0,
         "portal_direction": "both", "io_enabled": True, "shimmer": "feather",
         "shimmer_pulse": True, "glasses": False, "fade_distance": 2048.0,
         "transit_sound": "", "auto_open": False, "auto_open_distance": 512.0}
    p.update(over)
    conns = [{"output": o, "target": t, "input": i, "parameter": prm, "delay": d,
              "once": False} for (o, t, i, prm, d) in io]
    return {"type": "portal", "pos": list(pos), "properties": p, "io_connections": conns}


def _monster(name, pos, angle, **over):
    p = {'type': 'monster', 'name': name, 'id': 'id-' + name,
         'monster_type': 'human', 'health': 40, 'damage': 10,
         'triggered': False, 'wake_on_sight': False, 'awake': False,
         'sprite_width': 128, 'sprite_height': 192, 'sight': 1024,
         'non_hostile': True, 'monster_id': 1, 'patrol': False,
         'variant': 'variant1', 'io_enabled': True, 'angle': angle}
    p.update(over)
    return {'type': 'monster', 'pos': list(pos), 'properties': p, 'io_connections': []}


def _prop(name, pos, model=DRUM, **over):
    p = {"type": "prop_physics", "io_enabled": True, "name": name, "id": "id-" + name,
         "model_path": model, "render_mode": "model",
         "carry_enabled": True, "drop_velocity": 0.0,
         "drop_angular_velocity": [0.0, 0.0, 0.0], "collect_enabled": False,
         "mass": 20.0, "collision_size": [0.0, 0.0, 0.0], "physics_enabled": True,
         "no_collision": False, "collision_shape": "aabb", "gravity": True,
         "friction": 0.55, "linear_damping": 0.08, "angular_damping": 0.12,
         "disabled": False, "rotation": [0, 0, 0], "scale": [1.0, 1.0, 1.0],
         "bounciness": 0.3}
    p.update(over)
    return {"type": "prop_physics", "pos": list(pos), "properties": p, "io_connections": []}


def _level(brushes, things):
    floor = _box('Floor', (0, -8, 0), (4096, 16, 4096))
    return {'version': 5, 'brushes': [floor] + brushes, 'things': things}


#: The player walks +z from the start into ``In`` (a wall portal facing -z).
START = ((0.0, 40.0, 50.0), -90)
IN = ('In', (0, 128, 200), [180, 0, 0])


def _rolled_pair():
    return _level([], [_start(*START),
                       _portal(IN[0], IN[1], 'Out', IN[2]),
                       _portal('Out', (-900, 160, -300), 'In', [90, 0, 90])])


def _floor_exit():
    return _level([], [_start(*START),
                       _portal(IN[0], IN[1], 'Out', IN[2]),
                       _portal('Out', (-900, 0, -300), 'In', [0, -90, 0], 200, 200)])


def _gravity_exit():
    zone = _box('UpZone', (-900, 256, -300), (700, 512, 700), is_gravity_volume=True,
                gravity_direction='up', gravity_strength=1.0, gravity_enabled=True,
                gravity_blend_time=0.0, gravity_reorient=True)
    ceiling = _box('Ceiling', (-900, 528, -300), (800, 32, 800))
    return _level([zone, ceiling], [_start(*START),
                                    _portal(IN[0], IN[1], 'Out', IN[2]),
                                    _portal('Out', (-900, 128, -300), 'In', [90, 0, 0])])


def _outputs_push_noise():
    return _level([], [
        _start(*START),
        _portal(IN[0], IN[1], 'Out', IN[2],
                io=[('OnTeleport', 'Out', 'Disable', '', 0.5)],
                active=False, auto_open=True, auto_open_distance=300.0),
        _portal('Out', (-900, 128, -300), 'In', [90, 0, 0], active=False),
        _monster('InTheWay', (-880, 96, -300), 270.0),
        _monster('Listener', (-300, 96, 600), 90.0),
    ])


def _projectiles():
    return _level([], [
        _start((600.0, 40.0, -600.0), 0),
        _portal(IN[0], IN[1], 'Out', IN[2]),
        _portal('Out', (-900, 128, -300), 'In', [90, 0, 0]),
        _portal('Down', (300, 1, 600), 'Side', [0, -90, 0], 200, 200),
        _portal('Side', (900, 200, 900), 'Down', [30, 0, 20]),
    ])


def _held_carry():
    return _level([], [_start(*START),
                       _portal(IN[0], IN[1], 'Out', IN[2]),
                       _portal('Out', (-900, 128, -300), 'In', [90, 0, 0]),
                       _prop('Drum', (0, 0, 0), mass=1.0)])


#: name -> (level, ticks, spans, io events, ops). A span is
#: (from, to, keys, mouse_x, mouse_y) per tick, where keys may hold 'U'
#: (use) and 'F' (shoot); an io event (tick, target, input, parameter) is
#: delivered before that tick's step; an op (tick, 'projectile', pos, vel,
#: owner, damage, lifetime) adds a projectile before it.
CASES = {
    'rolled_pair': (_rolled_pair(), 240,
                    [(10, 70, 'W', 0.0, 0.0), (120, 160, 'W', 2.0, 0.0)], [], []),
    'floor_exit': (_floor_exit(), 300, [(10, 58, 'W', 0.0, 0.0)], [], []),
    'gravity_exit': (_gravity_exit(), 300,
                     [(10, 70, 'W', 0.0, 0.0), (180, 220, 'W', -2.0, 0.0)], [], []),
    'outputs_push_noise': (_outputs_push_noise(), 300,
                           [(10, 60, 'W', 0.0, 0.0)], [(200, 'In', 'Enable', '')], []),
    'projectiles': (_projectiles(), 200, [], [], [
        (5, 'projectile', (0, 128, 100), (0, 0, 600), 0, 10.0, 4.0),
        (5, 'projectile', (40, 90, 0), (0, 0, 3000), 0, 10.0, 4.0),
        (6, 'projectile', (150, 128, 100), (0, 0, 600), 0, 10.0, 4.0),
        (8, 'projectile', (-120, 300, 60), (120, -80, 500), 0, 10.0, 4.0),
        (10, 'projectile', (310, 400, 590), (5, -700, 20), 0, 10.0, 4.0),
    ]),
    'held_carry': (_held_carry(), 240,
                   [(1, 1, '', math.pi / 0.002, 350.0), (40, 40, 'U', 0.0, 0.0),
                    (41, 41, '', 0.0, -350.0), (60, 150, 'S', 0.0, 0.0),
                    (180, 200, 'W', 1.0, 0.0)], [], []),
}


def _vec(v):
    return [float(v.x), float(v.y), float(v.z)]


def _plain(value, things):
    if isinstance(value, (list, tuple)):
        return [_plain(v, things) for v in value]
    if isinstance(value, (bool, int, float, str)) or value is None:
        return value
    if hasattr(value, 'tolist'):
        return value.tolist()
    for k, t in enumerate(things):
        if t is value:
            return {"thing": k}
    return repr(type(value).__name__)


def _record(logic, things, fired, seen):
    player = logic.player_runtime.player
    frame = player.gravity_frame
    rec = {
        'pos': _vec(player.pos), 'vel': _vec(player.velocity),
        'angle': float(player.angle), 'pitch': float(player.pitch),
        'ground': bool(player.on_ground),
        'frame': None if frame is None else [float(c) for c in frame.down],
        'view_up': None if player.view_up is None else [float(c) for c in player.view_up],
    }
    portals = logic.portal_runtime
    rec['active'] = [bool(p.is_active()) for p in portals.portal_things]
    rec['fired'] = list(fired)
    fired.clear()
    rec['events'] = list(seen)
    seen.clear()
    combat = logic.combat_runtime
    rec['noise'] = [[[float(c) for c in e['pos']], e['source'], float(e['loudness'])]
                    for e in combat._gunfire_events]
    store = combat._monster_projectiles
    n = len(store)
    rec['projectiles'] = [[[float(c) for c in store.pos[i]], [float(c) for c in store.vel[i]]]
                          for i in range(n)]
    rec['monsters'] = [[things.index(m), [float(c) for c in m.pos]]
                       for m in logic.world_runtime.monster_things]
    world = logic.session_runtime.physics_world
    bodies = []
    if world is not None:
        for e in list(world._entities):
            body = world.get_body(e)
            if body is None or e not in things:
                continue
            bodies.append([things.index(e), [float(c) for c in body.centre],
                           [float(c) for c in body.velocity]])
    rec['bodies'] = bodies
    held = getattr(logic.prop_runtime, 'held', None)
    rec['held'] = things.index(held) if held is not None and held in things else None
    return rec


def run_case(app, name, level, ticks, spans, events, ops):
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'C': Qt.Key_C}
    os.makedirs(OUT, exist_ok=True)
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
        fired = []
        seen = []
        real_fire = logic.io_manager.fire_output
        Portal = logic.portal_runtime.portal_type

        def record(entity, output, *args, **kwargs):
            if Portal is not None and isinstance(entity, Portal):
                fired.append('%s.%s' % (entity.properties.get('name'), output))
            return real_fire(entity, output, *args, **kwargs)

        logic.io_manager.fire_output = record

        def listener(kind):
            def on(ev):
                data = {k: _plain(v, things) for k, v in sorted(ev.data.items())
                        if k not in ('logic', 'event', 'name')}
                seen.append([kind, data])
            return on
        for kind in EVENTS:
            logic.plugins.events.on(kind, listener(kind))
        start = _record(logic, things, fired, seen)
        start['t'] = 0
        result['frames'].append(start)
        for tick in range(1, ticks + 1):
            clock[0] += 1.0 / 60.0
            io = [[t, i, p] for (when, t, i, p) in events if when == tick]
            for target, input_name, param in io:
                logic.io_manager._execute_input(target, input_name, param, 'console')
            added = []
            for op in ops:
                if op[0] != tick:
                    continue
                _, _kind, pos, vel, owner, damage, lifetime = op
                logic.combat_runtime._monster_projectiles.add(
                    pos, vel, owner, damage, lifetime)
                added.append([list(pos), list(vel), owner, damage, lifetime])
            keys, names, mouse, use, shoot = set(), '', [0.0, 0.0], False, False
            for lo, hi, held, mx, my in spans:
                if lo <= tick <= hi:
                    for ch in held:
                        if ch == 'U':
                            use = True
                        elif ch == 'F':
                            shoot = True
                        elif ch not in names:
                            keys.add(table[ch])
                            names += ch
                    mouse[0] += mx
                    mouse[1] += my
            session.step(1, keys=keys, mouse=tuple(mouse), shoot=shoot, use=use)
            frame = _record(logic, things, fired, seen)
            frame['t'] = tick
            frame['in'] = {'keys': names, 'mouse': mouse, 'shoot': shoot, 'use': use}
            if io:
                frame['io'] = io
            if added:
                frame['projectiles_added'] = added
            result['frames'].append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    return result


def summary(result):
    """What happened, for the one running the emitter."""
    lines = []
    for f in result['frames']:
        bits = []
        if f['fired']:
            bits.append('fired %s' % f['fired'])
        if f['events']:
            bits.append('events %s' % [e[0] for e in f['events']])
        if bits:
            lines.append('  t%d %s' % (f['t'], ' '.join(bits)))
    return '\n'.join(lines[:30])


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
