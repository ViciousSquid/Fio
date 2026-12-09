"""Build maps/button_test.json: a locked door opened with a keypad code.

    python tools/make_button_test_map.py [OUT.json]

One room split by a wall with a locked door (``door``: only I/O opens it,
never the use key). Where the old red button was, beside the door on the
player's side, a keypad GUI (``Keypad``, the example
``assets/gui/keypad.fiogui``) has the code 1234 (its parameter ``code``).
Right of the door, a lock screen (``Lock_Screen``, ``lock_screen.fiogui``)
says LOCKED in red.

Entering 1234 and OK fires the keypad's ``OnCodeCorrect``: the door opens and
the lock screen turns green (UNLOCKED). A wrong code shows WRONG CODE and
nothing opens. That is all the wiring there is: the keypad checks the code
itself.

The room, door and light are the map as it was; the button plate and its
use trigger are gone.
"""
import copy
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.io_system import OutputConnection, add_connection  # noqa: E402
from engine import brush_geometry as bg  # noqa: E402
from engine import gui_surface as gs  # noqa: E402
from tests.helpers.worlds import box_brush  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else ROOT / 'maps' / 'button_test.json'

#: The map as it was (geometry, door, light, start); the button's two
#: brushes are left out.
BASE = {
    "version": 3,
    "brushes": [
        {"id": "585df701-c26e-457a-b20b-cb5e8220b14d", "pos": [-376.0, 192.0, 128.0],
         "size": [16.0, 512.0, 768.0], "operation": "add"},
        {"id": "0a2d9d08-5959-4a62-949b-981827f0068f", "pos": [376.0, 192.0, 128.0],
         "size": [16.0, 512.0, 768.0], "operation": "add"},
        {"id": "52a8619b-fa06-46cd-87bd-9d075d43903b", "pos": [0.0, -56.0, 128.0],
         "size": [736.0, 16.0, 768.0], "operation": "add"},
        {"id": "23116995-8a6f-4ef2-bd4d-0b04f6725d9a", "pos": [0.0, 440.0, 128.0],
         "size": [736.0, 16.0, 768.0], "operation": "add"},
        {"id": "6cc24f97-25e6-4d9d-af29-54fe1805cccb", "pos": [0.0, 192.0, -248.0],
         "size": [736.0, 480.0, 16.0], "operation": "add"},
        {"id": "b49be807-be6e-4391-8c63-3f0d9210e536", "pos": [0.0, 192.0, 504.0],
         "size": [736.0, 480.0, 16.0], "operation": "add"},
        {"id": "6e85acce-c841-44f7-b6ee-ebe50a720813", "pos": [-184.0, 192.0, 24.0],
         "size": [368.0, 480.0, 48.0]},
        {"id": "756eb89d-c604-495a-a910-4e66c81202c9", "pos": [312.0, 192.0, 24.0],
         "size": [112.0, 480.0, 48.0]},
        {"id": "6f96b622-d7c4-4cd5-bf5e-c3bec611dfa9", "name": "door",
         "pos": [128, 192, 24], "size": [256.0, 480.0, 32.0],
         "colour": [0.4196078431372549, 0.4196078431372549, 0.4196078431372549],
         "is_door": True, "door_direction": "up", "door_distance": 200.0,
         "door_lip": 8.0, "door_speed": 80.0, "door_locked": True},
    ],
    "things": [
        {"type": "light", "pos": [0.0, 208.0, 128.0],
         "properties": {"type": "light", "name": "Light_1",
                        "id": "e4af8f42-a0ed-485a-ada9-0307ad8c7f5f",
                        "colour": [255, 255, 255], "intensity": 1.0, "radius": 51024.0,
                        "state": "on", "show_radius": False, "casts_shadows": False,
                        "parent_mover": "", "parent_offset": [0.0, 0.0, 0.0]}},
        {"type": "playerstart", "pos": [-96, 32, 288],
         "properties": {"type": "playerstart", "name": "PlayerStart_1",
                        "id": "b6c2e83d-6c03-4306-8bf7-81c9ab1f8c00", "angle": 0.0}},
    ],
}

GUI_TEX = 'tools/gui.png'
PANEL_TEX = 'Metal_08-512x512.png'
WALL_FACE = 48.0          # the dividing wall's face on the player's side (z)
PANEL_DEPTH = 3.0
CODE = '1234'


def tex(name, **faces):
    out = {tag: name for tag in bg.FACE_TAGS}
    out.update(faces)
    return out


def panel(name, x0, x1, y0, y1, layout):
    """A thin GUI panel on the wall's face, its screen towards the player
    (+z: the 'north' face)."""
    brush = box_brush(name, ((x0 + x1) / 2, (y0 + y1) / 2, WALL_FACE + PANEL_DEPTH / 2),
                      (x1 - x0, y1 - y0, PANEL_DEPTH),
                      textures=tex(PANEL_TEX, north=GUI_TEX))
    gs.set_layout(brush, 'north', layout)
    return brush


keypad = gs.read_gui_file(str(ROOT / 'assets' / 'gui' / 'keypad.fiogui'))
keypad['params'] = dict(gs.params_of(keypad), code=CODE)
lock = gs.read_gui_file(str(ROOT / 'assets' / 'gui' / 'lock_screen.fiogui'))
lock['params'] = dict(gs.params_of(lock), title='SECURITY DOOR', zone='BUTTON TEST',
                      notice='RESTRICTED ACCESS')

# Floor top y -48. The keypad (3:4, like its 384 x 512 canvas) is where the
# button was, left of the door; the lock screen (4:3) right of it.
data = copy.deepcopy(BASE)
for brush in data['brushes']:
    brush['textures'] = tex('default.png')
for thing in data['things']:
    thing['io_connections'] = []
data['brushes'].append(panel('Keypad', -72.0, -24.0, -8.0, 56.0, keypad))
data['brushes'].append(panel('Lock_Screen', 280.0, 344.0, 8.0, 56.0, lock))

state = EditorState()
state.load_from_data(data, save_undo=False)
by_name = {b.get('name'): b for b in state.brushes if b.get('name')}


def wire(source, output, target, input_name, parameter=''):
    add_connection(by_name[source], OutputConnection(
        output_name=output, target_name=target, input_name=input_name,
        parameter=parameter, delay=0.0, target_id=by_name[target]['id']))


wire('Keypad', gs.CODE_CORRECT_OUTPUT, 'door', 'Open')
wire('Keypad', gs.CODE_CORRECT_OUTPUT, 'Lock_Screen', 'HideElement', 'Locked')
wire('Keypad', gs.CODE_CORRECT_OUTPUT, 'Lock_Screen', 'ShowElement', 'Unlocked')
wire('Keypad', gs.CODE_CORRECT_OUTPUT, 'Lock_Screen', 'SetGuiParam', 'notice=ACCESS GRANTED')

out = state.get_level_data()
out['created'] = '2026-12-09T00:00:00'
out_path.write_text(json.dumps(out, indent=4, allow_nan=False) + '\n', encoding='utf-8')
print('brushes', len(out['brushes']), 'things', len(out['things']), '->', out_path)
