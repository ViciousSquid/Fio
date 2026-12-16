"""Emit stepped Soma fixtures: whole Play sessions with physics props,
every body's state after each 60 Hz tick (Soma steps at 30 Hz).

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_soma_step_fixtures.py

Writes the scenario maps to `fio-rs/diff/maps/soma_*.json` (synthetic: a
box dropped, a stack, a toppling tall box, a ball rolling down a ramp into a
wall, a barrel on its side, a pile of crates, a drum held, thrown, put down and knocked by an impulse --
`soma_hold`, whose fixture also carries the `ops` fed before each tick;
Mesh / Simplified bodies met as their models, `soma_mesh`; brushes made
prop_physics -- `soma_brushes`, and `soma_brush_chamber`, gravity_test
without its monsters) and, per map (those and
`maps/gravity_test.json`, whose drums and crate brushes fall into an
up-gravity chamber, and `maps/physics_test.json`, a tower of eight crate
brushes made prop_physics beside an explosive drum), a
fixture `fio-rs/diff/fixtures/soma_step/<map>.json`: for each tick, each
body's centre, orientation, velocity, spin and whether it is awake.

Read by `fio-rs/crates/fio-diff/tests/soma_step.rs`.
"""
import os, sys, json, copy, math
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

TICKS = 360
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_step')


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


BOOK = "assets/models/prop_book.obj"
DRUM = "assets/models/Oil_Drum.obj"
BALL = "assets/models/ball.obj"
CHAIR = "assets/models/1970s/Task_Chair_70s.obj"
EXEC = "assets/models/1970s/Exec_Chair_70s.obj"


def scenarios():
    out = []
    out.append(level("soma_drop", [], [
        prop("Box", (0, 120, 0), DRUM, rotation=[0, 0, 0]),
    ]))
    out.append(level("soma_stack", [], [
        prop("S0", (0, 30, 0), DRUM), prop("S1", (2, 110, 1), DRUM), prop("S2", (-1, 190, 3), DRUM),
    ]))
    out.append(level("soma_topple", [], [
        prop("Tall", (0, 60, 0), DRUM, rotation=[0, 0, 25], topples=True),
    ]))
    out.append(level("soma_roll", [
        # A step the ball lands on the edge of, rolls off and on into a wall.
        brush("step", (0, 24, 0), (200, 48, 300)),
        brush("wall", (-420, 100, 0), (32, 200, 400)),
    ], [
        prop("Ball", (-112, 300, 10), BALL, rolls=True, scale=[1.0, 1.0, 1.0], bounciness=0.5),
    ]))
    out.append(level("soma_barrel_side", [], [
        prop("Side", (0, 60, 0), DRUM, rotation=[90, 0, 0], topples=True,
             drop_angular_velocity=[0.0, 0.0, 0.0]),
    ]))
    things = []
    k = 0
    for i in range(4):
        for j in range(3):
            things.append(prop("P%d" % k, (-90 + 60 * i + 7 * j, 60 + 70 * j, -30 + 25 * i - 9 * j), DRUM,
                               rotation=[0, 17 * k % 90, 0]))
            k += 1
    out.append(level("soma_pile", [
        brush("pit_w", (-200, 60, 0), (16, 120, 400)), brush("pit_e", (200, 60, 0), (16, 120, 400)),
        brush("pit_n", (0, 60, 200), (400, 120, 16)), brush("pit_s", (0, 60, -200), (400, 120, 16)),
    ], things))
    # Scripted: Soma.hold / let_go / impulse driven from the fixture's ops.
    out.append(level("soma_hold", [
        brush("wall", (220, 100, 0), (32, 200, 400)),
    ], [
        prop("Held", (0, 30, 0), DRUM),
        prop("Light", (120, 30, 40), DRUM, mass=5.0),
        prop("Pushed", (-150, 30, -60), DRUM, topples=True),
    ]))
    # Mesh bodies (Collision Shape Mesh / Simplified): met as their models
    # while they stand. A book onto a chair's seat, a mesh book onto a
    # standing drum's simplified mesh, a chair dropped turned onto another,
    # and a book onto a toppling drum -- a cylinder, so never a mesh body
    # (owner rule, drums_as_cylinders).
    out.append(level("soma_mesh", [], [
        prop("Chair", (0, 2, 0), CHAIR, collision_shape="mesh"),
        prop("Book", (2, 90, -3), BOOK, rotation=[90, 0, 0]),
        prop("Drum", (120, 2, 0), DRUM, collision_shape="simple"),
        prop("Book2", (118, 120, 5), BOOK, rotation=[90, 20, 0], collision_shape="mesh"),
        prop("Exec", (0, 2, 140), EXEC, collision_shape="simple"),
        prop("Task", (4, 100, 136), CHAIR, rotation=[0, 30, 0], collision_shape="simple"),
        prop("Barrel", (-120, 2, 0), DRUM, collision_shape="mesh", topples=True),
        prop("Book3", (-118, 120, 4), BOOK, rotation=[90, 0, 0]),
    ]))
    # Brushes made prop_physics (engine.physics.brush_body): a crate dropped
    # on a drum, an offset stack, a dense crate on a light one, a rolling
    # one, a bouncing one, one that does not fall, one not solid, and a
    # clipped one that collides as its box.
    def crate(name, pos, size, **over):
        b = brush(name, pos, size, is_physics=True)
        brush_body.make(b)
        b.update(over)
        return b
    from engine.physics import brush_body
    from engine import brush_geometry
    wedge = crate("wedge", (-300, 40, 300), (80, 80, 80), physics_collision="aabb")
    n = (0.6, 0.8, 0.0)
    brush_geometry.clip_brush(wedge, n, n[0] * -300 + n[1] * 50)
    wedge = {k: v for k, v in wedge.items() if not k.startswith('_')}     # caches
    out.append(level("soma_brushes", [
        crate("on_drum", (0, 150, 0), (64, 48, 64)),
        crate("s0", (200, 40, 0), (80, 80, 80)), crate("s1", (210, 130, 6), (64, 64, 64)),
        crate("s2", (196, 210, -5), (48, 48, 48), physics_topples=True),
        crate("dense", (-200, 200, 0), (40, 40, 40), physics_density=6.0),
        crate("light", (-200, 16, 0), (96, 32, 96), physics_density=0.25),
        crate("ball", (0, 120, -250), (40, 40, 40), physics_rolls=True, physics_bounciness=0.5),
        crate("bouncy", (150, 200, -250), (32, 32, 32), physics_bounciness=0.8, physics_friction=0.2),
        crate("float", (-150, 300, -250), (32, 32, 32), physics_gravity=False),
        crate("ghost", (300, 200, 250), (32, 32, 32), physics_solid=False),
        wedge,
    ], [
        prop("Under", (0, 30, 0), DRUM),
    ]))
    # gravity_test's chamber without its monsters (a Flyer meets the bodies,
    # and Soma.meet_monster is not wired in Rust yet).
    with open('maps/gravity_test.json') as f:
        chamber = json.load(f)
    chamber['things'] = [t for t in chamber['things'] if t.get('type') != 'monster']
    chamber['_name'] = 'soma_brush_chamber'
    out.append(chamber)
    return out


def hold_script(tick):
    """The ops fed to Soma before *tick*'s session step: the drum held at
    hands that sweep toward the wall (it is stopped there, and shoves the
    light drum), turned as the hands go; thrown at tick 150; taken again at
    220 and put down at 290. An impulse knocks a third drum at 40."""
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


SCRIPTS = {"soma_hold": hold_script}


def apply_ops(soma, things, ops):
    for op in ops:
        e = things[op["thing"]]
        if op["op"] == "hold":
            soma.hold(e, op["at"], op["turn"])
        elif op["op"] == "let_go":
            soma.let_go(e, op["v"])
        elif op["op"] == "impulse":
            soma.impulse(e, op["j"], op["point"])


def body_rows(soma, things, brushes):
    soma._pack()
    rows = soma._rows
    out = []
    for i, e in enumerate(soma._entities):
        b = getattr(e, 'brush', None)
        out.append({
            'thing': things.index(e) if e in things else -1,
            'brush': next((k for k, o in enumerate(brushes) if o is b), -1),
            'x': rows.position[i].tolist(), 'q': rows.orientation[i].tolist(),
            'v': rows.velocity[i].tolist(), 'w': rows.spin[i].tolist(),
            'awake': bool(rows.awake[i]),
        })
    return out


def drums_as_cylinders():
    """The owner's rule for Rust Fio: a body shaped as a cylinder (a drum)
    meets other bodies as its cylinder, never as its model's mesh -- as
    Python already meets a ball as its ball. Python is the reference and is
    not edited: its Soma is held to the rule here, for these fixtures only."""
    from engine.physics import soma as soma_mod
    from engine.physics.rigid import CYLINDER
    standing = soma_mod.Soma._standing_meshes

    def _standing_meshes(self):
        meshes = standing(self)
        if meshes:
            meshes = {i: m for i, m in meshes.items() if self._rows.kind[i] != CYLINDER} or None
        return meshes

    soma_mod.Soma._standing_meshes = _standing_meshes


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    drums_as_cylinders()
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    levels = []
    for doc in scenarios():
        name = doc.pop('_name')
        path = os.path.join(MAPS_OUT, name + '.json')
        with open(path, 'w') as f:
            json.dump(doc, f, indent=1)
        levels.append(path)
    levels.append('maps/gravity_test.json')
    levels.append('maps/physics_test.json')
    only = sys.argv[1:]
    for path in levels:
        name = os.path.splitext(os.path.basename(path))[0]
        if only and name not in only:
            continue
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        things = session.state.things
        session.start_play()
        soma = session.logic.session_runtime.physics_world
        brushes = session.state.brushes
        ticks = [body_rows(soma, things, brushes)]
        script = SCRIPTS.get(name)
        ops = []
        for tick in range(TICKS):
            now = script(tick) if script else []
            ops.append(now)
            apply_ops(soma, things, now)
            session.step(1)
            ticks.append(body_rows(soma, things, brushes))
        doc = {'level': path, 'ticks': ticks, 'steps': int(soma.physics_steps)}
        if script:
            doc['ops'] = ops
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump(doc, f)
        last = ticks[-1]
        print(name, len(last), 'bodies', 'steps', soma.physics_steps,
              'awake at end', sum(b['awake'] for b in last),
              'y', [round(b['x'][1], 2) for b in last][:6])
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
