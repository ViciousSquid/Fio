"""A gravity volume in the editor: the right-click menu (only for a
selection), one undo step, the Gravity tab, the tabs a volume does not use,
the kinds that exclude each other in the property editor, and its purple in
the 2D views."""
import pytest

pytest.importorskip("PyQt5")

from engine import gravity_volumes as gv           # noqa: E402
from engine.physics import brush_body              # noqa: E402
from tests.helpers.worlds import box_brush         # noqa: E402

pytestmark = pytest.mark.qt


def _scene(window, *brushes):
    window.state.clear_scene()
    if not brushes:
        brushes = (box_brush('box', (0.0, 64.0, 0.0), (128.0, 128.0, 128.0)),)
    for brush in brushes:
        window.state.brushes.append(brush)
    window.save_state()                             # a baseline to undo to
    return brushes[0] if len(brushes) == 1 else brushes


def _named(window, name):
    return next(b for b in window.state.brushes if b.get('name') == name)


def _menu_items(menu, prefix=''):
    """Every action a menu offers, a submenu's as 'Submenu/Item'."""
    for a in menu.actions():
        if a.isSeparator():
            continue
        sub = a.menu()
        if sub is not None:
            yield prefix + a.text(), a
            yield from _menu_items(sub, prefix + a.text() + '/')
        else:
            yield prefix + a.text(), a


def _menu(window, monkeypatch, at=(0.0, 0.0), choose=None):
    """The top view's right-click menu at world *at*: the texts it offered.
    *choose*: the gravity item (whatever its text) or an item by text."""
    from PyQt5.QtCore import QPoint, QPointF
    from PyQt5.QtGui import QContextMenuEvent
    from PyQt5.QtWidgets import QMenu
    offered = []

    def pick(menu, *args):
        items = list(_menu_items(menu))
        offered.extend(text for text, _ in items)
        if choose == 'gravity':
            return next((a for _, a in items if a.data() == 'gravity_volume'), None)
        return next((a for text, a in items if text == choose), None)

    monkeypatch.setattr(QMenu, 'exec_', pick)
    view = window.view_top
    view.resize(400, 400)
    view.zoom_factor, view.pan_offset = 1.0, QPointF(0.0, 0.0)
    spot = view.world_to_screen(QPointF(*at))
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse,
                                            QPoint(int(spot.x()), int(spot.y()))))
    return offered


# -- the right-click menu ---------------------------------------------------

def test_without_a_selection_the_menu_never_offers_a_gravity_volume(main_window, monkeypatch):
    _scene(main_window)
    main_window.set_selected_objects([])
    offered = _menu(main_window, monkeypatch)              # on the brush, unselected
    assert "Convert To:/Gravity Volume" not in offered
    # An unselected brush is empty space to the menu: nothing to convert,
    # the things that can be made there.
    assert "Convert To:/Prop Physics" not in offered and "Light" in offered


def test_with_a_brush_selected_the_menu_offers_it_anywhere(main_window, monkeypatch):
    box = _scene(main_window)
    main_window.set_selected_objects([box])
    assert "Convert To:/Gravity Volume" in _menu(main_window, monkeypatch)
    assert "Convert To:/Gravity Volume" in _menu(main_window, monkeypatch, at=(170.0, 170.0))


def test_converting_the_selection_is_one_undo_step(main_window, monkeypatch):
    a = box_brush('a', (0.0, 64.0, 0.0), (128.0, 128.0, 128.0))
    b = box_brush('b', (300.0, 64.0, 0.0), (64.0, 64.0, 64.0))
    _scene(main_window, a, b)
    main_window.set_selected_objects([a, b])
    _menu(main_window, monkeypatch, choose='gravity')
    a, b = _named(main_window, 'a'), _named(main_window, 'b')
    for brush in (a, b):
        assert brush[gv.FLAG]
        assert brush['gravity_direction'] == 'down' and brush['gravity_strength'] == 1.0
    assert a['pos'] == [0.0, 64.0, 0.0] and a['size'] == [128.0, 128.0, 128.0]
    assert main_window.state.selected_objects == [a, b]
    main_window.undo()
    assert not any(_named(main_window, n).get(gv.FLAG) for n in ('a', 'b'))
    main_window.unsaved_changes = False


def test_an_all_volume_selection_is_offered_convert_back(main_window, monkeypatch):
    box = _scene(main_window)
    main_window.set_selected_objects([box])
    main_window.view_top.set_brush_gravity_volume([box], True)
    box = _named(main_window, 'box')
    main_window.set_selected_objects([box])
    offered = _menu(main_window, monkeypatch, at=(170.0, 170.0), choose='gravity')
    assert "Convert back to brush" in offered and "Convert To:/Gravity Volume" not in offered
    box = _named(main_window, 'box')
    assert not box.get(gv.FLAG) and not any(k in box for k in gv.DEFAULTS)
    main_window.unsaved_changes = False


def test_converting_strips_shader_colour_and_tint(main_window):
    box = _scene(main_window, box_brush('box', shader='Glass', glass_opacity=0.4,
                                        colour=[1.0, 0.0, 0.0], tint=[0.0, 1.0, 0.0]))
    assert main_window.view_top.set_brush_gravity_volume([box], True)
    box = _named(main_window, 'box')
    assert not any(k in box for k in ('shader', 'glass_opacity', 'colour', 'tint'))
    main_window.unsaved_changes = False


@pytest.mark.parametrize('props', [
    {'lock': True}, {'is_trigger': True}, {'is_mover': True}, {'is_door': True},
    {'is_physics': True}, {'shader': 'Water'}, {'is_fog': True}, {'shader': 'Fog'}])
def test_locked_logic_physics_water_and_fog_brushes_are_refused(main_window, props):
    box = _scene(main_window, box_brush('box', **props))
    toasts = []
    main_window.show_toast = lambda text, *a, **k: toasts.append(text)
    assert not main_window.view_top.set_brush_gravity_volume([box], True)
    assert not box.get(gv.FLAG) and toasts


def test_a_refused_brush_refuses_the_whole_selection(main_window):
    a = box_brush('a')
    b = box_brush('b', (200.0, 0.0, 0.0), is_trigger=True)
    _scene(main_window, a, b)
    main_window.show_toast = lambda *a, **k: None
    assert not main_window.view_top.set_brush_gravity_volume([a, b], True)
    assert not a.get(gv.FLAG)


def test_a_volume_cannot_be_made_a_prop_physics(main_window):
    box = _scene(main_window)
    main_window.view_top.set_brush_gravity_volume([box], True)
    box = _named(main_window, 'box')
    main_window.show_toast = lambda *a, **k: None
    assert not main_window.view_top.set_brush_physics(box, True)
    assert not brush_body.is_physics_brush(box)


def test_the_menu_source_keeps_its_stylesheet():
    import inspect
    from editor.view_2d import View2D
    assert "setStyleSheet(CONTEXT_MENU_STYLE)" in inspect.getsource(View2D.contextMenuEvent)


# -- the property editor ------------------------------------------------------

def _panel(window, brush):
    window.set_selected_objects([brush])
    editor = window.property_editor
    editor.set_object(brush, force=True)
    return editor


def _visible(editor, title):
    tabs = editor.tab_widget
    for i in range(tabs.count()):
        if tabs.tabText(i) == title:
            return tabs.isTabVisible(i)
    return False


def test_a_volume_shows_the_gravity_and_io_tabs_only(main_window):
    box = _scene(main_window)
    main_window.view_top.set_brush_gravity_volume([box], True)
    editor = _panel(main_window, _named(main_window, 'box'))
    assert _visible(editor, "Gravity") and _visible(editor, "I/O")
    for title in ("Trigger", "Mover", "Door", "Physics", "Shader", "Appearance"):
        assert not _visible(editor, title), title
    assert not editor._widgets['shader_combo'].isEnabled()
    for key in ('is_trigger_cb', 'is_mover_cb', 'is_door_cb', 'is_physics_cb'):
        assert not editor._widgets[key].isEnabled(), key
    main_window.unsaved_changes = False


def test_the_gravity_tab_edits_the_volume(main_window):
    box = _scene(main_window)
    main_window.view_top.set_brush_gravity_volume([box], True)
    box = _named(main_window, 'box')
    editor = _panel(main_window, box)
    editor.tab_widget.setCurrentIndex(editor.gravity_tab_index)    # built on showing
    combo = editor._widgets['gravity_direction_combo']
    assert [combo.itemText(i).lower() for i in range(combo.count())] == list(gv.DIRECTION_NAMES)
    combo.setCurrentText("Up")
    assert box['gravity_direction'] == 'up'
    strength = editor._widgets['gravity_strength_spin']
    assert strength.minimum() == 0.0 and strength.maximum() == gv.MAX_STRENGTH
    assert "zero-g" in strength.specialValueText()
    strength.setValue(0.0)
    assert box['gravity_strength'] == 0.0
    editor._widgets['gravity_enabled_cb'].setChecked(False)
    assert box['gravity_enabled'] is False
    editor._widgets['gravity_blend_time_spin'].setValue(2.0)
    assert box['gravity_blend_time'] == 2.0
    editor._widgets['gravity_reorient_cb'].setChecked(False)
    assert box['gravity_reorient'] is False
    from PyQt5.QtWidgets import QLabel
    page = editor.tab_widget.widget(editor.gravity_tab_index)
    assert not any(l.text().startswith("Inputs:") for l in page.findChildren(QLabel))
    main_window.unsaved_changes = False


def test_the_behaviours_checkbox_makes_and_unmakes_a_volume(main_window):
    box = _scene(main_window)
    editor = _panel(main_window, box)
    editor._widgets['is_gravity_volume_cb'].setChecked(True)
    assert box[gv.FLAG] and _visible(editor, "Gravity") and _visible(editor, "I/O")
    editor._widgets['is_gravity_volume_cb'].setChecked(False)
    assert not box.get(gv.FLAG) and not _visible(editor, "Gravity")
    main_window.unsaved_changes = False


def test_a_physics_brush_refuses_trigger_mover_door_water_and_fog(main_window):
    box = _scene(main_window, box_brush('box', is_physics=True))
    editor = _panel(main_window, box)
    editor.editor.show_toast = lambda *a, **k: None
    for key in ('is_trigger_cb', 'is_mover_cb', 'is_door_cb'):
        editor._widgets[key].setChecked(True)
        assert not box.get(key[:-3]) and not editor._widgets[key].isChecked(), key
    for shader in ('Water', 'Fog'):
        editor.on_shader_changed(shader)
        assert box.get('shader') in (None, '<None>') and not box.get('is_fog')
    main_window.unsaved_changes = False


def test_water_and_fog_brushes_refuse_physics_and_trigger(main_window):
    for props in ({'shader': 'Water'}, {'is_fog': True, 'shader': 'Fog'}):
        box = _scene(main_window, box_brush('box', **props))
        editor = _panel(main_window, box)
        editor.editor.show_toast = lambda *a, **k: None
        editor._widgets['is_physics_cb'].setChecked(True)
        assert not brush_body.is_physics_brush(box)
        editor._widgets['is_trigger_cb'].setChecked(True)
        assert not box.get('is_trigger')
    main_window.unsaved_changes = False


def test_making_a_trigger_clears_its_shader_colour_and_tint(main_window):
    box = _scene(main_window, box_brush('box', shader='Glass', glass_opacity=0.3,
                                        colour=[1.0, 0.0, 0.0], tint=[0.0, 0.0, 1.0]))
    editor = _panel(main_window, box)
    editor._widgets['is_trigger_cb'].setChecked(True)
    assert box['is_trigger']
    assert not any(k in box for k in ('shader', 'glass_opacity', 'colour', 'tint'))
    assert not _visible(editor, "Appearance") and not _visible(editor, "Shader")
    main_window.unsaved_changes = False


def test_a_trigger_refuses_a_shader_and_a_colour(main_window):
    box = _scene(main_window, box_brush('box', is_trigger=True))
    editor = _panel(main_window, box)
    toasts = []
    editor.editor.show_toast = lambda text, *a, **k: toasts.append(text)
    editor.on_shader_changed('Glass')
    assert box['is_trigger'] and box.get('shader') in (None, '<None>')
    main_window.set_brush_colour(box, [1.0, 0.0, 0.0])
    assert 'colour' not in box
    assert len(toasts) == 2
    main_window.unsaved_changes = False


def test_mover_and_door_untick_each_other(main_window):
    """on_mover_changed / on_door_changed looked the other box up under the
    wrong key ('door_cb', 'mover_cb'): the other box stayed ticked."""
    box = _scene(main_window)
    editor = _panel(main_window, box)
    editor._widgets['is_door_cb'].setChecked(True)
    editor._widgets['is_mover_cb'].setChecked(True)
    # The other kind's flag is gone, not False (engine.brush_kinds.unmake_*).
    assert box['is_mover'] and 'is_door' not in box
    assert not editor._widgets['is_door_cb'].isChecked()
    editor._widgets['is_door_cb'].setChecked(True)
    assert box['is_door'] and 'is_mover' not in box
    assert not editor._widgets['is_mover_cb'].isChecked()
    main_window.unsaved_changes = False


# -- the 2D views -------------------------------------------------------------

def _pixel(window, brush, at=(40.0, 40.0)):
    from PyQt5.QtCore import QPointF
    window.state.clear_scene()
    window.state.brushes.append(brush)
    window.set_selected_objects([])
    view = window.view_top
    view.resize(400, 400)
    view.zoom_factor, view.pan_offset = 1.0, QPointF(0.0, 0.0)
    spot = view.world_to_screen(QPointF(*at))
    return view.grab().toImage().pixelColor(int(spot.x()), int(spot.y()))


def test_volumes_are_drawn_translucent_purple(main_window):
    from engine.brush_kinds import make_gravity_volume
    volume = box_brush('vol', (0.0, 64.0, 0.0), (256.0, 128.0, 256.0))
    make_gravity_volume(volume)
    purple = _pixel(main_window, volume, at=(90.0, 70.0))
    assert purple.blue() > purple.green() + 8 and purple.red() > purple.green()


def test_the_2d_style_label_and_arrows():
    from editor.view_2d import _BRUSH_STYLE_COLOURS, gravity_label, gravity_view_mark
    pen, fill = _BRUSH_STYLE_COLOURS['gravity']
    assert fill[3] < 80                                    # translucent
    assert gravity_label({'gravity_direction': 'up'}) == "GRAVITY UP"
    assert gravity_label({'gravity_strength': 0.0}) == "GRAVITY ZERO-G"
    assert gravity_label({'gravity_enabled': False}).endswith("(OFF)")
    # Down: into the top view, down the screen in the front and side views.
    assert gravity_view_mark({'gravity_direction': 'down'}, 'top')[0] == 'cross'
    assert gravity_view_mark({'gravity_direction': 'up'}, 'top')[0] == 'dot'
    assert gravity_view_mark({'gravity_direction': 'down'}, 'front') == ('arrow', 0.0, 1.0)
    assert gravity_view_mark({'gravity_direction': 'east'}, 'front')[:2] == ('arrow', 1.0)
    assert gravity_view_mark({'gravity_direction': 'east'}, 'side')[0] == 'cross'
    assert gravity_view_mark({'gravity_direction': 'north'}, 'front')[0] == 'dot'
    assert gravity_view_mark({'gravity_strength': 0.0}, 'top') is None


# -- re-making a volume, a locked volume, its inputs, its hierarchy row --------

def test_remaking_a_volume_shows_the_defaults_not_the_old_settings(main_window):
    """Unmaking drops the settings; making it again gives the defaults. The
    Gravity tab built before showed the old values (East, 2) instead."""
    box = _scene(main_window)
    editor = _panel(main_window, box)
    cb = editor._widgets['is_gravity_volume_cb']
    cb.setChecked(True)                               # switches to (builds) the tab
    editor._widgets['gravity_direction_combo'].setCurrentText("East")
    editor._widgets['gravity_strength_spin'].setValue(2.0)
    editor._widgets['gravity_enabled_cb'].setChecked(False)
    assert box['gravity_direction'] == 'east' and box['gravity_strength'] == 2.0
    cb.setChecked(False)
    cb.setChecked(True)
    assert box['gravity_direction'] == 'down' and box['gravity_strength'] == 1.0
    assert editor._widgets['gravity_direction_combo'].currentText() == "Down"
    assert editor._widgets['gravity_strength_spin'].value() == 1.0
    assert editor._widgets['gravity_enabled_cb'].isChecked()
    main_window.unsaved_changes = False


def test_a_locked_volume_is_not_unmade_from_the_checkbox(main_window):
    box = _scene(main_window)
    main_window.view_top.set_brush_gravity_volume([box], True)
    box = _named(main_window, 'box')
    box['gravity_direction'] = 'up'
    box['lock'] = True
    editor = _panel(main_window, box)
    toasts = []
    editor.editor.show_toast = lambda text, *a, **k: toasts.append(text)
    cb = editor._widgets['is_gravity_volume_cb']
    cb.setChecked(False)
    assert box[gv.FLAG] and box['gravity_direction'] == 'up'
    assert cb.isChecked() and toasts
    main_window.unsaved_changes = False


def test_the_io_tab_lists_a_volumes_inputs(main_window):
    from editor.io_editor_widget import IOInputsWidget
    box = _scene(main_window)
    main_window.view_top.set_brush_gravity_volume([box], True)
    editor = _panel(main_window, _named(main_window, 'box'))
    editor.tab_widget.setCurrentIndex(editor.io_tab_index)
    inputs = editor.tab_widget.widget(editor.io_tab_index).findChildren(IOInputsWidget)
    assert inputs
    names = inputs[0].input_names()
    assert "SetGravity" in names
    main_window.unsaved_changes = False


def _hierarchy_texts(window):
    tree = window.scene_hierarchy.tree
    found = []

    def walk(item):
        found.append(item.text(0))
        for i in range(item.childCount()):
            walk(item.child(i))

    for i in range(tree.topLevelItemCount()):
        walk(tree.topLevelItem(i))
    return found


def test_converting_an_unnamed_brush_renames_its_hierarchy_row(main_window):
    box = _scene(main_window, box_brush('box'))
    box.pop('name')
    main_window.scene_hierarchy.refresh_list()
    assert "Brush 1" in _hierarchy_texts(main_window)
    editor = _panel(main_window, box)
    editor._widgets['is_gravity_volume_cb'].setChecked(True)
    texts = _hierarchy_texts(main_window)
    assert "Gravity Volume 1" in texts and "Brush 1" not in texts
    editor._widgets['is_gravity_volume_cb'].setChecked(False)
    texts = _hierarchy_texts(main_window)
    assert "Brush 1" in texts and "Gravity Volume 1" not in texts
    main_window.unsaved_changes = False


def test_the_conversions_share_one_convert_to_submenu(main_window, monkeypatch):
    box = _scene(main_window)
    main_window.set_selected_objects([box])
    offered = _menu(main_window, monkeypatch)              # on the selected brush
    assert [t for t in offered if t.startswith("Convert To:/")] == [
        "Convert To:/Light Volume", "Convert To:/Terrain", "Convert To:/Prop Physics",
        "Convert To:/Gravity Volume"]
    for text in ("Light Volume", "Gravity Volume", "Convert to Prop Physics"):
        assert text not in offered                          # not on the menu itself
    main_window.unsaved_changes = False


def test_away_from_brushes_with_nothing_selected_there_is_no_convert_to(main_window, monkeypatch):
    _scene(main_window)
    main_window.set_selected_objects([])
    assert "Convert To:" not in _menu(main_window, monkeypatch, at=(170.0, 170.0))


def test_the_behaviours_panel_labels_ghosting_and_no_grouping(main_window):
    box = _scene(main_window)
    editor = _panel(main_window, box)
    others = ('is_trigger_cb', 'is_mover_cb', 'is_door_cb', 'is_physics_cb')
    labels = [editor._widgets[k].text() for k in others + ('is_gravity_volume_cb',)]
    assert labels == ["Trigger", "Mover", "Door", "Physics", "Gravity"]
    assert 'brush_group_input' not in editor._widgets
    editor._widgets['is_gravity_volume_cb'].setChecked(True)
    for key in others:
        assert not editor._widgets[key].isEnabled(), key
    editor._widgets['is_gravity_volume_cb'].setChecked(False)
    for key in others:
        assert editor._widgets[key].isEnabled(), key
    assert not any(box.get(k) for k in ('is_trigger', 'is_mover', 'is_door', 'is_physics', gv.FLAG))
    main_window.unsaved_changes = False


_BEHAVIOUR_TIPS = {
    'is_trigger_cb': "Activates other objects",
    'is_mover_cb': "Moves back and forth",
    'is_door_cb': "Opens when triggered",
    'is_physics_cb': "Falls, is pushed and tumbles in play",
    'is_gravity_volume_cb': "Changes gravity inside it in play",
}


def test_the_behaviours_explanations_are_tooltips_that_obey_the_setting(main_window):
    box = _scene(main_window)
    editor = main_window.property_editor
    try:
        editor.set_tooltips_enabled(True)
        editor = _panel(main_window, box)
        for key, tip in _BEHAVIOUR_TIPS.items():
            assert editor._widgets[key].toolTip() == tip, key
        editor.set_tooltips_enabled(False)
        editor = _panel(main_window, box)
        for key in _BEHAVIOUR_TIPS:
            assert editor._widgets[key].toolTip() == '', key
    finally:
        editor.set_tooltips_enabled(True)
    main_window.unsaved_changes = False
