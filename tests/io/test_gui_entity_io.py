"""A brush with a GUI face gains the GUI's inputs and outputs (engine.gui_surface
through editor.io_system's entity I/O providers)."""

from editor import io_system
from engine import gui_surface as gs
from tests.helpers.worlds import box_brush


def _panel():
    brush = box_brush('Panel', pos=(0, 0, 0), size=(8, 48, 64), id='panel')
    brush.setdefault('textures', {})['east'] = gs.GUI_TEXTURE
    layout = gs.new_layout()
    layout['elements'].append(gs.new_element('button', 'Floor1', [0, 0, 10, 10]))
    gs.set_layout(brush, 'east', layout)
    return brush, layout


def test_gui_inputs_and_outputs_are_offered_for_a_gui_brush_only():
    brush, _layout = _panel()
    assert 'OnFloor1' in io_system.entity_output_names(brush)
    assert 'SetGuiText' in io_system.entity_input_names(brush)
    plain = box_brush('Wall', id='wall')
    assert 'OnFloor1' not in io_system.entity_output_names(plain)
    assert 'SetGuiText' not in io_system.entity_input_names(plain)


def test_a_gui_input_reaches_the_layout_through_the_io_manager():
    brush, layout = _panel()
    layout['elements'].append(gs.new_element('text', 'Status', [0, 0, 10, 10]))
    manager = io_system.IOManager()
    handled = manager._try_generic_input(brush, 'setguitext', 'Status,ARRIVED')
    assert handled is not False
    assert layout['elements'][1]['text'] == 'ARRIVED'
