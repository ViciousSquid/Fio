"""Emit monster-gravity fixtures: whole Play sessions in which monsters and
physics bodies stand in gravity volumes (`engine/monster_gravity.py`:
`MonsterGravity.select`, `update_row`, `fall`, the AI's per-monster tick
with `MonsterGravity.current` naming the row; Soma's own gravity per body).

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_monster_gravity_fixtures.py

Writes the scenario maps to `fio-rs/diff/maps/monster_gravity*.json` and, per
map, a fixture `fio-rs/diff/fixtures/monster_gravity/<map>.json`: for each
tick (`FioTestSession.step`: the logic tick, then the monster AI every other
tick), each monster's position, health, `dead`, `_sprite_up` and its
`MonsterTable` gravity row (`g_active`, `g_axis`, `g_volume`, `g_vel`), and
each body's centre and velocity. The I/O inputs (`ops`) delivered to the
volumes before a tick are listed per tick.

Scenes, each in its own sealed room, far out of each other's sight (teams
make the monsters chase and shoot each other; the player is sealed away):

1. ceiling: an "up" volume fills the room; two walkers fall onto the
   ceiling and fight there; a drum falls up.
2. wall: an "east" volume; a walker falls onto the east wall, a flyer
   hovers above it along its up.
3. zero-g: a walker drops into a weightless layer and drifts; a drum too.
4. weak: a half-strength volume over half the room; a walker in it walks
   out at an enemy outside (grace, release), the enemy walks in.
5. (monster_gravity_io) a volume flipped up and back by I/O while a walker
   and a drum stand in it.

Read by `fio-rs/crates/fio-diff/tests/monster_gravity.rs`.
"""
import os, sys, json
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

TICKS = 360
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'monster_gravity')

DRUM = "assets/models/Oil_Drum.obj"
FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def prop(n, name, pos, **over):
    p = {
        "type": "prop_physics", "io_enabled": True, "name": name,
        "id": "d0000000-0000-4000-8000-%012d" % n,
        "model_path": DRUM, "render_mode": "model",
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


def monster(n, name, pos, team, **over):
    p = {
        'type': 'monster', 'name': name,
        'id': 'b0000000-0000-4000-8000-%012d' % n,
        'monster_type': 'human', 'health': 300, 'damage': 10,
        'triggered': False, 'wake_on_sight': False, 'awake': True,
        'sprite_width': 128, 'sprite_height': 192, 'sight': 1024,
        'non_hostile': False, 'monster_id': n, 'patrol': False,
        'variant': 'variant1', 'io_enabled': True, 'angle': 0.0, 'team': team,
    }
    p.update(over)
    return {'type': 'monster', 'pos': list(pos), 'properties': p, 'io_connections': []}


def brush(n, pos, size, **extra):
    b = {
        'pos': list(pos), 'size': list(size),
        'textures': {f: 'Dev/512.jpg' for f in FACES},
        'is_trigger': False, 'lock': True,
        'id': 'a0000000-0000-4000-8000-%012d' % n,
    }
    b.update(extra)
    return b


def volume(n, name, pos, size, direction, strength=1.0, **extra):
    return brush(n, pos, size, name=name, is_gravity_volume=True,
                 gravity_direction=direction, gravity_strength=strength,
                 gravity_enabled=True, gravity_blend_time=0.4,
                 gravity_reorient=True, io_enabled=True, **extra)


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


def level(rooms, things):
    """The rooms, the player sealed in a box far from all of them."""
    brushes = list(rooms) + room(900, (-4000, 0), 384, 256)
    start = {'type': 'playerstart', 'pos': [-4000.0, 64, 0],
             'properties': {'type': 'playerstart', 'name': 'PlayerStart_1', 'angle': 0,
                            'id': 'c0000000-0000-4000-8000-000000000001',
                            'io_enabled': True, 'primary': True, 'creation_index': 0},
             'io_connections': []}
    return {'version': 5, 'mass_unit': 'kg', 'brushes': brushes, 'things': [start] + list(things)}


def scenes():
    """The maps, each with its I/O script (tick -> [(volume name, input, param)])."""
    out = []
    rooms = (room(0, (0, 0), 1024, 512) + room(10, (3000, 0), 1024, 512)
             + room(20, (6000, 0), 1024, 512) + room(30, (9000, 0), 1024, 512))
    rooms += [
        volume(100, 'Ceiling', (0, 256, 0), (1024, 512, 1024), 'up'),
        volume(101, 'EastWall', (3000, 256, 0), (1024, 512, 1024), 'east'),
        volume(102, 'Weightless', (6000, 100, 0), (1024, 200, 1024), 'down', 0.0),
        volume(103, 'Weak', (8644, 256, 0), (312, 512, 1024), 'down', 0.5),
    ]
    things = [
        # 1. ceiling
        monster(1, 'CeilRed', (-300, 96, -200), 'red', damage=150),
        monster(2, 'CeilBlue', (300, 96, 200), 'blue'),
        prop(1, 'CeilDrum', (300, 30, -350)),
        # 2. wall
        monster(3, 'WallRed', (2800, 96, 0), 'red'),
        monster(4, 'WallFlyer', (3100, 300, 150), 'blue', monster_type='flying',
                sprite_height=160),
        # 3. zero-g
        monster(5, 'DriftRed', (5800, 400, 0), 'red'),
        monster(6, 'DriftBlue', (6300, 96, 0), 'blue'),
        prop(2, 'DriftDrum', (6000, 380, 300)),
        # 4. weak
        monster(7, 'WeakRed', (8600, 300, 0), 'red'),
        monster(8, 'WeakBlue', (9300, 96, 0), 'blue'),
    ]
    out.append(('monster_gravity', level(rooms, things), {}))
    # 5. flipped by I/O
    rooms = room(0, (0, 0), 1024, 512) + [
        volume(100, 'Flip', (0, 256, 0), (1024, 512, 1024), 'down', 0.8)]
    things = [
        monster(1, 'FlipRed', (-300, 96, -100), 'red'),
        monster(2, 'FlipBlue', (300, 96, 100), 'blue', monster_type='flying',
                sprite_height=160),
        prop(1, 'FlipDrum', (0, 30, 300)),
    ]
    script = {30: [('Flip', 'SetGravity', 'up')],
              150: [('Flip', 'FlipGravity', '')],
              240: [('Flip', 'SetGravity', 'north')],
              300: [('Flip', 'Disable', '')]}
    out.append(('monster_gravity_io', level(rooms, things), script))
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


def deliver(session, ops):
    """The volumes' I/O inputs, as the console delivers them."""
    io = session.logic.io_manager
    for name, inp, param in ops:
        io._execute_input(name, inp, param, 'console')


def snapshot(session, soma, things):
    soma._pack()
    rows = soma._rows
    bodies = []
    for i, e in enumerate(soma._entities):
        bodies.append({
            'thing': things.index(e) if e in things else -1,
            'x': rows.position[i].tolist(), 'v': rows.velocity[i].tolist(),
        })
    ai = session.logic.monster_ai
    t = ai.table
    monsters = []
    for k, m in enumerate(things):
        if m.properties.get('type') != 'monster':
            continue
        p = m.properties
        row = t.row_of.get(id(m))
        g = None
        if row is not None and row < t.count:
            g = {'active': bool(t.g_active[row]), 'axis': int(t.g_axis[row]),
                 'volume': int(t.g_volume[row]), 'vel': [float(v) for v in t.g_vel[row]]}
        monsters.append({
            'thing': k, 'pos': [float(v) for v in m.pos],
            'health': p.get('health'), 'dead': bool(p.get('dead', False)),
            'sprite_up': p.get('_sprite_up'), 'g': g,
        })
    return {'bodies': bodies, 'monsters': monsters}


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
        # No AI thread: its first update would race start_play (the AI runs
        # only as FioTestSession.step runs it).
        session.logic.threaded_ai = False
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        ticks = [snapshot(session, soma, things)]
        ops = []
        for tick in range(TICKS):
            now = script.get(tick, [])
            ops.append([list(op) for op in now])
            deliver(session, now)
            session.step(1)
            ticks.append(snapshot(session, soma, things))
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump({'level': path, 'ticks': ticks, 'ops': ops}, f)
        for m in ticks[-1]['monsters']:
            print('  ', name, things[m['thing']].properties.get('name'), 'health', m['health'],
                  'dead', m['dead'], 'up', m['sprite_up'],
                  'pos', [round(v, 2) for v in m['pos']], 'g', m['g'])
        for b in ticks[-1]['bodies']:
            print('  ', name, things[b['thing']].properties.get('name'),
                  [round(v, 2) for v in b['x']])
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
