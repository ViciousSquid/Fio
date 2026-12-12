"""Build a generated test fixture: GUIs on the screens of models.

    python tools/make_gui_screens_test_map.py [OUT.json]

When OUT is omitted, the fixture is written to the system temporary directory.

A room with four screen models in a row in front of the player, each a Prop
whose model has a ``tools/gui`` material (engine.gui_models; the models are
in assets/models):

==================  ========================  ================================
Prop                Model                     Its GUI
==================  ========================  ================================
Terminal            Retro_CRT_Monitor.obj     assets/gui/terminal_mail.fiogui:
                                              a green-screen mailbox
Status_Panel        Flat_Panel_Monitor.obj    The player's health, armour and
                                              position; LIGHTS toggles Lamp,
                                              KIOSK switches the kiosk's
                                              screen off and on (ToggleGui)
Spare_Monitor       Flat_Panel_Monitor.obj    None: dark in Play
Info_Kiosk          Info_Kiosk.obj            Portrait pages: WELCOME, HOURS,
                                              MAP (goto between them)
==================  ========================  ================================

The buttons fire outputs on the Props themselves, wired with ordinary I/O
(``Status_Panel.OnLights -> Lamp.Toggle``); a GUI input reaches a model's
screen as it reaches a brush face (``Status_Panel.OnKiosk ->
Info_Kiosk.ToggleGui``).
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
from engine import gui_models  # noqa: E402
from engine import gui_surface as gs  # noqa: E402
from engine.prop_entity import Prop  # noqa: E402
from tests.helpers.worlds import box_brush, stable_id  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else Path(tempfile.gettempdir()) / 'fio_gui_screens_test.json'

WALL_TEX = 'sci_fi_metal_wall_panel.jpg'
FLOOR_TEX = 'Tile_03-512x512.png'
CEIL_TEX = 'concrete02.png'
DESK_TEX = 'Metal_08-512x512.png'
DESK_TOP = 40.0                  # a desk's top; the floor is y = 0
ROW_Z = 120.0                    # where the screens stand (they face -z)
#: (Prop name, model, x, on a desk)
SCREENS = (
    ('Terminal', 'Retro_CRT_Monitor.obj', -330.0, True),
    ('Status_Panel', 'Flat_Panel_Monitor.obj', -110.0, True),
    ('Spare_Monitor', 'Flat_Panel_Monitor.obj', 110.0, True),
    ('Info_Kiosk', 'Info_Kiosk.obj', 330.0, False),
)


def tex(name, **faces):
    out = {tag: name for tag in bg.FACE_TAGS}
    out.update(faces)
    return out


def solid(name, pos, size, texture=WALL_TEX, **props):
    return box_brush(name, pos, size, id=stable_id('gui_screens/' + name),
                     textures=props.pop('textures', None) or tex(texture), **props)


def status_layout():
    """The flat panel: the player and the room, two buttons."""
    layout = gs.new_layout([640, 360])
    layout['background_colour'] = [12, 18, 28]
    add = layout['elements'].append
    add(gs.new_element('text', 'Title', [0, 0, 640, 56], text='FACILITY STATUS',
                       font='Fio UI Bold', size=32, strip=True, colour=[230, 240, 250]))
    value = dict(size=26, align='left', colour=[150, 230, 170])
    add(gs.new_element('text', 'Health', [24, 72, 360, 44],
                       text='HEALTH  {player.health} / {player.max_health}', **value))
    add(gs.new_element('text', 'Armor', [24, 120, 360, 44],
                       text='ARMOUR  {player.armor}', **value))
    add(gs.new_element('text', 'Where', [24, 168, 360, 44],
                       text='X {player.x}   Z {player.z}', **value))
    add(gs.new_element('text', 'Lamp_State', [24, 216, 360, 44],
                       text='LAMP  {Lamp.state}', **value))
    # The kiosk's screen, read from the kiosk itself: one line or the other.
    add(gs.new_element('text', 'Kiosk_On', [24, 264, 360, 44], text='KIOSK  ON',
                       visible_if='Info_Kiosk.gui_on', **value))
    add(gs.new_element('text', 'Kiosk_Off', [24, 264, 360, 44], text='KIOSK  OFF',
                       visible_if='!Info_Kiosk.gui_on',
                       **dict(value, colour=[240, 120, 110])))
    add(gs.new_element('button', 'Lights', [408, 84, 208, 96], text='LIGHTS', size=28))
    add(gs.new_element('button', 'Kiosk', [408, 204, 208, 96], text='KIOSK', size=28))
    return layout


def kiosk_layout():
    """The kiosk: a portrait screen of three pages."""
    layout = gs.new_layout([360, 640])
    layout['background_colour'] = [8, 14, 24]
    layout['pages'] = ['Welcome', 'Hours', 'Map']
    layout['page'] = 'Welcome'
    add = layout['elements'].append
    add(gs.new_element('text', 'Header', [0, 0, 360, 72], text='INFORMATION',
                       font='Fio UI Bold', size=34, strip=True, colour=[240, 245, 255]))
    body = dict(size=30, align='center', colour=[200, 220, 240])
    add(gs.new_element('text', 'Welcome_Text', [20, 96, 320, 220], page='Welcome',
                       text='WELCOME\n\nTouch a button\nfor more.', **body))
    add(gs.new_element('button', 'Show_Hours', [40, 340, 280, 84], page='Welcome',
                       text='OPENING HOURS', size=28, goto='Hours'))
    add(gs.new_element('button', 'Show_Map', [40, 444, 280, 84], page='Welcome',
                       text='SITE MAP', size=28, goto='Map'))
    add(gs.new_element('text', 'Hours_Text', [20, 96, 320, 380], page='Hours',
                       text='OPENING HOURS\n\nMON - FRI\n08:00 - 18:00\n\nSAT\n10:00 - 14:00',
                       **body))
    add(gs.new_element('text', 'Map_Text', [20, 96, 320, 380], page='Map',
                       text='SITE MAP\n\nA  RECEPTION\nB  TERMINALS\nC  LIFTS', **body))
    for page in ('Hours', 'Map'):
        add(gs.new_element('button', page + '_Back', [40, 520, 280, 84], page=page,
                           text='< BACK', size=28, goto='Welcome'))
    return layout


def build():
    brushes = [
        solid('Floor', (0, -8, 0), (1056, 16, 1056), textures=tex(CEIL_TEX, top=FLOOR_TEX)),
        solid('Ceiling', (0, 264, 0), (1056, 16, 1056), CEIL_TEX),
        solid('West', (-520, 128, 0), (16, 256, 1056)),
        solid('East', (520, 128, 0), (16, 256, 1056)),
        solid('North', (0, 128, 520), (1056, 256, 16)),
        solid('South', (0, 128, -520), (1056, 256, 16)),
    ]
    for name, _model, x, desk in SCREENS:
        if desk:
            brushes.append(solid('Desk_' + name, (x, DESK_TOP / 2, ROW_Z + 10.0),
                                 (120.0, DESK_TOP, 64.0), DESK_TEX))

    def thing(kind, name, pos, **props):
        props = dict(type=kind, name=name, id=stable_id('gui_screens/' + name), **props)
        return {'type': kind, 'pos': list(pos), 'properties': props, 'io_connections': []}

    things = [
        thing('light', 'Light_1', (0, 220, -100), colour=[255, 255, 255],
              intensity=1.0, radius=2048.0, state='on'),
        thing('light', 'Lamp', (0, 160, 60), colour=[255, 170, 90],
              intensity=1.2, radius=600.0, state='on'),
        thing('playerstart', 'PlayerStart_1', (0, 52, -120), angle=270.0),
    ]
    for name, model, x, desk in SCREENS:
        prop = Prop.for_model(model, pos=[x, DESK_TOP if desk else 0.0, ROW_Z])
        props = dict(prop.properties)
        props.update(name=name, id=stable_id('gui_screens/' + name),
                     rotation=[0.0, 180.0, 0.0])          # facing the player (-z)
        things.append({'type': props.get('type', 'prop'), 'pos': list(prop.pos),
                       'properties': props, 'io_connections': []})
    return {'version': 5, 'brushes': brushes, 'things': things}


def wire(by_name, source, output, target, input_name, parameter=''):
    target_id = by_name[target].properties.get('id')
    add_connection(by_name[source], OutputConnection(
        output_name=output, target_name=target, input_name=input_name,
        parameter=parameter, delay=0.0, target_id=target_id))


def main():
    state = EditorState()
    state.load_from_data(build(), save_undo=False)
    by_name = {t.properties.get('name'): t for t in state.things if t.properties.get('name')}
    terminal = gs.read_gui_file(str(ROOT / 'assets' / 'gui' / 'terminal_mail.fiogui'))
    # The CRT has its own bezel: the terminal GUI draws none inside it.
    gs.set_layout(by_name['Terminal'], 'screen', gui_models.for_model_screen(terminal))
    gs.set_layout(by_name['Status_Panel'], 'screen', status_layout())
    gs.set_layout(by_name['Info_Kiosk'], 'screen', kiosk_layout())
    # Spare_Monitor keeps no GUI: its screen is dark in Play.
    wire(by_name, 'Status_Panel', 'OnLights', 'Lamp', 'Toggle')
    wire(by_name, 'Status_Panel', 'OnKiosk', 'Info_Kiosk', 'ToggleGui')
    out = state.get_level_data()
    out['created'] = '2026-12-09T00:00:00'
    out_path.write_text(json.dumps(out, indent=4, allow_nan=False) + '\n', encoding='utf-8')
    print('brushes', len(out['brushes']), 'things', len(out['things']), '->', out_path)


if __name__ == '__main__':
    main()
