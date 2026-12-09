"""The example GUIs in assets/gui: what tools/make_example_guis.py writes,
each loading, its buttons and list rows doing what it says."""

import copy
import os
import sys

import pytest

pytest.importorskip('PyQt5')
from engine import gui_surface as gs                  # noqa: E402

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
    ('counter', {'OnIncrease', 'OnDecrease'}),
])
def test_the_buttons_fire_what_the_tool_says(name, outputs):
    layout = gs.read_gui_file(_file(name))
    fired = {gs.button_output(e['name']) for e in gs.elements(layout) if e['type'] == 'button'}
    assert fired == outputs
