"""A clip or nodraw brush takes Hide and Show alone (engine.brush_kinds).

Hidden, it is not solid; shown, it is. Disable, Kill, SetTint and every
other input any other entity takes are not offered, are reported by
validation, and are ignored if one is sent anyway.
"""

import pytest

from editor import io_system as io
from editor.io_system import IOManager, OutputConnection
from tests.helpers.worlds import box_brush

FACES = ('north', 'south', 'east', 'west', 'top', 'down')


def _tool(texture, name):
    return box_brush(name, textures={face: texture for face in FACES})


@pytest.mark.parametrize('texture, kind', [('clip.jpg', 'clip'), ('nodraw.jpg', 'nodraw')])
def test_its_type_offers_hide_and_show_only(texture, kind):
    brush = _tool(texture, 'wall')
    assert io.get_entity_type_for_io(brush) == kind
    assert io.get_input_names(kind) == ['Hide', 'Show']
    assert io.get_output_names(kind) == []
    # One nodraw face is not a nodraw brush: an ordinary brush's inputs.
    plain = box_brush('plain', textures={face: 'brick.jpg' for face in FACES})
    plain['textures']['top'] = 'nodraw.jpg'
    assert io.get_entity_type_for_io(plain) == 'brush'


@pytest.mark.parametrize('texture', ['clip.jpg', 'nodraw.jpg'])
def test_validation_reports_any_other_input(texture):
    target = _tool(texture, 'wall')
    source = box_brush('relay')
    for name, ok in (('Hide', True), ('Show', True), ('Disable', False),
                     ('Kill', False), ('SetTint', False), ('ToggleVisibility', False)):
        conn = OutputConnection(output_name='OnTrigger', target_name='wall',
                                input_name=name, target_id=target['id'])
        problems = io.validate_connection(conn, source, target, source_type='trigger')
        unknown = [p for p in problems if p[0] == io.PROBLEM_UNKNOWN_INPUT]
        assert (not unknown) is ok, name


@pytest.mark.parametrize('texture', ['clip.jpg', 'nodraw.jpg'])
def test_hide_and_show_work_and_the_rest_are_ignored(texture):
    brush = _tool(texture, 'wall')
    manager = IOManager()
    manager._deliver_input(brush, 'wall', 'Disable', '', None, '', '')
    manager._deliver_input(brush, 'wall', 'SetTint', '255 0 0', None, '', '')
    manager._deliver_input(brush, 'wall', 'Kill', '', None, '', '')
    assert not brush.get('disabled') and not brush.get('hidden') and 'tint' not in brush
    manager._deliver_input(brush, 'wall', 'Hide', '', None, '', '')
    assert brush.get('hidden') is True
    manager._deliver_input(brush, 'wall', 'Show', '', None, '', '')
    assert not brush.get('hidden')
