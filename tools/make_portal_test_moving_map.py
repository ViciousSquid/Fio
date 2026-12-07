"""Build maps/portal_test_moving.json: a portal carried by a rotating brush.

    python tools/make_portal_test_moving_map.py

A lit 2048 x 2048 room. In its middle a turntable (a func_rotating mover,
20 deg/s about the vertical) carries Portal_Moving, standing on the disc at
its centre and parented to it (``parent_mover``), so the portal turns in
place with the disc. Its partner, Portal_Fixed, is on the west wall and
never moves. The player starts south of the turntable, facing it.

Walk into the moving portal's orange front as it comes round to face you and
you come out of the blue fixed one; walk into the fixed one and you come out
of the moving one, wherever it faces then. Its back is not a way in. Four
pillars and a step give the views through the portals something to show.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Light, PlayerStart, Portal  # noqa: E402
from engine.brush_placement import export_world_level  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

HALF, HEIGHT, WALL = 1024.0, 512.0, 32.0
OUTER = 2 * HALF + 2 * WALL

brushes = [
    box_brush("Floor", (0, -WALL / 2, 0), (OUTER, WALL, OUTER)),
    box_brush("Ceiling", (0, HEIGHT + WALL / 2, 0), (OUTER, WALL, OUTER)),
    box_brush("Wall_N", (0, HEIGHT / 2, HALF + WALL / 2), (OUTER, HEIGHT, WALL)),
    box_brush("Wall_S", (0, HEIGHT / 2, -HALF - WALL / 2), (OUTER, HEIGHT, WALL)),
    box_brush("Wall_E", (HALF + WALL / 2, HEIGHT / 2, 0), (WALL, HEIGHT, 2 * HALF)),
    box_brush("Wall_W", (-HALF - WALL / 2, HEIGHT / 2, 0), (WALL, HEIGHT, 2 * HALF)),
    box_brush("Pillar_NE", (600, 128, 600), (64, 256, 64)),
    box_brush("Pillar_NW", (-600, 128, 600), (64, 256, 64)),
    box_brush("Pillar_SE", (600, 128, -600), (64, 256, 64)),
    box_brush("Pillar_SW", (-600, 128, -600), (64, 256, 64)),
    box_brush("Step_W", (-760, 24, -300), (192, 48, 192)),
    # 16 high: the player steps up onto it.
    box_brush("Turntable", (0, 8, 0), (448, 16, 448), is_mover=True,
              start_on=True, rotate=True, rot_axis=[0, 1, 0], speed=20.0,
              distance=0.0),
]
for brush in brushes:
    brush["textures"] = {face: "default.png" for face in
                         ("north", "south", "east", "west", "top", "down")}

things = [
    make_thing(PlayerStart, "PlayerStart_1", (0, 50, -720), angle=270),
    # On the disc at its centre, first facing the player (yaw 180, -z).
    make_thing(Portal, "Portal_Moving", (0, 16 + 128, 0),
               portal_target="Portal_Fixed", width=192, height=256,
               rotation=[180, 0, 0], angle=180, color=[255, 160, 40],
               show_rim=True, parent_mover="Turntable"),
    # On the west wall, facing into the room (yaw 90, +x).
    make_thing(Portal, "Portal_Fixed", (-HALF + 8, 128, 300),
               portal_target="Portal_Moving", width=192, height=256,
               rotation=[90, 0, 0], angle=90, color=[60, 160, 255],
               show_rim=True),
]
for name, pos in (("Light_Centre", (0, 420, 0)),
                  ("Light_NE", (700, 420, 700)), ("Light_NW", (-700, 420, 700)),
                  ("Light_SE", (700, 420, -700)), ("Light_SW", (-700, 420, -700))):
    things.append(make_thing(Light, name, pos, radius=1024, intensity=1.2,
                             casts_shadows=False))

state = EditorState()
state.load_from_data({'brushes': [dict(b) for b in brushes],
                      'things': [t.to_dict() for t in things],
                      'mass_unit': 'kg'}, save_undo=False)
data = export_world_level(state.get_level_data())
data.pop('created', None)
with open(ROOT / 'maps' / 'portal_test_moving.json', 'w', encoding='utf-8') as f:
    json.dump(data, f, indent=4)
    f.write('\n')
print('brushes', len(data['brushes']), 'things', [t['properties'].get('name') for t in data['things']])
