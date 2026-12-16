"""Emit monster-meets-body fixtures: whole Play sessions in which Soma
bodies fall on, roll into and are pushed by monsters
(`engine/monster_physics.py::MonsterPhysics.after_step`, run by the logic
thread right after each Soma step), and a shot's jolt (`LogicCombat._jolt`:
`physics.impulse(prop, direction * SHOT_PUSH * damage)`) sets a body going.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_monster_physics_fixtures.py

Writes the scenario maps to `fio-rs/diff/maps/monster_bodies*.json` and, per
map, a fixture `fio-rs/diff/fixtures/monster_physics/<map>.json`: for each
tick, each monster's position, health and `dead` / `awake` flags, each
body's centre, orientation, velocity, spin and awake flag, and the pass's
counters (`passes`, `pairs_met`); the scripted `ops` (impulses -- a shot's
jolt among them -- and the player's blame) fed to Soma before each tick.

Read by `fio-rs/crates/fio-diff/tests/monster_physics.rs`.
"""
import os, sys, json, math
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

TICKS = 360
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'monster_physics')

DRUM = "assets/models/Oil_Drum.obj"
BOOK = "assets/models/prop_book.obj"
FACES = ('north', 'south', 'east', 'west', 'top', 'down')
#: `LogicCombat.SHOT_PUSH` and the shotgun's damage: a shot's jolt.
SHOT_PUSH = 12.0
SHOTGUN = 75.0


def prop(name, pos, model=DRUM, **over):
    p = {
        "type": "prop_physics", "io_enabled": True, "name": name,
        "id": "00000000-0000-5000-8000-%012d" % (abs(hash(name)) % 10**12),
        "model_path": model, "render_mode": "model",
        "carry_enabled": True, "drop_velocity": 0.0,
        "drop_angular_velocity": [0.0, 0.0, 0.0], "collect_enabled": False,
        "mass": 20.0, "collision_size": [40.0, 60.0, 40.0], "physics_enabled": True,
        "no_collision": False, "collision_shape": "aabb", "gravity": True,
        "friction": 0.55, "linear_damping": 0.08, "angular_damping": 0.12,
        "disabled": False, "rotation": [0, 0, 0], "scale": [1.0, 1.0, 1.0],
        "bounciness": 0.3,
    }
    p.update(over)
    return {"type": "prop_physics", "pos": list(pos), "properties": p, "io_connections": []}


def monster(n, name, pos, **over):
    p = {
        'type': 'monster', 'name': name,
        'id': 'b0000000-0000-4000-8000-%012d' % n,
        'monster_type': 'human', 'health': 100, 'damage': 10,
        'triggered': False, 'wake_on_sight': False, 'awake': True,
        'sprite_width': 128, 'sprite_height': 192, 'sight': 1024,
        'non_hostile': False, 'monster_id': n, 'patrol': False,
        'variant': 'variant1', 'io_enabled': True, 'angle': 0.0,
    }
    p.update(over)
    return {'type': 'monster', 'pos': list(pos), 'properties': p, 'io_connections': []}


def brush(n, pos, size):
    return {
        'pos': list(pos), 'size': list(size),
        'textures': {f: 'Dev/512.jpg' for f in FACES},
        'is_trigger': False, 'lock': True,
        'id': 'a0000000-0000-4000-8000-%012d' % n,
    }


def room(first_id, centre, inner, height, wall=64):
    cx, cz = centre
    span = inner + 2 * wall
    half = inner / 2 + wall / 2
    parts = [
        ((cx, -wall / 2, cz), (span, wall, span)),
        ((cx, height + wall / 2, cz), (span, wall, span)),
        ((cx + half, height / 2, cz), (wall, height, span)),
        ((cx - half, height / 2, cz), (wall, height, span)),
        ((cx, height / 2, cz + half), (span, height, wall)),
        ((cx, height / 2, cz - half), (span, height, wall)),
    ]
    return [brush(first_id + i, p, s) for i, (p, s) in enumerate(parts)]


def level(things, extra=()):
    """A sealed room for the scenes, the player sealed in a box beside it
    (out of every monster's sight: the monsters do only what the bodies
    make them do)."""
    brushes = room(0, (0, 0), 2048, 640) + room(10, (2600, 0), 384, 256) + list(extra)
    start = {'type': 'playerstart', 'pos': [2600.0, 64, 0],
             'properties': {'type': 'playerstart', 'name': 'PlayerStart_1', 'angle': 0,
                            'id': 'c0000000-0000-4000-8000-000000000001',
                            'io_enabled': True, 'primary': True, 'creation_index': 0},
             'io_connections': []}
    return {'version': 5, 'mass_unit': 'kg', 'brushes': brushes, 'things': [start] + list(things)}


def scenes():
    """The maps, each with its ops script (tick -> ops)."""
    out = []
    # monster_bodies: six scenes side by side.
    things = [
        # 1. A heavy drum just over a monster: it lands, hurts and crushes it
        #    against the floor.
        monster(1, 'Crushed', (-700, 96, -500)),
        prop('Anvil', (-700, 224, -500), mass=220.0),
        # 2. A light drum thrown into a monster: hurt by its momentum, the
        #    two share the rest; the monster, hurt by nobody, goes to look
        #    and walks into the drum, pushing it.
        monster(2, 'Struck', (0, 96, -500)),
        prop('Thrown', (0, 30, -150)),
        # 3. Shots' jolts nudge a light drum into a monster.
        monster(3, 'Nudged', (700, 96, -500)),
        prop('Shot', (700, 30, -360)),
        # 4. A heavy drum rolled slowly into a monster in the open: it
        #    shoves the monster out of its way.
        monster(4, 'Shoved', (-700, 96, 400)),
        prop('Heavy', (-700, 30, 250), mass=300.0),
        # 5. The player's throw: blame -- the monster turns on the player.
        monster(5, 'Blamed', (700, 96, 400)),
        prop('Blamed', (700, 30, 50)),
        # 6. A heavy drum dropped on a flyer: it is shoved down, held over
        #    the floor.
        monster(6, 'Flyer', (0, 300, 400), monster_type='flying', health=5000),
        prop('Dropped', (0, 470, 400), mass=250.0),
    ]
    script = {}

    def add(tick, op):
        script.setdefault(tick, []).append(op)

    # Thing indices: 0 is the PlayerStart, then the list above in order.
    add(20, {"op": "impulse", "thing": 4, "j": [0.0, 0.0, -20.0 * 560.0], "point": None})
    for k, tick in enumerate((20, 34, 48, 62, 76, 90)):
        add(tick, {"op": "impulse", "thing": 6, "j": [0.0, 0.0, -SHOT_PUSH * SHOTGUN], "point": None})
    add(30, {"op": "impulse", "thing": 8, "j": [0.0, 0.0, 300.0 * 24.0], "point": None})
    add(25, {"op": "blame", "thing": 10})
    add(25, {"op": "impulse", "thing": 10, "j": [0.0, 0.0, 20.0 * 600.0], "point": None})
    out.append(('monster_bodies', level(things), script))
    # monster_bodies_wall: a heavy drum rolled into a monster stood against
    # a wall (crushed), and a light one thrown into a monster against the
    # wall (pinned: no momentum shared).
    things = [
        monster(1, 'Walled', (-400, 96, -1024 + 101)),
        prop('Roller', (-400, 30, -600), mass=240.0),
        monster(2, 'Pinned', (400, 96, -1024 + 101)),
        prop('Light', (400, 30, -600)),
        # Two light drums at a monster from either side at once.
        monster(3, 'Middle', (0, 96, 300)),
        prop('East', (300, 30, 300)),
        prop('West', (-300, 30, 300)),
    ]
    script = {}
    add(15, {"op": "impulse", "thing": 2, "j": [0.0, 0.0, -240.0 * 60.0], "point": None})
    add(15, {"op": "impulse", "thing": 4, "j": [0.0, 0.0, -20.0 * 500.0], "point": None})
    add(15, {"op": "impulse", "thing": 6, "j": [-20.0 * 420.0, 0.0, 0.0], "point": [300.0, 40.0, 300.0]})
    add(15, {"op": "impulse", "thing": 7, "j": [20.0 * 380.0, 0.0, 0.0], "point": None})
    out.append(('monster_bodies_wall', level(things), script))
    return out


def drums_as_cylinders():
    """The owner's rule for Rust Fio (see emit_soma_step_fixtures.py): a
    drum meets other bodies as its cylinder, never as its model's mesh."""
    from engine.physics import soma as soma_mod
    from engine.physics.rigid import CYLINDER
    standing = soma_mod.Soma._standing_meshes

    def _standing_meshes(self):
        meshes = standing(self)
        if meshes:
            meshes = {i: m for i, m in meshes.items() if self._rows.kind[i] != CYLINDER} or None
        return meshes

    soma_mod.Soma._standing_meshes = _standing_meshes


def apply_ops(soma, things, ops):
    for op in ops:
        e = things[op["thing"]]
        if op["op"] == "impulse":
            soma.impulse(e, op["j"], op["point"])
        elif op["op"] == "blame":
            soma.blame_player(e)


def snapshot(session, soma, things):
    soma._pack()
    rows = soma._rows
    bodies = []
    for i, e in enumerate(soma._entities):
        bodies.append({
            'thing': things.index(e) if e in things else -1,
            'x': rows.position[i].tolist(), 'q': rows.orientation[i].tolist(),
            'v': rows.velocity[i].tolist(), 'w': rows.spin[i].tolist(),
            'awake': bool(rows.awake[i]),
        })
    monsters = []
    for k, t in enumerate(things):
        if t.properties.get('type') != 'monster':
            continue
        p = t.properties
        monsters.append({
            'thing': k, 'pos': [float(v) for v in t.pos],
            'health': p.get('health'), 'dead': bool(p.get('dead', False)),
            'awake': bool(p.get('awake', False)),
        })
    meet = session.logic.monster_ai.physics
    return {'bodies': bodies, 'monsters': monsters, 'passes': meet.passes,
            'pairs_met': meet.pairs_met}


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    drums_as_cylinders()
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    only = sys.argv[1:]
    for name, doc, script in scenes():
        if only and name not in only:
            continue
        path = os.path.join(MAPS_OUT, name + '.json')
        with open(path, 'w') as f:
            json.dump(doc, f, indent=1)
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        things = session.state.things
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        ticks = [snapshot(session, soma, things)]
        ops = []
        for tick in range(TICKS):
            now = script.get(tick, [])
            ops.append(now)
            apply_ops(soma, things, now)
            session.step(1)
            ticks.append(snapshot(session, soma, things))
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump({'level': path, 'ticks': ticks, 'ops': ops}, f)
        last = ticks[-1]
        print(name, 'passes', last['passes'], 'pairs', last['pairs_met'])
        for m in last['monsters']:
            print('  ', things[m['thing']].properties.get('name'), 'health', m['health'],
                  'dead', m['dead'], 'pos', [round(v, 2) for v in m['pos']])
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
