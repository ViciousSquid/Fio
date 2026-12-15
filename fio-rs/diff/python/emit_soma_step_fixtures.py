"""Emit stepped Soma fixtures: whole Play sessions with physics props,
every body's state after each 60 Hz tick (Soma steps at 30 Hz).

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_soma_step_fixtures.py

Writes the scenario maps to `fio-rs/diff/maps/soma_*.json` (synthetic: a
box dropped, a stack, a toppling tall box, a ball rolling down a ramp into a
wall, a barrel on its side, a pile of crates) and, per map (those and
`maps/gravity_test.json`, whose drums fall into an up-gravity chamber), a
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
    return out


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


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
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
        for _ in range(TICKS):
            session.step(1)
            ticks.append(body_rows(soma, things, brushes))
        doc = {'level': path, 'ticks': ticks, 'steps': int(soma.physics_steps)}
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
