"""GUI faces (engine.gui_surface): layouts, bindings, pages, hit testing,
pressing, the face frame, baking (both styles) and the I/O they give brushes."""

import pytest

from engine import gui_surface as gs
from tests.helpers.worlds import box_brush


def _panel(**layout_values):
    brush = box_brush('Panel', pos=(0, 48, 0), size=(48, 64, 8), id='panel')
    brush.setdefault('textures', {})['south'] = gs.GUI_TEXTURE
    layout = gs.new_layout([384, 512])
    layout.update(layout_values)
    gs.set_layout(brush, 'south', layout)
    return brush, layout


def _lookup(values):
    def lookup(store, key):
        return values.get(store, {}).get(key, gs.MISSING)
    return lookup


def test_a_layout_only_shows_on_a_face_painted_with_the_gui_texture():
    brush, _layout = _panel()
    assert [key for key, _ in gs.gui_faces(brush)] == ['south']
    brush['textures']['south'] = 'Dev/512.jpg'
    assert gs.gui_faces(brush) == [] and not gs.has_gui(brush)


def test_text_shows_logicstate_values_and_the_faces_own_parameters():
    _brush, layout = _panel(params={'title': 'LIFT A'})
    lookup = gs.layout_lookup(layout, _lookup({'lift': {'floor': 3}}))
    assert gs.format_text('{param.title}: FLOOR {lift.floor}', lookup) == 'LIFT A: FLOOR 3'


def test_conditions_grey_out_and_hide_elements():
    _brush, layout = _panel()
    button = gs.new_element('button', 'Go', [0, 0, 100, 40], enabled_if='lift.busy == false')
    arrow = gs.new_element('image', 'Arrow', [0, 50, 40, 40], visible_if='lift.busy')
    layout['elements'] += [button, arrow]
    busy = gs.layout_lookup(layout, _lookup({'lift': {'busy': True}}))
    idle = gs.layout_lookup(layout, _lookup({'lift': {'busy': False}}))
    assert not gs.element_enabled(button, busy) and gs.element_enabled(button, idle)
    assert gs.element_shown(arrow, busy) and not gs.element_shown(arrow, idle)


def test_hit_testing_finds_buttons_and_list_rows():
    _brush, layout = _panel()
    layout['elements'].append(gs.new_element('button', 'Go', [40, 40, 100, 40]))
    layout['elements'].append(gs.new_element('list', 'Logs', [40, 200, 300, 200],
                                             items=['a', 'b', 'c']))
    assert gs.element_at(layout, 60 / 384, 60 / 512) == (0, -1)
    row_h = gs.list_row_height(layout['elements'][1], layout)
    assert gs.element_at(layout, 100 / 384, (203 + row_h * 1.5) / 512) == (1, 1)
    assert gs.element_at(layout, 5 / 384, 5 / 512) is None


def test_pressing_a_button_fires_its_output_unless_greyed_out():
    _brush, layout = _panel()
    layout['elements'].append(gs.new_element('button', 'Floor2', [0, 0, 50, 50],
                                             enabled_if='lift.busy == false'))
    assert gs.press_element(layout, 0, -1, _lookup({'lift': {'busy': False}})) == [('OnFloor2', None), ('OnGuiPress', 'Floor2')]
    assert gs.press_element(layout, 0, -1, _lookup({'lift': {'busy': True}})) == []


def test_pages_buttons_and_list_rows_move_between_screens():
    _brush, layout = _panel(pages=['Main', 'Log'], page='Main')
    open_log = gs.new_element('button', 'Open', [0, 0, 50, 50], goto='Log', page='Main')
    rows = gs.new_element('list', 'Logs', [0, 0, 200, 200], page='Log',
                          items=['Back => Main', 'Entry 1'])
    header = gs.new_element('text', 'Header', [0, 300, 200, 40])
    layout['elements'] += [open_log, rows, header]
    lookup = gs.layout_lookup(layout, None)
    assert gs.element_shown(open_log, lookup) and not gs.element_shown(rows, lookup)
    assert gs.press_element(layout, 0) == [('OnOpen', None), ('OnGuiPress', 'Open'), ('OnGuiPage', 'Log')]
    lookup = gs.layout_lookup(layout, None)
    assert gs.element_shown(rows, lookup) and gs.element_shown(header, lookup)
    assert not gs.element_shown(open_log, lookup)
    fired = gs.press_element(layout, 1, 0)
    assert fired == [('OnLogsSelect', 'Back'), ('OnGuiPress', 'Logs'), ('OnGuiPage', 'Main')]
    assert gs.current_page(layout) == 'Main'


def test_gui_inputs_change_the_layout():
    brush, layout = _panel(pages=['Main', 'Log'], page='Main')
    layout['elements'].append(gs.new_element('text', 'Status', [0, 0, 50, 50]))
    gs.apply_input(brush, 'SetGuiText', 'Status,MOVING')
    gs.apply_input(brush, 'SetGuiParam', 'title=B DECK')
    gs.apply_input(brush, 'SetGuiPage', 'log')
    gs.apply_input(brush, 'GuiOff', '')
    assert layout['elements'][0]['text'] == 'MOVING'
    assert gs.params_of(layout) == {'title': 'B DECK'}
    assert gs.current_page(layout) == 'Log' and layout['enabled'] is False


def test_brush_outputs_name_each_button_and_list():
    brush, layout = _panel()
    layout['elements'].append(gs.new_element('button', 'Call', [0, 0, 1, 1]))
    layout['elements'].append(gs.new_element('list', 'Logs', [0, 0, 1, 1]))
    names = [name for name, _ in gs.brush_outputs(brush)]
    assert {'OnGuiFocus', 'OnGuiBlur', 'OnGuiPage', 'OnCall', 'OnLogsSelect'} <= set(names)


def test_the_face_frame_maps_gui_space_onto_the_face():
    brush, layout = _panel()
    frame = gs.face_frame(brush, 'south', layout)
    assert frame.normal == pytest.approx([0.0, 0.0, -1.0])
    # GUI top left, seen from the front (-z): the face's top, on its left.
    assert frame.point(0, 0) == pytest.approx([24.0, 80.0, -4.0])
    centre = frame.point(0.5, 0.5)
    hit = frame.ray_uv(centre + frame.normal * 30, -frame.normal, 128)
    assert hit is not None and hit[1:] == pytest.approx((0.5, 0.5))
    assert frame.ray_uv(centre - frame.normal * 30, frame.normal, 128) is None  # behind


@pytest.mark.parametrize('style', ['modern', 'terminal'])
def test_both_styles_bake_the_canvas(style):
    _brush, layout = _panel(style=style, phosphor='amber')
    layout['elements'].append(gs.new_element('text', 'Title', [20, 20, 340, 60], text='HELLO'))
    layout['elements'].append(gs.new_element('list', 'Logs', [20, 100, 340, 200]))
    image = gs.bake(layout, scale=1.0)
    assert image.size == (384, 512)
    assert len(set(image.convert('RGB').getdata())) > 10


def test_a_terminal_has_one_phosphor_and_a_bezel():
    _brush, layout = _panel(style='terminal', phosphor='green')
    assert set(gs.PHOSPHORS) == {'green', 'amber'}
    assert gs.bezel_width(layout) > 0
    x, y, w, h = gs.glass_rect(layout)
    assert x > 0 and w < 384
    layout['bezel'] = False
    assert gs.glass_rect(layout) == (0.0, 0.0, 384, 512)


def test_terminal_text_wraps_to_its_box():
    font = gs._font(gs.TERMINAL_FONT, 20)
    lines = gs._wrap('THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG', font, 100)
    assert len(lines) > 2 and all(font.getlength(line) <= 100 for line in lines)


def test_a_wall_brush_is_fitted_to_its_gui_keeping_width_depth_and_bottom():
    brush, layout = _panel()                       # face 48 x 64, GUI 384 x 512: 3:4
    assert not gs.shape_mismatch(brush, 'south', layout)
    assert gs.fitted_box(brush, 'south', layout) is None
    layout['size'] = [640, 480]                    # 4:3 on a 3:4 face
    assert gs.shape_mismatch(brush, 'south', layout)
    pos, size = gs.fitted_box(brush, 'south', layout)
    assert size == pytest.approx([48.0, 36.0, 8.0])
    bottom_before = brush['pos'][1] - brush['size'][1] / 2.0
    assert pos[1] - size[1] / 2.0 == pytest.approx(bottom_before)
    assert (pos[0], pos[2]) == pytest.approx((brush['pos'][0], brush['pos'][2]))


def test_a_floor_screen_keeps_its_centre_and_an_angled_brush_is_left_alone():
    brush = box_brush('Floor', pos=(0, 0, 0), size=(64, 8, 64), id='floor')
    brush.setdefault('textures', {})['top'] = gs.GUI_TEXTURE
    layout = gs.new_layout([640, 320])
    gs.set_layout(brush, 'top', layout)
    pos, size = gs.fitted_box(brush, 'top', layout)
    assert size == pytest.approx([64.0, 8.0, 32.0]) and pos == pytest.approx([0.0, 0.0, 0.0])
    brush['geometry'] = {'planes': []}
    assert gs.fitted_box(brush, 'top', layout) is None


def test_a_cut_corner_button_is_drawn_and_pressed_without_that_corner():
    layout = gs.new_layout([384, 512])
    layout['background_colour'] = [10, 10, 10]
    layout['border_width'] = 0
    layout['elements'] = [gs.new_element('button', 'Go', [100, 100, 200, 200], text='',
                                         fill=[200, 0, 0], cut_corner='top_left')]
    image = gs.bake(layout, scale=1.0)
    cut = gs.CUT_CORNER_FRACTION * 200
    # The cut-off corner shows what is behind; the other corners are square.
    assert image.getpixel((103, 103))[:3] != (200, 0, 0)
    assert image.getpixel((100 + cut + 8, 104))[:3] == (200, 0, 0)
    for x, y in ((296, 104), (296, 296), (104, 296)):
        assert image.getpixel((x, y))[:3] == (200, 0, 0), (x, y)
    # Pressing the cut-off corner presses nothing; inside it, the button.
    assert gs.element_at(layout, 103 / 384, 103 / 512) is None
    assert gs.element_at(layout, 200 / 384, 200 / 512) == (0, -1)
    assert gs.cut_corner_size(layout['elements'][0]) == (1, pytest.approx(cut))


@pytest.mark.parametrize('corner', ['top_right', 'bottom_left', 'bottom_right'])
def test_every_corner_can_be_cut(corner):
    outline = gs.cut_corner_outline(corner, (0, 0, 100, 100))
    assert len(outline) == 5
    gone = {'top_right': (100, 0), 'bottom_left': (0, 100), 'bottom_right': (100, 100)}
    assert gone[corner] not in outline
    assert gs.cut_corner_outline('none', (0, 0, 100, 100)) is None


def test_a_text_can_sit_on_a_strip():
    layout = gs.new_layout([384, 512])
    layout['border_width'] = 0
    layout['elements'] = [gs.new_element('text', 'Banner', [0, 0, 384, 80], text='',
                                         fill=[0, 0, 0])]
    image = gs.bake(layout, scale=1.0)
    assert image.getpixel((10, 10))[:3] == (0, 0, 0)
    assert image.getpixel((10, 200))[:3] != (0, 0, 0)
    # No fill: no strip.
    layout['elements'][0].pop('fill')
    assert gs.bake(layout, scale=1.0).getpixel((10, 10))[:3] != (0, 0, 0)


def _keypad(**params):
    brush, layout = _panel(params=dict(params))
    for digit in '0123456789':
        layout['elements'].append(gs.new_element('button', 'Key' + digit, [0, 0, 1, 1],
                                                 action='type', value=digit))
    layout['elements'].append(gs.new_element('button', 'Clear', [0, 0, 1, 1], action='clear'))
    layout['elements'].append(gs.new_element('button', 'Enter', [0, 0, 1, 1], action='enter'))
    return brush, layout


def _key(layout, name):
    index = next(i for i, e in enumerate(layout['elements']) if e['name'] == name)
    return gs.press_element(layout, index)


def test_keypad_types_up_to_its_code_length_and_masks():
    _brush, layout = _keypad(code='42', mask='yes')
    for name in ('Key4', 'Key2', 'Key7'):
        assert _key(layout, name) == [('On' + name, None), ('OnGuiPress', name)]
    held = gs.params_of(layout)
    assert held['typed'] == '42' and held['entry'] == '**'


def test_keypad_enter_fires_correct_or_wrong_and_says_so():
    brush, layout = _keypad(code='1234', correct_message='WELCOME')
    for name in ('Key1', 'Key2', 'Key3', 'Key4'):
        _key(layout, name)
    assert ('OnCodeCorrect', '1234') in _key(layout, 'Enter')
    assert gs.params_of(layout)['message'] == 'WELCOME'
    assert gs.params_of(layout)['typed'] == ''
    _key(layout, 'Key9')
    assert ('OnCodeWrong', '9') in _key(layout, 'Enter')
    assert gs.params_of(layout)['message'] == gs.CODE_WRONG_MESSAGE
    names = [name for name, _ in gs.brush_outputs(brush)]
    assert names.count('OnCodeCorrect') == 1 and 'OnCodeWrong' in names


def test_keypad_without_a_code_is_always_wrong_and_clear_and_reset_forget():
    _brush, layout = _keypad()
    _key(layout, 'Key1')
    assert ('OnCodeWrong', '1') in _key(layout, 'Enter')
    assert gs.reset_keypad(layout) is True        # the message was still up
    assert gs.reset_keypad(layout) is False
    _key(layout, 'Key5')
    _key(layout, 'Clear')
    assert gs.params_of(layout)['typed'] == ''
    assert gs.reset_keypad(layout) is False
    for _ in range(gs.KEYPAD_MAX_LENGTH + 3):
        _key(layout, 'Key8')
    assert len(gs.params_of(layout)['typed']) == gs.KEYPAD_MAX_LENGTH


def test_a_plain_button_does_not_touch_the_keypad():
    _brush, layout = _panel(params={'code': '1'})
    layout['elements'].append(gs.new_element('button', 'Go', [0, 0, 1, 1]))
    assert _key(layout, 'Go') == [('OnGo', None), ('OnGuiPress', 'Go')]
    assert 'typed' not in gs.params_of(layout)


def test_a_list_can_fire_an_output_per_row():
    brush, layout = _panel()
    floors = gs.new_element('list', 'Floors', [0, 0, 200, 200],
                            items=['Lobby', 'Floor 2 => Upper', '!!', 'Lobby'])
    layout['pages'] = ['Main', 'Upper']
    layout['elements'].append(floors)
    # Off by default: one output for every row, as before.
    assert gs.row_outputs(floors) == [] and gs.row_output(floors, 0) == ''
    assert gs.press_element(layout, 0, 0)[0] == ('OnFloorsSelect', 'Lobby')
    floors['row_outputs'] = True
    # Named from the row's text; a row with no word, or a repeated one, by number.
    assert gs.row_outputs(floors) == [(0, 'OnFloorsLobby', 'Lobby'),
                                      (1, 'OnFloorsFloor2', 'Floor 2'),
                                      (2, 'OnFloorsRow3', '!!'),
                                      (3, 'OnFloorsRow4', 'Lobby')]
    fired = gs.press_element(layout, 0, 1)
    assert fired[:2] == [('OnFloorsSelect', 'Floor 2'), ('OnFloorsFloor2', 'Floor 2')]
    assert ('OnGuiPage', 'Upper') in fired
    names = [name for name, _ in gs.brush_outputs(brush)]
    assert names.index('OnFloorsSelect') < names.index('OnFloorsLobby')
    assert {'OnFloorsFloor2', 'OnFloorsRow3', 'OnFloorsRow4'} <= set(names)
    assert gs.element_outputs(floors)[0] == 'OnFloorsSelect'
