"""The example GUIs in assets/gui: what tools/make_example_guis.py writes,
each loading, its buttons and list rows doing what it says."""

import copy
import os
import sys

import pytest

from engine import gui_surface as gs

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import make_example_guis as examples                  # noqa: E402


def _file(name):
    return os.path.join(ROOT, 'assets', 'gui', name + gs.GUI_FILE_EXTENSION)


@pytest.mark.parametrize('name', sorted(examples.EXAMPLES))
def test_each_example_is_the_file_the_tool_writes(name):
    with open(_file(name), encoding='utf-8') as handle:
        assert handle.read() == gs.gui_file_text(examples.EXAMPLES[name]()), (
            'run python tools/make_example_guis.py')


@pytest.mark.parametrize('name', sorted(examples.EXAMPLES))
def test_each_example_loads_bakes_and_names_its_outputs_once(name):
    layout = gs.read_gui_file(_file(name))
    names = [e['name'] for e in gs.elements(layout)]
    assert len(names) == len(set(names)), 'names are unique'
    pages = gs.pages_of(layout)
    for element in gs.elements(layout):
        assert element.get('page', '') in [''] + pages
        if element.get('goto'):
            assert element['goto'] in pages
        for row in element.get('items') or ():
            assert gs.row_page(row) in [''] + pages
    for page in pages or ['']:
        shown = copy.deepcopy(layout)
        if page:
            gs.set_page(shown, page)
        assert gs.bake(shown, scale=0.5).size[0] > 0


def test_the_examples_are_all_there():
    shipped = {f[:-len(gs.GUI_FILE_EXTENSION)] for f in os.listdir(os.path.join(ROOT, 'assets', 'gui'))
               if f.endswith(gs.GUI_FILE_EXTENSION)}
    assert set(examples.EXAMPLES) <= shipped
    for name in ('terminal_mail', 'terminal_notes'):
        layout = gs.read_gui_file(_file(name))
        assert gs.is_terminal(layout)
    assert gs.phosphor_name(gs.read_gui_file(_file('terminal_mail'))) == 'green'
    assert gs.phosphor_name(gs.read_gui_file(_file('terminal_notes'))) == 'amber'


def test_a_mail_opens_on_its_page_and_back_returns():
    layout = gs.read_gui_file(_file('terminal_mail'))
    index = next(i for i, e in enumerate(gs.elements(layout)) if e['name'] == 'Items')
    fired = gs.press_element(layout, index, row=1)
    assert ('OnItemsSelect', 'J. HALE      DOOR CODE') in fired
    assert gs.current_page(layout) == 'Item2'
    back = next(i for i, e in enumerate(gs.elements(layout)) if e['name'] == 'Item2Back')
    gs.press_element(layout, back)
    assert gs.current_page(layout) == 'Index'


@pytest.mark.parametrize('name, outputs', [
    ('call_button', {'OnCall'}),
    ('door_control', {'OnOpen', 'OnClose'}),
    ('light_switch', {'OnLightsOn', 'OnLightsOff'}),
    ('confirm', {'OnYes', 'OnNo'}),
    ('keypad', {'OnKey%d' % n for n in range(10)} | {'OnClear', 'OnEnter'}),
    ('keypad_retro', {'OnKey%d' % n for n in range(10)} | {'OnClear', 'OnEnter'}),
    ('crt_status', {'OnAcknowledge'}),
    ('counter', {'OnIncrease', 'OnDecrease'}),
])
def test_the_buttons_fire_what_the_tool_says(name, outputs):
    layout = gs.read_gui_file(_file(name))
    fired = {gs.button_output(e['name']) for e in gs.elements(layout) if e['type'] == 'button'}
    assert fired == outputs


def _press(layout, name):
    index = next(i for i, e in enumerate(gs.elements(layout)) if e['name'] == name)
    return gs.press_element(layout, index)


def _shown_text(layout, name):
    element = next(e for e in gs.elements(layout) if e['name'] == name)
    return gs.format_text(element.get('text', ''), gs.layout_lookup(layout, None))


@pytest.mark.parametrize('name', ['keypad', 'keypad_retro'])
def test_a_keypad_needs_only_its_code_and_one_output(name):
    """Ready to go into a map: 1234 by default, it shows what is typed and
    fires OnCodeCorrect / OnCodeWrong by itself."""
    layout = gs.read_gui_file(_file(name))
    assert gs.params_of(layout)['code'] == '1234'
    brush = {'textures': {'south': gs.GUI_TEXTURE}}
    gs.set_layout(brush, 'south', layout)
    outputs = [out for out, _ in gs.brush_outputs(brush)]
    assert 'OnCodeCorrect' in outputs and 'OnCodeWrong' in outputs
    for key in ('Key1', 'Key2'):
        _press(layout, key)
    assert _shown_text(layout, 'Entry') == '12'
    for key in ('Key3', 'Key4'):
        _press(layout, key)
    assert ('OnCodeCorrect', '1234') in _press(layout, 'Enter')
    assert _shown_text(layout, 'Message') == 'ACCESS GRANTED'
    assert _shown_text(layout, 'Entry') == ''
    for key in ('Key9', 'Key9'):
        _press(layout, key)
    assert ('OnCodeWrong', '99') in _press(layout, 'Enter')
    assert _shown_text(layout, 'Message') == 'WRONG CODE'
    _press(layout, 'Key5')
    _press(layout, 'Clear')
    assert _shown_text(layout, 'Entry') == ''


def test_the_old_monitor_is_used_for_some_green_screens_only():
    on_monitor = [n for n in examples.EXAMPLES
                  if gs.read_gui_file(_file(n)).get('background') == examples.CRT_BACKGROUND]
    assert sorted(on_monitor) == ['crt_status', 'keypad_retro']
    # Green, never amber; and the terminals keep their own look.
    for name in on_monitor:
        layout = gs.read_gui_file(_file(name))
        assert list(layout['size']) == [640, 360]
        for element in gs.elements(layout):
            if element['type'] in ('text', 'button'):
                r, g, b = element['colour'][:3]
                assert g >= r and g >= b, (name, element['name'])
            # Inside the monitor's glass.
            x, y, w, h = gs.element_rect(element)
            assert 72 <= x and x + w <= 566 and 40 <= y and y + h <= 320, (name, element['name'])
    assert gs.read_gui_file(_file('terminal_mail')).get('background', '') == ''


def test_the_lock_screen_turns_green_when_the_map_unlocks_it():
    layout = gs.read_gui_file(_file('lock_screen'))
    named = {e['name']: e for e in gs.elements(layout)}
    lookup = gs.layout_lookup(layout, None)
    assert gs.element_shown(named['Locked'], lookup)
    assert not gs.element_shown(named['Unlocked'], lookup)
    assert _shown_text(layout, 'Title') == 'SECURITY DOOR'
    assert _shown_text(layout, 'Notice') == 'RESTRICTED ACCESS'
