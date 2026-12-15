"""Emit Soma API fixtures: Soma's public calls apart from stepping, made on
a Play session's bodies as Play start leaves them, with what each returned
and every body's state after each call that changes anything.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_soma_api_fixtures.py

Writes the scenario map `fio-rs/diff/maps/soma_api.json` (a heavy drum, a
turned book, a hidden drum, a drum with no collision, a ball, a drum lying
on its side, two stacked drums, a turned drum and one by a wall) and, per
map (that and `soma_stack` / `soma_pile`, written by
emit_soma_step_fixtures.py), `fio-rs/diff/fixtures/soma_api/<map>.json`:
the ops (engine/physics/soma.py: the queries, `impulse_radial`, `topple`,
`stand`, `teleport_body`, `sync_entity_position`, `restore_placements`,
the monster calls, `blame_player`, `wake_all`, `reset_controls`,
`add_body` / `add_bodies` / `remove_body`, the flags and their parking,
`_audit_flags`), each with its output and, when it changes anything, the
state after it. A `poke` op writes raw columns (`awake`, `support`, ...)
that only stepping would otherwise set.

Read by `fio-rs/crates/fio-diff/tests/soma_api.rs`.
"""
import os, sys, json, math
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))
sys.path.insert(0, HERE)

import numpy as np

MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_api')
NAN, INF = float('nan'), float('inf')

BOOK = "assets/models/prop_book.obj"
DRUM = "assets/models/Oil_Drum.obj"
BALL = "assets/models/ball.obj"


def prop(name, pos, model, **over):
    p = {
        "type": "prop_physics", "io_enabled": True, "name": name,
        "id": "00000000-0000-5000-8000-%012d" % (sum(ord(c) * 131 ** k for k, c in enumerate(name)) % 10**12),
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


def api_map():
    ps = {"type": "playerstart", "pos": [0.0, 40.0, -900.0],
          "properties": {"type": "playerstart", "name": "PlayerStart", "primary": True,
                         "angle": 0, "id": "00000000-0000-5000-8000-000000000001"}}
    return {"version": 5, "brushes": [
        {"name": "floor", "pos": [0, -8, 0], "size": [2048, 16, 2048]},
        {"name": "wall", "pos": [400, 100, 0], "size": [32, 200, 400]},
    ], "things": [
        ps,                                                                     # 0
        prop("Heavy", (-200, 30, 0), DRUM, mass=400.0),                         # 1
        prop("Book", (0, 20, 150), BOOK, rotation=[20, 35, 10]),                # 2
        prop("Hidden", (150, 30, 0), DRUM, hidden=True),                        # 3
        prop("Ghost", (-100, 30, -150), DRUM, no_collision=True),               # 4
        prop("Ball", (100, 20, -150), BALL, rolls=True, bounciness=0.5),        # 5
        prop("Lying", (0, 60, -300), DRUM, rotation=[90, 0, 0], topples=True),  # 6
        prop("Low", (250, 30, 200), DRUM),                                      # 7
        prop("High", (250, 110, 200), DRUM),                                    # 8
        prop("Turned", (-250, 30, 260), DRUM, rotation=[0, 35, 0], topples=True),  # 9
        prop("Near", (350, 30, 0), DRUM, mass=5.0),                             # 10
    ]}


def fl(v):
    return [float(x) for x in v]


def thing_index(things, e):
    for k, t in enumerate(things):
        if t is e:
            return k
    return -1


def snapshot(session, soma):
    soma._pack()
    things = session.state.things
    r = soma._rows
    bodies = []
    for i, e in enumerate(soma._entities):
        props = e.properties
        bodies.append({
            'thing': thing_index(things, e),
            'x': fl(r.position[i]), 'q': fl(r.orientation[i]), 'v': fl(r.velocity[i]),
            'w': fl(r.spin[i]), 'still': float(r.still[i]), 'awake': bool(r.awake[i]),
            'kind': int(r.kind[i]), 'half': fl(r.half[i]), 'inv_mass': float(r.inv_mass[i]),
            'inv_moments': fl(r.inv_moments[i]), 'restitution': float(r.restitution[i]),
            'falls': bool(r.falls[i]), 'coarse': bool(r.coarse[i]),
            'spin_damping': float(r.spin_damping[i]), 'drop_spin': fl(soma._drop_spin[i]),
            'offset': fl(soma._offset[i]), 'origin': fl(soma._origin[i]),
            'mass': float(soma._mass[i]), 'friction': float(soma._friction[i]),
            'damping': float(soma._damping[i]), 'solid': bool(soma._solid[i]),
            'physics_enabled': bool(soma._physics_enabled[i]), 'topples': bool(soma._topples[i]),
            'kinematic': bool(soma._kinematic[i]), 'inactive': bool(soma._inactive[i]),
            'tier': int(soma._tier[i]), 'grounded': bool(soma._grounded[i]),
            'support': int(soma._support[i]), 'quiet': bool(soma._quiet[i]),
            'pending_settle': bool(soma._pending_settle[i]), 'was_tipped': bool(soma._was_tipped[i]),
            'held': bool(soma._held[i]), 'blame': bool(soma._blame[i]),
            'pos': fl(e.pos), 'rotation': fl(props.get('rotation') or [0.0, 0.0, 0.0]),
        })
    boxes = soma._boxes
    return {
        'bodies': bodies,
        'stowed': [thing_index(things, e) for e in soma._stowed.values()],
        'gravity': float(soma.gravity), 'time_scale': float(soma.time_scale),
        'friction_scale': float(soma.friction_scale), 'damping_scale': float(soma.damping_scale),
        'sleep_enabled': bool(soma.sleep_enabled), 'settle_due': bool(soma._settle_due),
        'boxes': None if boxes is None else [boxes[0].tolist(), boxes[1].tolist()],
        'audited': sorted(thing_index(things, e) for e in soma._entities
                          if id(e) in soma._audit_reported),
    }


# Ops that only ask: no state recorded after them.
QUERIES = {'has_bodies', 'moving_rows', 'solid_rows', 'row_boxes', 'row_state', 'row_centre',
           'row_entity', 'bodies_in_box', 'bodies_near', 'overlap', 'raycast', 'meet_box',
           'box_in_world', 'heavy_in_box', 'portal_candidates', 'accessors'}


def run(session, soma, op):
    """Make one op's call; its output, JSON-ready."""
    things = session.state.things
    ti = lambda e: thing_index(things, e)
    th = lambda k: things[k]
    name = op['op']
    if name == 'has_bodies':
        return soma.has_bodies()
    if name == 'moving_rows':
        return soma.moving_rows().tolist()
    if name == 'solid_rows':
        return soma.solid_rows().tolist()
    if name == 'row_boxes':
        lo, hi = soma.row_boxes(np.array(op['rows'], dtype=np.int64))
        return [lo.tolist(), hi.tolist()]
    if name == 'row_state':
        v, m, heavy, blame = soma.row_state(np.array(op['rows'], dtype=np.int64))
        return [v.tolist(), m.tolist(), heavy.tolist(), blame.tolist()]
    if name == 'row_centre':
        return list(soma.row_centre(op['row']))
    if name == 'row_entity':
        return ti(soma.row_entity(op['row']))
    if name == 'bodies_in_box':
        return [ti(e) for e in soma.bodies_in_box(op['lo'], op['hi'])]
    if name == 'bodies_near':
        return [ti(e) for e in soma.bodies_near(op['p'], op['r'])]
    if name == 'overlap':
        d = soma.overlap(th(op['a']), th(op['b']))
        return d
    if name == 'raycast':
        hit = soma.raycast(op['o'], op['d'], op['reach'])
        return None if hit is None else [ti(hit[0]), float(hit[1])]
    if name == 'meet_box':
        normal, depth = soma.meet_box(np.array(op['rows'], dtype=np.int64), op['centre'], op['extent'])
        return [normal.tolist(), depth.tolist()]
    if name == 'box_in_world':
        if 'passes' in op:
            return soma.box_in_world(op['lo'], op['hi'], passes=op['passes'])
        return soma.box_in_world(op['lo'], op['hi'])
    if name == 'heavy_in_box':
        return soma.heavy_in_box(op['lo'], op['hi'], exclude=op['exclude'])
    if name == 'portal_candidates':
        ents, centres, reach = soma.portal_candidates(op['lo'], op['hi'])
        if centres is None:
            return None
        return [[ti(e) for e in ents], centres.tolist(), reach.tolist()]
    if name == 'accessors':
        b = soma.get_body(th(op['thing']))
        if b is None:
            return None
        on = b.resting_on
        return {'grounded': b.grounded, 'resting_on': None if on is None else ti(on),
                'toppled': b.toppled, 'half': fl(b.half_extents), 'size': fl(b.size),
                'offset': fl(b.offset), 'centre': fl(b.centre), 'shape': b.shape}
    # -- changes --
    if name == 'poke':
        soma._pack()
        i = op['row']
        for key, value in op['set'].items():
            if key in ('awake', 'still', 'velocity', 'spin'):
                getattr(soma._rows, key)[i] = value
            else:
                getattr(soma, '_' + key)[i] = value
        return None
    if name == 'impulse_radial':
        return [ti(e) for e in soma.impulse_radial(op['c'], op['r'], op['s'])]
    if name == 'topple':
        return soma.topple(th(op['thing']), op['dir'])
    if name == 'stand':
        return soma.stand(th(op['thing']))
    if name == 'wake_all':
        soma.wake_all()
        return None
    if name == 'set_controls':
        soma.gravity = op['gravity']
        soma.time_scale = op['time_scale']
        soma.friction_scale = op['friction_scale']
        soma.damping_scale = op['damping_scale']
        soma.sleep_enabled = op['sleep_enabled']
        return None
    if name == 'reset_controls':
        soma.reset_controls()
        return None
    if name == 'sync_entity_position':
        e = th(op['thing'])
        e.pos = list(op['pos'])
        e.properties['rotation'] = list(op['rotation'])
        soma.sync_entity_position(e, wake=op['wake'])
        return None
    if name == 'restore_placements':
        for k, pos, rot in zip(op['things'], op['pos'], op['rotation']):
            things[k].pos = list(pos)
            things[k].properties['rotation'] = list(rot)
        soma.restore_placements([th(k) for k in op['things']])
        return None
    if name == 'teleport_body':
        return soma.teleport_body(th(op['thing']), op['c'], op['q'], op['v'], op['w'])
    if name == 'meet_monster':
        soma.meet_monster(op['row'], op['normal'], op['keep'], op['depth'])
        return None
    if name == 'pushed_by_monster':
        soma.pushed_by_monster(op['row'], op['dir'], op['target'], op['depth'])
        return None
    if name == 'blame_player':
        soma.blame_player(th(op['thing']))
        return None
    if name == 'remove_body':
        return soma.remove_body(th(op['thing']))
    if name == 'add_things':
        from editor.things import Thing
        new = [Thing.from_dict(json.loads(json.dumps(rec))) for rec in op['records']]
        # As the loader made them (its defaults filled in): what Rust adds.
        op['loaded'] = [t.to_dict() for t in new]
        session.logic.session_runtime.add_session_things(new)
        session.logic.collision_runtime.sync_things(present=new)
        return [ti(e) for e in new]
    if name == 'flags':
        from engine.change_journal import touch, STATE, VISIBILITY
        e = th(op['thing'])
        for key, value in op['set'].items():
            if value is None:
                e.properties.pop(key, None)
            else:
                e.properties[key] = value
        if op.get('journal', True):
            touch(e, STATE | VISIBILITY)
            soma._refresh_flags()
        return None
    if name == 'audit_flags':
        soma._pack()
        soma._audit_flags(np.arange(len(soma._entities)))
        return None
    raise ValueError(name)


def api_ops():
    big = {'lo': [-2000.0, -100.0, -2000.0], 'hi': [2000.0, 500.0, 2000.0]}
    rows = list(range(10))
    ops = [
        {'op': 'has_bodies'}, {'op': 'moving_rows'}, {'op': 'solid_rows'},
        {'op': 'row_boxes', 'rows': rows},
        {'op': 'bodies_in_box', **big},
        {'op': 'bodies_in_box', 'lo': [200.0, 0.0, 150.0], 'hi': [300.0, 60.0, 250.0]},
        {'op': 'bodies_in_box', 'lo': [300.0, 60.0, 250.0], 'hi': [200.0, 0.0, 150.0]},
        {'op': 'bodies_in_box', 'lo': [NAN, 0.0, 0.0], 'hi': [500.0, 500.0, 500.0]},
        {'op': 'bodies_in_box', 'lo': [250.0, 30.0, 200.0], 'hi': [250.0, 30.0, 200.0]},
        {'op': 'bodies_in_box', 'lo': [-INF, -INF, -INF], 'hi': [INF, INF, INF]},
        {'op': 'bodies_near', 'p': [0.0, 30.0, 0.0], 'r': 260.0},
        {'op': 'bodies_near', 'p': [250.0, 30.0, 200.0], 'r': 0.0},
        {'op': 'bodies_near', 'p': [250.0, 30.0, 200.0], 'r': 85.0},
        {'op': 'bodies_near', 'p': [0.0, 30.0, 0.0], 'r': -1.0},
        {'op': 'bodies_near', 'p': [0.0, 30.0, 0.0], 'r': NAN},
        {'op': 'bodies_near', 'p': [INF, 30.0, 0.0], 'r': 10.0},
        {'op': 'bodies_near', 'p': [0.0, 30.0, 0.0], 'r': 1e9},
        {'op': 'bodies_near', 'p': [0.0, 30.0, 0.0], 'r': INF},
        {'op': 'overlap', 'a': 7, 'b': 8}, {'op': 'overlap', 'a': 1, 'b': 1},
        {'op': 'overlap', 'a': 1, 'b': 9}, {'op': 'overlap', 'a': 3, 'b': 10},
        {'op': 'overlap', 'a': 2, 'b': 5}, {'op': 'overlap', 'a': 0, 'b': 5},
        {'op': 'overlap', 'a': 6, 'b': 4},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [1.0, 0.0, 0.0], 'reach': 2000.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [1.0, 0.0, 0.0], 'reach': 300.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [0.0, 0.0, 0.0], 'reach': 2000.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [1e308, 1e308, 0.0], 'reach': 2000.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [3.0, 0.0, 0.0], 'reach': -1.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [3.0, 0.0, 0.0], 'reach': 0.0},
        {'op': 'raycast', 'o': [-600.0, 30.0, 0.0], 'd': [3.0, 0.1, 0.0], 'reach': INF},
        {'op': 'raycast', 'o': [NAN, 30.0, 0.0], 'd': [1.0, 0.0, 0.0], 'reach': 100.0},
        {'op': 'raycast', 'o': [0.0, 500.0, 150.0], 'd': [0.0, -1.0, 0.0], 'reach': 1000.0},
        {'op': 'raycast', 'o': [250.0, 500.0, 200.0], 'd': [0.01, -1.0, 0.02], 'reach': 1000.0},
        {'op': 'raycast', 'o': [250.0, 30.0, 200.0], 'd': [0.3, 0.2, -0.4], 'reach': 1000.0},
        {'op': 'raycast', 'o': [-250.0, 30.0, -400.0], 'd': [0.0, 0.0, 1.0], 'reach': 1000.0},
        {'op': 'raycast', 'o': [-400.0, 80.0, 260.0], 'd': [1.0, -0.2, 0.0], 'reach': 1000.0},
        {'op': 'raycast', 'o': [0.0, 30.0, -500.0], 'd': [0.0, 0.0, 1.0], 'reach': 1000.0},
        {'op': 'raycast', 'o': [-200.0, 300.0, 0.0], 'd': [0.0, -1.0, 0.0], 'reach': 1000.0},
        {'op': 'row_state', 'rows': rows},
    ]
    ops += [{'op': 'row_centre', 'row': i} for i in rows]
    ops += [{'op': 'row_entity', 'row': i} for i in rows]
    ops += [
        {'op': 'meet_box', 'rows': rows, 'centre': [250.0, 60.0, 200.0], 'extent': [16.0, 36.0, 16.0]},
        {'op': 'meet_box', 'rows': [8, 9], 'centre': [-240.0, 40.0, 250.0], 'extent': [20.0, 40.0, 10.0]},
        {'op': 'box_in_world', 'lo': [380.0, 0.0, -10.0], 'hi': [390.0, 50.0, 10.0]},
        {'op': 'box_in_world', 'lo': [300.0, 1.0, -10.0], 'hi': [383.0, 50.0, 10.0]},
        {'op': 'box_in_world', 'lo': [300.0, 1.0, -10.0], 'hi': [384.0, 50.0, 10.0]},
        {'op': 'box_in_world', 'lo': [300.0, -1.0, -10.0], 'hi': [310.0, 50.0, 10.0]},
        {'op': 'box_in_world', 'lo': [390.0, 50.0, 10.0], 'hi': [380.0, 0.0, -10.0]},
        {'op': 'box_in_world', 'lo': [380.0, 0.0, -10.0], 'hi': [390.0, 50.0, 10.0], 'passes': 1},
        {'op': 'heavy_in_box', 'lo': [-260.0, 0.0, -60.0], 'hi': [-140.0, 60.0, 60.0], 'exclude': -1},
        {'op': 'heavy_in_box', 'lo': [-260.0, 0.0, -60.0], 'hi': [-140.0, 60.0, 60.0], 'exclude': 0},
        {'op': 'heavy_in_box', 'lo': [200.0, 0.0, 150.0], 'hi': [300.0, 60.0, 250.0], 'exclude': -1},
        {'op': 'portal_candidates', 'lo': [200.0, 0.0, 150.0], 'hi': [300.0, 200.0, 250.0]},
        {'op': 'portal_candidates', 'lo': [1000.0, 0.0, 150.0], 'hi': [1100.0, 200.0, 250.0]},
        {'op': 'portal_candidates', **big},
    ]
    ops += [{'op': 'accessors', 'thing': k} for k in range(11)]
    # Changes.
    ops += [
        {'op': 'poke', 'row': 7, 'set': {'support': 6, 'grounded': True, 'awake': False, 'still': 2.0}},
        {'op': 'poke', 'row': 6, 'set': {'grounded': True, 'awake': False, 'still': 2.0, 'quiet': True}},
        {'op': 'poke', 'row': 9, 'set': {'awake': False, 'still': 1.0}},
        {'op': 'poke', 'row': 0, 'set': {'awake': False, 'still': 1.0}},
        {'op': 'accessors', 'thing': 8},
        {'op': 'moving_rows'},
        {'op': 'impulse_radial', 'c': [250.0, 40.0, 150.0], 'r': 300.0, 's': 50000.0},
        {'op': 'impulse_radial', 'c': [0.0, 0.0, 0.0], 'r': 0.0, 's': 50000.0},
        {'op': 'impulse_radial', 'c': [NAN, 0.0, 0.0], 'r': 100.0, 's': 50000.0},
        {'op': 'impulse_radial', 'c': [-250.0, 10.0, 230.0], 'r': 200.0, 's': 400000.0},
        {'op': 'impulse_radial', 'c': [-200.0, 30.0, 0.0], 'r': 100.0, 's': 1000.0},
        {'op': 'row_boxes', 'rows': rows},
        {'op': 'topple', 'thing': 9, 'dir': [0.0, 0.0, 1.0]},
        {'op': 'topple', 'thing': 6, 'dir': [1.0, 0.0, 0.0]},
        {'op': 'topple', 'thing': 5, 'dir': [1.0, 0.0, 0.0]},
        {'op': 'topple', 'thing': 1, 'dir': [0.0, 0.0, 0.0]},
        {'op': 'topple', 'thing': 1, 'dir': [0.0, 5.0, 0.0]},
        {'op': 'topple', 'thing': 1, 'dir': [1e200, 3.0, 1e200]},
        {'op': 'topple', 'thing': 10, 'dir': [0.3, 0.7, -0.4]},
        {'op': 'topple', 'thing': 0, 'dir': [1.0, 0.0, 0.0]},
        {'op': 'stand', 'thing': 6},
        {'op': 'stand', 'thing': 7},
        {'op': 'stand', 'thing': 6},
        {'op': 'row_boxes', 'rows': rows},
        {'op': 'teleport_body', 'thing': 5, 'c': [0.0, 200.0, 0.0], 'q': [1.0, 0.0, 0.0, 0.0],
         'v': [10.0, 0.0, 0.0], 'w': [0.0, 1.0, 0.0]},
        {'op': 'teleport_body', 'thing': 5, 'c': [0.0, 200.0, 0.0], 'q': [0.0, 0.0, 0.0, 0.0], 'v': None, 'w': None},
        {'op': 'teleport_body', 'thing': 5, 'c': [0.0, 200.0, 0.0], 'q': [NAN, 0.0, 0.0, 1.0], 'v': None, 'w': None},
        {'op': 'teleport_body', 'thing': 5, 'c': [INF, 200.0, 0.0], 'q': [1.0, 0.0, 0.0, 0.0], 'v': None, 'w': None},
        {'op': 'teleport_body', 'thing': 2, 'c': [-30.0, 120.0, 40.0], 'q': [2.0, 0.3, 1.0, -0.2],
         'v': [1e5, -2e4, 3.0], 'w': [NAN, 0.0, 0.0]},
        {'op': 'teleport_body', 'thing': 8, 'c': [250.0, 140.0, 200.0], 'q': [0.9, 0.0, 0.1, 0.0],
         'v': [INF, 0.0, 0.0], 'w': [100.0, -50.0, 3.0]},
        {'op': 'teleport_body', 'thing': 0, 'c': [0.0, 0.0, 0.0], 'q': [1.0, 0.0, 0.0, 0.0], 'v': None, 'w': None},
        {'op': 'sync_entity_position', 'thing': 1, 'pos': [-210.0, 5.0, 10.0], 'rotation': [0.0, 20.0, 0.0], 'wake': False},
        {'op': 'sync_entity_position', 'thing': 10, 'pos': [340.0, 3.0, 5.0], 'rotation': [5.0, 0.0, 0.0], 'wake': True},
        {'op': 'poke', 'row': 9, 'set': {'support': 1, 'awake': False}},
        {'op': 'restore_placements', 'things': [1, 2, 0], 'pos': [[-200.0, 0.0, 0.0], [0.0, 0.5, 150.0], [0.0, 0.0, 0.0]],
         'rotation': [[0.0, 0.0, 0.0], [20.0, 35.0, 10.0], [0.0, 0.0, 0.0]]},
        {'op': 'meet_monster', 'row': 6, 'normal': [1.0, 0.0, 0.0], 'keep': 0.0, 'depth': 5.0},
        {'op': 'meet_monster', 'row': 1, 'normal': [0.0, 0.0, -1.0], 'keep': 20.0, 'depth': 0.0},
        {'op': 'meet_monster', 'row': 9, 'normal': [-1.0, 0.0, 0.0], 'keep': -5.0, 'depth': 40.0},
        {'op': 'pushed_by_monster', 'row': 4, 'dir': [0.0, 0.0, 1.0], 'target': 200.0, 'depth': 3.0},
        {'op': 'pushed_by_monster', 'row': 9, 'dir': [1.0, 0.0, 0.0], 'target': 150.0, 'depth': 30.0},
        {'op': 'pushed_by_monster', 'row': 9, 'dir': [0.6, 0.0, 0.8], 'target': -10.0, 'depth': 0.0},
        {'op': 'blame_player', 'thing': 5},
        {'op': 'blame_player', 'thing': 0},
        {'op': 'row_state', 'rows': rows},
        {'op': 'set_controls', 'gravity': -400.0, 'time_scale': 2.0, 'friction_scale': 0.5,
         'damping_scale': 2.0, 'sleep_enabled': False},
        {'op': 'poke', 'row': 3, 'set': {'awake': False, 'still': 3.0}},
        {'op': 'wake_all'},
        {'op': 'poke', 'row': 3, 'set': {'awake': False, 'still': 3.0}},
        {'op': 'reset_controls'},
        # Flags: hidden lets what stood on it fall; shown is settled next step.
        {'op': 'poke', 'row': 7, 'set': {'support': 6, 'awake': False}},
        {'op': 'flags', 'thing': 7, 'set': {'hidden': True}},
        {'op': 'flags', 'thing': 3, 'set': {'hidden': False}},
        {'op': 'moving_rows'}, {'op': 'solid_rows'},
        {'op': 'bodies_in_box', **big},
        # Parked (hidden and DORMANT): out of the rows; back, last.
        {'op': 'poke', 'row': 9, 'set': {'support': 3}},
        {'op': 'flags', 'thing': 4, 'set': {'hidden': True, '_sim_tier': 3}},
        {'op': 'flags', 'thing': 6, 'set': {'disabled': True, '_sim_tier': 3}},
        {'op': 'has_bodies'},
        {'op': 'flags', 'thing': 4, 'set': {'_sim_tier': 1}},
        {'op': 'flags', 'thing': 4, 'set': {'hidden': False}},
        {'op': 'flags', 'thing': 10, 'set': {'_sim_tier': 2}},
        {'op': 'moving_rows'},
        {'op': 'portal_candidates', **big},
        # Behind the journal's back: reported once.
        {'op': 'flags', 'thing': 5, 'set': {'disabled': True}, 'journal': False},
        {'op': 'audit_flags'},
        {'op': 'flags', 'thing': 5, 'set': {'_sim_tier': 2}, 'journal': False},
        {'op': 'audit_flags'},
        {'op': 'flags', 'thing': 2, 'set': {'_sim_tier': 1}, 'journal': False},
        {'op': 'audit_flags'},
        # Removed: what stood on it falls; the rows behind move down.
        {'op': 'poke', 'row': 5, 'set': {'support': 2, 'awake': False}},
        {'op': 'poke', 'row': 2, 'set': {'support': 4}},
        {'op': 'remove_body', 'thing': 3},
        {'op': 'remove_body', 'thing': 3},
        {'op': 'remove_body', 'thing': 6},
        {'op': 'remove_body', 'thing': 0},
        {'op': 'add_things', 'records': [prop("Spawned", (60, 2, 60), DRUM)]},
        {'op': 'add_things', 'records': [prop("Debris1", (-60, 5, -60), BOOK, rotation=[0, 40, 0]),
                                         prop("Debris2", (-90, 300, -60), DRUM),
                                         prop("Debris3", (-120, 3, -20), BALL, rolls=True)]},
        {'op': 'bodies_in_box', **big},
        {'op': 'flags', 'thing': 11, 'set': {'disabled': True, '_sim_tier': 3}},
        {'op': 'remove_body', 'thing': 11},
        {'op': 'remove_body', 'thing': 8},
        {'op': 'row_boxes', 'rows': [0, 1, 2]},
        {'op': 'raycast', 'o': [-600.0, 10.0, -60.0], 'd': [1.0, 0.0, 0.0], 'reach': 2000.0},
        # Spawned in a far tier (read as it is registered); hidden and
        # DORMANT, parked by the next refresh.
        {'op': 'add_things', 'records': [prop("Far", (500, 30, -500), DRUM, _sim_tier=2)]},
        {'op': 'moving_rows'},
        {'op': 'flags', 'thing': 15, 'set': {'hidden': True, '_sim_tier': 3}},
        {'op': 'flags', 'thing': 15, 'set': {'hidden': None, '_sim_tier': None}},
        {'op': 'moving_rows'},
    ]
    return ops


def clear_ops(n_things):
    """Every body removed (the last one clears Soma), then one added."""
    ops = [{'op': 'poke', 'row': 1, 'set': {'support': 0, 'awake': False}},
           {'op': 'poke', 'row': 2, 'set': {'support': 1, 'awake': False}},
           {'op': 'flags', 'thing': 2, 'set': {'hidden': True, '_sim_tier': 3}}]
    ops += [{'op': 'remove_body', 'thing': k} for k in range(1, n_things)]
    ops += [{'op': 'has_bodies'}, {'op': 'moving_rows'},
            {'op': 'add_things', 'records': [prop("Again", (0, 30, 0), DRUM)]}]
    return ops


def pile_ops():
    ops = [{'op': 'row_boxes', 'rows': list(range(12))},
           {'op': 'impulse_radial', 'c': [0.0, 20.0, 0.0], 'r': 250.0, 's': 300000.0},
           {'op': 'impulse_radial', 'c': [-90.0, 60.0, -30.0], 'r': 120.0, 's': 2000.0},
           {'op': 'raycast', 'o': [-300.0, 60.0, 0.0], 'd': [1.0, 0.05, 0.02], 'reach': 1000.0},
           {'op': 'bodies_near', 'p': [0.0, 100.0, 0.0], 'r': 120.0},
           {'op': 'meet_box', 'rows': list(range(12)), 'centre': [0.0, 60.0, 0.0], 'extent': [40.0, 40.0, 40.0]}]
    ops += [{'op': 'overlap', 'a': a, 'b': b} for a in range(1, 13, 3) for b in range(2, 13, 4)]
    ops += [{'op': 'remove_body', 'thing': 5}, {'op': 'remove_body', 'thing': 1},
            {'op': 'flags', 'thing': 7, 'set': {'hidden': True, '_sim_tier': 3}},
            {'op': 'flags', 'thing': 9, 'set': {'hidden': True, '_sim_tier': 3}},
            {'op': 'flags', 'thing': 7, 'set': {'hidden': False}},
            {'op': 'row_boxes', 'rows': list(range(9))}]
    return ops


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    path = os.path.join(MAPS_OUT, 'soma_api.json')
    with open(path, 'w') as f:
        json.dump(api_map(), f, indent=1)
    cases = [
        (path, api_ops()),
        (os.path.join(MAPS_OUT, 'soma_stack.json'), clear_ops(4)),
        (os.path.join(MAPS_OUT, 'soma_pile.json'), pile_ops()),
    ]
    only = sys.argv[1:]
    for path, ops in cases:
        name = os.path.splitext(os.path.basename(path))[0]
        if only and name not in only:
            continue
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        start = snapshot(session, soma)
        done = []
        for op in ops:
            out = run(session, soma, op)
            rec = dict(op)
            rec['out'] = out
            if op['op'] not in QUERIES:
                rec['state'] = snapshot(session, soma)
            done.append(rec)
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump({'level': path, 'start': start, 'ops': done}, f)
        print(name, len(done), 'ops', len(start['bodies']), 'bodies at start,',
              len(done[-1].get('state', start)['bodies']), 'at the end')
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
