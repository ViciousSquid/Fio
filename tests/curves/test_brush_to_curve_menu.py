"""A plain brush's right-click menu offers Cylinder, Bevel and Mesh at its
top (an experiment in three looks: the Curves panel's buttons in a row,
plain items, items with icons); choosing one replaces the brush with that
curve, filling its box. Bevel is Radiant's: a quarter turn from one edge
of the box to the opposite one, its corner control point in the +X/+Z
corner -- the way to round off a room's corner."""
import numpy as np
import pytest
from PyQt5.QtWidgets import QMenu, QToolButton, QWidgetAction

from engine import patch_geometry as pg
from tests.helpers.worlds import box_brush

pytestmark = pytest.mark.qt


def _corner_box(host):
    box = box_brush('corner box', (224, 64, 224), (64, 128, 64))
    host.state.brushes.append(box)
    host.state.mark_world_changed((box,))
    return box


@pytest.mark.parametrize('style', ['buttons', 'items', 'icon_items'])
def test_each_look_offers_the_three_shapes(main_window, style):
    host = main_window
    menu = QMenu()
    added = host.add_brush_to_curve_actions(menu, _corner_box(host), style)
    if style == 'buttons':
        assert len(added) == 1 and isinstance(added[0], QWidgetAction)
        buttons = added[0].defaultWidget().findChildren(QToolButton)
        assert [b.toolTip().split(':')[0] for b in buttons] == ['Cylinder', 'Bevel', 'Mesh']
        assert all(not b.icon().isNull() for b in buttons)
    else:
        assert [a.text() for a in added] == ['Make Cylinder', 'Make Bevel', 'Make Mesh']
        assert all(a.icon().isNull() == (style == 'items') for a in added)


def test_bevel_replaces_the_brush_as_radiant_does(main_window):
    host = main_window
    box = _corner_box(host)
    menu = QMenu()
    bevel_action = host.add_brush_to_curve_actions(menu, box, 'items')[1]
    bevel_action.trigger()
    assert box not in host.state.brushes
    curves = [b for b in host.state.brushes if pg.is_curve(b)]
    assert len(curves) == 1
    points = pg.world_points(curves[0])
    assert points.shape == (3, 3, 3)            # Radiant's 3 x 3 bevel
    # Each row runs from the -X edge through the +X/+Z corner to the -Z edge.
    np.testing.assert_allclose(points[0, :, [0, 2]].T,
                               [[192, 256], [256, 256], [256, 192]], atol=1e-6)
    np.testing.assert_allclose(points[:, 0, 1], [0, 64, 128], atol=1e-6)


def test_a_button_converts_and_closes_the_menu(main_window):
    host = main_window
    box = _corner_box(host)
    menu = QMenu()
    row = host.add_brush_to_curve_actions(menu, box, 'buttons')[0].defaultWidget()
    row.findChildren(QToolButton)[2].click()        # Mesh
    curves = [b for b in host.state.brushes if pg.is_curve(b)]
    assert box not in host.state.brushes and len(curves) == 1
    assert curves[0][pg.KEY].get('preset') == 'mesh'


def _menu_texts(view, monkeypatch, world_xy):
    """The texts of the 2D view's right-click menu at world *world_xy*."""
    from PyQt5.QtCore import QPointF
    from PyQt5.QtGui import QContextMenuEvent
    seen = {}

    def fake_exec(menu, *_a, **_k):
        seen['texts'] = [a.text() for a in menu.actions() if not a.isSeparator()]
        return None
    monkeypatch.setattr(QMenu, 'exec_', fake_exec)
    p = view.world_to_screen(QPointF(*world_xy)).toPoint()
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, p, view.mapToGlobal(p)))
    return seen.get('texts')


def test_a_brush_menu_offers_only_what_it_can_become(main_window, monkeypatch):
    host = main_window
    box = _corner_box(host)
    host.set_selected_objects([box])           # the brush menu is a selected brush's
    view = host.view_top
    from PyQt5.QtCore import QPointF
    view.zoom_factor, view.pan_offset = 1.0, QPointF(224, 224)
    on_brush = _menu_texts(view, monkeypatch, (224, 224))
    assert on_brush is not None
    assert 'Convert To:' in on_brush
    for creating in ('Light', 'Effect', 'PlayerStart', 'Monster', 'Logic Entities'):
        assert creating not in on_brush
    empty = _menu_texts(view, monkeypatch, (224 + 200, 224 + 200))
    for creating in ('Light', 'Effect', 'PlayerStart', 'Monster', 'Logic Entities'):
        assert creating in empty


def test_an_unselected_brush_is_empty_space_to_the_menu(main_window, monkeypatch):
    """As in Radiant: a brush merely under the cursor -- in the Top view, the
    floor under every point of a room -- does not take the menu over; what
    can be made there is offered."""
    host = main_window
    _corner_box(host)
    host.set_selected_objects([])
    view = host.view_top
    from PyQt5.QtCore import QPointF
    view.zoom_factor, view.pan_offset = 1.0, QPointF(224, 224)
    over = _menu_texts(view, monkeypatch, (224, 224))
    for creating in ('Light', 'Effect', 'PlayerStart', 'Monster'):
        assert creating in over
    assert 'Convert To:' not in over and 'Select Inside' not in over



def _collision_box(host, curve):
    host.set_selected_objects([curve])
    host.property_editor.set_object(curve, force=True)
    return host.property_editor._widgets['curve_collision_cb']


def test_properties_turn_a_curves_collision_off_and_on(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('bevel')
    box = _collision_box(host, curve)
    assert box.isChecked()                     # solid by default
    box.setChecked(False)
    assert not pg.collides(curve)
    host.undo()
    curve = next(b for b in host.state.brushes if pg.is_curve(b))
    assert pg.collides(curve)
    assert _collision_box(host, curve).isChecked()


def test_a_curves_menu_has_no_collision_item(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('bevel')
    menu = QMenu()
    texts = [a.text() for a in host.add_curve_menu_actions(menu, curve)]
    assert "Collision" not in texts and "Invert" in texts


def test_a_plain_brush_has_no_curve_settings(main_window):
    host = main_window
    box = _corner_box(host)
    host.set_selected_objects([box])
    host.property_editor.set_object(box, force=True)
    assert 'curve_collision_cb' not in host.property_editor._widgets


def test_a_curve_has_no_behaviours_or_shaders(main_window):
    host = main_window
    host.placement_position = lambda: [0.0, 64.0, 0.0]
    curve = host.create_curve('bevel')
    host.set_selected_objects([curve])
    host.property_editor.set_object(curve, force=True)
    widgets = host.property_editor._widgets
    for key in ('is_trigger', 'is_mover', 'is_door', 'is_physics',
                'is_gravity_volume', 'is_light_volume'):
        assert f'{key}_cb' not in widgets
    assert 'shader_combo' not in widgets
    assert 'curve_collision_cb' in widgets and 'lock_cb' in widgets
    widgets['lock_cb'].setChecked(True)
    assert curve.get('lock') is True
