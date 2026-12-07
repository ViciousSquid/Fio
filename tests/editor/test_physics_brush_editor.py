"""A brush made prop_physics in the editor: the right-click menu, the
Physics tab, undo, the save, and its green in the 2D views."""
import json

import pytest

pytest.importorskip("PyQt5")

from engine.physics import brush_body              # noqa: E402
from tests.helpers.worlds import box_brush         # noqa: E402

pytestmark = pytest.mark.qt


def _scene(window, **props):
    window.state.clear_scene()
    brush = box_brush('crate', (0.0, 32.0, 0.0), (64.0, 64.0, 64.0), **props)
    window.state.brushes.append(brush)
    window.save_state()                             # a baseline to undo to
    return brush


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


def _menu(window, monkeypatch, at_brush, choose=None):
    """The top view's right-click menu, at the brush or away from it; what it
    offered. *choose*: an item to pick."""
    from PyQt5.QtCore import QPoint, QPointF
    from PyQt5.QtGui import QContextMenuEvent
    from PyQt5.QtWidgets import QMenu
    offered = []

    def pick(menu, *args):
        items = list(_menu_items(menu))
        offered.extend(text for text, _ in items)
        return next((a for text, a in items if text == choose), None)

    monkeypatch.setattr(QMenu, 'exec_', pick)
    view = window.view_top
    view.resize(400, 400)
    view.zoom_factor, view.pan_offset = 1.0, QPointF(0.0, 0.0)
    spot = view.world_to_screen(QPointF(0.0, 0.0) if at_brush else QPointF(150.0, 150.0))
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse,
                                            QPoint(int(spot.x()), int(spot.y()))))
    return offered


def test_on_a_brush_the_menu_offers_convert_and_not_a_new_prop_physics(main_window, monkeypatch):
    main_window.set_selected_objects([_scene(main_window)])
    offered = _menu(main_window, monkeypatch, at_brush=True)
    assert "Convert To:/Prop Physics" in offered
    assert "prop_physics" not in offered


def test_away_from_brushes_the_menu_offers_a_new_prop_physics(main_window, monkeypatch):
    _scene(main_window)
    offered = _menu(main_window, monkeypatch, at_brush=False)
    assert "Prop Physics" in offered
    assert "Convert To:/Prop Physics" not in offered


def test_convert_and_back_from_the_menu_one_undo_step_each(main_window, monkeypatch):
    main_window.set_selected_objects([_scene(main_window)])
    _menu(main_window, monkeypatch, True, choose="Convert To:/Prop Physics")
    crate = _named(main_window, 'crate')
    assert brush_body.is_physics_brush(crate)
    assert crate['pos'] == [0.0, 32.0, 0.0] and crate['size'] == [64.0, 64.0, 64.0]
    assert main_window.state.selected_objects == [crate]

    offered = _menu(main_window, monkeypatch, True, choose="Convert back to brush")
    assert "Convert back to brush" in offered and "Convert To:/Prop Physics" not in offered
    assert not brush_body.is_physics_brush(_named(main_window, 'crate'))

    main_window.undo()
    assert brush_body.is_physics_brush(_named(main_window, 'crate'))
    main_window.undo()
    assert not brush_body.is_physics_brush(_named(main_window, 'crate'))
    main_window.unsaved_changes = False


@pytest.mark.parametrize('props', [{'lock': True}, {'is_mover': True},
                                   {'is_door': True}, {'is_trigger': True}])
def test_a_locked_brush_or_a_logic_brush_is_not_converted(main_window, props):
    brush = _scene(main_window, **props)
    assert not main_window.view_top.set_brush_physics(brush, True)
    assert not brush_body.is_physics_brush(brush)


def test_the_physics_tab_mass_sets_the_density_and_scales_on(main_window):
    brush = _scene(main_window)
    main_window.view_top.set_brush_physics(brush, True)
    brush = _named(main_window, 'crate')
    main_window.set_selected_objects([brush])
    editor = main_window.property_editor
    editor.set_object(brush)
    mass = editor._widgets['physics_mass_spin']
    assert mass.value() == pytest.approx(20.0)            # a 64-unit cube: 20 kg
    assert mass.suffix() == " kg"
    mass.setValue(80.0)                                   # typed: stored as is
    assert brush_body.mass(brush) == pytest.approx(80.0)
    assert brush['physics_density'] == pytest.approx(4.0)
    assert editor._widgets['physics_collision_combo'].currentText().lower().startswith('mesh')
    brush['size'] = [128.0, 64.0, 64.0]
    assert brush_body.mass(brush) == pytest.approx(160.0)
    main_window.unsaved_changes = False


def test_the_behaviours_checkbox_converts_too(main_window):
    brush = _scene(main_window)
    main_window.set_selected_objects([brush])
    editor = main_window.property_editor
    editor.set_object(brush)
    editor._widgets['is_physics_cb'].setChecked(True)
    assert brush_body.is_physics_brush(brush)
    editor._widgets['is_physics_cb'].setChecked(False)
    assert not brush_body.is_physics_brush(brush)
    main_window.unsaved_changes = False


def test_its_settings_are_saved_and_play_keys_are_not(main_window):
    brush = _scene(main_window)
    brush_body.make(brush)
    brush_body.set_mass(brush, 60.0)                # kg: density 3
    brush_body.prepare(brush)                       # as play leaves it
    saved = next(b for b in json.loads(main_window.state.snapshot())['brushes']
                 if b['name'] == 'crate')
    assert saved['is_physics'] and saved['physics_density'] == pytest.approx(3.0)
    assert not any(k in saved for k in brush_body.PLAY_KEYS)
    brush_body.release(brush)


def _render(window, brush):
    from PyQt5.QtCore import QPointF
    window.state.clear_scene()
    window.state.brushes.append(brush)
    view = window.view_top
    view.resize(400, 400)
    view.zoom_factor, view.pan_offset = 1.0, QPointF(0.0, 0.0)
    centre = view.world_to_screen(QPointF(10.0, 10.0))
    return view.grab().toImage().pixelColor(int(centre.x()), int(centre.y()))


def test_physics_brushes_are_drawn_green(main_window):
    plain = _render(main_window, box_brush('plain', (0.0, 32.0, 0.0), (128.0, 64.0, 128.0)))
    crate = box_brush('crate', (0.0, 32.0, 0.0), (128.0, 64.0, 128.0))
    brush_body.make(crate)
    green = _render(main_window, crate)
    assert green.green() > green.red() + 8 and green.green() > green.blue() + 8
    assert abs(plain.green() - plain.red()) <= 8          # grey
