"""Emit fixtures of Soma meeting the player, function by function.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_soma_player_fixtures.py [case ...]

Plays small maps (written here to ``fio-rs/diff/maps/soma_player_*.json``)
in the real editor, headless, the player walking or running into, standing
on, pinned by and pushing physics props of different masses -- light, heavy
(``HEAVY_MASS``), a barrel run into, balls, a held one, a carried
(kinematic) one, a crowd of small ones -- and one map in a wall-gravity
volume that pulls only the player (``_paxes`` across x). Scripted ops between
ticks (``Soma.hold``, ``impulse``, ``set_kinematic``; the player put
somewhere) set up the cases.

Every call of the ported functions of ``engine/physics/soma.py`` --
``player_colliders``, ``_player_push``, ``_player_clear``, ``_player_after``
(and its nested ``_player_clear``) -- is recorded: what it reads before
(Soma's rows and columns, the player, what ``_sync`` would find written)
and what it changed after (columns that changed, the player, the entity
writes ``_sync`` made, proxies, the colliders returned). Calls that change
nothing are thinned (one in ``QUIET_EVERY`` kept). Besides, direct calls
of ``_overlap_player`` (both of its paths and ``overlap_box``'s), the ball
proxy's faces (``_BALL_FACES``) and ``ball_planes`` keys, ``_transform``
and ``_player_in_wall`` on the same grid.

Writes ``fio-rs/diff/fixtures/soma_player/<case>.json``, read by
``fio-rs/crates/fio-diff/tests/soma_player.rs``.
"""
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_player')
QUIET_EVERY = 25

DRUM = "assets/models/Oil_Drum.obj"
BALL = "assets/models/ball.obj"
BOOK = "assets/models/prop_book.obj"


def prop(name, pos, model, **over):
    p = {
        "type": "prop_physics", "io_enabled": True, "name": name,
        "id": "00000000-0000-5000-8000-%012d" % (sum(map(ord, name)) * 7919 % 10**12),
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


def level(brushes, things, start=(0.0, 60.0, -300.0), angle=270, floor=True):
    ps = {"type": "playerstart", "pos": list(start),
          "properties": {"type": "playerstart", "name": "PlayerStart", "primary": True,
                         "angle": angle, "id": "00000000-0000-5000-8000-000000000001"}}
    base = [brush("floor", (0, -8, 0), (2048, 16, 2048))] if floor else []
    return {"version": 5, "brushes": base + brushes, "things": [ps] + things}


# -- the cases -------------------------------------------------------------------
#
# Each: (level, ticks, keys(tick) -> str, ops(tick) -> [op]). Keys: W S A D,
# 'R' (sprint), ' ' (jump). An op is applied before its tick's step.

def walk_case():
    """Walk into a light drum, which shoves a second one (_pass_along);
    back off, then into a book."""
    lvl = level([], [
        prop("A", (0, 30, 0), DRUM, mass=1.0),
        prop("B", (4, 30, 70), DRUM, mass=1.0),
        prop("Book", (-120, 10, 0), BOOK, mass=0.1),
    ])

    def keys(t):
        if t < 170:
            return 'W'
        if t < 230:
            return 'S'
        if t < 260:
            return 'A'
        return 'W' if t < 380 else ''
    return lvl, 420, keys, None


def run_case():
    """Run (sprint) into a drum that topples, then a ball met off its
    middle."""
    lvl = level([], [
        prop("Topple", (0, 30, 0), DRUM, topples=True, mass=1.0),
        prop("Ball", (60, 14, 260), BALL, rolls=True, mass=0.25),
    ], start=(0.0, 60.0, -260.0))

    def keys(t):
        if t < 120:
            return 'WR'
        if t < 150:
            return 'D'
        return 'WR' if t < 300 else 'W'
    return lvl, 360, keys, None


def heavy_case():
    """A heavy drum walked into (not pushed); the player put between a
    heavy drum and a wall (held off: ``_pinned``); a heavy ball sent fast
    into the player standing at the wall (crushed there)."""
    lvl = level([
        brush("wall", (0, 100, 140), (600, 200, 32)),
    ], [
        prop("Heavy", (0, 30, -60), DRUM, mass=20.0),
        prop("Press", (100, 30, 54.0), DRUM, mass=20.0),
        prop("Roller", (-160, 25, -80), BALL, rolls=True, mass=15.0, scale=[3.0, 3.0, 3.0]),
    ], start=(0.0, 60.0, -220.0))

    def keys(t):
        if t < 90:
            return 'W'
        if t < 120:
            return 'S'
        if t < 150:
            return 'D'
        if t < 190:
            return 'W'
        if 210 <= t < 240:
            return 'S'
        return ''

    def ops(t):
        out = []
        if t == 200:
            out.append({"op": "place", "at": [100.0, 50.0, 98.0]})
        if t == 270:
            out.append({"op": "place", "at": [-160.0, 52.0, 95.0]})
        if t == 272:
            out.append({"op": "impulse", "thing": 3, "j": [0.0, 0.0, 90000.0], "point": None})
        return out
    return lvl, 340, keys, ops


def drop_case():
    """A heavy ball rolled into the player in the open (shoved aside, not
    pinned), then a heavy drum let fall on them (crushed from above)."""
    lvl = level([], [
        prop("Drop", (200, 400, 60), DRUM, mass=25.0),
        prop("Roller", (0, 25, -380), BALL, rolls=True, mass=15.0, scale=[3.0, 3.0, 3.0]),
    ], start=(0.0, 60.0, -220.0))

    def keys(t):
        return ''

    def ops(t):
        out = []
        if t == 0:
            out.append({"op": "kinematic", "thing": 1, "on": True})
        if t == 5:
            out.append({"op": "impulse", "thing": 2, "j": [0.0, 0.0, 60000.0], "point": None})
        if t == 100:
            out.append({"op": "place", "at": [200.0, 52.0, 60.0]})
        if t == 102:
            out.append({"op": "kinematic", "thing": 1, "on": False})
        return out
    return lvl, 170, keys, ops


def stand_case():
    """Stand on a wide drum that is pushed and turned (ridden), then on a
    ball (slid off)."""
    lvl = level([], [
        prop("Raft", (0, 30, 0), DRUM, scale=[2.5, 1.0, 2.5], mass=3.0),
        prop("Ball", (300, 30, 0), BALL, rolls=True, scale=[2.0, 2.0, 2.0], mass=0.5),
    ], start=(0.0, 140.0, 0.0))

    def keys(t):
        return 'W' if 260 <= t < 280 else ''

    def ops(t):
        out = []
        if t in (60, 110):
            out.append({"op": "impulse", "thing": 1, "j": [3000.0, 0.0, 600.0],
                        "point": [0.0, 30.0, 40.0]})
        if t == 160:
            out.append({"op": "impulse", "thing": 1, "j": [0.0, 0.0, 0.0],
                        "point": None, "spin": [0.0, 2.0, 0.0]})
        if t == 230:
            out.append({"op": "place", "at": [300.0, 130.0, 6.0]})
        return out
    return lvl, 330, keys, ops


def held_case():
    """A drum held in front of the walking player, a carried (kinematic)
    one, and a light one beside them."""
    lvl = level([], [
        prop("Held", (-60, 30, 0), DRUM, mass=1.0),
        prop("Carried", (60, 30, 0), DRUM, mass=1.0),
        prop("Free", (0, 30, 60), DRUM, mass=0.4),
    ], start=(0.0, 60.0, -200.0))

    def keys(t):
        return 'W' if t < 200 else ('S' if t < 240 else '')

    def ops(t):
        out = []
        if 20 <= t < 200:
            out.append({"op": "hold", "thing": 1, "at": [-30.0, 40.0, -60.0 + 0.6 * t], "turn": 0.5 * t})
        if t == 200:
            out.append({"op": "let_go", "thing": 1, "v": None})
        if t == 20:
            out.append({"op": "kinematic", "thing": 2, "on": True})
        if t == 210:
            out.append({"op": "kinematic", "thing": 2, "on": False})
        return out
    return lvl, 280, keys, ops


def crowd_case():
    """Many books on the floor the player walks through, and a pile of
    small balls dropped round the player (the vectorised paths)."""
    things = []
    k = 0
    for i in range(6):
        for j in range(5):
            things.append(prop("Bk%d" % k, (-50 + 20 * i, 6 + 8 * ((i + j) % 2), -40 + 22 * j), BOOK,
                               mass=0.05, rotation=[0, 13 * k % 90, 0]))
            k += 1
    for i in range(5):
        for j in range(5):
            things.append(prop("Bl%d" % k, (-36 + 18 * i, 150 + 10 * ((i * j) % 3), 140 + 18 * j), BALL,
                               rolls=True, mass=0.05, scale=[0.5, 0.5, 0.5]))
            k += 1
    lvl = level([], things, start=(0.0, 60.0, -200.0))

    def keys(t):
        return 'W' if t < 300 else ''
    return lvl, 380, keys, None


def wall_case():
    """The player on an east wall (a volume pulling only the player),
    walking into a drum that stands on the floor against it."""
    zone = brush('EastZone', (256, 256, 0), (512, 512, 1024), is_gravity_volume=True,
                 gravity_direction='east', gravity_strength=1.0, gravity_enabled=True,
                 gravity_blend_time=0.0, gravity_reorient=True,
                 gravity_affects_physics=False, gravity_affects_monsters=False)
    walls = [brush('WallE', (528, 256, 0), (32, 512, 1056)),
             brush('Ceiling', (0, 528, 0), (1056, 32, 1056))]
    lvl = level(walls + [zone], [
        prop("WallDrum", (470, 30, 0), DRUM, mass=0.5),
        prop("WallHeavy", (470, 30, 200), DRUM, mass=20.0),
    ], start=(400.0, 60.0, -200.0))

    def keys(t):
        return '' if t < 60 else ('W' if t < 300 else '')

    def ops(t):
        if t == 59:
            return [{"op": "place", "at": [480.0, 30.0, -150.0]}]
        return []
    return lvl, 360, keys, ops


CASES = {
    'soma_player_walk': walk_case,
    'soma_player_run': run_case,
    'soma_player_heavy': heavy_case,
    'soma_player_drop': drop_case,
    'soma_player_stand': stand_case,
    'soma_player_held': held_case,
    'soma_player_crowd': crowd_case,
    'soma_player_wall': wall_case,
}


# -- what is recorded ----------------------------------------------------------------

def _vec(v):
    return [float(v[0]), float(v[1]), float(v[2])]


DYN = (('x', '_rows.position'), ('q', '_rows.orientation'), ('v', '_rows.velocity'),
       ('w', '_rows.spin'), ('still', '_rows.still'), ('awake', '_rows.awake'),
       ('kinematic', '_kinematic'), ('held', '_held'), ('tier', '_tier'),
       ('inactive', '_inactive'), ('support', '_support'), ('quiet', '_quiet'),
       ('blame', '_blame'), ('synced_pos', '_synced_pos'), ('synced_turn', '_synced_turn'),
       ('origin', '_origin'))
STATIC = (('kind', '_rows.kind'), ('half', '_rows.half'), ('inv_mass', '_rows.inv_mass'),
          ('inv_moments', '_rows.inv_moments'), ('restitution', '_rows.restitution'),
          ('mass', '_mass'), ('offset', '_offset'), ('topples', '_topples'),
          ('solid', '_solid'), ('physics_enabled', '_physics_enabled'),
          ('drop_spin', '_drop_spin'))


def _columns(soma, names):
    return {key: soma._column(name).tolist() for key, name in names}


def _proxies(soma):
    out = []
    entries = soma.runtime_entries
    for e in soma._entities:
        body = soma.bodies.get(id(e))
        proxy = body.proxy if body is not None else None
        if proxy is None:
            out.append(None)
            continue
        ball = proxy.get('_ball_planes')
        entry = entries.get(id(proxy))
        out.append([list(proxy['size']), None if ball is None else float(ball[1]),
                    None if entry is None else list(entry[1])])
    return out


def _intact(soma):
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


def _player(soma, player):
    g = getattr(player, 'ground_object', None)
    ground = soma._proxy_row.get(id(g)) if isinstance(g, dict) else None
    frame = getattr(player, 'gravity_frame', None)
    pv = getattr(player, 'push_velocity', None)
    return {'pos': _vec(player.pos), 'v': _vec(player.velocity),
            'pv': _vec(player.velocity if pv is None else pv),
            'half': _vec(player._half), 'on_ground': bool(player.on_ground),
            'ground': ground, 'up': None if frame is None else [float(c) for c in frame.up]}


def _state(soma, player):
    s = _columns(soma, DYN)
    s['proxy'] = _proxies(soma)
    s['crush_check'] = bool(getattr(soma, '_crush_check', False))
    s['crushed'] = bool(soma.player_crushed)
    s['paxes'] = [int(soma._paxes[0]), float(soma._paxes[1]), int(soma._paxes[2]), int(soma._paxes[3])]
    s['player'] = _player(soma, player)
    return s


def _fresh_boxes_ok(soma):
    """Whether Soma's cached world boxes are what they would be now (the
    Rust port computes them afresh)."""
    if soma._boxes is None:
        return True
    lo, hi = soma._boxes
    saved = soma._boxes
    soma._boxes = None
    try:
        flo, fhi = soma._world_boxes()
        import numpy as np
        return bool(np.array_equal(lo, flo) and np.array_equal(hi, fhi))
    finally:
        soma._boxes = saved


def _patch(base, new):
    """*new* as a patch on *base* (both ``_state`` dicts): a column (a list
    with a row a body) as ``{"rows": [...], "vals": [...]}`` of the rows that
    differ, anything else whole where it differs. Compared as JSON, so NaN
    (never synced) equals itself."""
    out = {}
    for k, v in new.items():
        b = None if base is None else base.get(k)
        if (k in COLUMN_KEYS and isinstance(v, list) and isinstance(b, list)
                and len(b) == len(v)):
            rows = [i for i in range(len(v)) if json.dumps(v[i]) != json.dumps(b[i])]
            if rows:
                out[k] = {'rows': rows, 'vals': [v[i] for i in rows]}
        elif base is None or json.dumps(b) != json.dumps(v):
            out[k] = v
    return out


COLUMN_KEYS = {key for key, _ in DYN} | {'proxy', 'intact', 'prev_x', 'prev_q'}


class Recorder:
    """Wraps Soma's player functions on the instance (nested calls too)
    and records each call. Records are patches: a call's ``in`` on the
    state after the call recorded before it, its ``out`` on its ``in``."""

    def __init__(self, soma, player_of):
        self.soma = soma
        self.player_of = player_of
        self.calls = []
        self.tick = 0
        self.depth = 0
        self.quiet = 0
        self.writes = None
        self.static = _columns(soma, STATIC)
        self.stale = 0
        self.last = None

    def wrap(self, name):
        soma = self.soma
        orig = getattr(soma, name)

        def call(*args, **kwargs):
            player = args[0] if args else None
            before = _state(soma, player)
            before['intact'] = _intact(soma)
            if name == '_player_after':
                if soma._prev_position is None:
                    before['prev_x'] = before['prev_q'] = None
                else:
                    before['prev_x'] = soma._prev_position.tolist()
                    before['prev_q'] = soma._prev_orientation.tolist()
            if not _fresh_boxes_ok(soma):
                self.stale += 1
            outer_writes = self.writes
            self.writes = []
            self.depth += 1
            try:
                result = orig(*args, **kwargs)
            finally:
                self.depth -= 1
            writes = self.writes
            self.writes = outer_writes
            if outer_writes is not None:
                outer_writes.extend(writes)
            after = _state(soma, player)
            for k in ('intact', 'prev_x', 'prev_q'):
                if k in before:
                    after[k] = before[k]
            static = _columns(soma, STATIC)
            out = _patch(before, after)
            ret = None
            if name == 'player_colliders':
                ret = [soma._indices[id(p['_physics_proxy'])] for p in result]
            if not out and not writes and not ret:
                self.quiet += 1
                if self.quiet % QUIET_EVERY != 1:
                    return result
            rec = {'fn': name, 'tick': self.tick, 'depth': self.depth,
                   'in': _patch(self.last, before), 'out': out, 'writes': writes}
            if ret is not None:
                rec['ret'] = ret
            if json.dumps(static) != json.dumps(self.static):
                rec['static'] = static
            self.last = after
            self.calls.append(rec)
            return result
        setattr(soma, name, call)


def install_coverage(soma, recorder):
    """Count the paths the recorded calls take (printed, and kept in the
    fixture as ``coverage``)."""
    import numpy as np
    seen = recorder.coverage = {}

    def count(key, k=1):
        seen[key] = seen.get(key, 0) + k

    def spy(name, note):
        orig = getattr(soma, name)

        def call(*args, **kwargs):
            result = orig(*args, **kwargs)
            if recorder.depth:
                note(args, result)
            return result
        setattr(soma, name, call)

    rows = soma._rows
    spy('_overlap_player', lambda a, r: (
        count('overlap numpy' if len(a[0]) >= 20 else 'overlap loop'),
        count('overlap balls', int((rows.kind[a[0]] == 2).sum())),
        count('overlap balls >= 2' if (rows.kind[a[0]] == 2).sum() >= 2 else 'overlap balls < 2')))
    spy('_pinned', lambda a, r: count('pinned', len(a[0])))
    spy('_topple_index', lambda a, r: count('toppled' if r else 'topple refused'))
    spy('_pass_along', lambda a, r: count('passed along', len(r) - len(a[0])))
    spy('_into_world', lambda a, r: (count('into_world'), count('walled', int(np.sum(r)))))
    spy('_player_in_wall', lambda a, r: count('in wall' if r else 'not in wall'))
    spy('_apply', lambda a, r: count('pushed', len(a[0])))


def install_write_spy(module, recorder):
    real_pos, real_turn = module.set_positions, module.set_turns

    def set_positions(objs, values):
        if recorder.writes is not None:
            index = recorder.soma._indices
            for e, v in zip(objs, values):
                recorder.writes.append(['pos', index[id(e)], [float(c) for c in v]])
        return real_pos(objs, values)

    def set_turns(objs, values):
        if recorder.writes is not None:
            index = recorder.soma._indices
            for e, v in zip(objs, values):
                recorder.writes.append(['turn', index[id(e)], [float(c) for c in v]])
        return real_turn(objs, values)
    module.set_positions, module.set_turns = set_positions, set_turns
    return lambda: (setattr(module, 'set_positions', real_pos),
                    setattr(module, 'set_turns', real_turn))


# -- direct calls ----------------------------------------------------------------------

def direct_calls(soma, player):
    """_overlap_player on hand-picked boxes (both paths, both of
    overlap_box's), _player_in_wall and _transform."""
    import numpy as np
    from engine.physics import soma as soma_mod
    out = {'overlap': [], 'in_wall': [], 'transform': []}
    rows = soma._rows
    out['rows'] = {'x': rows.position.tolist(), 'q': rows.orientation.tolist()}
    n = len(rows.position)
    every = np.arange(n, dtype=np.int64)
    centres = [rows.position[i] + np.array([7.0, 3.0, -5.0]) for i in range(0, n, max(1, n // 9))]
    centres.append(np.array([0.0, 30.0, 0.0]))
    pads = [0.0, np.array([4.0, -1.0, 4.0]), np.array([-1.0, 4.0, 4.0])]
    for paxes in ((1, 1.0, 0, 2), (0, -1.0, 1, 2), (2, 1.0, 0, 1)):
        soma._paxes = paxes
        for c in centres:
            for pad in pads:
                for found in (every, every[: min(n, 19)], every[: min(n, 11)], every[:3]):
                    if not len(found):
                        continue
                    extent = np.array([25.0, 50.0, 25.0])
                    if paxes[0] != 1:
                        extent[1], extent[paxes[0]] = extent[paxes[0]], extent[1]
                    normal, depth = soma._overlap_player(found, c, extent, pad)
                    out['overlap'].append({
                        'paxes': [paxes[0], paxes[1], paxes[2], paxes[3]],
                        'found': found.tolist(), 'centre': c.tolist(), 'extent': extent.tolist(),
                        'pad': np.broadcast_to(np.asarray(pad, dtype=np.float64), (3,)).tolist(),
                        'normal': normal.tolist(), 'depth': depth.tolist()})
    soma._paxes = (1, 1.0, 0, 2)
    for k in range(40):
        c = np.array([-500.0 + 37.0 * k, 10.0 + 13.0 * (k % 7), -300.0 + 23.0 * k])
        e = np.array([25.0, 50.0, 25.0])
        out['in_wall'].append({'centre': c.tolist(), 'extent': e.tolist(),
                               'ui': 1, 'wall': bool(soma._player_in_wall(c, e))})
    for k in range(n):
        q = rows.orientation[k]
        out['transform'].append({'centre': rows.position[k].tolist(), 'q': q.tolist(),
                                 't': list(soma._transform(rows.position[k], q))})
    for q in ([1.0, 0.0, 0.0, 0.0], [0.9999999999999, 1e-7, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0],
              [0.5, 0.5, 0.5, 0.5], [1.5, 0.0, 0.0, 0.0]):
        out['transform'].append({'centre': [1.0, 2.0, 3.0], 'q': q,
                                 't': list(soma._transform([1.0, 2.0, 3.0], q))})
    out['ball_faces'] = soma_mod._BALL_FACES.tolist()
    out['ball_keys'] = [[r, soma_mod.ball_planes(r)[1]] for r in
                        (7.0, 12.345678, 0.00004999, 0.00005, 1e6 / 3.0, 2.0 / 3.0, 16.000049999,
                         0.03125, 2.71875)]
    return out


# -- the run -------------------------------------------------------------------------

def apply_ops(session, soma, things, ops):
    import glm
    player = session.logic.player_runtime.player
    for op in ops or ():
        kind = op['op']
        if kind == 'place':
            player.pos = glm.vec3(*op['at'])
            player.velocity = glm.vec3(0.0)
            continue
        e = things[op['thing']]
        if kind == 'hold':
            soma.hold(e, op['at'], op['turn'])
        elif kind == 'let_go':
            soma.let_go(e, op['v'])
        elif kind == 'impulse':
            soma.impulse(e, op['j'], op['point'])
            if op.get('spin') is not None:
                soma._pack()
                soma._rows.spin[soma._indices[id(e)]] = op['spin']
        elif kind == 'wake':
            soma.wake(e)
        elif kind == 'kinematic':
            soma.set_kinematic(e, op['on'])


def run_case(app, name, build):
    import random
    import time
    import numpy as np
    from PyQt5.QtCore import Qt
    from tests.helpers.session import FioTestSession
    from engine.physics import soma as soma_mod
    lvl, ticks, keys, ops = build()
    path = os.path.join(MAPS_OUT, name + '.json')
    with open(path, 'w') as f:
        json.dump(lvl, f, indent=1)
    table = {'W': Qt.Key_W, 'S': Qt.Key_S, 'A': Qt.Key_A, 'D': Qt.Key_D,
             ' ': Qt.Key_Space, 'R': Qt.Key_Shift}
    session = FioTestSession(app, path, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [real_clocks[0]() + 1000.0]
    restore = None
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        random.seed(1234)
        np.random.seed(1234)
        session.publish()
        session.start_play()
        logic = session.logic
        soma = logic.session_runtime.physics_world
        soma._pack()
        things = session.state.things
        rec = Recorder(soma, lambda: logic.player_runtime.player)
        for fn in ('player_colliders', '_player_push', '_player_clear', '_player_after'):
            rec.wrap(fn)
        install_coverage(soma, rec)
        restore = install_write_spy(soma_mod, rec)
        for tick in range(ticks):
            rec.tick = tick
            clock[0] += 1.0 / 60.0
            apply_ops(session, soma, things, ops(tick) if ops else None)
            session.step(1, keys={table[c] for c in keys(tick)})
        restore()
        restore = None
        player = logic.player_runtime.player
        doc = {'level': path.replace(os.sep, '/'), 'gravity': float(soma.gravity),
               'static': rec.static, 'calls': rec.calls, 'coverage': rec.coverage,
               'direct': direct_calls(soma, player)}
        counts = {}
        for c in rec.calls:
            counts[c['fn']] = counts.get(c['fn'], 0) + 1
        print(name, 'bodies', len(soma._entities), 'mass', soma._mass.tolist()[:8])
        print(name, 'calls', counts, 'quiet', rec.quiet,
              'stale boxes', rec.stale, 'crushed', any(c['out'].get('crushed') for c in rec.calls))
        print('  axes', sorted({tuple(c['in']['paxes']) for c in rec.calls if 'paxes' in c['in']}))
        print('  coverage', rec.coverage)
    finally:
        if restore:
            restore()
        time.perf_counter, time.monotonic = real_clocks
        try:
            session.close()
        except AssertionError:
            pass
    out = os.path.join(FIX_OUT, name + '.json')
    with open(out, 'w', encoding='utf-8', newline='\n') as f:
        json.dump(doc, f, separators=(',', ':'))
        f.write('\n')
    print('  %s (%d bytes)' % (out, os.path.getsize(out)))
    sys.stdout.flush()


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    if os.environ.get('PYTHONHASHSEED') != '0':
        print("warning: PYTHONHASHSEED is not 0", file=sys.stderr)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    for name in sys.argv[1:] or list(CASES):
        run_case(app, name, CASES[name])


if __name__ == '__main__':
    main()
    sys.stdout.flush()
    os._exit(0)
