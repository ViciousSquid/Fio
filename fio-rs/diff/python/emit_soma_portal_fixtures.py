"""Emit Soma bodies going through portals, and the physics event stream:
whole Play sessions, every body's state after each 60 Hz tick, and the
plugin events emitted on it.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_soma_portal_fixtures.py [names...]

Writes the scenario maps to `fio-rs/diff/maps/soma_portal_*.json` and, per
map, `fio-rs/diff/fixtures/soma_portal/<map>.json`: for each tick, each
body's centre, orientation, velocity, spin and awake flag (as
`emit_soma_step_fixtures.py`), the `ops` fed before each tick (Soma.impulse
on a body), and `events`: per tick, the plugin events the engine emitted on
it, in order -- `physics.rest` / `landed` / `contact` / `toppled` (the
emitter subscribes to all four, so `events_wanted` is set),
`physics.crossed_cell` and `portal_body_transit`; an entity is the index of
its thing in the map, data floats as they are.

Scenes (`engine/logic_portals.py::_update_bodies`):

* `soma_portal_drop`: a drum falls through a floor portal in mid air and
  out of a wall portal, sideways; a second drum too wide for the aperture
  falls past its plane and is not taken; a third rests beside it.
* `soma_portal_loop`: a drum falls through a floor portal whose partner is
  a ceiling portal above it, over and over (the speed cap).
* `soma_portal_push`: the player walks through a wall pair and comes out
  where a drum stands: the drum is pushed out of the exit
  (`_push_from_exit`); a ball knocked into a wall (`physics.contact`).
  `keys` gives the keys held on each tick ("W").
* `soma_portal_roll`: a ball knocked along the floor into a wall portal
  standing on it, out of another facing the other way, spinning; then a
  drum knocked in at an angle; then a drum knocked across a cell edge.
* `soma_portal_brushes`: brushes made prop_physics as the bodies (an entity
  is then its brush's index in the map, `brush`), through all of these.

Read by `fio-rs/crates/fio-diff/tests/soma_portal.rs`. Drums meet bodies as
cylinders (the owner's rule, `emit_soma_step_fixtures.drums_as_cylinders`).
"""
import os, sys, json, math
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

TICKS = 300
MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'soma_portal')

EVENTS = ('physics.rest', 'physics.landed', 'physics.contact', 'physics.toppled',
          'physics.crossed_cell', 'portal_body_transit')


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


def portal(name, pos, target, rotation, width=200, height=256, **over):
    p = {"type": "portal", "name": name,
         "id": "00000000-0000-5000-9000-%012d" % (sum(map(ord, name)) * 104729 % 10**12),
         "portal_target": target, "width": width, "height": height,
         "rotation": list(rotation), "angle": rotation[0], "active": True,
         "color": [255, 255, 255], "show_rim": False, "parent_mover": "",
         "parent_offset": [0, 0, 0], "parent_local_pos": None, "parent_local_yaw": 0,
         "portal_direction": "both", "io_enabled": True, "shimmer": "feather",
         "shimmer_pulse": True, "glasses": False, "fade_distance": 2048.0,
         "transit_sound": "", "auto_open": False, "auto_open_distance": 512.0}
    p.update(over)
    return {"type": "portal", "pos": list(pos), "properties": p, "io_connections": []}


def brush(name, pos, size, **over):
    b = {"name": name, "pos": list(pos), "size": list(size)}
    b.update(over)
    return b


def level(name, brushes, things, start=(0.0, 40.0, -900.0), angle=0):
    ps = {"type": "playerstart", "pos": list(start),
          "properties": {"type": "playerstart", "name": "PlayerStart", "primary": True,
                         "angle": angle, "id": "00000000-0000-5000-8000-000000000001"}}
    return {"version": 5, "brushes": [brush("floor", (0, -8, 0), (4096, 16, 4096))] + brushes,
            "things": [ps] + things, "_name": name}


def crate(name, pos, size, **over):
    return brush(name, pos, size, is_physics=True, **over)


DRUM = "assets/models/Oil_Drum.obj"
BALL = "assets/models/ball.obj"


def scenarios():
    out = []
    # Floor portal facing up in mid air (pitch -90), its partner a wall
    # portal facing +x (yaw 90).
    out.append(level("soma_portal_drop", [], [
        portal("Floor", (0, 120, 0), "Wall", [0, -90, 0], 200, 200),
        portal("Wall", (700, 150, 300), "Floor", [90, 0, 0], 200, 256),
        prop("Drum", (10, 320, -15), DRUM, rotation=[0, 30, 0]),
        prop("Wide", (-40, 520, 30), DRUM, scale=[4.0, 1.0, 4.0]),
        prop("Beside", (300, 30, 0), DRUM),
    ]))
    # A floor portal (pitch -90) under a ceiling portal (pitch 90) above it.
    out.append(level("soma_portal_loop", [], [
        portal("Down", (0, 100, 0), "Up", [0, -90, 0], 220, 220),
        portal("Up", (40, 700, 20), "Down", [30, 90, 0], 220, 220),
        prop("Faller", (5, 300, 3), DRUM, rotation=[0, 10, 0]),
    ]))
    # Wall portals standing on the floor: In faces -z (yaw 180), Out faces
    # +x (yaw 90).
    out.append(level("soma_portal_roll", [], [
        portal("In", (0, 128, 400), "Out", [180, 0, 0], 200, 256),
        portal("Out", (-900, 128, -300), "In", [90, 0, 0], 200, 256),
        prop("Ball", (20, 60, 200), BALL, rolls=True, bounciness=0.5),
        prop("Drum", (-60, 30, 160), DRUM),
        prop("Crosser", (1400, 30, 0), DRUM),
    ]))
    # The player walks (+z) through In (facing -z) and comes out of Out
    # (facing +x), where a drum stands in the way and is pushed out of it
    # (`_push_from_exit`); a ball knocked into a wall meets it (`contact`).
    out.append(level("soma_portal_push", [
        brush("wall", (700, 100, 600), (32, 200, 400)),
    ], [
        portal("In", (0, 128, 200), "Out", [180, 0, 0], 200, 256),
        portal("Out", (-900, 128, -300), "In", [90, 0, 0], 200, 256),
        prop("Blocker", (-862, 30, -300), DRUM),
        prop("Knock", (400, 60, 600), BALL, rolls=True),
        prop("Target", (560, 30, 610), DRUM),
    ], start=(0.0, 40.0, 50.0), angle=-90))
    # Physics brushes (`engine/physics/brush_body.py`) as the props: a crate
    # falls through the floor portal and out of the wall one; one too wide for
    # it falls past; a toppling one and a rolling one are knocked into it from
    # above; the player walks through In and pushes one out of Out's way.
    out.append(level("soma_portal_brushes", [
        crate("Crate", (10, 320, -15), (64, 48, 56)),
        crate("Wide", (-40, 560, 30), (260, 40, 90)),
        crate("Topple", (-30, 800, 20), (40, 90, 40), physics_topples=True, physics_density=2.0),
        crate("Roller", (420, 32, 860), (48, 48, 48), physics_rolls=True,
              physics_bounciness=0.4),
        crate("Blocker", (-862, 24, -300), (48, 48, 48)),
        crate("Dense", (300, 40, 860), (80, 80, 80), physics_density=30.0, physics_topples=True),
    ], [
        portal("Floor", (0, 120, 0), "Wall", [0, -90, 0], 200, 200),
        portal("Wall", (700, 150, 300), "Floor", [90, 0, 0], 200, 256),
        portal("In", (0, 128, -700), "Out", [180, 0, 0], 200, 256),
        portal("Out", (-900, 128, -300), "In", [90, 0, 0], 200, 256),
        portal("Side", (560, 128, 860), "SideOut", [-90, 0, 0], 200, 256),
        portal("SideOut", (1100, 300, 860), "Side", [40, 20, 0], 200, 256,
               transit_sound="whoosh.wav"),
    ], start=(0.0, 40.0, -850.0), angle=-90))
    return out


def roll_script(tick):
    ops = []
    if tick == 10:
        ops.append({"op": "impulse", "thing": 3, "j": [12000.0, 0.0, 180000.0], "point": None})
    if tick == 90:
        ops.append({"op": "impulse", "thing": 4, "j": [50000.0, 18000.0, 140000.0], "point": [-55.0, 40.0, 162.0]})
    if tick == 30:
        ops.append({"op": "impulse", "thing": 5, "j": [180000.0, 0.0, 0.0], "point": None})
    return ops


def push_script(tick):
    if tick == 20:
        return [{"op": "impulse", "thing": 4, "j": [360000.0, 0.0, 0.0], "point": None}]
    return []


def brush_script(tick):
    if tick == 20:
        return [{"op": "impulse", "brush": 4, "j": [90000.0, 0.0, 0.0], "point": None}]
    if tick == 60:
        return [{"op": "impulse", "brush": 6, "j": [900000.0, 100000.0, 0.0],
                 "point": [300.0, 60.0, 850.0]}]
    return []


SCRIPTS = {"soma_portal_roll": roll_script, "soma_portal_push": push_script,
           "soma_portal_brushes": brush_script}
#: Keys held per tick (W from tick 10 to the transit, 58), as
#: `emit_portal_transit.py`. (Walking on into the drum would test the
#: player against bodies, not this.)
INPUTS = {name: lambda tick: "W" if 10 <= tick <= 58 else ""
          for name in ("soma_portal_push", "soma_portal_brushes")}


def brush_bodies(session):
    """Each physics brush's index in the map -> its `BrushBody`."""
    brushes = session.state.brushes
    return {k: b['_physics_entity'] for k, b in enumerate(brushes) if '_physics_entity' in b}


def apply_ops(soma, things, brushes, ops):
    for op in ops:
        e = things[op["thing"]] if "thing" in op else brushes[op["brush"]]
        if op["op"] == "impulse":
            soma.impulse(e, op["j"], op["point"])


def body_rows(soma, things, brushes):
    brush_of = {id(b): k for k, b in brushes.items()}
    soma._pack()
    rows = soma._rows
    out = []
    for i, e in enumerate(soma._entities):
        out.append({
            'thing': things.index(e) if e in things else -1,
            **({'brush': brush_of[id(e)]} if id(e) in brush_of else {}),
            'x': rows.position[i].tolist(), 'q': rows.orientation[i].tolist(),
            'v': rows.velocity[i].tolist(), 'w': rows.spin[i].tolist(),
            'awake': bool(rows.awake[i]),
        })
    return out


def plain(value, things, brushes):
    """An event's data as JSON: an entity as its thing index."""
    if isinstance(value, (list, tuple)):
        return [plain(v, things, brushes) for v in value]
    if isinstance(value, (bool, int, float, str)) or value is None:
        return value
    if hasattr(value, 'tolist'):
        return value.tolist()
    for k, t in enumerate(things):
        if t is value:
            return {"thing": k}
    for k, b in brushes.items():
        if b is value:
            return {"brush": k}
    return repr(type(value).__name__)


def drums_as_cylinders():
    """`emit_soma_step_fixtures.drums_as_cylinders`: a drum meets bodies as
    its cylinder (the owner's rule for Rust Fio), for these fixtures only."""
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
    only = sys.argv[1:]
    for doc in scenarios():
        name = doc.pop('_name')
        path = os.path.join(MAPS_OUT, name + '.json')
        with open(path, 'w') as f:
            json.dump(doc, f, indent=1)
        if only and name not in only:
            continue
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        things = session.state.things
        session.start_play()
        logic = session.logic
        soma = logic.session_runtime.physics_world
        brushes = brush_bodies(session)
        seen = []

        def listener(kind):
            def on(ev):
                data = {k: plain(v, things, brushes) for k, v in sorted(ev.data.items())
                        if k not in ('logic', 'event', 'name')}
                seen.append([kind, data])
            return on
        for kind in EVENTS:
            logic.plugins.events.on(kind, listener(kind))
        ticks = [body_rows(soma, things, brushes)]
        events = []
        script = SCRIPTS.get(name)
        ops = []
        held = []
        inputs = INPUTS.get(name)
        from PyQt5.QtCore import Qt
        for tick in range(TICKS):
            now = script(tick) if script else []
            ops.append(now)
            apply_ops(soma, things, brushes, now)
            seen.clear()
            names = inputs(tick) if inputs else ""
            held.append(names)
            session.step(1, keys={Qt.Key_W} if "W" in names else ())
            events.append(list(seen))
            ticks.append(body_rows(soma, things, brushes))
        out = {'level': path, 'ticks': ticks, 'steps': int(soma.physics_steps),
               'ops': ops, 'events': events, 'keys': held}
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump(out, f)
        transits = [(t, e[1]) for t, es in enumerate(events) for e in es
                    if e[0] == 'portal_body_transit']
        print(name, 'steps', soma.physics_steps, 'events', sum(map(len, events)),
              'transits', transits[:12])
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
