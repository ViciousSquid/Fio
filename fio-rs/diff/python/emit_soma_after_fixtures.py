"""Emit fixtures for what Soma does around its solver (fio-physics
`soma::after`, `soma::gravity`): whole Play sessions with physics props in
which each ported function's inputs are snapshotted when Python calls it,
and its outputs (rows, events, listener calls, entity writes) after.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_soma_after_fixtures.py [map ...]

Functions recorded (`fn` of a record): `_recover`, `_stop_lost`,
`_limit_speed`, `_refresh_carried`, `_after_step` (with `_impacts`, the
rest / impact listeners and `drain_events`), `render_poses`,
`_ask_gravity`, the gravity block of `_fixed_step` (`ask_step`: from its
`_gravity_live` to `rigid.step`'s `gravity_vec`) and `_wake_in_volumes`
(with `_pull_turns` / `_release`). A record holds the Soma rows it reads
(`in`) and what it changed (`out`); a function called often is recorded at
most `CAP` times a map (always when it does something).

Maps: the stepped scenarios of `emit_soma_step_fixtures.py`
(`fio-rs/diff/maps/soma_*.json`, `soma_hold` with its script),
`maps/gravity_test.json`, and four written here: `soma_overlap` (bodies
placed inside each other, one against a wall, one carried), `soma_fling`
(bodies flung past MAX_SPEED / MAX_SPIN, two given a lost state),
`soma_carry` (a drum carried kinematic, moved and turned, then dropped) and
`soma_gravity_switch` (an up-gravity volume flipped, disabled, turned east
and enabled with drums in it, a zero-g volume toggled, a drum knocked out
of the volume). Writes `fio-rs/diff/fixtures/soma_after/<map>.json`; read
by `fio-rs/crates/fio-diff/tests/soma_after.rs` and `soma_gravity.rs`.
"""
import os, sys, json, math
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

import numpy as np

TICKS = 360
CAP = 10
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_after')

DRUM = "assets/models/Oil_Drum.obj"
BALL = "assets/models/ball.obj"


def prop(name, pos, model, **over):
    p = {
        "type": "prop_physics", "io_enabled": True, "name": name,
        "id": "00000000-0000-5000-8000-%012d" % (abs(hash(name)) % 10**12),
        "model_path": model, "render_mode": "model",
        "carry_enabled": True, "drop_velocity": 0.0,
        "drop_angular_velocity": [0.0, 0.0, 0.0], "collect_enabled": False,
        "mass": 20.0, "collision_size": [0.0, 0.0, 0.0], "physics_enabled": True,
        "no_collision": False, "collision_shape": "aabb", "gravity": True,
        "friction": 0.55, "linear_damping": 0.08, "angular_damping": 0.12,
        "disabled": False, "rotation": [0, 0, 0], "scale": [1.0, 1.0, 1.0],
        "bounciness": 0.3,
    }
    p.update(over)
    return {"type": "prop_physics", "pos": list(pos), "properties": p, "io_connections": []}


def brush(name, pos, size, **over):
    b = {"name": name, "pos": list(pos), "size": list(size)}
    b.update(over)
    return b


def level(name, brushes, things, start=(0.0, 40.0, -900.0)):
    ps = {"type": "playerstart", "pos": list(start),
          "properties": {"type": "playerstart", "name": "PlayerStart", "primary": True,
                         "angle": 0, "id": "00000000-0000-5000-8000-000000000001"}}
    return {"version": 5, "brushes": [brush("floor", (0, -8, 0), (2048, 16, 2048))] + brushes,
            "things": [ps] + things, "_name": name}


def room():
    return [brush("wall_w", (-500, 150, 0), (32, 300, 1000)), brush("wall_e", (500, 150, 0), (32, 300, 1000)),
            brush("wall_n", (0, 150, 500), (1000, 300, 32)), brush("wall_s", (0, 150, -500), (1000, 300, 32))]


def scenarios():
    out = []
    out.append(level("soma_overlap", [brush("wall", (-200, 100, 0), (32, 200, 400))], [
        prop("A0", (0, 30, 0), DRUM), prop("A1", (9, 30, 3), DRUM),
        prop("B0", (100, 30, 0), DRUM), prop("B1", (104, 30, 10), DRUM, mass=60.0),
        prop("B2", (112, 30, 4), DRUM, mass=5.0),
        # Against the wall: the one beside it is held, the other moves.
        prop("W0", (-170, 30, 0), DRUM), prop("W1", (-162, 30, 2), DRUM),
        # One carried (kinematic, op at tick 0): the other takes the move.
        prop("K0", (0, 30, 150), DRUM), prop("K1", (7, 30, 150), DRUM),
        prop("Ball", (200, 20, 0), BALL, rolls=True), prop("Ball2", (206, 20, 2), BALL, rolls=True),
    ]))
    out.append(level("soma_fling", room(), [
        prop("F0", (0, 30, 0), DRUM), prop("F1", (100, 30, 0), DRUM),
        prop("F2", (-100, 30, 0), DRUM), prop("F3", (0, 30, 100), DRUM, topples=True),
        prop("F4", (0, 30, -100), BALL, rolls=True, mass=2.0),
    ]))
    out.append(level("soma_carry", room(), [
        prop("C0", (0, 30, 0), DRUM, topples=True, rotation=[0, 0, 80]),
        prop("C1", (80, 30, 0), DRUM),
        prop("C2", (-80, 30, 40), DRUM),
    ]))
    out.append(level("soma_gravity_switch", room() + [
        brush("ceiling", (0, 408, 0), (1000, 16, 1000)),
        brush("Up_Volume", (0, 200, 0), (600, 400, 600), is_gravity_volume=True, gravity_direction="up",
              gravity_strength=0.5, gravity_enabled=True, gravity_blend_time=0.3),
        brush("Zero_Volume", (220, 200, 220), (120, 400, 120), is_gravity_volume=True,
              gravity_direction="down", gravity_strength=0.0, gravity_enabled=True, gravity_blend_time=0.0),
    ], [
        prop("G0", (0, 30, 0), DRUM), prop("G1", (100, 30, 50), DRUM, topples=True),
        prop("G2", (-120, 30, -80), DRUM), prop("G3", (220, 30, 220), DRUM),
        prop("G4", (250, 30, -10), BALL, rolls=True, mass=3.0),
        prop("Out", (-400, 30, 0), DRUM),
    ]))
    return out


# -- scripts: ops fed before a tick's session step ------------------------------------

def hold_script(tick):
    ops = []
    if 30 <= tick < 150:
        k = tick - 30
        ops.append({"op": "hold", "thing": 1,
                    "at": [-40.0 + 2.5 * k, 70.0 + 20.0 * math.sin(k * 0.05), 10.0 * math.cos(k * 0.03)],
                    "turn": 1.5 * k})
    elif tick == 150:
        ops.append({"op": "let_go", "thing": 1, "v": [-260.0, 180.0, 40.0]})
    elif 220 <= tick < 290:
        k = tick - 220
        ops.append({"op": "hold", "thing": 1, "at": [-60.0 + k, 60.0, 0.0], "turn": -k})
    elif tick == 290:
        ops.append({"op": "let_go", "thing": 1, "v": None})
    if tick == 40:
        ops.append({"op": "impulse", "thing": 3, "j": [120000.0, 40000.0, 0.0], "point": [-150.0, 70.0, -60.0]})
    return ops


def overlap_script(tick):
    return [{"op": "kinematic", "thing": 8, "on": True}] if tick == 0 else []


def fling_script(tick):
    ops = []
    if tick == 30:
        ops.append({"op": "impulse", "thing": 1, "j": [3400000.0, 200000.0, 0.0], "point": None})
    if tick == 60:
        ops.append({"op": "impulse", "thing": 2, "j": [0.0, 600000.0, 0.0], "point": [-80.0, 30.0, 0.0]})
    if tick == 64:
        ops.append({"op": "impulse", "thing": 5, "j": [9000.0, 0.0, 9000.0], "point": [0.0, 34.0, -100.0]})
    if tick == 90:
        ops.append({"op": "poison", "thing": 3, "what": "v"})
    if tick == 120:
        ops.append({"op": "poison", "thing": 4, "what": "q"})
    if tick == 150:
        ops.append({"op": "impulse", "thing": 4, "j": [-3000.0, 2000.0, 0.0], "point": None})
    return ops


def carry_script(tick):
    ops = []
    if tick == 20:
        ops.append({"op": "kinematic", "thing": 1, "on": True})
    elif 20 < tick <= 120:
        k = tick - 20
        ops.append({"op": "place", "thing": 1, "pos": [0.0 + 1.5 * k, 30.0 + 0.4 * k, 6.0 * math.sin(k * 0.1)],
                    "rotation": [0.0, 3.0 * k, 0.0]})
    elif tick == 121:
        ops.append({"op": "kinematic", "thing": 1, "on": False})
    if tick == 200:
        ops.append({"op": "kinematic", "thing": 2, "on": True})
    elif 200 < tick <= 230:
        ops.append({"op": "place", "thing": 2, "pos": [80.0, 30.0 + 2.0 * (tick - 200), 0.0], "rotation": None})
    elif tick == 231:
        ops.append({"op": "kinematic", "thing": 2, "on": False})
    return ops


def switch_script(tick):
    ops = []
    if tick == 90:
        ops.append({"op": "volume", "name": "Up_Volume", "input": "FlipGravity"})
    if tick == 170:
        ops.append({"op": "volume", "name": "Up_Volume", "input": "Disable"})
    if tick == 200:
        ops.append({"op": "volume", "name": "Up_Volume", "input": "SetGravity", "param": "east"})
    if tick == 230:
        ops.append({"op": "volume", "name": "Up_Volume", "input": "Enable"})
    if tick == 280:
        ops.append({"op": "volume", "name": "Zero_Volume", "input": "Toggle"})
    if tick == 300:
        ops.append({"op": "impulse", "thing": 3, "j": [-200000.0, 0.0, 0.0], "point": None})
    if tick == 310:
        ops.append({"op": "volume", "name": "Up_Volume", "input": "SetGravity", "param": "up"})
    return ops


SCRIPTS = {"soma_hold": hold_script, "soma_overlap": overlap_script, "soma_fling": fling_script,
           "soma_carry": carry_script, "soma_gravity_switch": switch_script}


def apply_ops(session, soma, things, ops):
    for op in ops:
        if op["op"] == "volume":
            b = next(b for b in session.state.brushes if b.get('name') == op["name"])
            session.logic.gravity_runtime.handle_input(b, op["input"], op.get("param", ''))
            continue
        e = things[op["thing"]]
        if op["op"] == "hold":
            soma.hold(e, op["at"], op["turn"])
        elif op["op"] == "let_go":
            soma.let_go(e, op["v"])
        elif op["op"] == "impulse":
            soma.impulse(e, op["j"], op["point"])
        elif op["op"] == "kinematic":
            soma.set_kinematic(e, op["on"])
        elif op["op"] == "place":
            e.pos = list(op["pos"])
            if op["rotation"] is not None:
                e.properties['rotation'] = list(op["rotation"])
        elif op["op"] == "poison":
            soma._pack()
            i = soma._indices[id(e)]
            if op["what"] == "v":
                soma._rows.velocity[i] = [float('nan'), 0.0, 0.0]
            else:
                soma._rows.orientation[i] = [float('nan'), 0.0, 0.0, 0.0]
            soma._rows.awake[i] = True


# -- snapshots ---------------------------------------------------------------------

COLS = {
    'x': '_rows.position', 'q': '_rows.orientation', 'v': '_rows.velocity', 'w': '_rows.spin',
    'still': '_rows.still', 'awake': '_rows.awake', 'kind': '_rows.kind', 'half': '_rows.half',
    'inv_mass': '_rows.inv_mass', 'falls': '_rows.falls', 'moves': '_rows.moves', 'g': '_rows.gravity',
    'known': '_gravity_known', 'grace': '_gravity_grace', 'glo': '_gravity_lo', 'ghi': '_gravity_hi',
    'offset': '_offset', 'origin': '_origin', 'pe': '_physics_enabled', 'solid': '_solid',
    'kin': '_kinematic', 'inactive': '_inactive', 'tier': '_tier', 'support': '_support',
    'quiet': '_quiet', 'held': '_held', 'blame': '_blame', 'topples': '_topples',
    'grounded': '_grounded', 'was_tipped': '_was_tipped', 'spos': '_synced_pos', 'sturn': '_synced_turn',
}
GRAV = ['g', 'known', 'grace', 'glo', 'ghi']


class Rec:
    """The map being recorded."""
    def __init__(self):
        self.records, self.calls, self.kept = [], {}, {}
        self.tick = 0
        self.session = None
        self.writes = []          # a stack of [(kind, row, values)]
        self.notices = None
        self.ask_step = None


REC = Rec()


def snap(soma, keys):
    out = {}
    for k in keys:
        name = COLS[k]
        a = soma._column(name)
        out[k] = a.tolist()
    return out


def recover_set(soma):
    r = soma._recover_rows
    return None if r is None else sorted(int(i) for i in r)


def prev(soma):
    if soma._prev_position is None:
        return None
    return [soma._prev_position.tolist(), soma._prev_orientation.tolist()]


def intact(soma):
    out = []
    for e in soma._entities:
        mine = soma._written.get(id(e))
        if mine is None:
            out.append([False, False])
            continue
        props = getattr(e, 'properties', None)
        out.append([e.__dict__.get('pos') is mine[0],
                    not (isinstance(props, dict) and props.get('rotation') is not mine[1])])
    return out


def field_state(soma):
    field = soma.gravity_field
    if field is None:
        return {'token_same': False, 'vols': []}
    vols = [[v.brush.get('name'), bool(v.enabled), [float(c) for c in v.down], float(v.scale),
             [float(c) for c in v.lo], [float(c) for c in v.hi]] for v in field.volumes]
    return {'token_same': id(getattr(field, 'volumes', None)) == soma._gravity_token, 'vols': vols}


def downs(soma):
    field = soma.gravity_field
    names = {id(v): v.brush.get('name') for v in (field.volumes if field is not None else [])}
    return [[names.get(k), [float(c) for c in d]] for k, d in soma._volume_downs.items() if k in names]


def keep(fn, tag):
    """Whether to record this call of *fn*: up to CAP calls per *tag* (what
    the call did; falsy: nothing much, then only the first two and every
    ninth)."""
    REC.calls[fn] = REC.calls.get(fn, 0) + 1
    if not tag:
        n = REC.calls[fn]
        if not (n <= 2 or n % 9 == 0):
            return False
        tag = 'plain'
    key = (fn, tag)
    kept = REC.kept.get(key, 0)
    if kept >= CAP:
        return False
    REC.kept[key] = kept + 1
    return True


def add(fn, soma, inp, out):
    REC.records.append({'fn': fn, 'tick': REC.tick, 'step': int(soma.physics_steps),
                        'gravity': float(soma.gravity), 'in': inp, 'out': out})


def writes_of(rows, log):
    """Per row of *rows* (the order _sync walks them), what it wrote."""
    pos = {r: v for kind, r, v in log if kind == 'pos'}
    turn = {r: v for kind, r, v in log if kind == 'turn'}
    out = []
    for r in rows:
        if r in pos or r in turn:
            out.append([r, pos.get(r), turn.get(r)])
    return out


def install():
    from engine.physics import soma as S, rigid
    Soma = S.Soma
    orig = {}

    def wrap(name, fn):
        orig[name] = getattr(Soma, name)
        setattr(Soma, name, fn)

    set_positions, set_turns = S.set_positions, S.set_turns

    def rec_positions(objs, values):
        if REC.writes:
            soma = REC.session_soma
            for e, v in zip(objs, np.asarray(values).tolist()):
                REC.writes[-1].append(('pos', soma._indices[id(e)], v))
        return set_positions(objs, values)

    def rec_turns(objs, values):
        if REC.writes:
            soma = REC.session_soma
            for e, v in zip(objs, [list(map(float, a)) for a in values]):
                REC.writes[-1].append(('turn', soma._indices[id(e)], v))
        return set_turns(objs, values)
    S.set_positions, S.set_turns = rec_positions, rec_turns

    def _recover(self):
        keys = ['x', 'q', 'kind', 'half', 'inv_mass', 'kin', 'tier', 'awake', 'pe', 'solid', 'inactive',
                'support', 'quiet', 'still', 'offset', 'origin', 'spos', 'sturn'] + GRAV
        inp = snap(self, keys)
        inp.update(recover=recover_set(self), prev=prev(self), intact=intact(self), **field_state(self))
        REC.writes.append([])
        orig['_recover'](self)
        log = REC.writes.pop()
        moved = sorted({r for _, r, _ in log})
        out = snap(self, ['x', 'awake', 'quiet', 'support', 'still', 'origin', 'spos', 'sturn'] + GRAV)
        out.update(recover=recover_set(self), prev=prev(self),
                   writes=writes_of(sorted(int(i) for i in (self._recover_rows or ())), log))
        changed = out['x'] != inp['x']
        if keep('recover', changed and ('moved' if out['awake'] == inp['awake'] else 'woke')):
            add('recover', self, inp, out)
    wrap('_recover', _recover)

    def _stop_lost(self, moving):
        keys = ['x', 'v', 'w', 'q', 'awake', 'moves']
        inp = snap(self, keys)
        inp['moving'] = moving.tolist()
        ret = orig['_stop_lost'](self, moving)
        out = snap(self, ['v', 'w', 'q', 'awake', 'moves'])
        out['moving'] = ret.tolist()
        if keep('stop_lost', len(ret) != len(moving) and 'lost'):
            add('stop_lost', self, inp, out)
        return ret
    wrap('_stop_lost', _stop_lost)

    def _limit_speed(self, moving):
        inp = snap(self, ['v', 'w'])
        inp['moving'] = moving.tolist()
        orig['_limit_speed'](self, moving)
        out = snap(self, ['v', 'w'])
        tag = ('v' if out['v'] != inp['v'] else '') + ('w' if out['w'] != inp['w'] else '')
        if keep('limit_speed', tag):
            add('limit_speed', self, inp, out)
    wrap('_limit_speed', _limit_speed)

    def _refresh_carried(self):
        carried = np.flatnonzero(self._kinematic)
        inp = snap(self, ['x', 'q', 'v', 'origin', 'offset', 'kin'])
        place = []
        for i in carried.tolist():
            e = self._entities[i]
            props = getattr(e, 'properties', None)
            rot = props.get('rotation') if isinstance(props, dict) else None
            place.append([i, S._origin_of(e).tolist(),
                          [float(c) for c in rot] if isinstance(rot, (list, tuple)) else None])
        inp.update(place=place, recover=recover_set(self), prev=prev(self))
        orig['_refresh_carried'](self)
        out = snap(self, ['x', 'q', 'v', 'origin'])
        out.update(recover=recover_set(self), prev=prev(self))
        if carried.size and keep('refresh_carried', 'carried'):
            add('refresh_carried', self, inp, out)
    wrap('_refresh_carried', _refresh_carried)

    def _after_step(self, moving, contacts, was_awake):
        keys = ['x', 'q', 'v', 'awake', 'offset', 'origin', 'spos', 'sturn', 'grounded', 'support',
                'quiet', 'was_tipped', 'topples'] + GRAV
        inp = snap(self, keys)
        c = None
        if contacts is not None:
            c = {'body': contacts.body.tolist(), 'other': contacts.other.tolist(),
                 'normal': contacts.normal.tolist(), 'speed': contacts.speed.tolist()}
        inp.update(moving=moving.tolist(), was_awake=was_awake.tolist(), contacts=c,
                   own_g=None if self._own_g is None else self._own_g.tolist(),
                   intact=intact(self), **field_state(self))
        rc = []
        saved = []
        notices = []
        for i, e in enumerate(self._entities):
            body = self.bodies.get(id(e))
            cb = body.rest_callback
            rc.append(cb is not None)
            if cb is not None:
                def logged(entity, cb=cb, i=i):
                    notices.append(['restcb', i])
                    return cb(entity)
                saved.append((body, cb))
                body.rest_callback = logged
        inp['rest_callback'] = rc
        REC.notices = notices
        wanted = self.events_wanted
        self.events_wanted = True
        before_events = self.drain_events()
        REC.writes.append([])
        try:
            orig['_after_step'](self, moving, contacts, was_awake)
        finally:
            self.events_wanted = wanted
            for body, cb in saved:
                body.rest_callback = cb
        log = REC.writes.pop()
        REC.notices = None
        events = []
        for kind, entity, data in self.drain_events():
            row = self._indices[id(entity)]
            if kind == 'contact':
                o = data['other']
                events.append(['contact', row, None if o is None else self._indices[id(o)],
                               data['axis'], data['speed'], data['normal']])
            elif kind == 'landed':
                events.append(['landed', row, data['speed']])
            elif kind == 'toppled':
                events.append(['toppled', row, data['axis'], data['sign']])
            else:
                events.append(['rest', row])
        self._events = before_events if wanted else []
        out = snap(self, ['grounded', 'support', 'quiet', 'was_tipped', 'origin', 'spos', 'sturn'] + GRAV)
        out.update(events=events, notices=notices, writes=writes_of(moving.tolist(), log))
        kinds = {e[0] for e in events} | {n[0] for n in notices}
        tag = next((k for k in ('contact', 'toppled', 'restcb', 'rest', 'landed', 'impact') if k in kinds), None)
        if tag is None and inp['own_g'] is not None:
            tag = 'own_g'
        if keep('after_step', tag):
            add('after_step', self, inp, out)
    wrap('_after_step', _after_step)

    def _ask_gravity(self, field, index, dt):
        inp = snap(self, ['x'] + GRAV)
        inp.update(index=np.asarray(index).tolist(), dt=float(dt), **field_state(self))
        orig['_ask_gravity'](self, field, index, dt)
        out = snap(self, GRAV)
        tag = ('grace' if any(0.0 < g < 0.2 for g in out['grace']) else
               'g' if out['g'] != inp['g'] else None)
        if keep('ask_gravity', tag):
            add('ask_gravity', self, inp, out)
    wrap('_ask_gravity', _ask_gravity)

    def _gravity_live(self):
        if sys._getframe(1).f_code.co_name == '_fixed_step':
            inp = snap(self, ['x', 'awake', 'falls', 'pe', 'kin', 'inactive', 'tier', 'held'] + GRAV)
            inp.update(dt=Soma.FIXED_DT * max(0.0, float(self.time_scale)), **field_state(self))
            REC.ask_step = (self, inp)
        return orig['_gravity_live'](self)
    wrap('_gravity_live', _gravity_live)

    step = rigid.step

    def rigid_step(bodies, grid, dt, gravity, sleep=True, gravity_vec=None):
        pending, REC.ask_step = REC.ask_step, None
        if pending is not None:
            soma, inp = pending
            out = snap(soma, GRAV)
            out['own_g'] = None if gravity_vec is None else np.asarray(gravity_vec).tolist()
            field = soma.gravity_field
            live = field is not None and field.active
            tag = ('grace' if any(0.0 < g < 0.2 for g in out['grace']) else
                   'g' if out['g'] != inp['g'] else 'reset' if out['known'] != inp['known'] else None)
            if live and keep('ask_step', tag):
                add('ask_step', soma, inp, out)
        return step(bodies, grid, dt, gravity, sleep=sleep, gravity_vec=gravity_vec)
    rigid.step = rigid_step

    def _wake_in_volumes(self, volumes):
        keys = ['x', 'half', 'pe', 'kin', 'inactive', 'tier', 'falls', 'awake', 'held', 'still', 'quiet',
                'support', 'w', 'v'] + GRAV
        inp = snap(self, keys)
        inp.update(volumes=[v.brush.get('name') for v in volumes], downs=downs(self), **field_state(self))
        orig['_wake_in_volumes'](self, volumes)
        out = snap(self, ['known', 'grace', 'w', 'v', 'still', 'awake', 'quiet', 'support'])
        out['downs'] = downs(self)
        tag = ('release' if out['w'] != inp['w'] else 'downs' if out['downs'] != inp['downs'] else
               'woke' if out['awake'] != inp['awake'] else None)
        if keep('wake_in_volumes', tag):
            add('wake_in_volumes', self, inp, out)
    wrap('_wake_in_volumes', _wake_in_volumes)
    return orig


def record_render(soma):
    if soma._prev_position is None or not soma._entities:
        return
    inp = snap(soma, ['x', 'q', 'kin', 'offset', 'origin'])
    inp.update(prev=prev(soma), stepped=soma._stepped.tolist(), alpha=float(soma.interpolation_alpha))
    entities, origins, turns = soma.render_poses()
    out = {'rows': [soma._indices[id(e)] for e in entities],
           'origins': [] if origins is None else origins.tolist(),
           'turns': [] if turns is None else turns.tolist()}
    if keep('render_poses', bool(out['rows']) and 'rows'):
        add('render_poses', soma, inp, out)


def listen(soma):
    """A rest and an impact listener on every body (two on the first)."""
    soma._pack()
    rest, impact = [], []
    for i, e in enumerate(soma._entities):
        for lid in ((1, 2) if i == 0 else (1,)):
            def on_rest(entity, lid=lid):
                if REC.notices is not None:
                    REC.notices.append(['rest', soma._indices[id(entity)], lid])

            def on_impact(entity, speed, other, lid=lid):
                if REC.notices is not None:
                    REC.notices.append(['impact', soma._indices[id(entity)], lid, float(speed),
                                        None if other is None else soma._indices[id(other)]])
            soma.on_rest(e, on_rest)
            soma.on_impact(e, on_impact)
            rest.append([i, lid])
            impact.append([i, lid])
    return rest, impact


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    install()
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    levels = []
    for doc in scenarios():
        name = doc.pop('_name')
        path = os.path.join(MAPS_OUT, name + '.json')
        with open(path, 'w') as f:
            json.dump(doc, f, indent=1)
        levels.append(path)
    for name in ('soma_drop', 'soma_stack', 'soma_topple', 'soma_roll', 'soma_barrel_side', 'soma_pile',
                 'soma_hold'):
        levels.append(os.path.join(MAPS_OUT, name + '.json'))
    levels.append('maps/gravity_test.json')
    only = sys.argv[1:]
    for path in levels:
        name = os.path.splitext(os.path.basename(path))[0]
        if only and name not in only:
            continue
        global REC
        REC = Rec()
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        things = session.state.things
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        REC.session_soma = soma
        rest, impact = listen(soma)
        script = SCRIPTS.get(name)
        for tick in range(TICKS):
            REC.tick = tick
            apply_ops(session, soma, things, script(tick) if script else [])
            session.step(1)
            record_render(soma)
        doc = {'level': path, 'rest_listeners': rest, 'impact_listeners': impact,
               'things': [things.index(e) for e in soma._entities if e in things],
               'records': REC.records}
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump(doc, f, separators=(',', ':'))
        print(name, len(soma._entities), 'bodies', 'steps', soma.physics_steps,
              {'%s/%s' % k: REC.kept[k] for k in sorted(REC.kept)})
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
