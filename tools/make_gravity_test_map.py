"""Build maps/gravity_test.json: buttons on every wall turn the gravity.

    python tools/make_gravity_test_map.py [OUT.json]

A normal-gravity hall (south) opens through a doorway into a 768-unit cube
chamber filled by one gravity volume, "GravityChamber", which starts with
gravity UP: the chamber's props and crates rest on its ceiling.

* Hall console (outside the volume, so you watch from normal gravity):
  DOWN, UP, ZERO-G and ON/OFF buttons on the hall's north wall.
* Inside: one button low on each wall (north/east/south/west): pressing it
  makes that wall the floor. Buttons on the floor and ceiling, 64 units out
  from the north wall, set DOWN and UP: reachable from the north wall.
* Portal_Hall (hall west wall) -> Portal_Chamber (chamber west wall, up by
  the ceiling, rolled 180): you come out upside down, onto the ceiling.
* Static blocks on every surface, physics crates and drums inside, and one
  of each in the hall (unaffected). A walking and a flying monster inside,
  non-hostile so you can watch them.

--no-volume leaves the volume brush out (to compare the same room with
the world's gravity).
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Light, Monster, PlayerStart, Portal  # noqa: E402
from engine.prop_entity import prop_physics as PropPhysics  # noqa: E402
from engine.brush_placement import export_world_level  # noqa: E402
from tests.helpers.worlds import box_brush, make_thing  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else ROOT / 'maps' / 'gravity_test.json'
with_volume = '--no-volume' not in sys.argv

R, H, T = 384.0, 768.0, 32.0          # chamber half width, height, wall
HALL_Z0, HALL_Z1, HALL_H = -1024.0, -R - T, 320.0
DOOR_W, DOOR_H = 192.0, 256.0

TEXTURE = {f: "default.png" for f in ("north", "south", "east", "west", "top", "down")}
brushes = []


def solid(name, pos, size, **kw):
    b = box_brush(name, pos, size, **kw)
    b["textures"] = dict(TEXTURE)
    brushes.append(b)
    return b


# --- Chamber shell -------------------------------------------------------
solid("Ch_Floor", (0, -T / 2, 0), (2 * R + 2 * T, T, 2 * R + 2 * T))
solid("Ch_Ceiling", (0, H + T / 2, 0), (2 * R + 2 * T, T, 2 * R + 2 * T))
solid("Ch_North", (0, H / 2, R + T / 2), (2 * R + 2 * T, H, T))
solid("Ch_East", (R + T / 2, H / 2, 0), (T, H, 2 * R))
solid("Ch_West", (-R - T / 2, H / 2, 0), (T, H, 2 * R))
side = (R + T - DOOR_W / 2)
solid("Ch_South_L", (-(DOOR_W / 2 + side / 2), H / 2, -R - T / 2), (side, H, T))
solid("Ch_South_R", ((DOOR_W / 2 + side / 2), H / 2, -R - T / 2), (side, H, T))
solid("Ch_South_Top", (0, DOOR_H + (H - DOOR_H) / 2, -R - T / 2), (DOOR_W, H - DOOR_H, T))

# --- Hall shell ----------------------------------------------------------
hall_d = HALL_Z1 - HALL_Z0
hall_cz = (HALL_Z0 + HALL_Z1) / 2
solid("Hall_Floor", (0, -T / 2, hall_cz), (2 * R + 2 * T, T, hall_d))
solid("Hall_Ceiling", (0, HALL_H + T / 2, hall_cz), (2 * R + 2 * T, T, hall_d))
solid("Hall_East", (R + T / 2, HALL_H / 2, hall_cz), (T, HALL_H, hall_d))
solid("Hall_West", (-R - T / 2, HALL_H / 2, hall_cz), (T, HALL_H, hall_d))
solid("Hall_South", (0, HALL_H / 2, HALL_Z0 - T / 2), (2 * R + 2 * T, HALL_H, T))

# --- Something to stand on, on every surface of the chamber ----------------
solid("Block_Floor", (-200, 48, 150), (128, 96, 128))
solid("Block_Ceiling", (200, H - 48, -150), (128, 96, 128))
solid("Ledge_North", (180, 300, R - 32), (192, 32, 64))
solid("Shelf_East", (R - 32, 520, 160), (64, 32, 192))
solid("Block_West", (-R + 48, 220, -200), (96, 128, 128))

# --- Buttons --------------------------------------------------------------
COLOURS = {
    "down": (0.95, 0.95, 0.95), "up": (0.95, 0.85, 0.1), "north": (0.85, 0.1, 0.1),
    "south": (0.15, 0.35, 0.95), "east": (0.15, 0.75, 0.2), "west": (0.6, 0.2, 0.8),
    "zero": (0.1, 0.85, 0.85), "toggle": (0.94, 0.5, 0.0),
}


def button(name, pos, plate, action, input_name, parameter=""):
    """A coloured plate plus a use-trigger around it, as maps/button_test.json,
    usable again and again (a "Once" trigger would stop after one press). A
    direction button also sets the strength back to 1, so the room recovers
    from ZERO-G (SetGravity alone keeps the strength)."""
    solid(name + "_Plate", pos, plate, colour=list(COLOURS[action]))
    trig = box_brush(name, pos, tuple(max(12.0, s + 8.0) for s in plate),
                     is_trigger=True, trigger_type="Multiple", trigger_activation="use",
                     use_label=name.replace("_", " "))
    trig["textures"] = dict(TEXTURE)
    inputs = [(input_name, parameter)]
    if input_name == "SetGravity":
        inputs.append(("SetStrength", "1"))
    trig["io_connections"] = [{"output": "OnTrigger", "target": "GravityChamber",
                               "input": inp, "parameter": param,
                               "delay": 0.0, "fire_once": False}
                              for inp, param in inputs]
    brushes.append(trig)


WALL_PLATE = 6.0
# Low on each chamber wall: that wall becomes the floor.
button("Btn_North", (0, 64, R - WALL_PLATE / 2), (32, 32, WALL_PLATE), "north", "SetGravity", "north")
button("Btn_East", (R - WALL_PLATE / 2, 64, 0), (WALL_PLATE, 32, 32), "east", "SetGravity", "east")
button("Btn_West", (-R + WALL_PLATE / 2, 64, 120), (WALL_PLATE, 32, 32), "west", "SetGravity", "west")
button("Btn_South", (-(DOOR_W / 2 + 96), 64, -R + WALL_PLATE / 2), (32, 32, WALL_PLATE), "south", "SetGravity", "south")
# Floor and ceiling, 64 out from the north wall: reachable standing on it.
button("Btn_Floor_Down", (0, WALL_PLATE / 2, R - 64), (32, WALL_PLATE, 32), "down", "SetGravity", "down")
button("Btn_Ceiling_Up", (0, H - WALL_PLATE / 2, R - 64), (32, WALL_PLATE, 32), "up", "SetGravity", "up")
# Hall console, on the hall side of the chamber's south wall.
cz = -R - T - WALL_PLATE / 2
for i, (label, action, inp, param) in enumerate((
        ("Console_Down", "down", "SetGravity", "down"),
        ("Console_Up", "up", "SetGravity", "up"),
        ("Console_ZeroG", "zero", "SetStrength", "0"),
        ("Console_OnOff", "toggle", "Toggle", ""))):
    x = -R + 64 + i * 56
    button(label, (x, 72, cz), (32, 32, WALL_PLATE), action, inp, param)

# --- Physics crates (brushes) and drums (props) ---------------------------
PHYS = dict(is_physics=True, physics_density=1.0, physics_collision="mesh",
            physics_solid=True, physics_gravity=True, physics_friction=0.55,
            physics_bounciness=0.0, physics_linear_damping=0.08,
            physics_angular_damping=0.12, physics_rolls=False, physics_topples=True)
for i, (pos, size) in enumerate((((120, 32, 60), (64, 64, 64)),
                                 ((-60, 24, -160), (48, 48, 48)),
                                 ((220, 40, 220), (96, 80, 72)),
                                 ((-240, 32, -40), (64, 64, 64)))):
    solid("Crate_%d" % (i + 1), pos, size, **PHYS)
solid("Crate_Hall", (220, 32, -800), (64, 64, 64), **PHYS)

# --- The gravity volume ----------------------------------------------------
if with_volume:
    vol = box_brush("GravityChamber", (0, H / 2, 0), (2 * R, H, 2 * R),
                    is_gravity_volume=True, gravity_direction="up",
                    gravity_strength=1.0, gravity_enabled=True,
                    gravity_blend_time=0.6)
    vol["textures"] = dict(TEXTURE)
    brushes.append(vol)

things = [
    make_thing(PlayerStart, "PlayerStart_1", (0, 50, -900), angle=270),
    make_thing(Portal, "Portal_Hall", (-R + 8, 128, -720), portal_target="Portal_Chamber",
               width=128, height=224, rotation=[90, 0, 0], angle=90, show_rim=True),
    # Rolled 180: what comes out of it comes out upside down.
    make_thing(Portal, "Portal_Chamber", (-R + 8, H - 120, -120), portal_target="Portal_Hall",
               width=128, height=224, rotation=[90, 0, 180], angle=90, show_rim=True),
]
for i, pos in enumerate(((60, 40, 200), (-150, 40, 60), (260, 40, -120))):
    things.append(make_thing(PropPhysics, "Drum_%d" % (i + 1), pos,
                             model_path="assets/models/Oil_Drum.obj", explosive=False))
things.append(make_thing(PropPhysics, "Drum_Hall", (-220, 40, -800),
                         model_path="assets/models/Oil_Drum.obj", explosive=False))
things.append(make_thing(Monster, "Walker", (-120, 96, 260), monster_type="human",
                         non_hostile=True, patrol=False, awake=True,
                         sprite_width=128, sprite_height=192))
things.append(make_thing(Monster, "Flyer", (150, 380, 0), monster_type="flying",
                         non_hostile=True, patrol=False, awake=True,
                         sprite_width=160, sprite_height=160))
for name, pos, radius in (("Light_Ch_Low", (0, 200, 0), 900), ("Light_Ch_High", (0, 600, 0), 900),
                          ("Light_Ch_N", (0, 384, 300), 700), ("Light_Hall", (0, 260, -720), 900)):
    things.append(make_thing(Light, name, pos, radius=radius, intensity=1.2,
                             casts_shadows=False))

state = EditorState()
state.load_from_data({'brushes': [dict(b) for b in brushes],
                      'things': [t.to_dict() for t in things],
                      'mass_unit': 'kg'}, save_undo=False)
data = export_world_level(state.get_level_data())
data.pop('created', None)
out_path.write_text(json.dumps(data, indent=4) + '\n', encoding='utf-8')
print('brushes', len(data['brushes']), 'things', len(data['things']))
