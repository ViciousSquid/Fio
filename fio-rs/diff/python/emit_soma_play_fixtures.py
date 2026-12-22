"""Emit Play fixtures of the player meeting Soma bodies, tick by tick.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_soma_play_fixtures.py [case ...]

Plays the maps of ``emit_soma_player_fixtures.py`` (``fio-rs/diff/maps/
soma_player_*.json``: walking and running into light bodies, a heavy one
walked into, pinned and crushed against a wall, shoved in the open, a raft
ridden and a ball slid off, held and carried bodies, a crowd, a wall-gravity
volume) with the same keys and scripted ops, and three more written here:
``soma_play_climb`` (a turned heavy crate jumped onto, stood on, walked off;
a drum on its side), ``soma_play_noclip`` (walked through a drum with the
player's physics off, then into it with it on), ``soma_play_jump`` (a light
drum jumped on and ridden as it is knocked) and ``soma_play_throw`` (unarmed, a
drum taken off a shelf with the use key, carried, thrown by the fire button; a
heavier one taken, put down, taken again and thrown) and the bodies touching
each other of ``contact_case`` (``soma_play_contact``, and ``_reversed``: the
same bodies in the other row order), and ``soma_play_faces`` (clipped brushes
made prop_physics with Collision Shape Mesh, met as their faces). A tick's keys may carry ``E`` (the use key,
``set_use_key_pressed``) and ``F`` (the fire button as the tick takes it,
``queue_shot``: Python's view would queue no click here, unarmed; Rust's
``PlaySession::click`` does, to throw the held body -- a deviation). The
throw case runs with Rust's throw (owner, 2026-12-21: ``rust_throw_speed``,
slower and falling with the mass over every mass that can be held) put into
``PropSession.throw``, so the rest of the throw is still compared tick by
tick.

After every tick it records the player (``pos``, ``velocity``,
``push_velocity``, ``on_ground``, what it stands on: a body by its thing's
index, a brush by its index), its health, and every body's centre,
orientation, velocity, spin and whether it is awake, and what the player holds
(``prop_runtime.held``, by its thing's index). Read by
``fio-rs/crates/fio-diff/tests/soma_play.rs``, which replays the session
through ``fio_sim::PlaySession`` and compares every value bit for bit.

Python is held to the owner's rule for Rust Fio here as in
``emit_soma_step_fixtures.py``: a drum meets other bodies as its cylinder,
never as its model's mesh (``drums_as_cylinders``).
"""
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_play')

sys.path.insert(0, HERE)
import emit_soma_player_fixtures as player_fx  # noqa: E402

prop, brush, level = player_fx.prop, player_fx.brush, player_fx.level
DRUM, BALL, BOOK = player_fx.DRUM, player_fx.BALL, player_fx.BOOK


def climb_case():
    """A low, heavy drum turned about the vertical (met as its turned box)
    is walked into, jumped onto, stood on and walked off; then a light drum
    lying on its side (a box turned about z) is walked into and pushed."""
    lvl = level([], [
        prop("Crate", (0, 17, 0), DRUM, mass=400.0, rotation=[0, 30, 0], scale=[1.5, 0.5, 1.5]),
        prop("Side", (0, 30, 260), DRUM, mass=2.0, rotation=[0, 0, 90]),
    ], start=(0.0, 60.0, -160.0))

    def keys(t):
        if t < JUMP_AT:
            return 'W'
        if t < JUMP_AT + 4:
            return 'W '
        if t < 120:
            return 'W'
        if t < 140:
            return ''
        if t < 170:
            return 'S'
        if t < 140:
            return ''
        return 'W' if t < 320 else ''
    return lvl, 360, keys, None


JUMP_AT = 30


def noclip_case():
    """With its physics off the player walks through a drum and touches
    nothing; with it back on, walks back into the drum."""
    lvl = level([], [
        prop("Ghost", (0, 30, 0), DRUM, mass=1.0),
    ], start=(0.0, 60.0, -150.0))

    def keys(t):
        if t < 150:
            return 'W'
        if t < 170:
            return ''
        return 'S' if t < 320 else ''

    def ops(t):
        if t == 0:
            return [{"op": "physics", "on": False}]
        if t == 150:
            return [{"op": "physics", "on": True}]
        return []
    return lvl, 360, keys, ops


def jump_case():
    """A wide, low, light drum jumped onto, stood on while it is knocked
    along and spun (ridden), jumped on again and walked off."""
    lvl = level([], [
        prop("Raft", (0, 17, 0), DRUM, scale=[2.5, 0.5, 2.5], mass=2.0),
    ], start=(0.0, 60.0, -160.0))

    def keys(t):
        if t < 24:
            return 'W'
        if t < 28:
            return 'W '
        if t < 46:
            return 'W'
        if 200 <= t < 204:
            return ' '
        if 204 <= t < 280:
            return 'D'
        return ''

    def ops(t):
        if t in (90, 130):
            return [{"op": "impulse", "thing": 1, "j": [1500.0, 0.0, 300.0],
                     "point": [0.0, 17.0, 40.0]}]
        if t == 160:
            return [{"op": "impulse", "thing": 1, "j": [0.0, 0.0, 0.0],
                     "point": None, "spin": [0.0, 1.5, 0.0]}]
        return []
    return lvl, 320, keys, ops


def throw_case():
    """Unarmed: E picks a drum up (held as a body, ``Soma.hold``), it is
    carried a while, and the fire button throws it (``prop_runtime.throw``:
    ``THROW_SPEED`` over the square root of the mass, plus the player's
    velocity; Rust's ``rust_throw_speed`` here); a second, heavier drum
    (12 kg) is picked up and put down with E, then picked up again and
    thrown, slower. The
    fire button reaches the tick as ``queue_shot`` (see the module doc: the
    view's gate is Rust's ``PlaySession::click``)."""
    lvl = level([
        brush("shelf", (0, 30, -110), (80, 60, 80)),
        brush("shelf2", (90, 30, -200), (80, 60, 80)),
    ], [
        prop("Thrown", (0, 95, -110), DRUM, mass=0.1),    # 2 kg (legacy units)
        prop("Dropped", (90, 95, -200), DRUM, mass=0.6),  # 12 kg
    ], start=(0.0, 60.0, -200.0))

    def keys(t):
        k = 'W' if t < 20 else ''
        if t == 24:
            k += 'E'                      # picked up
        if 40 <= t < 70:
            k += 'S'                      # carried back
        if t == 90:
            k += 'F'                      # thrown
        if t == 100:
            k += 'F'                      # nothing held: no weapon, nothing
        if 130 <= t < 150:
            k += 'A'
        if t == 152:
            k += 'E'                      # the heavy one picked up
        if t == 190:
            k += 'E'                      # and put down
        if t == 215:
            k += 'E'                      # taken again
        if t == 240:
            k += 'F'                      # and thrown: slower, being heavier
        return k
    return lvl, 300, keys, None


def contact_case(reverse=False):
    """Loose bodies placed touching each other (the drums 30 above the
    floor, so they meet in the air first) and walked into, some awake, most
    asleep by then: three drums side by side (45.64 across, so touching to
    within a hundredth); a drum against a crate-sized book (a box); a drum
    that topples against a ball and a drum 4 inside another (parted by
    ``_recover``). ``reverse``: the same bodies in the other row order."""
    across = 45.64
    things = [
        prop("RowA", (0, 30, 0), DRUM, mass=1.0),
        prop("RowB", (across, 30, 0), DRUM, mass=2.0),
        prop("RowC", (across * 0.5, 30, across * 0.87), DRUM, mass=0.5),
        prop("Crate", (6, 30, 150), BOOK, mass=1.0, scale=[4.0, 4.0, 4.0]),
        prop("Beside", (6, 30, 210), DRUM, mass=0.5),
        prop("Tall", (0, 30, 300), DRUM, mass=0.5, topples=True, scale=[0.7, 1.4, 0.7]),
        prop("Ball", (3, 14, 332), BALL, mass=0.3, rolls=True),
        prop("In1", (-140, 30, 200), DRUM, mass=1.0),
        prop("In2", (-140 + across - 4.0, 30, 200), DRUM, mass=1.0),
    ]
    lvl = level([], things[::-1] if reverse else things, start=(4.0, 60.0, -120.0))

    def keys(t):
        if t < 20:
            return ''
        if t < 300:
            return 'W'
        if t < 330:
            return 'D'
        if t < 440:
            return 'S'
        return ''
    return lvl, 480, keys, None


# Rust's ``fio_sim::pickups::throw_speed`` (Python: ``THROW_SPEED`` 750
# over ``sqrt(max(1, mass / STANDARD_MASS))``, the same speed up to 20 kg).
RUST_THROW_SPEED, RUST_THROW_MASS, RUST_THROW_SPEED_MAX = 450.0, 8.0, 700.0


def faces_case():
    """Clipped brushes made prop_physics with Collision Shape Mesh, met as
    their faces: a heavy ramp landed on, stood on and walked up and off,
    with a drum dropped on its slope; then a light wedge walked into and
    shoved, and one that falls, turning, off the edge of a step."""
    from engine import brush_geometry
    from engine.physics import brush_body

    def clipped(name, pos, size, n, d, **over):
        b = brush(name, pos, size, is_physics=True)
        brush_body.make(b)
        b.update(over)
        brush_geometry.clip_brush(b, n, d)
        return {k: v for k, v in b.items() if not k.startswith('_')}     # caches

    s, c = math.sin(math.radians(12.0)), math.cos(math.radians(12.0))
    lvl = level([
        # The slope rises along +z from the ramp's near foot.
        clipped("ramp", (0, 50, 0), (160, 100, 200), (0.0, c, -s), c * 4.0 + s * 100.0,
                physics_density=40.0, physics_collision="mesh"),
        clipped("wedge", (300, 32, -160), (64, 64, 64), (0.6, 0.8, 0.0), 0.6 * 300 + 0.8 * 36,
                physics_density=0.05, physics_collision="mesh"),
        brush("step", (-300, 40, 0), (80, 80, 80)),
        clipped("off", (-345, 130, 0), (60, 40, 60), (-0.6, 0.8, 0.0), 0.6 * 345 + 0.8 * 126,
                physics_topples=True, physics_collision="mesh"),
    ], [
        prop("Drum", (40, 160, 40), DRUM, mass=10.0),
    ], start=(-30.0, 200.0, 0.0))

    def keys(t):
        if t < 60:
            return ''
        if t < 80:
            return 'W'
        if t < 100:
            return ''
        if t < 140:
            return 'S'
        return 'A' if t < 330 else ''
    return lvl, 360, keys, None


def rust_throw_speed(mass):
    from engine.physics.rules import MIN_MASS, STANDARD_MASS
    try:
        m = float(mass)
    except (TypeError, ValueError):
        m = STANDARD_MASS
    if not math.isfinite(m):
        m = STANDARD_MASS
    m = max(MIN_MASS, m)
    return min(RUST_THROW_SPEED_MAX, RUST_THROW_SPEED * math.sqrt(RUST_THROW_MASS / m))


def rust_throw(self):
    """``PropSession.throw`` with ``rust_throw_speed``: otherwise Python's."""
    import engine.prop_runtime as pr
    prop = self.held
    player = self.logic.player_runtime.player
    if prop is None or player is None or not self._holds(prop):
        return False
    forward = pr._forward(player)
    speed = rust_throw_speed(prop.properties.get("mass", pr.STANDARD_MASS))
    velocity = [forward[i] * speed for i in range(3)]
    moving = getattr(player, "velocity", None)
    try:
        velocity = [velocity[i] + float(moving[i]) for i in range(3)]
    except (TypeError, ValueError, IndexError):
        pass
    self._let_go(prop, velocity)
    return True

CASES = dict(player_fx.CASES)
CASES.update({
    'soma_play_climb': climb_case,
    'soma_play_noclip': noclip_case,
    'soma_play_jump': jump_case,
    'soma_play_throw': throw_case,
    'soma_play_contact': contact_case,
    'soma_play_faces': faces_case,
    'soma_play_contact_reversed': lambda: contact_case(reverse=True),
})


def drums_as_cylinders():
    """The owner's rule for Rust Fio (see emit_soma_step_fixtures.py)."""
    from engine.physics import soma as soma_mod
    from engine.physics.rigid import CYLINDER
    standing = soma_mod.Soma._standing_meshes

    def _standing_meshes(self):
        meshes = standing(self)
        if meshes:
            meshes = {i: m for i, m in meshes.items() if self._rows.kind[i] != CYLINDER} or None
        return meshes

    soma_mod.Soma._standing_meshes = _standing_meshes


def _vec(v):
    return [float(v[0]), float(v[1]), float(v[2])]


def player_row(session, player, things, brushes):
    g = getattr(player, 'ground_object', None)
    ground = None
    if isinstance(g, dict):
        g = g.get('_src', g)
        entity = g.get('_physics_proxy')
        if entity is not None:
            ground = ['body', next((k for k, t in enumerate(things) if t is entity), -1)]
        else:
            ground = ['brush', next((k for k, b in enumerate(brushes) if b is g), -1)]
    elif g is not None:
        ground = ['other']
    pv = getattr(player, 'push_velocity', None)
    return {'pos': _vec(player.pos), 'v': _vec(player.velocity),
            'pv': None if pv is None else _vec(pv), 'on_ground': bool(player.on_ground),
            'ground': ground,
            'health': float(session.logic.player_runtime.player_health)}


def body_rows(soma, things):
    soma._pack()
    rows = soma._rows
    out = []
    for i, e in enumerate(soma._entities):
        out.append({
            'thing': next((k for k, t in enumerate(things) if t is e), -1),
            'x': rows.position[i].tolist(), 'q': rows.orientation[i].tolist(),
            'v': rows.velocity[i].tolist(), 'w': rows.spin[i].tolist(),
            'awake': bool(rows.awake[i]),
        })
    return out


def apply_ops(session, soma, things, ops):
    rest = []
    player = session.logic.player_runtime.player
    for op in ops or ():
        if op['op'] == 'physics':
            player.physics_enabled = op['on']
        else:
            rest.append(op)
    player_fx.apply_ops(session, soma, things, rest)


def run_case(app, name, build):
    import random
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    lvl, ticks, keys, ops = build()
    path = os.path.join(MAPS_OUT, name + '.json')
    if name in player_fx.CASES:
        # Written by emit_soma_player_fixtures.py: the same map.
        with open(path) as f:
            assert json.load(f) == json.loads(json.dumps(lvl)), path
    else:
        with open(path, 'w') as f:
            json.dump(lvl, f, indent=1)
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'R': Qt.Key_Shift}
    from engine.prop_runtime import PropSession
    if not hasattr(PropSession, '_python_throw'):
        PropSession._python_throw = PropSession.throw
    PropSession.throw = rust_throw if name == 'soma_play_throw' else PropSession._python_throw
    session = FioTestSession(app, path, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        session.start_play()
        logic = session.logic
        soma = logic.session_runtime.physics_world
        things = session.state.things
        brushes = session.state.brushes
        player = logic.player_runtime.player
        record = [{'player': player_row(session, player, things, brushes),
                   'bodies': body_rows(soma, things)}]
        all_ops = []
        on_body = 0
        for tick in range(ticks):
            clock[0] += 1.0 / 60.0
            now = ops(tick) if ops else []
            all_ops.append(now)
            apply_ops(session, soma, things, now)
            k = keys(tick)
            session.step(1, keys={table[c] for c in k if c in table},
                         use='E' in k, shoot='F' in k)
            player = logic.player_runtime.player
            row = player_row(session, player, things, brushes)
            on_body += bool(row['ground'] and row['ground'][0] == 'body')
            held = logic.prop_runtime.held
            record.append({'player': row, 'bodies': body_rows(soma, things),
                           'held': None if held is None else
                           next(k for k, t in enumerate(things) if t is held)})
        doc = {'level': path.replace(os.sep, '/'),
               'keys': [keys(t) for t in range(ticks)], 'ops': all_ops, 'ticks': record}
        last = record[-1]
        print(name, 'ticks', ticks, 'bodies', len(last['bodies']), 'steps', soma.physics_steps,
              'on a body', on_body, 'health', last['player']['health'],
              'player', [round(c, 2) for c in last['player']['pos']])
    finally:
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    out = os.path.join(FIX_OUT, name + '.json')
    with open(out, 'w', encoding='utf-8', newline='\n') as f:
        json.dump(doc, f, separators=(',', ':'))
        f.write('\n')
    sys.stdout.flush()


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    if os.environ.get('PYTHONHASHSEED') != '0':
        print("warning: PYTHONHASHSEED is not 0", file=sys.stderr)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    drums_as_cylinders()
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    for name in sys.argv[1:] or list(CASES):
        run_case(app, name, CASES[name])


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
