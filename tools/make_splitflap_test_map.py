"""Build maps/splitflap_test.json: a departures hall with a split-flap board.

    python tools/make_splitflap_test_map.py [OUT.json]

A hall with a great split-flap board (``Board``, a GUI face holding one
``flapboard`` element, ``Flaps``: 7 rows of 32) on an oak-slatted wall. It
starts blank; a second and a half in, a timer sends it the morning's
departures and the whole board clatters round to them.

The desk by the player has a GUI list, ``Schedules``, with an output per
row: each row sends the board a different text with ``SetGuiText
Flaps,<text>`` (rows split by ``|``). Any I/O can do the same, at any time:
a trigger, a timer, a plugin.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from editor.editor_state import EditorState  # noqa: E402
from editor.io_system import OutputConnection, add_connection  # noqa: E402
from engine import brush_geometry as bg  # noqa: E402
from engine import gui_surface as gs  # noqa: E402
from tests.helpers.worlds import box_brush, stable_id  # noqa: E402

args = [a for a in sys.argv[1:] if not a.startswith('--')]
out_path = Path(args[0]) if args else ROOT / 'maps' / 'splitflap_test.json'

GUI_TEX = 'tools/gui.png'
WALL_TEX = 'concrete02.png'
FLOOR_TEX = 'Tile_03-512x512.png'
SLATS_TEX = 'oak_slats.png'
FRAME_TEX = 'black.jpeg'
DESK_TEX = 'Metal_08-512x512.png'

ROWS, COLS = 7, 32
BOARD_W, BOARD_H = 1400.0, 525.0          # world units (the player is 100 tall)
BOARD_Y = 140.0 + BOARD_H / 2.0           # its middle
WALL_Z = -600.0                            # the board's wall (its face, +z side)
CANVAS = [1600, 600]
MARGIN = 24
HEADER = 74


def tex(name, **faces):
    out = {tag: name for tag in bg.FACE_TAGS}
    out.update(faces)
    return out


#: World units one repeat of each texture covers.
TILE = {WALL_TEX: 256.0, FLOOR_TEX: 256.0, SLATS_TEX: 144.0, FRAME_TEX: 64.0,
        DESK_TEX: 128.0}


def tiling(size, unit):
    """Each face's ``uv_scale``: repeats of a texture *unit* units across."""
    x, y, z = size
    across = {'north': (x, y), 'south': (x, y), 'east': (z, y), 'west': (z, y),
              'top': (x, z), 'down': (x, z), 'bottom': (x, z)}
    return {tag: [max(1.0, a / unit), max(1.0, b / unit)] for tag, (a, b) in across.items()
            if tag in bg.FACE_TAGS}


def solid(name, pos, size, texture=WALL_TEX, **props):
    return box_brush(name, pos, size, id=stable_id('splitflap/' + name),
                     textures=tex(texture), uv_scale=tiling(size, TILE[texture]), **props)


def line(time, destination, gate, remark):
    """One row of the board: TIME DESTINATION GATE REMARKS in their columns."""
    return f'{time:<5} {destination[:13]:<13} {gate[:3]:<3} {remark[:8]:<8}'


SCHEDULES = {
    'Morning': [line('06:40', 'LONDON', 'A12', 'BOARDING'),
                line('06:55', 'AMSTERDAM', 'B04', 'ON TIME'),
                line('07:10', 'PARIS CDG', 'A07', 'ON TIME'),
                line('07:25', 'NEW YORK JFK', 'C21', 'DELAYED'),
                line('07:40', 'TOKYO HANEDA', 'C30', 'ON TIME'),
                line('08:05', 'REYKJAVIK', 'B11', 'GATE 9'),
                line('08:20', 'BUENOS AIRES', 'D02', 'ON TIME')],
    'Evening': [line('18:15', 'ROME', 'A03', 'FINAL'),
                line('18:30', 'ISTANBUL', 'B16', 'BOARDING'),
                line('18:45', 'DUBAI', 'C08', 'ON TIME'),
                line('19:05', 'SINGAPORE', 'C12', 'ON TIME'),
                line('19:20', 'SAN FRANCISCO', 'D07', 'DELAYED'),
                line('19:50', 'CAIRO', 'B02', 'ON TIME'),
                line('20:10', 'HELSINKI', 'A09', 'CANCELED')],
    'Arrivals': [line('09:02', 'MADRID', 'A01', 'LANDED'),
                 line('09:14', 'LISBON', 'A06', 'LANDED'),
                 line('09:30', 'OSLO', 'B10', 'EXPECTED'),
                 line('09:45', 'VIENNA', 'B03', 'EXPECTED'),
                 line('10:05', 'MONTREAL', 'C19', 'DELAYED'),
                 line('10:20', 'SYDNEY', 'D11', 'EXPECTED'),
                 line('10:35', 'NAIROBI', 'D05', 'EXPECTED')],
    'Delayed': [line(t, d, g, 'DELAYED') for t, d, g in
                (('06:40', 'LONDON', 'A12'), ('06:55', 'AMSTERDAM', 'B04'),
                 ('07:10', 'PARIS CDG', 'A07'), ('07:25', 'NEW YORK JFK', 'C21'),
                 ('07:40', 'TOKYO HANEDA', 'C30'), ('08:05', 'REYKJAVIK', 'B11'),
                 ('08:20', 'BUENOS AIRES', 'D02'))],
    'Welcome': ['', '        WELCOME TO', '', '     FIO  INTERNATIONAL', '',
                '     HAVE A SAFE JOURNEY', ''],
    'Clear': [''] * ROWS,
}

#: The desk's rows: label, schedule.
DESK_ROWS = (('Morning departures', 'Morning'), ('Evening departures', 'Evening'),
             ('Arrivals', 'Arrivals'), ('All delayed', 'Delayed'),
             ('Welcome', 'Welcome'), ('Clear the board', 'Clear'))


def board_text(name):
    return '|'.join(SCHEDULES[name])


def column_x(col):
    return MARGIN + col * (CANVAS[0] - 2 * MARGIN) / COLS


def _board_layout():
    layout = gs.new_layout(list(CANVAS))
    layout['background_colour'] = [12, 12, 13]
    layout['cursor'] = False
    add = layout['elements'].append
    caption = dict(font='Fio UI Bold', size=30, align='left', colour=[236, 190, 60])
    for name, col, text in (('Time', 0, 'TIME'), ('Destination', 6, 'DESTINATION'),
                            ('Gate', 20, 'GATE'), ('Remarks', 24, 'REMARKS')):
        add(gs.new_element('text', name, [column_x(col) + 4, 16, 400, HEADER - 26],
                           text=text, **caption))
    add(gs.new_element('flapboard', 'Flaps',
                       [MARGIN, HEADER, CANVAS[0] - 2 * MARGIN, CANVAS[1] - HEADER - MARGIN],
                       text='', rows=ROWS, cols=COLS))
    return layout


def _sign_layout():
    layout = gs.new_layout([840, 128])
    layout['background_colour'] = [12, 12, 13]
    layout['cursor'] = False
    layout['elements'].append(gs.new_element(
        'text', 'Departures', [0, 0, 840, 128], text='DEPARTURES',
        font='Fio UI Bold', size=84, colour=[245, 245, 240]))
    return layout


def _desk_layout():
    layout = gs.new_layout([480, 400])
    layout['background_colour'] = [18, 22, 28]
    add = layout['elements'].append
    add(gs.new_element('text', 'Title', [0, 0, 480, 56], text='BOARD CONTROL',
                       font='Fio UI Bold', size=28, strip=True, colour=[236, 190, 60]))
    add(gs.new_element('list', 'Schedules', [16, 70, 448, 314],
                       items=[label for label, _ in DESK_ROWS], size=26,
                       row_outputs=True))
    return layout


def oak_slats(path):
    """An oak-slatted wall, 512 x 512: four slats with dark gaps."""
    import numpy as np
    from PIL import Image, ImageFilter
    rng = np.random.default_rng(7)
    w = h = 512
    y = np.arange(h)[:, None]
    image = np.zeros((h, w, 3))
    slat = w // 4
    for i in range(4):
        tone = rng.uniform(0.88, 1.08)
        x = np.arange(slat)[None, :]
        grain = (np.sin((x * 0.9 + rng.uniform(0, 40)) * 0.35
                        + np.sin(y * 0.021 + rng.uniform(0, 6)) * 3.0) * 0.5 + 0.5)
        streak = rng.normal(0, 1, (1, slat)).repeat(h, 0)
        streak = np.asarray(Image.fromarray(((streak * 20 + 128).clip(0, 255)).astype('uint8'))
                            .filter(ImageFilter.GaussianBlur(1.2)), float) / 255.0
        base = np.array([0.66, 0.43, 0.24]) * tone
        col = base[None, None, :] * (0.82 + 0.16 * grain[..., None] + 0.25 * (streak[..., None] - 0.5))
        gap = 18
        col[:, :gap] *= np.linspace(0.08, 0.35, gap)[None, :, None]
        col[:, gap:gap + 3] *= 1.12
        image[:, i * slat:(i + 1) * slat] = col
    Image.fromarray((image.clip(0, 1) * 255).astype('uint8')).save(path)


def build():
    half_w, half_d, height = 1000.0, 800.0, 960.0
    board_z = WALL_Z + 8.0
    brushes = [
        solid('Floor', (0, -8, 0), (2 * half_w, 16, 2 * half_d), FLOOR_TEX),
        solid('Ceiling', (0, height + 8, 0), (2 * half_w, 16, 2 * half_d)),
        solid('West', (-half_w - 8, height / 2, 0), (16, height, 2 * half_d)),
        solid('East', (half_w + 8, height / 2, 0), (16, height, 2 * half_d)),
        solid('North', (0, height / 2, half_d + 8), (2 * half_w, height, 16)),
        # The board's wall: oak slats.
        solid('Slat_Wall', (0, height / 2, WALL_Z - 8), (2 * half_w, height, 16), SLATS_TEX),
        solid('Back_Wall', (0, height / 2, -half_d - 8), (2 * half_w, height, 16)),
        # Its frame: a black case standing proud of the board's face.
        solid('Frame_Top', (0, BOARD_Y + BOARD_H / 2 + 6, board_z + 2), (BOARD_W + 24, 12, 20), FRAME_TEX),
        solid('Frame_Bottom', (0, BOARD_Y - BOARD_H / 2 - 6, board_z + 2), (BOARD_W + 24, 12, 20), FRAME_TEX),
        solid('Frame_West', (-BOARD_W / 2 - 6, BOARD_Y, board_z + 2), (12, BOARD_H, 20), FRAME_TEX),
        solid('Frame_East', (BOARD_W / 2 + 6, BOARD_Y, board_z + 2), (12, BOARD_H, 20), FRAME_TEX),
        # The desk.
        solid('Desk', (560, 50, 200), (240, 100, 70), DESK_TEX),
    ]
    board = box_brush('Board', (0, BOARD_Y, board_z), (BOARD_W, BOARD_H, 16),
                      id=stable_id('splitflap/Board'),
                      textures=tex(FRAME_TEX, north=GUI_TEX))
    gs.set_layout(board, 'north', _board_layout())
    brushes.append(board)
    sign = box_brush('Sign', (0, BOARD_Y + BOARD_H / 2 + 74, board_z), (560, 85.33, 16),
                     id=stable_id('splitflap/Sign'), textures=tex(FRAME_TEX, north=GUI_TEX))
    gs.set_layout(sign, 'north', _sign_layout())
    brushes.append(sign)
    desk = box_brush('Desk_Panel', (560, 160, 236.5), (144, 120, 3),
                     id=stable_id('splitflap/Desk_Panel'),
                     textures=tex(DESK_TEX, north=GUI_TEX))
    gs.set_layout(desk, 'north', _desk_layout())
    brushes.append(desk)

    def thing(kind, name, pos, **props):
        props = dict(type=kind, name=name, id=stable_id('splitflap/' + name), **props)
        return {'type': kind, 'pos': list(pos), 'properties': props, 'io_connections': []}

    things = [
        thing('light', 'Light_Hall', (0, 800, 200), colour=[255, 244, 228],
              intensity=1.1, radius=2600.0, state='on'),
        thing('light', 'Light_Board', (0, 700, -380), colour=[255, 236, 210],
              intensity=0.9, radius=900.0, state='on'),
        thing('playerstart', 'PlayerStart_1', (0, 60, 320), angle=90.0),
        thing('logic_timer', 'Start_Timer', (-200, 40, 400), interval=1.5,
              timer_enabled=True, start_on=True, one_shot=True),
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
    slats = ROOT / 'assets' / 'textures' / SLATS_TEX
    if not slats.exists():
        oak_slats(slats)
    state = EditorState()
    state.load_from_data(build(), save_undo=False)
    by_name = {b.get('name'): b for b in state.brushes if b.get('name')}
    by_name.update({t.properties.get('name'): t for t in state.things
                    if t.properties.get('name')})
    wire(by_name, 'Start_Timer', 'OnTimer', 'Board', 'SetGuiText', 'Flaps,' + board_text('Morning'))
    desk_list = gs.find_element(gs.layout_for(by_name['Desk_Panel'], 'north'), 'Schedules')
    for (_row, output, _text), (_label, schedule) in zip(gs.row_outputs(desk_list), DESK_ROWS):
        wire(by_name, 'Desk_Panel', output, 'Board', 'SetGuiText', 'Flaps,' + board_text(schedule))
    out = state.get_level_data()
    out['created'] = '2026-12-09T00:00:00'
    out_path.write_text(json.dumps(out, indent=4, allow_nan=False) + '\n', encoding='utf-8')
    print('brushes', len(out['brushes']), 'things', len(out['things']), '->', out_path)


if __name__ == '__main__':
    main()
