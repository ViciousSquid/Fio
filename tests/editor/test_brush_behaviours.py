"""A brush's Behaviours: the sixth box, Light volume, and a brush with no
behaviour left being exactly a normal brush again (engine.brush_kinds).

Light volume replaces the brush with a LightVolume filling its box, as the 2D
view's Convert To > Light Volume does, and is refused beside any other
behaviour. Unticking the last behaviour drops its flag and settings and puts
back the textures its faces had before a trigger or gravity volume
retextured them.
"""
import copy

import pytest

pytest.importorskip("PyQt5")

from engine import brush_faces as bf                      # noqa: E402
from engine import brush_kinds                            # noqa: E402
from engine import gravity_volumes as gv                  # noqa: E402
from engine import tool_textures                           # noqa: E402
from engine.physics import brush_body                     # noqa: E402
from tests.helpers.worlds import angled_brush, box_brush  # noqa: E402

pytestmark = pytest.mark.qt

BOXES = ('is_trigger_cb', 'is_mover_cb', 'is_door_cb', 'is_physics_cb',
         'is_gravity_volume_cb', 'is_light_volume_cb')


def _distinct(name='wall', **props):
    """A box brush whose six faces each show a texture of their own."""
    brush = box_brush(name, (0.0, 64.0, 0.0), (128.0, 128.0, 64.0), **props)
    brush['textures'] = {tag: f'Dev/{tag}.jpg' for tag in bf.FACE_TAGS}
    return brush


def _scene(window, *brushes):
    window.state.clear_scene()
    for brush in brushes:
        window.state.brushes.append(brush)
    window.save_state()                                    # a baseline to undo to
    return brushes[0] if len(brushes) == 1 else brushes


def _panel(window, brush):
    window.set_selected_objects([brush])
    editor = window.property_editor
    editor.set_object(brush, force=True)
    return editor


def _plain(brush):
    """*brush* as a map compares it: without the keys the editor always adds
    (a stable id, and its own derived caches, which start with '_')."""
    from editor.editor_state import _RENDERER_PRIVATE_KEYS
    return {k: copy.deepcopy(v) for k, v in brush.items()
            if k not in _RENDERER_PRIVATE_KEYS and not k.startswith('_')}


def _toasts(window):
    toasts = []
    window.show_toast = lambda text, *a, **k: toasts.append(text)
    return toasts


def _tick(editor, key, on):
    editor._widgets[key].setChecked(on)


# -- the grid -------------------------------------------------------------------------

def test_the_behaviours_grid_is_three_rows_of_two(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    boxes = [editor._widgets[key] for key in BOXES]
    from PyQt5.QtWidgets import QGridLayout
    places = []
    layouts = [l for l in editor.findChildren(QGridLayout)
               if l.indexOf(boxes[0]) >= 0]
    (grid,) = layouts
    for box in boxes:
        row, col, _rs, _cs = grid.getItemPosition(grid.indexOf(box))
        places.append((row, col))
    assert places == [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]
    assert [b.text() for b in boxes] == ["Trigger", "Mover", "Door", "Physics",
                                         "Gravity", "Light volume"]
    assert all(b.isEnabled() and not b.isChecked() for b in boxes)


# -- Light volume -------------------------------------------------------------------

def test_the_rule_light_volume_only_without_another_behaviour():
    plain = box_brush('b')
    assert brush_kinds.refusal(plain, 'light_volume') is None
    for flag in brush_kinds.BEHAVIOUR_FLAGS:
        assert (brush_kinds.refusal(dict(plain, **{flag: True}), 'light_volume')
                == brush_kinds.NOT_LIGHT_VOLUME), flag


def test_ticking_light_volume_makes_a_volume_with_the_brushs_box(main_window):
    from editor.things import LightVolume
    brush = _scene(main_window, box_brush('room', (32, 64, 0), (256, 128, 192)))
    editor = _panel(main_window, brush)
    _tick(editor, 'is_light_volume_cb', True)
    assert main_window.state.brushes == []
    (volume,) = main_window.state.things
    assert isinstance(volume, LightVolume)
    assert main_window.state.selected_objects == [volume]
    assert volume.get_bounds() == ([-96.0, 0.0, -96.0], [160.0, 128.0, 96.0])
    # One step each way.
    main_window.undo()
    assert [b['name'] for b in main_window.state.brushes] == ['room']
    assert main_window.state.things == []
    main_window.redo()
    assert main_window.state.brushes == []
    assert [type(t) for t in main_window.state.things] == [LightVolume]


def test_light_volume_is_refused_beside_another_behaviour(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    _tick(editor, 'is_mover_cb', True)
    # Greyed out while the brush is a mover...
    assert not editor._widgets['is_light_volume_cb'].isEnabled()
    # ... and refused if asked all the same.
    toasts = _toasts(main_window)
    editor._widgets['is_light_volume_cb'].setEnabled(True)
    _tick(editor, 'is_light_volume_cb', True)
    assert toasts == [brush_kinds.NOT_LIGHT_VOLUME]
    assert not editor._widgets['is_light_volume_cb'].isChecked()
    assert main_window.state.brushes == [brush] and main_window.state.things == []


def test_while_light_volume_is_ticked_the_other_boxes_are_disabled(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    box = editor._widgets['is_light_volume_cb']
    box.blockSignals(True)
    box.setChecked(True)
    box.blockSignals(False)
    editor._sync_brush_kind_widgets(brush)
    for key in BOXES[:-1]:
        assert not editor._widgets[key].isEnabled(), key
    assert box.isEnabled()


@pytest.mark.parametrize('ticked', ['is_mover_cb', 'is_door_cb'])
def test_a_mover_or_door_cannot_also_have_physics(main_window, ticked):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    _tick(editor, ticked, True)
    physics = editor._widgets['is_physics_cb']
    assert not physics.isEnabled()
    toasts = _toasts(main_window)
    physics.setEnabled(True)
    _tick(editor, 'is_physics_cb', True)
    assert toasts == [brush_kinds.NOT_PHYSICS]
    assert not brush_kinds.is_physics(brush)


def test_a_physics_brush_cannot_be_a_mover_or_door(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    _tick(editor, 'is_physics_cb', True)
    for key in ('is_mover_cb', 'is_door_cb'):
        assert not editor._widgets[key].isEnabled(), key


def test_a_trigger_cannot_also_be_a_gravity_or_light_volume(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    for key, text in (('is_gravity_volume_cb', brush_kinds.NOT_GRAVITY),
                      ('is_light_volume_cb', brush_kinds.NOT_LIGHT_VOLUME)):
        box = editor._widgets[key]
        assert not box.isEnabled(), key
        toasts = _toasts(main_window)
        box.setEnabled(True)
        _tick(editor, key, True)
        assert toasts == [text], key
        assert not box.isChecked(), key
    assert not brush_kinds.is_gravity_volume(brush)
    assert main_window.state.brushes == [brush] and main_window.state.things == []
    # Mover and Door stay open to a trigger.
    assert editor._widgets['is_mover_cb'].isEnabled()
    assert editor._widgets['is_door_cb'].isEnabled()


def test_a_locked_brush_is_not_made_a_light_volume(main_window):
    brush = _scene(main_window, _distinct(lock=True))
    editor = _panel(main_window, brush)
    toasts = _toasts(main_window)
    _tick(editor, 'is_light_volume_cb', True)
    assert toasts == ["Cannot replace a locked brush"]
    assert main_window.state.brushes == [brush] and main_window.state.things == []
    assert not editor._widgets['is_light_volume_cb'].isChecked()


# -- no behaviour: a normal brush ----------------------------------------------------

@pytest.mark.parametrize('box', ['is_trigger_cb', 'is_mover_cb', 'is_door_cb',
                                 'is_physics_cb', 'is_gravity_volume_cb'])
def test_each_behaviour_ticked_then_unticked_gives_back_the_brush(main_window, box):
    brush = _scene(main_window, _distinct())
    before = _plain(brush)
    editor = _panel(main_window, brush)
    _tick(editor, box, True)
    assert _plain(brush) != before
    _tick(editor, box, False)
    assert _plain(brush) == before


def test_an_angled_trigger_unticked_gets_its_plane_textures_back(main_window):
    brush = angled_brush('ramp', (0, 0, 0), (64, 64, 64))
    for index, key in enumerate(bf.face_keys(brush)):
        bf.set_face_material(brush, key, texture=f'Dev/{index}.jpg')
    _scene(main_window, brush)
    before = _plain(brush)
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    assert all(bf.face_record(brush, k).get('texture') == tool_textures.TRIGGER
               for k in bf.face_keys(brush))
    _tick(editor, 'is_trigger_cb', False)
    assert _plain(brush) == before


def test_a_trigger_and_mover_unticking_the_trigger_leaves_a_mover(main_window):
    brush = _scene(main_window, _distinct())
    textures = dict(brush['textures'])
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    _tick(editor, 'is_mover_cb', True)
    editor._widgets['trigger_type_combo'].setCurrentText('Multiple')
    _tick(editor, 'is_trigger_cb', False)
    assert brush['is_mover'] and brush['speed'] == 64.0
    assert brush['textures'] == textures
    assert not any(k in brush for k in ('is_trigger',) + brush_kinds.TRIGGER_KEYS)
    assert brush_kinds.STASH_KEY not in brush


def test_mover_to_door_and_back_keeps_the_trigger(main_window):
    brush = _scene(main_window, _distinct())
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    _tick(editor, 'is_mover_cb', True)
    _tick(editor, 'is_door_cb', True)
    assert brush['is_door'] and brush['is_trigger']
    assert not any(k in brush for k in ('is_mover',) + brush_kinds.MOVER_KEYS)
    assert not editor._widgets['is_mover_cb'].isChecked()
    _tick(editor, 'is_mover_cb', True)
    assert brush['is_mover'] and brush['is_trigger']
    assert not any(k in brush for k in ('is_door',) + brush_kinds.DOOR_KEYS)


def test_an_old_trigger_with_no_stash_gets_the_default_texture(main_window):
    brush = _distinct(is_trigger=True, trigger_type='Once')
    brush['textures'] = {tag: tool_textures.TRIGGER for tag in bf.FACE_TAGS}
    brush['textures']['top'] = 'Dev/kept.jpg'
    _scene(main_window, brush)
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', False)
    expected = {tag: bf.DEFAULT_TEXTURE for tag in bf.FACE_TAGS}
    expected['top'] = 'Dev/kept.jpg'
    assert brush['textures'] == expected
    assert 'is_trigger' not in brush and 'trigger_type' not in brush


def test_the_stash_is_saved_and_loaded_with_the_map(main_window):
    brush = _scene(main_window, _distinct())
    before = _plain(brush)
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    state = main_window.state
    data = copy.deepcopy(state.get_level_data())
    state.load_from_data(data, save_undo=False)
    (loaded,) = state.brushes
    assert loaded[brush_kinds.STASH_KEY] == {t: f'Dev/{t}.jpg' for t in bf.FACE_TAGS}
    editor = _panel(main_window, loaded)
    _tick(editor, 'is_trigger_cb', False)
    assert _plain(loaded) == before


def test_a_volume_mended_from_water_gets_its_water_back_when_unmade():
    """sanitise/make_gravity_volume retexture a water face: the stash keeps
    it, and a plain brush again shows it."""
    brush = _distinct()
    brush['textures']['north'] = 'water/still.jpg'
    before = _plain(brush)
    brush_kinds.make_gravity_volume(brush)
    assert brush['textures']['north'] == tool_textures.GRAVITY
    brush_kinds.unmake_gravity_volume(brush)
    assert _plain(brush) == before


def test_making_a_trigger_is_one_undo_step(main_window):
    brush = _scene(main_window, _distinct())
    before = _plain(brush)
    editor = _panel(main_window, brush)
    _tick(editor, 'is_trigger_cb', True)
    main_window.undo()
    (restored,) = main_window.state.brushes
    assert _plain(restored) == before
    main_window.redo()
    (redone,) = main_window.state.brushes
    assert redone['is_trigger'] and set(redone['textures'].values()) == {tool_textures.TRIGGER}


def test_the_2d_views_gravity_toggle_gives_back_the_textures(main_window):
    brush = _scene(main_window, _distinct())
    before = _plain(brush)
    view = main_window.view_top
    assert view.set_brush_gravity_volume([brush], True)
    assert brush[gv.FLAG] and brush_kinds.STASH_KEY in brush
    assert view.set_brush_gravity_volume([brush], False)
    assert _plain(brush) == before


def test_the_2d_views_physics_toggle_leaves_a_plain_brush(main_window):
    brush = _scene(main_window, _distinct())
    before = _plain(brush)
    view = main_window.view_top
    assert view.set_brush_physics(brush, True) and brush_body.is_physics_brush(brush)
    assert view.set_brush_physics(brush, False)
    assert _plain(brush) == before


def test_a_triggers_dolly_settings_show_only_while_dolly_zoom_is_ticked(main_window):
    from engine.brush_kinds import make_trigger
    trigger = box_brush('corridor', (0.0, 64.0, 0.0), (512.0, 128.0, 128.0))
    make_trigger(trigger)
    _scene(main_window, trigger)
    editor = _panel(main_window, trigger)
    settings = editor._widgets['trigger_dolly_settings']
    assert settings.isHidden()                       # off: no Direction, Strength ...
    editor._widgets['trigger_dolly_cb'].setChecked(True)
    assert not settings.isHidden()
    assert trigger['dolly_zoom'] is True
    assert editor._widgets['trigger_dolly_direction_combo'].isEnabled()
    editor._widgets['trigger_dolly_cb'].setChecked(False)
    assert settings.isHidden()
    # A trigger saved with it on opens with them showing.
    trigger['dolly_zoom'] = True
    editor = _panel(main_window, trigger)
    assert not editor._widgets['trigger_dolly_settings'].isHidden()
