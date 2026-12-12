"""Build a generated test fixture: one GUI panel that drives the world.

    python tools/make_gui_control_test_map.py [OUT.json]

When OUT is omitted, the fixture is written to the system temporary directory.

A room with a control panel (``Control_Panel``, a GUI face on a pillar in
front of the player). Each of its buttons fires an output on the panel brush,
wired with ordinary I/O connections -- nothing is special to GUIs:

=============  ========================  ==================================
Button         Output -> target          What it does
=============  ========================  ==================================
PORTALS        OnPortals -> Portal_A     Toggle: opens or closes the linked
                                         portals on the west and east walls
SPAWN          OnSpawn -> Spawner        Spawn: a Prop by the east wall (at
                                         most three; the button greys out)
FLIP GRAVITY   OnGravity -> Gravity_Zone FlipGravity: the zone beyond the
                                         door pulls up, then down again
DOOR           OnDoor -> door            Toggle: opens or closes the door
=============  ========================  ==================================

Its readouts read the world itself (engine.gui_bindings), no LogicState in
between: ``OPEN`` / ``CLOSED`` by ``{Portal_A.active}``, ``{Spawner.spawned}
/ {Spawner.max}``, ``{Gravity_Zone.gravity_direction}`` and ``{door.state}``.
"""
import json
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.io_system import OutputConnection, add_connection  # noqa: E402
from engine import brush_geometry as bg  # noqa: E402
from engine import gui_surface as gs  # noqa: E402
from tests.helpers.worlds import box_brush, stable_id  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else Path(tempfile.gettempdir()) / 'fio_gui_control_test.json'

GUI_TEX = 'tools/gui.png'
PANEL_TEX = 'Metal_08-512x512.png'
WALL_TEX = 'default.png'
FLOOR = -48.0                 # the floor's top
PILLAR_FACE = 144.0           # the pillar's face towards the player (z)


def tex(name, **faces):
    out = {tag: name for tag in bg.FACE_TAGS}
    out.update(faces)
    return out


def solid(name, pos, size, **props):
    return box_brush(name, pos, size, id=stable_id('gui_control/' + name),
                     textures=tex(WALL_TEX), **props)


def _layout():
    layout = gs.new_layout([512, 384])
    layout['background_colour'] = [16, 22, 30]
    add = layout['elements'].append
    add(gs.new_element('text', 'Title', [0, 0, 512, 52], text='CONTROL ROOM',
                       font='Fio UI Bold', size=30, strip=True,
                       colour=[230, 240, 250]))
    rows = (('Portals', 'PORTALS'), ('Spawn', 'SPAWN'),
            ('Gravity', 'FLIP GRAVITY'), ('Door', 'DOOR'))
    for row, (name, label) in enumerate(rows):
        y = 66 + row * 78
        extra = {'enabled_if': '!Spawner.full'} if name == 'Spawn' else {}
        add(gs.new_element('button', name, [16, y, 236, 64], text=label, size=24, **extra))
    status = dict(size=26, align='center', colour=[150, 230, 170])
    add(gs.new_element('text', 'Portals_Open', [264, 66, 232, 64], text='OPEN',
                       visible_if='Portal_A.active', **status))
    add(gs.new_element('text', 'Portals_Closed', [264, 66, 232, 64], text='CLOSED',
                       visible_if='!Portal_A.active',
                       **dict(status, colour=[240, 120, 110])))
    add(gs.new_element('text', 'Spawned', [264, 144, 232, 64],
                       text='{Spawner.spawned} / {Spawner.max}', **status))
    add(gs.new_element('text', 'Pull', [264, 222, 232, 64],
                       text='PULL {Gravity_Zone.gravity_direction}', **status))
    add(gs.new_element('text', 'Door_State', [264, 300, 232, 64],
                       text='{door.state}', **status))
    return layout


def build():
    brushes = [
        solid('Floor', (0, FLOOR - 8, 0), (1056, 16, 1056)),
        solid('Ceiling', (0, 448, 0), (1056, 16, 1056)),
        solid('West', (-520, 192, 0), (16, 496, 1056)),
        solid('East', (520, 192, 0), (16, 496, 1056)),
        solid('North', (0, 192, 520), (1056, 496, 16)),
        solid('South', (0, 192, -520), (1056, 496, 16)),
        # The dividing wall, the door in its middle.
        solid('Divider_West', (-288, 192, -128), (448, 480, 32)),
        solid('Divider_East', (288, 192, -128), (448, 480, 32)),
        solid('door', (0, 192, -128), (128, 480, 24), is_door=True,
              door_direction='up', door_distance=200.0, door_lip=8.0,
              door_speed=200.0),
        # The panel's pillar, and the panel on its face (north: +z).
        solid('Pillar', (0, 192, 128), (192, 480, 32)),
    ]
    panel = box_brush('Control_Panel', (0, 40, PILLAR_FACE + 1.5), (160, 120, 3),
                      id=stable_id('gui_control/Control_Panel'),
                      textures=tex(PANEL_TEX, north=GUI_TEX))
    gs.set_layout(panel, 'north', _layout())
    brushes.append(panel)
    zone = solid('Gravity_Zone', (0, 192, -320), (1024, 480, 352),
                 is_gravity_volume=True, gravity_direction='down',
                 gravity_strength=1.0, gravity_enabled=True,
                 gravity_blend_time=0.4)
    brushes.append(zone)

    def thing(kind, name, pos, **props):
        props = dict(type=kind, name=name, id=stable_id('gui_control/' + name), **props)
        return {'type': kind, 'pos': list(pos), 'properties': props,
                'io_connections': []}

    things = [
        thing('light', 'Light_1', (0, 300, 200), colour=[255, 255, 255],
              intensity=1.0, radius=4096.0, state='on'),
        thing('playerstart', 'PlayerStart_1', (0, 32, 400), angle=0.0),
        thing('portal', 'Portal_A', (-511, FLOOR + 96, 300), portal_target='Portal_B',
              width=128, height=192, rotation=[90, 0, 0], active=False,
              color=[120, 200, 255], show_rim=True),
        thing('portal', 'Portal_B', (511, FLOOR + 96, 300), portal_target='Portal_A',
              width=128, height=192, rotation=[-90, 0, 0], active=False,
              color=[255, 170, 90], show_rim=True),
        thing('logic_spawner', 'Spawner', (380, FLOOR + 16, 380), spawn_type='Prop',
              max_spawn=3, spawn_count=1, spawn_radius=32.0, target_node='',
              spawn_properties={}),
    ]
    return {'version': 5, 'brushes': brushes, 'things': things}


def wire(by_name, source, output, target, input_name, parameter=''):
    target_entity = by_name[target]
    target_id = (target_entity.get('id') if isinstance(target_entity, dict)
                 else target_entity.properties.get('id'))
    add_connection(by_name[source], OutputConnection(
        output_name=output, target_name=target, input_name=input_name,
        parameter=parameter, delay=0.0, target_id=target_id))


def main():
    state = EditorState()
    state.load_from_data(build(), save_undo=False)
    by_name = {b.get('name'): b for b in state.brushes if b.get('name')}
    by_name.update({t.properties.get('name'): t for t in state.things
                    if t.properties.get('name')})
    wire(by_name, 'Control_Panel', 'OnPortals', 'Portal_A', 'Toggle')
    wire(by_name, 'Control_Panel', 'OnSpawn', 'Spawner', 'Spawn')
    wire(by_name, 'Control_Panel', 'OnGravity', 'Gravity_Zone', 'FlipGravity')
    wire(by_name, 'Control_Panel', 'OnDoor', 'door', 'Toggle')
    out = state.get_level_data()
    out['created'] = '2026-12-09T00:00:00'
    out_path.write_text(json.dumps(out, indent=4, allow_nan=False) + '\n', encoding='utf-8')
    print('brushes', len(out['brushes']), 'things', len(out['things']), '->', out_path)


if __name__ == '__main__':
    main()
