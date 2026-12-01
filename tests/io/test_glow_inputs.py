"""A Glow brush is switched on and off through the I/O system.

``GlowOn``, ``GlowOff`` and ``ToggleGlow`` are inputs of every brush kind that
can carry the Glow shader (a plain brush, a door, a mover). Off, the brush
is classified as an ordinary brush -- it leaves the glow pass, gives no
light and casts a shadow -- and the input marks its row changed, so the
render table resolves it again on the next frame.
"""

import pytest

from editor import io_system as io
from editor.io_handlers import register_all_input_handlers
from editor.io_system import IOManager, OutputConnection
from engine import change_journal, render_table
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt


def _manager(*brushes):
    manager = IOManager()
    register_all_input_handlers(manager)
    by_name = {b['name']: b for b in brushes}
    manager.set_entity_finder(by_name.get)
    return manager


def _glows(brush):
    return bool(render_table._brush_class_bits(brush) & render_table.CLASS_GLOW)


def test_a_glow_brush_glows_until_it_is_switched_off():
    neon = box_brush('neon', shader='Glow')
    assert _glows(neon)
    manager = _manager(neon)
    manager._execute_input('neon', 'GlowOff', '', 'test', None)
    assert not _glows(neon)
    # Off, it is a solid like any other: it casts a shadow, which a glowing
    # brush does not.
    assert render_table._brush_class_bits(neon) & render_table.CLASS_SHADOW_CASTER
    manager._execute_input('neon', 'GlowOn', '', 'test', None)
    assert _glows(neon)
    assert 'glow_off' not in neon          # glowing is the absence of the key


def test_toggle_glow_flips_it_each_time():
    neon = box_brush('neon', shader='Glow')
    manager = _manager(neon)
    seen = []
    for _ in range(4):
        manager._execute_input('neon', 'ToggleGlow', '', 'test', None)
        seen.append(_glows(neon))
    assert seen == [False, True, False, True]


def test_a_brush_authored_not_glowing_starts_off_and_can_be_switched_on():
    neon = box_brush('neon', shader='Glow', glow_off=True)
    assert not _glows(neon)
    _manager(neon)._execute_input('neon', 'GlowOn', '', 'test', None)
    assert _glows(neon)


def test_an_off_emissive_glow_brush_is_not_a_light():
    neon = box_brush('neon', shader='Glow', emissive=True, emissive_intensity=2.0,
                     emissive_radius=256.0)
    assert render_table.emissive_brushes([neon]) == [neon]
    _manager(neon)._execute_input('neon', 'GlowOff', '', 'test', None)
    assert render_table.emissive_brushes([neon]) == []


def test_the_input_marks_the_brush_changed_for_the_render_table():
    neon = box_brush('neon', shader='Glow')
    manager = _manager(neon)
    marked = []
    original = change_journal.JOURNAL.record
    change_journal.JOURNAL.record = lambda obj, flags=change_journal.STATE: (
        marked.append(obj), original(obj, flags))[1]
    try:
        manager._execute_input('neon', 'GlowOff', '', 'test', None)
    finally:
        change_journal.JOURNAL.record = original
    assert any(obj is neon for obj in marked)


@pytest.mark.parametrize('kind', ['brush', 'door', 'mover'])
def test_the_three_inputs_are_declared_for_every_kind_that_can_glow(kind):
    names = io.get_input_names(kind)
    for name in ('GlowOn', 'GlowOff', 'ToggleGlow'):
        assert name in names


def test_a_trigger_wired_to_toggle_glow_validates():
    trigger = box_brush('pad', is_trigger=True)
    neon = box_brush('neon', shader='Glow')
    io.add_connection(trigger, OutputConnection(
        output_name='OnTrigger', target_name='neon', input_name='ToggleGlow',
        target_id=neon.get('id', '')))
    assert io.validate_scene_connections([trigger, neon], []) == []


def test_a_door_that_glows_takes_the_input_too():
    door = box_brush('sign', shader='Glow', is_door=True)
    _manager(door)._execute_input('sign', 'GlowOff', '', 'test', None)
    assert not _glows(door)
