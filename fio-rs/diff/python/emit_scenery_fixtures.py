"""Emit the solid scenery models' collision proxies Play starts with, for
fio-diff's ``scenery`` test (``fio_sim::model_collision::scenery``).

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python3 fio-rs/diff/python/emit_scenery_fixtures.py [MAP ...]

Writes ``fio-rs/diff/maps/scenery_props.json`` (a test map: one of each
kind of scenery Prop round the start, also replayed by the trace test) and
``fio-rs/diff/fixtures/scenery/<map>.json``: per map, after ``start_play``,
every entry of ``LogicCollision._model_collision_brushes`` that is not a
physics body, in order::

    {"map": "maps/X.json",
     "proxies": [{"thing": i, "mode": "aabb", "bounds": [6], "aabb": [6]},
                 {"thing": i, "mode": "mesh", "n": m, "sha": "<hex>",
                  "bounds": [[3], [3]]}, ...]}

``thing`` is the entity's index in ``editor_state.things``; ``bounds`` of a
box is ``brush_placement.world_bounds``, ``aabb`` ``brush_aabb_bounds``; a
mesh's ``sha`` is SHA-256 of its triangles' corners then normals as
little-endian float64 (``(m, 3, 3)`` then ``(m, 3)``), ``bounds`` its
``_mesh_bounds``.
"""
import os, sys, json, hashlib, struct
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'scenery')
TRACE_MAPS = os.path.join('fio-rs', 'diff', 'fixtures', 'trace')

M = "assets/models/"


def prop(name, pos, model, **over):
    p = {
        "render_mode": "model", "rotation": [0, 0, 0], "model_path": M + model,
        "type": "prop", "io_enabled": True, "name": name,
        "id": "00000000-0000-5000-8000-%012d" % (sum(map(ord, name)) * 7919 % 10**12),
        "sprite_path": "assets/sprites/pickup.png", "sprite_size": [32.0, 32.0],
        "collision_size": [0.0, 0.0, 0.0], "no_collision": False,
        "collision_shape": "aabb", "disabled": False, "scale": [1, 1, 1],
        "rotate_enabled": False,
    }
    p.update(over)
    return {"type": "prop", "pos": list(pos), "properties": p, "io_connections": []}


def scenery_props():
    ps = {"type": "playerstart", "pos": [0.0, 40.0, 0.0],
          "properties": {"type": "playerstart", "name": "PlayerStart", "primary": True,
                         "angle": 0, "id": "00000000-0000-5000-8000-000000000001"}}
    things = [
        prop("Desk", (0, 0, 120), "1970s/Steel_Desk_70s.obj"),
        prop("ExecDesk", (120, 0, 60), "1970s/Exec_Desk_70s.obj", rotation=[0, 90.0, 0]),
        prop("Coffee", (-120, 0, 60), "Coffee_Table.obj", collision_shape="mesh"),
        prop("Sofa", (-60, 0, -120), "1970s/breakroom/Sofa_Lime_70s.obj", collision_shape="simple"),
        prop("Chair", (60, 0, -120), "1970s/Task_Chair_70s.obj", collision_shape="mesh",
             rotation=[0, 45.0, 0]),
        prop("Step", (150, 6, -60), "prop_book.obj", collision_size=[64, 12, 64]),
        prop("Sprite", (-150, 0, -60), "prop_book.obj", render_mode="billboard"),
        prop("Ghost", (0, 0, -180), "1970s/Steel_Desk_70s.obj", no_collision=True),
        prop("Cabinet", (200, 0, 150), "1970s/Filing_Cabinet_70s.obj", collision_shape="simple",
             scale=[1.5, 1.5, 1.5]),
        prop("Drum", (-200, 0, 150), "Oil_Drum.obj", collision_shape="simple"),
        prop("Reception", (0, 0, 250), "1970s/Reception_Desk_70s.obj", collision_shape="mesh",
             rotation=[0, 180.0, 0]),
        prop("Boat", (-250, 0, -200), "1970s/Boat_Table_70s.obj", scale=2),
        prop("Tilted", (250, 20, -200), "1970s/Clerk_Desk_70s.obj", rotation=[10, 30, 5]),
        prop("Missing", (300, 0, 0), "no_such_model.obj", collision_shape="mesh"),
    ]
    return {"version": 5,
            "brushes": [{"name": "floor", "pos": [0, -8, 0], "size": [2048, 16, 2048]}],
            "things": [ps] + things}


def f64s(values):
    return struct.pack('<%dd' % len(values), *values)


def proxies(session):
    from engine.brush_placement import world_bounds
    from engine.constants import brush_aabb_bounds
    logic = session.logic
    things = logic.editor_state.things
    index = {id(t): i for i, t in enumerate(things)}
    out = []
    for b in logic.collision_runtime._model_collision_brushes:
        if b.get('_physics_body'):
            continue
        entry = {"thing": index[id(b['_physics_entity'])], "mode": b['_collision_mode']}
        if b['_collision_mode'] == 'mesh':
            tris = b['_mesh_triangles']
            corners = [x for tri, _n in tris for v in tri for x in v]
            normals = [x for _t, n in tris for x in n]
            entry["n"] = len(tris)
            entry["sha"] = hashlib.sha256(f64s(corners) + f64s(normals)).hexdigest()
            lo, hi = b['_mesh_bounds']
            entry["bounds"] = [list(map(float, lo)), list(map(float, hi))]
        else:
            entry["bounds"] = [float(v) for v in world_bounds(b)]
            entry["aabb"] = [float(v) for v in brush_aabb_bounds(b)]
        out.append(entry)
    return out


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    ours = os.path.join(MAPS_OUT, 'scenery_props.json')
    with open(ours, 'w') as f:
        json.dump(scenery_props(), f, indent=1)
    levels = [ours]
    for name in sorted(os.listdir(TRACE_MAPS)):
        with open(os.path.join(TRACE_MAPS, name)) as f:
            levels.append(json.load(f)['map'])
    only = sys.argv[1:]
    for path in levels:
        name = os.path.splitext(os.path.basename(path))[0]
        if only and name not in only:
            continue
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        try:
            session.start_play()
        except AssertionError:
            print(name, 'no play')
            continue
        found = proxies(session)
        with open(os.path.join(FIX_OUT, name + '.json'), 'w') as f:
            json.dump({"map": path, "proxies": found}, f)
        print(name, len(found), 'proxies',
              sum(p['mode'] == 'mesh' for p in found), 'meshes', flush=True)
        try:
            session.stop_play()
            session.close()
        except AssertionError:
            pass


main()
sys.stdout.flush()
os._exit(0)
