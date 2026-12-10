"""Build maps/Lift_1970s_Test.json: two 1970s lift lobbies, one above the
other, and the lift between them (tools/office_1970s_lift.py).

    python tools/make_lift_1970s_test_map.py [OUT.json]

Floor tops at y 16 (floor 1) and 224 (floor 2). The lift, ``Lift``, is in
the lobbies' -z wall: its landing doors are at z 0, x 0, facing +z into
each lobby (x -240..240, z 0..360). The player starts
on floor 1 facing the doors. The car (brushed steel, walnut trim) waits at
floor 1; its panel has buttons 1 and 2, each landing a call station (floor
1's up only, floor 2's down only) and a floor indicator over the doors.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / 'tools'))

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Light, PlayerStart  # noqa: E402
import office_1970s_lift as lift  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else ROOT / 'maps' / 'Lift_1970s_Test.json'

FLOORS = [(16.0, '1'), (224.0, '2')]
RX, RZ = 240.0, 360.0               # each lobby: |x| < RX, 0 < z < RZ
ROOM_H = 176.0
WALL = 16.0
FLOOR_TEX = '1970s/terrazzo_polished.png'
WALL_TEX = '1970s/hessian_wall.png'
CEIL_TEX = '1970s/ceiling_suspended.png'

brushes = []


def box(name, lo, hi, tex, per=64.0, **faces):
    textures = {f: tex for f in lift.FACES}
    textures.update(faces)
    brushes.append({'id': lift._id('Test/' + name), 'name': name,
                    'pos': [(lo[i] + hi[i]) / 2.0 for i in range(3)],
                    'size': [hi[i] - lo[i] for i in range(3)], 'textures': textures,
                    'uv_scale': lift._tiling(lo, hi, per)})


things = []
for i, (y, lab) in enumerate(FLOORS):
    top = y + ROOM_H
    box('F%s_Floor' % lab, (-RX, y - 16.0, lift.FACE), (RX, y, RZ), FLOOR_TEX, 96.0)
    box('F%s_Ceiling' % lab, (-RX, top, 0.0), (RX, top + 16.0, RZ), CEIL_TEX, 68.0)
    box('F%s_Wall_S' % lab, (-RX - WALL, y - 16.0, RZ), (RX + WALL, top + 16.0, RZ + WALL), WALL_TEX, 128.0)
    box('F%s_Wall_W' % lab, (-RX - WALL, y - 16.0, -WALL), (-RX, top + 16.0, RZ), WALL_TEX, 128.0)
    box('F%s_Wall_E' % lab, (RX, y - 16.0, -WALL), (RX + WALL, top + 16.0, RZ), WALL_TEX, 128.0)
    # The wall the lift is in, either side of its core.
    for side, x0, x1 in (('W', -RX, -lift.WIDTH / 2.0), ('E', lift.WIDTH / 2.0, RX)):
        box('F%s_Wall_N%s' % (lab, side), (x0, y - 16.0, -WALL), (x1, top + 16.0, 0.0), WALL_TEX, 128.0)
    box('F%s_Wall_N_Over' % lab, (-lift.WIDTH / 2.0, 380.0 + 8.0 if i else top, -WALL),
        (lift.WIDTH / 2.0, top + 16.0, 0.0), WALL_TEX, 128.0)
    things.append(lift._thing(Light, 'F%s_Light' % lab, (0.0, top - 24.0, 180.0), radius=520.0,
                              intensity=1.0, colour=[255, 238, 210]))
    things.append(lift._thing(Light, 'F%s_Light_Doors' % lab, (0.0, top - 30.0, 60.0), radius=260.0,
                              intensity=0.6, colour=[255, 238, 210]))
# The lower lobby's over-door wall would sit in the core: drop it.
brushes[:] = [b for b in brushes if b['name'] != 'F1_Wall_N_Over']

brushes += lift.build(things, brushes, 0.0, 0.0, 0.0, FLOORS, 'Lift')

start = lift._thing(PlayerStart, 'PlayerStart_1', (0.0, 66.0, 200.0), angle=90.0, primary=True)
things.insert(0, start)

state = EditorState()
state.load_from_data({'brushes': brushes, 'things': things, 'mass_unit': 'kg'}, save_undo=False)
data = state.get_level_data()
data['created'] = '2026-12-10T00:00:00'
out_path.write_text(json.dumps(data, indent=1, allow_nan=False) + '\n', encoding='utf-8')
print('brushes', len(data['brushes']), 'things', len(data['things']), '->', out_path)
