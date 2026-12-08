"""A Prop made a prop_physics, and back, from the 2D views' right-click
"Convert To:" submenu: offered for what applies, keeping what the Prop is
(transform, model, look, name, I/O), the physics a newly placed prop_physics
has on the way there, none of it on the way back (so it stays a Prop when
the map is saved and loaded), one undo step, and a multi-selection."""
import json

import pytest

pytest.importorskip("PyQt5")

from engine.physics.rules import STANDARD_MASS            # noqa: E402
from engine.prop_entity import (                          # noqa: E402
    PROP_PHYSICS_TYPE, PROP_TYPE, Prop, is_physics_setting, prop_physics,
    scaled_mass)
from tests.helpers.worlds import make_thing               # noqa: E402

pytestmark = pytest.mark.qt

DRUM = "assets/models/Oil_Drum.obj"
TREE = "assets/models/LowPoly_Tree_v1.obj"


def _scene(window, *things):
    window.state.clear_scene()
    for thing in things:
        window.state.things.append(thing)
    window.save_state()                             # a baseline to undo to
    return things


def _named(window, name):
    return next(t for t in window.state.things if t.properties.get('name') == name)


def _model_prop(name, pos=(0.0, 40.0, 0.0), model=TREE, **props):
    thing = Prop.for_model(model, pos=list(pos), properties={
        'name': name, 'rotation': [0.0, 30.0, 0.0], 'scale': [2.0, 1.0, 1.0],
        'tint': [1.0, 0.5, 0.25], 'id': f'{name}-id', **props})
    assert thing.properties['id'] == f'{name}-id'
    return thing


def _menu_items(menu, prefix=''):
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
    *choose*: an item to pick, by its full 'Submenu/Item' text."""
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
    spot = view.world_to_screen(QPointF(*at))
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse,
                                            QPoint(int(spot.x()), int(spot.y()))))
    return offered


# -- the menu ---------------------------------------------------------------

def test_a_selected_prop_is_offered_prop_physics_and_not_prop(main_window, monkeypatch):
    prop, = _scene(main_window, _model_prop('tree'))
    main_window.set_selected_objects([prop])
    offered = _menu(main_window, monkeypatch, at=(300.0, 300.0))
    assert "Convert To:/Prop Physics" in offered
    assert "Convert To:/Prop" not in offered
    main_window.unsaved_changes = False


def test_a_prop_under_the_cursor_is_offered_it_unselected(main_window, monkeypatch):
    _scene(main_window, _model_prop('tree'))
    main_window.set_selected_objects([])
    assert "Convert To:/Prop Physics" in _menu(main_window, monkeypatch)
    # Empty space with nothing selected: no conversion at all.
    assert "Convert To:" not in _menu(main_window, monkeypatch, at=(900.0, 900.0))
    main_window.unsaved_changes = False


def test_a_prop_physics_is_offered_prop_and_not_prop_physics(main_window, monkeypatch):
    body = make_thing(prop_physics, 'crate', (0.0, 40.0, 0.0))
    _scene(main_window, body)
    main_window.set_selected_objects([body])
    offered = _menu(main_window, monkeypatch, at=(300.0, 300.0))
    assert "Convert To:/Prop" in offered
    assert "Convert To:/Prop Physics" not in offered
    main_window.unsaved_changes = False


def test_a_mixed_selection_is_offered_both(main_window, monkeypatch):
    prop = _model_prop('tree')
    body = make_thing(prop_physics, 'crate', (200.0, 40.0, 0.0))
    _scene(main_window, prop, body)
    main_window.set_selected_objects([prop, body])
    offered = _menu(main_window, monkeypatch, at=(300.0, 300.0),
                    choose="Convert To:/Prop Physics")
    assert "Convert To:/Prop Physics" in offered and "Convert To:/Prop" in offered
    # Prop Physics converts the plain Prop; the prop_physics stays one.
    prop, body = _named(main_window, 'tree'), _named(main_window, 'crate')
    assert type(prop) is prop_physics and type(body) is prop_physics
    assert main_window.state.selected_objects == [prop, body]
    main_window.unsaved_changes = False


# -- Prop -> prop_physics ---------------------------------------------------

def test_converting_keeps_transform_model_look_name_and_io(main_window, monkeypatch):
    from editor.io_system import OutputConnection, add_connection, get_connections
    prop = _model_prop('tree', pos=(16.0, 40.0, -8.0), disabled=True)
    add_connection(prop, OutputConnection('OnUse', 'relay', 'Trigger'))
    relay_target = make_thing(Prop, 'other', (500.0, 0.0, 0.0))
    _scene(main_window, prop, relay_target)
    main_window.set_selected_objects([prop])
    _menu(main_window, monkeypatch, at=(300.0, 300.0), choose="Convert To:/Prop Physics")

    body = _named(main_window, 'tree')
    assert body is prop and type(body) is prop_physics       # the same object
    props = body.properties
    assert props['type'] == PROP_PHYSICS_TYPE and props['physics_enabled'] is True
    assert body.pos == [16.0, 40.0, -8.0]
    assert props['rotation'] == [0.0, 30.0, 0.0] and props['scale'] == [2.0, 1.0, 1.0]
    assert props['model_path'] == TREE and props['render_mode'] == 'model'
    assert props['tint'] == [1.0, 0.5, 0.25] and props['disabled'] is True
    assert props['id'] == 'tree-id'
    assert [(c.output_name, c.target_name, c.input_name)
            for c in get_connections(body)] == [('OnUse', 'relay', 'Trigger')]
    assert main_window.state.selected_objects == [body]
    assert main_window.unsaved_changes
    main_window.unsaved_changes = False


def test_converting_gives_a_newly_placed_prop_physics_defaults(main_window):
    prop, = _scene(main_window, _model_prop('tree', no_collision=True))
    assert main_window.view_top.set_prop_physics([prop], True)
    props = prop.properties
    assert props['no_collision'] is False and props['collision_shape'] == 'simple'
    assert props['gravity'] is True and props['carry_enabled'] is True
    # The standard body's mass, scaled with its volume (scale 2 x 1 x 1).
    assert props['mass'] == scaled_mass(STANDARD_MASS, [1, 1, 1], [2.0, 1.0, 1.0])
    assert props['mass'] == pytest.approx(2 * STANDARD_MASS)
    assert props['topples'] is False                        # a tree does not
    fresh = prop_physics(pos=[0, 0, 0])
    for key in ('friction', 'linear_damping', 'angular_damping', 'collect_enabled'):
        assert props[key] == fresh.properties[key]
    main_window.unsaved_changes = False


def test_an_oil_barrel_brings_its_material(main_window):
    prop, = _scene(main_window, _model_prop('drum', model=DRUM, scale=[1, 1, 1]))
    assert main_window.view_top.set_prop_physics([prop], True)
    assert prop.properties['topples'] is True               # a barrel falls over
    assert prop.properties['mass'] == STANDARD_MASS
    main_window.unsaved_changes = False


def test_the_physics_tab_appears_and_goes(main_window):
    prop, = _scene(main_window, _model_prop('tree'))
    main_window.set_selected_objects([prop])

    def tabs():
        tabs = main_window.property_editor.tab_widget
        return [tabs.tabText(i) for i in range(tabs.count())]

    assert "Physics" not in tabs()
    main_window.view_top.set_prop_physics([prop], True)
    assert "Physics" in tabs()
    main_window.view_top.set_prop_physics([prop], False)
    assert "Physics" not in tabs()
    main_window.unsaved_changes = False


def test_one_undo_restores_the_prop(main_window, monkeypatch):
    prop, = _scene(main_window, _model_prop('tree'))
    before = json.dumps(prop.to_dict(), sort_keys=True, default=str)
    main_window.set_selected_objects([prop])
    _menu(main_window, monkeypatch, at=(300.0, 300.0), choose="Convert To:/Prop Physics")
    assert type(_named(main_window, 'tree')) is prop_physics
    main_window.undo()
    restored = _named(main_window, 'tree')
    assert type(restored) is Prop
    assert json.dumps(restored.to_dict(), sort_keys=True, default=str) == before
    main_window.redo()
    assert type(_named(main_window, 'tree')) is prop_physics
    main_window.unsaved_changes = False


def test_a_multi_selection_converts_together_as_one_step(main_window):
    a, b = _scene(main_window, _model_prop('a'), _model_prop('b', pos=(200.0, 40.0, 0.0)))
    main_window.set_selected_objects([a, b])
    depth = len(main_window.state.undo_stack)
    assert main_window.view_top.set_prop_physics([a, b], True)
    assert len(main_window.state.undo_stack) == depth + 1
    assert all(type(p) is prop_physics for p in (a, b))
    assert main_window.state.selected_objects == [a, b]
    main_window.undo()
    assert all(type(_named(main_window, n)) is Prop for n in 'ab')
    main_window.unsaved_changes = False


def test_a_locked_prop_refuses_the_selection(main_window):
    a, b = _scene(main_window, _model_prop('a'), _model_prop('b', lock=True))
    toasts = []
    main_window.show_toast = lambda text, *a, **k: toasts.append(text)
    assert not main_window.view_top.set_prop_physics([a, b], True)
    assert type(a) is Prop and type(b) is Prop and toasts


# -- prop_physics -> Prop ---------------------------------------------------

def _loaded_back(window, tmp_path):
    from editor.editor_state import EditorState
    path = tmp_path / 'converted.json'
    window._write_map(str(path))
    state = EditorState()
    state.load_from_data(json.loads(path.read_text(encoding='utf-8')), save_undo=False)
    return state


def test_back_to_a_prop_drops_physics_and_stays_a_prop_after_save_and_load(
        main_window, monkeypatch, tmp_path):
    body = make_thing(prop_physics, 'crate', (0.0, 40.0, 0.0),
                      render_mode='model', model_path=DRUM, tint=[0.0, 1.0, 0.0],
                      carry_enabled=True, collect_enabled=True, collect_type='ammo',
                      explosive=True, explosion_radius=300.0, mass=55.0)
    _scene(main_window, body)
    main_window.set_selected_objects([body])
    _menu(main_window, monkeypatch, at=(300.0, 300.0), choose="Convert To:/Prop")

    prop = _named(main_window, 'crate')
    assert prop is body and type(prop) is Prop
    props = prop.properties
    assert props['type'] == PROP_TYPE
    assert not [key for key in props if is_physics_setting(key)]
    assert props['model_path'] == DRUM and props['tint'] == [0.0, 1.0, 0.0]
    assert body.pos == [0.0, 40.0, 0.0]

    loaded = _loaded_back(main_window, tmp_path)
    crate, = [t for t in loaded.things if t.properties.get('name') == 'crate']
    assert type(crate) is Prop and crate.properties['type'] == PROP_TYPE
    main_window.undo()
    assert type(_named(main_window, 'crate')) is prop_physics
    assert _named(main_window, 'crate').properties['mass'] == 55.0
    main_window.unsaved_changes = False


def test_a_prop_made_physics_loads_back_as_one(main_window, tmp_path):
    prop, = _scene(main_window, _model_prop('tree'))
    main_window.view_top.set_prop_physics([prop], True)
    mass = prop.properties['mass']
    loaded = _loaded_back(main_window, tmp_path)
    tree, = [t for t in loaded.things if t.properties.get('name') == 'tree']
    assert type(tree) is prop_physics
    assert tree.properties['mass'] == mass and tree.properties['scale'] == [2.0, 1.0, 1.0]
    main_window.unsaved_changes = False
